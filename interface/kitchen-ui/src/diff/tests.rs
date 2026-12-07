use super::*;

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
    let rem_changed: Vec<&str> = rem.spans.iter().filter(|s| s.changed).map(|s| &rem.text[s.range.clone()]).collect();
    let add_changed: Vec<&str> = add.spans.iter().filter(|s| s.changed).map(|s| &add.text[s.range.clone()]).collect();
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
