// SPDX-License-Identifier: Unlicense

use std::io::{self, Write};

#[derive(Default)]
pub(super) struct Capabilities {
    pub(super) keyboard: bool,
    pub(super) kitty: bool,
    pub(super) sixel: bool,
    pub(super) cell_pixels: Option<(usize, usize)>,
}

#[cfg(unix)]
pub(super) fn query(
    output: &mut impl Write,
    graphics_id: Option<u32>,
    measure_cells: bool,
) -> io::Result<Capabilities> {
    use std::time::{Duration, Instant};

    use rustix::event::{PollFd, PollFlags, Timespec, poll};

    // The DA reply terminates the probe even when neither Kitty query is
    // supported.
    // Read replies before Crossterm starts consuming input.
    if let Some(id) = graphics_id {
        write!(output, "\x1b_Gi={id},a=q,f=24,s=1,v=1;AAAA\x1b\\")?;
    }

    if measure_cells {
        output.write_all(b"\x1b[16t")?;
    }

    output.write_all(b"\x1b[?u\x1b[c")?;
    output.flush()?;

    let input = io::stdin();
    let mut fds = [PollFd::new(&input, PollFlags::IN)];
    let deadline = Instant::now() + Duration::from_millis(200);
    let mut response = Vec::new();
    let mut buffer = [0; 256];
    while response.len() < 4096 {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            break;
        }

        let timeout = Timespec {
            tv_sec: 0,
            tv_nsec: remaining.subsec_nanos().into(),
        };
        match poll(&mut fds, Some(&timeout)) {
            Ok(0) => break,
            Ok(_) => {}
            Err(rustix::io::Errno::INTR) => continue,
            Err(err) => return Err(err.into()),
        }
        let len = match rustix::io::read(&input, &mut buffer[..]) {
            Ok(0) => break,
            Ok(len) => len,
            Err(rustix::io::Errno::INTR) => continue,
            Err(err) => return Err(err.into()),
        };

        response.extend_from_slice(&buffer[..len]);
        if device_attributes(&response).is_some() {
            break;
        }
    }

    Ok(parse(&response, graphics_id))
}

#[cfg(windows)]
pub(super) fn query(_: &mut impl Write, _: Option<u32>, _: bool) -> io::Result<Capabilities> {
    // Crossterm reads true press/release events from the Windows console.
    Ok(Capabilities {
        keyboard: true,
        ..Capabilities::default()
    })
}

#[cfg(any(unix, test))]
fn device_attributes(response: &[u8]) -> Option<&[u8]> {
    response
        .split(|&byte| byte == b'\x1b')
        .find_map(|part| csi_fields(part, b'c'))
}

#[cfg(any(unix, test))]
fn csi_fields(part: &[u8], terminator: u8) -> Option<&[u8]> {
    let fields = part.strip_prefix(b"[?")?;
    let end = fields
        .iter()
        .position(|byte| !byte.is_ascii_digit() && *byte != b';')?;

    (end != 0 && fields[end] == terminator).then_some(&fields[..end])
}

#[cfg(any(unix, test))]
fn parse(response: &[u8], graphics_id: Option<u32>) -> Capabilities {
    let kitty = graphics_id.is_some_and(|id| {
        let reply = format!("\x1b_Gi={id};OK\x1b\\");
        response
            .windows(reply.len())
            .any(|part| part == reply.as_bytes())
    });

    Capabilities {
        keyboard: response
            .split(|&byte| byte == b'\x1b')
            .any(|part| csi_fields(part, b'u').is_some()),
        kitty,
        sixel: device_attributes(response).is_some_and(|params| {
            params
                .split(|&byte| byte == b';')
                .any(|param| param == b"4")
        }),
        cell_pixels: response
            .split(|&byte| byte == b'\x1b')
            .find_map(parse_cell_pixels),
    }
}

#[cfg(any(unix, test))]
fn parse_cell_pixels(part: &[u8]) -> Option<(usize, usize)> {
    let report = part.strip_prefix(b"[6;")?;
    let end = report
        .iter()
        .position(|byte| !byte.is_ascii_digit() && *byte != b';')?;
    if report[end] != b't' {
        return None;
    }

    let (height, width) = std::str::from_utf8(&report[..end]).ok()?.split_once(';')?;
    let (width, height) = (width.parse::<u16>().ok()?, height.parse::<u16>().ok()?);
    (width != 0 && height != 0).then_some((usize::from(width), usize::from(height)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn graphics_and_keyboard_capabilities_are_independent() {
        let caps = parse(b"\x1b_Gi=42;OK\x1b\\\x1b[?62;4;22c", Some(42));
        assert!(caps.kitty && caps.sixel && !caps.keyboard);
        let caps = parse(b"\x1b_Gi=41;OK\x1b\\\x1b[?0u\x1b[?62;24c", Some(42));
        assert!(!caps.kitty && !caps.sixel && caps.keyboard);
        assert!(device_attributes(b"\x1b[?62;4").is_none());
    }

    #[test]
    fn window_report_supplies_cell_pixels_without_pty_geometry() {
        let caps = parse(b"\x1b[6;20;10t\x1b[?62;4c", None);
        assert_eq!(caps.cell_pixels, Some((10, 20)));
        assert_eq!(parse(b"\x1b[6;0;10t", None).cell_pixels, None);
        assert_eq!(parse(b"\x1b[6;20;10", None).cell_pixels, None);
    }
}
