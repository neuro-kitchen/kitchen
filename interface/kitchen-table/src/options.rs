//! Settings, visual style, toolbar configuration, and events for [`TableView`](crate::TableView).

use gpui_kit::{Hsla, SharedString};
use kitchen_ui::theme::color;
use serde::{Deserialize, Serialize};

use crate::thumbnails::ThumbnailState;

/// The widget's settings; JSON with these keys (each optional: the defaults below).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TableSpec {
    /// The summary segment unfolded.
    pub summary: bool,
    /// Row numbers on the left (the row's place in the table, not in the sort).
    pub row_numbers: bool,
    /// The role tags in the header (when the app gives roles).
    pub role_tags: bool,
    /// Bars in a number column's histogram.
    pub bins: usize,
    /// A row's height (px).
    pub row_height: f32,
    /// The narrowest a column is (px): columns fit their content above it (see [`crate::fit`]).
    pub min_column_width: f32,
    /// The row numbers' column (px).
    pub index_width: f32,
    /// The summary segment's height (px).
    pub summary_height: f32,
    /// Most common text values listed (the rest: Other).
    pub top_values: usize,
    /// A text column with more distinct values shows only their count.
    pub many_unique: usize,
    /// Decimals of numbers.
    pub decimals: usize,
    /// Trailing zeros dropped (`1.500` → `1.5`).
    pub trim_zeros: bool,
    /// What a missing value shows.
    pub missing_text: String,
}

impl Default for TableSpec {
    fn default() -> Self {
        Self {
            summary: true,
            row_numbers: true,
            role_tags: true,
            bins: 24,
            row_height: 24.,
            min_column_width: 56.,
            index_width: 52.,
            summary_height: 128.,
            top_values: 3,
            many_unique: 30,
            decimals: 3,
            trim_zeros: true,
            missing_text: "—".into(),
        }
    }
}

impl TableSpec {
    /// `x` as the table shows it.
    pub fn format(&self, x: Option<f64>) -> String {
        match x {
            None => self.missing_text.clone(),
            Some(v) if !v.is_finite() => v.to_string(),
            Some(v) => {
                let s = format!("{v:.*}", self.decimals);
                if self.trim_zeros && s.contains('.') {
                    s.trim_end_matches('0').trim_end_matches('.').to_string()
                } else {
                    s
                }
            }
        }
    }
}

/// Whether a table has the summary, and how it starts.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum SummaryStart {
    /// Shown, unfolded.
    #[default]
    Open,
    /// Shown folded (its bar only, a click opens it).
    Folded,
    /// No summary: none is computed or shown.
    Off,
}

/// Which rows a click selects.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Selection {
    /// None (rows are not clickable).
    #[default]
    None,
    /// One row at a time.
    Single,
    /// Many: shift selects a range, ctrl or cmd adds or removes one.
    Multiple,
}

/// The toolbar line: a filter menu on one text column and the row and selection counts.
#[derive(Debug, Clone, PartialEq)]
pub struct Toolbar {
    /// The text column the menu filters on.
    pub column: usize,
    /// The menu's first entry, every row ("All labels").
    pub all: SharedString,
    /// What a row is called in the counts ("units").
    pub noun: SharedString,
}

impl Toolbar {
    /// A filter menu on text column `column`.
    pub fn new(column: usize) -> Self {
        Self { column, all: "All".into(), noun: "rows".into() }
    }

    /// The menu's first entry ("All labels").
    pub fn all(mut self, all: impl Into<SharedString>) -> Self {
        self.all = all.into();
        self
    }

    /// What a row is called in the counts ("units").
    pub fn noun(mut self, noun: impl Into<SharedString>) -> Self {
        self.noun = noun.into();
        self
    }
}

/// What a table offers beyond its rows; the default is the plain table (header, open summary,
/// row numbers, no selection).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TableOptions {
    /// The summary and how it starts.
    pub summary: SummaryStart,
    /// Which rows a click selects.
    pub selection: Selection,
    /// The toolbar line (`None`: no toolbar).
    pub toolbar: Option<Toolbar>,
    /// No header, no summary, no row numbers; the columns share the width (a side list).
    pub compact: bool,
}

impl TableOptions {
    /// With the summary starting as `start`.
    pub fn summary(mut self, start: SummaryStart) -> Self {
        self.summary = start;
        self
    }

    /// With rows selected by a click.
    pub fn selection(mut self, selection: Selection) -> Self {
        self.selection = selection;
        self
    }

    /// With the toolbar line.
    pub fn toolbar(mut self, toolbar: Toolbar) -> Self {
        self.toolbar = Some(toolbar);
        self
    }

    /// Compact (no header, no summary, no row numbers).
    pub fn compact(mut self, compact: bool) -> Self {
        self.compact = compact;
        self
    }
}

/// How tall rows are.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Density {
    /// 4 px shorter than [`TableSpec::row_height`].
    Compact,
    /// [`TableSpec::row_height`].
    #[default]
    Normal,
    /// 8 px taller.
    Comfortable,
}

/// The lines between rows and cells.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Lines {
    /// Every other row tinted.
    #[default]
    Stripes,
    /// A line under each row and between cells.
    Grid,
    /// Neither.
    None,
}

/// How the header looks.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum HeaderStyle {
    /// On the raised tone, names in semibold.
    #[default]
    Raised,
    /// On the table's own ground, names muted.
    Plain,
}

/// What colour bar cells take.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum BarColor {
    /// The row's mark colour (the accent when the row has none).
    #[default]
    Row,
    /// The accent.
    Accent,
}

/// How a table looks. The default follows the app's theme: colours left `None` are the theme's
/// tokens when drawn (so a switch of theme or accent follows).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct TableStyle {
    /// Row height.
    pub density: Density,
    /// Stripes, grid lines or neither.
    pub lines: Lines,
    /// The header's look.
    pub header: HeaderStyle,
    /// Numbers in proportional figures instead of mono (`false`: mono, as before).
    pub numbers_sans: bool,
    /// Text in the UI font instead of mono (`false`: mono, as before).
    pub text_sans: bool,
    /// Selected rows' colour (`None`: the theme's selection).
    pub selection: Option<Hsla>,
    /// A hovered row's colour (`None`: the theme's hover).
    pub hover: Option<Hsla>,
    /// Bar cells' colour.
    pub bar: BarColor,
}

impl TableStyle {
    /// A row's height for `spec`.
    pub fn row_height(&self, spec: &TableSpec) -> f32 {
        match self.density {
            Density::Compact => (spec.row_height - 4.).max(14.),
            Density::Normal => spec.row_height,
            Density::Comfortable => spec.row_height + 8.,
        }
    }

    pub(crate) fn selection_color(&self) -> Hsla {
        self.selection.unwrap_or_else(color::selection)
    }

    pub(crate) fn hover_color(&self) -> Hsla {
        self.hover.unwrap_or_else(color::hover)
    }
}

/// What the table tells the app.
#[derive(Debug, Clone, PartialEq)]
pub enum TableEvent {
    /// A column was selected (its summary clicked), or the selection cleared.
    Selected(Option<usize>),
    /// A column's role tag was clicked: the app changes the role ([`TableView::set_roles`](crate::TableView::set_roles)).
    RoleClicked(usize),
    /// The rows selected by a click (rows of the table, ascending; empty: none).
    RowsSelected(Vec<usize>),
    /// The toolbar's filter was picked (`None`: every row).
    FilterChanged(Option<SharedString>),
    /// The summary strip was unfolded (`true`) or folded (`false`).
    SummaryToggled(bool),
    /// The row thumbnail setting or active style changed (apps persist this with the session).
    ThumbnailsChanged(ThumbnailState),
}
