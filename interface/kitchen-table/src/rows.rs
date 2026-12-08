//! Virtualized row rendering (left-hand thumbnail slot, row marks, cell/row color rules, bar
//! cells), toolbar line, and [`Render`] for [`TableView`].

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, ClickEvent, Context, InteractiveElement as _, IntoElement, ListHorizontalSizingBehavior, MouseButton,
    MouseMoveEvent, MouseUpEvent, ObjectFit, ParentElement as _, Render, SharedString, StatefulInteractiveElement as _,
    Styled as _, StyledImage as _, TestSupportExt as _, Window, canvas, div, img, px, relative, uniform_list,
};
use kitchen_ui::theme::{self, color, fonts};
use kitchen_ui::widgets::MenuSelect;

use crate::compute::bar_fraction;
use crate::data::Values;
use crate::options::{BarColor, HeaderStyle, Lines, Selection, SummaryStart};
use crate::{TOOLBAR_H, TableView};

impl TableView {
    pub(crate) fn rows(
        &mut self,
        range: std::ops::Range<usize>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let widths = self.widths();
        let style = self.style;
        let rh = style.row_height(&self.spec);
        let index_w = self.row_numbers().then_some(self.spec.index_width);
        let mark_w = self.mark_width();
        let thumb_w = self.thumbnail_width();
        let row_w = widths.iter().sum::<f32>() + index_w.unwrap_or(0.) + mark_w + thumb_w;
        let wanted = self.paged.as_mut().map(|p| p.missing(range.clone())).unwrap_or_default();
        for page in wanted {
            self.fetch_page(page, cx);
        }
        // Trigger thumbnail renders only for visible rows
        if thumb_w > 0. {
            let tw = (thumb_w - 4.).max(8.).round() as u32;
            let th = (rh - 4.).max(8.).round() as u32;
            let visible_rows: Vec<usize> = range
                .clone()
                .map(|i| match &self.paged {
                    Some(p) => p.at(i).map(|(page, k)| page.row(k)).unwrap_or(i),
                    None => self.order.as_ref().and_then(|o| o.get(i).copied()).unwrap_or(i),
                })
                .collect();
            for r in visible_rows {
                self.fetch_thumbnail(r, tw, th, cx);
            }
        }
        let data = self.data.clone();
        let order = self.order.clone();
        let colors = self.colors.clone();
        let clickable = self.options.selection != Selection::None;
        let grid = style.lines == Lines::Grid;
        range
            .map(|i| {
                let held = self.paged.as_ref().map(|p| p.at(i).map(|(page, k)| (page.clone(), k)));
                let r = match &held {
                    Some(Some((page, k))) => page.row(*k),
                    Some(None) => i,
                    None => order.as_ref().and_then(|o| o.get(i).copied()).unwrap_or(i),
                };
                let row_style = colors.row_style(r);
                let row_color = row_style.mark;
                let selected = self.selected_rows.contains(&r);
                let thumb_cell = (thumb_w > 0.).then(|| {
                    let cached = self.thumbnails.as_ref().and_then(|t| t.get(r));
                    let inner: AnyElement = match cached {
                        Some(Some(image)) => {
                            img(image.clone()).size_full().object_fit(ObjectFit::Contain).into_any_element()
                        }
                        Some(None) => div().size_full().into_any_element(),
                        None => div()
                            .size_full()
                            .rounded(px(theme::RADIUS_SM))
                            .bg(color::raised().opacity(0.65))
                            .into_any_element(),
                    };
                    div()
                        .flex_none()
                        .w(px(thumb_w))
                        .h_full()
                        .p(px(2.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .border_r_1()
                        .border_color(color::border())
                        .child(inner)
                });
                let cells = data.columns.iter().enumerate().map(|(j, c)| {
                    let (values, at) = match &held {
                        Some(Some((page, k))) => (page.data.columns.get(j).map(|c| &c.values), *k),
                        Some(None) => (None, 0),
                        None => (Some(&c.values), r),
                    };
                    let (text, missing, x) = match values {
                        Some(Values::Number(v)) => {
                            let x = v.get(at).copied().flatten();
                            (self.spec.format(x), x.is_none(), x)
                        }
                        Some(Values::Text(v)) => match v.get(at).cloned().flatten() {
                            Some(s) => (s.to_string(), false, None),
                            None => (self.spec.missing_text.clone(), true, None),
                        },
                        None => ("…".to_string(), true, None),
                    };
                    let cell_style = colors.cell_style(r, j, &text, x);
                    let mono = if c.values.is_number() { !style.numbers_sans } else { !style.text_sans };
                    let bar = self.bar_ranges.get(j).copied().flatten().zip(x).map(|(range, x)| {
                        let fill = match style.bar {
                            BarColor::Row => row_color.unwrap_or_else(color::accent),
                            BarColor::Accent => color::accent(),
                        };
                        div()
                            .absolute()
                            .left(px(theme::XS))
                            .top(px(3.))
                            .bottom(px(3.))
                            .w(relative(bar_fraction(x, range) * 0.94))
                            .rounded(px(theme::RADIUS_SM))
                            .bg(fill.opacity(0.38))
                    });
                    let fg =
                        cell_style.text.unwrap_or_else(|| if missing { color::text_muted() } else { color::text() });
                    div()
                        .relative()
                        .flex_none()
                        .w(px(widths[j]))
                        .h_full()
                        .px(px(theme::SM))
                        .flex()
                        .items_center()
                        .when(mono, |d| d.font_family(fonts::MONO))
                        .when(c.values.is_number(), |d| d.justify_end())
                        .when(self.selected == Some(j) && !selected, |d| d.bg(color::selection()))
                        .when_some(cell_style.background.filter(|_| !selected), |d, bg| d.bg(bg))
                        .when(grid, |d| d.border_r_1().border_color(color::grid()))
                        .children(bar)
                        .child(div().relative().min_w_0().truncate().text_color(fg).child(text))
                });
                let hover = style.hover_color();
                h_flex()
                    .id(SharedString::from(format!("{}-row-{i}", self.id)))
                    .w(px(row_w))
                    .flex_none()
                    .h(px(rh))
                    .text_sm()
                    .when(style.lines == Lines::Stripes && i % 2 == 1 && !selected, |d| {
                        d.bg(color::raised().opacity(0.55))
                    })
                    .when_some(row_style.background.filter(|_| !selected), |d, bg| d.bg(bg))
                    .when(grid, |d| d.border_b_1().border_color(color::grid()))
                    .when(selected, |d| d.bg(style.selection_color()))
                    .when(!selected, |d| d.hover(move |d| d.bg(hover)))
                    .when(clickable, |d| {
                        d.cursor_pointer().on_click(cx.listener(move |this, e: &ClickEvent, _, cx| {
                            this.menu_open = false;
                            let m = e.modifiers();
                            this.click_row(i, m.shift, m.control || m.platform, cx);
                        }))
                    })
                    // Right-click on a row (or its thumbnail): the table's menu (summary, thumbnails)
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(|this, _: &gpui_kit::MouseDownEvent, _, cx| {
                            this.menu_open = !this.menu_open;
                            cx.notify();
                        }),
                    )
                    .children(index_w.map(|w| {
                        div()
                            .flex_none()
                            .w(px(w))
                            .h_full()
                            .px(px(theme::SM))
                            .flex()
                            .items_center()
                            .justify_end()
                            .font_family(fonts::MONO)
                            .text_color(color::text_muted())
                            .child(div().truncate().child((r + 1).to_string()))
                    }))
                    .when(mark_w > 0., |d| {
                        d.child(
                            div()
                                .flex_none()
                                .w(px(mark_w))
                                .h_full()
                                .flex()
                                .items_center()
                                .justify_center()
                                .children(row_color.map(|c| div().size(px(8.)).rounded_full().bg(c))),
                        )
                    })
                    .children(thumb_cell)
                    .children(cells.collect::<Vec<_>>())
                    .test_support()
                    .into_any_element()
            })
            .collect()
    }

    fn toolbar(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let bar = self.options.toolbar.as_ref()?;
        let mut options: Vec<SharedString> = vec![bar.all.clone()];
        options.extend(self.filter_values.iter().cloned());
        let current = match &self.filter {
            Some(f) => self.filter_values.iter().position(|v| v == f).map(|k| k + 1),
            None => Some(0),
        };
        let this = cx.entity().downgrade();
        let menu =
            MenuSelect::new(SharedString::from(format!("{}-filter", self.id)), options, current, move |i, _, cx| {
                let _ = this.update(cx, |t, cx| t.pick_filter(i, cx));
            });
        let shown = self.row_count();
        let mut counts = format!("{shown} {}", bar.noun);
        if self.options.selection != Selection::None && !self.selected_rows.is_empty() {
            counts.push_str(&format!(" · {} selected", self.selected_rows.len()));
        }
        Some(
            h_flex()
                .id(SharedString::from(format!("{}-toolbar", self.id)))
                .flex_none()
                .w_full()
                .h(px(TOOLBAR_H))
                .px(px(theme::SM))
                .gap(px(theme::SM))
                .items_center()
                .bg(color::raised())
                .border_b_1()
                .border_color(color::border())
                .child(div().w(px(168.)).flex_none().child(menu))
                .child(div().flex_1())
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_xs()
                        .text_color(color::text_muted())
                        .child(SharedString::from(counts)),
                ),
        )
    }
}

impl Render for TableView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let widths = self.widths();
        let total = widths.iter().sum::<f32>() + self.lead_width();
        let spare = (total - self.width.get()).max(0.);
        let dx = self.scroll.0.borrow().base_handle.offset().x.as_f32().clamp(-spare, 0.);
        let rows = self.row_count();
        let toolbar = self.toolbar(cx);
        let has_summary = self.options.summary != SummaryStart::Off;
        let top = (!self.options.compact).then(|| {
            let header = self.header(&widths, cx);
            let summary = (has_summary && self.spec.summary).then(|| self.summary_row(&widths, cx));
            let fold = has_summary.then(|| self.fold_bar(cx));
            div()
                .flex_none()
                .w_full()
                .overflow_hidden()
                .when(self.style.header == HeaderStyle::Raised, |d| d.bg(color::raised()))
                .border_b_1()
                .border_color(color::border())
                .child(
                    v_flex()
                        .w(px(total.max(self.width.get())))
                        .ml(px(dx))
                        .child(header)
                        .children(fold)
                        .children(summary),
                )
        });
        let list = uniform_list(SharedString::from(format!("{}-rows", self.id)), rows, cx.processor(Self::rows))
            .with_horizontal_sizing_behavior(ListHorizontalSizingBehavior::Unconstrained)
            .track_scroll(&self.scroll)
            .flex_1()
            .min_h_0()
            .w_full();
        let seen = self.width.clone();
        let entity = cx.entity().downgrade();
        let measure = canvas(
            move |bounds, _, cx| {
                let w = bounds.size.width.as_f32();
                if (seen.get() - w).abs() > 0.5 {
                    seen.set(w);
                    let _ = entity.update(cx, |_, cx| cx.notify());
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full();
        let menu = self.context_menu(cx);
        v_flex()
            .id(SharedString::from(format!("{}-table", self.id)))
            .relative()
            .size_full()
            .min_h_0()
            .overflow_hidden()
            .bg(color::canvas())
            .border_1()
            .border_color(color::border())
            .rounded(px(theme::RADIUS_LG))
            .on_mouse_move(cx.listener(|this, e: &MouseMoveEvent, _, cx| {
                if let Some((j, x0, w0)) = this.drag {
                    this.manual.insert(j, (w0 + e.position.x.as_f32() - x0).max(32.));
                    cx.notify();
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _: &MouseUpEvent, _, cx| {
                    if this.drag.take().is_some() {
                        cx.notify();
                    }
                }),
            )
            .child(measure)
            .children(toolbar)
            .children(top)
            .child(list)
            .children(menu)
    }
}
