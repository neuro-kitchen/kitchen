//! Keypoints (DeepLabCut, SLEAP) per frame: a dot per body part, the skeleton between them;
//! points below the likelihood threshold are not drawn.

use std::collections::BTreeSet;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::{Bounds, point, px, size};
use kitchen_plot::Palette;
use kitchen_scene::InstanceKey;

use super::look;
use crate::video_view::Overlay;

/// One body part in one frame, in the frame's pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Keypoint {
    /// The body part (or the animal, for multi-animal tracking).
    pub instance: InstanceKey,
    pub x: f32,
    pub y: f32,
    pub likelihood: f32,
}

/// Keypoints by frame index, the skeleton's edges, the threshold.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct KeypointTrack {
    pub frames: Vec<Vec<Keypoint>>,
    pub skeleton: Vec<(InstanceKey, InstanceKey)>,
    pub min_likelihood: f32,
}

impl KeypointTrack {
    /// The points of frame `index` shown (above the threshold).
    pub fn shown(&self, index: usize) -> impl Iterator<Item = &Keypoint> {
        self.frames
            .get(index)
            .into_iter()
            .flatten()
            .filter(|k| k.likelihood >= self.min_likelihood && k.x.is_finite() && k.y.is_finite())
    }
}

pub fn overlay(track: Arc<KeypointTrack>, selected: BTreeSet<InstanceKey>, palette: Palette) -> Overlay {
    Rc::new(move |window, frame| {
        let points: Vec<&Keypoint> = track.shown(frame.index).collect();
        let find = |k: InstanceKey| points.iter().find(|p| p.instance == k);
        for &(a, b) in &track.skeleton {
            let (Some(pa), Some(pb)) = (find(a), find(b)) else { continue };
            let mut path = gpui_kit::PathBuilder::stroke(px(1.5));
            path.move_to(frame.at(pa.x, pa.y));
            path.line_to(frame.at(pb.x, pb.y));
            if let Ok(p) = path.build() {
                window.paint_path(p, look(a, &selected, &palette).color.opacity(0.7));
            }
        }
        for k in &points {
            let l = look(k.instance, &selected, &palette);
            let r = if l.strong { 5.0 } else { 3.5 };
            let c = frame.at(k.x, k.y);
            let bounds = Bounds { origin: point(c.x - px(r), c.y - px(r)), size: size(px(2.0 * r), px(2.0 * r)) };
            window.paint_quad(gpui_kit::fill(bounds, l.color).corner_radii(gpui_kit::Corners::all(px(r))));
        }
    })
}
