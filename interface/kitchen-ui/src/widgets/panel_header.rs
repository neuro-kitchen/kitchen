//! A side pane's header and what a hidden pane leaves behind (from dsp-kitchen's Explore): the
//! button that hides a pane sits at the window edge the pane is on, and a hidden pane leaves a
//! slim card there with the button that shows it again, so a pane is always found where it was.

use std::rc::Rc;

use gpui_kit::component::{IconName, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, ElementId, FontWeight, IntoElement, ParentElement, RenderOnce, SharedString, Styled as _, Window,
    div, px,
};

use super::button::icon_button;
use super::panes::PaneSide;
use crate::theme::{self, color};

/// Height of a pane header (also what a folded bottom pane keeps).
pub const HEADER_HEIGHT: f32 = 29.;

type OnToggle = Rc<dyn Fn(&mut Window, &mut App)>;

/// A side pane's header: its title, something after it ([`Self::extra`]), and at the window edge
/// the pane sits on, the button that hides it.
#[derive(IntoElement)]
pub struct PanelHeader {
    id: ElementId,
    title: SharedString,
    side: PaneSide,
    extra: Option<AnyElement>,
    open: bool,
    on_hide: OnToggle,
}

impl PanelHeader {
    /// The header of the pane `title` on `side`; `on_hide` hides it (or shows a folded bottom one).
    pub fn new(
        id: impl Into<ElementId>,
        title: impl Into<SharedString>,
        side: PaneSide,
        on_hide: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        Self { id: id.into(), title: title.into(), side, extra: None, open: true, on_hide: Rc::new(on_hide) }
    }

    /// Whether the pane shows (a folded bottom pane keeps its header, with a show button).
    pub fn open(mut self, open: bool) -> Self {
        self.open = open;
        self
    }

    /// Something shown after the title (a count, a readout).
    pub fn extra(mut self, extra: impl IntoElement) -> Self {
        self.extra = Some(extra.into_any_element());
        self
    }
}

impl RenderOnce for PanelHeader {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let Self { id, title, side, extra, open, on_hide } = self;
        let (icon, tip) = match (side, open) {
            (PaneSide::Left, _) => (IconName::PanelLeftClose, format!("Hide {title}")),
            (PaneSide::Right, _) => (IconName::PanelRightClose, format!("Hide {title}")),
            (PaneSide::Bottom, true) => (IconName::ChevronDown, format!("Hide {title}")),
            (PaneSide::Bottom, false) => (IconName::ChevronUp, format!("Show {title}")),
        };
        let button = icon_button(id, icon, tip).on_click(move |_, window, cx| on_hide(window, cx));
        let title = div().text_sm().font_weight(FontWeight::SEMIBOLD).child(title);
        let left = side == PaneSide::Left;
        let (lead, trail) = if left { (Some(button), None) } else { (None, Some(button)) };
        h_flex()
            .flex_none()
            .h(px(HEADER_HEIGHT))
            .px_1()
            .gap_1p5()
            .border_b_1()
            .border_color(color::border())
            .children(lead)
            .when(!left, |d| d.pl_2())
            .child(title)
            .children(extra)
            .child(div().flex_1())
            .children(trail)
    }
}

/// What a hidden pane leaves at its window edge: a slim card with the button that shows it again.
pub fn hidden_pane(
    id: impl Into<ElementId>,
    title: &str,
    side: PaneSide,
    on_show: impl Fn(&mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let icon = match side {
        PaneSide::Left => IconName::PanelLeftOpen,
        PaneSide::Right => IconName::PanelRightOpen,
        PaneSide::Bottom => IconName::ChevronUp,
    };
    let on_show = Rc::new(on_show);
    v_flex()
        .flex_none()
        .w(px(30.))
        .h_full()
        .py_1()
        .items_center()
        .rounded(px(theme::RADIUS_LG))
        .bg(color::panel())
        .child(icon_button(id, icon, format!("Show {title}")).on_click(move |_, window, cx| on_show(window, cx)))
}
