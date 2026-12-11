// SPDX-License-Identifier: Unlicense

mod render;

use egui_sdl3::egui::{self, Color32, ColorImage, Pos2, Rect, Response, Stroke};
use super_rust_boy_core::{GameBoy, LCD_HEIGHT, LCD_WIDTH, PpuView};

use render::{
    MAP_CELLS, OAM_CELLS, RAW_COLORS, Sprite, TILE_CELLS, colors, map_image, map_tile,
    sprite_image, tile_image,
};

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Page {
    #[default]
    Map,
    Tiles,
    Sprites,
    Palettes,
    Registers,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Map {
    #[default]
    Background,
    Window,
    Low,
    High,
}

#[derive(Default)]
pub(super) struct PpuInspector {
    page: Page,
    map: Map,
    zoom_map: bool,
    show_map_grid: bool,
    tile_bank: usize,
    tile_palette: Option<u8>,
    map_cell: [u8; 2],
    tile_cell: [u8; 2],
    sprite_cell: [u8; 2],
    image: Option<(egui::TextureHandle, ColorImage)>,
}

impl PpuInspector {
    pub(super) fn release_texture(&mut self) {
        self.image = None;
    }

    pub(super) fn show(&mut self, ui: &mut egui::Ui, gb: &GameBoy) {
        ui.horizontal_wrapped(|ui| {
            for (page, label) in [
                (Page::Map, "BG / Window Map"),
                (Page::Tiles, "Tiles"),
                (Page::Sprites, "Sprites (OAM)"),
                (Page::Palettes, "Palettes"),
                (Page::Registers, "Registers"),
            ] {
                ui.selectable_value(&mut self.page, page, label);
            }
        });

        ui.separator();
        let ppu = gb.inspect_ppu();
        let lcdc = gb.peek(0xff40);
        ui.small(format!(
            "{}  ·  Line {} · Dot {}",
            if ppu.native_cgb() {
                "Native CGB"
            } else if ppu.vram_bank(1).is_some() {
                "CGB compatibility"
            } else {
                "Monochrome"
            },
            ppu.scanline(),
            ppu.dot()
        ));

        match self.page {
            Page::Map => self.map(ui, gb, &ppu, lcdc),
            Page::Tiles => self.tiles(ui, &ppu),
            Page::Sprites => self.sprites(ui, &ppu, lcdc),
            Page::Palettes => palettes(ui, &ppu),
            Page::Registers => registers(ui, gb, &ppu),
        }
    }

    fn map(&mut self, ui: &mut egui::Ui, gb: &GameBoy, ppu: &PpuView<'_>, lcdc: u8) {
        ui.horizontal_wrapped(|ui| {
            for (map, label) in [
                (Map::Background, "Background"),
                (Map::Window, "Window"),
                (Map::Low, "$9800"),
                (Map::High, "$9C00"),
            ] {
                ui.selectable_value(&mut self.map, map, label);
            }
            ui.checkbox(&mut self.zoom_map, "2×");
            ui.checkbox(&mut self.show_map_grid, "Grid");
        });
        let high = match self.map {
            Map::Background => lcdc & 0x08 != 0,
            Map::Window => lcdc & 0x40 != 0,
            Map::Low => false,
            Map::High => true,
        };
        let base = if high { 0x9c00 } else { 0x9800 };
        let unsigned = lcdc & 0x10 != 0;

        ui.small(format!(
            "${base:04X}  ·  {} tile IDs  ·  Live VRAM",
            if unsigned { "Unsigned" } else { "Signed" },
        ));

        let scale = if self.zoom_map { 2. } else { 1. };
        let response = show_image(&mut self.image, ui, map_image(ppu, base, unsigned), scale);
        if self.show_map_grid {
            map_grid(ui, response.rect);
        }

        if self.map == Map::Background {
            viewport_outline(ui, response.rect, gb.peek(0xff43), gb.peek(0xff42));
        }

        let cell = select_cell(ui, response, MAP_CELLS, &mut self.map_cell);
        let tile = map_tile(ppu, base, unsigned, cell);
        ui.monospace(format!(
            "({:02}, {:02})  Map ${:04X}  ID {:02X}  Tile {}:${:04X}",
            cell[0],
            cell[1],
            tile.address,
            tile.number,
            tile.bank(),
            0x8000 + tile.index * 16,
        ));

        if ppu.native_cgb() {
            ui.monospace(format!(
                "Attributes {:02X}  BG palette {}{}",
                tile.flags,
                tile.palette(),
                flag_labels(tile.flags)
            ));
        }
    }

    fn tiles(&mut self, ui: &mut egui::Ui, ppu: &PpuView<'_>) {
        if ppu.vram_bank(self.tile_bank).is_none() {
            self.tile_bank = 0;
        }
        if self
            .tile_palette
            .is_some_and(|index| ppu.background_palette(index).is_none())
        {
            self.tile_palette = None;
        }

        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut self.tile_bank, 0, "Bank 0");
            if ppu.vram_bank(1).is_some() {
                ui.selectable_value(&mut self.tile_bank, 1, "Bank 1");
            }

            let label = self
                .tile_palette
                .map_or_else(|| "Raw shades".into(), |index| format!("BG {index}"));
            egui::ComboBox::from_id_salt("tile-preview-palette")
                .selected_text(label)
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.tile_palette, None, "Raw shades");
                    for index in 0..8 {
                        if ppu.background_palette(index).is_some() {
                            ui.selectable_value(
                                &mut self.tile_palette,
                                Some(index),
                                format!("BG {index}"),
                            );
                        }
                    }
                });
        });
        let palette = self
            .tile_palette
            .and_then(|index| ppu.background_palette(index))
            .map_or(RAW_COLORS, colors);
        let response = show_image(
            &mut self.image,
            ui,
            tile_image(ppu, self.tile_bank, palette),
            2.,
        );
        let [x, y] = select_cell(ui, response, TILE_CELLS, &mut self.tile_cell);
        let tile = usize::from(y) * 16 + usize::from(x);
        let id = if tile < 256 {
            format!("${tile:02X}")
        } else {
            "—".into()
        };
        let signed = if tile >= 128 {
            format!("${:02X}", (tile + 128) & 0xff)
        } else {
            "—".into()
        };

        ui.monospace(format!(
            "Tile {tile:03}  {}:${:04X}  Unsigned ID {id}  Signed ID {signed}",
            self.tile_bank,
            0x8000 + tile * 16,
        ));
    }

    fn sprites(&mut self, ui: &mut egui::Ui, ppu: &PpuView<'_>, lcdc: u8) {
        let height = if lcdc & 4 == 0 { 8 } else { 16 };
        ui.small(format!(
            "40 OAM entries  ·  8×{height}  ·  Objects {}  ·  Checkerboard is transparent",
            if lcdc & 2 == 0 { "disabled" } else { "enabled" },
        ));
        let response = show_image(&mut self.image, ui, sprite_image(ppu, height), 4.);
        let [x, y] = select_cell(ui, response, OAM_CELLS, &mut self.sprite_cell);
        let index = y * 8 + x;
        let sprite = Sprite::new(ppu, index, height);
        let (x, y) = sprite.position();
        let [raw_y, raw_x, tile, flags] = sprite.bytes;
        ui.monospace(format!(
            "#{index:02}  OAM ${:04X}  Raw {raw_y:02X} {raw_x:02X} {tile:02X} {flags:02X}",
            0xfe00 + u16::from(index) * 4,
        ));
        ui.monospace(format!(
            "Screen ({x}, {y})  Tile {:02X}  Bank {}  OBJ palette {}{}",
            sprite.tile(),
            sprite.bank,
            sprite.palette,
            flag_labels(flags)
        ));
    }
}

fn show_image(
    cache: &mut Option<(egui::TextureHandle, ColorImage)>,
    ui: &mut egui::Ui,
    image: ColorImage,
    max_scale: f32,
) -> Response {
    let texture = match cache {
        Some((texture, previous)) => {
            if previous != &image {
                texture.set(image.clone(), egui::TextureOptions::NEAREST);
                *previous = image;
            }
            texture
        }
        None => {
            let texture =
                ui.ctx()
                    .load_texture("ppu-preview", image.clone(), egui::TextureOptions::NEAREST);
            &mut cache.insert((texture, image)).0
        }
    };
    let size = texture.size_vec2();
    let scale = (ui.available_width() / size.x).floor().clamp(1., max_scale);

    ui.add(egui::Image::from_texture((texture.id(), size * scale)).sense(egui::Sense::click()))
}

fn select_cell(
    ui: &egui::Ui,
    response: Response,
    dims: [u8; 2],
    selected: &mut [u8; 2],
) -> [u8; 2] {
    let rect = response.rect;
    let step = cell_size(rect, dims);
    let cell_rect = |[x, y]: [u8; 2]| {
        Rect::from_min_size(
            rect.min + egui::vec2(f32::from(x) * step.x, f32::from(y) * step.y),
            step,
        )
    };
    let hovered = response.hover_pos().and_then(|pos| {
        // Work in cell rectangles so the right/bottom edge cannot select a
        // column or row outside the data.
        let x = (0..dims[0]).find(|&x| pos.x <= cell_rect([x, 0]).right())?;
        let y = (0..dims[1]).find(|&y| pos.y <= cell_rect([0, y]).bottom())?;
        Some([x, y])
    });

    if response.clicked()
        && let Some(cell) = hovered
    {
        *selected = cell;
    }

    let paint = ui.painter().with_clip_rect(rect);
    if let Some(cell) = hovered {
        paint.rect_stroke(
            cell_rect(cell),
            0.,
            Stroke::new(1.0_f32, Color32::WHITE),
            egui::StrokeKind::Inside,
        );
    }

    paint.rect_stroke(
        cell_rect(*selected),
        0.,
        Stroke::new(2.0_f32, Color32::YELLOW),
        egui::StrokeKind::Inside,
    );

    hovered.unwrap_or(*selected)
}

fn cell_size(rect: Rect, [columns, rows]: [u8; 2]) -> egui::Vec2 {
    egui::vec2(
        rect.width() / f32::from(columns),
        rect.height() / f32::from(rows),
    )
}

fn map_grid(ui: &egui::Ui, rect: Rect) {
    let paint = ui.painter().with_clip_rect(rect);
    let stroke = Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(120, 120, 120, 192));
    let step = cell_size(rect, MAP_CELLS);
    for column in 1..MAP_CELLS[0] {
        paint.vline(
            rect.left() + f32::from(column) * step.x,
            rect.y_range(),
            stroke,
        );
    }

    for row in 1..MAP_CELLS[1] {
        paint.hline(rect.x_range(), rect.top() + f32::from(row) * step.y, stroke);
    }
}

fn viewport_outline(ui: &egui::Ui, rect: Rect, scx: u8, scy: u8) {
    let stroke = Stroke::new(1.0_f32, Color32::from_rgb(80, 220, 255));
    let paint = ui.painter().with_clip_rect(rect);
    let point = |x: i16, y: i16| {
        Pos2::new(
            rect.left() + f32::from(x) * rect.width() / 256.,
            rect.top() + f32::from(y) * rect.height() / 256.,
        )
    };
    let x = i16::from(scx);
    let y = i16::from(scy);
    let w = i16::try_from(LCD_WIDTH).unwrap_or_else(|_| unreachable!());
    let h = i16::try_from(LCD_HEIGHT).unwrap_or_else(|_| unreachable!());
    // Wrap on the map like the LCD does. Clipping each translated outline
    // avoids drawing a false border along a seam.
    for dy in [0, -256] {
        for dx in [0, -256] {
            paint.rect_stroke(
                Rect::from_min_max(point(x + dx, y + dy), point(x + dx + w, y + dy + h)),
                0.,
                stroke,
                egui::StrokeKind::Inside,
            );
        }
    }
}

fn flag_labels(flags: u8) -> String {
    let mut labels = String::new();
    for (bit, label) in [
        (0x20, "  X flip"),
        (0x40, "  Y flip"),
        (0x80, "  BG priority"),
    ] {
        if flags & bit != 0 {
            labels.push_str(label);
        }
    }

    labels
}

fn palettes(ui: &mut egui::Ui, ppu: &PpuView<'_>) {
    for (label, object) in [("Background", false), ("Objects", true)] {
        ui.strong(label);
        for index in 0..8 {
            let palette = if object {
                ppu.object_palette(index)
            } else {
                ppu.background_palette(index)
            };

            if let Some(palette) = palette {
                ui.horizontal(|ui| {
                    ui.monospace(format!("{} {index}", if object { "OBJ" } else { "BG " }));
                    for (index, color) in colors(palette).into_iter().enumerate() {
                        let (rect, response) =
                            ui.allocate_exact_size(egui::vec2(36., 20.), egui::Sense::hover());
                        ui.painter().rect_filled(rect, 2., color);
                        response.on_hover_text(format!(
                            "Index {index}{}  #{:02X}{:02X}{:02X}",
                            if object && index == 0 {
                                " (transparent)"
                            } else {
                                ""
                            },
                            color.r(),
                            color.g(),
                            color.b()
                        ));
                    }
                });
            }
        }

        ui.separator();
    }
}

fn registers(ui: &mut egui::Ui, gb: &GameBoy, ppu: &PpuView<'_>) {
    let stat = gb.peek(0xff41);
    let lcdc = gb.peek(0xff40);
    let mode = ["HBlank", "VBlank", "OAM scan", "Pixel transfer"][usize::from(stat & 3)];
    ui.strong(if lcdc & 0x80 == 0 { "LCD off" } else { mode });
    egui::Grid::new("ppu-registers")
        .striped(true)
        .show(ui, |ui| {
            for (name, address) in [
                ("LCDC", 0xff40),
                ("STAT", 0xff41),
                ("SCY", 0xff42),
                ("SCX", 0xff43),
                ("LY", 0xff44),
                ("LYC", 0xff45),
                ("DMA", 0xff46),
                ("BGP", 0xff47),
                ("OBP0", 0xff48),
                ("OBP1", 0xff49),
                ("WY", 0xff4a),
                ("WX", 0xff4b),
            ]
            .into_iter()
            .chain(
                [
                    ("VBK", 0xff4f),
                    ("BGPI", 0xff68),
                    ("BGPD", 0xff69),
                    ("OBPI", 0xff6a),
                    ("OBPD", 0xff6b),
                    ("OPRI", 0xff6c),
                ]
                .into_iter()
                .filter(|_| ppu.vram_bank(1).is_some()),
            ) {
                ui.monospace(name);
                ui.monospace(format!("${address:04X}"));
                ui.monospace(format!("${:02X}", gb.peek(address)));
                ui.end_row();
            }
        });
}
