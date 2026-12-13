// SPDX-License-Identifier: Unlicense

use std::io;
use std::net::SocketAddr;
#[cfg(unix)]
use std::path::PathBuf;

use super_rust_boy_core::{CpuError, GameBoy, LinkDevice};

use crate::link::{Direction, Kind, Link, Status};

#[derive(clap::Args)]
#[group(multiple = false)]
pub(crate) struct LinkOptions {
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

    /// Connect to a Unix stream socket carrying Super Rust Boy CGB infrared packets.
    #[cfg(unix)]
    #[arg(
        long,
        value_name = "PATH",
        requires = "terminal",
        help_heading = "Terminal options"
    )]
    infrared_socket: Option<PathBuf>,

    /// Listen for a Super Rust Boy CGB infrared peer over TCP (e.g. 127.0.0.1:8766).
    #[arg(
        long,
        value_name = "IP:PORT",
        requires = "terminal",
        help_heading = "Terminal options"
    )]
    infrared_listen: Option<SocketAddr>,

    /// Connect to a Super Rust Boy CGB infrared peer over TCP.
    #[arg(
        long,
        value_name = "IP:PORT",
        requires = "terminal",
        help_heading = "Terminal options"
    )]
    infrared_connect: Option<SocketAddr>,
}

impl LinkOptions {
    fn open_link(&self, gb: &mut GameBoy) -> io::Result<Link> {
        #[cfg(unix)]
        for (kind, flag, path) in [
            (Kind::Cable, "--link-socket", &self.link_socket),
            (Kind::Infrared, "--infrared-socket", &self.infrared_socket),
        ] {
            if let Some(path) = path {
                kind.check_available(gb)?;
                let stream = super::socket::connect_stream(path, flag, None)?;
                return Link::attach(kind, crate::link::Stream::Unix(stream), gb);
            }
        }

        for (kind, direction, address) in [
            (Kind::Cable, Direction::Listen, self.link_listen),
            (Kind::Cable, Direction::Connect, self.link_connect),
            (Kind::Infrared, Direction::Listen, self.infrared_listen),
            (Kind::Infrared, Direction::Connect, self.infrared_connect),
        ] {
            if let Some(address) = address {
                kind.check_available(gb)?;
                return Link::start(kind, direction, address).map_err(|err| {
                    io::Error::new(err.kind(), format!("{} at {address}: {err}", kind.name()))
                });
            }
        }
        Ok(Link::Disconnected)
    }

    pub(super) fn open(&self, gb: &mut GameBoy) -> io::Result<Network> {
        Ok(Network {
            link: self.open_link(gb)?,
            error: None,
        })
    }
}

pub(super) struct Network {
    pub(super) link: Link,
    // Keep the protocol for the legend and report errors after restoring the terminal.
    pub(super) error: Option<(Kind, io::Error)>,
}

impl Network {
    pub(super) fn status(&self) -> Option<(Kind, Status)> {
        if let Some((kind, _)) = self.error {
            Some((kind, Status::Disconnected))
        } else {
            self.link
                .active()
                .then(|| (self.link.kind(), self.link.status()))
        }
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
                    format!(
                        "Could not connect {} to {address}: {error}",
                        self.link.kind().name()
                    ),
                ));
            }
            self.disconnect(gb, error);
        }
        Ok(())
    }

    fn disconnect(&mut self, gb: &mut GameBoy, error: io::Error) {
        self.error = Some((self.link.kind(), error));
        self.link.disconnect(gb, LinkDevice::Disconnected);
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
