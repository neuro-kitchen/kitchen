---
title: Linking views
description: "One clock and one selection per workspace; plot views bound to time; blueprints."
---

## One clock

`Clock` holds the cursor (seconds of the reference clock), playback and its rate, the frame step,
and the **visible window**. `ClockEvent::Moved` and `ClockEvent::Visible` tell the views;
`clock.state()` is the `ClockState` a binding reads. Playback pages the window so the cursor stays
in it.

## One selection

`SelectionModel` wraps kitchen-scene's `Selection` (entities and their instances, in the order
picked) and emits `SelectionChanged`. A raster row click, a chart click or lasso, and an app's
table all change it; every view redraws what it highlights.

## Plot views

`PlotView` puts a kitchen-plot chart in a view, built by the app's function of the clock's state
and the selection. It builds again when its binding says the clock move matters, or when the
selection changes; a lasso replaces the selection with the instances it holds and tells the app
the rows inside it (`PlotEvent::Lasso`, for a split).

## Blueprints

A `Blueprint` is a workspace's views as data: each view's kind, title, entities, time binding and
settings, the arrangement, the visible window. It is saved with the workspace and opened again as
it was; a script can write one to open a layout.
