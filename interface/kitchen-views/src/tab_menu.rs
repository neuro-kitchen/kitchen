//! A view's kinds in its tab as one dropdown, grouped (a plot's families: Distribution,
//! Correlation, …), instead of a button per kind; and the tab's own close button. Progressive
//! disclosure: the tab shows the kind it is, the menu its groups, a group its kinds.

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenu, PopupMenuItem};
use gpui_kit::component::{Icon, Sizable as _};
use gpui_kit::{AnyElement, App, IntoElement as _, SharedString, Window};

use crate::container::ViewOption;

/// One group of the menu: its title and its kinds, each with the index `show` is given.
pub struct KindGroup {
    pub title: String,
    pub options: Vec<(usize, ViewOption)>,
}

type Pick = Rc<dyn Fn(usize, &mut Window, &mut App)>;

/// The tab's kind picker: the current kind (its icon and name) opening a menu of the groups,
/// each a submenu of its kinds. `current` is the index the view shows.
pub fn kind_menu(
    key: &str,
    groups: Vec<KindGroup>,
    current: Option<usize>,
    show: impl Fn(usize, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let shown = groups.iter().flat_map(|g| g.options.iter()).find(|(i, _)| Some(*i) == current).map(|(_, o)| o.clone());
    let (icon, title) = shown.map(|o| (o.icon, o.title)).unwrap_or((IconName::ChartColumn, "Kind".to_string()));
    let show: Pick = Rc::new(show);
    let groups = Rc::new(groups);
    Button::new(SharedString::from(format!("{key}-kinds")))
        .ghost()
        .xsmall()
        .icon(Icon::new(icon))
        .label(title)
        .dropdown_caret(true)
        .tooltip("Show this view as another kind")
        .dropdown_menu(move |menu: PopupMenu, window, cx| {
            groups.iter().fold(menu, |menu, group| {
                let (show, options) = (show.clone(), group.options.clone());
                let inside = options.iter().any(|(i, _)| Some(*i) == current);
                menu.submenu_with_icon(
                    inside.then(|| Icon::new(IconName::Check)),
                    group.title.clone(),
                    window,
                    cx,
                    move |sub, _, _| {
                        options.iter().fold(sub, |sub, (i, o)| {
                            let (show, i) = (show.clone(), *i);
                            sub.item(
                                PopupMenuItem::new(format!("{}   {}", o.title, o.hint))
                                    .icon(Icon::new(o.icon))
                                    .checked(current == Some(i))
                                    .disabled(!o.enabled && current != Some(i))
                                    .on_click(move |_, window, cx| show(i, window, cx)),
                            )
                        })
                    },
                )
            })
        })
        .into_any_element()
}

/// The tab's close button (×), for a view the dock does not close itself (no "…" menu).
pub fn close_button(key: &str, close: impl Fn(&mut Window, &mut App) + 'static) -> Button {
    Button::new(SharedString::from(format!("{key}-close")))
        .ghost()
        .small()
        .icon(Icon::new(IconName::Close))
        .tooltip("Close this view")
        .on_click(move |_, window, cx| close(window, cx))
}
