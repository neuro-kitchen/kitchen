//! Plot colours. Drawing takes a [`Palette`], so plots follow the app's light or dark theme; an
//! instance keeps its colour in every chart and both themes.

use super::pixel::Pixel;
use crate::model::Ink;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Palette {
    pub dark: bool,
    pub background: Pixel,
    pub grid: Pixel,
    pub baseline: Pixel,
    /// Scale bars, axis text, medians.
    pub text: Pixel,
    /// Event ticks.
    pub marker: Pixel,
    /// The time cursor.
    pub playhead: Pixel,
    /// One colour per channel or series, cycling.
    pub channels: [Pixel; 8],
    /// Sequential colour map stops for heat maps, 0 → 1.
    pub heat: [(f32, Pixel); 5],
}

/// Categorical colours of instances (Tableau 10, readable on dark and light plots).
pub const INSTANCE_COLORS: [Pixel; 10] = [
    Pixel::rgb(78, 121, 167),
    Pixel::rgb(242, 142, 43),
    Pixel::rgb(225, 87, 89),
    Pixel::rgb(118, 183, 178),
    Pixel::rgb(89, 161, 79),
    Pixel::rgb(237, 201, 72),
    Pixel::rgb(176, 122, 161),
    Pixel::rgb(255, 157, 167),
    Pixel::rgb(156, 117, 95),
    Pixel::rgb(186, 176, 172),
];

/// How colourful instance colours are on dark plots (saturated colours glare on dark).
pub const DARK_CHROMA: f32 = 0.75;

/// `c` with `chroma` of its colourfulness: toward the grey of the same lightness.
fn muted(c: Pixel, chroma: f32) -> Pixel {
    let grey = 0.2126 * c.r as f32 + 0.7152 * c.g as f32 + 0.0722 * c.b as f32;
    let mix = |v: u8| (grey + (v as f32 - grey) * chroma).round().clamp(0.0, 255.0) as u8;
    Pixel::rgb(mix(c.r), mix(c.g), mix(c.b))
}

impl Palette {
    /// The apps' dark neutrals (no blue tint), violet → orange → yellow heat.
    pub const DARK: Palette = Palette {
        dark: true,
        background: Pixel::rgb(22, 22, 22),
        grid: Pixel::rgb(34, 34, 34),
        baseline: Pixel::rgb(42, 42, 42),
        text: Pixel::rgb(140, 140, 140),
        marker: Pixel::rgb(250, 204, 21),
        playhead: Pixel::rgb(244, 63, 94),
        channels: [
            Pixel::rgb(56, 189, 248),
            Pixel::rgb(52, 211, 153),
            Pixel::rgb(168, 85, 247),
            Pixel::rgb(251, 191, 36),
            Pixel::rgb(244, 63, 94),
            Pixel::rgb(96, 165, 250),
            Pixel::rgb(249, 115, 22),
            Pixel::rgb(45, 212, 191),
        ],
        heat: [
            (0.00, Pixel::rgb(22, 22, 22)),
            (0.25, Pixel::rgb(49, 36, 110)),
            (0.50, Pixel::rgb(150, 45, 120)),
            (0.75, Pixel::rgb(240, 110, 50)),
            (1.00, Pixel::rgb(252, 230, 90)),
        ],
    };

    /// Plain greys, white → blue heat.
    pub const LIGHT: Palette = Palette {
        dark: false,
        background: Pixel::rgb(255, 255, 255),
        grid: Pixel::rgb(236, 236, 236),
        baseline: Pixel::rgb(214, 214, 214),
        text: Pixel::rgb(96, 96, 96),
        marker: Pixel::rgb(191, 135, 0),
        playhead: Pixel::rgb(207, 34, 46),
        channels: [
            Pixel::rgb(9, 105, 218),
            Pixel::rgb(26, 127, 55),
            Pixel::rgb(130, 80, 223),
            Pixel::rgb(154, 103, 0),
            Pixel::rgb(207, 34, 46),
            Pixel::rgb(5, 80, 174),
            Pixel::rgb(188, 76, 0),
            Pixel::rgb(27, 124, 131),
        ],
        heat: [
            (0.00, Pixel::rgb(255, 255, 255)),
            (0.25, Pixel::rgb(198, 219, 239)),
            (0.50, Pixel::rgb(107, 174, 214)),
            (0.75, Pixel::rgb(33, 113, 181)),
            (1.00, Pixel::rgb(8, 48, 107)),
        ],
    };

    pub fn of(dark: bool) -> Palette {
        if dark { Palette::DARK } else { Palette::LIGHT }
    }

    pub fn channel(&self, ch: usize) -> Pixel {
        self.channels[ch % self.channels.len()]
    }

    /// Instance `i`'s colour: the same hue in both themes, muted on dark ([`DARK_CHROMA`]).
    pub fn instance(&self, i: u64) -> Pixel {
        let c = INSTANCE_COLORS[(i % INSTANCE_COLORS.len() as u64) as usize];
        if self.dark { muted(c, DARK_CHROMA) } else { c }
    }

    /// Things no instance claims.
    pub fn unsorted(&self) -> Pixel {
        if self.dark { Pixel::rgb(120, 126, 134) } else { Pixel::rgb(150, 150, 150) }
    }

    /// The colour of `ink`.
    pub fn ink(&self, ink: Ink) -> Pixel {
        match ink {
            Ink::Instance(k) => self.instance(k.0),
            Ink::Unsorted => self.unsorted(),
            Ink::Grid => self.grid,
            Ink::Text => self.text,
            Ink::Series(i) => self.instance(i as u64),
            Ink::Rgb(c) => Pixel::hex(c),
        }
    }

    /// The heat map in 256 steps: per-pixel heat colours without a search and a mix each.
    pub fn heat_table(&self) -> [Pixel; 256] {
        std::array::from_fn(|i| self.heat(i as f32 / 255.0))
    }

    /// `v` (0–1, clamped) on the heat map.
    pub fn heat(&self, v: f32) -> Pixel {
        let v = if v.is_nan() { 0.0 } else { v.clamp(0.0, 1.0) };
        let stops = &self.heat;
        let i = stops.iter().position(|s| s.0 >= v).unwrap_or(stops.len() - 1).max(1);
        let ((t0, c0), (t1, c1)) = (stops[i - 1], stops[i]);
        c0.mix(c1, (v - t0) / (t1 - t0))
    }
}
