// SPDX-License-Identifier: Unlicense

#[cfg(test)]
#[path = "../tests/support/battery_rom.rs"]
mod battery_rom;
mod camera;
mod cheats;
mod debugger;
mod dialog;
mod gamepads;
mod input;
mod link;
mod menu;
mod modal;
mod monochrome;
mod printer;
mod session;
mod settings;
mod state;
mod tilt;
mod ui_window;
mod video;
mod vsync;
mod webcam;

use std::error::Error;
use std::time::{Duration, Instant};

use egui_sdl3::sdl3;

use super_rust_boy_core::{GameBoy, HardwareModel, LinkDevice};

use crate::{
    Boot, Options,
    audio_backend::AudioBackend,
    clock::{BURST_TICKS, WallClock},
    game::load_cartridge,
    playback::Playback,
    speed::{NORMAL_SPEED, SpeedControl},
};

pub(super) use settings::PlaybackOverrides;

use self::{
    cheats::CheatWindow,
    debugger::{Debugger, DebuggerWindow, Peripherals},
    dialog::{DialogChange, FileDialog},
    input::{Command, EventTarget},
    menu::Action,
    modal::Modal,
    printer::Paper,
    session::Session,
    settings::Settings,
    video::Picture,
};

pub(super) fn run(
    options: Options,
    limit: Option<u64>,
    sound: bool,
    mut launch: PlaybackOverrides,
) -> Result<(), Box<dyn Error>> {
    let audio_backend = sound
        .then(|| AudioBackend::resolve(options.audio_backend))
        .transpose()?;
    let mut warnings = Vec::new();
    let mut settings_path = settings::path();
    let original = match settings_path.as_deref().map(Settings::load) {
        Some(Ok(settings)) => settings,
        Some(Err(error)) => {
            if let Some(path) = settings_path.take() {
                warnings.push(format!(
                    "Could not load settings from {}: {error}. Using defaults without replacing the file.",
                    path.display()
                ));
            }
            Settings::default()
        }
        None => {
            warnings.push(
                "No user configuration directory is available. Settings will not be saved.".into(),
            );
            Settings::default()
        }
    };
    let mut preferences = original.clone();
    let selection = options.model.or(preferences.model);
    let rom = options
        .rom
        .as_deref()
        .map(|path| load_cartridge(path).map(|cart| (path, cart)))
        .transpose()?;
    let model_at_launch = selection.or_else(|| rom.as_ref().map(|(_, cart)| cart.default_model()));
    let sgb_border = options.sgb_border || preferences.sgb_border;
    let boot_overrides = preferences.boot_overrides(model_at_launch, &options.boot, &mut warnings);
    let mut session = Session::new(
        rom,
        options.save,
        selection,
        options.model_compatibility,
        options.boot,
        boot_overrides,
        sgb_border,
    )?;

    session.set_real_time_rtc(preferences.real_time_rtc, Instant::now());

    let sdl = sdl3::init()?;
    let mut events = sdl.event_pump()?;
    let mut gamepads = gamepads::Gamepads::new(sdl.gamepad()?);
    let mut screen = video::Screen::open(
        &sdl.video()?,
        is_super_game_boy(session.model()) || sgb_border,
    )?;

    if !warnings.is_empty() {
        screen.report_error(&warnings.join("\n"));
    }

    let save_preferences = |preferences: &Settings, screen: &video::Screen| {
        if *preferences != original
            && let Some(path) = &settings_path
            && let Err(error) = preferences.store(path)
        {
            screen.report_error(&format!(
                "Could not save settings to {}: {error}",
                path.display()
            ));
        }
    };

    screen.set_title(options.rom.as_deref())?;

    let mut audio = None;
    let mut mixed_samples = Vec::new();
    let mut worker_available = true;
    let mut link_device = preferences.link_device;

    if let Some(game) = session.game_mut() {
        game.gb.set_link_device(link_device);
        audio = audio_backend.map(Playback::open).transpose()?;
        game.gb.set_audio_enabled(sound);
    }

    let mut wall = WallClock::new(Instant::now(), 0);
    let mut rom = session.game().map(|game| game.gb.cartridge_fingerprint());
    let (initial_speed, _) = preferences.playback(rom, launch);
    let mut speed = SpeedControl::new(initial_speed);
    let mut applied_speed = speed.effective();
    let mut cycles = 0;
    let mut presented = None;
    let mut redraw = true;
    let mut pending = None;
    let mut chooser = None;
    let mut action = None;
    let mut paused = false;
    let mut modal = None;
    let mut debugger = Debugger::default();
    // Keep this after the game screen so a native child is dropped first.
    let mut debug_window: Option<DebuggerWindow> = None;
    let mut cheat_window: Option<CheatWindow> = None;
    let mut mix = preferences.mix;
    let mut paper = Paper::default();
    let mut network = link::Link::default();
    let mut webcam: Option<webcam::Webcam> = None;
    let mut camera_png = None;
    let mut refresh = screen.refresh_rate();
    let mut frame_clock: Option<vsync::FrameClock> = None;
    let mut match_too_slow = false;

    loop {
        session.sync_rtc(Instant::now());
        let mut restarted = false;
        let mut preserve_buttons = false;
        let mut different_rom = false;
        let mut open_requested = None;
        let was_modal = modal.is_some();
        let mut camera_removed = false;
        while let Some(event) = pending.take().or_else(|| events.poll_event()) {
            camera_removed |= webcam::device_removed(&event);
            if vsync::display_changed(&event, screen.window().id()) {
                refresh = screen.refresh_rate();
                match_too_slow = false;
            }

            if cheat_window
                .as_ref()
                .is_some_and(|window| event.get_window_id() == Some(window.window().id()))
            {
                if let Some(window) = &mut cheat_window {
                    if matches!(input::command(&event, preferences.bindings), Command::Quit) {
                        if !matches!(chooser, Some(FileDialog::ImportCheats))
                            && window.request_close()
                        {
                            cheat_window = None;
                        }
                    } else {
                        window.on_event(event);
                    }
                }

                continue;
            }

            match input::target(
                &event,
                screen.window().id(),
                debug_window.as_ref().map(DebuggerWindow::id),
            ) {
                EventTarget::CloseDebugger => {
                    debug_window = None;
                    debugger.close();
                    continue;
                }
                EventTarget::Debugger => {
                    if let Some(window) = &mut debug_window {
                        window.on_event(event);
                    }
                    continue;
                }
                EventTarget::Ignore => continue,
                EventTarget::Game => {}
            }
            if let Some(Modal::Keyboard(controls)) = &mut modal
                && controls.on_event(&event)
            {
                redraw = true;
                continue;
            }
            let command = input::command(&event, preferences.bindings);
            let was_captured = screen.captures_keyboard();
            gamepads.on_event(
                &event,
                session.game_mut().map(|game| &mut game.gb),
                paused || was_captured || chooser.is_some() || modal.is_some() || action.is_some(),
                screen.window().has_input_focus(),
            );
            let response = screen.on_event(event);
            redraw |= response.repaint;
            let shortcuts_available = !was_captured
                && !response.consumed
                && chooser.is_none()
                && modal.is_none()
                && action.is_none();
            match command {
                Command::Escape if modal.is_some() => {
                    action.get_or_insert(Action::DismissModal);
                }
                Command::Escape if was_captured => {
                    screen.dismiss_menu();
                    redraw = true;
                }
                Command::Escape if shortcuts_available => modal = Some(Modal::Quit),
                Command::Quit => match session.store() {
                    Ok(()) => {
                        save_preferences(&preferences, &screen);
                        return Ok(());
                    }
                    Err(error) => screen.report_error(&error.to_string()),
                },
                Command::OpenRom if modal.is_none() => {
                    action.get_or_insert(Action::OpenRom);
                }
                Command::TogglePause if !was_captured && !response.consumed && modal.is_none() => {
                    action.get_or_insert(Action::TogglePause);
                }
                Command::Reset if modal.is_none() => {
                    action.get_or_insert(Action::Reset);
                }
                Command::ReleaseButtons => {
                    speed.release();
                    screen.dismiss_menu();
                    redraw = true;
                    if let Some(game) = session.game_mut() {
                        gamepads.release(&mut game.gb);
                    }
                }
                Command::Boost(false) => speed.release(),
                Command::Boost(true)
                    if shortcuts_available && !paused && session.game().is_some() =>
                {
                    speed.press(Instant::now());
                }
                Command::SpeedStep { faster } if shortcuts_available => {
                    let previous = speed.settings.base;
                    speed.step_base(faster);
                    let base = speed.settings.base;
                    if base != previous {
                        if launch.base.is_some() {
                            launch.base = Some(base);
                        } else if let Some(rom) = rom {
                            let mut overrides = preferences.game_playback(rom);
                            overrides.base = Some(base);
                            preferences.set_game_playback(rom, overrides);
                        } else {
                            preferences.speed.base = base;
                        }
                    }
                    redraw = true;
                }
                Command::Button(button, pressed) => {
                    if let Some(game) = session.game_mut() {
                        gamepads.key(
                            &mut game.gb,
                            button,
                            pressed,
                            paused
                                || was_captured
                                || response.consumed
                                || chooser.is_some()
                                || modal.is_some()
                                || action.is_some(),
                        );
                    }
                }
                Command::Tilt(direction, pressed) => {
                    if let Some(game) = session.game_mut() {
                        gamepads.tilt_key(
                            &mut game.gb,
                            direction,
                            pressed,
                            paused || !shortcuts_available,
                        );
                    }
                }
                Command::Escape
                | Command::OpenRom
                | Command::Reset
                | Command::TogglePause
                | Command::Boost(true)
                | Command::SpeedStep { .. }
                | Command::Other => {}
            }
        }
        if let Some(action) = action.take() {
            if let Some(window) = &mut debug_window {
                window.invalidate();
            }
            if !matches!(
                action,
                Action::AudioMix(_)
                    | Action::AudioMonitor(_)
                    | Action::Speed(_)
                    | Action::GameSettings(_)
                    | Action::MonochromePalette(_)
            ) {
                screen.dismiss_menu();
            }
            redraw = true;
            if chooser.is_none()
                && (modal.is_none()
                    || matches!(
                        action,
                        Action::DismissModal
                            | Action::ApplyBindings(_)
                            | Action::ConfirmQuit
                            | Action::ConfirmSavImport
                            | Action::ApplyRtc(_)
                            | Action::StartLink(..)
                            | Action::StartWebcam(..)
                    ))
            {
                match action {
                    Action::ConfirmQuit => {
                        if matches!(modal, Some(Modal::Quit)) {
                            match session.store() {
                                Ok(()) => {
                                    save_preferences(&preferences, &screen);
                                    return Ok(());
                                }
                                Err(error) => screen.report_error(&error.to_string()),
                            }
                        }
                    }
                    Action::DismissModal => modal = None,
                    Action::KeyboardControls => {
                        modal = Some(Modal::Keyboard(modal::KeyboardControls::new(
                            preferences.bindings,
                        )));
                    }
                    Action::ApplyBindings(bindings) => {
                        if matches!(modal, Some(Modal::Keyboard(_))) {
                            preferences.bindings = bindings;
                            modal = None;
                        }
                    }
                    Action::ImportSav => modal = Some(Modal::ImportSav),
                    Action::ConfirmSavImport => {
                        if matches!(modal, Some(Modal::ImportSav)) {
                            modal = None;
                            open_requested = Some(FileDialog::ImportSav);
                        }
                    }
                    Action::ExportSav => open_requested = Some(FileDialog::ExportSav),
                    Action::OpenCheats if session.game().is_some() => {
                        if let Some(window) = &mut cheat_window {
                            window.raise();
                        } else {
                            match CheatWindow::open(screen.window(), &session) {
                                Ok(window) => cheat_window = Some(window),
                                Err(error) => {
                                    screen.report_error(&format!("Could not open cheats: {error}"))
                                }
                            }
                        }
                    }
                    Action::OpenCheats => {}
                    Action::ApplyCheats => {
                        if let Some(window) = &mut cheat_window {
                            window.save(&mut session);
                        }
                    }
                    Action::ImportCheats if cheat_window.is_some() => {
                        open_requested = Some(FileDialog::ImportCheats)
                    }
                    Action::ImportCheats => {}
                    Action::CloseCheats => {
                        if cheat_window
                            .as_mut()
                            .is_some_and(CheatWindow::request_close)
                        {
                            cheat_window = None;
                        }
                    }
                    Action::DiscardCheats => cheat_window = None,
                    Action::RealTimeRtc(enabled) => {
                        session.set_real_time_rtc(enabled, Instant::now());
                        preferences.real_time_rtc = enabled;
                    }
                    Action::EditRtc => {
                        session.sync_rtc(Instant::now());
                        if let Some(time) = session.game().and_then(|game| game.gb.rtc_time()) {
                            modal = Some(Modal::Rtc(time));
                        }
                    }
                    Action::ApplyRtc(time) => {
                        session.sync_rtc(Instant::now());
                        if matches!(modal, Some(Modal::Rtc(_)))
                            && let Some(game) = session.game_mut()
                        {
                            match game.gb.set_rtc_time(time) {
                                Ok(()) => modal = None,
                                Err(error) => screen.report_error(&error.to_string()),
                            }
                        }
                    }
                    Action::TogglePause => {
                        if let Some(game) = session.game_mut() {
                            paused = !paused;
                            gamepads.release(&mut game.gb);
                            if paused {
                                speed.release();
                                if let Some(playback) = &mut audio {
                                    playback.discard_and_pause()?;
                                }
                            } else {
                                debugger.resume();
                            }
                            wall.rebase(game.gb.tick());
                        }
                    }
                    Action::OpenDebugger => {
                        speed.release();
                        debugger.open();
                        if let Some(window) = &mut debug_window {
                            window.raise();
                        }
                    }
                    Action::DebugStep(step) => {
                        if paused && let Some(game) = session.game_mut() {
                            if network.active() {
                                network.disconnect(&mut game.gb, link_device);
                            }
                            let budget = limit.map_or(u64::MAX, |limit| limit - cycles);
                            cycles += debugger.step(&mut game.gb, step, budget);
                            wall.rebase(game.gb.tick());
                        }
                    }
                    Action::DebugWrite { address, value } => {
                        if paused
                            && let Some(game) = session.game_mut()
                            && !game.gb.poke(address, value)
                        {
                            screen.report_error(&format!("Address ${address:04X} is not editable"));
                        }
                    }
                    Action::Reset => match session.reset() {
                        Ok(reset) => {
                            restarted = reset;
                            preserve_buttons = reset;
                        }
                        Err(error) => {
                            screen.report_error(&format!("Could not reset game: {error}"))
                        }
                    },
                    Action::SaveState => {
                        if let Err(error) = session.save_state() {
                            screen.report_error(&error.to_string());
                        }
                        if let Some(game) = session.game() {
                            wall.rebase(game.gb.tick());
                        }
                    }
                    Action::LoadState => match session.load_state() {
                        Ok(loaded) => {
                            restarted = loaded;
                            if loaded && let Some(game) = session.game() {
                                link_device = game.gb.link_device();
                            }
                        }
                        Err(error) => {
                            screen.report_error(&error.to_string());
                        }
                    },
                    Action::AudioMix(settings) => {
                        mix = settings;
                        preferences.mix = settings;
                    }
                    Action::DisplayFilter(choice) => {
                        preferences.filter = choice;
                    }
                    Action::MonochromePalette(palette) => {
                        preferences.monochrome_palette = palette;
                    }
                    Action::VSync(mode) => {
                        preferences.vsync = mode;
                        match_too_slow = false;
                    }
                    Action::Speed(settings) => {
                        preferences.speed = settings;
                    }
                    Action::GameSettings(overrides) => {
                        if let Some(rom) = rom {
                            preferences.set_game_playback(rom, overrides);
                        }
                    }
                    Action::LinkDevice(device) => {
                        link_device = device;
                        preferences.link_device = device;
                        if let Some(game) = session.game_mut() {
                            if network.kind() == link::Kind::Cable && network.active() {
                                network.disconnect(&mut game.gb, device);
                                wall.rebase(game.gb.tick());
                            } else {
                                game.gb.set_link_device(device);
                            }
                        }
                    }
                    Action::OpenLink(kind, direction)
                        if !network.active()
                            && session.game().is_some_and(|game| {
                                kind == link::Kind::Cable || game.gb.infrared_available()
                            }) =>
                    {
                        modal = Some(Modal::Link(
                            kind,
                            direction,
                            kind.default_address().to_owned(),
                        ));
                    }
                    Action::OpenLink(..) => {}
                    Action::StartLink(kind, direction, address)
                        if matches!(modal, Some(Modal::Link(..))) =>
                    {
                        match link::Link::start(kind, direction, address) {
                            Ok(link) => {
                                network = link;
                                modal = None;
                            }
                            Err(error) => screen.report_error(&format!(
                                "Could not open network link at {address}: {error}"
                            )),
                        }
                    }
                    Action::StartLink(..) => {}
                    Action::DisconnectLink => {
                        if let Some(game) = session.game_mut() {
                            network.disconnect(&mut game.gb, link_device);
                            wall.rebase(game.gb.tick());
                        }
                    }
                    Action::SavePrinterPng if paper.rows() != 0 => {
                        open_requested = Some(FileDialog::PrinterPng(paper.rows()));
                    }
                    Action::SavePrinterPng => {}
                    Action::ClearPrinterPaper => paper.clear(),
                    Action::ImportCameraPng => {
                        if session
                            .game()
                            .is_some_and(|game| camera::available(&game.gb))
                        {
                            open_requested = Some(FileDialog::CameraPng);
                        }
                    }
                    Action::ClearCameraInput => {
                        webcam = None;
                        camera_png = None;
                        if let Some(game) = session.game_mut() {
                            camera::clear(&mut game.gb);
                        }
                    }
                    Action::ChooseWebcam => {
                        if session
                            .game()
                            .is_some_and(|game| camera::available(&game.gb))
                        {
                            match webcam::Devices::discover(&sdl) {
                                Ok(devices) => modal = Some(Modal::Webcam(devices)),
                                Err(error) => screen.report_error(&error.to_string()),
                            }
                        }
                    }
                    Action::StartWebcam(id) => {
                        if let Some(Modal::Webcam(devices)) = &modal
                            && let Some(game) = session.game_mut()
                        {
                            match devices.open(id) {
                                Ok(active) => {
                                    camera::clear(&mut game.gb);
                                    camera_png = None;
                                    webcam = Some(active);
                                    modal = None;
                                }
                                Err(error) => screen.report_error(&error.to_string()),
                            }
                        }
                    }
                    Action::AudioMonitor(settings) => {
                        let changed = debugger.audio_monitor_channels() != settings.channels();
                        debugger.set_audio_monitor(settings);
                        if changed && let Some(game) = session.game_mut() {
                            game.gb.set_audio_monitor_channels(settings.channels());
                            if let Some(playback) = &mut audio {
                                playback.discard_and_pause()?;
                            }
                        }
                    }
                    Action::OpenRom => open_requested = Some(FileDialog::Game),
                    Action::ChooseBootFile => open_requested = Some(FileDialog::Boot),
                    Action::SgbBorder(enabled) => match session.set_sgb_border(enabled) {
                        Ok(reset) => {
                            restarted = reset;
                            preferences.sgb_border = enabled;
                        }
                        Err(error) => screen
                            .report_error(&format!("Could not switch SGB border mode: {error}")),
                    },
                    Action::BuiltinBoot => match session.select_boot(Boot::Builtin) {
                        Ok(reset) => {
                            restarted = reset;
                            preferences.set_boot_path(session.model(), None);
                        }
                        Err(error) => {
                            screen.report_error(&format!("Could not switch boot ROM: {error}"))
                        }
                    },
                    Action::Select(model) => match session.select_model(model) {
                        Ok(reset) => {
                            restarted = reset;
                            preferences.model = model;
                        }
                        Err(error) => screen
                            .report_error(&format!("Could not switch hardware model: {error}")),
                    },
                }
            }
        }
        if was_modal != modal.is_some() {
            redraw = true;
            if let Some(game) = session.game_mut() {
                wall.rebase(game.gb.tick());
                if modal.is_some() {
                    gamepads.release(&mut game.gb);
                }
            }
            if modal.is_some() {
                speed.release();
                screen.dismiss_menu();
                if let Some(playback) = &mut audio {
                    playback.discard_and_pause()?;
                }
            }
        }
        if let Some(request) = open_requested
            && chooser.is_none()
        {
            speed.release();
            screen.dismiss_menu();
            redraw = true;
            if let Some(game) = session.game_mut() {
                gamepads.release(&mut game.gb);
            }
            chooser = request.show(screen.window(), cheat_window.as_ref());
        }
        if let Some(request) = chooser
            && let Some(result) = dialog::take_result()
        {
            chooser = None;
            match request.finish(
                result,
                &mut session,
                &mut preferences,
                &paper,
                cheat_window.as_mut(),
            ) {
                Ok(Some(change)) => {
                    redraw = true;
                    match change {
                        DialogChange::GameLoaded {
                            different_rom: changed,
                        } => {
                            restarted = true;
                            different_rom = changed;
                            paused = false;
                            if changed {
                                cheat_window = None;
                            }
                        }
                        DialogChange::BootSelected { restarted: reset } => restarted |= reset,
                        DialogChange::CameraImported(path) => {
                            webcam = None;
                            camera_png = Some(path);
                        }
                        DialogChange::FileSaved => {}
                    }
                }
                Ok(None) => {}
                Err(message) => screen.report_error(&message),
            }
        }
        if restarted {
            match_too_slow = false;
            let new_rom = session.game().map(|game| game.gb.cartridge_fingerprint());
            if new_rom != rom
                || cheat_window
                    .as_ref()
                    .is_some_and(|window| !window.matches_saved(&session))
            {
                // A reset can reload a replaced cartridge or a changed sidecar.
                cheat_window = None;
            }

            rom = new_rom;
            webcam = None;
            camera_png = None;
            network = link::Link::default();
            speed.release();
            debugger.new_timeline(different_rom);
            if let Some(window) = &mut debug_window {
                window.invalidate();
            }
            if let Some(playback) = &mut audio {
                playback.discard_and_pause()?;
            } else if let Some(backend) = audio_backend {
                audio = Some(Playback::open(backend)?);
            }
            if let Some(game) = session.game_mut() {
                game.gb.set_infrared_input(false);
                game.gb.set_audio_enabled(sound);
                game.gb.set_link_device(link_device);
                game.gb
                    .set_audio_monitor_channels(debugger.audio_monitor_channels());
                if preserve_buttons {
                    gamepads.sync_buttons(&mut game.gb);
                } else {
                    gamepads.release(&mut game.gb);
                }
                wall.rebase(game.gb.tick());
            }
            screen.set_title(session.rom())?;
            redraw = true;
        }

        if let Some(active) = &mut webcam
            && let Some(game) = session.game_mut()
        {
            match active.poll(&mut game.gb, camera_removed) {
                Ok(became_live) => redraw |= became_live,
                Err(error) => {
                    webcam = None;
                    camera::clear(&mut game.gb);
                    screen.report_error(&format!("Webcam stopped: {error}"));
                    redraw = true;
                }
            }
        }

        if network.active()
            && let Some(game) = session.game_mut()
        {
            let status = network.status();
            let attached = network.attached();
            if let Err(error) =
                network.poll(&mut game.gb, paused || modal.is_some() || chooser.is_some())
            {
                disconnect_with_error(&mut network, &mut game.gb, link_device, &screen, error);
            }

            if network.attached() != attached {
                game.gb.set_link_device(
                    if network.attached() && network.kind() == link::Kind::Cable {
                        LinkDevice::Disconnected
                    } else {
                        link_device
                    },
                );
                speed.release();
                wall.rebase(game.gb.tick());
            }
            redraw |= network.status() != status;
        }

        let (configured_speed, filter) = preferences.playback(rom, launch);
        speed.settings = configured_speed;
        speed.expire(Instant::now());
        let effective_speed = if network.attached() {
            NORMAL_SPEED
        } else {
            speed.effective()
        };
        let model = session.model();
        let now = Instant::now();
        let mode = if preferences.vsync != vsync::Mode::Off
            && effective_speed == NORMAL_SPEED
            && !network.attached()
            && !paused
            && modal.is_none()
            && chooser.is_none()
            && session.game().is_some()
            && !screen.window().is_minimized()
        {
            if preferences.vsync == vsync::Mode::Match && match_too_slow {
                vsync::Mode::Native
            } else {
                preferences.vsync
            }
        } else {
            vsync::Mode::Off
        };

        let interval = screen.set_vsync(vsync::interval(mode, refresh, model))?;
        let matched = vsync::Match::new(mode, refresh, model, interval);
        let sync_changed = frame_clock.as_ref().map(|clock| clock.timing) != matched;
        if sync_changed || restarted {
            frame_clock = matched
                .zip(session.game())
                .map(|(timing, game)| vsync::FrameClock::new(timing, now, game.gb.tick()));
        }
        let native_present_period = (interval > 0 && matched.is_none())
            .then(|| Duration::from_secs_f64((1. / refresh.unwrap_or(60.)).min(0.1)));
        if let Some(playback) = &mut audio {
            playback.set_timing(
                effective_speed,
                matched.map(|timing| timing.ratio),
                native_present_period,
            )?;
        }

        if effective_speed != applied_speed || sync_changed {
            applied_speed = effective_speed;
            if let Some(game) = session.game() {
                wall.rebase(game.gb.tick());
            }
            redraw = true;
        }

        redraw |= screen.repaint_due();

        let mut budget = 0;
        let running = !paused
            && modal.is_none()
            && (chooser.is_none() || network.kind() != link::Kind::Infrared);
        let mut buffered =
            worker_available && running && audio.is_some() && effective_speed > NORMAL_SPEED;
        if let Some(game) = session.game_mut()
            && let Err(error) = game.gb.set_audio_buffered(buffered)
        {
            screen.report_error(&format!(
                "Could not start the audio worker: {error}. Continuing with synchronous playback."
            ));
            worker_available = false;
            buffered = false;
        }

        if running && let Some(game) = session.game_mut() {
            let gb = &mut game.gb;
            let ready = if let Some(audio) = &mut audio {
                audio.ready()?
            } else {
                true
            };
            budget = if !ready {
                0
            } else if let Some(clock) = &frame_clock {
                clock.budget(gb.tick())
            } else if audio.is_some() {
                BURST_TICKS
            } else {
                wall.budget(
                    Instant::now(),
                    gb.tick(),
                    model,
                    effective_speed,
                    native_present_period,
                )
            };

            let until = gb.tick() + budget;
            while gb.tick() < until && limit != Some(cycles) {
                if network.attached() {
                    match network.before_cycle(gb) {
                        Ok(true) => {}
                        Ok(false) => {
                            budget = 0;
                            break;
                        }
                        Err(error) => {
                            disconnect_with_error(&mut network, gb, link_device, &screen, error);
                            redraw = true;
                            budget = 0;
                            break;
                        }
                    }
                }

                if debugger.before_cycle(gb) {
                    paused = true;
                    break;
                }

                let start = gb.tick();
                match debugger.clock(gb) {
                    Ok(cycle) => {
                        cycles += 1;
                        if network.attached() {
                            if gb.tick() < start {
                                network.disconnect(gb, link_device);
                                redraw = true;
                            } else {
                                network.after_cycle(cycle);
                            }
                        }
                    }
                    Err(error) if debugger.active() => {
                        debugger.stop_fault(error);
                        cycles += u64::from(gb.tick() != start);
                    }
                    Err(error) => return Err(error.into()),
                }

                if debugger.stopped() {
                    paused = true;
                    break;
                }

                if !buffered
                    && let Some(audio) = &mut audio
                    && let Some(sample) = gb.take_monitored_audio_sample()
                    && !audio.push_interactive(sample, mix)?
                {
                    break;
                }
            }

            if buffered && let Some(audio) = &mut audio {
                let wait = paused
                    || budget == 0
                    || limit == Some(cycles)
                    || redraw
                    || visible_picture(gb).number() != presented;
                gb.drain_audio_batch(&mut mixed_samples, wait);
                if !paused && !mixed_samples.is_empty() {
                    audio.push_interactive_batch(&mixed_samples, mix)?;
                }
                mixed_samples.clear();
            }

            if paused {
                speed.release();
                gamepads.release(gb);
                if let Some(playback) = &mut audio {
                    playback.discard_and_pause()?;
                }
                gb.take_monitored_audio_sample();
                wall.rebase(gb.tick());
                budget = 0;
                redraw = true;
                if let Some(window) = &mut debug_window {
                    window.invalidate();
                }
            }
        }

        if let Some(game) = session.game_mut() {
            while let Some(print) = game.gb.take_printer_print() {
                match paper.append(&print) {
                    Ok(()) => redraw = true,
                    Err(error) => screen.report_error(&format!("Could not collect print: {error}")),
                }
            }
        }

        let picture = session
            .game()
            .map_or(Picture::Lcd(None), |game| visible_picture(&game.gb));
        let number = picture.number();
        let has_game = session.game().is_some();
        let matched_present = !paused
            && frame_clock
                .as_ref()
                .zip(session.game())
                .is_some_and(|(clock, game)| clock.should_present(Instant::now(), game.gb.tick()));

        // Let native pacing catch up before another blocking present.
        // At ordinary refresh rates the default audio buffer has enough
        // runway already, so only slow displays need to wait for a refill.
        let catch_up = native_present_period.is_some()
            && budget == BURST_TICKS
            && (audio.is_none()
                || native_present_period.is_some_and(|period| period > Duration::from_millis(22)));
        if matched_present
            || ((frame_clock.is_none() || paused || limit == Some(cycles))
                && !catch_up
                && (redraw || number != presented))
        {
            if redraw && let Some(window) = &mut debug_window {
                window.invalidate();
            }

            let was_captured = screen.captures_keyboard();
            if matched_present && let Some(playback) = &mut audio {
                playback.adjust_for_present()?;
            }

            let submitted = matched_present.then(Instant::now);
            action = screen.draw(
                picture,
                filter,
                menu::State {
                    model,
                    model_selection: session.model_selection(),
                    boot: session.boot(),
                    sgb_border: session.sgb_border(),
                    has_game,
                    real_time_rtc: session.real_time_rtc(),
                    has_rtc: session
                        .game()
                        .is_some_and(|game| game.gb.rtc_time().is_some()),
                    supports_sav: session.game().is_some_and(|game| game.gb.supports_sav()),
                    has_camera: session
                        .game()
                        .is_some_and(|game| camera::available(&game.gb)),
                    webcam: webcam
                        .as_ref()
                        .map(|active| (active.name.as_str(), active.live)),
                    paused,
                    audio: sound.then_some(mix),
                    filter: preferences.filter,
                    monochrome_palette: preferences.monochrome_palette,
                    vsync: preferences.vsync,
                    speed: preferences.speed,
                    game_settings: rom.map(|rom| preferences.game_playback(rom)),
                    launch,
                    effective_speed,
                    link_device,
                    network_link: network.status(),
                    network_kind: network.kind(),
                    has_infrared: session
                        .game()
                        .is_some_and(|game| game.gb.infrared_available()),
                    printer_rows: paper.rows(),
                },
                &mut modal,
            )?;

            if let Some(submitted) = submitted
                && let Some(clock) = &mut frame_clock
            {
                match_too_slow = !clock.presented(submitted, Instant::now());
                if match_too_slow {
                    eprintln!("Presentations are too slow to match refresh. Keeping native speed.");
                }
            }

            if !was_captured && screen.captures_keyboard() {
                speed.release();
                if let Some(game) = session.game_mut() {
                    gamepads.release(&mut game.gb);
                }
            }

            redraw = false;
            presented = number;
        }

        if debugger.is_open() && debug_window.is_none() {
            match DebuggerWindow::open(screen.window()) {
                Ok(window) => debug_window = Some(window),
                Err(error) => {
                    debugger.close();
                    screen.report_error(&format!("Could not open debugger: {error}"));
                }
            }
        }

        if let Some(window) = &mut debug_window {
            let host = Peripherals {
                link: Some(&network),
                paper: Some(&paper),
                webcam: webcam
                    .as_ref()
                    .map(|active| (active.name.as_str(), active.live)),
                camera_png: camera_png.as_deref(),
            };

            match window.draw_if_needed(
                &mut debugger,
                session.game().map(|game| &game.gb),
                paused,
                host,
            ) {
                Ok(Some(command)) => {
                    action.get_or_insert(command);
                }
                Ok(None) => {}
                Err(error) => {
                    debug_window = None;
                    debugger.close();
                    screen.report_error(&format!("Could not draw debugger: {error}"));
                }
            }
        }

        if let Some(window) = &mut cheat_window {
            match window.draw_if_needed(&session, chooser.is_some() || modal.is_some()) {
                Ok(Some(command)) => {
                    action.get_or_insert(command);
                }
                Ok(None) => {}
                Err(error) => {
                    cheat_window = None;
                    screen.report_error(&format!("Could not draw cheats: {error}"));
                }
            }
        }

        if limit == Some(cycles) {
            session.store()?;
            save_preferences(&preferences, &screen);
            return Ok(());
        }

        if budget == 0 && action.is_none() {
            if network.attached() && !paused && modal.is_none() && chooser.is_none() {
                // SDL's event wait is millisecond-granularity. During a link
                // wait, poll both the socket and SDL again before that.
                std::thread::sleep(network.kind().poll_interval());
                continue;
            }

            let wait_ms = if paused || !has_game || modal.is_some() {
                16
            } else {
                1
            };
            let wait = Duration::from_millis(wait_ms);
            let wait = if frame_clock.is_some() && !paused {
                // UI repaints share the matched frame; an already-due
                // repaint must not busy-spin while waiting to present.
                wait
            } else {
                screen.wait_time(wait)
            };
            let wait = debug_window
                .as_ref()
                .map_or(wait, |window| window.wait_time(wait));
            let wait = cheat_window
                .as_ref()
                .map_or(wait, |window| window.wait_time(wait));
            let wait = speed
                .boost_remaining(Instant::now())
                .map_or(wait, |remaining| remaining.min(wait));

            pending = events.wait_event_timeout(wait);
        }
    }
}

fn disconnect_with_error(
    network: &mut link::Link,
    gb: &mut GameBoy,
    accessory: LinkDevice,
    screen: &video::Screen,
    error: std::io::Error,
) {
    let kind = match network.kind() {
        link::Kind::Cable => "BGB cable",
        link::Kind::Infrared => "Network infrared",
    };
    network.disconnect(gb, accessory);
    if error.kind() == std::io::ErrorKind::UnexpectedEof {
        eprintln!("{kind} disconnected: {error}");
    } else {
        screen.report_error(&format!("{kind} disconnected: {error}"));
    }
}

fn is_super_game_boy(model: HardwareModel) -> bool {
    matches!(model, HardwareModel::Sgb | HardwareModel::Sgb2)
}

fn visible_picture(gb: &GameBoy) -> Picture<'_> {
    if let Some(frame) = gb.sgb_frame() {
        let handheld = !is_super_game_boy(gb.model());
        return Picture::Sgb {
            frame,
            border: !handheld || frame.has_border(),
            handheld,
        };
    }

    Picture::Lcd(gb.lcd_frame())
}
