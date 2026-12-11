// SPDX-License-Identifier: Unlicense

use std::error::Error;
use std::time::{Duration, Instant};

use egui_sdl3::sdl3::{event::Event, video::Window};
use super_rust_boy_core::GameBoy;

use crate::desktop::ui_window::UiWindow;

use super::{Action, Debugger, Peripherals};

// Don't tie register and trace updates to the game's LCD. The CPU can keep
// running with the LCD disabled, and the debugger has its own paint cadence.
const LIVE_REFRESH: Duration = Duration::from_millis(33);

pub(in crate::desktop) struct DebuggerWindow {
    ui: UiWindow,
    dirty: bool,
    last_tick: Option<u64>,
    live_refresh_at: Instant,
}

impl DebuggerWindow {
    pub(in crate::desktop) fn open(parent: &Window) -> Result<Self, Box<dyn Error>> {
        let ui = UiWindow::popout(parent, "Super Rust Boy — Debugger", (640, 560), (390, 280))?;
        Ok(Self {
            ui,
            dirty: true,
            last_tick: None,
            live_refresh_at: Instant::now(),
        })
    }

    pub(in crate::desktop) fn id(&self) -> u32 {
        self.ui.window().id()
    }

    pub(in crate::desktop) fn raise(&mut self) {
        self.ui.raise();
    }

    pub(in crate::desktop) fn invalidate(&mut self) {
        self.dirty = true;
    }

    pub(in crate::desktop) fn on_event(&mut self, event: Event) {
        self.dirty |= self.ui.on_event(event).repaint;
    }

    pub(in crate::desktop) fn wait_time(&self, limit: Duration) -> Duration {
        self.ui.wait_time(limit)
    }

    pub(in crate::desktop) fn draw_if_needed(
        &mut self,
        debugger: &mut Debugger,
        gb: Option<&GameBoy>,
        paused: bool,
        host: Peripherals<'_>,
    ) -> Result<Option<Action>, Box<dyn Error>> {
        let now = Instant::now();
        let tick = gb.map(GameBoy::tick);
        if !(self.dirty
            || self.ui.repaint_due()
            || ((tick != self.last_tick || debugger.observes_host_input(host))
                && now >= self.live_refresh_at))
        {
            return Ok(None);
        }

        let mut action = None;
        let output = self
            .ui
            .frame(|ui| debugger.show(ui, gb, paused, host, &mut action))?;

        self.ui.clear()?;
        self.ui.present(output)?;
        self.dirty = false;
        self.last_tick = tick;
        self.live_refresh_at = now + LIVE_REFRESH;

        Ok(action)
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use std::{env, process::Command};

    use egui_sdl3::sdl3::{self, event::WindowEvent};
    use sdl3_sys::{
        keyboard::SDL_TextInputActive,
        video::{SDL_GetWindowFlags, SDL_WINDOW_MODAL},
    };
    use super_rust_boy_core::{Cartridge, ROM_ONLY_SIZE};

    use crate::desktop::{input, video::Screen};

    use super::*;

    #[test]
    fn native_debugger_closes_and_reopens_independently_of_the_running_game() {
        const CHILD: &str = "SRB_TEST_OFFSCREEN_DEBUGGER";
        if env::var_os(CHILD).is_none() {
            // Isolate SDL video from other tests and keep the user's desktop
            // untouched. The offscreen driver still creates real SDL windows.
            let (_, module) = module_path!().split_once("::").unwrap();
            let name = format!(
                "{module}::native_debugger_closes_and_reopens_independently_of_the_running_game"
            );
            let result = Command::new(env::current_exe().unwrap())
                .args(["--exact", &name, "--nocapture"])
                .env(CHILD, "1")
                .env("SDL_VIDEODRIVER", "offscreen")
                .output()
                .unwrap();
            assert!(
                result.status.success()
                    && String::from_utf8_lossy(&result.stdout).contains("1 passed"),
                "offscreen debugger test failed:\n{}\n{}",
                String::from_utf8_lossy(&result.stdout),
                String::from_utf8_lossy(&result.stderr),
            );
            return;
        }

        let sdl = sdl3::init().unwrap();
        let game = Screen::open(&sdl.video().unwrap(), false).unwrap();
        let mut debug = Debugger::default();
        let mut rom = vec![0; ROM_ONLY_SIZE];
        rom[0x14d] = 0xe7;
        let mut gb = GameBoy::skip_boot(Cartridge::from_bytes(rom).unwrap()).unwrap();
        debug.breakpoints.insert(0x0102);
        debug.tab = super::super::Tab::Ppu;
        debug.open();
        let mut window = DebuggerWindow::open(game.window()).unwrap();
        let game_id = game.window().id();
        let first_debug_id = window.id();
        assert_ne!(first_debug_id, game_id);
        // SAFETY: The newly created debugger window is still live on this thread.
        let flags = unsafe { SDL_GetWindowFlags(window.ui.window().raw()) };
        assert_eq!(flags.0 & SDL_WINDOW_MODAL.0, 0);

        window
            .draw_if_needed(&mut debug, Some(&gb), false, Peripherals::default())
            .unwrap();
        let before = gb.tick();
        debug.clock(&mut gb).unwrap();
        assert!(gb.tick() > before);
        window.live_refresh_at = Instant::now();
        window
            .draw_if_needed(&mut debug, Some(&gb), false, Peripherals::default())
            .unwrap();
        assert_eq!(window.last_tick, Some(gb.tick()));

        // Exercise the SDL-to-egui text path on the native window, including
        // starting SDL text input for a focused editor and stopping on blur.
        let mut text = String::new();
        window.on_event(Event::Window {
            timestamp: 0,
            window_id: first_debug_id,
            win_event: WindowEvent::FocusGained,
        });
        window
            .ui
            .frame(|ui| {
                ui.text_edit_singleline(&mut text).request_focus();
            })
            .unwrap();
        window
            .ui
            .frame(|ui| {
                ui.text_edit_singleline(&mut text);
            })
            .unwrap();
        // SAFETY: The debugger owns this live SDL window.
        assert!(unsafe { SDL_TextInputActive(window.ui.window().raw()) });
        // SAFETY: The game owns a different live SDL window.
        assert!(!unsafe { SDL_TextInputActive(game.window().raw()) });
        window.on_event(Event::TextInput {
            timestamp: 0,
            window_id: first_debug_id,
            text: "FF40".into(),
        });
        window
            .ui
            .frame(|ui| {
                ui.text_edit_singleline(&mut text);
            })
            .unwrap();
        assert_eq!(text, "FF40");
        window.on_event(Event::Window {
            timestamp: 0,
            window_id: first_debug_id,
            win_event: WindowEvent::FocusLost,
        });
        window
            .ui
            .frame(|ui| {
                ui.text_edit_singleline(&mut text);
            })
            .unwrap();
        // SAFETY: Focus changed but the window is still live.
        assert!(!unsafe { SDL_TextInputActive(window.ui.window().raw()) });

        let close = Event::Window {
            timestamp: 0,
            window_id: first_debug_id,
            win_event: WindowEvent::CloseRequested,
        };
        assert_eq!(
            input::target(&close, game_id, Some(window.id())),
            input::EventTarget::CloseDebugger
        );
        drop(window);
        debug.close();
        assert_eq!(game.window().id(), game_id);
        assert_eq!(
            input::target(&close, game_id, None),
            input::EventTarget::Ignore
        );
        debug.clock(&mut gb).unwrap();
        assert!(debug.before_cycle(&gb)); // Hidden breakpoint reopens the debugger.
        assert!(debug.is_open());
        let mut reopened = DebuggerWindow::open(game.window()).unwrap();
        assert_ne!(reopened.id(), first_debug_id);
        reopened
            .draw_if_needed(&mut debug, Some(&gb), true, Peripherals::default())
            .unwrap();
    }
}
