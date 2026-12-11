// SPDX-License-Identifier: Unlicense

use clap::ValueEnum;

#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub(crate) enum AudioBackend {
    Sdl3,
    Cpal,
}

impl AudioBackend {
    pub(crate) fn resolve(requested: Option<Self>) -> Result<Self, &'static str> {
        let backend = if let Some(backend) = requested {
            backend
        } else if cfg!(feature = "sdl3-audio") {
            Self::Sdl3
        } else if cfg!(feature = "cpal-audio") {
            Self::Cpal
        } else {
            return Err(
                "--audio requires a build with --features sdl3-audio or --features cpal-audio",
            );
        };
        match backend {
            Self::Sdl3 if cfg!(feature = "sdl3-audio") => Ok(backend),
            Self::Cpal if cfg!(feature = "cpal-audio") => Ok(backend),
            _ => Err(backend.feature_error()),
        }
    }

    pub(crate) fn feature_error(self) -> &'static str {
        match self {
            Self::Sdl3 => "the SDL3 audio backend requires a build with --features sdl3-audio",
            Self::Cpal => "the CPAL audio backend requires a build with --features cpal-audio",
        }
    }
}
