---
title: Charts
description: "kitchen-plot: charts as data, every builder, drawing off the UI thread, zoom, pan, lasso and selection."
---

## Charts as data

A `Chart` is layers in the data's own units with axis names and the extent of its data; a
`ChartGrid` is cells sharing the x range. Layers:

| Layer | Draws |
|---|---|
| `Lines` | polylines (curves, waveforms, contours, paths) |
| `Points` | points, each optionally a row of an entity (`Rows`) |
| `Bars` | a histogram's bins from zero |
| `Marker` | a vertical line (zero lag, a trigger) |
| `Heatmap` | a grid of values on the heat map |
| `Area` | a band between two curves, along x or y (KDE fills, violins) |
| `Polygons` | filled polygons by ink or by value (hexagons, boxes, bars) |
| `Rules` | segments (whiskers, error bars, medians, raster ticks) |

Colours are meanings, not colours: `Ink::Instance(k)` is instance `k`'s colour in every chart and
both themes; `Unsorted`, `Grid`, `Text`, `Series(i)`. Charts travel as JSON, so a server can build
them and a page draw them.

## Builders

| Family | Builder | Notes |
|---|---|---|
| stat | `histogram` | equal bins, every group on the same bins; y fits the visible bars |
| | `kde` | Gaussian, Silverman's bandwidth (R's `bw.nrd0`) |
| | `ecdf` | steps through ties |
| | `box_plot` | quartiles, Tukey's whiskers, outliers |
| | `violin` | mirrored density with quartiles and median |
| | `bar`, `error_bars` | named values; mean ± SD, SEM or 95 % interval |
| | `matrix` | a matrix as a heat map, row 0 on top |
| xy | `scatter`, `line`, `area` | unsorted points drawn under instances |
| | `hexbin` | matplotlib's two-lattice binning |
| | `contour` | 2-D KDE (binned, separable Gaussian), marching squares |
| series | `amplitude`, `raster`, `psth` | spikes over time; PSTH as a rate in Hz |
| spatial2d | `trajectory`, `place_map`, `probe_layout` | a path up to the cursor; occupancy or rate maps |

The numbers (`transform`) are tested against R and SciPy.

## Drawing and picking

`draw(grid, view, w, h, palette, scale)` paints the plot areas into a BGRA `Frame` on the CPU, on
a background thread; axes are text laid over the image (`axes::labels`), sharp at any size.
`PointIndex` buckets a chart's points once, so a click (`nearest`) or a lasso (`in_polygon`) looks
at a few buckets instead of every point; hits map to rows (`rows_of`) and to the selection
(`selected_of`).

With the `gpui` feature, `ChartView` is all of it as a view: wheel zoom (Shift: x, Alt: y), drag
to pan, double-click for everything, a lasso tool (Shift+drag still pans), and `ChartEvent`s for
the app.
