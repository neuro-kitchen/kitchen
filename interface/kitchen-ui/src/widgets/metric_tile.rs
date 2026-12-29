//! A reading as a tile: a short label, a value and its unit, a note under it; tiles wrap in a
//! [`tile_grid`] as the space allows (a device's ingest and latency, a recording's size).

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, Div, FontWeight, Hsla, IntoElement, ParentElement as _, RenderOnce, SharedString, Styled as _, Window, div, px,
};

use crate::theme::{self, color};

/// How a reading stands.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tone {
    /// Nothing to say.
    #[default]
    Plain,
    /// As it should be.
    Good,
    /// Worth a look.
    Warn,
    /// Wrong.
    Bad,
}

impl Tone {
    /// Its colour (plain: the text's).
    pub fn color(self) -> Hsla {
        match self {
            Tone::Plain => color::text(),
            Tone::Good => color::success(),
            Tone::Warn => color::warning(),
            Tone::Bad => color::danger(),
        }
    }

    /// The worse of two.
    pub fn worst(self, other: Tone) -> Tone {
        let rank = |t: Tone| match t {
            Tone::Plain => 0,
            Tone::Good => 1,
            Tone::Warn => 2,
            Tone::Bad => 3,
        };
        if rank(other) > rank(self) { other } else { self }
    }
}

/// A tile ([`metric_tile`]).
#[derive(IntoElement)]
pub struct MetricTile {
    label: SharedString,
    value: SharedString,
    unit: Option<SharedString>,
    note: Option<SharedString>,
    tone: Tone,
}

/// A tile reading `value` under `label`.
pub fn metric_tile(label: impl Into<SharedString>, value: impl Into<SharedString>) -> MetricTile {
    MetricTile { label: label.into(), value: value.into(), unit: None, note: None, tone: Tone::Plain }
}

impl MetricTile {
    /// The value's unit, smaller beside it.
    pub fn unit(mut self, unit: impl Into<SharedString>) -> Self {
        self.unit = Some(unit.into());
        self
    }

    /// A line under the value (what it is measured against).
    pub fn note(mut self, note: impl Into<SharedString>) -> Self {
        self.note = Some(note.into());
        self
    }

    /// How it stands (the value's colour).
    pub fn tone(mut self, tone: Tone) -> Self {
        self.tone = tone;
        self
    }
}

/// A tile's narrowest width (px) in a [`tile_grid`].
pub const TILE_MIN_W: f32 = 132.;

impl RenderOnce for MetricTile {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let Self { label, value, unit, note, tone } = self;
        let small = |t: SharedString| div().min_w_0().truncate().text_xs().text_color(color::text_muted()).child(t);
        v_flex()
            .flex_1()
            .min_w(px(TILE_MIN_W))
            .gap(px(2.))
            .p(px(theme::SM))
            .rounded(px(theme::RADIUS))
            .border_1()
            .border_color(color::border())
            .bg(color::raised())
            .child(small(label))
            .child(
                h_flex()
                    .min_w_0()
                    .gap(px(theme::XS))
                    .items_baseline()
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_lg()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(tone.color())
                            .child(value),
                    )
                    .when_some(unit, |d, u| {
                        d.child(div().flex_none().text_xs().text_color(color::text_muted()).child(u))
                    }),
            )
            .when_some(note, |d, n| d.child(small(n)))
    }
}

/// Tiles side by side, wrapping onto new rows when they no longer fit.
pub fn tile_grid() -> Div {
    h_flex().w_full().min_w_0().flex_wrap().items_start().gap(px(theme::SM))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_worst_tone_wins() {
        assert_eq!(Tone::Good.worst(Tone::Warn), Tone::Warn);
        assert_eq!(Tone::Bad.worst(Tone::Good), Tone::Bad);
        assert_eq!(Tone::Plain.worst(Tone::Plain), Tone::Plain);
    }
}
