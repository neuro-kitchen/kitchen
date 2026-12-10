//! The time panel: lanes over one time axis (traces, rasters, spectrograms, events), following
//! the workspace's clock: its cursor drawn across every lane, its visible window what the lanes
//! show. The wheel zooms time (Shift: moves it), a drag moves it, a click seeks; a click on a
//! raster row selects its instance; on an events lane a double-click adds an interval, a drag
//! moves its edges, Delete removes it.
//!
//! Lanes read through traits ([`trace::TraceSource`], [`spectrogram::SpectrogramSource`]), so
//! the panel draws the scene store's series, an app's own reader or memory alike; every lane
//! draws off the UI thread, only the latest frame asked for.

pub mod axis;
pub mod events;
pub mod lane;
pub mod raster;
pub mod spectrogram;
pub mod trace;

mod input;
mod render;
mod work;

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use gpui_kit::{Bounds, Context, Entity, EventEmitter, FocusHandle, Pixels, RenderImage, Subscription, Task};
use kitchen_time::TimeRange;

use crate::clock::Clock;
use crate::selection::SelectionModel;
pub use events::{EventTrack, Interval};
pub use lane::Lane;
pub use raster::{RasterLane, RasterRow};
pub use spectrogram::{SpectrogramLane, SpectrogramSource, Spectrum};
#[cfg(feature = "store")]
pub use trace::StoreTraces;
pub use trace::{MemoryTraces, TraceLane, TraceMode, TraceSource};

/// What the panel tells the app.
#[derive(Clone, Debug, PartialEq)]
pub enum TimePanelEvent {
    /// Lane `lane`'s events were edited (save them).
    EventsEdited { lane: usize },
}

/// Width of the lanes' name column (logical px).
pub const LABEL_W: f32 = 120.;
/// The window shown first: up to this many seconds from the start.
const FIRST_WINDOW: f64 = 10.0;

/// A lane and what the panel keeps for it.
pub(crate) struct LaneState {
    pub lane: Lane,
    pub title: String,
    /// Logical px.
    pub height: f32,
    pub(crate) bounds: Rc<Cell<Bounds<Pixels>>>,
    pub(crate) image: Option<Arc<RenderImage>>,
    /// What the image was drawn for.
    pub(crate) drawn: Option<work::DrawKey>,
    /// Bumped when the lane's data or settings change.
    pub(crate) generation: u64,
    pub(crate) cancel: Arc<AtomicBool>,
    pub(crate) task: Option<Task<()>>,
    pub(crate) scale_hint: f32,
}

pub struct TimePanel {
    pub(crate) clock: Entity<Clock>,
    pub(crate) selection: Entity<SelectionModel>,
    pub(crate) lanes: Vec<LaneState>,
    pub(crate) focus: FocusHandle,
    pub(crate) drag: Option<input::Drag>,
    pub(crate) selection_generation: u64,
    _subs: Vec<Subscription>,
}

impl EventEmitter<TimePanelEvent> for TimePanel {}

impl TimePanel {
    pub fn new(clock: Entity<Clock>, selection: Entity<SelectionModel>, cx: &mut Context<Self>) -> Self {
        let subs = vec![
            cx.observe(&clock, |_, _, cx| cx.notify()),
            cx.subscribe(&selection, |this: &mut Self, _, _, cx| {
                this.selection_generation += 1;
                cx.notify();
            }),
        ];
        Self {
            clock,
            selection,
            lanes: Vec::new(),
            focus: cx.focus_handle(),
            drag: None,
            selection_generation: 0,
            _subs: subs,
        }
    }

    /// Adds `lane` under the others; its index. The first lane in time sets the clock's range
    /// and visible window when they are not set yet.
    pub fn add_lane(&mut self, title: impl Into<String>, lane: Lane, cx: &mut Context<Self>) -> usize {
        if let Some(span) = span_of(&lane) {
            self.clock.update(cx, |c, cx| {
                let (a, b) = c.range().map_or((span.start, span.end), |(a, b)| (a.min(span.start), b.max(span.end)));
                c.set_range(a, b, cx);
                if c.visible().is_none() {
                    c.set_visible(span.start, span.end.min(span.start + FIRST_WINDOW), cx);
                }
            });
        }
        let height = lane.default_height();
        self.lanes.push(LaneState {
            lane,
            title: title.into(),
            height,
            bounds: Rc::new(Cell::new(Bounds::default())),
            image: None,
            drawn: None,
            generation: 0,
            cancel: Arc::new(AtomicBool::new(false)),
            task: None,
            scale_hint: 0.0,
        });
        cx.notify();
        self.lanes.len() - 1
    }

    pub fn lanes(&self) -> usize {
        self.lanes.len()
    }

    pub fn lane(&self, i: usize) -> Option<&Lane> {
        self.lanes.get(i).map(|l| &l.lane)
    }

    /// Changes lane `i` (its channels, mode, data) and draws it again.
    pub fn update_lane(&mut self, i: usize, f: impl FnOnce(&mut Lane), cx: &mut Context<Self>) {
        if let Some(l) = self.lanes.get_mut(i) {
            f(&mut l.lane);
            l.generation += 1;
            cx.notify();
        }
    }

    pub fn remove_lane(&mut self, i: usize, cx: &mut Context<Self>) {
        if i < self.lanes.len() {
            self.lanes.remove(i);
            cx.notify();
        }
    }

    /// Lane `i`'s events, when it is an events lane.
    pub fn events(&self, i: usize) -> Option<&EventTrack> {
        match self.lane(i)? {
            Lane::Events(t) => Some(t),
            _ => None,
        }
    }

    /// The time the lanes show.
    pub fn visible(&self, cx: &gpui_kit::App) -> TimeRange {
        let c = self.clock.read(cx);
        let (a, b) = c.visible().or(c.range()).unwrap_or((0.0, FIRST_WINDOW));
        TimeRange::new(a, b)
    }
}

/// The reference time `lane` covers, when it has data in time.
fn span_of(lane: &Lane) -> Option<TimeRange> {
    match lane {
        Lane::Trace(t) => Some(t.source.span()),
        Lane::Spectrogram(s) => Some(s.source.span()),
        Lane::Raster(r) => {
            let (a, b) = r
                .rows
                .iter()
                .filter_map(|row| Some((*row.times.first()?, *row.times.last()?)))
                .fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), (x, y)| (a.min(x), b.max(y)));
            (a <= b).then(|| TimeRange::new(a, b))
        }
        Lane::Events(_) => None,
    }
}
