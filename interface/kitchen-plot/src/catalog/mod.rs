//! Every plot of a table, declared once: its family, its name and hint for people, and the
//! columns it takes (by role). Front ends draw their plot pickers and input fields from this;
//! [`crate::table`] draws the ones kitchen-plot draws live ([`PlotKind::drawn_live`]), garnish
//! draws all of them as figures (lienzo). Moved from garnish-pipeline's `plots` (2026-12-09) so
//! lucem, garnish and dsp-kitchen list the same plots.
//!
//! | File | What |
//! |---|---|
//! | [`input`] | what a column input asks for (`ColumnKind`, `InputRole`) |
//! | [`describe`] | family, label, hint |
//! | [`inputs`] | the column inputs and the options each plot has |

pub mod describe;
pub mod input;
pub mod inputs;

use serde::{Deserialize, Serialize};

/// A plot, grouped as the R Graph Gallery groups them (maps left out). PCA, ICA and clustering
/// are not plots: they add columns (`PC1`, `cluster`) that any plot can map.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum PlotKind {
    // Distribution
    #[default]
    Box,
    Violin,
    Density,
    Histogram,
    Ridgeline,
    #[serde(alias = "strip")]
    Beeswarm,
    Qq,
    /// The share of rows at or below each value (kitchen-plot's).
    Ecdf,
    // Correlation
    Scatter,
    Heatmap,
    Correlogram,
    Bubble,
    ConnectedScatter,
    Density2d,
    /// Hexagon bins coloured by count: a scatter too dense to read (kitchen-plot's).
    Hexbin,
    // Ranking
    Bar,
    Radar,
    Wordcloud,
    Parallel,
    Lollipop,
    CircularBar,
    // Part of a whole
    GroupedStackedBar,
    Treemap,
    Doughnut,
    Pie,
    Dendrogram,
    CircularPacking,
    Waffle,
    // Evolution
    Line,
    Area,
    StackedArea,
    Streamchart,
    TimeSeries,
    // Flow
    Chord,
    Network,
    Sankey,
    Arc,
    EdgeBundling,
}

/// The families plots are listed under.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Family {
    Distribution,
    Correlation,
    Ranking,
    PartOfWhole,
    Evolution,
    Flow,
}

impl Family {
    pub const ALL: [Self; 6] =
        [Self::Distribution, Self::Correlation, Self::Ranking, Self::PartOfWhole, Self::Evolution, Self::Flow];

    pub fn label(self) -> &'static str {
        match self {
            Self::Distribution => "Distribution",
            Self::Correlation => "Correlation",
            Self::Ranking => "Ranking",
            Self::PartOfWhole => "Part of a whole",
            Self::Evolution => "Evolution",
            Self::Flow => "Flow",
        }
    }

    /// Its plots, in the catalog's order.
    pub fn plots(self) -> Vec<PlotKind> {
        PlotKind::ALL.into_iter().filter(|p| p.family() == self).collect()
    }
}

impl PlotKind {
    /// Every plot, family by family.
    pub const ALL: [Self; 38] = [
        Self::Box,
        Self::Violin,
        Self::Density,
        Self::Histogram,
        Self::Ridgeline,
        Self::Beeswarm,
        Self::Qq,
        Self::Ecdf,
        Self::Scatter,
        Self::Heatmap,
        Self::Correlogram,
        Self::Bubble,
        Self::ConnectedScatter,
        Self::Density2d,
        Self::Hexbin,
        Self::Bar,
        Self::Radar,
        Self::Wordcloud,
        Self::Parallel,
        Self::Lollipop,
        Self::CircularBar,
        Self::GroupedStackedBar,
        Self::Treemap,
        Self::Doughnut,
        Self::Pie,
        Self::Dendrogram,
        Self::CircularPacking,
        Self::Waffle,
        Self::Line,
        Self::Area,
        Self::StackedArea,
        Self::Streamchart,
        Self::TimeSeries,
        Self::Chord,
        Self::Network,
        Self::Sankey,
        Self::Arc,
        Self::EdgeBundling,
    ];
}

impl PlotKind {
    /// Whether kitchen-plot draws it live ([`crate::table::chart`]); the others are figures
    /// only (garnish's, with lienzo).
    pub fn drawn_live(self) -> bool {
        use PlotKind::*;
        matches!(
            self,
            Box | Violin
                | Density
                | Histogram
                | Ecdf
                | Scatter
                | Hexbin
                | Density2d
                | Heatmap
                | Correlogram
                | Bar
                | Line
                | TimeSeries
                | ConnectedScatter
                | Area
        )
    }

    /// The plots kitchen-plot draws live, in the catalog's order.
    pub fn live() -> Vec<PlotKind> {
        Self::ALL.into_iter().filter(|k| k.drawn_live()).collect()
    }

    /// Its name in files (`"box"`, `"density2d"`).
    pub fn name(self) -> String {
        serde_json::to_value(self).ok().and_then(|v| v.as_str().map(str::to_string)).unwrap_or_default()
    }

    /// The kind named `name` in a file: its name, its label ("Boxplot"), or an older app's
    /// title ("Box plot", "Counts").
    pub fn parse(name: &str) -> Option<PlotKind> {
        let lower = name.trim().to_ascii_lowercase();
        let old = match lower.as_str() {
            "box plot" => Some(PlotKind::Box),
            "counts" => Some(PlotKind::Bar),
            _ => None,
        };
        old.or_else(|| serde_json::from_value(serde_json::Value::String(lower.clone())).ok())
            .or_else(|| Self::ALL.into_iter().find(|k| k.label().eq_ignore_ascii_case(name.trim())))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_plot_has_a_family_and_inputs() {
        for kind in PlotKind::ALL {
            assert!(!kind.label().is_empty() && !kind.hint().is_empty());
            assert!(Family::ALL.contains(&kind.family()));
            assert!(!kind.inputs().is_empty(), "{kind:?} takes no columns");
            assert_eq!(PlotKind::parse(&kind.name()), Some(kind), "{kind:?}");
        }
        let listed: usize = Family::ALL.iter().map(|f| f.plots().len()).sum();
        assert_eq!(listed, PlotKind::ALL.len());
    }

    #[test]
    fn old_names_still_read() {
        let k: PlotKind = serde_json::from_str("\"strip\"").unwrap();
        assert_eq!(k, PlotKind::Beeswarm);
        assert_eq!(serde_json::to_string(&PlotKind::Density2d).unwrap(), "\"density2d\"");
        assert_eq!(PlotKind::parse("Box plot"), Some(PlotKind::Box));
        assert_eq!(PlotKind::parse("Counts"), Some(PlotKind::Bar));
        assert_eq!(PlotKind::parse("Histogram"), Some(PlotKind::Histogram));
    }
}
