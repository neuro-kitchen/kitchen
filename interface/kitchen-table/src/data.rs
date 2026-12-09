//! Plain column data for [`TableView`](crate::TableView) and conversions from
//! [`kitchen_dataframe::Table`].

use gpui_kit::SharedString;

use crate::options::TableSpec;

/// One column's values, one per row (`None`: missing).
#[derive(Debug, Clone, PartialEq)]
pub enum Values {
    /// Numbers.
    Number(Vec<Option<f64>>),
    /// Text.
    Text(Vec<Option<SharedString>>),
}

impl Values {
    /// Its rows.
    pub fn len(&self) -> usize {
        match self {
            Values::Number(v) => v.len(),
            Values::Text(v) => v.len(),
        }
    }

    /// No rows.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Numbers, not text.
    pub fn is_number(&self) -> bool {
        matches!(self, Values::Number(_))
    }
}

/// The range a bar cell spans.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum BarRange {
    /// From the column's smallest to its largest value.
    Auto,
    /// From `.0` to `.1` (a score from 0 to 1).
    Fixed(f64, f64),
}

/// A column: its name, unit and values.
#[derive(Debug, Clone, PartialEq)]
pub struct Column {
    /// Its name.
    pub name: SharedString,
    /// Its unit (`cm`, `µm²`), shown beside the name.
    pub unit: Option<SharedString>,
    /// Its values.
    pub values: Values,
    /// Numbers drawn as a bar in each cell over this range (`None`: plain numbers).
    pub bar: Option<BarRange>,
}

impl Column {
    /// A number column.
    pub fn numbers(name: impl Into<SharedString>, values: Vec<Option<f64>>) -> Self {
        Self { name: name.into(), unit: None, values: Values::Number(values), bar: None }
    }

    /// A text column.
    pub fn text(name: impl Into<SharedString>, values: Vec<Option<SharedString>>) -> Self {
        Self { name: name.into(), unit: None, values: Values::Text(values), bar: None }
    }

    /// With its unit.
    pub fn unit(mut self, unit: impl Into<SharedString>) -> Self {
        self.unit = Some(unit.into());
        self
    }

    /// Drawn as bars over its own range (a number column; text ignores it).
    pub fn bar(mut self) -> Self {
        self.bar = Some(BarRange::Auto);
        self
    }

    /// Drawn as bars from `min` to `max`.
    pub fn bar_range(mut self, min: f64, max: f64) -> Self {
        self.bar = Some(BarRange::Fixed(min, max));
        self
    }
}

/// A table: its name (shown by the app, not the widget) and its columns, all as long.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct TableData {
    /// Its name.
    pub name: SharedString,
    /// Its columns.
    pub columns: Vec<Column>,
}

impl TableData {
    /// A table of `columns`.
    pub fn new(name: impl Into<SharedString>, columns: Vec<Column>) -> Self {
        Self { name: name.into(), columns }
    }

    /// Its rows (the longest column's length).
    pub fn rows(&self) -> usize {
        self.columns.iter().map(|c| c.values.len()).max().unwrap_or(0)
    }

    /// The columns of a [`kitchen_dataframe::Table`], named `name`.
    pub fn from_table(name: impl Into<SharedString>, table: &kitchen_dataframe::Table) -> Self {
        let columns = table
            .names()
            .into_iter()
            .map(|n| {
                let meta = table.meta(&n);
                let column = if table.is_numeric(&n) {
                    Column::numbers(n.clone(), table.values(&n).unwrap_or_default())
                } else {
                    let text = table.text(&n).unwrap_or_default();
                    Column::text(n.clone(), text.into_iter().map(|t| t.map(SharedString::from)).collect())
                };
                match meta.unit {
                    Some(u) => column.unit(u),
                    None => column,
                }
            })
            .collect();
        Self::new(name, columns)
    }

    /// These columns as a [`kitchen_dataframe::Table`] (code's tables: the Console), units kept.
    pub fn to_table(&self) -> kitchen_dataframe::Table {
        use kitchen_dataframe::ColumnData;
        let cols: Vec<(&str, ColumnData)> = self
            .columns
            .iter()
            .map(|c| {
                let data = match &c.values {
                    Values::Number(v) => ColumnData::OptF64(v.clone()),
                    Values::Text(v) => {
                        ColumnData::OptText(v.iter().map(|t| t.as_ref().map(|t| t.to_string())).collect())
                    }
                };
                (c.name.as_ref(), data)
            })
            .collect();
        let mut t = kitchen_dataframe::Table::from_columns(cols).unwrap_or_default();
        for c in &self.columns {
            if let Some(u) = &c.unit {
                let meta = kitchen_dataframe::ColumnMeta { unit: Some(u.to_string()), ..t.meta(c.name.as_ref()) };
                let _ = t.set_meta(c.name.as_ref(), meta);
            }
        }
        t
    }

    /// The widget's summary settings as [`kitchen_dataframe::SummarySpec`].
    pub fn summary_spec(spec: &TableSpec) -> kitchen_dataframe::SummarySpec {
        kitchen_dataframe::SummarySpec { bins: spec.bins, top_values: spec.top_values, many_unique: spec.many_unique }
    }

    /// Each column's role tag for [`TableView::set_roles`](crate::TableView::set_roles).
    pub fn roles_of(table: &kitchen_dataframe::Table) -> Vec<Option<SharedString>> {
        use kitchen_dataframe::Role;
        table
            .names()
            .iter()
            .map(|n| {
                Some(SharedString::from(match table.meta(n).role {
                    Role::Measure => "Measure",
                    Role::Group => "Group",
                    Role::Id => "Id",
                    Role::Other => "Other",
                }))
            })
            .collect()
    }
}
