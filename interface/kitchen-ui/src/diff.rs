//! Line diffs of two texts, git style, for [`crate::widgets::DiffView`]: added and removed lines
//! with their old and new line numbers, grouped into hunks with a few unchanged lines of context
//! around each change; the unchanged runs between hunks fold away.
//!
//! [`Diff::json`] compares two JSON documents by key instead of by text: both are printed with
//! sorted keys first, so reordered keys are not noise, and a long array (cells, tiles, labels)
//! prints as one line, so a changed array reads as one summary line (`cells: 2,539 → 2,712`)
//! instead of thousands of numbers.
//!
//! Plain data: no UI here, so an app (or its tests) can compute a diff without a window.

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash as _, Hasher as _};
use std::ops::Range;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use similar::{Algorithm, DiffOp, capture_diff_slices};

/// Line-matching algorithm used to compute a text diff.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DiffAlgorithm {
    /// Eugene Myers' shortest-edit-script algorithm (general-purpose default).
    #[default]
    Myers,
    /// Bram Cohen's Patience diff, anchoring on unique lines so moved or edited functions align.
    Patience,
}

impl DiffAlgorithm {
    fn to_similar(self) -> Algorithm {
        match self {
            DiffAlgorithm::Myers => Algorithm::Myers,
            DiffAlgorithm::Patience => Algorithm::Patience,
        }
    }
}

/// What changed on a run of lines of the new text, against the old one: the editor's change
/// marks (git's gutter colours).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineChange {
    /// Lines only in the new text.
    Added,
    /// Lines that replace old ones.
    Modified,
    /// Old lines removed just before this line (`lines` counts them; the mark sits on this line,
    /// or after the last line when they were at the end).
    Removed,
}

/// A run of changed lines of the new text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChangeMark {
    /// The first line (1-based) of the new text.
    pub line: usize,
    /// How many lines: of the new text, or for [`LineChange::Removed`] of the old.
    pub lines: usize,
    /// What changed.
    pub change: LineChange,
}

/// The change marks of `new` against `old`, line by line (Myers), in line order.
pub fn line_changes(old: &str, new: &str) -> Vec<ChangeMark> {
    let a: Vec<&str> = old.lines().collect();
    let b: Vec<&str> = new.lines().collect();
    let mut marks = Vec::new();
    for op in capture_diff_slices(Algorithm::Myers, &a, &b) {
        match op {
            DiffOp::Equal { .. } => {}
            DiffOp::Insert { new_index, new_len, .. } => {
                marks.push(ChangeMark { line: new_index + 1, lines: new_len, change: LineChange::Added })
            }
            DiffOp::Delete { old_len, new_index, .. } => {
                marks.push(ChangeMark { line: new_index + 1, lines: old_len, change: LineChange::Removed })
            }
            // A replacement of unequal length: the lines paired up are modified, the rest added
            // (more new lines) or removed (fewer)
            DiffOp::Replace { old_len, new_index, new_len, .. } => {
                let paired = old_len.min(new_len);
                if paired > 0 {
                    marks.push(ChangeMark { line: new_index + 1, lines: paired, change: LineChange::Modified });
                }
                if new_len > paired {
                    marks.push(ChangeMark {
                        line: new_index + paired + 1,
                        lines: new_len - paired,
                        change: LineChange::Added,
                    });
                } else if old_len > paired {
                    marks.push(ChangeMark {
                        line: new_index + paired + 1,
                        lines: old_len - paired,
                        change: LineChange::Removed,
                    });
                }
            }
        }
    }
    marks
}

/// Unchanged lines shown around each change by default.
pub const CONTEXT: usize = 3;
/// Arrays longer than this print as one summary line in [`Diff::json`] by default.
pub const ARRAY_SUMMARY: usize = 16;

/// What a line of a diff is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineKind {
    /// Unchanged.
    Context,
    /// Only in the new text.
    Added,
    /// Only in the old text.
    Removed,
    /// A long JSON array that changed, as one line (`cells: 2,539 → 2,712`).
    Summary,
}

/// A byte range within [`DiffLine::text`], marked changed or unchanged against its paired line.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct InlineSpan {
    /// Byte range within [`DiffLine::text`].
    pub range: Range<usize>,
    /// Whether these tokens changed relative to the paired line.
    pub changed: bool,
}

/// One line of a diff.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiffLine {
    /// What the line is.
    pub kind: LineKind,
    /// Its line number in the old text (1-based), if it is there.
    pub old: Option<usize>,
    /// Its line number in the new text (1-based), if it is there.
    pub new: Option<usize>,
    /// The line, without its newline.
    pub text: String,
    /// Intra-line token spans when paired in a modified run (empty otherwise).
    pub spans: Vec<InlineSpan>,
}

impl DiffLine {
    /// Coordinates of this line at `line_index` in [`Diff::lines`].
    pub fn anchor(&self, line_index: usize) -> DiffLineAnchor {
        DiffLineAnchor { line_index, old_line: self.old, new_line: self.new }
    }
}

/// Coordinates of a line in [`Diff::lines`], for anchoring review comments.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct DiffLineAnchor {
    /// Zero-based index into [`Diff::lines`].
    pub line_index: usize,
    /// One-based line number in the old text, if present.
    pub old_line: Option<usize>,
    /// One-based line number in the new text, if present.
    pub new_line: Option<usize>,
}

/// A review comment anchored to a line of a [`Diff`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiffComment {
    /// Unique comment identifier.
    pub id: String,
    /// Line where the comment is attached.
    pub anchor: DiffLineAnchor,
    /// Display name of the author (`"Ada"`, `"Agent"`).
    pub author: String,
    /// Optional human-readable timestamp (`"10:14"`).
    pub timestamp: Option<String>,
    /// Comment body text.
    pub body: String,
    /// Whether the comment thread is resolved.
    pub resolved: bool,
    /// Optional provenance or status badge (`"Promoted: Domain"`, `"Agent"`).
    pub badge: Option<String>,
}

/// Self-contained diff context around a commented line, pairing its coordinates and enclosing
/// hunk header with a local unified-diff snippet so an agent can act on the comment without the
/// whole file diff.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommentContextSnippet {
    /// Unified-diff header (`@@ -old,len +new,len @@`) of the hunk containing [`Self::anchor`], if
    /// the line falls inside a hunk.
    pub hunk_header: Option<String>,
    /// Coordinates of the target line in [`Diff::lines`].
    pub anchor: DiffLineAnchor,
    /// Unified-diff lines (` `, `-`, `+`, or `~` for JSON summaries) within `radius` lines around
    /// [`DiffLineAnchor::line_index`].
    pub snippet_unified: String,
}

/// A snapshot offered in [`crate::widgets::DiffView`]'s timeline selector.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SnapshotRef {
    /// Stable snapshot identifier (commit/tree hash or turn id).
    pub id: String,
    /// Short label shown on the pill (`"Base"`, `"Agent Turn 1"`).
    pub label: String,
    /// Optional summary shown alongside or in the tooltip (`"+14 −3"`).
    pub summary: Option<String>,
}

/// One side-by-side row of [`Diff::lines`] indices (`left` = old, `right` = new).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct SplitRow {
    /// Index into [`Diff::lines`] shown in the left (old) column, if any.
    pub left: Option<usize>,
    /// Index into [`Diff::lines`] shown in the right (new) column, if any.
    pub right: Option<usize>,
}

/// A run of changes with its context: [`Diff::lines`]`[lines]`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hunk {
    /// Its lines in [`Diff::lines`].
    pub lines: Range<usize>,
    /// First old line it covers (1-based; the line before it when it covers none).
    pub old_start: usize,
    /// Old lines it covers.
    pub old_len: usize,
    /// First new line it covers (1-based; the line before it when it covers none).
    pub new_start: usize,
    /// New lines it covers.
    pub new_len: usize,
}

impl Hunk {
    /// The unified-diff header: `@@ -12,7 +12,9 @@`.
    pub fn header(&self) -> String {
        format!("@@ -{},{} +{},{} @@", self.old_start, self.old_len, self.new_start, self.new_len)
    }
}

/// The diff of two texts: every line, and the hunks over them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Diff {
    /// Every line of both texts in order: unchanged, removed and added (and, for JSON, summary)
    /// lines.
    pub lines: Vec<DiffLine>,
    /// The changes with their context, in order. Lines outside every hunk are unchanged
    /// ([`Diff::gaps`]).
    pub hunks: Vec<Hunk>,
    /// Compared as JSON ([`Diff::json`]).
    pub json: bool,
    /// Why a JSON comparison fell back to text (a side did not parse).
    pub note: Option<String>,
}

impl Diff {
    /// The line diff of `old` and `new` (Myers), with `context` unchanged lines around each change.
    pub fn text(old: &str, new: &str, context: usize) -> Diff {
        Self::text_with(old, new, context, DiffAlgorithm::Myers)
    }

    /// The line diff of `old` and `new` using `algorithm`, with `context` unchanged lines around
    /// each change and intra-line token spans on paired modified lines.
    pub fn text_with(old: &str, new: &str, context: usize, algorithm: DiffAlgorithm) -> Diff {
        let (a, b): (Vec<&str>, Vec<&str>) = (old.lines().collect(), new.lines().collect());
        let mut lines = walk(algorithm.to_similar(), &a, &b, |i| a[i].to_string(), |i| b[i].to_string());
        populate_inline_spans(&mut lines);
        let hunks = hunks(&lines, context);
        Diff { lines, hunks, json: false, note: None }
    }

    /// Source-code diff using [`DiffAlgorithm::Patience`] so moved or edited functions stay aligned.
    pub fn code(old: &str, new: &str, context: usize) -> Diff {
        Self::text_with(old, new, context, DiffAlgorithm::Patience)
    }

    /// The diff of two JSON documents compared by key ([`Diff::json_values`]); when a side does
    /// not parse, the text diff with a [`Diff::note`] saying why.
    pub fn json(old: &str, new: &str, context: usize, array_summary: usize) -> Diff {
        let parse = |s: &str| if s.trim().is_empty() { Ok(Value::Null) } else { serde_json::from_str::<Value>(s) };
        match (parse(old), parse(new)) {
            (Ok(a), Ok(b)) => Diff::json_values(&a, &b, context, array_summary),
            (a, b) => {
                let which = if a.is_err() { "old" } else { "new" };
                let e = a.err().or(b.err()).map(|e| e.to_string()).unwrap_or_default();
                Diff {
                    note: Some(format!("The {which} side is not JSON ({e}); compared as text.")),
                    ..Diff::text(old, new, context)
                }
            }
        }
    }

    /// The diff of two JSON values: both printed with sorted keys (two-space indent), arrays
    /// longer than `array_summary` as one line each, then compared line by line. A changed long
    /// array becomes one [`LineKind::Summary`] line. Trailing commas are not compared, so adding
    /// a key at the end does not mark the line before it as changed.
    pub fn json_values(old: &Value, new: &Value, context: usize, array_summary: usize) -> Diff {
        let (a, b) = (print_json(old, array_summary), print_json(new, array_summary));
        let (ka, kb): (Vec<&str>, Vec<&str>) =
            (a.iter().map(|l| l.key.as_str()).collect(), b.iter().map(|l| l.key.as_str()).collect());
        let mut lines = walk(Algorithm::Myers, &ka, &kb, |i| a[i].display.clone(), |i| b[i].display.clone());
        merge_summaries(&mut lines, &a, &b);
        populate_inline_spans(&mut lines);
        let hunks = hunks(&lines, context);
        Diff { lines, hunks, json: true, note: None }
    }

    /// Anchor coordinates for `line_index` in [`Diff::lines`], if within bounds.
    pub fn anchor(&self, line_index: usize) -> Option<DiffLineAnchor> {
        self.lines.get(line_index).map(|l| l.anchor(line_index))
    }

    /// Extracts a self-contained [`CommentContextSnippet`] around `line_index` covering up to
    /// `radius` neighbouring lines in [`Diff::lines`] on each side, plus the enclosing
    /// [`Hunk::header`] when `line_index` lies inside a hunk. Returns `None` when `line_index` is
    /// out of bounds.
    pub fn context_snippet(&self, line_index: usize, radius: usize) -> Option<CommentContextSnippet> {
        let anchor = self.anchor(line_index)?;
        let hunk_header = self.hunks.iter().find(|h| h.lines.contains(&line_index)).map(Hunk::header);
        let start = line_index.saturating_sub(radius);
        let end = line_index.saturating_add(radius).saturating_add(1).min(self.lines.len());
        let mut snippet_unified = String::new();
        for l in &self.lines[start..end] {
            push_unified_line(&mut snippet_unified, l);
        }
        Some(CommentContextSnippet { hunk_header, anchor, snippet_unified })
    }

    /// Side-by-side rows for `hunk_index`, pairing consecutive [`LineKind::Removed`] and
    /// [`LineKind::Added`] runs next to each other. Empty when `hunk_index` is out of bounds.
    pub fn split_rows(&self, hunk_index: usize) -> Vec<SplitRow> {
        let Some(hunk) = self.hunks.get(hunk_index) else { return Vec::new() };
        self.split_range(hunk.lines.clone())
    }

    /// Side-by-side rows for an arbitrary line range of [`Diff::lines`] (such as an unfolded gap).
    pub fn split_range(&self, range: Range<usize>) -> Vec<SplitRow> {
        let end = range.end.min(self.lines.len());
        let mut i = range.start.min(end);
        let mut out = Vec::with_capacity(end.saturating_sub(i));
        while i < end {
            match self.lines[i].kind {
                LineKind::Context | LineKind::Summary => {
                    out.push(SplitRow { left: Some(i), right: Some(i) });
                    i += 1;
                }
                LineKind::Removed | LineKind::Added => {
                    let r_start = i;
                    while i < end && self.lines[i].kind == LineKind::Removed {
                        i += 1;
                    }
                    let r_end = i;
                    let a_start = i;
                    while i < end && self.lines[i].kind == LineKind::Added {
                        i += 1;
                    }
                    let a_end = i;
                    let r_len = r_end - r_start;
                    let a_len = a_end - a_start;
                    for k in 0..r_len.max(a_len) {
                        out.push(SplitRow {
                            left: (k < r_len).then_some(r_start + k),
                            right: (k < a_len).then_some(a_start + k),
                        });
                    }
                }
            }
        }
        out
    }

    /// Whether the texts are the same.
    pub fn is_empty(&self) -> bool {
        self.hunks.is_empty()
    }

    /// Lines added (summary lines count as one added and one removed).
    pub fn added(&self) -> usize {
        self.lines.iter().filter(|l| matches!(l.kind, LineKind::Added | LineKind::Summary)).count()
    }

    /// Lines removed (summary lines count as one added and one removed).
    pub fn removed(&self) -> usize {
        self.lines.iter().filter(|l| matches!(l.kind, LineKind::Removed | LineKind::Summary)).count()
    }

    /// The unchanged runs outside the hunks, as ranges of [`Diff::lines`]: before the first hunk,
    /// between hunks and after the last (empty runs left out). `gaps()[i]` comes before
    /// `hunks[i]` when it ends where that hunk starts.
    pub fn gaps(&self) -> Vec<Range<usize>> {
        let mut out = Vec::new();
        let mut at = 0;
        for h in &self.hunks {
            if h.lines.start > at {
                out.push(at..h.lines.start);
            }
            at = h.lines.end;
        }
        if at < self.lines.len() {
            out.push(at..self.lines.len());
        }
        out
    }

    /// The diff as unified-diff text (hunk headers, then ` `, `-`, `+` lines; a summary line as
    /// `~`).
    pub fn unified(&self) -> String {
        let mut out = String::new();
        for h in &self.hunks {
            out.push_str(&h.header());
            out.push('\n');
            for l in &self.lines[h.lines.clone()] {
                push_unified_line(&mut out, l);
            }
        }
        out
    }

    /// The old text with the accepted hunks applied (`accepted[i]` for `hunks[i]`; missing
    /// entries are rejected): an agent's proposed change, reviewed. `None` for a JSON diff (its
    /// lines are a printout, not the document).
    pub fn apply(&self, accepted: &[bool]) -> Option<String> {
        if self.json {
            return None;
        }
        let hunk_of = |i: usize| self.hunks.iter().position(|h| h.lines.contains(&i));
        let mut out: Vec<&str> = Vec::new();
        for (i, l) in self.lines.iter().enumerate() {
            let take = match l.kind {
                LineKind::Context | LineKind::Summary => true,
                LineKind::Added => hunk_of(i).is_some_and(|h| accepted.get(h).copied().unwrap_or(false)),
                LineKind::Removed => !hunk_of(i).is_some_and(|h| accepted.get(h).copied().unwrap_or(false)),
            };
            if take {
                out.push(&l.text);
            }
        }
        let mut s = out.join("\n");
        if !s.is_empty() {
            s.push('\n');
        }
        Some(s)
    }
}

fn push_unified_line(out: &mut String, l: &DiffLine) {
    out.push(match l.kind {
        LineKind::Context => ' ',
        LineKind::Added => '+',
        LineKind::Removed => '-',
        LineKind::Summary => '~',
    });
    out.push_str(&l.text);
    out.push('\n');
}

/// Every line of both sides in order, from the line ops of `a` and `b`.
fn walk<K: Eq + std::hash::Hash>(
    algorithm: Algorithm,
    a: &[K],
    b: &[K],
    old_text: impl Fn(usize) -> String,
    new_text: impl Fn(usize) -> String,
) -> Vec<DiffLine> {
    let mut lines = Vec::with_capacity(a.len().max(b.len()));
    let removed = |lines: &mut Vec<DiffLine>, from: usize, len: usize| {
        lines.extend((from..from + len).map(|i| DiffLine {
            kind: LineKind::Removed,
            old: Some(i + 1),
            new: None,
            text: old_text(i),
            spans: Vec::new(),
        }));
    };
    let added = |lines: &mut Vec<DiffLine>, from: usize, len: usize| {
        lines.extend((from..from + len).map(|i| DiffLine {
            kind: LineKind::Added,
            old: None,
            new: Some(i + 1),
            text: new_text(i),
            spans: Vec::new(),
        }));
    };
    for op in capture_diff_slices(algorithm, a, b) {
        match op {
            DiffOp::Equal { old_index, new_index, len } => {
                // The new side's text: a trailing comma that came or went shows as it is now
                lines.extend((0..len).map(|k| DiffLine {
                    kind: LineKind::Context,
                    old: Some(old_index + k + 1),
                    new: Some(new_index + k + 1),
                    text: new_text(new_index + k),
                    spans: Vec::new(),
                }));
            }
            DiffOp::Delete { old_index, old_len, .. } => removed(&mut lines, old_index, old_len),
            DiffOp::Insert { new_index, new_len, .. } => added(&mut lines, new_index, new_len),
            DiffOp::Replace { old_index, old_len, new_index, new_len } => {
                removed(&mut lines, old_index, old_len);
                added(&mut lines, new_index, new_len);
            }
        }
    }
    lines
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum TokenClass {
    Word,
    Space,
    Punct,
}

fn token_class(c: char) -> TokenClass {
    if c.is_alphanumeric() || c == '_' {
        TokenClass::Word
    } else if c.is_whitespace() {
        TokenClass::Space
    } else {
        TokenClass::Punct
    }
}

/// Partitions `s` into word, whitespace, and punctuation slices with exact UTF-8 byte ranges.
fn tokenize_slices(s: &str) -> Vec<(&str, Range<usize>)> {
    let mut out = Vec::new();
    let mut chars = s.char_indices().peekable();
    while let Some((start, ch)) = chars.next() {
        let cls = token_class(ch);
        let mut end = start + ch.len_utf8();
        if cls != TokenClass::Punct {
            while let Some(&(next_idx, next_ch)) = chars.peek() {
                if token_class(next_ch) == cls {
                    end = next_idx + next_ch.len_utf8();
                    chars.next();
                } else {
                    break;
                }
            }
        }
        out.push((&s[start..end], start..end));
    }
    out
}

fn push_span(spans: &mut Vec<InlineSpan>, range: Range<usize>, changed: bool) {
    if range.is_empty() {
        return;
    }
    if let Some(last) = spans.last_mut()
        && last.changed == changed
        && last.range.end == range.start
    {
        last.range.end = range.end;
        return;
    }
    spans.push(InlineSpan { range, changed });
}

/// Computes coalesced intra-line word/punctuation spans for a paired `(old, new)` modified line.
fn inline_pair(old: &str, new: &str) -> (Vec<InlineSpan>, Vec<InlineSpan>) {
    if old == new {
        return (Vec::new(), Vec::new());
    }
    let a_toks = tokenize_slices(old);
    let b_toks = tokenize_slices(new);
    let a_words: Vec<&str> = a_toks.iter().map(|t| t.0).collect();
    let b_words: Vec<&str> = b_toks.iter().map(|t| t.0).collect();
    let mut old_spans = Vec::new();
    let mut new_spans = Vec::new();
    for op in capture_diff_slices(Algorithm::Myers, &a_words, &b_words) {
        match op {
            DiffOp::Equal { old_index, new_index, len } => {
                if len > 0 {
                    push_span(&mut old_spans, a_toks[old_index].1.start..a_toks[old_index + len - 1].1.end, false);
                    push_span(&mut new_spans, b_toks[new_index].1.start..b_toks[new_index + len - 1].1.end, false);
                }
            }
            DiffOp::Delete { old_index, old_len, .. } => {
                if old_len > 0 {
                    push_span(&mut old_spans, a_toks[old_index].1.start..a_toks[old_index + old_len - 1].1.end, true);
                }
            }
            DiffOp::Insert { new_index, new_len, .. } => {
                if new_len > 0 {
                    push_span(&mut new_spans, b_toks[new_index].1.start..b_toks[new_index + new_len - 1].1.end, true);
                }
            }
            DiffOp::Replace { old_index, old_len, new_index, new_len } => {
                if old_len > 0 {
                    push_span(&mut old_spans, a_toks[old_index].1.start..a_toks[old_index + old_len - 1].1.end, true);
                }
                if new_len > 0 {
                    push_span(&mut new_spans, b_toks[new_index].1.start..b_toks[new_index + new_len - 1].1.end, true);
                }
            }
        }
    }
    (old_spans, new_spans)
}

/// Populates [`DiffLine::spans`] on paired `Removed` + `Added` runs.
fn populate_inline_spans(lines: &mut [DiffLine]) {
    let mut i = 0;
    while i < lines.len() {
        if lines[i].kind != LineKind::Removed {
            i += 1;
            continue;
        }
        let r_start = i;
        while i < lines.len() && lines[i].kind == LineKind::Removed {
            i += 1;
        }
        let r_end = i;
        let a_start = i;
        while i < lines.len() && lines[i].kind == LineKind::Added {
            i += 1;
        }
        let a_end = i;
        let paired = (r_end - r_start).min(a_end - a_start);
        for k in 0..paired {
            let (old_spans, new_spans) = inline_pair(&lines[r_start + k].text, &lines[a_start + k].text);
            lines[r_start + k].spans = old_spans;
            lines[a_start + k].spans = new_spans;
        }
    }
}

/// The hunks over `lines`: each change with up to `context` unchanged lines on either side;
/// changes whose context touches or overlaps join into one hunk.
fn hunks(lines: &[DiffLine], context: usize) -> Vec<Hunk> {
    let mut ranges: Vec<Range<usize>> = Vec::new();
    for (i, l) in lines.iter().enumerate() {
        if l.kind == LineKind::Context {
            continue;
        }
        let r = i.saturating_sub(context)..(i + 1 + context).min(lines.len());
        match ranges.last_mut() {
            Some(last) if r.start <= last.end => last.end = last.end.max(r.end),
            _ => ranges.push(r),
        }
    }
    ranges
        .into_iter()
        .map(|r| {
            let before = &lines[..r.start];
            let old_before = before.iter().filter(|l| l.old.is_some()).count();
            let new_before = before.iter().filter(|l| l.new.is_some()).count();
            let inside = &lines[r.clone()];
            let old_len = inside.iter().filter(|l| l.old.is_some()).count();
            let new_len = inside.iter().filter(|l| l.new.is_some()).count();
            Hunk {
                lines: r,
                old_start: if old_len > 0 { old_before + 1 } else { old_before },
                old_len,
                new_start: if new_len > 0 { new_before + 1 } else { new_before },
                new_len,
            }
        })
        .collect()
}

/// A printed JSON line: what is compared, what is shown, and the long array it stands for.
struct JsonLine {
    key: String,
    display: String,
    array: Option<(String, usize)>,
}

/// `v` printed with sorted keys, two-space indent, long arrays as one line.
fn print_json(v: &Value, array_summary: usize) -> Vec<JsonLine> {
    let mut out = Vec::new();
    print_value(v, 0, "", None, false, array_summary, &mut out);
    out
}

fn print_value(
    v: &Value,
    depth: usize,
    prefix: &str,
    label: Option<&str>,
    comma: bool,
    max: usize,
    out: &mut Vec<JsonLine>,
) {
    let pad = "  ".repeat(depth);
    let c = if comma { "," } else { "" };
    let mut line = |body: String, array: Option<(String, usize)>, hash: Option<u64>| {
        let key = match hash {
            Some(h) => format!("{pad}{prefix}{body}#{h:016x}"),
            None => format!("{pad}{prefix}{body}"),
        };
        out.push(JsonLine { display: format!("{pad}{prefix}{body}{c}"), key, array });
    };
    match v {
        Value::Object(map) if !map.is_empty() => {
            line("{".into(), None, None);
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort();
            let n = keys.len();
            for (i, k) in keys.into_iter().enumerate() {
                let p = format!("{}: ", Value::String(k.clone()));
                print_value(&map[k], depth + 1, &p, Some(k), i + 1 < n, max, out);
            }
            out.push(JsonLine { key: format!("{pad}}}"), display: format!("{pad}}}{c}"), array: None });
        }
        Value::Array(items) if items.len() > max => {
            let mut h = DefaultHasher::new();
            serde_json::to_string(v).unwrap_or_default().hash(&mut h);
            let name = label.unwrap_or("items").to_string();
            line(format!("[{} items]", group_digits(items.len())), Some((name, items.len())), Some(h.finish()));
        }
        Value::Array(items) if !items.is_empty() => {
            line("[".into(), None, None);
            let n = items.len();
            for (i, item) in items.iter().enumerate() {
                print_value(item, depth + 1, "", label, i + 1 < n, max, out);
            }
            out.push(JsonLine { key: format!("{pad}]"), display: format!("{pad}]{c}"), array: None });
        }
        _ => line(serde_json::to_string(v).unwrap_or_default(), None, None),
    }
}

/// In each run of changes, a removed long array and an added one of the same name become one
/// summary line (`cells: 2,539 → 2,712`).
fn merge_summaries(lines: &mut Vec<DiffLine>, a: &[JsonLine], b: &[JsonLine]) {
    let array_of = |l: &DiffLine| match l.kind {
        LineKind::Removed => l.old.and_then(|n| a[n - 1].array.clone()),
        LineKind::Added => l.new.and_then(|n| b[n - 1].array.clone()),
        _ => None,
    };
    let mut i = 0;
    while i < lines.len() {
        if lines[i].kind == LineKind::Context {
            i += 1;
            continue;
        }
        let end = (i..lines.len()).find(|&j| lines[j].kind == LineKind::Context).unwrap_or(lines.len());
        let mut drop = Vec::new();
        for r in i..end {
            if lines[r].kind != LineKind::Removed {
                continue;
            }
            let Some((name, old_len)) = array_of(&lines[r]) else { continue };
            let found = (i..end).find(|&j| {
                !drop.contains(&j)
                    && lines[j].kind == LineKind::Added
                    && array_of(&lines[j]).is_some_and(|(n, _)| n == name)
            });
            if let Some(j) = found {
                let new_len = array_of(&lines[j]).map(|(_, n)| n).unwrap_or(0);
                let pad: String = lines[r].text.chars().take_while(|c| *c == ' ').collect();
                let text = if old_len == new_len {
                    format!("{pad}{name}: {} items, changed", group_digits(new_len))
                } else {
                    format!("{pad}{name}: {} → {}", group_digits(old_len), group_digits(new_len))
                };
                lines[r] =
                    DiffLine { kind: LineKind::Summary, old: lines[r].old, new: lines[j].new, text, spans: Vec::new() };
                drop.push(j);
            }
        }
        drop.sort_unstable();
        for j in drop.iter().rev() {
            lines.remove(*j);
        }
        i = end - drop.len();
    }
}

/// `2539` → `"2,539"`.
pub fn group_digits(n: usize) -> String {
    let s = n.to_string();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    for (i, ch) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn change_marks_say_what_changed_on_which_lines() {
        let old = "a\nb\nc\nd\ne\n";
        let new = "a\nB\nc\nx\ny\nd\n";
        assert_eq!(
            super::line_changes(old, new),
            vec![
                ChangeMark { line: 2, lines: 1, change: LineChange::Modified },
                ChangeMark { line: 4, lines: 2, change: LineChange::Added },
                ChangeMark { line: 7, lines: 1, change: LineChange::Removed },
            ]
        );
        assert!(super::line_changes(old, old).is_empty());
        // One line replaced by two: modified, then added
        assert_eq!(
            super::line_changes("a\nb\n", "a\nB\nc\n"),
            vec![
                ChangeMark { line: 2, lines: 1, change: LineChange::Modified },
                ChangeMark { line: 3, lines: 1, change: LineChange::Added }
            ]
        );
    }

    use super::*;
    use serde_json::json;

    fn kinds(d: &Diff) -> String {
        d.lines
            .iter()
            .map(|l| match l.kind {
                LineKind::Context => ' ',
                LineKind::Added => '+',
                LineKind::Removed => '-',
                LineKind::Summary => '~',
            })
            .collect()
    }

    #[test]
    fn text_diff_numbers_lines_and_folds_context() {
        let old: String = (1..=20).map(|i| format!("line {i}\n")).collect();
        let new = old.replace("line 5\n", "line five\n").replace("line 18\n", "line 18\nline 18b\n");
        let d = Diff::text(&old, &new, 2);
        assert_eq!(d.added(), 2);
        assert_eq!(d.removed(), 1);
        assert_eq!(d.hunks.len(), 2, "two changes far apart: two hunks");
        let h = &d.hunks[0];
        assert_eq!(h.header(), "@@ -3,5 +3,5 @@");
        let first: Vec<&DiffLine> = d.lines[h.lines.clone()].iter().collect();
        assert_eq!(first[2].kind, LineKind::Removed);
        assert_eq!((first[2].old, first[2].new), (Some(5), None));
        assert_eq!(first[3].kind, LineKind::Added);
        assert_eq!((first[3].old, first[3].new), (None, Some(5)));
        assert_eq!(d.hunks[1].header(), "@@ -17,4 +17,5 @@");
        // Unchanged runs: before the first hunk, between, none after (the change is near the end)
        let gaps = d.gaps();
        assert_eq!(gaps.len(), 2);
        assert_eq!(gaps[0], 0..2);
        assert_eq!(gaps[1].len(), 9);
        assert!(d.gaps().iter().flat_map(|g| d.lines[g.clone()].iter()).all(|l| l.kind == LineKind::Context));
    }

    #[test]
    fn near_changes_share_a_hunk() {
        let d = Diff::text("a\nb\nc\nd\ne\n", "a\nB\nc\nD\ne\n", 3);
        assert_eq!(d.hunks.len(), 1);
        assert_eq!(kinds(&d), " -+ -+ ");
        assert!(Diff::text("same\n", "same\n", 3).is_empty());
    }

    #[test]
    fn apply_takes_only_accepted_hunks() {
        let old: String = (1..=20).map(|i| format!("l{i}\n")).collect();
        let new = old.replace("l2\n", "two\n").replace("l19\n", "nineteen\n");
        let d = Diff::text(&old, &new, 1);
        assert_eq!(d.hunks.len(), 2);
        assert_eq!(d.apply(&[true, true]).unwrap(), new);
        assert_eq!(d.apply(&[false, false]).unwrap(), old);
        assert_eq!(d.apply(&[false, true]).unwrap(), old.replace("l19\n", "nineteen\n"));
        assert!(d.unified().starts_with("@@ -1,3 +1,3 @@\n l1\n-l2\n+two\n"), "{}", d.unified());
    }

    #[test]
    fn json_ignores_key_order_and_trailing_commas() {
        let old = r#"{"b": 1, "a": {"y": 2, "x": 1}}"#;
        let new = r#"{"a": {"x": 1, "y": 2}, "b": 1}"#;
        assert!(Diff::json(old, new, CONTEXT, ARRAY_SUMMARY).is_empty());
        // A key added at the end changes one line only
        let d = Diff::json(r#"{"a": 1}"#, r#"{"a": 1, "b": 2}"#, CONTEXT, ARRAY_SUMMARY);
        assert_eq!(kinds(&d), "  + ");
        assert_eq!(d.lines[1].text, r#"  "a": 1,"#);
        assert_eq!(d.lines[2].text, r#"  "b": 2"#);
    }

    #[test]
    fn json_long_arrays_are_one_summary_line() {
        let old =
            json!({"cells": (0..2539).collect::<Vec<_>>(), "image": "slide-01", "tiles": (0..40).collect::<Vec<_>>()});
        let new =
            json!({"tiles": (0..40).collect::<Vec<_>>(), "image": "slide-01", "cells": (0..2712).collect::<Vec<_>>()});
        let d = Diff::json_values(&old, &new, CONTEXT, ARRAY_SUMMARY);
        assert_eq!(d.lines.len(), 5, "{:#?}", d.lines);
        assert_eq!(kinds(&d), " ~   ");
        assert_eq!(d.lines[1].text, "  cells: 2,539 → 2,712");
        assert_eq!(d.lines[3].text, r#"  "tiles": [40 items]"#);
        // Same length, other values: still a change
        let d = Diff::json_values(
            &json!({"cells": (0..100).collect::<Vec<_>>()}),
            &json!({"cells": (1..101).collect::<Vec<_>>()}),
            CONTEXT,
            ARRAY_SUMMARY,
        );
        assert_eq!(d.lines[1].text, "  cells: 100 items, changed");
        // Short arrays print element by element
        let d = Diff::json_values(&json!({"steps": [1, 2]}), &json!({"steps": [1, 3]}), CONTEXT, ARRAY_SUMMARY);
        assert_eq!(kinds(&d), "   -+  ");
    }

    #[test]
    fn json_that_does_not_parse_falls_back_to_text() {
        let d = Diff::json("{\"a\": 1}", "{oops", CONTEXT, ARRAY_SUMMARY);
        assert!(!d.json);
        assert!(d.note.as_deref().is_some_and(|n| n.starts_with("The new side is not JSON")));
        assert_eq!(d.added(), 1);
    }

    #[test]
    fn digits_are_grouped() {
        assert_eq!(group_digits(0), "0");
        assert_eq!(group_digits(999), "999");
        assert_eq!(group_digits(2539), "2,539");
        assert_eq!(group_digits(1234567), "1,234,567");
    }

    #[test]
    fn patience_code_diff_keeps_function_boundaries_aligned() {
        let old = "\
fn alpha() -> i32 {
    let x = 1;
    x
}
";
        let new = "\
fn prep() -> i32 {
    let x = 0;
    x
}

fn alpha() -> i32 {
    let x = 1;
    x
}
";
        let d = Diff::code(old, new, CONTEXT);
        assert_eq!(d.removed(), 0, "inserting a function before alpha removes nothing: {:#?}", d.lines);
        assert_eq!(d.added(), 5);
        assert_eq!(d.apply(&[true]).unwrap(), new);
        assert_eq!(DiffAlgorithm::default(), DiffAlgorithm::Myers);
        let myers = Diff::text_with(old, new, CONTEXT, DiffAlgorithm::Myers);
        assert_eq!(myers.apply(&[true]).unwrap(), new);
    }

    #[test]
    fn inline_spans_pinpoint_changed_tokens_with_utf8_safety() {
        let old = "def find_cells(image, threshold=0.5, unit=\"µV\"):";
        let new = "def find_cells(image, threshold=0.45, unit=\"mV\"):";
        let d = Diff::text(old, new, CONTEXT);
        assert_eq!(d.lines.len(), 2);
        let (rem, add) = (&d.lines[0], &d.lines[1]);
        assert_eq!(rem.kind, LineKind::Removed);
        assert_eq!(add.kind, LineKind::Added);

        // Changed substrings in old and new must be exact token edits
        let rem_changed: Vec<&str> =
            rem.spans.iter().filter(|s| s.changed).map(|s| &rem.text[s.range.clone()]).collect();
        let add_changed: Vec<&str> =
            add.spans.iter().filter(|s| s.changed).map(|s| &add.text[s.range.clone()]).collect();
        assert_eq!(rem_changed, vec!["5", "µV"]);
        assert_eq!(add_changed, vec!["45", "mV"]);

        // Spans partition the entire byte length contiguously
        assert_eq!(rem.spans.first().unwrap().range.start, 0);
        assert_eq!(rem.spans.last().unwrap().range.end, rem.text.len());
        assert_eq!(add.spans.first().unwrap().range.start, 0);
        assert_eq!(add.spans.last().unwrap().range.end, add.text.len());
        for w in rem.spans.windows(2) {
            assert_eq!(w[0].range.end, w[1].range.start);
        }

        // Pure insertions have empty inline spans
        let ins = Diff::text("a\n", "a\nb\n", CONTEXT);
        assert!(ins.lines[1].spans.is_empty());
    }

    #[test]
    fn split_rows_pair_removed_and_added_runs_deterministically() {
        let old = "ctx1\nold_a\nold_b\nctx2\nctx3\n";
        let new = "ctx1\nnew_a\nctx2\nadded_only\nctx3\n";
        let d = Diff::text(old, new, CONTEXT);
        assert_eq!(d.hunks.len(), 1);
        // Lines:
        // 0: Context("ctx1")
        // 1: Removed("old_a")
        // 2: Removed("old_b")
        // 3: Added("new_a")
        // 4: Context("ctx2")
        // 5: Added("added_only")
        // 6: Context("ctx3")
        let rows = d.split_rows(0);
        assert_eq!(
            rows,
            vec![
                SplitRow { left: Some(0), right: Some(0) },
                SplitRow { left: Some(1), right: Some(3) },
                SplitRow { left: Some(2), right: None },
                SplitRow { left: Some(4), right: Some(4) },
                SplitRow { left: None, right: Some(5) },
                SplitRow { left: Some(6), right: Some(6) },
            ]
        );
        assert!(d.split_rows(99).is_empty());
    }

    #[test]
    fn anchors_comments_and_snapshots_roundtrip_json() {
        let d = Diff::text("alpha\nbeta\n", "alpha\ngamma\n", CONTEXT);
        assert_eq!(d.anchor(0), Some(DiffLineAnchor { line_index: 0, old_line: Some(1), new_line: Some(1) }));
        assert_eq!(d.anchor(1), Some(DiffLineAnchor { line_index: 1, old_line: Some(2), new_line: None }));
        assert_eq!(d.anchor(2), Some(DiffLineAnchor { line_index: 2, old_line: None, new_line: Some(2) }));
        assert_eq!(d.anchor(9), None);

        let comment = DiffComment {
            id: "c-1".into(),
            anchor: d.anchor(2).unwrap(),
            author: "Ada".into(),
            timestamp: Some("09:42".into()),
            body: "Check threshold sensitivity.".into(),
            resolved: false,
            badge: Some("Promoted: Domain".into()),
        };
        let encoded = serde_json::to_string(&comment).unwrap();
        assert_eq!(serde_json::from_str::<DiffComment>(&encoded).unwrap(), comment);

        let snap = SnapshotRef { id: "turn-1".into(), label: "Agent Turn 1".into(), summary: Some("+2 −1".into()) };
        let snap_json = serde_json::to_string(&snap).unwrap();
        assert_eq!(serde_json::from_str::<SnapshotRef>(&snap_json).unwrap(), snap);
    }

    #[test]
    fn context_snippet_packages_hunk_header_anchor_and_local_window() {
        let old: String = (1..=12).map(|i| format!("line {i}\n")).collect();
        let new = old.replace("line 5\n", "line five\n");
        let d = Diff::text(&old, &new, 2);

        let inside = d.context_snippet(5, 2).expect("added line inside hunk");
        assert_eq!(
            inside,
            CommentContextSnippet {
                hunk_header: Some("@@ -3,5 +3,5 @@".into()),
                anchor: DiffLineAnchor { line_index: 5, old_line: None, new_line: Some(5) },
                snippet_unified: " line 4\n-line 5\n+line five\n line 6\n line 7\n".into(),
            }
        );
        let encoded = serde_json::to_string(&inside).unwrap();
        assert_eq!(serde_json::from_str::<CommentContextSnippet>(&encoded).unwrap(), inside);

        let outside = d.context_snippet(11, 1).expect("context line outside hunk");
        assert_eq!(
            outside,
            CommentContextSnippet {
                hunk_header: None,
                anchor: DiffLineAnchor { line_index: 11, old_line: Some(11), new_line: Some(11) },
                snippet_unified: " line 10\n line 11\n line 12\n".into(),
            }
        );

        let clamped_start = d.context_snippet(0, 2).expect("clamped at start of diff");
        assert_eq!(clamped_start.hunk_header, None);
        assert_eq!(clamped_start.snippet_unified, " line 1\n line 2\n line 3\n");

        let full = d.context_snippet(5, usize::MAX).expect("saturating radius");
        assert_eq!(full.snippet_unified.lines().count(), d.lines.len());
        assert_eq!(d.context_snippet(99, 2), None);
    }
}
