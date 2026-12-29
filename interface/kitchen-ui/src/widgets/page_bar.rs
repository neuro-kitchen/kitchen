//! The pages of a screen down its left side (Session, NWB metadata): each registered by its
//! owner (the app, a plugin), with a badge saying how complete it is.

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, ElementId, InteractiveElement as _, IntoElement, ParentElement as _, RenderOnce, SharedString,
    StatefulInteractiveElement as _, Styled as _, Window, div, px,
};

use crate::theme::{self, color};
use crate::widgets::Tone;

/// One page of a [`PageBar`].
#[derive(Clone, Debug, PartialEq)]
pub struct PageItem {
    /// What it picks.
    pub id: SharedString,
    /// Its name.
    pub title: SharedString,
    /// Its icon.
    pub icon: Option<IconName>,
    /// Who adds it (a plugin's name), under the title; none for the app's own.
    pub owner: Option<SharedString>,
    /// A short badge ("4 to fill", "done") and how it stands.
    pub badge: Option<(SharedString, Tone)>,
}

impl PageItem {
    /// A page `id` named `title`.
    pub fn new(id: impl Into<SharedString>, title: impl Into<SharedString>) -> Self {
        Self { id: id.into(), title: title.into(), icon: None, owner: None, badge: None }
    }

    /// Its icon.
    pub fn icon(mut self, icon: IconName) -> Self {
        self.icon = Some(icon);
        self
    }

    /// Who adds it.
    pub fn owner(mut self, owner: impl Into<SharedString>) -> Self {
        self.owner = Some(owner.into());
        self
    }

    /// Its badge.
    pub fn badge(mut self, text: impl Into<SharedString>, tone: Tone) -> Self {
        self.badge = Some((text.into(), tone));
        self
    }
}

type OnPick = Rc<dyn Fn(&SharedString, &mut Window, &mut App)>;

/// The bar ([`page_bar`]).
#[derive(IntoElement)]
pub struct PageBar {
    id: ElementId,
    items: Vec<PageItem>,
    selected: SharedString,
    on_pick: OnPick,
}

/// The pages' width (px).
pub const PAGE_BAR_W: f32 = 200.;

/// Pages `items`, `selected` showing; `on_pick` gets the page clicked.
pub fn page_bar(
    id: impl Into<ElementId>,
    items: Vec<PageItem>,
    selected: impl Into<SharedString>,
    on_pick: impl Fn(&SharedString, &mut Window, &mut App) + 'static,
) -> PageBar {
    PageBar { id: id.into(), items, selected: selected.into(), on_pick: Rc::new(on_pick) }
}

impl RenderOnce for PageBar {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let Self { id, items, selected, on_pick } = self;
        v_flex()
            .flex_none()
            .w(px(PAGE_BAR_W))
            .h_full()
            .gap(px(2.))
            .p(px(theme::SM))
            .bg(color::panel())
            .border_r_1()
            .border_color(color::border())
            .children(items.into_iter().map(|item| {
                let chosen = item.id == selected;
                let f = on_pick.clone();
                let pick = item.id.clone();
                h_flex()
                    .id(SharedString::from(format!("{id}-{}", item.id)))
                    .w_full()
                    .min_w_0()
                    .gap(px(theme::SM))
                    .px(px(theme::SM))
                    .py(px(6.))
                    .rounded(px(theme::RADIUS))
                    .cursor_pointer()
                    .map(|d| if chosen { d.bg(color::selection()) } else { d.hover(|d| d.bg(color::hover())) })
                    .on_click(move |_, window, cx| f(&pick, window, cx))
                    .when_some(item.icon, |d, icon| d.child(Icon::new(icon).size_4().text_color(color::text_muted())))
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .child(div().min_w_0().truncate().text_sm().child(item.title))
                            .when_some(item.owner, |d, o| {
                                d.child(div().min_w_0().truncate().text_xs().text_color(color::text_muted()).child(o))
                            }),
                    )
                    .when_some(item.badge, |d, (text, tone)| {
                        d.child(
                            div()
                                .flex_none()
                                .px(px(6.))
                                .rounded_full()
                                .border_1()
                                .border_color(tone.color())
                                .text_xs()
                                .text_color(tone.color())
                                .child(text),
                        )
                    })
            }))
    }
}
