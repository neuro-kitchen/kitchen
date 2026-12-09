# kitchen-time

Time for the neuro-kitchen views, as plain data (serde, no UI, no I/O):

- `Timeline`, `TimeRange`: a named axis (seconds, or a sequence such as frame numbers) and a
  closed interval on it.
- `TimeIndex`: when each item of a source was taken, as NWB stores it: a rate and a start, or a
  list of timestamps. Time of an index, index shown at a time, indices in a range.
- `alignment`: a source's clock mapped onto the reference clock from shared sync pulses
  (`fit`: drift and offset, lost pulses tolerated, residuals kept).
- `AlignedIndex`: a source's index read in reference time.
- `frames`: video frame times, dropped frames found.
- `TimeBinding`: what part of time a view shows (everything, the cursor, a window around it, the
  visible range, everything up to the cursor), turned into a query from the clock's state.

The clock itself (cursor, play, rate) is kitchen-views' `Clock`; the scene that answers the
queries is kitchen-scene.
