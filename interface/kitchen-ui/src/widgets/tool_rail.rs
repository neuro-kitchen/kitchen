//! A rail of tools in groups (from dsp-kitchen's Curation): a group of one tool is a button; a
//! group of several shows its first icon with a small corner mark and opens a menu of its tools.
//! A footer (views, layout, shortcuts) stays at the rail's foot; the tools scroll when the rail is
//! taller than the window.

use std::rc::Rc;

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenu, PopupMenuItem};
use gpui_kit::component::{Icon, Selectable as _, v_flex};
use gpui_kit::{
    AnyElement, App, InteractiveElement as _, IntoElement, ParentElement as _, SharedString,
    StatefulInteractiveElement as _, Styled as _, Window, div, px,
};

use super::panes::RAIL_W;
use crate::theme::{self, color};

/// What a tool does when clicked.
pub type OnTool = Rc<dyn Fn(&mut Window, &mut App)>;

/// One tool of a [`ToolGroup`].
pub struct ToolItem {
    /// Its name in the group's menu.
    pub label: SharedString,
    /// It is on.
    pub checked: bool,
    /// A click.
    pub on_click: OnTool,
}

/// A group of tools on a [`tool_rail`].
pub struct ToolGroup {
    /// Its element id.
    pub id: SharedString,
    /// Its icon.
    pub icon: Icon,
    /// Its tooltip.
    pub tip: SharedString,
    /// One of its tools is on.
    pub selected: bool,
    /// Its tools (one: the button is the tool; more: a menu).
    pub items: Vec<ToolItem>,
}

/// A rail of tool groups, with `footer` at its foot.
pub fn tool_rail(groups: Vec<ToolGroup>, footer: Vec<AnyElement>) -> impl IntoElement + use<> {
    let mut top = v_flex().id("tool-rail-top").flex_1().min_h_0().w_full().gap_1p5().items_center().overflow_y_scroll();
    for g in groups {
        let button =
            Button::new(gpui_kit::ElementId::Name(g.id)).ghost().icon(g.icon).tooltip(g.tip).selected(g.selected);
        if g.items.len() <= 1 {
            let click = g.items.into_iter().next().map(|it| it.on_click);
            top = top.child(match click {
                Some(f) => button.on_click(move |_, window, cx| f(window, cx)),
                None => button,
            });
        } else {
            let items: Rc<Vec<ToolItem>> = Rc::new(g.items);
            let button = button.dropdown_menu(move |mut menu: PopupMenu, _, _| {
                for it in items.iter() {
                    let f = it.on_click.clone();
                    menu = menu.item(
                        PopupMenuItem::new(it.label.clone())
                            .checked(it.checked)
                            .on_click(move |_, window, cx| f(window, cx)),
                    );
                }
                menu
            });
            // The corner mark: this button holds several tools
            let mark =
                div().absolute().bottom(px(3.)).right(px(3.)).w(px(4.)).h(px(4.)).rounded_xs().bg(color::text_muted());
            top = top.child(div().relative().flex_none().child(button).child(mark));
        }
    }
    let mut bar = v_flex()
        .id("tool-rail")
        .w(px(RAIL_W))
        .flex_none()
        .h_full()
        .py(px(theme::SM))
        .gap_1()
        .items_center()
        .rounded(px(theme::RADIUS_LG))
        .bg(color::panel())
        .child(top);
    if !footer.is_empty() {
        bar = bar
            .child(div().w(px(20.)).h(px(1.)).my_1().flex_none().bg(color::border()))
            .child(v_flex().flex_none().gap_1().items_center().children(footer));
    }
    bar
}
