// SPDX-License-Identifier: Unlicense

use super_rust_boy_display::GRAYSCALE;
pub(super) use super_rust_boy_display::Shades;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Preset {
    #[default]
    Default,
    Red,
    Blue,
    Custom,
}

impl Preset {
    pub(super) const CHOICES: [(Self, &str); 4] = [
        (Self::Default, "Default"),
        (Self::Red, "Pokémon Red-inspired"),
        (Self::Blue, "Pokémon Blue-inspired"),
        (Self::Custom, "Custom"),
    ];

    pub(super) fn parse(name: &str) -> Option<Self> {
        Self::CHOICES
            .into_iter()
            .map(|(preset, _)| preset)
            .find(|preset| preset.name() == name)
    }

    pub(super) const fn name(self) -> &'static str {
        match self {
            Self::Default => "default",
            Self::Red => "red",
            Self::Blue => "blue",
            Self::Custom => "custom",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Palette {
    pub(super) preset: Preset,
    pub(super) custom: Shades,
}

impl Default for Palette {
    fn default() -> Self {
        Self {
            preset: Preset::Default,
            custom: GRAYSCALE,
        }
    }
}

impl Palette {
    pub(super) fn shades(self) -> Option<Shades> {
        match self.preset {
            Preset::Default => None,
            Preset::Red => Some([
                [255, 242, 209],
                [238, 160, 112],
                [174, 64, 67],
                [55, 29, 50],
            ]),
            Preset::Blue => Some([
                [232, 251, 255],
                [126, 204, 234],
                [56, 113, 173],
                [23, 32, 70],
            ]),
            Preset::Custom => Some(self.custom),
        }
    }
}

pub(super) fn parse_custom(value: &str) -> Option<Shades> {
    let mut entries = value.split(',');
    let mut shades = [[0; 3]; 4];
    for shade in &mut shades {
        let rgb = entries.next()?.as_bytes();
        if rgb.len() != 6 || !rgb.iter().all(u8::is_ascii_hexdigit) {
            return None;
        }

        for (pair, channel) in rgb.as_chunks::<2>().0.iter().zip(shade) {
            *channel = u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok()?;
        }
    }

    entries.next().is_none().then_some(shades)
}
