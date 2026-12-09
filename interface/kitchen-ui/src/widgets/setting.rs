//! A settings page's pieces: a group (a bordered card of rows) and a setting (its name and one
//! line of help on the left, its control on the right), so every app's Settings reads alike.

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{Div, IntoElement, ParentElement as _, SharedString, Styled as _, div, px};

use crate::theme::{self, color};

/// One setting: `name` over its `help` (may be empty) on the left, `control` on the right. In a
/// narrow window the control drops under the text.
pub fn setting(name: impl Into<SharedString>, help: impl Into<SharedString>, control: impl IntoElement) -> Div {
    let help = help.into();
    h_flex()
        .w_full()
        .flex_wrap()
        .gap(px(theme::LG))
        .items_center()
        .px(px(theme::LG))
        .py(px(theme::MD))
        .child(
            v_flex()
                .flex_1()
                .min_w(px(180.))
                .gap(px(2.))
                .child(div().text_sm().child(name.into()))
                .when(!help.is_empty(), |d| d.child(div().text_xs().text_color(color::text_muted()).child(help))),
        )
        .child(h_flex().flex_none().gap(px(theme::XS)).items_center().justify_end().child(control))
}

/// A card of settings (each [`setting`] a row, separated by a line), with an optional title.
pub fn setting_group(title: Option<&str>, rows: impl IntoIterator<Item = Div>) -> Div {
    let rows: Vec<Div> = rows.into_iter().collect();
    let last = rows.len().saturating_sub(1);
    v_flex()
        .w_full()
        .rounded(px(theme::RADIUS_LG))
        .border_1()
        .border_color(color::border())
        .when_some(title, |d, t| {
            d.child(
                div()
                    .px(px(theme::LG))
                    .pt(px(theme::MD))
                    .text_sm()
                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                    .child(t.to_string()),
            )
        })
        .children(
            rows.into_iter()
                .enumerate()
                .map(|(i, r)| r.when(i < last, |r| r.border_b_1().border_color(color::border()))),
        )
}
