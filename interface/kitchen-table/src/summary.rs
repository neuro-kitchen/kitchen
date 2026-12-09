//! Per-column summary strip rendering (missing/unique counts, numeric histograms, top text values).

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, FontWeight, Hsla, InteractiveElement as _, IntoElement, ParentElement as _, SharedString,
    StatefulInteractiveElement as _, Styled as _, div, px, relative,
};
use kitchen_ui::theme::{self, color, fonts};

use crate::TableView;
use crate::compute::{ColumnShape, ColumnSummary, share};
use crate::data::Column;

impl TableView {
    pub(crate) fn data_color() -> Hsla {
        if theme::is_dark() { theme::data(4) } else { theme::data(0) }
    }

    pub(crate) fn summary_row(&self, widths: &[f32], cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let h = self.spec.summary_height;
        let mark = self.mark_spacer(h);
        let thumb = self.thumb_spacer(h);
        let index = self.row_numbers().then(|| {
            div()
                .flex_none()
                .w(px(self.spec.index_width))
                .h(px(h))
                .border_r_1()
                .border_t_1()
                .border_color(color::border())
        });
        let sums = self.summaries.clone();
        let cells = self.data.columns.iter().enumerate().map(|(j, c)| {
            let body: AnyElement = match sums.as_ref().and_then(|s| s.get(j)) {
                None => div().text_color(color::text_muted()).child("Computing…").into_any_element(),
                Some(s) => self.summary_body(c, s).into_any_element(),
            };
            v_flex()
                .id((SharedString::from(format!("{}-sum", self.id)), j))
                .flex_none()
                .w(px(widths[j]))
                .h(px(h))
                .p(px(theme::SM))
                .gap(px(theme::XS))
                .overflow_hidden()
                .text_xs()
                .border_r_1()
                .border_t_1()
                .border_color(color::border())
                .cursor_pointer()
                .when(self.selected == Some(j), |d| d.bg(color::selection()))
                .on_click(cx.listener(move |this, _, _, cx| {
                    let next = if this.selected == Some(j) { None } else { Some(j) };
                    this.select(next, cx);
                }))
                .child(body)
        });
        h_flex().flex_none().children(index).children(mark).children(thumb).children(cells.collect::<Vec<_>>())
    }

    fn summary_body(&self, c: &Column, s: &ColumnSummary) -> impl IntoElement + use<> {
        let kv = |label: &'static str, value: String, warn: bool| {
            h_flex()
                .w_full()
                .gap(px(theme::SM))
                .child(div().flex_none().max_w(relative(0.4)).truncate().text_color(color::text_muted()).child(label))
                .child(
                    div().flex_1().min_w_0().flex().justify_end().child(
                        div()
                            .min_w_0()
                            .truncate()
                            .font_family(fonts::MONO)
                            .text_color(if warn { color::danger() } else { color::text() })
                            .child(value),
                    ),
                )
        };
        let head = v_flex()
            .flex_none()
            .gap(px(2.))
            .child(kv("Missing", format!("{} · {}", s.missing, share(s.missing, s.rows)), s.missing > 0))
            .child(kv("Unique", format!("{} · {}", s.unique, share(s.unique, s.rows)), false));
        let data = Self::data_color();
        let shape: AnyElement = match &s.shape {
            ColumnShape::Histogram { min, max, counts } => {
                let top = counts.iter().copied().max().unwrap_or(0).max(1) as f32;
                let unit = c.unit.as_ref().map(|u| format!(" {u}")).unwrap_or_default();
                v_flex()
                    .flex_1()
                    .min_h_0()
                    .gap(px(2.))
                    .child(
                        h_flex()
                            .flex_1()
                            .min_h(px(16.))
                            .items_end()
                            .gap(px(1.))
                            .border_b_1()
                            .border_color(color::border())
                            .children(
                                counts.iter().map(|&n| {
                                    div().flex_1().min_w_0().h(relative(n as f32 / top)).min_h(px(1.)).bg(data)
                                }),
                            ),
                    )
                    .child(
                        h_flex()
                            .flex_none()
                            .justify_between()
                            .gap(px(theme::SM))
                            .font_family(fonts::MONO)
                            .text_color(color::text_muted())
                            .child(div().min_w_0().truncate().child(format!("{}{unit}", self.spec.format(Some(*min)))))
                            .child(div().min_w_0().truncate().child(format!("{}{unit}", self.spec.format(Some(*max))))),
                    )
                    .into_any_element()
            }
            ColumnShape::Distinct => h_flex()
                .flex_1()
                .justify_center()
                .items_center()
                .gap(px(theme::XS))
                .child(
                    div()
                        .font_family(fonts::MONO)
                        .text_base()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(data)
                        .child(s.unique.to_string()),
                )
                .child(div().text_color(color::text_muted()).child("distinct"))
                .into_any_element(),
            ColumnShape::Top { values, other, others } => {
                let most = values.first().map(|v| v.1).unwrap_or(1).max(1) as f32;
                let line = |label: SharedString, n: usize, frac: f32| {
                    div()
                        .relative()
                        .w_full()
                        .h(px(16.))
                        .rounded(px(theme::RADIUS_SM))
                        .overflow_hidden()
                        .child(
                            div()
                                .absolute()
                                .top_0()
                                .bottom_0()
                                .left_0()
                                .w(relative(frac.clamp(0., 1.)))
                                .bg(data.opacity(0.22)),
                        )
                        .child(
                            h_flex()
                                .relative()
                                .px(px(theme::XS))
                                .gap(px(theme::SM))
                                .child(div().flex_1().min_w_0().truncate().text_color(color::text()).child(label))
                                .child(
                                    div()
                                        .flex_none()
                                        .font_family(fonts::MONO)
                                        .text_color(color::text_muted())
                                        .child(share(n, s.rows)),
                                ),
                        )
                };
                v_flex()
                    .flex_1()
                    .min_h_0()
                    .gap(px(2.))
                    .children(values.iter().map(|(v, n)| line(SharedString::from(v.clone()), *n, *n as f32 / most)))
                    .when(*other > 0, |d| {
                        d.child(line(format!("Other ({others})").into(), *other, *other as f32 / s.rows.max(1) as f32))
                    })
                    .into_any_element()
            }
        };
        v_flex().size_full().gap(px(theme::XS)).child(head).child(shape)
    }
}
