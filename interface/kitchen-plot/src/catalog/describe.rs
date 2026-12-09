//! What a plot is called, what it shows, and its family.

use super::{Family, PlotKind};

impl PlotKind {
    /// Its name for people.
    pub fn label(self) -> &'static str {
        match self {
            Self::Violin => "Violin",
            Self::Density => "Density",
            Self::Histogram => "Histogram",
            Self::Box => "Boxplot",
            Self::Ridgeline => "Ridgeline",
            Self::Beeswarm => "Beeswarm",
            Self::Qq => "Q–Q",
            Self::Ecdf => "ECDF",
            Self::Scatter => "Scatter",
            Self::Heatmap => "Heatmap",
            Self::Correlogram => "Correlogram",
            Self::Bubble => "Bubble",
            Self::ConnectedScatter => "Connected scatter",
            Self::Density2d => "Density 2D",
            Self::Hexbin => "Hexbin",
            Self::Bar => "Barplot",
            Self::Radar => "Spider / Radar",
            Self::Wordcloud => "Wordcloud",
            Self::Parallel => "Parallel",
            Self::Lollipop => "Lollipop",
            Self::CircularBar => "Circular bar",
            Self::GroupedStackedBar => "Grouped / Stacked bar",
            Self::Treemap => "Treemap",
            Self::Doughnut => "Doughnut",
            Self::Pie => "Pie chart",
            Self::Dendrogram => "Dendrogram",
            Self::CircularPacking => "Circular packing",
            Self::Waffle => "Waffle",
            Self::Line => "Line plot",
            Self::Area => "Area",
            Self::StackedArea => "Stacked area",
            Self::Streamchart => "Streamchart",
            Self::TimeSeries => "Time series",
            Self::Chord => "Chord",
            Self::Network => "Network",
            Self::Sankey => "Sankey",
            Self::Arc => "Arc diagram",
            Self::EdgeBundling => "Edge bundling",
        }
    }

    /// What it shows, in a line (a tooltip).
    pub fn hint(self) -> &'static str {
        match self {
            Self::Violin => "Distribution density per group",
            Self::Density => "Smoothed continuous distribution",
            Self::Histogram => "Binned distribution of one measure",
            Self::Box => "Median, quartiles and spread per group",
            Self::Ridgeline => "Stacked group density profiles",
            Self::Beeswarm => "Individual observations arranged without overlap",
            Self::Qq => "Sample quantiles against theoretical normal quantiles",
            Self::Ecdf => "The share of rows at or below each value, per group",
            Self::Scatter => "Two or three measures (X, Y, optional Z 3D) coloured by feature",
            Self::Heatmap => "Correlations of the columns as shaded cells",
            Self::Correlogram => "Pairwise correlation matrix across numeric columns",
            Self::Bubble => "Scatter encoded with a third measure as point size",
            Self::ConnectedScatter => "Ordered trajectory linking consecutive X–Y points",
            Self::Density2d => "2D binned density of two continuous measures",
            Self::Hexbin => "Hexagon bins coloured by count, for dense scatters",
            Self::Bar => "Summary values compared across groups",
            Self::Radar => "Multi-variable profile across radial axes",
            Self::Wordcloud => "Category frequencies sized by weight",
            Self::Parallel => "Multi-column trajectories across parallel axes",
            Self::Lollipop => "Ranked values as stems and markers",
            Self::CircularBar => "Radial bar comparison across categories",
            Self::GroupedStackedBar => "Multi-variable bars grouped or stacked by category",
            Self::Treemap => "Proportional nested rectangles by group value",
            Self::Doughnut => "Proportional ring segments by group",
            Self::Pie => "Proportional slices of a whole",
            Self::Dendrogram => "Average-linkage tree of the columns by correlation",
            Self::CircularPacking => "Proportional packed circles by group",
            Self::Waffle => "10×10 proportional unit grid",
            Self::Line => "Measure along an ordered X axis",
            Self::Area => "Filled evolution curve along X",
            Self::StackedArea => "Cumulative evolution of multiple measures",
            Self::Streamchart => "Centered organic flow of multiple series",
            Self::TimeSeries => "Sequential observations over time or index",
            Self::Chord => "Circular flow matrix between categories",
            Self::Network => "Nodes and weighted links, laid out by force",
            Self::Sankey => "Weighted directional flows across stages",
            Self::Arc => "Linear node layout with curved connection arcs",
            Self::EdgeBundling => "Circular links bent toward the centre",
        }
    }

    pub fn family(self) -> Family {
        match self {
            Self::Violin
            | Self::Density
            | Self::Histogram
            | Self::Box
            | Self::Ridgeline
            | Self::Beeswarm
            | Self::Qq
            | Self::Ecdf => Family::Distribution,
            Self::Scatter
            | Self::Heatmap
            | Self::Correlogram
            | Self::Bubble
            | Self::ConnectedScatter
            | Self::Density2d
            | Self::Hexbin => Family::Correlation,
            Self::Bar | Self::Radar | Self::Wordcloud | Self::Parallel | Self::Lollipop | Self::CircularBar => {
                Family::Ranking
            }
            Self::GroupedStackedBar
            | Self::Treemap
            | Self::Doughnut
            | Self::Pie
            | Self::Dendrogram
            | Self::CircularPacking
            | Self::Waffle => Family::PartOfWhole,
            Self::Line | Self::Area | Self::StackedArea | Self::Streamchart | Self::TimeSeries => Family::Evolution,
            Self::Chord | Self::Network | Self::Sankey | Self::Arc | Self::EdgeBundling => Family::Flow,
        }
    }
}
