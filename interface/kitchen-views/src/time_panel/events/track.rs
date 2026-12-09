//! The editable track: intervals in time order, one selected.

use serde::{Deserialize, Serialize};

/// An interval (`start == end`: an event at a time) with its label.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Interval {
    pub start: f64,
    pub end: f64,
    #[serde(default)]
    pub label: String,
}

/// Which part of an interval the pointer holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Edge {
    Start,
    End,
    Body,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct EventTrack {
    pub intervals: Vec<Interval>,
    #[serde(skip)]
    pub selected: Option<usize>,
    /// The label new intervals get.
    #[serde(default)]
    pub label: String,
}

impl EventTrack {
    pub fn new(label: impl Into<String>) -> Self {
        Self { intervals: Vec::new(), selected: None, label: label.into() }
    }

    /// Adds `start..end` in time order and selects it; its index.
    pub fn add(&mut self, start: f64, end: f64) -> usize {
        let (start, end) = (start.min(end), start.max(end));
        let i = self.intervals.partition_point(|iv| iv.start <= start);
        self.intervals.insert(i, Interval { start, end, label: self.label.clone() });
        self.selected = Some(i);
        i
    }

    /// Removes the selected interval; whether there was one.
    pub fn remove_selected(&mut self) -> bool {
        match self.selected.take() {
            Some(i) if i < self.intervals.len() => {
                self.intervals.remove(i);
                true
            }
            _ => false,
        }
    }

    /// The interval and part at time `t`, within `tol` seconds of an edge (edges first).
    pub fn hit(&self, t: f64, tol: f64) -> Option<(usize, Edge)> {
        let edge = self.intervals.iter().enumerate().find_map(|(i, iv)| {
            if (t - iv.start).abs() <= tol {
                Some((i, Edge::Start))
            } else if (t - iv.end).abs() <= tol {
                Some((i, Edge::End))
            } else {
                None
            }
        });
        edge.or_else(|| self.intervals.iter().position(|iv| t >= iv.start && t <= iv.end).map(|i| (i, Edge::Body)))
    }

    /// Moves `edge` of interval `i` to `t` (the body by `t` seconds), keeping start ≤ end and
    /// the track in time order; the interval's index after.
    pub fn drag(&mut self, i: usize, edge: Edge, t: f64) -> usize {
        let Some(iv) = self.intervals.get_mut(i) else { return i };
        match edge {
            Edge::Start => iv.start = t.min(iv.end),
            Edge::End => iv.end = t.max(iv.start),
            Edge::Body => {
                iv.start += t;
                iv.end += t;
            }
        }
        let moved = self.intervals.remove(i);
        let j = self.intervals.partition_point(|x| x.start <= moved.start);
        self.intervals.insert(j, moved);
        if self.selected == Some(i) {
            self.selected = Some(j);
        }
        j
    }

    /// The intervals overlapping `a..b`, with their indices.
    pub fn within(&self, a: f64, b: f64) -> impl Iterator<Item = (usize, &Interval)> {
        self.intervals.iter().enumerate().filter(move |(_, iv)| iv.end >= a && iv.start <= b)
    }
}
