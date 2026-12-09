//! The chart of each plot kitchen-plot draws live, from a table's rows.

use crate::catalog::PlotKind;
use crate::charts::stat::{self, Spread};
use crate::charts::{Group, XyGroup, xy};
use crate::model::{Chart, Ink};

use super::groups::Split;
use super::{Columns, Mapping};

/// Points drawn at most by a scatter-like plot (the rows are thinned evenly beyond).
const MAX_POINTS: usize = 20_000;

/// A plot drawn: its chart (`None`: nothing to draw, or a kind not drawn live) and its groups,
/// in their order (empty: not split), for a legend.
pub struct Drawn {
    pub chart: Option<Chart>,
    pub groups: Vec<String>,
}

/// `kind`'s chart of `rows` (indices into the columns, in the order shown), its columns as
/// `mapping` says ([`super::resolve`] it first). `ink(group, name)` colours a group: `name` is
/// `None` when the rows are not split.
pub fn chart(
    kind: PlotKind,
    mapping: &Mapping,
    cols: &Columns,
    rows: &[usize],
    ink: &dyn Fn(usize, Option<&str>) -> Ink,
) -> Drawn {
    let col = |name: &Option<String>| name.as_ref().and_then(|n| cols.index(n));
    let (x, y) = (col(&mapping.x), col(&mapping.y));
    let split = Split::new(cols, col(&mapping.group), rows);
    let label = |n: &Option<String>| n.clone().unwrap_or_default();
    let name = |g: usize| split.names.get(g).map(String::as_str);
    let ink_of = |g: usize| ink(g, name(g));
    // A column's values by group
    let by_group = |column: Option<usize>| -> Vec<Group> {
        let mut per: Vec<Vec<f64>> = vec![Vec::new(); split.len()];
        for &r in rows {
            if let Some(v) = column.and_then(|c| cols.number(c, r)) {
                per[split.of(r)].push(v);
            }
        }
        per.into_iter()
            .enumerate()
            .map(|(g, values)| Group::new(name(g).map_or_else(|| label(&mapping.y), str::to_string), ink_of(g), values))
            .collect()
    };
    // (x, y) points by group, thinned to MAX_POINTS
    let step = rows.len().div_ceil(MAX_POINTS).max(1);
    let points_by_group = || -> Vec<Vec<(f32, f32)>> {
        let mut per: Vec<Vec<(f32, f32)>> = vec![Vec::new(); split.len()];
        for &r in rows.iter().step_by(step) {
            if let (Some(a), Some(b)) = (x.and_then(|c| cols.number(c, r)), y.and_then(|c| cols.number(c, r))) {
                per[split.of(r)].push((a as f32, b as f32));
            }
        }
        per
    };
    let all_points = || points_by_group().into_iter().flatten().collect::<Vec<_>>();
    let (lx, ly) = (label(&mapping.x), label(&mapping.y));
    use PlotKind::*;
    let chart = match kind {
        Histogram if split.names.len() > 1 => stat::histogram_stacked(&by_group(y), 30, None, &ly),
        Histogram => stat::histogram(&by_group(y), 30, None, &ly),
        Density => stat::kde(&by_group(y), &ly),
        Ecdf => stat::ecdf(&by_group(y), &ly),
        Box => stat::box_plot(&by_group(y), &ly),
        Violin => stat::violin(&by_group(y), &ly),
        // A measure's mean ± 95 % CI per group, else the rows per group
        Bar if y.is_some() => stat::error_bars(&by_group(y), Spread::Ci95, &ly),
        Bar => {
            let mut counts = vec![0usize; split.len()];
            for &r in rows {
                counts[split.of(r)] += 1;
            }
            let bars: Vec<(String, f64, Ink)> = counts
                .iter()
                .enumerate()
                .map(|(g, &n)| (name(g).unwrap_or("rows").to_string(), n as f64, ink_of(g)))
                .collect();
            stat::bar(&bars, "rows")
        }
        Scatter => {
            let groups = points_by_group().into_iter().enumerate().map(|(g, p)| XyGroup::new(ink_of(g), p)).collect();
            xy::scatter(groups, 1.5, &lx, &ly)
        }
        Hexbin => xy::hexbin(&all_points(), 40, &lx, &ly),
        Density2d => xy::contour(&all_points(), &[0.1, 0.25, 0.5, 0.75, 0.9], &lx, &ly),
        // Along x (sorted), or the points in the rows' order
        Line | TimeSeries | ConnectedScatter => {
            let series = points_by_group()
                .into_iter()
                .enumerate()
                .map(|(g, mut p)| {
                    if kind != ConnectedScatter {
                        p.sort_by(|a, b| a.0.total_cmp(&b.0));
                    }
                    (ink_of(g), p)
                })
                .collect();
            xy::line(series, &lx, &ly)
        }
        Area => {
            // Along x, or along the rows' order when no x is chosen
            let mut p: Vec<(f32, f32)> = rows
                .iter()
                .step_by(step)
                .enumerate()
                .filter_map(|(i, &r)| {
                    let v = y.and_then(|c| cols.number(c, r))?;
                    let at = match x {
                        Some(c) => cols.number(c, r)?,
                        None => i as f64,
                    };
                    Some((at as f32, v as f32))
                })
                .collect();
            p.sort_by(|a, b| a.0.total_cmp(&b.0));
            let (along, upper): (Vec<f32>, Vec<f32>) = p.into_iter().unzip();
            let lower = vec![0.0; upper.len()];
            let along_label = if x.is_some() { lx } else { "row".into() };
            xy::area(ink_of(0), along, lower, upper, None, &along_label, &ly)
        }
        Heatmap | Correlogram => {
            let chosen: Vec<(String, usize)> =
                mapping.columns.iter().filter_map(|n| cols.index(n).map(|c| (n.clone(), c))).collect();
            let n = chosen.len();
            let mut values = vec![0f32; n * n];
            for (i, (_, a)) in chosen.iter().enumerate() {
                for (j, (_, b)) in chosen.iter().enumerate() {
                    values[i * n + j] = if i == j { 1.0 } else { pearson(cols, *a, *b, rows) as f32 };
                }
            }
            let names = chosen.into_iter().map(|(n, _)| n).collect();
            stat::matrix(&values, n, n, names, Some((-1.0, 1.0)), "correlation")
        }
        _ => None,
    };
    Drawn { chart, groups: split.names }
}

/// The Pearson correlation of columns `a` and `b` over `rows` (both present); 0 when either
/// does not vary.
fn pearson(cols: &Columns, a: usize, b: usize, rows: &[usize]) -> f64 {
    let pairs: Vec<(f64, f64)> =
        rows.iter().filter_map(|&r| Some((cols.number(a, r)?, cols.number(b, r)?))).collect();
    let n = pairs.len() as f64;
    if n < 2.0 {
        return 0.0;
    }
    let (ma, mb) = (pairs.iter().map(|p| p.0).sum::<f64>() / n, pairs.iter().map(|p| p.1).sum::<f64>() / n);
    let (mut sab, mut saa, mut sbb) = (0.0, 0.0, 0.0);
    for (x, y) in &pairs {
        sab += (x - ma) * (y - mb);
        saa += (x - ma) * (x - ma);
        sbb += (y - mb) * (y - mb);
    }
    if saa <= 0.0 || sbb <= 0.0 { 0.0 } else { sab / (saa * sbb).sqrt() }
}

#[cfg(test)]
pub(super) fn pearson_for_tests(cols: &Columns, a: usize, b: usize, rows: &[usize]) -> f64 {
    pearson(cols, a, b, rows)
}
