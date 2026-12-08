//! The frame's windows over the app (Settings, Programs): a backdrop that closes it, a card
//! with a title bar, a list of pages on the left and the page on the right.

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::TestSupportExt as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, ClickEvent, FontWeight, InteractiveElement as _, IntoElement, MouseButton, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, px,
};
use kitchen_ui::theme::{self, color};
use kitchen_ui::widgets::icon_button;

/// Closes the window.
pub(super) type Close = Rc<dyn Fn(&mut Window, &mut App)>;

/// A page in the list: its icon and name, highlighted when shown (a row, not a button: the label
/// stays at the left).
pub(super) fn nav_row(
    id: SharedString,
    title: SharedString,
    icon: IconName,
    selected: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    h_flex()
        .id(id)
        .w_full()
        .gap(px(theme::SM))
        .px(px(theme::SM))
        .py(px(5.))
        .items_center()
        .rounded(px(theme::RADIUS))
        .text_sm()
        .cursor_pointer()
        .hover(|d| d.bg(color::hover()))
        .when(selected, |d| d.bg(color::control()).font_weight(FontWeight::SEMIBOLD))
        .child(Icon::new(icon).small().text_color(color::text_muted()))
        .child(title)
        .on_click(on_click)
        .test_support()
}

/// A group's title in the list (empty: a line).
pub(super) fn nav_group(title: &str) -> AnyElement {
    if title.is_empty() {
        return div().my(px(theme::XS)).mx(px(theme::XS)).h(px(1.)).bg(color::border()).into_any_element();
    }
    div()
        .px(px(theme::SM))
        .pt(px(theme::SM))
        .pb(px(2.))
        .text_xs()
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(color::text_muted())
        .child(title.to_uppercase())
        .into_any_element()
}

/// The window `id` titled `title`: `list` on the left, `page` (headed `page_title`) on the right.
pub(super) fn dialog(
    id: &'static str,
    title: &'static str,
    icon: IconName,
    list: impl IntoIterator<Item = AnyElement>,
    page_title: SharedString,
    page: AnyElement,
    close: Close,
) -> AnyElement {
    let (c1, c2) = (close.clone(), close);
    div()
        .id(SharedString::from(format!("{id}-backdrop")))
        .absolute()
        .inset_0()
        .flex()
        .items_center()
        .justify_center()
        .p(px(theme::XL))
        .bg(gpui_kit::black().opacity(0.35))
        .on_mouse_down(MouseButton::Left, move |_, window, cx| c1(window, cx))
        .child(
            v_flex()
                .id(id)
                .occlude()
                .w_full()
                .max_w(px(880.))
                .h_full()
                .max_h(px(640.))
                .rounded(px(theme::RADIUS_LG))
                .border_1()
                .border_color(color::border())
                .bg(color::raised())
                .text_color(color::text())
                .shadow_lg()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(
                    h_flex()
                        .flex_none()
                        .gap(px(theme::SM))
                        .px(px(theme::LG))
                        .py(px(theme::SM))
                        .items_center()
                        .border_b_1()
                        .border_color(color::border())
                        .child(Icon::new(icon).small())
                        .child(div().flex_1().text_base().font_weight(FontWeight::SEMIBOLD).child(title))
                        .child(
                            icon_button(SharedString::from(format!("{id}-close")), IconName::Close, "Close (Esc)")
                                .on_click(move |_, window, cx| c2(window, cx)),
                        ),
                )
                .child(
                    h_flex()
                        .flex_1()
                        .min_h_0()
                        .items_start()
                        .child(
                            v_flex()
                                .id(SharedString::from(format!("{id}-list")))
                                .w(px(200.))
                                .flex_none()
                                .h_full()
                                .overflow_y_scroll()
                                .gap(px(1.))
                                .p(px(theme::SM))
                                .border_r_1()
                                .border_color(color::border())
                                .children(list),
                        )
                        .child(
                            v_flex()
                                .id(SharedString::from(format!("{id}-body")))
                                .flex_1()
                                .min_w_0()
                                .h_full()
                                .overflow_y_scroll()
                                .p(px(theme::LG))
                                .gap(px(theme::MD))
                                .child(div().text_base().font_weight(FontWeight::SEMIBOLD).child(page_title))
                                .child(page),
                        ),
                ),
        )
        .into_any_element()
}
