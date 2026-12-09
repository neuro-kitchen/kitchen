//! Each language's example step, written for the table shown: it names the table's own columns
//! (a measure, and a grouping when there is one) and name the plot its answer's card offers
//! (kitchen-plot's catalog; opened on a click). Without number columns, an example that names none.

use kitchen_plot::catalog::PlotKind;
use kitchen_plot::table::Mapping;

use super::TableLanguage;

/// An example step and the plot of its answer.
#[derive(Debug, Clone, PartialEq)]
pub struct Example {
    pub code: String,
    pub plot: Option<(PlotKind, Mapping)>,
}

/// The measure an example uses: a number column named `area…`, else the first that is not a
/// position or an id; and the grouping: a text column naming a class, else the first text one.
fn pick(columns: &[(String, bool)]) -> (Option<String>, Option<String>) {
    let numbers: Vec<&String> = columns.iter().filter(|c| c.1).map(|c| &c.0).collect();
    let texts: Vec<&String> =
        columns.iter().filter(|c| !c.1).map(|c| &c.0).filter(|n| *n != "id" && *n != "object").collect();
    let plain = |n: &&String| {
        let l = n.to_ascii_lowercase();
        !(l == "x" || l == "y" || l.starts_with("x_") || l.starts_with("y_") || l.ends_with("id") || l == "label")
    };
    let value = numbers
        .iter()
        .find(|n| n.to_ascii_lowercase().starts_with("area"))
        .or_else(|| numbers.iter().find(|n| plain(n)))
        .or_else(|| numbers.first())
        .map(|n| n.to_string());
    let group = texts
        .iter()
        .find(|n| n.to_ascii_lowercase().contains("class"))
        .or_else(|| texts.first())
        .map(|n| n.to_string());
    (value, group)
}

/// A name as an SQL identifier.
fn sql(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

/// A name as a Python or Rust string literal.
fn lit(name: &str) -> String {
    serde_json::to_string(name).unwrap_or_else(|_| "\"\"".into())
}

/// `language`'s example on a table of `columns` (name, holds numbers).
pub fn example(language: TableLanguage, columns: &[(String, bool)]) -> Example {
    let (Some(v), group) = pick(columns) else {
        return Example { code: language.example().to_string(), plot: None };
    };
    let mapping = |y: &str, group: Option<&String>| Mapping {
        y: Some(y.to_string()),
        group: group.cloned(),
        ..Mapping::default()
    };
    match (language, &group) {
        (TableLanguage::Sql, Some(g)) => {
            let mean =
                format!("mean_{}", v.chars().map(|c| if c.is_alphanumeric() { c } else { '_' }).collect::<String>());
            Example {
                code: format!(
                    "-- `t` is the table before the steps; the answer becomes the table shown; its card offers a bar plot.\n\
                     SELECT {g}, count(*) AS n, avg({v}) AS {m}\nFROM t\nGROUP BY {g}\nORDER BY n DESC\n",
                    g = sql(g),
                    v = sql(&v),
                    m = sql(&mean)
                ),
                plot: Some((PlotKind::Bar, mapping(&mean, Some(g)))),
            }
        }
        (TableLanguage::Sql, None) => Example {
            code: format!(
                "-- `t` is the table before the steps; the answer becomes the table shown; its card offers a histogram.\n\
                 SELECT *\nFROM t\nWHERE {v} > (SELECT avg({v}) FROM t)\n",
                v = sql(&v)
            ),
            plot: Some((PlotKind::Histogram, mapping(&v, None))),
        },
        (TableLanguage::Python, _) => Example {
            code: format!(
                "# `df` is the table before the steps (Polars, else pandas; never changed). The answer,\n\
                 # `result`, becomes the table shown; its card offers a {plot} of {v}.\n\
                 if hasattr(df, \"with_columns\"):  # Polars\n    import polars as pl\n    \
                 result = df.filter(pl.col({vl}) > pl.col({vl}).median())\n\
                 else:  # pandas\n    result = df[df[{vl}] > df[{vl}].median()]\n",
                plot = if group.is_some() { "box plot by group" } else { "histogram" },
                v = v,
                vl = lit(&v)
            ),
            plot: Some((
                if group.is_some() { PlotKind::Box } else { PlotKind::Histogram },
                mapping(&v, group.as_ref()),
            )),
        },
        (TableLanguage::Rust, _) => Example {
            code: format!(
                "// `df` is the table before the steps (never changed): df.number(\"col\")?, df.text(\"col\")?.\n\
                 // The answer, `result`: the rows above the mean of {v}; its card offers a violin plot.\n\
                 let v = df.number({vl})?;\nlet present: Vec<f64> = v.iter().copied().filter(|x| !x.is_nan()).collect();\n\
                 let mean = present.iter().sum::<f64>() / present.len().max(1) as f64;\n\
                 let keep: Vec<bool> = v.iter().map(|x| *x > mean).collect();\nlet result = df.filter(|row| keep[row]);\n",
                v = v,
                vl = lit(&v)
            ),
            plot: Some((PlotKind::Violin, mapping(&v, group.as_ref()))),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cols(list: &[(&str, bool)]) -> Vec<(String, bool)> {
        list.iter().map(|(n, b)| (n.to_string(), *b)).collect()
    }

    /// The examples name the table's own columns (quoted), never ones it lacks.
    #[test]
    fn an_example_names_the_tables_own_columns() {
        let c = cols(&[("x_um", true), ("y_um", true), ("region_class", false), ("Cell: DAPI_deblur mean", true)]);
        let s = example(TableLanguage::Sql, &c);
        assert!(
            s.code.contains("\"region_class\"") && s.code.contains("avg(\"Cell: DAPI_deblur mean\")"),
            "{}",
            s.code
        );
        assert!(!s.code.contains("area_um2"));
        let (kind, m) = s.plot.unwrap();
        assert_eq!((kind, m.group.as_deref()), (PlotKind::Bar, Some("region_class")));
        let py = example(TableLanguage::Python, &c);
        assert!(py.code.contains("pl.col(\"Cell: DAPI_deblur mean\")"), "{}", py.code);
        assert_eq!(py.plot.unwrap().0, PlotKind::Box);
        let rs = example(TableLanguage::Rust, &c);
        assert!(rs.code.contains("df.number(\"Cell: DAPI_deblur mean\")?"), "{}", rs.code);
        // Area first; no groups: a histogram of the answer
        let a = example(TableLanguage::Sql, &cols(&[("area_um2", true), ("mean", true)]));
        assert!(a.code.contains("WHERE \"area_um2\""), "{}", a.code);
        assert_eq!(a.plot.unwrap().0, PlotKind::Histogram);
        // No number column: the plain example
        assert_eq!(example(TableLanguage::Sql, &cols(&[("name", false)])).code, TableLanguage::Sql.example());
    }
}
