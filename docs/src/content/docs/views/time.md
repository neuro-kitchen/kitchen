---
title: Time and sync
description: "kitchen-time: timelines, each source's time index, alignments fitted from sync pulses, frame times, and a view's time binding."
---

`kitchen-time` holds time without drawing anything. Times are `f64` seconds.

## Timelines and ranges

A `Timeline` is seconds (the reference clock, a camera's clock) or a sequence (frame numbers).
`TimeRange` is a closed interval; either end may be infinite (`[-∞, cursor]` is "everything up to
the cursor").

## A source's own time

`TimeIndex` says when each item of a source happened, as NWB does: a **rate** (`rate`, `start`,
`len`) or **timestamps**. `time_of(i)`, `index_at(t)` and `range(r)` go both ways.

`Alignment` maps a source's clock onto the reference clock: `reference = slope · t + offset`.
`fit` pairs sync pulses by their intervals (lost pulses tolerated), fits slope and offset by least
squares and reports residuals. `AlignedIndex` is an index with its alignment: ask in reference
time, get the source's items.

`FrameTimes` are a video's frame timestamps: `frame_at(t)`, gaps (dropped frames), the median
interval the clock steps by.

## A view's binding

`TimeBinding { timeline, mode }` says what part of time a view shows:

| Mode | Shows | Query |
|---|---|---|
| `Static` | everything | `All` |
| `AtCursor` | what is at the cursor | `LatestAt { t }` |
| `Window { before, after }` | a window around the cursor | `Range` |
| `Visible` | the time panel's visible window | `Range` |
| `Accumulate` | everything up to the cursor | `Range [-∞, cursor]` |

`binding.query(&clock)` gives the query; `binding.needs_update(&before, &now)` says whether a
clock move changes what the view shows (a static view never redraws for time).
