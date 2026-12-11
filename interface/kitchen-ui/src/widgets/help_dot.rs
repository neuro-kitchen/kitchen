//! A small "?" beside a label: clicked, it opens a short explanation under it (what int16 means,
//! what an NWB field wants). Nothing to hover and wait for, and it stays until dismissed.

use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::popover::Popover;
use gpui_kit::{
    App, ElementId, IntoElement, ParentElement as _, RenderOnce, SharedString, Styled as _, Window, div, px,
};

use crate::theme::{self, color};

/// A "?" that explains ([`help_dot`]).
#[derive(IntoElement)]
pub struct HelpDot {
    id: ElementId,
    text: SharedString,
}

/// A "?" opening `text`.
pub fn help_dot(id: impl Into<ElementId>, text: impl Into<SharedString>) -> HelpDot {
    HelpDot { id: id.into(), text: text.into() }
}

impl RenderOnce for HelpDot {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let Self { id, text } = self;
        Popover::new(id.clone())
            .trigger(Button::new(id).xsmall().ghost().label("?").tooltip("What is this?"))
            .child(div().max_w(px(320.)).p(px(theme::SM)).text_sm().text_color(color::text()).child(text))
    }
}
