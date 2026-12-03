//! The diff view: a git-style diff of two texts or two JSON documents, unified or side-by-side,
//! with intra-line token emphasis, folded unchanged runs, snapshot timeline pills, line-anchored
//! review comments, virtualized scrolling for large diffs, and Accept / Reject per hunk.

use std::collections::BTreeSet;
use std::ops::Range;
use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Textarea, TextareaState};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Icon, Selectable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, ClipboardItem, Context, Entity, EventEmitter, FontWeight, HighlightStyle, Hsla,
    InteractiveElement as _, IntoElement, ParentElement as _, Render, SharedString, StatefulInteractiveElement as _,
    Styled as _, StyledText, TestSupportExt as _, UniformListScrollHandle, Window, div, px, uniform_list,
};
use serde::{Deserialize, Serialize};

use crate::diff::{
    ARRAY_SUMMARY, CONTEXT, Diff, DiffComment, DiffLine, DiffLineAnchor, LineKind, SnapshotRef, SplitRow,
};
use crate::theme::{self, color, fonts};

/// Display row threshold above which plain diffs switch to [`uniform_list`] virtualization.
const VIRTUALIZE_THRESHOLD: usize = 200;

/// Fixed row height (px) in virtualized mode (`>= 24px` WCAG pointer target).
const VIRTUAL_ROW_H: f32 = theme::TARGET_MIN;

/// Fixed row height (px) in virtualized mode when default-sized hunk review buttons are shown.
const VIRTUAL_REVIEW_ROW_H: f32 = theme::TARGET_MIN + theme::MD;

/// Layout mode of [`DiffView`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DiffMode {
    /// One column with interleaved removed (`−`) and added (`+`) lines.
    #[default]
    Unified,
    /// Two side-by-side columns (`old` on the left, `new` on the right).
    Split,
}

/// What [`DiffView`] reports for interactive review, mode switches, and snapshots.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DiffEvent {
    /// A commentable diff line (or its `+` gutter mark) was clicked.
    LineClicked(DiffLineAnchor),
    /// The inline draft composer submitted a new comment.
    CommentAdded {
        /// Line where the comment was written.
        anchor: DiffLineAnchor,
        /// Trimmed comment text.
        body: String,
    },
    /// A comment card's Resolve / Reopen button was clicked.
    CommentResolved {
        /// Comment identifier ([`DiffComment::id`]).
        id: String,
        /// New resolved state (`true`: resolved, `false`: reopened).
        resolved: bool,
    },
    /// A custom action button on a comment card was clicked.
    CommentAction {
        /// Comment identifier ([`DiffComment::id`]).
        id: String,
        /// Action identifier from [`DiffView::comment_actions`].
        action: String,
    },
    /// The layout mode changed between [`DiffMode::Unified`] and [`DiffMode::Split`].
    ModeChanged(DiffMode),
    /// A snapshot pill in the timeline selector was clicked.
    SnapshotSelected(usize),
}

/// What the reviewer decided for a hunk ([`DiffView::reviewable`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HunkDecision {
    /// The hunk ([`Diff::hunks`] index).
    pub hunk: usize,
    /// Accepted (`true`) or rejected.
    pub accept: bool,
}

/// Open inline comment composer state.
struct DraftState {
    line_index: usize,
    pending_text: String,
    input: Option<Entity<TextareaState>>,
}

/// Flattened logical row of the diff body, shared by eager and virtualized rendering.
#[derive(Clone, Debug)]
enum DisplayRow {
    Note(SharedString),
    GapClosed { gap: usize, len: usize },
    GapOpen { gap: usize },
    HunkHeader(usize),
    UnifiedLine(usize),
    SplitLine(SplitRow),
}

/// A git-style diff: added lines on a green tint, removed lines on a red one (the shared
/// success / danger colours, contrast-checked in both themes), intra-line token emphasis on paired
/// edits, unified or side-by-side (`Split`) layout, old and new line numbers, a header per hunk,
/// and the unchanged runs between hunks folded to one line ("⋯ 12 unchanged lines", a click shows
/// them). Each hunk keeps [`CONTEXT`] unchanged lines around its changes.
///
/// [`DiffView::json`] compares JSON by key (sorted keys, long arrays as one summary line: see
/// [`crate::diff`]). [`DiffView::reviewable`] adds Accept / Reject to each hunk; a choice emits
/// [`HunkDecision`] and stays shown. [`DiffView::snapshots`] adds a turn/snapshot timeline bar,
/// and [`DiffView::commentable`] enables line-anchored review comments with custom actions.
pub struct DiffView {
    id: SharedString,
    title: Option<SharedString>,
    diff: Diff,
    mode: DiffMode,
    expanded: BTreeSet<usize>,
    reviewable: bool,
    decisions: Vec<Option<bool>>,
    snapshots: Vec<SnapshotRef>,
    selected_snapshot: Option<usize>,
    commentable: bool,
    comments: Vec<DiffComment>,
    comment_actions: Vec<(SharedString, SharedString)>,
    draft: Option<DraftState>,
    virtual_rows: Arc<Vec<DisplayRow>>,
    scroll: UniformListScrollHandle,
}

impl EventEmitter<HunkDecision> for DiffView {}
impl EventEmitter<DiffEvent> for DiffView {}

impl DiffView {
    /// A view of `diff`. `id` names its elements (unique in the window).
    pub fn new(id: impl Into<SharedString>, diff: Diff) -> Self {
        let decisions = vec![None; diff.hunks.len()];
        Self {
            id: id.into(),
            title: None,
            diff,
            mode: DiffMode::Unified,
            expanded: BTreeSet::new(),
            reviewable: false,
            decisions,
            snapshots: Vec::new(),
            selected_snapshot: None,
            commentable: false,
            comments: Vec::new(),
            comment_actions: Vec::new(),
            draft: None,
            virtual_rows: Arc::new(Vec::new()),
            scroll: UniformListScrollHandle::new(),
        }
    }

    /// The line diff of two texts.
    pub fn text(id: impl Into<SharedString>, old: &str, new: &str) -> Self {
        Self::new(id, Diff::text(old, new, CONTEXT))
    }

    /// Two JSON documents compared by key ([`Diff::json`]): reordered keys are not changes, long
    /// arrays are one line.
    pub fn json(id: impl Into<SharedString>, old: &str, new: &str) -> Self {
        Self::new(id, Diff::json(old, new, CONTEXT, ARRAY_SUMMARY))
    }

    /// A title in the header (a file name: `session.json`).
    pub fn title(mut self, title: impl Into<SharedString>) -> Self {
        self.title = Some(title.into());
        self
    }

    /// Initial [`DiffMode`] (`Unified` by default, or `Split` side-by-side).
    pub fn mode(mut self, mode: DiffMode) -> Self {
        self.mode = mode;
        self
    }

    /// Accept / Reject buttons on each hunk (an agent's proposed change under review).
    pub fn reviewable(mut self, reviewable: bool) -> Self {
        self.reviewable = reviewable;
        self
    }

    /// Snapshot pills shown under the header (`selected` clamped to `snapshots`).
    pub fn snapshots(mut self, snapshots: Vec<SnapshotRef>, selected: usize) -> Self {
        self.selected_snapshot = (!snapshots.is_empty()).then(|| selected.min(snapshots.len() - 1));
        self.snapshots = snapshots;
        self
    }

    /// Enables clicking lines (or their gutter `+`) to compose inline review comments.
    pub fn commentable(mut self, commentable: bool) -> Self {
        self.commentable = commentable;
        self
    }

    /// Initial line-anchored review comments.
    pub fn comments(mut self, comments: Vec<DiffComment>) -> Self {
        self.comments = comments;
        self
    }

    /// Custom action buttons shown on every comment card: `(action_id, button_label)`.
    pub fn comment_actions(mut self, actions: Vec<(SharedString, SharedString)>) -> Self {
        self.comment_actions = actions;
        self
    }

    /// Current layout mode.
    pub fn current_mode(&self) -> DiffMode {
        self.mode
    }

    /// Switches between [`DiffMode::Unified`] and [`DiffMode::Split`], emitting
    /// [`DiffEvent::ModeChanged`] when the mode changes.
    pub fn set_mode(&mut self, mode: DiffMode, cx: &mut Context<Self>) {
        if self.mode != mode {
            self.mode = mode;
            cx.emit(DiffEvent::ModeChanged(mode));
            cx.notify();
        }
    }

    /// Replaces the snapshot timeline pills (`selected` clamped when non-empty).
    pub fn set_snapshots(&mut self, snapshots: Vec<SnapshotRef>, selected: usize, cx: &mut Context<Self>) {
        self.selected_snapshot = (!snapshots.is_empty()).then(|| selected.min(snapshots.len() - 1));
        self.snapshots = snapshots;
        cx.notify();
    }

    /// Currently selected snapshot index, if snapshots are configured.
    pub fn selected_snapshot(&self) -> Option<usize> {
        self.selected_snapshot
    }

    /// Selects snapshot `index` and emits [`DiffEvent::SnapshotSelected`].
    pub fn select_snapshot(&mut self, index: usize, cx: &mut Context<Self>) {
        if index < self.snapshots.len() {
            self.selected_snapshot = Some(index);
            cx.emit(DiffEvent::SnapshotSelected(index));
            cx.notify();
        }
    }

    /// Enables or disables interactive commenting on diff lines.
    pub fn set_commentable(&mut self, commentable: bool, cx: &mut Context<Self>) {
        self.commentable = commentable;
        if !commentable {
            self.draft = None;
        }
        cx.notify();
    }

    /// Whether lines accept inline comments.
    pub fn is_commentable(&self) -> bool {
        self.commentable
    }

    /// Replaces the displayed review comments.
    pub fn set_comments(&mut self, comments: Vec<DiffComment>, cx: &mut Context<Self>) {
        self.comments = comments;
        cx.notify();
    }

    /// Line-anchored comments currently shown.
    pub fn comment_list(&self) -> &[DiffComment] {
        &self.comments
    }

    /// Replaces custom comment card actions: `(action_id, button_label)`.
    pub fn set_comment_actions(&mut self, actions: Vec<(SharedString, SharedString)>, cx: &mut Context<Self>) {
        self.comment_actions = actions;
        cx.notify();
    }

    /// Opens an inline draft composer anchored to `line_index` in [`Diff::lines`].
    pub fn open_draft(&mut self, line_index: usize, window: Option<&mut Window>, cx: &mut Context<Self>) {
        if line_index >= self.diff.lines.len() {
            return;
        }
        let input = window.map(|window| {
            let state =
                cx.new(|cx| TextareaState::new(window, cx).auto_grow(1, 6).placeholder("Add a review comment…"));
            state.update(cx, |s, cx| s.focus(window, cx));
            state
        });
        self.draft = Some(DraftState { line_index, pending_text: String::new(), input });
        cx.notify();
    }

    /// Sets the text of the active inline draft composer (opening one on line `0` if none is open).
    pub fn set_draft_text(&mut self, text: impl Into<SharedString>, window: &mut Window, cx: &mut Context<Self>) {
        let text: SharedString = text.into();
        if self.draft.is_none() && !self.diff.lines.is_empty() {
            self.open_draft(0, Some(window), cx);
        }
        let entity = self.ensure_draft_input(window, cx);
        if let Some(draft) = &mut self.draft {
            draft.pending_text = text.to_string();
        }
        if let Some(input) = entity {
            input.update(cx, |s, cx| s.set_value(text, window, cx));
        }
        cx.notify();
    }

    /// Line index of the open inline draft composer, if any.
    pub fn draft_line(&self) -> Option<usize> {
        self.draft.as_ref().map(|d| d.line_index)
    }

    /// Current text in the inline draft composer, if open.
    pub fn draft_text(&self, cx: &App) -> Option<String> {
        let draft = self.draft.as_ref()?;
        Some(match &draft.input {
            Some(input) => input.read(cx).value().to_string(),
            None => draft.pending_text.clone(),
        })
    }

    /// Submits the active draft composer, emitting [`DiffEvent::CommentAdded`] when non-empty and
    /// closing the composer.
    pub fn submit_draft(&mut self, cx: &mut Context<Self>) {
        let Some(draft) = self.draft.as_ref() else { return };
        let raw = match &draft.input {
            Some(input) => input.read(cx).value().to_string(),
            None => draft.pending_text.clone(),
        };
        let body = raw.trim().to_string();
        let line_index = draft.line_index;
        self.draft = None;
        if !body.is_empty()
            && let Some(anchor) = self.diff.anchor(line_index)
        {
            cx.emit(DiffEvent::CommentAdded { anchor, body });
        }
        cx.notify();
    }

    /// Closes the active inline draft composer without submitting.
    pub fn cancel_draft(&mut self, cx: &mut Context<Self>) {
        if self.draft.take().is_some() {
            cx.notify();
        }
    }

    /// Whether the body is currently rendered via virtualized [`uniform_list`] scrolling.
    pub fn is_virtualized(&self) -> bool {
        self.comments.is_empty() && self.draft.is_none() && self.build_display_rows().len() > VIRTUALIZE_THRESHOLD
    }

    /// Shows another diff (the decisions, open draft, and unfolded runs are cleared).
    pub fn set_diff(&mut self, diff: Diff, cx: &mut Context<Self>) {
        self.decisions = vec![None; diff.hunks.len()];
        self.expanded.clear();
        self.draft = None;
        self.diff = diff;
        cx.notify();
    }

    /// The diff shown.
    pub fn diff(&self) -> &Diff {
        &self.diff
    }

    /// The decision on each hunk so far (`None`: not decided).
    pub fn decisions(&self) -> &[Option<bool>] {
        &self.decisions
    }

    /// Accepts or rejects `hunk` and tells the owner.
    pub fn decide(&mut self, hunk: usize, accept: bool, cx: &mut Context<Self>) {
        if let Some(d) = self.decisions.get_mut(hunk) {
            *d = Some(accept);
            cx.emit(HunkDecision { hunk, accept });
            cx.notify();
        }
    }

    /// Shows (or folds again) the unchanged run [`Diff::gaps`]`[gap]`.
    pub fn toggle_gap(&mut self, gap: usize, cx: &mut Context<Self>) {
        if !self.expanded.remove(&gap) {
            self.expanded.insert(gap);
        }
        cx.notify();
    }

    fn click_line(&mut self, line_index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if !self.commentable {
            return;
        }
        if let Some(anchor) = self.diff.anchor(line_index) {
            cx.emit(DiffEvent::LineClicked(anchor));
            self.open_draft(line_index, Some(window), cx);
        }
    }

    fn toggle_comment_resolved(&mut self, comment_id: &str, cx: &mut Context<Self>) {
        if let Some(c) = self.comments.iter_mut().find(|c| c.id == comment_id) {
            c.resolved = !c.resolved;
            let resolved = c.resolved;
            cx.emit(DiffEvent::CommentResolved { id: comment_id.to_string(), resolved });
            cx.notify();
        }
    }

    fn ensure_draft_input(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<Entity<TextareaState>> {
        let draft = self.draft.as_mut()?;
        if let Some(existing) = &draft.input {
            return Some(existing.clone());
        }
        let initial = draft.pending_text.clone();
        let state = cx.new(|cx| TextareaState::new(window, cx).auto_grow(1, 6).placeholder("Add a review comment…"));
        if !initial.is_empty() {
            state.update(cx, |s, cx| s.set_value(initial, window, cx));
        }
        draft.input = Some(state.clone());
        Some(state)
    }

    fn build_display_rows(&self) -> Vec<DisplayRow> {
        let mut rows = Vec::new();
        if let Some(note) = &self.diff.note {
            rows.push(DisplayRow::Note(SharedString::from(note.clone())));
        }
        if self.diff.is_empty() {
            return rows;
        }
        let gaps = self.diff.gaps();
        let push_lines = |rows: &mut Vec<DisplayRow>, range: Range<usize>| match self.mode {
            DiffMode::Unified => rows.extend(range.map(DisplayRow::UnifiedLine)),
            DiffMode::Split => rows.extend(self.diff.split_range(range).into_iter().map(DisplayRow::SplitLine)),
        };
        let push_gap = |rows: &mut Vec<DisplayRow>, gi: usize, gaps: &[Range<usize>]| {
            let range = gaps[gi].clone();
            if self.expanded.contains(&gi) {
                rows.push(DisplayRow::GapOpen { gap: gi });
                push_lines(rows, range);
            } else {
                rows.push(DisplayRow::GapClosed { gap: gi, len: range.len() });
            }
        };
        let mut gi = 0;
        for hi in 0..self.diff.hunks.len() {
            let start = self.diff.hunks[hi].lines.start;
            while gi < gaps.len() && gaps[gi].end <= start {
                push_gap(&mut rows, gi, &gaps);
                gi += 1;
            }
            rows.push(DisplayRow::HunkHeader(hi));
            match self.mode {
                DiffMode::Unified => rows.extend(self.diff.hunks[hi].lines.clone().map(DisplayRow::UnifiedLine)),
                DiffMode::Split => rows.extend(self.diff.split_rows(hi).into_iter().map(DisplayRow::SplitLine)),
            }
        }
        while gi < gaps.len() {
            push_gap(&mut rows, gi, &gaps);
            gi += 1;
        }
        rows
    }

    fn header(&self, cx: &mut Context<Self>) -> impl IntoElement {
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

    fn snapshot_bar(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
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

    fn hunk_header(&self, i: usize, fixed_h: Option<f32>, cx: &mut Context<Self>) -> impl IntoElement {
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

    fn gap_row(&self, gap: usize, len: usize, fixed_h: Option<f32>, cx: &mut Context<Self>) -> impl IntoElement {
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

    fn gap_row_open(&self, gap: usize, fixed_h: Option<f32>, cx: &mut Context<Self>) -> impl IntoElement {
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

    fn note_row(note: SharedString, fixed_h: Option<f32>) -> AnyElement {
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

    fn unified_line_row(&self, line_idx: usize, fixed_h: Option<f32>, cx: &mut Context<Self>) -> AnyElement {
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

    fn split_line_row(&self, sr: SplitRow, fixed_h: Option<f32>, cx: &mut Context<Self>) -> AnyElement {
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
