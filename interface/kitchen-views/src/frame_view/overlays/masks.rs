//! Label masks (segmentations: 0 is background, each other value an instance), drawn as the
//! outlines of each label: pixel edges between different labels, merged into runs. A mask per
//! frame or one for all; outlines are worked out once per mask.

use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap};
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::px;
use kitchen_plot::Palette;
use kitchen_scene::InstanceKey;

use super::look;
use crate::video_view::Overlay;

/// Masks of `width × height` labels, row by row: one per frame, or one (`frames.len() == 1`)
/// for every frame.
#[derive(Debug, Clone, PartialEq)]
pub struct MaskTrack {
    pub width: usize,
    pub height: usize,
    pub frames: Vec<Arc<Vec<u32>>>,
}

impl MaskTrack {
    /// The mask shown at frame `index`.
    pub fn mask(&self, index: usize) -> Option<&Arc<Vec<u32>>> {
        if self.frames.len() == 1 { self.frames.first() } else { self.frames.get(index) }
    }
}

/// The labels' outlines as segments (pixel corners): every edge between two different labels,
/// once, under the label above or left of it (or the other when that is background); runs of
/// edges merged.
pub fn outlines(labels: &[u32], width: usize, height: usize) -> Vec<(u32, Vec<[(f32, f32); 2]>)> {
    let at = |x: usize, y: usize| labels[y * width + x];
    let mut by: HashMap<u32, Vec<[(f32, f32); 2]>> = HashMap::new();
    // Horizontal edges: between row y-1 and y, over x
    for y in 0..=height {
        let mut run: Option<(u32, usize)> = None;
        for x in 0..=width {
            let edge = (x < width).then(|| {
                let (up, down) = (if y > 0 { at(x, y - 1) } else { 0 }, if y < height { at(x, y) } else { 0 });
                (up != down).then_some((up, down))
            });
            let label = edge.flatten().map(|(u, d)| if u != 0 { u } else { d });
            match (run, label) {
                (Some((l, _)), Some(m)) if l == m => {}
                (r, next) => {
                    if let Some((l, x0)) = r {
                        by.entry(l).or_default().push([(x0 as f32, y as f32), (x as f32, y as f32)]);
                    }
                    run = next.map(|m| (m, x));
                }
            }
        }
    }
    // Vertical edges: between column x-1 and x, over y
    for x in 0..=width {
        let mut run: Option<(u32, usize)> = None;
        for y in 0..=height {
            let edge = (y < height).then(|| {
                let (left, right) = (if x > 0 { at(x - 1, y) } else { 0 }, if x < width { at(x, y) } else { 0 });
                (left != right).then_some((left, right))
            });
            let label = edge.flatten().map(|(l, r)| if l != 0 { l } else { r });
            match (run, label) {
                (Some((l, _)), Some(m)) if l == m => {}
                (r, next) => {
                    if let Some((l, y0)) = r {
                        by.entry(l).or_default().push([(x as f32, y0 as f32), (x as f32, y as f32)]);
                    }
                    run = next.map(|m| (m, y));
                }
            }
        }
    }
    let mut out: Vec<_> = by.into_iter().filter(|(l, _)| *l != 0).collect();
    out.sort_by_key(|(l, _)| *l);
    out
}

pub fn overlay(track: Arc<MaskTrack>, selected: BTreeSet<InstanceKey>, palette: Palette) -> Overlay {
    // Outlines by mask (by its address: a mask shared by every frame is outlined once)
    let cache: RefCell<HashMap<usize, Rc<Vec<(u32, Vec<[(f32, f32); 2]>)>>>> = RefCell::new(HashMap::new());
    Rc::new(move |window, frame| {
        let Some(mask) = track.mask(frame.index) else { return };
        if mask.len() < track.width * track.height {
            return;
        }
        let key = Arc::as_ptr(mask) as usize;
        let lines =
            cache.borrow_mut().entry(key).or_insert_with(|| Rc::new(outlines(mask, track.width, track.height))).clone();
        for (label, segments) in lines.iter() {
            let l = look(InstanceKey(*label as u64), &selected, &palette);
            let mut path = gpui_kit::PathBuilder::stroke(px(if l.strong { 2.0 } else { 1.0 }));
            for [a, b] in segments {
                path.move_to(frame.at(a.0, a.1));
                path.line_to(frame.at(b.0, b.1));
            }
            if let Ok(p) = path.build() {
                window.paint_path(p, l.color);
            }
        }
    })
}
