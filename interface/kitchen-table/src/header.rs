//! Column headers, fold bar, right-click table options menu (summary & row thumbnails), and
//! column width layout.

use gpui_kit::assets::IconName;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Context, FontWeight, InteractiveElement as _, IntoElement, MouseButton, MouseDownEvent, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, div, px, relative,
};
use kitchen_ui::theme::{self, color, fonts};

use crate::options::{HeaderStyle, SummaryStart, TableEvent};
use crate::{MARK_W, TableView, fit};

/// The narrowest a column is while the summary shows (its histogram stays readable, px).
const SUMMARY_FLOOR: f32 = 112.;

impl TableView {
    pub(crate) fn row_numbers(&self) -> bool {
        self.spec.row_numbers && !self.options.compact
    }

    pub(crate) fn mark_width(&self) -> f32 {
        if self.colors.has_marks() { MARK_W } else { 0. }
    }

    pub(crate) fn thumbnail_width(&self) -> f32 {
        match &self.thumbnails {
            Some(t) if t.state.enabled && !self.options.compact => t.state.width.max(24.),
            _ => 0.,
        }
    }

    pub(crate) fn lead_width(&self) -> f32 {
        let index = if self.row_numbers() { self.spec.index_width } else { 0. };
        index + self.mark_width() + self.thumbnail_width()
    }

    /// Column widths: a hand-set width, else the column's content (its longest value or header)
    /// between the floor and [`fit::MAX_FITTED`]; no spare width shared out. With the summary
    /// open, the floor leaves room for its histograms.
    pub(crate) fn widths(&self) -> Vec<f32> {
        let n = self.data.columns.len();
        let floor = if self.spec.summary && self.options.summary != SummaryStart::Off {
            self.spec.min_column_width.max(SUMMARY_FLOOR)
        } else {
            self.spec.min_column_width
        };
        let natural: Vec<f32> = (0..n)
            .map(|j| self.natural.get(j).copied().unwrap_or(floor).clamp(floor, fit::MAX_FITTED.max(floor)))
            .collect();
        let manual = |j: usize| self.manual.get(&j).copied();
        fit::layout(&natural, &manual, self.width.get() - self.lead_width(), self.options.compact)
    }

    pub(crate) fn header(&self, widths: &[f32], cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let plain = self.style.header == HeaderStyle::Plain;
        let mark = self.mark_spacer(32.);
        let thumb = self.thumb_spacer(32.);
        let index = self.row_numbers().then(|| {
            div()
                .flex_none()
                .w(px(self.spec.index_width))
                .h(px(32.))
                .px(px(theme::SM))
                .flex()
                .items_center()
                .justify_end()
                .text_xs()
                .font_family(fonts::MONO)
                .text_color(color::text_muted())
                .border_r_1()
                .border_color(color::border())
                .child("#")
        });
        let cells = self.data.columns.iter().enumerate().map(|(j, c)| {
            let mark = if c.values.is_number() { "#" } else { "Aa" };
            let sort = match self.sort {
                Some((s, true)) if s == j => Some(IconName::ChevronUp),
                Some((s, false)) if s == j => Some(IconName::ChevronDown),
                _ => None,
            };
            let role = if self.spec.role_tags { self.roles.get(j).cloned().flatten() } else { None };
            let tip: SharedString = format!(
                "{}{} · {}{}",
                c.name,
                c.unit.as_ref().map(|u| format!(" ({u})")).unwrap_or_default(),
                if c.values.is_number() { "numbers" } else { "text" },
                role.as_ref().map(|r| format!(" · {r}")).unwrap_or_default()
            )
            .into();
            h_flex()
                .id((SharedString::from(format!("{}-head", self.id)), j))
                .relative()
                .flex_none()
                .w(px(widths[j]))
                .h(px(32.))
                .px(px(theme::SM))
                .gap(px(theme::XS))
                .items_center()
                .border_r_1()
                .border_color(color::border())
                .cursor_pointer()
                .hover(|d| d.bg(color::hover()))
                .when(self.selected == Some(j), |d| {
                    d.bg(color::selection()).border_t_2().border_color(color::selection_edge())
                })
                .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(|this, _: &MouseDownEvent, _, cx| {
                        this.menu_open = !this.menu_open;
                        cx.notify();
                    }),
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.menu_open = false;
                    if this.drag.is_none() {
                        this.cycle_sort(j, cx);
                    }
                }))
                .child(
                    div()
                        .flex_none()
                        .w(px(16.))
                        .text_xs()
                        .font_family(fonts::MONO)
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(color::text_muted())
                        .child(mark),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_sm()
                        .font_weight(if plain { FontWeight::NORMAL } else { FontWeight::SEMIBOLD })
                        .text_color(if plain { color::text_muted() } else { color::text() })
                        .child(c.name.clone()),
                )
                .children(c.unit.clone().map(|u| {
                    div().min_w_0().max_w(relative(0.4)).truncate().text_xs().text_color(color::text_muted()).child(u)
                }))
                .children(sort.map(|i| Icon::new(i).xsmall().text_color(color::accent_mark())))
                .children(role.map(|r| {
                    let on = r.as_ref() != "Other";
                    div()
                        .id((SharedString::from(format!("{}-role", self.id)), j))
                        .flex_none()
                        .max_w(px(72.))
                        .truncate()
                        .px(px(theme::XS))
                        .rounded(px(theme::RADIUS_SM))
                        .border_1()
                        .border_color(if on { color::accent_mark() } else { color::border() })
                        .text_xs()
                        .text_color(if on { color::accent_mark() } else { color::text_muted() })
                        .child(r)
                        .on_click(cx.listener(move |_, _, _, cx| {
                            cx.stop_propagation();
                            cx.emit(TableEvent::RoleClicked(j));
                        }))
                }))
                .child(div().absolute().top_0().bottom_0().right(px(-3.)).w(px(6.)).cursor_col_resize().on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, e: &MouseDownEvent, _, cx| {
                        cx.stop_propagation();
                        if e.click_count >= 2 {
                            this.manual.remove(&j);
                            this.drag = None;
                        } else {
                            let w = this.widths()[j];
                            this.drag = Some((j, e.position.x.as_f32(), w));
                        }
                        cx.notify();
                    }),
                ))
        });
        h_flex().flex_none().children(index).children(mark).children(thumb).children(cells.collect::<Vec<_>>())
    }

    pub(crate) fn mark_spacer(&self, h: f32) -> Option<impl IntoElement + use<>> {
        let w = self.mark_width();
        (w > 0.).then(|| div().flex_none().w(px(w)).h(px(h)))
    }

    pub(crate) fn thumb_spacer(&self, h: f32) -> Option<impl IntoElement + use<>> {
        let w = self.thumbnail_width();
        (w > 0.).then(|| div().flex_none().w(px(w)).h(px(h)).border_r_1().border_color(color::border()))
    }

    pub(crate) fn fold_bar(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let n = self.data.columns.len();
        h_flex()
            .id(SharedString::from(format!("{}-fold", self.id)))
            .flex_none()
            .w_full()
            .h(px(24.))
            .px(px(theme::SM))
            .gap(px(theme::XS))
            .items_center()
            .bg(color::raised())
            .border_t_1()
            .border_color(color::border())
            .cursor_pointer()
            .text_xs()
            .text_color(color::text_muted())
            .hover(|d| d.text_color(color::text()))
            .on_click(cx.listener(|this, _, _, cx| this.toggle_summary(cx)))
            .child(Icon::new(if self.spec.summary { IconName::ChevronDown } else { IconName::ChevronRight }).xsmall())
            .child(div().truncate().child(if self.spec.summary {
                "SUMMARY".to_string()
            } else if self.summaries.is_none() {
                "SUMMARY · computing".to_string()
            } else {
                format!("SUMMARY · {n} columns")
            }))
    }

    /// Context menu overlay for toggling summary and row thumbnails + choosing thumbnail styles.
    pub(crate) fn context_menu(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        if !self.menu_open {
            return None;
        }
        let mut items = Vec::new();
        if self.options.summary != SummaryStart::Off {
            let checked = self.spec.summary;
            items.push(
                h_flex()
                    .id(SharedString::from(format!("{}-menu-summary", self.id)))
                    .px(px(theme::SM))
                    .py(px(theme::XS))
                    .gap(px(theme::SM))
                    .items_center()
                    .cursor_pointer()
                    .hover(|d| d.bg(color::hover()))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.menu_open = false;
                        this.toggle_summary(cx);
                    }))
                    .child(div().w(px(14.)).text_xs().child(if checked { "✓" } else { "" }))
                    .child(div().text_sm().child("Show summary")),
            );
        }
        if let Some(thumbs) = &self.thumbnails {
            let enabled = thumbs.state.enabled;
            items.push(
                h_flex()
                    .id(SharedString::from(format!("{}-menu-thumbs", self.id)))
                    .px(px(theme::SM))
                    .py(px(theme::XS))
                    .gap(px(theme::SM))
                    .items_center()
                    .cursor_pointer()
                    .hover(|d| d.bg(color::hover()))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.menu_open = false;
                        this.set_thumbnails_enabled(!enabled, cx);
                    }))
                    .child(div().w(px(14.)).text_xs().child(if enabled { "✓" } else { "" }))
                    .child(div().text_sm().child("Show thumbnails")),
            );
            let active = thumbs.active_style();
            for (k, style) in thumbs.styles.iter().enumerate() {
                let is_active = enabled && active.as_ref() == Some(&style.id);
                let style_id = style.id.clone();
                items.push(
                    h_flex()
                        .id((SharedString::from(format!("{}-menu-style", self.id)), k))
                        .pl(px(theme::MD))
                        .pr(px(theme::SM))
                        .py(px(theme::XS))
                        .gap(px(theme::SM))
                        .items_center()
                        .cursor_pointer()
                        .hover(|d| d.bg(color::hover()))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.menu_open = false;
                            this.set_thumbnail_style(style_id.clone(), cx);
                        }))
                        .child(div().w(px(14.)).text_xs().child(if is_active { "•" } else { "" }))
                        .child(div().text_xs().text_color(color::text()).child(style.label.clone())),
                );
            }
        }
        if items.is_empty() {
            return None;
        }
        Some(
            v_flex()
                .id(SharedString::from(format!("{}-menu", self.id)))
                .absolute()
                .top(px(36.))
                .right(px(theme::SM))
                .min_w(px(180.))
                .py(px(theme::XS))
                .bg(color::raised())
                .border_1()
                .border_color(color::border())
                .rounded(px(theme::RADIUS_LG))
                .shadow_md()
                .children(items),
        )
    }
}
