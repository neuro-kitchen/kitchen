//! Header, snapshot bar, hunk/gap rows, and unified/split line rendering for [`DiffView`].

use std::ops::Range;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Icon, Selectable as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, ClipboardItem, Context, FontWeight, HighlightStyle, Hsla, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _, StyledText, TestSupportExt as _,
    div, px,
};

use super::{DiffMode, DiffView};
use crate::diff::{DiffLine, LineKind, SplitRow};
use crate::theme::{self, color, fonts};

impl DiffView {
    pub(super) fn header(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let (added, removed) = (self.diff.added(), self.diff.removed());
        let unified = self.diff.unified();
        let copy = Button::new(SharedString::from(format!("{}-copy", self.id)))
            .ghost()
            .min_h(px(theme::TARGET_MIN))
            .min_w(px(theme::TARGET_MIN))
            .icon(IconName::Copy)
            .tooltip("Copy the diff")
            .on_click(move |_, _, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(unified.clone()));
            });
        let all_open = self.expanded.len() == self.diff.gaps().len();
        let gaps = self.diff.gaps().len();
        let unfold = Button::new(SharedString::from(format!("{}-unfold", self.id)))
            .ghost()
            .min_h(px(theme::TARGET_MIN))
            .min_w(px(theme::TARGET_MIN))
            .icon(if all_open { IconName::ChevronUp } else { IconName::ChevronsUpDown })
            .tooltip(if all_open { "Fold the unchanged lines" } else { "Show every line" })
            .on_click(cx.listener(move |this, _, _, cx| {
                if this.expanded.len() == gaps {
                    this.expanded.clear();
                } else {
                    this.expanded = (0..gaps).collect();
                }
                cx.notify();
            }));
        let is_split = self.mode == DiffMode::Split;
        let next_mode = if is_split { DiffMode::Unified } else { DiffMode::Split };
        let mode_toggle = Button::new(SharedString::from(format!("{}-mode-toggle", self.id)))
            .ghost()
            .min_h(px(theme::TARGET_MIN))
            .min_w(px(theme::TARGET_MIN))
            .icon(IconName::Split)
            .label("Split")
            .selected(is_split)
            .tooltip(if is_split { "Switch to unified diff" } else { "Switch to side-by-side diff" })
            .on_click(cx.listener(move |this, _, _, cx| this.set_mode(next_mode, cx)));
        h_flex()
            .w_full()
            .min_h(px(theme::TARGET_MIN + theme::MD))
            .gap(px(theme::SM))
            .px(px(theme::SM))
            .py(px(theme::XS))
            .bg(color::raised())
            .border_b_1()
            .border_color(color::border())
            .when_some(self.title.clone(), |d, t| {
                d.child(div().min_w_0().truncate().text_sm().font_weight(FontWeight::SEMIBOLD).child(t))
            })
            .child(div().text_sm().font_family(fonts::MONO).text_color(color::success()).child(format!("+{added}")))
            .child(div().text_sm().font_family(fonts::MONO).text_color(color::danger()).child(format!("−{removed}")))
            .when(self.diff.json, |d| d.child(div().text_xs().text_color(color::text_muted()).child("JSON, by key")))
            .child(div().flex_1())
            .child(mode_toggle)
            .when(gaps > 0, |d| d.child(unfold))
            .child(copy)
    }

    pub(super) fn snapshot_bar(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        if self.snapshots.is_empty() {
            return None;
        }
        let pills = self.snapshots.iter().enumerate().map(|(i, snap)| {
            let chosen = self.selected_snapshot == Some(i);
            let tip: SharedString = match &snap.summary {
                Some(s) => format!("{} ({s})", snap.label).into(),
                None => snap.label.clone().into(),
            };
            h_flex()
                .id(SharedString::from(format!("{}-snapshot-{i}", self.id)))
                .flex_none()
                .min_h(px(theme::TARGET_MIN))
                .min_w(px(theme::TARGET_MIN))
                .px(px(theme::SM))
                .gap(px(theme::XS))
                .rounded(px(theme::RADIUS_SM))
                .border_1()
                .border_color(if chosen { color::selection_edge() } else { color::border() })
                .bg(if chosen { color::selection() } else { color::control() })
                .when(!chosen, |d| d.hover(|d| d.bg(color::hover())))
                .cursor_pointer()
                .when(chosen, |d| d.child(Icon::new(IconName::Check).size(px(12.)).text_color(color::accent_mark())))
                .child(
                    div()
                        .max_w(px(160.))
                        .truncate()
                        .text_xs()
                        .font_weight(if chosen { FontWeight::SEMIBOLD } else { FontWeight::NORMAL })
                        .text_color(color::text())
                        .child(snap.label.clone()),
                )
                .when_some(snap.summary.clone(), |d, s| {
                    d.child(
                        div()
                            .max_w(px(96.))
                            .truncate()
                            .text_xs()
                            .font_family(fonts::MONO)
                            .text_color(color::text_muted())
                            .child(s),
                    )
                })
                .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
                .on_click(cx.listener(move |this, _, _, cx| this.select_snapshot(i, cx)))
                .test_support()
        });
        Some(
            h_flex()
                .w_full()
                .flex_wrap()
                .gap(px(theme::SM))
                .px(px(theme::SM))
                .py(px(theme::XS))
                .bg(color::panel())
                .border_b_1()
                .border_color(color::border())
                .child(
                    h_flex()
                        .flex_none()
                        .gap(px(theme::XS))
                        .pr(px(theme::XS))
                        .text_xs()
                        .text_color(color::text_muted())
                        .child(Icon::new(IconName::Clock).size(px(12.)))
                        .child("Snapshots"),
                )
                .children(pills),
        )
    }

    pub(super) fn hunk_header(&self, i: usize, fixed_h: Option<f32>, cx: &mut Context<Self>) -> impl IntoElement {
        let h = &self.diff.hunks[i];
        let decided = self.decisions.get(i).copied().flatten();
        let review = self.reviewable.then(|| {
            let accept = Button::new(SharedString::from(format!("{}-accept-{i}", self.id)))
                .min_h(px(theme::TARGET_MIN))
                .min_w(px(theme::TARGET_MIN))
                .icon(IconName::Check)
                .label("Accept")
                .when(decided == Some(true), |b| b.primary())
                .when(decided != Some(true), |b| b.outline())
                .selected(decided == Some(true))
                .tooltip("Keep this change")
                .on_click(cx.listener(move |this, _, _, cx| this.decide(i, true, cx)));
            let reject = Button::new(SharedString::from(format!("{}-reject-{i}", self.id)))
                .min_h(px(theme::TARGET_MIN))
                .min_w(px(theme::TARGET_MIN))
                .icon(IconName::Close)
                .label("Reject")
                .when(decided == Some(false), |b| b.danger())
                .when(decided != Some(false), |b| b.outline())
                .selected(decided == Some(false))
                .tooltip("Drop this change")
                .on_click(cx.listener(move |this, _, _, cx| this.decide(i, false, cx)));
            h_flex().gap(px(theme::SM)).child(accept).child(reject)
        });
        let status = decided.map(|a| {
            let (icon, text, c) = if a {
                (IconName::Check, "Accepted", color::success())
            } else {
                (IconName::Close, "Rejected", color::danger())
            };
            h_flex()
                .gap(px(theme::XS))
                .text_xs()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(c)
                .child(Icon::new(icon).size(px(12.)))
                .child(text)
        });
        let min_row_h = if self.reviewable { theme::TARGET_MIN + theme::MD } else { theme::TARGET_MIN + theme::XS };
        h_flex()
            .w_full()
            .when_some(fixed_h, |d, fh| d.h(px(fh)).flex_none().overflow_hidden())
            .when(fixed_h.is_none(), |d| d.min_h(px(min_row_h)).py(px(theme::XS)))
            .gap(px(theme::SM))
            .px(px(theme::SM))
            .bg(color::raised())
            .border_t_1()
            .border_b_1()
            .border_color(color::border())
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_xs()
                    .font_family(fonts::MONO)
                    .text_color(color::text_muted())
                    .child(h.header()),
            )
            .children(status)
            .children(review)
    }

    pub(super) fn gap_row(
        &self,
        gap: usize,
        len: usize,
        fixed_h: Option<f32>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let label = if len == 1 {
            "⋯ 1 unchanged line".to_string()
        } else {
            format!("⋯ {} unchanged lines", crate::diff::group_digits(len))
        };
        h_flex()
            .id(SharedString::from(format!("{}-gap-{gap}", self.id)))
            .w_full()
            .when_some(fixed_h, |d, fh| d.h(px(fh)).flex_none().overflow_hidden())
            .when(fixed_h.is_none(), |d| d.min_h(px(theme::TARGET_MIN)))
            .px(px(theme::SM))
            .bg(color::panel())
            .text_xs()
            .text_color(color::text_muted())
            .cursor_pointer()
            .hover(|d| d.bg(color::hover()))
            .child(div().min_w_0().truncate().child(label))
            .on_click(cx.listener(move |this, _, _, cx| this.toggle_gap(gap, cx)))
            .test_support()
    }

    pub(super) fn gap_row_open(&self, gap: usize, fixed_h: Option<f32>, cx: &mut Context<Self>) -> impl IntoElement {
        h_flex()
            .id(SharedString::from(format!("{}-gap-{gap}", self.id)))
            .w_full()
            .when_some(fixed_h, |d, fh| d.h(px(fh)).flex_none().overflow_hidden())
            .when(fixed_h.is_none(), |d| d.min_h(px(theme::TARGET_MIN)))
            .px(px(theme::SM))
            .text_xs()
            .text_color(color::text_muted())
            .cursor_pointer()
            .hover(|d| d.bg(color::hover()))
            .child(div().min_w_0().truncate().child("Fold the unchanged lines"))
            .on_click(cx.listener(move |this, _, _, cx| this.toggle_gap(gap, cx)))
            .test_support()
    }

    pub(super) fn note_row(note: SharedString, fixed_h: Option<f32>) -> AnyElement {
        div()
            .w_full()
            .when_some(fixed_h, |d, fh| d.h(px(fh)).flex_none().flex().items_center().overflow_hidden())
            .when(fixed_h.is_none(), |d| d.py(px(theme::XS)))
            .px(px(theme::SM))
            .text_xs()
            .text_color(color::warning())
            .child(div().min_w_0().truncate().child(note))
            .into_any_element()
    }

    pub(super) fn unified_line_row(&self, line_idx: usize, fixed_h: Option<f32>, cx: &mut Context<Self>) -> AnyElement {
        let l = &self.diff.lines[line_idx];
        let (bg, sign, sign_color): (Option<Hsla>, &str, Hsla) = line_tone(l.kind);
        let commentable = self.commentable;
        let num = |n: Option<usize>| {
            div()
                .flex_none()
                .w(px(40.))
                .pr(px(theme::XS))
                .text_right()
                .text_color(color::text_muted())
                .child(n.map(|n| n.to_string()).unwrap_or_default())
        };
        h_flex()
            .id(SharedString::from(format!("{}-line-{line_idx}", self.id)))
            .w_full()
            .when_some(fixed_h, |d, fh| d.h(px(fh)).flex_none().items_center().overflow_hidden())
            .when(fixed_h.is_none(), |d| {
                d.items_start().when(commentable, |d| d.min_h(px(theme::TARGET_MIN)).py(px(theme::XS)))
            })
            .font_family(fonts::MONO)
            .text_xs()
            .when_some(bg, |d, bg| d.bg(bg))
            .when(commentable, |d| {
                d.cursor_pointer()
                    .hover(|d| d.bg(color::hover()))
                    .on_click(cx.listener(move |this, _, window, cx| this.click_line(line_idx, window, cx)))
            })
            .child(num(l.old))
            .child(num(l.new))
            .when(commentable, |d| {
                d.child(
                    div()
                        .flex_none()
                        .w(px(16.))
                        .text_center()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(color::accent_mark())
                        .child("+"),
                )
            })
            .child(
                div()
                    .flex_none()
                    .w(px(16.))
                    .text_center()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(sign_color)
                    .child(sign),
            )
            .child(styled_line_cell(l, fixed_h.is_some()))
            .test_support()
            .into_any_element()
    }

    fn split_half(
        &self,
        elem_id: SharedString,
        line_idx: Option<usize>,
        old_side: bool,
        fixed_h: Option<f32>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(idx) = line_idx else {
            return div()
                .id(elem_id)
                .flex_1()
                .min_w_0()
                .when_some(fixed_h, |d, fh| d.h(px(fh)))
                .when(fixed_h.is_none() && self.commentable, |d| d.min_h(px(theme::TARGET_MIN)))
                .bg(color::chrome().opacity(0.35))
                .when(old_side, |d| d.border_r_1().border_color(color::border()))
                .into_any_element();
        };
        let l = &self.diff.lines[idx];
        let (bg, sign, sign_color) = line_tone(l.kind);
        let line_no = if old_side { l.old } else { l.new };
        let commentable = self.commentable;
        h_flex()
            .id(elem_id)
            .flex_1()
            .min_w_0()
            .when_some(fixed_h, |d, fh| d.h(px(fh)).items_center().overflow_hidden())
            .when(fixed_h.is_none(), |d| {
                d.items_start().when(commentable, |d| d.min_h(px(theme::TARGET_MIN)).py(px(theme::XS)))
            })
            .font_family(fonts::MONO)
            .text_xs()
            .when_some(bg, |d, bg| d.bg(bg))
            .when(old_side, |d| d.border_r_1().border_color(color::border()))
            .when(commentable, |d| {
                d.cursor_pointer()
                    .hover(|d| d.bg(color::hover()))
                    .on_click(cx.listener(move |this, _, window, cx| this.click_line(idx, window, cx)))
            })
            .child(
                div()
                    .flex_none()
                    .w(px(40.))
                    .pr(px(theme::XS))
                    .text_right()
                    .text_color(color::text_muted())
                    .child(line_no.map(|n| n.to_string()).unwrap_or_default()),
            )
            .when(commentable, |d| {
                d.child(
                    div()
                        .flex_none()
                        .w(px(16.))
                        .text_center()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(color::accent_mark())
                        .child("+"),
                )
            })
            .child(
                div()
                    .flex_none()
                    .w(px(16.))
                    .text_center()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(sign_color)
                    .child(sign),
            )
            .child(styled_line_cell(l, fixed_h.is_some()))
            .test_support()
            .into_any_element()
    }

    pub(super) fn split_line_row(&self, sr: SplitRow, fixed_h: Option<f32>, cx: &mut Context<Self>) -> AnyElement {
        let left_id = match sr.left {
            Some(idx) => SharedString::from(format!("{}-line-{idx}", self.id)),
            None => SharedString::from(format!("{}-split-empty-left-{}", self.id, sr.right.unwrap_or(0))),
        };
        let right_id = match sr.right {
            Some(idx) if sr.left == Some(idx) => SharedString::from(format!("{}-line-right-{idx}", self.id)),
            Some(idx) => SharedString::from(format!("{}-line-{idx}", self.id)),
            None => SharedString::from(format!("{}-split-empty-right-{}", self.id, sr.left.unwrap_or(0))),
        };
        // `div().flex().flex_row()` (not `h_flex`) so both side-by-side columns stretch to equal height
        div()
            .flex()
            .flex_row()
            .w_full()
            .when_some(fixed_h, |d, fh| d.h(px(fh)).flex_none().overflow_hidden())
            .child(self.split_half(left_id, sr.left, true, fixed_h, cx))
            .child(self.split_half(right_id, sr.right, false, fixed_h, cx))
            .into_any_element()
    }
}

fn line_tone(kind: LineKind) -> (Option<Hsla>, &'static str, Hsla) {
    match kind {
        LineKind::Context => (None, " ", color::text_muted()),
        LineKind::Added => (Some(color::diff_added()), "+", color::success()),
        LineKind::Removed => (Some(color::diff_removed()), "−", color::danger()),
        LineKind::Summary => (Some(color::control()), "~", color::text_muted()),
    }
}

fn styled_line_cell(l: &DiffLine, single_line: bool) -> AnyElement {
    let text_str = if l.text.is_empty() { SharedString::from(" ") } else { SharedString::from(l.text.clone()) };
    let emph = match l.kind {
        LineKind::Added => Some(color::mix(color::panel(), color::success(), 0.34)),
        LineKind::Removed => Some(color::mix(color::panel(), color::danger(), 0.34)),
        _ => None,
    };
    let content: AnyElement = if let Some(emph_bg) = emph
        && !l.spans.is_empty()
    {
        let highlights: Vec<(Range<usize>, HighlightStyle)> = l
            .spans
            .iter()
            .filter(|s| s.changed && !s.range.is_empty() && s.range.end <= l.text.len())
            .map(|s| {
                (
                    s.range.clone(),
                    HighlightStyle {
                        background_color: Some(emph_bg),
                        font_weight: Some(FontWeight::SEMIBOLD),
                        ..Default::default()
                    },
                )
            })
            .collect();
        if highlights.is_empty() {
            text_str.into_any_element()
        } else {
            StyledText::new(text_str).with_highlights(highlights).into_any_element()
        }
    } else {
        text_str.into_any_element()
    };

    div()
        .flex_1()
        .min_w_0()
        .pr(px(theme::SM))
        .overflow_hidden()
        .when(single_line, |d| d.whitespace_nowrap().truncate())
        .when(l.kind == LineKind::Summary, |d| d.italic())
        .child(content)
        .into_any_element()
}
