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

use std::ops::Range;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use similar::{Algorithm, DiffOp, capture_diff_slices};

mod json;
#[cfg(test)]
mod tests;

pub use json::group_digits;
use json::{merge_summaries, print_json};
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
