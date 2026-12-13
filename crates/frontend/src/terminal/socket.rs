// SPDX-License-Identifier: Unlicense

use std::io;
use std::os::unix::net::UnixStream;
use std::path::Path;

pub(super) fn connect_stream(
    path: &Path,
    option: &str,
    send_buffer: Option<usize>,
) -> io::Result<UnixStream> {
    use rustix::io::{FdFlags, fcntl_setfd, ioctl_fionbio};
    use rustix::net::{
        AddressFamily, SocketAddrUnix, SocketType, connect, socket,
        sockopt::set_socket_send_buffer_size,
    };

    let open = || -> rustix::io::Result<UnixStream> {
        let addr = SocketAddrUnix::new(path)?;
        let fd = socket(AddressFamily::UNIX, SocketType::STREAM, None)?;
        fcntl_setfd(&fd, FdFlags::CLOEXEC)?;
        ioctl_fionbio(&fd, true)?;
        if let Some(size) = send_buffer {
            set_socket_send_buffer_size(&fd, size)?;
        }
        connect(&fd, &addr)?;
        Ok(UnixStream::from(fd))
    };
    open().map_err(|error| {
        let error = io::Error::from(error);
        io::Error::new(
            error.kind(),
            format!("{option} {}: {error}", path.display()),
        )
    })
}
