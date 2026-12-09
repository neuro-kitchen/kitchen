//! What the table's code box completes without a language server: the names a step is given
//! (`df`, and `pl` in Python) and their members. ty, when it runs, adds the rest.

use crate::complete::{Entry, EntryKind, Vocabulary};

use super::language::TableLanguage;

fn method(name: &str, call: &str, doc: &str) -> Entry {
    Entry::new(name, EntryKind::Method, call, doc).inserting(&format!("{name}("))
}

/// The names `language`'s steps are given.
pub fn vocabulary(language: TableLanguage) -> Vocabulary {
    let df = |doc: &str| Entry::new("df", EntryKind::Variable, "the table", doc);
    match language {
        TableLanguage::Python => Vocabulary {
            top: vec![
                df("The table before the steps, as a polars DataFrame. Leave the answer in `result`."),
                Entry::new("pl", EntryKind::Module, "polars", "polars, imported as pl."),
                Entry::new(
                    "result",
                    EntryKind::Variable,
                    "the step's table",
                    "Set it to return another table than df.",
                ),
                Entry::new("send", EntryKind::Function, "send(table, name)", "Gives `table` to the app as `name`.")
                    .inserting("send("),
            ],
            members: vec![
                (
                    vec!["df".into(), "result".into()],
                    vec![
                        method("filter", "filter(*predicates)", "The rows where every predicate holds."),
                        method("select", "select(*columns)", "These columns (names or expressions)."),
                        method("with_columns", "with_columns(*columns)", "Adds or replaces columns."),
                        method("group_by", "group_by(*by)", "Groups for .agg(...)."),
                        method("sort", "sort(by, descending=False)", "The rows in order of `by`."),
                        method("head", "head(n=5)", "The first n rows."),
                        method("drop", "drop(*columns)", "Without these columns."),
                        method("rename", "rename(mapping)", "Columns renamed."),
                        method("join", "join(other, on, how='inner')", "Rows joined with another table."),
                        method("describe", "describe()", "Count, mean, sd, quantiles of each column."),
                        Entry::new("columns", EntryKind::Variable, "list[str]", "The column names."),
                        Entry::new("height", EntryKind::Variable, "int", "The number of rows."),
                    ],
                ),
                (
                    vec!["pl".into()],
                    vec![
                        method("col", "col(name)", "A column, as an expression."),
                        method("lit", "lit(value)", "A constant, as an expression."),
                        method("when", "when(condition).then(a).otherwise(b)", "A value chosen row by row."),
                        method("DataFrame", "DataFrame(data)", "A new table."),
                    ],
                ),
            ],
            ..Default::default()
        },
        TableLanguage::Rust => Vocabulary {
            top: vec![
                df(
                    "The table before the steps (`Table`, never changed). Leave the answer in `result`: `let result = df.filter(...);`",
                ),
                Entry::new("send", EntryKind::Function, "send(&table, name)?", "Gives `table` to the app as `name`.")
                    .inserting("send(&"),
                Entry::new("let", EntryKind::Keyword, "keyword", "Names a value."),
                Entry::new("for", EntryKind::Keyword, "keyword", "Loops over items."),
                Entry::new("Vec", EntryKind::Class, "Vec<T>", "A growable list."),
            ],
            members: vec![(
                vec!["df".into()],
                vec![
                    method("number", "number(\"col\")?", "A number column's values (`&[f64]`)."),
                    method("text", "text(\"col\")?", "A text column's values."),
                    method("filter", "filter(|row| keep)", "The rows where the closure is true."),
                    method("with", "with(name, values)", "Adds or replaces a column."),
                    method("rows", "rows()", "The number of rows."),
                ],
            )],
            ..Default::default()
        },
        TableLanguage::Sql => Vocabulary {
            top: ["SELECT", "FROM", "WHERE", "GROUP BY", "ORDER BY", "LIMIT", "AS", "AND", "OR", "COUNT", "AVG", "t"]
                .into_iter()
                .map(|k| Entry::new(k, EntryKind::Keyword, "SQL", if k == "t" { "The rows shown." } else { "" }))
                .collect(),
            ..Default::default()
        },
    }
}
