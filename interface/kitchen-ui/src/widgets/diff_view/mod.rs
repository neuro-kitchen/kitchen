//! The diff view: a git-style diff of two texts or two JSON documents, unified or side-by-side,
//! with intra-line token emphasis, folded unchanged runs, snapshot timeline pills, line-anchored
//! review comments, virtualized scrolling for large diffs, and Accept / Reject per hunk.

use std::collections::BTreeSet;
use std::ops::Range;
use std::sync::Arc;

use gpui_kit::component::input::TextareaState;
use gpui_kit::{App, AppContext as _, Context, Entity, EventEmitter, SharedString, UniformListScrollHandle, Window};
use serde::{Deserialize, Serialize};

use crate::diff::{ARRAY_SUMMARY, CONTEXT, Diff, DiffComment, DiffLineAnchor, SnapshotRef, SplitRow};
use crate::theme;

mod comments;
mod rows;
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
}
