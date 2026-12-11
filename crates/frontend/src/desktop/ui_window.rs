// SPDX-License-Identifier: Unlicense

use std::error::Error;
use std::io;
use std::time::{Duration, Instant};

use egui_sdl3::{EventResponse, State, canvas::Painter, egui, sdl3};
use sdl3::{event::Event, render::WindowCanvas, video::Window};
use sdl3_sys::{
    keyboard::{SDL_StartTextInput, SDL_StopTextInput, SDL_TextInputActive},
    render::{SDL_RenderClear, SDL_SetRenderDrawColor},
    video::SDL_SetWindowParent,
};

use crate::sdl::error as sdl_error;

/// One SDL window, with its own renderer, egui state, and repaint deadline.
pub(super) struct UiWindow {
    ctx: egui::Context,
    state: State,
    painter: Painter,
    repaint_at: Option<Instant>,
}

impl UiWindow {
    pub(super) fn popout(
        parent: &Window,
        title: &str,
        size: (u32, u32),
        minimum: (u32, u32),
    ) -> Result<Self, Box<dyn Error>> {
        let mut window = parent
            .subsystem()
            .window(title, size.0, size.1)
            .resizable()
            .high_pixel_density()
            .hidden()
            .build()?;
        window.set_minimum_size(minimum.0, minimum.1)?;
        // SAFETY: Both windows are live on the main SDL thread. The
        // desktop drops its popouts before their parent.
        if !unsafe { SDL_SetWindowParent(window.raw(), parent.raw()) } {
            // Backends without window parenting still support modeless popouts.
            eprintln!("{}", sdl_error("attach popout to game window"));
        }
        let mut ui = Self::new(window);
        if !ui.canvas().window_mut().show() {
            return Err(sdl_error("show popout window").into());
        }

        Ok(ui)
    }

    pub(super) fn raise(&mut self) {
        let window = self.canvas().window_mut();
        if window.is_minimized() && !window.restore() {
            eprintln!("{}", sdl_error("restore popout window"));
        }
        if !window.raise() {
            eprintln!("{}", sdl_error("raise popout window"));
        }
    }

    pub(super) fn new(window: Window) -> Self {
        let ctx = egui::Context::default();
        let state = State::new(&window, ctx.clone(), egui::ViewportId::ROOT);
        Self {
            ctx,
            state,
            painter: Painter::new(window),
            repaint_at: None,
        }
    }

    pub(super) fn window(&self) -> &Window {
        self.painter.canvas.window()
    }

    pub(super) fn canvas(&mut self) -> &mut WindowCanvas {
        &mut self.painter.canvas
    }

    pub(super) fn on_event(&mut self, mut event: Event) -> EventResponse {
        let window = self.painter.canvas.window();
        match &mut event {
            Event::MouseMotion { x, y, .. }
            | Event::MouseButtonDown { x, y, .. }
            | Event::MouseButtonUp { x, y, .. } => {
                // The bridge expects drawable coordinates and divides by pixels
                // per point. SDL mouse events are in window coordinates.
                let ratio = egui_sdl3::native_pixels_per_point(window);
                *x *= ratio;
                *y *= ratio;
            }
            _ => {}
        }

        self.state.on_event(window, &event)
    }

    pub(super) fn captures_keyboard(&self) -> bool {
        egui::Popup::is_any_open(&self.ctx) || self.ctx.egui_wants_keyboard_input()
    }

    pub(super) fn dismiss_menu(&self) {
        egui::Popup::close_all(&self.ctx);
        self.ctx.memory_mut(|memory| {
            if let Some(id) = memory.focused() {
                memory.surrender_focus(id);
            }
        });
    }

    pub(super) fn repaint_due(&self) -> bool {
        self.repaint_at.is_some_and(|time| time <= Instant::now())
    }

    pub(super) fn wait_time(&self, limit: Duration) -> Duration {
        self.repaint_at.map_or(limit, |time| {
            limit.min(time.saturating_duration_since(Instant::now()))
        })
    }

    pub(super) fn frame(
        &mut self,
        draw: impl FnMut(&mut egui::Ui),
    ) -> io::Result<egui::FullOutput> {
        let now = Instant::now();
        let input = self.state.take_egui_input();
        let focused = input.focused;
        let mut output = self.ctx.run_ui(input, draw);
        let window = self.window();
        // SDL3 only sends text events after text input is enabled on the
        // specific window. egui publishes IME state for an active text edit.
        let enable_text = focused && output.platform_output.ime.is_some();
        let raw = window.raw();
        // SAFETY: The window belongs to this live canvas on the SDL thread.
        if unsafe { SDL_TextInputActive(raw) } != enable_text {
            // SAFETY: The same window is still live on the SDL thread.
            let result = unsafe {
                if enable_text {
                    SDL_StartTextInput(raw)
                } else {
                    SDL_StopTextInput(raw)
                }
            };
            if !result {
                return Err(sdl_error("change window text input"));
            }
        }

        self.state
            .handle_platform_output(std::mem::take(&mut output.platform_output));
        self.repaint_at = output
            .viewport_output
            .get(&egui::ViewportId::ROOT)
            .and_then(|viewport| now.checked_add(viewport.repaint_delay));

        Ok(output)
    }

    pub(super) fn clear(&mut self) -> io::Result<()> {
        let renderer = self.painter.canvas.raw();
        // SAFETY: Both calls use the live renderer on this thread.
        if !unsafe { SDL_SetRenderDrawColor(renderer, 0, 0, 0, 255) && SDL_RenderClear(renderer) } {
            return Err(sdl_error("clear desktop frame"));
        }

        Ok(())
    }

    pub(super) fn present(&mut self, output: egui::FullOutput) -> io::Result<()> {
        let paint_jobs = self.ctx.tessellate(output.shapes, output.pixels_per_point);
        self.painter
            .paint_and_update_textures(output.pixels_per_point, &output.textures_delta, paint_jobs)
            .map_err(io::Error::other)?;
        if !self.painter.canvas.present() {
            return Err(sdl_error("present desktop frame"));
        }

        Ok(())
    }
}

impl Drop for UiWindow {
    fn drop(&mut self) {
        // Explicitly free egui textures before SDL destroys the renderer.
        self.painter.destroy();
    }
}
