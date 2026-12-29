//! The timeline's data and the pure work on it: which rows show, where a time falls, the axis.

use std::collections::HashMap;

use gpui_kit::{Hsla, SharedString};

/// How a mark is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MarkShape {
    /// A bar from start to end (a run, a stream's data).
    Segment,
    /// A paler bar with an edge (data held but not stored: a preview).
    Hatched,
    /// A thin line at the start (one frame, one event).
    Tick,
    /// A line with its label (a note).
    Flag,
    /// A diamond at the start (a revision).
    Diamond,
    /// A bar with its label inside (an epoch).
    Span,
}

/// One thing on a lane.
#[derive(Clone, Debug, PartialEq)]
pub struct Mark {
    /// Where it starts (s, on the timeline's clock).
    pub start: f64,
    /// Where it ends (= `start` for an instant).
    pub end: f64,
    /// How it is drawn.
    pub shape: MarkShape,
    /// Its colour.
    pub color: Hsla,
    /// Its label (flags, spans).
    pub label: Option<SharedString>,
    /// What it is, in its tooltip.
    pub tip: Option<SharedString>,
}

impl Mark {
    /// A mark `shape` over `start..end`, coloured `color`.
    pub fn new(shape: MarkShape, start: f64, end: f64, color: Hsla) -> Self {
        Self { start, end: end.max(start), shape, color, label: None, tip: None }
    }

    /// Its label.
    pub fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = Some(label.into());
        self
    }

    /// Its tooltip.
    pub fn tip(mut self, tip: impl Into<SharedString>) -> Self {
        self.tip = Some(tip.into());
        self
    }
}

/// A lane: one stream of a source.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TrackLane {
    /// Its id (unique in its group).
    pub id: SharedString,
    /// Its name.
    pub title: SharedString,
    /// A short detail after the name (385 ch, 119 fps).
    pub detail: Option<SharedString>,
    /// What is on it.
    pub marks: Vec<Mark>,
}

/// A group of lanes: one source (a device) or the session.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TrackGroup {
    /// Its id (unique).
    pub id: SharedString,
    /// Its name.
    pub title: SharedString,
    /// A short detail after the name.
    pub detail: Option<SharedString>,
    /// Its colour (a dot before the name).
    pub color: Option<Hsla>,
    /// Its own marks, on its row whether open or folded (a device's runs).
    pub marks: Vec<Mark>,
    /// Its lanes.
    pub lanes: Vec<TrackLane>,
}

/// Everything the timeline shows.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tracks {
    /// Its groups, top to bottom.
    pub groups: Vec<TrackGroup>,
    /// The axis' start (s).
    pub start: f64,
    /// The axis' end (s).
    pub end: f64,
    /// What the views show now, as a bracket.
    pub window: Option<(f64, f64)>,
    /// Now (a live run's newest sample), as a line.
    pub head: Option<f64>,
}

/// Which groups are open; those never toggled follow `open_by_default`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Folds {
    open: HashMap<SharedString, bool>,
    /// Whether a group is open until toggled.
    pub open_by_default: bool,
}

impl Folds {
    /// Groups open until toggled when `open_by_default`, else folded.
    pub fn new(open_by_default: bool) -> Self {
        Self { open: HashMap::new(), open_by_default }
    }

    /// Whether `group` is open.
    pub fn is_open(&self, group: &str) -> bool {
        self.open.get(group).copied().unwrap_or(self.open_by_default)
    }

    /// Open or fold `group`.
    pub fn toggle(&mut self, group: &str) {
        let now = self.is_open(group);
        self.open.insert(SharedString::from(group.to_string()), !now);
    }

    /// Set `group` open or folded.
    pub fn set(&mut self, group: &str, open: bool) {
        self.open.insert(SharedString::from(group.to_string()), open);
    }
}

/// A row as drawn.
#[derive(Clone, Debug, PartialEq)]
pub enum Row {
    /// A group's head: folded, it carries its lanes' marks as well.
    Group {
        /// The group's index.
        group: usize,
        /// Whether it is open.
        open: bool,
        /// What its row shows.
        marks: Vec<Mark>,
    },
    /// An open group's lane.
    Lane {
        /// The group's index.
        group: usize,
        /// The lane's index in it.
        lane: usize,
    },
}

/// The rows of `tracks` with `folds`: a group's row, then its lanes when it is open (a group
/// with one lane or none has nothing to open: its lane's marks are on its row).
pub fn rows(tracks: &Tracks, folds: &Folds) -> Vec<Row> {
    let mut out = Vec::new();
    for (g, group) in tracks.groups.iter().enumerate() {
        let openable = group.lanes.len() > 1;
        let open = openable && folds.is_open(&group.id);
        let mut marks = group.marks.clone();
        if !open {
            marks.extend(group.lanes.iter().flat_map(|l| l.marks.iter().cloned()));
        }
        out.push(Row::Group { group: g, open, marks });
        if open {
            out.extend((0..group.lanes.len()).map(|lane| Row::Lane { group: g, lane }));
        }
    }
    out
}

/// Where `t` falls on an axis `start..end`, 0 to 1 (clamped).
pub fn frac(t: f64, start: f64, end: f64) -> f32 {
    if end <= start {
        return 0.;
    }
    ((t - start) / (end - start)).clamp(0., 1.) as f32
}

/// The axis' labelled ticks over `start..end`, at most `max` of them, on a round step (1, 2, 5
/// × 10ⁿ s; minutes and hours past 60 s): `(time, label)`.
pub fn axis_ticks(start: f64, end: f64, max: usize) -> Vec<(f64, SharedString)> {
    let span = end - start;
    if span.is_nan() || span <= 0. || max == 0 {
        return Vec::new();
    }
    const STEPS: [f64; 16] = [0.001, 0.002, 0.005, 0.01, 0.02, 0.05, 0.1, 0.2, 0.5, 1., 2., 5., 10., 15., 30., 60.];
    let raw = span / max as f64;
    let step = STEPS.iter().copied().find(|s| *s >= raw).unwrap_or_else(|| {
        // Minutes, then hours: 1, 2, 5, 10, 15, 30 of them
        [60., 120., 300., 600., 900., 1800., 3600., 7200., 18_000., 36_000.]
            .into_iter()
            .find(|s| *s >= raw)
            .unwrap_or((raw / 3600.).ceil() * 3600.)
    });
    let first = (start / step).ceil() * step;
    let mut out = Vec::new();
    let mut t = first;
    while t <= end + step * 1e-9 && out.len() <= max {
        out.push((t, clock_label(t, step)));
        t += step;
    }
    out
}

/// `t` as a clock reading fine enough for ticks `step` apart (1:05, 0:00:12.5, 3.250 s).
fn clock_label(t: f64, step: f64) -> SharedString {
    let neg = t < 0.;
    let a = t.abs();
    let text = if step < 1. {
        let digits = if step < 0.01 {
            3
        } else if step < 0.1 {
            2
        } else {
            1
        };
        format!("{a:.digits$} s")
    } else {
        let s = a.round() as u64;
        let (h, m, sec) = (s / 3600, (s / 60) % 60, s % 60);
        if h > 0 { format!("{h}:{m:02}:{sec:02}") } else { format!("{m}:{sec:02}") }
    };
    if neg { format!("−{text}").into() } else { text.into() }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lane(id: &str, at: f64) -> TrackLane {
        TrackLane {
            id: id.to_string().into(),
            title: id.to_string().into(),
            detail: None,
            marks: vec![Mark::new(MarkShape::Segment, at, at + 1., gpui_kit::black())],
        }
    }

    fn tracks() -> Tracks {
        Tracks {
            groups: vec![
                TrackGroup {
                    id: "ephys".into(),
                    lanes: vec![lane("filtered", 0.), lane("spikes", 2.)],
                    ..Default::default()
                },
                TrackGroup { id: "video".into(), lanes: vec![lane("cam0", 4.)], ..Default::default() },
            ],
            start: 0.,
            end: 10.,
            ..Default::default()
        }
    }

    #[test]
    fn a_folded_group_carries_its_lanes_marks_and_an_open_one_lists_its_lanes() {
        let t = tracks();
        let mut folds = Folds::default();
        let folded = rows(&t, &folds);
        assert_eq!(folded.len(), 2, "one row per group");
        assert!(matches!(&folded[0], Row::Group { open: false, marks, .. } if marks.len() == 2));
        folds.toggle("ephys");
        let open = rows(&t, &folds);
        assert_eq!(open.len(), 4, "ephys open: its two lanes under it");
        assert!(matches!(&open[0], Row::Group { open: true, marks, .. } if marks.is_empty()));
        folds.toggle("video");
        assert_eq!(rows(&t, &folds).len(), 4, "a one-lane group has nothing to open");
    }

    #[test]
    fn groups_open_by_default_when_asked_and_fold_on_toggle() {
        let mut folds = Folds::new(true);
        assert!(folds.is_open("session"));
        folds.toggle("session");
        assert!(!folds.is_open("session"));
        folds.set("session", true);
        assert!(folds.is_open("session"));
    }

    #[test]
    fn times_fall_between_zero_and_one() {
        assert_eq!(frac(5., 0., 10.), 0.5);
        assert_eq!(frac(-1., 0., 10.), 0.);
        assert_eq!(frac(11., 0., 10.), 1.);
        assert_eq!(frac(1., 3., 3.), 0.);
    }

    #[test]
    fn axis_ticks_take_round_steps_and_read_as_a_clock() {
        let t = axis_ticks(0., 600., 6);
        let labels: Vec<&str> = t.iter().map(|(_, l)| l.as_ref()).collect();
        assert_eq!(labels, ["0:00", "2:00", "4:00", "6:00", "8:00", "10:00"]);
        let fine = axis_ticks(0., 1., 5);
        assert_eq!(fine[1].1.as_ref(), "0.2 s");
        let long = axis_ticks(0., 7200., 4);
        assert_eq!(long.last().map(|(_, l)| l.as_ref()), Some("2:00:00"));
        assert!(axis_ticks(5., 5., 4).is_empty());
    }
}
