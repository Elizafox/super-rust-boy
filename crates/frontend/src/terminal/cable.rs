// SPDX-License-Identifier: Unlicense

use std::io;
use std::net::SocketAddr;
#[cfg(unix)]
use std::path::PathBuf;

use super_rust_boy_core::{CpuError, GameBoy, LinkDevice};

use crate::link::{Direction, Kind, Link, Status};

#[derive(clap::Args)]
#[group(multiple = false)]
pub(crate) struct CableOptions {
    /// Connect to a Unix stream socket carrying BGB 1.4 link packets.
    #[cfg(unix)]
    #[arg(
        long,
        value_name = "PATH",
        requires = "terminal",
        help_heading = "Terminal options"
    )]
    link_socket: Option<PathBuf>,

    /// Listen for a BGB 1.4 cable peer over TCP (e.g. 127.0.0.1:8765).
    #[arg(
        long,
        value_name = "IP:PORT",
        requires = "terminal",
        help_heading = "Terminal options"
    )]
    link_listen: Option<SocketAddr>,

    /// Connect to a BGB 1.4 cable peer over TCP. Linked play runs at 100%.
    #[arg(
        long,
        value_name = "IP:PORT",
        requires = "terminal",
        help_heading = "Terminal options"
    )]
    link_connect: Option<SocketAddr>,
}

impl CableOptions {
    pub(super) fn open(&self) -> io::Result<Cable> {
        let tcp = |direction, address| {
            Link::start(Kind::Cable, direction, address)
                .map_err(|err| io::Error::new(err.kind(), format!("BGB cable at {address}: {err}")))
        };
        let link = match self {
            #[cfg(unix)]
            Self {
                link_socket: Some(path),
                ..
            } => Link::unix(super::socket::connect_stream(path, "--link-socket", None)?)?,
            Self {
                link_listen: Some(address),
                ..
            } => tcp(Direction::Listen, *address)?,
            Self {
                link_connect: Some(address),
                ..
            } => tcp(Direction::Connect, *address)?,
            _ => Link::Disconnected,
        };
        Ok(Cable { link, error: None })
    }
}

pub(super) struct Cable {
    pub(super) link: Link,
    // Report a dropped cable after restoring the terminal, like audio errors.
    pub(super) error: Option<io::Error>,
}

impl Cable {
    pub(super) fn status(&self) -> Option<Status> {
        (self.link.active() || self.error.is_some()).then(|| self.link.status())
    }

    pub(super) fn poll(&mut self, gb: &mut GameBoy) -> io::Result<()> {
        if self.link.active()
            && let Err(error) = self.link.poll(gb, false)
        {
            // A failed outbound connection is a launch error. Once play has
            // started, keep the game and its unsaved progress alive.
            if self.link.status() == Status::Connecting
                && let Some(address) = self.link.endpoint()
            {
                return Err(io::Error::new(
                    error.kind(),
                    format!("Could not connect BGB cable to {address}: {error}"),
                ));
            }
            self.disconnect(gb, error);
        }
        Ok(())
    }

    fn disconnect(&mut self, gb: &mut GameBoy, error: io::Error) {
        self.link.disconnect(gb, LinkDevice::Disconnected);
        self.error = Some(error);
    }

    /// Only completed cycles count against the launch limit or produce audio.
    pub(super) fn step(&mut self, gb: &mut GameBoy) -> Result<bool, CpuError> {
        if !self.link.attached() {
            gb.step_machine_cycle()?;
            return Ok(true);
        }
        match self.link.before_cycle(gb) {
            Ok(true) => {
                self.link.after_cycle(gb.step_machine_cycle()?);
                Ok(true)
            }
            Ok(false) => Ok(false),
            Err(error) => {
                self.disconnect(gb, error);
                Ok(false)
            }
        }
    }
}
