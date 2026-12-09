use super::*;

const DOC: &str = "# A cell document\n# %% Load\nt = kitchen.table(\"spikes\")\nt.shape\n\n# %% sql every unit\nSELECT unit, COUNT(*) AS n\nFROM t GROUP BY unit\n\n# %% Plot\nq1.plot(x=\"unit\")\n";

#[test]
fn marks_cut_a_document_into_cells() {
    let cells = parse(DOC, CodeLanguage::Python);
    assert_eq!(cells.len(), 3);
    assert_eq!((cells[0].head, cells[0].end), (1, 5));
    assert_eq!(cells[0].title, "Load");
    assert_eq!(cells[0].body(DOC), "t = kitchen.table(\"spikes\")\nt.shape");
    assert_eq!(cells[2].body(DOC), "q1.plot(x=\"unit\")");
}

#[test]
fn a_mark_may_name_another_language() {
    let cells = parse(DOC, CodeLanguage::Python);
    assert_eq!(cells[1].language, CodeLanguage::Sql);
    assert_eq!(cells[1].title, "every unit");
    assert_eq!(cells[0].language, CodeLanguage::Python);
}

#[test]
fn each_language_has_its_comment_and_bare_marks_count() {
    let sql = "-- %% one\nSELECT 1\n-- %%\nSELECT 2\n";
    let cells = parse(sql, CodeLanguage::Sql);
    assert_eq!(cells.len(), 2);
    assert_eq!(cells[1].title, "");
    assert_eq!(cells[1].body(sql), "SELECT 2");
    assert_eq!(parse("%% rs\nlet x = 1;\n", CodeLanguage::Python)[0].language, CodeLanguage::Rust);
    assert_eq!(parse("// %% a\nfn f() {}\n", CodeLanguage::Rust)[0].title, "a");
    // Another language's comment is not a mark: `# %%` would not compile in Rust
    assert!(parse("# %% a\nfn f() {}\n", CodeLanguage::Rust).is_empty());
    assert!(parse("// %% a\nx = 1\n", CodeLanguage::Python).is_empty());
}

#[test]
fn a_plain_script_has_no_cells_and_lookalikes_are_not_marks() {
    assert!(parse("# kitchen: command = Count\nprint(1)\n", CodeLanguage::Python).is_empty());
    assert!(parse("x = 1 # %% not at the start\n#%%%\n", CodeLanguage::Python).is_empty());
    assert!(
        parse("# %%python is a title, not a language\n", CodeLanguage::Python)
            .first()
            .is_none_or(|c| c.language == CodeLanguage::Python)
    );
}

#[test]
fn the_cell_a_line_is_in() {
    let cells = parse(DOC, CodeLanguage::Python);
    assert!(at(&cells, 0).is_none(), "above the first mark");
    assert_eq!(at(&cells, 3).map(|c| c.head), Some(1));
    assert_eq!(at(&cells, 5).map(|c| c.head), Some(5), "a mark is its own cell's");
    assert_eq!(at(&cells, 10).map(|c| c.head), Some(9));
}

#[test]
fn a_new_cell_goes_after_the_last() {
    let (text, line) = with_new_cell("// %% a\nlet x = 1;\n\n\n", CodeLanguage::Rust);
    assert_eq!(text, "// %% a\nlet x = 1;\n\n// %%\n");
    assert_eq!(line, 4);
    let cells = parse(&text, CodeLanguage::Rust);
    assert_eq!(cells.len(), 2);
    assert_eq!(cells[1].body(&text), "");
}

#[test]
fn a_cell_goes_in_after_the_current_one() {
    let text = "# %% a\nx = 1\n# %% b\ny = 2";
    let (out, line) = with_cell_at(text, 2, CodeLanguage::Python);
    assert_eq!(out, "# %% a\nx = 1\n\n# %%\n\n# %% b\ny = 2");
    assert_eq!(line, 4);
    assert_eq!(parse(&out, CodeLanguage::Python).len(), 3);
}
