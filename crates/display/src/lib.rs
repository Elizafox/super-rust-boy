// SPDX-License-Identifier: Unlicense

//! Display profiles shared by the desktop, terminal and browser players.

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DisplayFilter {
    #[default]
    None,
    Dmg,
    Mgb,
    Mgl,
    Cgb,
    LcdGrid,
    Smooth,
}

pub const CHOICES: &[(DisplayFilter, &str, &str)] = &[
    (DisplayFilter::None, "none", "None (sharp pixels)"),
    (DisplayFilter::Dmg, "dmg", "Game Boy (DMG)"),
    (DisplayFilter::Mgb, "mgb", "Game Boy Pocket (MGB)"),
    (DisplayFilter::Mgl, "mgl", "Game Boy Light (backlit)"),
    (DisplayFilter::Cgb, "cgb", "Game Boy Color (CGB)"),
    (DisplayFilter::LcdGrid, "lcd-grid", "LCD pixel grid"),
    (DisplayFilter::Smooth, "smooth", "Smooth (bilinear)"),
];

impl DisplayFilter {
    pub fn parse(value: &str) -> Option<Self> {
        CHOICES
            .iter()
            .find_map(|&(filter, code, _)| (code == value).then_some(filter))
    }
    /// Ink for the pixel grid. Handheld panel grids do not apply to TV output.
    pub fn grid_ink(self, handheld: bool) -> Option<[u8; 4]> {
        match self {
            Self::LcdGrid => Some([0, 0, 0, 64]),
            Self::Dmg if handheld => Some([22, 39, 20, 65]),
            Self::Mgb if handheld => Some([25, 32, 26, 35]),
            Self::Mgl if handheld => Some([10, 43, 48, 40]),
            Self::Cgb if handheld => Some([14, 20, 24, 38]),
            _ => None,
        }
    }
}

pub type Shades = [Rgb; 4];
pub const GRAYSCALE: Shades = [[255; 3], [170; 3], [85; 3], [0; 3]];
pub type Rgb = [u8; 3];
pub const DMG_SHADES: [Rgb; 4] = [[173, 185, 96], [112, 132, 57], [57, 83, 36], [24, 43, 25]];
pub const MGB_SHADES: [Rgb; 4] = [[224, 227, 217], [158, 165, 155], [88, 98, 91], [30, 36, 35]];
pub const MGL_SHADES: [Rgb; 4] = [
    [172, 244, 219],
    [100, 181, 169],
    [47, 117, 116],
    [12, 48, 58],
];

pub struct LcdColors {
    shades: Shades,
    rgb555: Vec<Rgb>,
}

impl LcdColors {
    pub fn shades(&self) -> Shades {
        self.shades
    }

    pub fn rgb555(&self, color: u16) -> Rgb {
        self.rgb555[usize::from(color & 0x7fff)]
    }

    pub fn for_filter(filter: DisplayFilter) -> Option<Self> {
        let shades = match filter {
            DisplayFilter::Dmg => DMG_SHADES,
            DisplayFilter::Mgb => MGB_SHADES,
            DisplayFilter::Mgl => MGL_SHADES,
            DisplayFilter::Cgb => GRAYSCALE.map(cgb_panel),
            DisplayFilter::None | DisplayFilter::LcdGrid | DisplayFilter::Smooth => return None,
        };
        // Profile changes are infrequent. One lookup per pixel keeps the
        // conversions inexpensive while running, including RGB555 SGB frames.
        let rgb555 = (0..=0x7fff)
            .map(|color| {
                let rgb = expand_rgb555(color);
                if filter == DisplayFilter::Cgb {
                    cgb_panel(rgb)
                } else {
                    monochrome(rgb, &shades)
                }
            })
            .collect();
        Some(Self { shades, rgb555 })
    }
}

pub fn expand_rgb555(color: u16) -> Rgb {
    let expand = |component: u16| {
        let value = component.to_le_bytes()[0] & 31;
        (value << 3) | (value >> 2)
    };
    [expand(color), expand(color >> 5), expand(color >> 10)]
}

fn monochrome([r, g, b]: Rgb, palette: &[Rgb; 4]) -> Rgb {
    let luma = (54 * u16::from(r) + 183 * u16::from(g) + 19 * u16::from(b)) / 256;
    let shade = (255 - luma) * 3;
    let lo = usize::from(shade / 255);
    let hi = (lo + 1).min(3);
    let fraction = shade % 255;
    std::array::from_fn(|channel| {
        let value = (u16::from(palette[lo][channel]) * (255 - fraction)
            + u16::from(palette[hi][channel]) * fraction
            + 127)
            / 255;
        value.to_le_bytes()[0]
    })
}

fn cgb_panel(rgb: Rgb) -> Rgb {
    // A gentle RGB mix and raised black level approximate the reflective
    // Color LCD. These are presentation coefficients, not measured primaries.
    let [r, g, b] = rgb.map(u16::from);
    [
        (192 * r + 40 * g + 12 * b) / 256 + 6,
        (24 * r + 192 * g + 24 * b) / 256 + 8,
        (16 * r + 56 * g + 168 * b) / 256 + 8,
    ]
    .map(|channel| channel.to_le_bytes()[0])
}
