//! Review comment threads, draft composer, virtualized row dispatch, and [`Render`] for [`DiffView`].

use std::ops::Range;
use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::Textarea;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _, Render, SharedString,
    StatefulInteractiveElement as _, Styled as _, Window, div, px, uniform_list,
};

use super::{DiffEvent, DiffView, DisplayRow, VIRTUAL_REVIEW_ROW_H, VIRTUAL_ROW_H, VIRTUALIZE_THRESHOLD};
use crate::diff::DiffComment;
use crate::theme::{self, color};

impl DiffView {
    fn comment_card(&self, comment: &DiffComment, cx: &mut Context<Self>) -> AnyElement {
        let cid = comment.id.clone();
        let resolved = comment.resolved;
        let actions = self.comment_actions.iter().map(|(action_id, label)| {
            let cid_click = comment.id.clone();
            let act_click = action_id.to_string();
            Button::new(SharedString::from(format!("{}-comment-action-{}-{action_id}", self.id, comment.id)))
                .outline()
                .min_h(px(theme::TARGET_MIN))
                .min_w(px(theme::TARGET_MIN))
                .label(label.clone())
                .on_click(cx.listener(move |_, _, _, cx| {
                    cx.emit(DiffEvent::CommentAction { id: cid_click.clone(), action: act_click.clone() });
                }))
        });
        let resolve_btn = Button::new(SharedString::from(format!("{}-comment-resolve-{}", self.id, comment.id)))
            .ghost()
            .min_h(px(theme::TARGET_MIN))
            .min_w(px(theme::TARGET_MIN))
            .icon(if resolved { IconName::Undo2 } else { IconName::Check })
            .label(if resolved { "Reopen" } else { "Resolve" })
            .on_click(cx.listener(move |this, _, _, cx| this.toggle_comment_resolved(&cid, cx)));

        div()
            .w_full()
            .px(px(theme::MD))
            .py(px(theme::XS))
            .bg(color::panel())
            .border_b_1()
            .border_color(color::border())
            .child(
                v_flex()
                    .w_full()
                    .min_w_0()
                    .p(px(theme::SM))
                    .gap(px(theme::XS))
                    .rounded(px(theme::RADIUS))
                    .border_1()
                    .border_color(if resolved { color::border() } else { color::accent_mark() })
                    .bg(color::raised())
                    .child(
                        h_flex()
                            .w_full()
                            .gap(px(theme::SM))
                            .flex_wrap()
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(color::text())
                                    .child(comment.author.clone()),
                            )
                            .when_some(comment.timestamp.clone(), |d, ts| {
                                d.child(div().text_xs().text_color(color::text_muted()).child(ts))
                            })
                            .when_some(comment.badge.clone(), |d, badge| {
                                d.child(
                                    div()
                                        .px(px(theme::XS))
                                        .rounded(px(theme::RADIUS_SM))
                                        .border_1()
                                        .border_color(color::accent_mark())
                                        .text_xs()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(color::accent_mark())
                                        .child(badge),
                                )
                            })
                            .when(resolved, |d| {
                                d.child(
                                    h_flex()
                                        .gap(px(theme::XS))
                                        .text_xs()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(color::success())
                                        .child(Icon::new(IconName::Check).size(px(12.)))
                                        .child("Resolved"),
                                )
                            })
                            .child(div().flex_1())
                            .children(actions)
                            .child(resolve_btn),
                    )
                    .child(
                        div()
                            .w_full()
                            .min_w_0()
                            .text_sm()
                            .text_color(if resolved { color::text_muted() } else { color::text() })
                            .child(comment.body.clone()),
                    ),
            )
            .into_any_element()
    }

    fn draft_composer(&mut self, line_idx: usize, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.draft.as_ref().map(|d| d.line_index) != Some(line_idx) {
            return None;
        }
        let input = self.ensure_draft_input(window, cx)?;
        let anchor_label = match self.diff.anchor(line_idx) {
            Some(a) => match (a.old_line, a.new_line) {
                (_, Some(n)) => format!("Comment on line {n}"),
                (Some(o), None) => format!("Comment on old line {o}"),
                _ => "Comment".to_string(),
            },
            None => "Comment".to_string(),
        };
        let submit = Button::new(SharedString::from(format!("{}-draft-submit", self.id)))
            .primary()
            .min_h(px(theme::TARGET_MIN))
            .min_w(px(theme::TARGET_MIN))
            .icon(IconName::Check)
            .label("Comment")
            .on_click(cx.listener(|this, _, _, cx| this.submit_draft(cx)));
        let cancel = Button::new(SharedString::from(format!("{}-draft-cancel", self.id)))
            .outline()
            .min_h(px(theme::TARGET_MIN))
            .min_w(px(theme::TARGET_MIN))
            .label("Cancel")
            .on_click(cx.listener(|this, _, _, cx| this.cancel_draft(cx)));
        Some(
            div()
                .w_full()
                .px(px(theme::MD))
                .py(px(theme::SM))
                .bg(color::panel())
                .border_b_1()
                .border_color(color::border())
                .child(
                    v_flex()
                        .w_full()
                        .min_w_0()
                        .p(px(theme::SM))
                        .gap(px(theme::SM))
                        .rounded(px(theme::RADIUS))
                        .border_1()
                        .border_color(color::accent_mark())
                        .bg(color::raised())
                        .child(
                            div()
                                .text_xs()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(color::text_muted())
                                .child(anchor_label),
                        )
                        .child(div().w_full().child(Textarea::new(&input).w_full()))
                        .child(h_flex().w_full().justify_end().gap(px(theme::SM)).child(cancel).child(submit)),
                )
                .into_any_element(),
        )
    }

    fn append_threads_for_line(
        &mut self,
        line_idx: usize,
        out: &mut Vec<AnyElement>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let matching: Vec<DiffComment> =
            self.comments.iter().filter(|c| c.anchor.line_index == line_idx).cloned().collect();
        for c in &matching {
            out.push(self.comment_card(c, cx));
        }
        if let Some(composer) = self.draft_composer(line_idx, window, cx) {
            out.push(composer);
        }
    }

    fn render_display_row(&self, row: &DisplayRow, fixed_h: Option<f32>, cx: &mut Context<Self>) -> AnyElement {
        match row {
            DisplayRow::Note(note) => Self::note_row(note.clone(), fixed_h),
            DisplayRow::GapClosed { gap, len } => self.gap_row(*gap, *len, fixed_h, cx).into_any_element(),
            DisplayRow::GapOpen { gap } => self.gap_row_open(*gap, fixed_h, cx).into_any_element(),
            DisplayRow::HunkHeader(hi) => self.hunk_header(*hi, fixed_h, cx).into_any_element(),
            DisplayRow::UnifiedLine(idx) => self.unified_line_row(*idx, fixed_h, cx),
            DisplayRow::SplitLine(sr) => self.split_line_row(*sr, fixed_h, cx),
        }
    }

    fn render_virtual_rows(&mut self, range: Range<usize>, _: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let row_h = if self.reviewable { VIRTUAL_REVIEW_ROW_H } else { VIRTUAL_ROW_H };
        let rows = self.virtual_rows.clone();
        range.filter_map(|i| rows.get(i).map(|r| self.render_display_row(r, Some(row_h), cx))).collect()
    }
}

impl Render for DiffView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let display_rows = self.build_display_rows();
        let use_virtual = self.comments.is_empty() && self.draft.is_none() && display_rows.len() > VIRTUALIZE_THRESHOLD;

        let body_el: AnyElement = if self.diff.is_empty() && display_rows.is_empty() {
            v_flex()
                .id(SharedString::from(format!("{}-body", self.id)))
                .flex_1()
                .min_h_0()
                .w_full()
                .child(
                    div()
                        .px(px(theme::SM))
                        .py(px(theme::SM))
                        .text_sm()
                        .text_color(color::text_muted())
                        .child("No changes."),
                )
                .into_any_element()
        } else if use_virtual {
            let count = display_rows.len();
            self.virtual_rows = Arc::new(display_rows);
            uniform_list(
                SharedString::from(format!("{}-body", self.id)),
                count,
                cx.processor(Self::render_virtual_rows),
            )
            .track_scroll(&self.scroll)
            .flex_1()
            .min_h_0()
            .w_full()
            .into_any_element()
        } else {
            let mut body: Vec<AnyElement> = Vec::with_capacity(display_rows.len() + self.comments.len() + 2);
            for row in &display_rows {
                body.push(self.render_display_row(row, None, cx));
                match *row {
                    DisplayRow::UnifiedLine(idx) => self.append_threads_for_line(idx, &mut body, window, cx),
                    DisplayRow::SplitLine(sr) => {
                        if let Some(left) = sr.left {
                            self.append_threads_for_line(left, &mut body, window, cx);
                        }
                        if let Some(right) = sr.right
                            && sr.left != Some(right)
                        {
                            self.append_threads_for_line(right, &mut body, window, cx);
                        }
                    }
                    _ => {}
                }
            }
            if self.diff.is_empty() {
                body.push(
                    div()
                        .px(px(theme::SM))
                        .py(px(theme::SM))
                        .text_sm()
                        .text_color(color::text_muted())
                        .child("No changes.")
                        .into_any_element(),
                );
            }
            v_flex()
                .id(SharedString::from(format!("{}-body", self.id)))
                .flex_1()
                .min_h_0()
                .w_full()
                .overflow_y_scroll()
                .children(body)
                .into_any_element()
        };

        v_flex()
            .id(self.id.clone())
            .size_full()
            .rounded(px(theme::RADIUS_LG))
            .border_1()
            .border_color(color::border())
            .bg(color::panel())
            .overflow_hidden()
            .child(self.header(cx))
            .children(self.snapshot_bar(cx))
            .child(body_el)
    }
}
