//! A table step's language: a Python or Rust cell run by the Console on the rows shown (`df`), or
//! an SQL query (kitchen-dataframe's SQL Step, DataFusion; the table is `t`).

use kitchen_contract::Language;
use kitchen_ui::widgets::CodeLanguage;

/// A table step's language.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TableLanguage {
    Python,
    Rust,
    Sql,
}

/// What ty sees before a Python step (not shown): the names a step is given.
pub const PYTHON_PRELUDE: &str = "import polars as pl\ndf: pl.DataFrame\nresult: pl.DataFrame\n";

impl TableLanguage {
    /// The languages this build runs, in the order of the pane's buttons (SQL with the `sql`
    /// feature).
    pub fn all() -> Vec<TableLanguage> {
        let mut all = vec![TableLanguage::Python, TableLanguage::Rust];
        if cfg!(feature = "sql") {
            all.push(TableLanguage::Sql);
        }
        all
    }

    pub fn title(self) -> &'static str {
        match self {
            TableLanguage::Python => "Python",
            TableLanguage::Rust => "Rust",
            TableLanguage::Sql => "SQL",
        }
    }

    pub fn code_language(self) -> CodeLanguage {
        match self {
            TableLanguage::Python => CodeLanguage::Python,
            TableLanguage::Rust => CodeLanguage::Rust,
            TableLanguage::Sql => CodeLanguage::Sql,
        }
    }

    /// The Console's language for it (none for SQL).
    pub fn script(self) -> Option<Language> {
        match self {
            TableLanguage::Python => Some(Language::Python),
            TableLanguage::Rust => Some(Language::Rust),
            TableLanguage::Sql => None,
        }
    }

    /// A line comment.
    pub fn comment(self) -> &'static str {
        match self {
            TableLanguage::Python => "#",
            TableLanguage::Rust => "//",
            TableLanguage::Sql => "--",
        }
    }

    pub fn extension(self) -> &'static str {
        match self {
            TableLanguage::Python => "py",
            TableLanguage::Rust => "rs",
            TableLanguage::Sql => "sql",
        }
    }

    /// The hidden lines ty reads before the step.
    pub fn prelude(self) -> &'static str {
        if self == TableLanguage::Python { PYTHON_PRELUDE } else { "" }
    }

    /// The example a step starts with, when the app gives none.
    pub fn example(self) -> &'static str {
        match self {
            TableLanguage::Python => {
                "# `df` is the rows shown (Polars, else pandas). Leave the result in `df` or `result`.\ndf = df.head(100)\n"
            }
            TableLanguage::Rust => {
                "// `df` is the rows shown: df.number(\"col\")?, df.text(\"col\")?, df.filter(|row| …), df.with(\"name\", values).\nlet keep: Vec<bool> = df.number(df.columns[0].0.as_str())?.iter().map(|x| !x.is_nan()).collect();\ndf = df.filter(|row| keep[row]);\n"
            }
            TableLanguage::Sql => {
                "-- The rows shown are the table `t`; the answer becomes the table shown.\nSELECT *\nFROM t\nLIMIT 100\n"
            }
        }
    }

    /// The line beside the pane's buttons: what a step is given.
    pub fn hint(self) -> &'static str {
        match self {
            TableLanguage::Python => "`df`: Polars (else pandas); leave the result in `df` or `result`",
            TableLanguage::Rust => "`df`: Table — number(), text(), filter(), with()",
            TableLanguage::Sql => "`t`: the rows shown; DataFusion SQL",
        }
    }
}

/// The cell the Console runs for a step: `df` is the table `df` it is given (Python: a Polars
/// frame, else pandas), and the result is sent back as `result`.
pub fn wrapped(language: TableLanguage, code: &str) -> String {
    match language {
        TableLanguage::Python => {
            // A JSON string is a Python string literal; the step compiles alone, on its own lines
            let literal = serde_json::to_string(code).unwrap_or_else(|_| "\"\"".into());
            format!(
                "def __kitchen_step(code):\n    ns = {{\"__name__\": \"__step__\", \"send\": send}}\n    try:\n        import polars as pl\n        ns[\"pl\"], ns[\"df\"] = pl, df.polars()\n    except ImportError:\n        ns[\"df\"] = df.frame()\n    exec(compile(code, \"step\", \"exec\"), ns)\n    send(ns.get(\"result\", ns[\"df\"]), \"result\")\ntry:\n    __kitchen_step({literal})\nfinally:\n    del __kitchen_step\n"
            )
        }
        // On the step's first line, so the compiler's line numbers are the step's own
        TableLanguage::Rust => format!("let mut df: Table = df.clone(); {code}\n;\nsend(&df, \"result\")?;"),
        TableLanguage::Sql => code.to_string(),
    }
}

/// Steps of several languages as one file in `language`: steps in another language are kept as
/// comments, to run separately. `from` names where they were written (`lucem's Analyze`).
pub fn export(from: &str, language: TableLanguage, steps: &[(TableLanguage, String)]) -> String {
    let c = language.comment();
    let mut out =
        format!("{c} Table steps exported from {from} ({}); each runs on the one before.\n", language.title());
    for (i, (l, code)) in steps.iter().enumerate() {
        out.push_str(&format!("\n{c} Step {}\n", i + 1));
        if *l != language {
            out.push_str(&format!("{c} {} step, run separately:\n", l.title()));
            for line in code.lines() {
                out.push_str(&format!("{c} {line}\n"));
            }
        } else if language == TableLanguage::Sql {
            out.push_str(&format!("{};\n", code.trim().trim_end_matches(';')));
        } else {
            out.push_str(&format!("{}\n", code.trim_end()));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_of_other_languages_are_kept_as_comments() {
        let steps = [
            (TableLanguage::Sql, "SELECT * FROM t".to_string()),
            (TableLanguage::Python, "df = df.head(3)".to_string()),
        ];
        let out = export("an app", TableLanguage::Sql, &steps);
        assert!(out.contains("-- Step 1\nSELECT * FROM t;"), "{out}");
        assert!(out.contains("-- Python step, run separately:\n-- df = df.head(3)"), "{out}");
        assert_eq!(
            [TableLanguage::Python, TableLanguage::Rust, TableLanguage::Sql].map(TableLanguage::extension),
            ["py", "rs", "sql"]
        );
    }

    #[test]
    fn a_rust_step_keeps_its_line_numbers_and_python_its_text() {
        let rust = wrapped(TableLanguage::Rust, "df = df.filter(|r| r > 0);\nlet x = 1");
        assert!(rust.starts_with("let mut df: Table = df.clone(); df = df.filter"), "{rust}");
        assert!(rust.ends_with("send(&df, \"result\")?;"));
        let python = wrapped(TableLanguage::Python, "print(\"a\\nb\")\ndf = df.head(1)");
        assert!(python.contains(r#"__kitchen_step("print(\"a\\nb\")\ndf = df.head(1)")"#), "{python}");
    }
}
