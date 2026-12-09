//! The columns each plot takes, by role, and the options it has. The parameters are the view's
//! mappings: `x`, `y`, `z`, `group` and `columns` ([`crate::table::Mapping`]'s fields, and a
//! lienzo chart's of the same names). Only what a plot draws is listed.

use super::input::{ColumnKind, ColumnKind::*, InputRole};

use super::PlotKind;

const fn need(param: &'static str, label: &'static str, kind: ColumnKind) -> InputRole {
    InputRole::new(param, label, kind)
}

const fn maybe(param: &'static str, label: &'static str, kind: ColumnKind) -> InputRole {
    InputRole::optional(param, label, kind)
}

const VALUES: InputRole = need("y", "Values (Y)", Numeric);
const GROUPS: InputRole = maybe("group", "Groups", Categorical);
const X: InputRole = need("x", "X axis", Numeric);
const Y: InputRole = need("y", "Y axis", Numeric);
/// A bar per group: a measure's mean (± 95 % CI), or the rows
const BAR_VALUES: InputRole = need("y", "Values (Y)", Numeric).or("Count of rows");
const COLUMNS: InputRole = need("columns", "Columns", NumericList);
/// A category's size: the measure's sum (or mean), or the rows
const SIZES: InputRole = need("y", "Values (Y)", Numeric).or("Count of rows");
const CATEGORIES: InputRole = need("group", "Groups", Categorical);
/// Along x, or along the rows' order
const ALONG: InputRole = need("x", "X axis", Numeric).or("Row order");
const Z: InputRole = maybe("z", "Z axis (3D)", Numeric).or("None (2D)");
const WEIGHT: InputRole = need("y", "Weight", Numeric).or("Count of rows");
const SANKEY: [InputRole; 3] = [need("x", "Source", Categorical), need("group", "Target", Categorical), WEIGHT];
/// An edge list, or the correlation network of the columns
const GRAPH: [InputRole; 4] = [
    maybe("x", "Source", Categorical).or("None (correlations)"),
    maybe("group", "Target", Categorical),
    WEIGHT,
    maybe("columns", "Columns (correlations)", NumericList),
];

impl PlotKind {
    /// The columns it takes, in the order they are asked.
    pub fn inputs(self) -> &'static [InputRole] {
        use PlotKind::*;
        match self {
            Box | Violin | Beeswarm | Histogram | Density | Ridgeline | Ecdf => &[VALUES, GROUPS],
            Bar => &[BAR_VALUES, GROUPS],
            Qq => &[VALUES],
            Scatter | Bubble => &[X, Y, Z],
            ConnectedScatter | Line | TimeSeries | Density2d | Hexbin => &[X, Y],
            Heatmap | Correlogram | Dendrogram => &[COLUMNS],
            Radar | Parallel => &[COLUMNS, GROUPS],
            Lollipop | CircularBar | Wordcloud | Pie | Doughnut | Treemap | Waffle | CircularPacking => {
                &[SIZES, CATEGORIES]
            }
            GroupedStackedBar => &[COLUMNS, CATEGORIES],
            Area => &[ALONG, VALUES],
            StackedArea | Streamchart => &[ALONG, COLUMNS],
            Sankey => &SANKEY,
            Chord | Network | Arc | EdgeBundling => &GRAPH,
        }
    }

    /// Its input for parameter `param`, if it takes one.
    pub fn input(self, param: &str) -> Option<&'static InputRole> {
        self.inputs().iter().find(|r| r.param == param)
    }

    /// Its x is a measure (an axis), not a grouping.
    pub fn numeric_x(self) -> bool {
        self.input("x").is_some_and(|r| r.kind == Numeric)
    }

    /// It can split or colour by a groups column.
    pub fn uses_groups(self) -> bool {
        self.input("group").is_some()
    }

    /// It takes several measures.
    pub fn takes_columns(self) -> bool {
        self.input("columns").is_some()
    }

    /// One distribution or summary per group, on a categorical x: the plots that show a
    /// comparison of groups (points, intervals and significance brackets apply).
    pub fn compares_groups(self) -> bool {
        matches!(self, Self::Box | Self::Violin | Self::Beeswarm | Self::Bar)
    }

    /// Draws mean ± 95 % CI when asked.
    pub fn supports_ci(self) -> bool {
        self.compares_groups()
    }

    /// Has a bin count.
    pub fn has_bins(self) -> bool {
        matches!(self, Self::Histogram | Self::Density2d | Self::Hexbin)
    }

    /// Can stack its bars.
    pub fn can_stack(self) -> bool {
        self == Self::GroupedStackedBar
    }
}
