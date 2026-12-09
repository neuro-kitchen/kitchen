//! What a column input asks for: the kind of column (a measure, a grouping, several measures) and
//! its role in a plot or an operation ("Dependent variable", "Source"). Plots ([`super`]) and
//! garnish's operations describe their inputs with these, and a front end draws its fields from
//! them (moved from garnish-core, 2026-12-09).

/// What kind of column an input takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ColumnKind {
    /// A numeric column.
    Numeric,
    /// A categorical column (any number of levels).
    Categorical,
    /// A categorical column with exactly two levels.
    TwoLevels,
    /// Several numeric columns.
    NumericList,
    /// Any column.
    Any,
}

/// One input: the parameter it fills, its name for people, its column kind, and whether it may
/// stay empty (and what empty means: `when_empty`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InputRole {
    /// The parameter (`value`, `by`, `x`, `group`, …).
    pub param: &'static str,
    /// Its name in a panel ("Dependent variable").
    pub label: &'static str,
    pub kind: ColumnKind,
    /// May stay empty.
    pub optional: bool,
    /// What an empty optional input means, for people ("None", "Count of rows").
    pub when_empty: &'static str,
}

impl InputRole {
    /// A required input.
    pub const fn new(param: &'static str, label: &'static str, kind: ColumnKind) -> Self {
        Self { param, label, kind, optional: false, when_empty: "" }
    }

    /// An input that may stay empty (shown as "None").
    pub const fn optional(param: &'static str, label: &'static str, kind: ColumnKind) -> Self {
        Self { param, label, kind, optional: true, when_empty: "None" }
    }

    /// An optional input whose empty choice reads `when_empty`.
    pub const fn or(mut self, when_empty: &'static str) -> Self {
        self.optional = true;
        self.when_empty = when_empty;
        self
    }

    /// Whether `numeric` (a column's type) fits this input.
    pub fn accepts(&self, numeric: bool) -> bool {
        match self.kind {
            ColumnKind::Numeric | ColumnKind::NumericList => numeric,
            ColumnKind::Categorical | ColumnKind::TwoLevels => !numeric,
            ColumnKind::Any => true,
        }
    }
}
