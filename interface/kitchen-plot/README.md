# kitchen-plot

Live plots for the neuro-kitchen apps, from dsp-kitchen's Curation charts.

- **Charts as data** (`model`): layers (lines, points, bars, markers, heat maps, areas, polygons,
  rules) in the data's own units; colours by meaning (`Ink`: an instance, the unsorted, the grid);
  points that know their rows. Charts travel as JSON.
- **Builders** (`charts`): histogram, KDE, ECDF, box, violin, bars, error bars, matrix heat map;
  scatter, line, area, hexbin, contour; amplitude over time, raster, PSTH; trajectory, place map,
  probe layout. Their numbers are kitchen-math's `stats::describe` (tested against R and SciPy);
  hexagon bins and contour lines are here (`transform`).
- **Drawing** (`raster`): on the CPU into a BGRA frame on a background thread; the axes are text
  over it (`axes`).
- **Interaction** (`interact`, `scale`): wheel zoom, drag pan, a lasso and a click through a bucket
  index, to rows and to the shared selection.
- **Time** (`time`): which rows a chart bound to time shows for the clock.
- **GPUI** (feature `gpui`): `ChartView`, all of it as a view.

Static figures for papers stay in garnish-plot. Arranging many views is kitchen-views' container.
