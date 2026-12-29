//! Panes as cards on the chrome, icon rails, and the handle that resizes a side pane: the layout
//! every workspace shares (from dsp-kitchen's Explore). A workspace's row of cards is
//! `h_flex().p(PANE_GAP).gap(PANE_GAP).bg(color::chrome())`; one pane per side, a click on the
//! shown pane's icon hides it. One rail holds every pane's icon (after JetBrains' tool window
//! stripe): the panes on the left and right at its top, the bottom ones at its foot; an icon's
//! context menu moves its pane to another side.

use std::rc::Rc;

use gpui_kit::base::{ResizeHandleContext, ResizeHandleState};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::{ContextMenuExt as _, PopupMenu};
use gpui_kit::component::resizable::{HandleEdge, resize_handle};
use gpui_kit::component::{Icon, Selectable as _, v_flex};
use gpui_kit::{
    AnyElement, App, AppContext as _, Axis, Context, Div, DragMoveEvent, InteractiveElement as _, IntoElement,
    ParentElement as _, PathBuilder, Pixels, Render, SharedString, Styled as _, Window, canvas, div, point, px,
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

/// A pane's rounded corners over its content: gpui clips a pane's children to its square bounds,
/// so a child that paints its own colour (an editor, a tab bar, an input row) would square the
/// card's corners. The pane's last child (it is painted after the content):
/// `pane().relative().child(body).child(pane_corners())`.
pub fn pane_corners() -> impl IntoElement {
    canvas(
        |_, _, _| {},
        |b, _, window, _| {
            let r = px(theme::RADIUS_LG);
            // The quarter circle as a cubic (its control points 0.5523 r along the edges)
            let k = r * (1. - 0.552_284_8);
            let (x0, y0, x1, y1) = (b.origin.x, b.origin.y, b.origin.x + b.size.width, b.origin.y + b.size.height);
            for (cx, cy, sx, sy) in [(x0, y0, 1., 1.), (x1, y0, -1., 1.), (x0, y1, 1., -1.), (x1, y1, -1., -1.)] {
                let at = |dx: Pixels, dy: Pixels| point(cx + dx * sx, cy + dy * sy);
                let mut p = PathBuilder::fill();
                p.move_to(at(px(0.), px(0.)));
                p.line_to(at(r, px(0.)));
                p.cubic_bezier_to(at(px(0.), r), at(k, px(0.)), at(px(0.), k));
                p.close();
                if let Ok(path) = p.build() {
                    window.paint_path(path, color::chrome());
                }
            }
        },
    )
    .absolute()
    .inset_0()
}

/// What a rail icon does when clicked.
pub type OnRailClick = Box<dyn Fn(&mut Window, &mut App)>;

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
    pub on_click: OnRailClick,
    /// Its context menu (Move to Left / Right / Bottom), when it has one.
    pub menu: Option<RailMenu>,
}

/// A rail icon's context menu.
pub type RailMenu = Rc<dyn Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu>;

/// An icon rail on a workspace's edge, a card on the chrome.
pub fn rail(items: Vec<RailItem>) -> impl IntoElement + use<> {
    rail_groups(vec![items], vec![])
}

/// A rail of groups (a line between them): `top` from its head, `bottom` at its foot (the
/// bottom panes' icons).
pub fn rail_groups(top: Vec<Vec<RailItem>>, bottom: Vec<Vec<RailItem>>) -> impl IntoElement + use<> {
    let column = |groups: Vec<Vec<RailItem>>| {
        let mut out: Vec<AnyElement> = Vec::new();
        for (i, group) in groups.into_iter().filter(|g| !g.is_empty()).enumerate() {
            if i > 0 {
                out.push(div().w(px(20.)).h(px(1.)).my(px(2.)).bg(color::border()).into_any_element());
            }
            out.extend(group.into_iter().map(rail_icon));
        }
        v_flex().gap(px(theme::XS)).items_center().children(out)
    };
    v_flex()
        .w(px(RAIL_W))
        .flex_none()
        .h_full()
        .py(px(theme::SM))
        .items_center()
        .justify_between()
        .rounded(px(theme::RADIUS_LG))
        .bg(color::panel())
        .child(column(top))
        .child(column(bottom))
}

fn rail_icon(it: RailItem) -> AnyElement {
    let f = it.on_click;
    let button = Button::new(gpui_kit::ElementId::Name(it.id.clone()))
        .ghost()
        .icon(it.icon)
        .tooltip(it.tip)
        .selected(it.selected)
        .on_click(move |_, window, cx| f(window, cx));
    match it.menu {
        Some(menu) => div()
            .id(gpui_kit::ElementId::Name(format!("{}-menu", it.id).into()))
            .child(button)
            .context_menu(move |m, window, cx| menu(m, window, cx))
            .into_any_element(),
        None => button.into_any_element(),
    }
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

/// A pane edge's look: nothing at rest (the gap between the cards is the divider; a hairline
/// on the card's edge read as a light seam), a pill while hovered or dragged.
pub fn pane_edge_look(h: &ResizeHandleContext, _: &mut Window, _: &mut App) -> Option<AnyElement> {
    let (len, alpha) = match h.state() {
        ResizeHandleState::Idle => return None,
        ResizeHandleState::Hovered => (20., 0.35),
        ResizeHandleState::Pressed => (28., 0.6),
        ResizeHandleState::Dragging => (44., 0.9),
    };
    let pill = div().flex_none().rounded_full().bg(color::text_muted()).opacity(alpha);
    let pill = match h.axis() {
        Axis::Horizontal => pill.w(px(3.)).h(px(len)),
        _ => pill.h(px(3.)).w(px(len)),
    };
    Some(div().size_full().flex().items_center().justify_center().child(pill).into_any_element())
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
        .with_appearance(Rc::new(pane_edge_look))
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
