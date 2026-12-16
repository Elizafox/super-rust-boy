// SPDX-License-Identifier: Unlicense

#[cfg(unix)]
mod audio_socket;
mod input;
mod network;
mod probe;
mod render;
#[cfg(unix)]
mod socket;

#[cfg(unix)]
use std::path::PathBuf;

use std::error::Error;
use std::io::{self, IsTerminal, Write};
use std::num::NonZeroU32;
use std::time::{Duration, Instant};

use crossterm::cursor::{Hide, Show};
use crossterm::event::{
    self, DisableFocusChange, EnableFocusChange, Event, KeyboardEnhancementFlags,
    PopKeyboardEnhancementFlags, PushKeyboardEnhancementFlags,
};
use crossterm::execute;
use crossterm::terminal::{
    self, DisableLineWrap, EnableLineWrap, EnterAlternateScreen, LeaveAlternateScreen,
};
use super_rust_boy_core::GameBoy;

use crate::{
    Options,
    audio_backend::AudioBackend,
    clock::WallClock,
    display_filter::DisplayFilter,
    game,
    link::{Kind, Status},
    speed::{NORMAL_SPEED, SpeedControl, SpeedSettings},
};
#[cfg(any(feature = "sdl3-audio", feature = "cpal-audio"))]
use crate::{clock::BURST_TICKS, playback::Playback};

#[cfg(any(unix, feature = "sdl3-audio", feature = "cpal-audio"))]
use crate::audio_backend::OutputMix;

use self::input::{Input, SpeedKey};
use self::render::{Legend, Picture, Renderer, Video, Viewport};

pub(crate) use self::network::LinkOptions;
pub(crate) use self::render::{Position, RendererChoice};

const IDLE: Duration = Duration::from_millis(1);
const DRAW_INTERVAL: Duration = Duration::from_micros(16_000);

pub(super) struct Settings {
    pub(super) link: LinkOptions,
    pub(super) renderer: RendererChoice,
    pub(super) color_depth: graphitty::ColourDepth,
    pub(super) partial_updates: bool,
    pub(super) scale: u8,
    pub(super) position: Position,
    pub(super) filter: DisplayFilter,
    pub(super) audio: bool,
    #[cfg(unix)]
    pub(super) audio_socket: Option<PathBuf>,
    #[cfg(any(unix, feature = "sdl3-audio", feature = "cpal-audio"))]
    pub(super) mix: OutputMix,
    pub(super) speed: SpeedSettings,
}

pub(super) fn run(
    options: &Options,
    limit: Option<u64>,
    settings: &Settings,
) -> Result<(), Box<dyn Error>> {
    let backend = settings
        .audio
        .then(|| AudioBackend::resolve(options.audio_backend))
        .transpose()?;
    #[cfg(not(any(feature = "sdl3-audio", feature = "cpal-audio")))]
    debug_assert!(
        backend.is_none(),
        "feature availability was checked before loading"
    );
    if !(io::stdin().is_terminal() && io::stdout().is_terminal()) {
        return Err("--terminal requires interactive terminal input and output".into());
    }
    let rom = options
        .rom
        .as_deref()
        .ok_or("terminal mode requires a ROM")?;
    let cart = game::load_cartridge(rom)?;
    let model = options.model.unwrap_or_else(|| cart.default_model());
    let mut game = game::Game::start(
        cart,
        rom,
        options.save.as_deref(),
        model,
        &options.boot,
        options.model_compatibility,
        true,
    )?;

    game.set_sgb_border(options.sgb_border);

    #[cfg(any(feature = "sdl3-audio", feature = "cpal-audio"))]
    let mut audio = if let Some(backend) = backend {
        game.gb.set_audio_enabled(true);
        Some(Playback::open(backend)?)
    } else {
        None
    };
    #[cfg(unix)]
    let mut socket = settings
        .audio_socket
        .as_deref()
        .map(audio_socket::Output::connect)
        .transpose()?;
    #[cfg(unix)]
    if socket.is_some() {
        game.gb.set_audio_enabled(true);
    }

    // Reserve our own Kitty IDs so cleanup cannot delete unrelated images.
    let id = NonZeroU32::new(std::process::id() | 0x8000_0000)
        .ok_or_else(|| io::Error::other("invalid terminal image ID"))?;
    let (mut screen, caps) = Screen::enter(settings.renderer, id)?;
    let renderer = Renderer {
        backend: settings
            .renderer
            .select(&caps.graphics, settings.color_depth),
        color_depth: settings.color_depth,
        partial_updates: settings.partial_updates,
        image_id: id.get(),
    };
    let video = Video::start(
        renderer,
        settings.scale,
        settings.position,
        caps.graphics.cell_metrics,
        settings.filter,
    )?;
    let result = play(
        &mut game.gb,
        limit,
        caps.keyboard,
        &video,
        settings,
        #[cfg(any(feature = "sdl3-audio", feature = "cpal-audio"))]
        &mut audio,
        #[cfg(unix)]
        &mut socket,
    );
    let drawn = video.finish();
    let restored = screen.restore();
    #[cfg(unix)]
    if let Some(error) = socket.and_then(|output| output.error) {
        eprintln!("Audio socket stopped streaming: {error}");
    }

    // Prefer the worker's underlying I/O error over a disconnected queue.
    drawn?;
    if let Some((kind, error)) = result? {
        eprintln!("{} disconnected: {error}", kind.name());
    }
    restored?;
    game.store()?;

    Ok(())
}

fn play(
    gb: &mut GameBoy,
    mut remaining: Option<u64>,
    releases: bool,
    video: &Video,
    settings: &Settings,
    #[cfg(any(feature = "sdl3-audio", feature = "cpal-audio"))] audio: &mut Option<Playback>,
    #[cfg(unix)] socket: &mut Option<audio_socket::Output>,
) -> Result<Option<(Kind, io::Error)>, Box<dyn Error>> {
    let mut network = settings.link.open(gb)?;
    let mut input = Input::new(releases);
    let mut speed = SpeedControl::new(settings.speed);
    let mut applied_speed = NORMAL_SPEED;
    let mut viewport = Viewport::read()?;
    let mut last_picture = None;
    let mut next_draw = Instant::now();
    let mut clock = WallClock::new(next_draw, gb.tick());
    let mut wait = Duration::ZERO;
    loop {
        if video.is_finished() {
            return Err("terminal renderer stopped".into());
        }

        if event::poll(wait)? {
            // Bound input work per burst even under keyboard auto-repeat.
            for _ in 0..32 {
                match event::read()? {
                    Event::Key(key) if input::quit(key) => return Ok(network.error),
                    Event::Key(key) => {
                        let now = Instant::now();
                        match input.speed_key(key, now) {
                            Some(_) if network.link.attached() => {}
                            Some(SpeedKey::Step { faster }) => speed.step_base(faster),
                            Some(SpeedKey::Boost(start)) => speed.press(start),
                            Some(SpeedKey::ReleaseBoost) => speed.release(),
                            None => {
                                if let Some(button) = input.key(key, now, gb.tick()) {
                                    gb.set_button(button, true);
                                }
                            }
                        }
                    }
                    Event::FocusLost => {
                        input.clear(|button| gb.set_button(button, false));
                        speed.release();
                    }
                    Event::Resize(..) => {
                        viewport = Viewport::read()?;
                        last_picture = None;
                    }
                    _ => {}
                }

                if !event::poll(Duration::ZERO)? {
                    break;
                }
            }
        }
        let attached = network.link.attached();
        network.poll(gb)?;
        let now = Instant::now();
        if attached != network.link.attached() {
            speed.release();
            clock = WallClock::new(now, gb.tick());
        }
        input.expire(now, gb.tick(), |button| gb.set_button(button, false));
        if input.boost_expired(now) {
            speed.release();
        }

        speed.expire(now);
        let effective_speed = speed.playback_speed(network.link.attached());
        if now >= next_draw || remaining == Some(0) {
            let picture = Picture::visible(gb);
            let legend = Legend {
                link: network.status(),
                speed: effective_speed,
                boost: speed.settings.boost,
                boost_ms: speed.settings.boost_ms,
            };
            let number = (picture.serial(), legend);
            if last_picture != Some(number) {
                video.submit(picture, viewport, legend)?;
                last_picture = Some(number);
                next_draw = now + DRAW_INTERVAL;
            }
        }

        if remaining == Some(0) {
            return Ok(network.error);
        }
        if network.link.status() == Status::Connecting {
            wait = IDLE;
            continue;
        }

        let tick = gb.tick();
        if effective_speed != applied_speed {
            #[cfg(any(feature = "sdl3-audio", feature = "cpal-audio"))]
            if let Some(playback) = audio {
                playback.set_timing(effective_speed, None, None)?;
            }
            #[cfg(unix)]
            if let Some(output) = socket.as_mut() {
                output.reset_timing();
            }
            clock = WallClock::new(now, tick);
            applied_speed = effective_speed;
        }

        let mut wall_budget = || clock.budget(now, tick, gb.model(), effective_speed, None);
        #[cfg(any(feature = "sdl3-audio", feature = "cpal-audio"))]
        let ticks = if let Some(playback) = audio {
            if playback.ready()? { BURST_TICKS } else { 0 }
        } else {
            wall_budget()
        };

        #[cfg(not(any(feature = "sdl3-audio", feature = "cpal-audio")))]
        let ticks = wall_budget();

        wait = if ticks == 0 { IDLE } else { Duration::ZERO };
        while gb.tick() - tick < ticks && remaining != Some(0) {
            if !network.step(gb)? {
                wait = IDLE;
                break;
            }
            if let Some(count) = &mut remaining {
                *count -= 1;
            }
            #[cfg(any(feature = "sdl3-audio", feature = "cpal-audio"))]
            if let Some(playback) = audio
                && let Some(sample) = gb.take_audio_sample()
                && !playback.push_interactive(sample, settings.mix)?
            {
                wait = IDLE;
                break;
            }
            #[cfg(unix)]
            if let Some(output) = socket.as_mut()
                && output.error.is_none()
                && let Some(sample) = gb.take_audio_sample()
            {
                output.push(sample, settings.mix, effective_speed);
            }
        }
        #[cfg(unix)]
        if let Some(output) = socket.as_mut()
            && let Err(error) = output.flush()
        {
            output.error = Some(error);
            gb.set_audio_enabled(false);
        }

        if network.link.attached() && !wait.is_zero() {
            // Crossterm can round a sub-millisecond poll up to a full millisecond.
            std::thread::sleep(network.link.kind().poll_interval());
            wait = Duration::ZERO;
        }
    }
}

struct Screen {
    raw: bool,
    alternate: bool,
    keyboard: bool,
}

impl Screen {
    fn enter(choice: RendererChoice, id: NonZeroU32) -> io::Result<(Self, probe::Capabilities)> {
        terminal::enable_raw_mode()?;
        let mut screen = Self {
            raw: true,
            alternate: false,
            keyboard: false,
        };
        let mut output = io::stdout().lock();
        let caps = probe::query(&mut output, id, choice)?;
        screen.alternate = true;
        execute!(
            output,
            EnterAlternateScreen,
            DisableLineWrap,
            Hide,
            EnableFocusChange
        )?;

        if cfg!(unix) && caps.keyboard {
            screen.keyboard = true;
            execute!(
                output,
                PushKeyboardEnhancementFlags(
                    KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES
                        | KeyboardEnhancementFlags::REPORT_EVENT_TYPES
                        | KeyboardEnhancementFlags::REPORT_ALL_KEYS_AS_ESCAPE_CODES
                )
            )?;
        }

        Ok((screen, caps))
    }

    fn restore(&mut self) -> io::Result<()> {
        self.raw = false;
        let raw = terminal::disable_raw_mode();
        if !self.alternate {
            return raw;
        }

        let mut output = io::stdout().lock();
        let keyboard = if self.keyboard {
            execute!(output, PopKeyboardEnhancementFlags)
        } else {
            Ok(())
        };
        let screen = execute!(
            output,
            crossterm::style::ResetColor,
            DisableFocusChange,
            Show,
            EnableLineWrap,
            LeaveAlternateScreen
        );
        let flush = output.flush();

        raw.and(keyboard).and(screen).and(flush)
    }
}

impl Drop for Screen {
    fn drop(&mut self) {
        if self.raw {
            let _cleanup = self.restore();
        }
    }
}
