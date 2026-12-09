//! The rows split by a text column: the groups (most rows first, at most [`MAX_GROUPS`], the
//! rest as "other") and each row's group.

use std::collections::HashMap;

use super::Columns;

/// Groups drawn at most (the rest are "other").
pub const MAX_GROUPS: usize = 12;

/// The groups of the rows shown and each row's group (indexed by row); one unnamed group when
/// `column` is `None`.
pub struct Split {
    pub names: Vec<String>,
    of_row: Vec<usize>,
}

impl Split {
    pub fn new(cols: &Columns, column: Option<usize>, rows: &[usize]) -> Self {
        let Some(c) = column.filter(|&c| cols.text.get(c).is_some_and(|t| !t.is_empty())) else {
            return Self { names: Vec::new(), of_row: Vec::new() };
        };
        let text = &cols.text[c];
        let mut counts: HashMap<&str, usize> = HashMap::new();
        for &r in rows {
            *counts.entry(text[r].as_str()).or_insert(0) += 1;
        }
        let mut by: Vec<(&str, usize)> = counts.into_iter().collect();
        by.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
        let mut names: Vec<String> = by
            .iter()
            .take(MAX_GROUPS)
            .map(|(g, _)| if g.is_empty() { "(none)".to_string() } else { g.to_string() })
            .collect();
        if by.len() > MAX_GROUPS {
            names.push("other".into());
        }
        let index: HashMap<&str, usize> = by.iter().enumerate().map(|(i, (g, _))| (*g, i.min(MAX_GROUPS))).collect();
        let of_row = text.iter().map(|g| index.get(g.as_str()).copied().unwrap_or(0)).collect();
        Self { names, of_row }
    }

    /// How many groups (at least one).
    pub fn len(&self) -> usize {
        self.names.len().max(1)
    }

    pub fn is_empty(&self) -> bool {
        false
    }

    /// Row `r`'s group.
    pub fn of(&self, r: usize) -> usize {
        self.of_row.get(r).copied().unwrap_or(0)
    }
}
