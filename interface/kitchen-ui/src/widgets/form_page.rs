//! A form as one centred column: it scrolls, keeps a readable width on a wide window and takes
//! the whole width on a narrow one (a session's details, NWB metadata).

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::{
    AnyElement, App, ElementId, InteractiveElement as _, IntoElement, ParentElement, RenderOnce,
    StatefulInteractiveElement as _, Styled as _, Window, div, px,
};

use crate::theme;

/// A form's width cap (px): one column of labelled fields.
pub const FORM_W: f32 = 800.;
/// A wide form's cap (px): columns side by side (NWB's Session, Subject, Devices).
pub const FORM_WIDE_W: f32 = 1100.;

/// A centred, scrolling column ([`form_page`]); its children are the form's boxes.
#[derive(IntoElement)]
pub struct FormPage {
    id: ElementId,
    max_w: f32,
    children: Vec<AnyElement>,
}

/// A page `id` whose column is at most `max_w` px wide ([`FORM_W`], [`FORM_WIDE_W`]).
pub fn form_page(id: impl Into<ElementId>, max_w: f32) -> FormPage {
    FormPage { id: id.into(), max_w, children: Vec::new() }
}

impl ParentElement for FormPage {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl RenderOnce for FormPage {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let Self { id, max_w, children } = self;
        div().id(id).size_full().overflow_y_scroll().child(
            h_flex()
                .w_full()
                .justify_center()
                .p(px(theme::XL))
                .child(v_flex().w_full().min_w_0().max_w(px(max_w)).gap(px(theme::LG)).children(children)),
        )
    }
}
