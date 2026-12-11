//! Segmented chips: one choice among a few (Traces | Heatmap, Processed | Raw). A chip the data
//! cannot take is greyed with why in its tooltip; the chosen one carries the accent.

use std::rc::Rc;

use gpui_kit::component::h_flex;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, ElementId, InteractiveElement as _, IntoElement, ParentElement as _, RenderOnce, SharedString,
    StatefulInteractiveElement as _, Styled as _, Window, div, px,
};

use crate::theme::{self, color};

/// One chip of [`kind_chips`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Chip {
    /// What it picks (returned on click).
    pub id: SharedString,
    /// Its label.
    pub label: SharedString,
    /// Whether it can be picked.
    pub enabled: bool,
    /// Its tooltip (why it is greyed, when it is).
    pub tip: Option<SharedString>,
}

impl Chip {
    /// A chip `id` labelled `label`, enabled.
    pub fn new(id: impl Into<SharedString>, label: impl Into<SharedString>) -> Self {
        Self { id: id.into(), label: label.into(), enabled: true, tip: None }
    }

    /// Greyed, with why.
    pub fn disabled(mut self, why: impl Into<SharedString>) -> Self {
        self.enabled = false;
        self.tip = Some(why.into());
        self
    }

    /// Its tooltip.
    pub fn tip(mut self, tip: impl Into<SharedString>) -> Self {
        self.tip = Some(tip.into());
        self
    }
}

type OnPick = Rc<dyn Fn(&SharedString, &mut Window, &mut App)>;

/// A row of [`Chip`]s, `selected` the chosen one.
#[derive(IntoElement)]
pub struct KindChips {
    id: ElementId,
    chips: Vec<Chip>,
    selected: Option<SharedString>,
    on_pick: OnPick,
}

/// Chips `chips`, `selected` chosen; `on_pick` gets the id clicked (never the chosen one's, never
/// a greyed one's).
pub fn kind_chips(
    id: impl Into<ElementId>,
    chips: Vec<Chip>,
    selected: Option<SharedString>,
    on_pick: impl Fn(&SharedString, &mut Window, &mut App) + 'static,
) -> KindChips {
    KindChips { id: id.into(), chips, selected, on_pick: Rc::new(on_pick) }
}

impl RenderOnce for KindChips {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let Self { id, chips, selected, on_pick } = self;
        h_flex().flex_none().p(px(2.)).gap(px(2.)).rounded(px(theme::RADIUS)).bg(color::control()).children(
            chips.into_iter().map(|chip| {
                let chosen = selected.as_ref() == Some(&chip.id);
                let f = on_pick.clone();
                let pick = chip.id.clone();
                div()
                    .id(SharedString::from(format!("{id}-{}", chip.id)))
                    .flex_none()
                    .px(px(theme::SM))
                    .h(px(22.))
                    .flex()
                    .items_center()
                    .rounded(px(theme::RADIUS_SM))
                    .text_xs()
                    .whitespace_nowrap()
                    .map(|d| {
                        if chosen {
                            d.bg(color::accent()).text_color(color::on_accent())
                        } else if chip.enabled {
                            d.text_color(color::text()).cursor_pointer().hover(|d| d.bg(color::hover()))
                        } else {
                            d.text_color(color::text_disabled())
                        }
                    })
                    .when_some(chip.tip.clone(), |d, tip| {
                        d.tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
                    })
                    .when(chip.enabled && !chosen, |d| d.on_click(move |_, window, cx| f(&pick, window, cx)))
                    .child(chip.label)
            }),
        )
    }
}

/// Which chip is chosen after `wanted` is asked for among `chips`: it when enabled, else the
/// first enabled one (a view whose data changed kind falls back to what it can draw).
pub fn resolve_chip(chips: &[Chip], wanted: Option<&str>) -> Option<SharedString> {
    wanted
        .and_then(|w| chips.iter().find(|c| c.enabled && c.id.as_ref() == w))
        .or_else(|| chips.iter().find(|c| c.enabled))
        .map(|c| c.id.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_greyed_or_missing_choice_falls_back_to_the_first_enabled() {
        let chips =
            vec![Chip::new("traces", "Traces").disabled("events have no traces"), Chip::new("raster", "Raster")];
        assert_eq!(resolve_chip(&chips, Some("traces")).as_deref(), Some("raster"));
        assert_eq!(resolve_chip(&chips, Some("raster")).as_deref(), Some("raster"));
        assert_eq!(resolve_chip(&chips, None).as_deref(), Some("raster"));
        assert_eq!(resolve_chip(&[], Some("raster")), None);
    }
}
