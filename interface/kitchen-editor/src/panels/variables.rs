//! Variables: the app's tables (there by name in every language) and what Python holds, one row
//! each: Name, Type, Size, Made by. A table opens in the app on a click. It follows the Console it
//! is given.

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Context, Entity, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _, Render, SharedString,
    StatefulInteractiveElement as _, Styled as _, Subscription, Window, div, px,
};
use kitchen_ui::theme::{self, color, fonts};

use crate::console::{ConsoleEvent, ConsoleView};

/// One row.
struct Row {
    name: String,
    ty: String,
    size: String,
    by: &'static str,
    table: bool,
}

/// The Variables panel.
pub struct VariablesView {
    console: Entity<ConsoleView>,
    _made: Subscription,
}

impl VariablesView {
    /// Variables of `console`.
    pub fn new(console: Entity<ConsoleView>, cx: &mut Context<Self>) -> Self {
        let _made = cx.subscribe(&console, |_, _, e: &ConsoleEvent, cx| {
            if matches!(e, ConsoleEvent::Made) {
                cx.notify();
            }
        });
        Self { console, _made }
    }

    fn rows(&self, cx: &Context<Self>) -> Vec<Row> {
        let console = self.console.read(cx);
        let mut rows: Vec<Row> = console
            .host()
            .variables(cx)
            .list()
            .into_iter()
            .map(|v| Row {
                name: v.name,
                ty: "table".into(),
                size: format!("{} × {}", v.rows, v.columns.len()),
                by: "the app",
                table: true,
            })
            .collect();
        rows.extend(console.made().iter().map(|m| Row {
            name: m.name.clone(),
            ty: m.ty.clone(),
            size: m.shape.clone(),
            by: "Python",
            table: false,
        }));
        rows
    }
}

impl Render for VariablesView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let rows = self.rows(cx);
        let cell = |w: f32, t: String, c| div().flex_none().w(px(w)).truncate().text_xs().text_color(c).child(t);
        let head = h_flex()
            .px(px(theme::SM))
            .py(px(4.))
            .gap(px(theme::SM))
            .border_b_1()
            .border_color(color::border())
            .font_weight(FontWeight::SEMIBOLD)
            .child(div().flex_1().text_xs().text_color(color::text_muted()).child("Name"))
            .child(cell(90., "Type".into(), color::text_muted()))
            .child(cell(90., "Size".into(), color::text_muted()))
            .child(cell(64., "Made by".into(), color::text_muted()));
        let host = self.console.read(cx).host();
        v_flex()
            .id("variables")
            .size_full()
            .overflow_y_scroll()
            .bg(color::canvas())
            .child(head)
            .when(rows.is_empty(), |d| {
                d.child(
                    div()
                        .p(px(theme::SM))
                        .text_xs()
                        .text_color(color::text_muted())
                        .child("Open a table to use it here."),
                )
            })
            .children(rows.into_iter().map(|r| {
                let (host, name) = (host.clone(), r.name.clone());
                h_flex()
                    .id(SharedString::from(format!("variable-{}", r.name)))
                    .px(px(theme::SM))
                    .py(px(3.))
                    .gap(px(theme::SM))
                    .items_center()
                    .when(r.table, |d| {
                        d.cursor_pointer()
                            .hover(|d| d.bg(color::hover()))
                            .on_click(move |_, _, cx| host.open(&name, cx))
                    })
                    .child(
                        h_flex()
                            .flex_1()
                            .min_w_0()
                            .gap(px(theme::XS))
                            .child(
                                Icon::new(if r.table { IconName::Table } else { IconName::Dash })
                                    .xsmall()
                                    .text_color(color::text_muted()),
                            )
                            .child(
                                div()
                                    .truncate()
                                    .text_xs()
                                    .font_family(fonts::MONO)
                                    .text_color(color::text())
                                    .child(r.name),
                            ),
                    )
                    .child(cell(90., r.ty, color::text()))
                    .child(cell(90., r.size, color::text()))
                    .child(cell(64., r.by.to_string(), color::text_muted()))
            }))
    }
}
