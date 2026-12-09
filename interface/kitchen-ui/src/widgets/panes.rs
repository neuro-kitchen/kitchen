//! Panes as cards on the chrome, icon rails, and the handle that resizes a side pane: the layout
//! every workspace shares (from dsp-kitchen's Explore). A workspace's row of cards is
//! `h_flex().p(PANE_GAP).gap(PANE_GAP).bg(color::chrome())`; a side pane sits beside its rail, one
//! pane per side, and a click on the shown pane's icon hides it.

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::resizable::{HandleEdge, resize_handle};
use gpui_kit::component::{Icon, Selectable as _, v_flex};
use gpui_kit::{
    App, AppContext as _, Axis, Context, Div, DragMoveEvent, IntoElement, ParentElement as _, Render, SharedString,
    Styled as _, Window, div, px,
};

use crate::theme::{self, color};

/// Width of an icon rail (logical px).
pub const RAIL_W: f32 = 40.;
/// Narrowest and widest a side pane gets (logical px).
pub const MIN_PANE: f32 = 180.;
/// See [`MIN_PANE`].
pub const MAX_PANE: f32 = 760.;

/// A pane: a rounded card on the chrome.
pub fn pane() -> Div {
    div().rounded(px(theme::RADIUS_LG)).overflow_hidden().bg(color::panel())
}

/// One icon of a rail: the pane it shows, and whether that pane shows now.
pub struct RailItem {
    /// Its element id.
    pub id: SharedString,
    /// The icon.
    pub icon: Icon,
    /// Its tooltip: the pane's name.
    pub tip: SharedString,
    /// Its pane shows.
    pub selected: bool,
    /// A click.
    pub on_click: Box<dyn Fn(&mut Window, &mut App)>,
}

/// An icon rail on a workspace's edge, a card on the chrome.
pub fn rail(items: Vec<RailItem>) -> impl IntoElement + use<> {
    v_flex()
        .w(px(RAIL_W))
        .flex_none()
        .h_full()
        .py(px(theme::SM))
        .gap(px(theme::XS))
        .items_center()
        .rounded(px(theme::RADIUS_LG))
        .bg(color::panel())
        .children(items.into_iter().map(|it| {
            let f = it.on_click;
            Button::new(gpui_kit::ElementId::Name(it.id))
                .ghost()
                .icon(it.icon)
                .tooltip(it.tip)
                .selected(it.selected)
                .on_click(move |_, window, cx| f(window, cx))
        }))
}

/// Where a pane sits: its handle is on the opposite edge.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PaneSide {
    /// A left pane (its width is resized).
    Left,
    /// A right pane.
    Right,
    /// A bottom pane (its height is resized).
    Bottom,
}

/// What a pane-edge drag carries: the pane's key, its side, and how far from the root's edge the
/// pane starts (its rail and the gaps between the cards).
#[derive(Debug, Clone)]
pub struct PaneResize {
    /// The pane's key (the owner keeps its size under it).
    pub key: &'static str,
    /// Its side.
    pub side: PaneSide,
    /// From the root's edge to the pane's.
    pub offset: f32,
}

impl Render for PaneResize {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

/// The resize handle of a pane: a child of the pane (which must be `relative`).
pub fn pane_edge(key: &'static str, side: PaneSide, offset: f32) -> impl IntoElement {
    let (axis, edge) = match side {
        PaneSide::Left => (Axis::Horizontal, HandleEdge::Trailing),
        PaneSide::Right => (Axis::Horizontal, HandleEdge::Leading),
        PaneSide::Bottom => (Axis::Vertical, HandleEdge::Leading),
    };
    resize_handle::<PaneResize, PaneResize>(SharedString::from(format!("pane-edge-{key}")), axis)
        .inside(edge)
        .on_drag(PaneResize { key, side, offset }, |d, _, _, cx| cx.new(|_| d.clone()))
}

/// The dragged pane's key and new size, from the pointer and the root's bounds (the root listens
/// with `on_drag_move::<PaneResize>`).
pub fn pane_drag_size(e: &DragMoveEvent<PaneResize>, cx: &App) -> (&'static str, f32) {
    let r = e.drag(cx).clone();
    let (b, p) = (e.bounds, e.event.position);
    let size = match r.side {
        PaneSide::Left => (p.x - b.origin.x).as_f32() - r.offset,
        PaneSide::Right => (b.origin.x + b.size.width - p.x).as_f32() - r.offset,
        PaneSide::Bottom => (b.origin.y + b.size.height - p.y).as_f32() - r.offset,
    };
    let (min, max) = match r.side {
        PaneSide::Bottom => (60., (b.size.height.as_f32() * 0.8).max(MIN_PANE)),
        _ => (MIN_PANE, MAX_PANE.min(b.size.width.as_f32() * 0.45).max(MIN_PANE)),
    };
    (r.key, size.clamp(min, max))
}
