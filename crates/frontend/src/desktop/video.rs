// SPDX-License-Identifier: Unlicense

mod display;

use std::error::Error;
use std::io;
use std::path::Path;
use std::time::Duration;

use egui_sdl3::{EventResponse, egui, sdl3};
use sdl3::{
    VideoSubsystem,
    event::Event,
    messagebox::{MessageBoxFlag, show_simple_message_box},
    pixels::PixelFormat,
    render::{FRect, Texture},
    video::Window,
};
use sdl3_sys::{
    render::{SDL_SetRenderVSync, SDL_SetTextureScaleMode},
    surface::{SDL_SCALEMODE_LINEAR, SDL_SCALEMODE_NEAREST},
    video::{SDL_GetCurrentDisplayMode, SDL_GetDisplayForWindow},
};
use super_rust_boy_core::{Frame, LCD_HEIGHT, LCD_WIDTH, SGB_HEIGHT, SGB_WIDTH, SgbFrame};

use crate::{display_filter::DisplayFilter, sdl::error as sdl_error};

use super::{
    menu::{self, Action},
    modal::Modal,
    monochrome::Palette,
    ui_window::UiWindow,
};

const INITIAL_SCALE: u32 = 3;

pub(super) enum Picture<'a> {
    Lcd(Option<&'a Frame>),
    Sgb {
        frame: &'a SgbFrame,
        border: bool,
        handheld: bool,
    },
}

impl Picture<'_> {
    pub(super) fn number(&self) -> Option<(bool, u64)> {
        match self {
            Self::Lcd(frame) => frame.map(|frame| (false, frame.number())),
            Self::Sgb { frame, border, .. } => Some((*border, frame.number())),
        }
    }
}

pub(super) struct Screen {
    ui: UiWindow,
    lcd: Texture,
    tv: Texture,
    tv_visible: bool,
    pixels: Vec<u8>,
    filter: DisplayFilter,
    panel: Option<display::LcdColors>,
    requested_interval: i32,
    vsync_interval: i32,
}

impl Screen {
    pub(super) fn open(video: &VideoSubsystem, initial_tv: bool) -> Result<Self, Box<dyn Error>> {
        let width = u32::try_from(LCD_WIDTH)?;
        let height = u32::try_from(LCD_HEIGHT)?;
        let bar = u32::from(menu::BAR_HEIGHT);
        let (tv_width, tv_height) = (u32::try_from(SGB_WIDTH)?, u32::try_from(SGB_HEIGHT)?);
        let (initial_w, initial_h) = if initial_tv {
            (tv_width * 2, tv_height * 2)
        } else {
            (width * INITIAL_SCALE, height * INITIAL_SCALE)
        };
        let mut window = video
            .window("Super Rust Boy", initial_w, initial_h + bar)
            .resizable()
            .high_pixel_density()
            .build()?;
        let (min_w, min_h) = if initial_tv {
            (tv_width, tv_height)
        } else {
            (width, height)
        };

        window.set_minimum_size(min_w, min_h + bar)?;

        let mut ui = UiWindow::new(window);
        let lcd = ui.canvas().texture_creator().create_texture_streaming(
            PixelFormat::RGB24,
            width,
            height,
        )?;
        let tv = ui.canvas().texture_creator().create_texture_streaming(
            PixelFormat::RGB24,
            tv_width,
            tv_height,
        )?;

        texture_scaling(&lcd, &tv, false)?;

        Ok(Self {
            ui,
            lcd,
            tv,
            tv_visible: initial_tv,
            pixels: vec![255; SGB_WIDTH * SGB_HEIGHT * 3],
            filter: DisplayFilter::None,
            panel: None,
            requested_interval: 0,
            vsync_interval: 0,
        })
    }

    pub(super) fn window(&self) -> &Window {
        self.ui.window()
    }

    pub(super) fn refresh_rate(&self) -> Option<f64> {
        // SAFETY: Query the live window on the SDL thread and read the
        // borrowed display mode immediately, without pumping events.
        let mode = unsafe {
            SDL_GetCurrentDisplayMode(SDL_GetDisplayForWindow(self.window().raw())).as_ref()
        }?;
        let hz = if mode.refresh_rate_numerator > 0 && mode.refresh_rate_denominator > 0 {
            f64::from(mode.refresh_rate_numerator) / f64::from(mode.refresh_rate_denominator)
        } else {
            f64::from(mode.refresh_rate)
        };

        (hz.is_finite() && hz > 0.).then_some(hz)
    }

    pub(super) fn set_vsync(&mut self, interval: i32) -> io::Result<i32> {
        if interval == self.requested_interval {
            return Ok(self.vsync_interval);
        }

        self.requested_interval = interval;
        let renderer = self.ui.canvas().raw();

        // SAFETY: Use the live renderer on the SDL thread. Drivers may
        // support standard VSync but not an interval greater than one.
        self.vsync_interval = unsafe {
            if SDL_SetRenderVSync(renderer, interval) {
                interval
            } else if interval > 1 && SDL_SetRenderVSync(renderer, 1) {
                1
            } else {
                let error = sdl_error("change desktop VSync");
                if interval == 0 || (self.vsync_interval != 0 && !SDL_SetRenderVSync(renderer, 0)) {
                    return Err(error);
                }
                self.report_error(&format!("{error}. Using unsynchronized presentation."));

                0
            }
        };

        Ok(self.vsync_interval)
    }

    pub(super) fn set_title(&mut self, rom: Option<&Path>) -> io::Result<()> {
        let title = rom.map_or_else(
            || "Super Rust Boy".to_owned(),
            |rom| {
                format!(
                    "Super Rust Boy — {}",
                    rom.file_name().unwrap_or(rom.as_os_str()).to_string_lossy()
                )
            },
        );

        self.ui
            .canvas()
            .window_mut()
            .set_title(&title)
            .map_err(io::Error::other)
    }

    pub(super) fn report_error(&self, message: &str) {
        eprintln!("{message}");
        if let Err(error) = show_simple_message_box(
            MessageBoxFlag::ERROR,
            "Super Rust Boy",
            message,
            self.window(),
        ) {
            eprintln!("{error}");
        }
    }

    pub(super) fn on_event(&mut self, event: Event) -> EventResponse {
        self.ui.on_event(event)
    }

    pub(super) fn captures_keyboard(&self) -> bool {
        self.ui.captures_keyboard()
    }

    pub(super) fn dismiss_menu(&self) {
        self.ui.dismiss_menu();
    }

    pub(super) fn repaint_due(&self) -> bool {
        self.ui.repaint_due()
    }

    pub(super) fn wait_time(&self, limit: Duration) -> Duration {
        self.ui.wait_time(limit)
    }

    pub(super) fn draw(
        &mut self,
        picture: Picture<'_>,
        filter: DisplayFilter,
        menu: menu::State<'_>,
        modal: &mut Option<Modal>,
    ) -> Result<Option<Action>, Box<dyn Error>> {
        let tv = matches!(picture, Picture::Sgb { border: true, .. });
        if tv != self.tv_visible {
            let window = self.ui.canvas().window_mut();

            let (w, h) = if tv {
                (SGB_WIDTH, SGB_HEIGHT)
            } else {
                (LCD_WIDTH, LCD_HEIGHT)
            };
            let (min_w, min_h) = (
                u32::try_from(w)?,
                u32::try_from(h)? + u32::from(menu::BAR_HEIGHT),
            );

            window.set_minimum_size(min_w, min_h)?;
            let (current_w, current_h) = window.size();
            if current_w < min_w || current_h < min_h {
                window.set_size(current_w.max(min_w), current_h.max(min_h))?;
            }

            self.tv_visible = tv;
        }
        let mut action = None;
        let mut lcd_top = 0.;
        let output = self.ui.frame(|ui| {
            menu::show(ui, menu, &mut action);
            lcd_top = ui.available_rect_before_wrap().top();
            if !menu.has_game && show_empty_screen(ui, modal.is_none()) {
                action = Some(Action::OpenRom);
            }
            if let Some(modal) = modal {
                action = modal.show(ui.ctx());
            }
        })?;

        self.ui.clear()?;
        let (width, height) = self.ui.canvas().output_size()?;
        let size = if tv {
            (SGB_WIDTH, SGB_HEIGHT)
        } else {
            (LCD_WIDTH, LCD_HEIGHT)
        };
        if menu.has_game
            && let Some(dst) =
                picture_destination(width, height, lcd_top * output.pixels_per_point, size)
        {
            if self.filter != filter {
                let linear = filter == DisplayFilter::Smooth;
                if linear != (self.filter == DisplayFilter::Smooth) {
                    texture_scaling(&self.lcd, &self.tv, linear)?;
                }
                self.panel = display::LcdColors::for_filter(filter);
                self.filter = filter;
            }
            self.draw_picture(picture, dst, menu.monochrome_palette)?;
        }

        self.ui.present(output)?;

        Ok(action)
    }

    fn draw_picture(
        &mut self,
        picture: Picture<'_>,
        dst: FRect,
        palette: Palette,
    ) -> Result<(), Box<dyn Error>> {
        let (texture, width, height, source, with_border, handheld) = match picture {
            Picture::Lcd(frame) => {
                let pixels = &mut self.pixels[..LCD_WIDTH * LCD_HEIGHT * 3];
                display::lcd_to_rgb24(
                    pixels,
                    frame.map(Frame::pixels),
                    self.panel.as_ref(),
                    palette,
                );
                (&mut self.lcd, LCD_WIDTH, LCD_HEIGHT, None, false, true)
            }
            Picture::Sgb {
                frame,
                border,
                handheld,
            } => {
                let panel = self.panel.as_ref().filter(|_| handheld);
                display::sgb_to_rgb24(&mut self.pixels, frame.pixels(), panel);
                let source = (!border).then(|| {
                    FRect::new(
                        display::LCD_LEFT as f32,
                        display::LCD_TOP as f32,
                        LCD_WIDTH as f32,
                        LCD_HEIGHT as f32,
                    )
                });
                (
                    &mut self.tv,
                    SGB_WIDTH,
                    SGB_HEIGHT,
                    source,
                    border,
                    handheld,
                )
            }
        };

        texture.update(None, &self.pixels[..width * height * 3], width * 3)?;

        let canvas = self.ui.canvas();
        canvas.copy(texture, source, dst)?;
        display::draw_grid(canvas, self.filter, dst, with_border, handheld)?;

        Ok(())
    }
}

fn show_empty_screen(ui: &mut egui::Ui, enabled: bool) -> bool {
    egui::Area::new(egui::Id::new("empty-game-screen"))
        .pivot(egui::Align2::CENTER_CENTER)
        .fixed_pos(ui.available_rect_before_wrap().center())
        .enabled(enabled)
        .show(ui.ctx(), |ui| {
            ui.vertical_centered(|ui| {
                ui.label("No ROM loaded");
                ui.button("Open ROM…").clicked()
            })
            .inner
        })
        .inner
}

fn texture_scaling(lcd: &Texture, tv: &Texture, linear: bool) -> io::Result<()> {
    let mode = if linear {
        SDL_SCALEMODE_LINEAR
    } else {
        SDL_SCALEMODE_NEAREST
    };

    // SAFETY: Both textures belong to the live renderer on this thread.
    if !unsafe {
        SDL_SetTextureScaleMode(lcd.raw(), mode) && SDL_SetTextureScaleMode(tv.raw(), mode)
    } {
        return Err(sdl_error("set LCD texture filtering"));
    }

    Ok(())
}

fn picture_destination(
    width: u32,
    height: u32,
    menu_bottom: f32,
    size: (usize, usize),
) -> Option<FRect> {
    let top = menu_bottom.ceil();
    let width = width as f32;
    let height = height as f32 - top;
    let lcd_width = size.0 as f32;
    let lcd_height = size.1 as f32;
    let scale = (width / lcd_width).min(height / lcd_height).floor();
    if scale < 1.0 {
        return None;
    }

    let w = lcd_width * scale;
    let h = lcd_height * scale;

    Some(FRect::new(
        ((width - w) / 2.0).floor(),
        top + ((height - h) / 2.0).floor(),
        w,
        h,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_screen_open_button_requests_a_rom() {
        let ctx = egui::Context::default();
        let frame = |events| {
            let mut open = false;
            let output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(480., 460.),
                    )),
                    events,
                    ..Default::default()
                },
                |ui| open |= show_empty_screen(ui, true),
            );
            (output, open)
        };
        assert!(!frame(vec![]).1);
        let (output, _) = frame(vec![]);
        let pos = output
            .shapes
            .iter()
            .find_map(|shape| match &shape.shape {
                egui::Shape::Text(text) if text.galley.text() == "Open ROM…" => {
                    Some(text.pos + text.galley.rect.center().to_vec2())
                }
                _ => None,
            })
            .unwrap();
        let button = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        assert!(!frame(vec![egui::Event::PointerMoved(pos), button(true)]).1);
        assert!(frame(vec![button(false)]).1);
    }

    #[test]
    fn lcd_uses_integer_pixels_below_the_hidpi_menu() {
        let rect = picture_destination(1001, 1003, 42.5, (LCD_WIDTH, LCD_HEIGHT)).unwrap();
        assert_eq!((rect.x, rect.y), (20., 91.));
        assert_eq!((rect.w, rect.h), (960., 864.));
        assert!(picture_destination(160, 150, 28., (LCD_WIDTH, LCD_HEIGHT)).is_none());
    }
}
