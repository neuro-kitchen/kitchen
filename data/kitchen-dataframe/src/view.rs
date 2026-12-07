//! A table as a view reads it: each cell's text and number, filters typed by people (`> 10`,
//! `10..50`, `= Tumor`, text), the search, the sort, and CSV out and in. What an app's table
//! screen shows, computed here so a server answers a page the same way (from lucem's table view).

use std::sync::Arc;

use arrow::array::{ArrayRef, Float64Array, StringArray};

use crate::{Table, TableError, TableResult};

/// The table in a form the filters, the sort and the plots read quickly.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct TableView {
    /// Column names.
    pub names: Vec<String>,
    /// Per column: each row's text (numbers shortened, missing values empty).
    pub text: Vec<Vec<String>>,
    /// Per column: each row's number (numeric columns; `None` elsewhere and when missing).
    pub num: Vec<Vec<Option<f64>>>,
    /// Per column: whether it holds numbers (by its type).
    pub numeric: Vec<bool>,
}

impl TableView {
    /// The view of `table`: its cells as text (numbers shortened) and, for numeric columns,
    /// numbers.
    pub fn of(table: &Table) -> TableView {
        let mut m = TableView::default();
        let rows = table.height();
        for name in table.names() {
            let numeric = table.is_numeric(&name);
            let num = if numeric { table.values(&name).unwrap_or_default() } else { vec![None; rows] };
            let text = if numeric {
                num.iter().map(|x| x.map(short_num).unwrap_or_default()).collect()
            } else {
                table.labels(&name).unwrap_or_else(|_| vec![String::new(); rows])
            };
            m.names.push(name);
            m.text.push(text);
            m.num.push(num);
            m.numeric.push(numeric);
        }
        m
    }

    /// Rows.
    pub fn rows(&self) -> usize {
        self.text.first().map_or(0, Vec::len)
    }

    /// The column named `name`.
    pub fn column(&self, name: &str) -> Option<usize> {
        self.names.iter().position(|n| n == name)
    }

    /// The text of the column named `name` (an `id` column: the annotation of each row).
    pub fn text_of(&self, name: &str) -> Option<&[String]> {
        self.column(name).map(|c| self.text[c].as_slice())
    }

    /// Whether row `r` passes column `c`'s filter (`> 10`, `>= 1`, `< 5`, `<= 5`, `10..50`,
    /// `= Tumor`, `!= Tumor`, or text it contains; case is ignored).
    pub fn passes(&self, c: usize, r: usize, f: &str) -> bool {
        let f = f.trim();
        if f.is_empty() {
            return true;
        }
        let text = &self.text[c][r];
        let num = self.num[c][r];
        let number = |s: &str| s.trim().parse::<f64>().ok();
        if let Some((a, b)) = f.split_once("..") {
            return match (num, number(a), number(b)) {
                (Some(x), lo, hi) => lo.is_none_or(|lo| x >= lo) && hi.is_none_or(|hi| x <= hi),
                _ => false,
            };
        }
        for (op, test) in [(">=", 0), ("<=", 1), ("!=", 2), (">", 3), ("<", 4), ("=", 5)] {
            if let Some(rest) = f.strip_prefix(op) {
                let rest = rest.trim();
                return match (test, num, number(rest)) {
                    (0, Some(x), Some(v)) => x >= v,
                    (1, Some(x), Some(v)) => x <= v,
                    (3, Some(x), Some(v)) => x > v,
                    (4, Some(x), Some(v)) => x < v,
                    (2, _, _) => !text.eq_ignore_ascii_case(rest),
                    (5, _, _) => text.eq_ignore_ascii_case(rest),
                    _ => false,
                };
            }
        }
        text.to_lowercase().contains(&f.to_lowercase())
    }

    /// The rows that pass every filter and the search, in the sort's order (`(column,
    /// descending)`; missing values last either way, ties in table order).
    pub fn order(&self, filters: &[(usize, String)], search: &str, sort: Option<(usize, bool)>) -> Vec<usize> {
        let search = search.trim().to_lowercase();
        let mut rows: Vec<usize> = (0..self.rows())
            .filter(|&r| filters.iter().all(|(c, f)| self.passes(*c, r, f)))
            .filter(|&r| search.is_empty() || self.text.iter().any(|col| col[r].to_lowercase().contains(&search)))
            .collect();
        if let Some((c, desc)) = sort {
            let flip = |o: std::cmp::Ordering| if desc { o.reverse() } else { o };
            if self.numeric[c] {
                let v = &self.num[c];
                rows.sort_by(|&a, &b| match (v[a], v[b]) {
                    (Some(x), Some(y)) => flip(x.total_cmp(&y)),
                    (a, b) => a.is_none().cmp(&b.is_none()),
                });
            } else {
                let v = &self.text[c];
                rows.sort_by(|&a, &b| match (v[a].is_empty(), v[b].is_empty()) {
                    (false, false) => flip(v[a].cmp(&v[b])),
                    (ea, eb) => ea.cmp(&eb),
                });
            }
        }
        rows
    }

    /// The rows in `order` as CSV (with a header).
    pub fn csv(&self, order: &[usize]) -> String {
        let mut out = self.names.iter().map(|n| cell(n)).collect::<Vec<_>>().join(",");
        out.push('\n');
        for &r in order {
            let row: Vec<String> = (0..self.names.len())
                .map(|c| {
                    if self.numeric[c] {
                        self.num[c][r].map_or(String::new(), |x| x.to_string())
                    } else {
                        cell(&self.text[c][r])
                    }
                })
                .collect();
            out.push_str(&row.join(","));
            out.push('\n');
        }
        out
    }
}

/// A number shortened for the table.
pub fn short_num(v: f64) -> String {
    if v.fract() == 0.0 && v.abs() < 1e12 {
        format!("{}", v as i64)
    } else if v.abs() >= 1000.0 {
        format!("{v:.1}")
    } else {
        format!("{v:.3}")
    }
}

/// A CSV cell (quoted when it holds a comma, a quote or a line break).
pub fn cell(s: &str) -> String {
    if s.contains(',') || s.contains('"') || s.contains('\n') {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
}

/// Splits a CSV line (quotes, doubled quotes).
pub fn split_csv(line: &str) -> Vec<String> {
    let (mut out, mut cur, mut quoted, mut chars) = (Vec::new(), String::new(), false, line.chars().peekable());
    while let Some(ch) = chars.next() {
        match ch {
            '"' if quoted && chars.peek() == Some(&'"') => {
                cur.push('"');
                chars.next();
            }
            '"' => quoted = !quoted,
            ',' if !quoted => out.push(std::mem::take(&mut cur)),
            c => cur.push(c),
        }
    }
    out.push(cur);
    out
}

/// A CSV text (a header row first) as a table: a column is numbers (`Float64`) when every
/// non-empty cell is a number, else text; `null` and `NaN` are missing.
pub fn parse_csv(text: &str) -> TableResult<Table> {
    let mut lines = text.lines().filter(|l| !l.trim().is_empty());
    let names = split_csv(lines.next().ok_or_else(|| TableError::Csv("the table is empty".into()))?);
    let rows: Vec<Vec<String>> = lines.map(split_csv).collect();
    let blank = |s: &str| s.is_empty() || s == "null" || s == "NaN" || s == "nan";
    let columns: Vec<(&str, ArrayRef)> = names
        .iter()
        .enumerate()
        .map(|(c, name)| {
            let v: Vec<&str> = rows.iter().map(|r| r.get(c).map_or("", |s| s.as_str())).collect();
            let array: ArrayRef = if v.iter().all(|s| blank(s) || s.parse::<f64>().is_ok()) {
                Arc::new(Float64Array::from_iter(v.iter().map(|s| if blank(s) { None } else { s.parse::<f64>().ok() })))
            } else {
                Arc::new(StringArray::from_iter(v.iter().map(|s| (!blank(s)).then_some(*s))))
            };
            (name.as_str(), array)
        })
        .collect();
    Table::from_arrays(columns)
}

impl Table {
    /// The whole table as CSV (with a header), as [`TableView::csv`] writes it.
    pub fn to_csv(&self) -> String {
        let view = TableView::of(self);
        view.csv(&(0..view.rows()).collect::<Vec<_>>())
    }

    /// A CSV text as a table ([`parse_csv`]).
    pub fn from_csv(text: &str) -> TableResult<Table> {
        parse_csv(text)
    }
}

/// Parses a semicolon-separated filter line (`area > 10; class = Tumor`) into `(column, filter)`
/// pairs for [`TableView::order`]. Clauses naming no column are ignored.
pub fn parse_filters(model: &TableView, line: &str) -> Vec<(usize, String)> {
    line.split(';')
        .filter_map(|clause| {
            let clause = clause.trim();
            let (c, name) = model
                .names
                .iter()
                .enumerate()
                .filter(|(_, n)| clause.len() > n.len() && clause.starts_with(n.as_str()))
                .max_by_key(|(_, n)| n.len())?;
            let rest = clause[name.len()..].trim();
            (!rest.is_empty()).then(|| (c, rest.to_string()))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame() -> Table {
        parse_csv("id,class,area\na1,Tumor,120\na2,Stroma,8.5\na3,\"Tumor, edge\",40\n").unwrap()
    }

    /// A table read as a view: numbers shortened, the id column found; filters, search and sort
    /// pick and order the rows; CSV goes out and back the same.
    #[test]
    fn filters_sort_and_csv() {
        let m = TableView::of(&frame());
        assert_eq!(m.rows(), 3);
        assert_eq!(m.names, ["id", "class", "area"]);
        assert!(m.numeric[2] && !m.numeric[1]);
        assert_eq!(m.text[2], ["120", "8.500", "40"]);
        assert_eq!(m.text_of("id"), Some(&["a1".to_string(), "a2".into(), "a3".into()][..]));
        assert_eq!(m.text_of("object"), None);
        assert_eq!(m.order(&[(2, "> 10".into())], "", None), [0, 2]);
        assert_eq!(m.order(&[(2, "10..50".into())], "", None), [2]);
        assert_eq!(m.order(&[(2, "..50".into())], "", None), [1, 2]);
        assert_eq!(m.order(&[(2, "<= 40".into())], "", None), [1, 2]);
        assert_eq!(m.order(&[(1, "= tumor".into())], "", None), [0]);
        assert_eq!(m.order(&[(1, "!= tumor".into())], "", None), [1, 2]);
        assert_eq!(m.order(&[(1, "> 3".into())], "", None), Vec::<usize>::new());
        assert_eq!(m.order(&[], "edge", None), [2]);
        assert_eq!(m.order(&[], "", Some((2, true))), [0, 2, 1]);
        assert_eq!(m.order(&[], "", Some((1, false))), [1, 0, 2]);
        let csv = m.csv(&[0, 2]);
        assert_eq!(csv, "id,class,area\na1,Tumor,120\na3,\"Tumor, edge\",40\n");
        assert_eq!(TableView::of(&parse_csv(&csv).unwrap()).rows(), 2);
        assert!(parse_csv("").is_err());
    }

    #[test]
    fn missing_values_sort_last_both_ways_and_read_back_as_missing() {
        let t = parse_csv("x,g\n2,b\nnull,\n1,a\n").unwrap();
        let m = TableView::of(&t);
        assert_eq!(m.order(&[], "", Some((0, false))), [2, 0, 1]);
        assert_eq!(m.order(&[], "", Some((0, true))), [0, 2, 1]);
        assert_eq!(m.order(&[], "", Some((1, false))), [2, 0, 1]);
        assert_eq!(m.order(&[], "", Some((1, true))), [0, 2, 1]);
        assert_eq!(t.to_csv(), "x,g\n2,b\n,\n1,a\n");
        assert_eq!(Table::from_csv(&t.to_csv()).unwrap().values("x").unwrap(), [Some(2.0), None, Some(1.0)]);
        assert_eq!(split_csv(r#"a,"b ""c""",d"#), ["a", "b \"c\"", "d"]);
        assert_eq!(short_num(1234.56), "1234.6");
        assert_eq!(parse_filters(&m, "x > 1; g = a; nothing 3"), vec![(0, "> 1".into()), (1, "= a".into())]);
    }
}
