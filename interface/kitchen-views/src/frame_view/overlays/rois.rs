//! Regions of interest (cells of a calcium movie, arena zones): outlines in their instance's
//! colour, the selected thicker.

use std::collections::BTreeSet;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::px;
use kitchen_plot::Palette;
use kitchen_scene::InstanceKey;

use super::look;
use crate::video_view::Overlay;

/// A region: its instance and outline in the frame's pixels.
#[derive(Debug, Clone, PartialEq)]
pub struct Roi {
    pub instance: InstanceKey,
    pub outline: Vec<(f32, f32)>,
}

pub fn overlay(rois: Arc<Vec<Roi>>, selected: BTreeSet<InstanceKey>, palette: Palette) -> Overlay {
    Rc::new(move |window, frame| {
        for roi in rois.iter().filter(|r| r.outline.len() >= 2) {
            let l = look(roi.instance, &selected, &palette);
            let mut path = gpui_kit::PathBuilder::stroke(px(if l.strong { 2.5 } else { 1.2 }));
            path.move_to(frame.at(roi.outline[0].0, roi.outline[0].1));
            for &(x, y) in &roi.outline[1..] {
                path.line_to(frame.at(x, y));
            }
            path.line_to(frame.at(roi.outline[0].0, roi.outline[0].1));
            if let Ok(p) = path.build() {
                window.paint_path(p, l.color);
            }
        }
    })
}
