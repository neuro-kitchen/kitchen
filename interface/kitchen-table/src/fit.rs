//! Column widths that follow their content: each column as wide as its longest value or its
//! header, within a floor and a cap, the pane's spare width left empty; a hand-set width wins; a double-click on the column's edge
//! fits it again (as Excel does). Text is measured by character count (the cells' fonts are
//! known), on a sample of the rows so a million-row table stays instant.

use crate::data::{Column, TableData, Values};
use crate::options::TableSpec;

/// Rows looked at per column (spread over the table: first, last and evenly between).
pub const SAMPLED_ROWS: usize = 2_000;
/// The widest a fitted column starts (px); drag the edge for more.
pub const MAX_FITTED: f32 = 360.;
/// Cells' side padding (both sides, px).
const PAD: f32 = 16.;
/// Width of a character in the cells (`text_sm`): monospace digits, proportional text.
const MONO_CHAR: f32 = 8.4;
const SANS_CHAR: f32 = 7.4;
/// The header's type mark, gaps and room for the sort arrow (px).
const HEADER_EXTRA: f32 = 16. + 8. + 18.;
/// A header's unit (`text_xs`): per character.
const UNIT_CHAR: f32 = 6.6;

/// Each column's natural width: its longest value or its header, whichever is wider, kept between
/// `floor` and [`MAX_FITTED`].
pub fn natural_widths(data: &TableData, spec: &TableSpec, floor: f32) -> Vec<f32> {
    data.columns.iter().map(|c| natural_width(c, spec).clamp(floor, MAX_FITTED.max(floor))).collect()
}

/// One column's natural width (px), before the floor and the cap.
pub fn natural_width(c: &Column, spec: &TableSpec) -> f32 {
    let header = c.name.chars().count() as f32 * SANS_CHAR
        + c.unit.as_ref().map_or(0., |u| 4. + u.chars().count() as f32 * UNIT_CHAR)
        + HEADER_EXTRA;
    let longest = match &c.values {
        Values::Number(v) => {
            sampled(v.len()).map(|i| spec.format(v[i]).chars().count()).max().unwrap_or(0) as f32 * MONO_CHAR
        }
        Values::Text(v) => {
            sampled(v.len())
                .map(|i| v[i].as_ref().map_or(spec.missing_text.chars().count(), |s| s.chars().count()))
                .max()
                .unwrap_or(0) as f32
                * SANS_CHAR
        }
    };
    header.max(longest + PAD)
}

/// The rows sampled out of `n`: all when few, else [`SAMPLED_ROWS`] evenly spread (first and last
/// included).
fn sampled(n: usize) -> impl Iterator<Item = usize> {
    let k = n.min(SAMPLED_ROWS);
    (0..k).map(move |i| if k == n { i } else { i * (n - 1) / (k - 1).max(1) })
}

/// The widths drawn: a hand-set width, else the natural one. A compact table (a side list) fills
/// `available` exactly: its fitted columns grow or shrink in proportion (never under 24 px).
pub fn layout(natural: &[f32], manual: &dyn Fn(usize) -> Option<f32>, available: f32, compact: bool) -> Vec<f32> {
    let base: Vec<f32> = natural.iter().enumerate().map(|(j, &w)| manual(j).unwrap_or(w)).collect();
    if !compact || available <= 0. {
        return base;
    }
    let fixed: f32 = (0..base.len()).filter_map(|j| manual(j)).sum();
    let fitted: f32 = base.iter().sum::<f32>() - fixed;
    let k = if fitted > 0. { (available - fixed).max(0.) / fitted } else { 1. };
    base.iter().enumerate().map(|(j, &w)| if manual(j).is_some() { w } else { (w * k).max(24.) }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::SharedString;

    #[test]
    fn a_column_is_as_wide_as_its_longest_value_or_header() {
        let spec = TableSpec::default();
        let short = Column::numbers("id", vec![Some(1.), Some(22.)]);
        let long = Column::text("label", vec![Some(SharedString::from("a much longer label than the header"))]);
        let w = natural_widths(&TableData::new("t", vec![short, long]), &spec, 40.);
        // "id" header beats two digits; the long label beats its header
        assert!(w[0] < 80., "{w:?}");
        assert!(w[1] > 200. && w[1] <= MAX_FITTED, "{w:?}");
    }

    #[test]
    fn floor_and_cap_hold() {
        let spec = TableSpec::default();
        let huge = Column::text("t", vec![Some(SharedString::from("x".repeat(500)))]);
        let w = natural_widths(&TableData::new("t", vec![huge, Column::numbers("n", vec![Some(1.)])]), &spec, 60.);
        assert_eq!(w[0], MAX_FITTED);
        assert_eq!(w[1], 60.);
    }

    #[test]
    fn sampling_keeps_the_ends_and_the_count() {
        let rows: Vec<usize> = sampled(1_000_000).collect();
        assert_eq!(rows.len(), SAMPLED_ROWS);
        assert_eq!((rows[0], *rows.last().unwrap()), (0, 999_999));
        assert_eq!(sampled(5).collect::<Vec<_>>(), [0, 1, 2, 3, 4]);
    }

    #[test]
    fn hand_set_widths_win_and_compact_squeezes_the_rest() {
        let natural = [100., 200., 100.];
        let manual = |j: usize| (j == 1).then_some(50.);
        assert_eq!(layout(&natural, &manual, 1000., false), [100., 50., 100.]);
        // Compact in 150 px: the hand-set 50 stays, the two others share 100
        assert_eq!(layout(&natural, &manual, 150., true), [50., 50., 50.]);
        // Not compact: no squeeze (the pane scrolls sideways) and no stretch
        assert_eq!(layout(&natural, &manual, 150., false), [100., 50., 100.]);
        // Compact in 450 px: the fitted ones grow to fill it
        assert_eq!(layout(&natural, &manual, 450., true), [200., 50., 200.]);
    }
}
