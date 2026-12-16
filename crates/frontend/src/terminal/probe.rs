// SPDX-License-Identifier: Unlicense

use std::io::{self, Write};
use std::num::NonZeroU32;

#[cfg(any(unix, test))]
use graphitty::Probe;
use graphitty::ProbeReport;

#[derive(Default)]
pub(super) struct Capabilities {
    pub(super) keyboard: bool,
    pub(super) graphics: ProbeReport,
}

#[cfg(unix)]
pub(super) fn query(
    output: &mut impl Write,
    id: NonZeroU32,
    choice: super::RendererChoice,
) -> io::Result<Capabilities> {
    use std::time::{Duration, Instant};

    use rustix::event::{PollFd, PollFlags, Timespec, poll};

    // Ask about the keyboard independently, before the final device
    // attributes query that marks the end of the terminal's replies.
    let probe = Probe::new(id);
    output.write_all(b"\x1b[?u")?;
    match choice {
        super::RendererChoice::Auto => output.write_all(&probe.queries())?,
        super::RendererChoice::Kitty | super::RendererChoice::Sixel => {
            output.write_all(b"\x1b[16t\x1b[c")?;
        }
        _ => output.write_all(b"\x1b[c")?,
    }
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
        // Even a DA reply with no feature list (e.g. VT102) ends the probe.
        if has_report(&response, b'c') {
            break;
        }
    }

    Ok(parse(probe, &response))
}

#[cfg(windows)]
pub(super) fn query(
    _: &mut impl Write,
    _: NonZeroU32,
    _: super::RendererChoice,
) -> io::Result<Capabilities> {
    // Crossterm reads true press/release events from the Windows console.
    Ok(Capabilities {
        keyboard: true,
        ..Capabilities::default()
    })
}

#[cfg(any(unix, test))]
fn parse(mut probe: Probe, response: &[u8]) -> Capabilities {
    let mut other = Vec::new();
    probe.feed(response, &mut other);
    let mut graphics = probe.finish(&mut other);
    // Keep cell dimensions within the same bounds as the PTY window size.
    graphics.cell_metrics = graphics
        .cell_metrics
        .filter(|cell| u16::try_from(cell.width).is_ok() && u16::try_from(cell.height).is_ok());
    Capabilities {
        keyboard: has_report(&other, b'u'),
        graphics,
    }
}

#[cfg(any(unix, test))]
fn has_report(response: &[u8], terminator: u8) -> bool {
    response.split(|&byte| byte == b'\x1b').any(|part| {
        let Some(fields) = part.strip_prefix(b"[?") else {
            return false;
        };
        let end = fields
            .iter()
            .position(|byte| !byte.is_ascii_digit() && *byte != b';');
        end.is_some_and(|i| i != 0 && fields[i] == terminator)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use graphitty::{CellMetrics, Support};

    fn replies(response: &[u8]) -> Capabilities {
        parse(Probe::new(42.try_into().unwrap()), response)
    }

    #[test]
    fn device_attributes_end_the_probe_even_without_a_feature_list() {
        assert!(has_report(b"\x1b[?0u\x1b[?6c", b'c'));
        assert!(!has_report(b"\x1b[?0u\x1b[?62;4", b'c'));
    }

    #[test]
    fn graphics_and_keyboard_capabilities_are_independent() {
        let caps = replies(b"\x1b_Gi=42;OK\x1b\\\x1b[?62;4;22c");
        assert_eq!(caps.graphics.kitty, Support::Supported);
        assert_eq!(caps.graphics.sixel, Support::Supported);
        assert!(!caps.keyboard);
        let caps = replies(b"\x1b_Gi=41;OK\x1b\\\x1b[?0u\x1b[?62;24c");
        assert_eq!(caps.graphics.kitty, Support::Unknown);
        assert_eq!(caps.graphics.sixel, Support::Unsupported);
        assert!(caps.keyboard);
        assert_eq!(replies(b"\x1b[?62;4").graphics.sixel, Support::Unknown);
    }

    #[test]
    fn window_report_supplies_cell_pixels_without_pty_geometry() {
        let caps = replies(b"\x1b[6;20;10t\x1b[?62;4c");
        assert_eq!(
            caps.graphics.cell_metrics,
            Some(CellMetrics {
                width: 10,
                height: 20
            })
        );
        for report in [
            b"\x1b[6;0;10t".as_slice(),
            b"\x1b[6;20;10",
            b"\x1b[6;65536;10t",
        ] {
            assert_eq!(replies(report).graphics.cell_metrics, None);
        }
    }
}
