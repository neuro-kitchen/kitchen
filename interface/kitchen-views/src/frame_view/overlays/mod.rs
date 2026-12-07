//! What is drawn over frames: keypoints with their skeleton, ROIs, masks. Each layer becomes a
//! [`crate::video_view::Overlay`] painting in the frame's pixels; instances keep the colours
//! they have in every chart, selected ones drawn thicker and the rest faded.

pub mod keypoints;
pub mod masks;
pub mod rois;

use std::collections::BTreeSet;
use std::sync::Arc;

use gpui_kit::Hsla;
use kitchen_plot::{Palette, Pixel};
use kitchen_scene::InstanceKey;

use crate::video_view::Overlay;
pub use keypoints::{Keypoint, KeypointTrack};
pub use masks::MaskTrack;
pub use rois::Roi;

/// A layer of things over the frames.
#[derive(Clone)]
pub enum OverlayLayer {
    Keypoints(Arc<KeypointTrack>),
    Rois(Arc<Vec<Roi>>),
    Masks(Arc<MaskTrack>),
}

/// How an instance is drawn: its colour, and whether it is emphasised (selected) or faded
/// (another one is).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    pub color: Hsla,
    pub strong: bool,
    pub faded: bool,
}

/// The look of instance `k` with `selected` (none selected: all plain).
pub fn look(k: InstanceKey, selected: &BTreeSet<InstanceKey>, palette: &Palette) -> Look {
    let on = selected.contains(&k);
    let mut color = hsla(palette.instance(k.0));
    let faded = !selected.is_empty() && !on;
    if faded {
        color.a = 0.35;
    }
    Look { color, strong: on, faded }
}

/// A plot pixel as a GPUI colour.
pub fn hsla(p: Pixel) -> Hsla {
    gpui_kit::rgb(((p.r as u32) << 16) | ((p.g as u32) << 8) | p.b as u32).into()
}

/// `layer` as an overlay for this selection.
pub fn overlay(layer: &OverlayLayer, selected: &BTreeSet<InstanceKey>, palette: Palette) -> Overlay {
    match layer {
        OverlayLayer::Keypoints(k) => keypoints::overlay(k.clone(), selected.clone(), palette),
        OverlayLayer::Rois(r) => rois::overlay(r.clone(), selected.clone(), palette),
        OverlayLayer::Masks(m) => masks::overlay(m.clone(), selected.clone(), palette),
    }
}
