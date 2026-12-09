//! The pointer and keys on the lanes.

use gpui_kit::{
    Context, KeyDownEvent, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point, ScrollEvent, Window, px,
};
use kitchen_scene::Selected;

use super::events::Edge;
use super::{Lane, TimePanel, TimePanelEvent};

/// Zoom per pixel of wheel movement.
const ZOOM_PER_PX: f64 = 0.003;
/// A press let go within this many px is a click.
const CLICK_PX: f32 = 3.0;
/// How near an interval's edge (px) a press takes the edge.
const EDGE_PX: f64 = 5.0;

/// A drag in progress.
pub(crate) enum Drag {
    /// Moving the window: where it began (px) and the window then; whether it moved.
    Pan { lane: usize, x: f32, y_frac: f32, visible: (f64, f64), moved: bool, add: bool },
    /// Moving an interval's edge or body; the time last applied.
    Edge { lane: usize, index: usize, edge: Edge, last: f64 },
}

impl TimePanel {
    /// Lane `i`'s pointer position: x in px from its left, y as a fraction, the time there.
    fn locate(&self, i: usize, p: Point<Pixels>, cx: &gpui_kit::App) -> Option<(f32, f32, f64)> {
        let b = self.lanes.get(i)?.bounds.get();
        let (w, h) = (f32::from(b.size.width).max(1.0), f32::from(b.size.height).max(1.0));
        let (x, y) = (f32::from(p.x - b.origin.x), f32::from(p.y - b.origin.y));
        let r = self.visible(cx);
        Some((x, (y / h).clamp(0.0, 1.0), r.start + (x / w).clamp(0.0, 1.0) as f64 * (r.end - r.start)))
    }

    fn seconds_per_px(&self, i: usize, cx: &gpui_kit::App) -> f64 {
        let w = self.lanes.get(i).map_or(1.0, |l| f32::from(l.bounds.get().size.width).max(1.0));
        let r = self.visible(cx);
        (r.end - r.start) / w as f64
    }

    pub(super) fn on_scroll(&mut self, i: usize, e: &ScrollEvent, cx: &mut Context<Self>) {
        let Some((_, _, t)) = self.locate(i, e.position, cx) else { return };
        let d = f32::from(e.delta.pixel_delta(px(20.)).y) as f64;
        if e.modifiers.shift {
            let dt = d * self.seconds_per_px(i, cx);
            self.clock.update(cx, |c, cx| c.pan_visible(dt, cx));
        } else {
            self.clock.update(cx, |c, cx| c.zoom_visible((d * ZOOM_PER_PX).exp(), t, cx));
        }
        cx.stop_propagation();
    }

    pub(super) fn on_down(&mut self, i: usize, e: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        let Some((x, fy, t)) = self.locate(i, e.position, cx) else { return };
        let tol = EDGE_PX * self.seconds_per_px(i, cx);
        let span = self.visible(cx);
        if let Some(Lane::Events(track)) = self.lanes.get_mut(i).map(|l| &mut l.lane) {
            if e.click_count == 2 {
                let half = 0.01 * (span.end - span.start);
                track.add(t - half, t + half);
                self.lanes[i].generation += 1;
                cx.emit(TimePanelEvent::EventsEdited { lane: i });
                cx.notify();
                return;
            }
            if let Some((index, edge)) = track.hit(t, tol) {
                track.selected = Some(index);
                self.lanes[i].generation += 1;
                self.drag = Some(Drag::Edge { lane: i, index, edge, last: t });
                cx.notify();
                return;
            }
            if track.selected.take().is_some() {
                self.lanes[i].generation += 1;
            }
        }
        let visible = (span.start, span.end);
        let add = e.modifiers.shift || e.modifiers.control;
        self.drag = Some(Drag::Pan { lane: i, x, y_frac: fy, visible, moved: false, add });
    }

    pub(super) fn on_move(&mut self, i: usize, e: &MouseMoveEvent, cx: &mut Context<Self>) {
        if e.pressed_button != Some(gpui_kit::MouseButton::Left) {
            self.drag = None;
            return;
        }
        let Some((x, _, t)) = self.locate(i, e.position, cx) else { return };
        match &mut self.drag {
            Some(Drag::Pan { x: x0, visible, moved, .. }) => {
                if (x - *x0).abs() >= CLICK_PX {
                    *moved = true;
                }
                if *moved {
                    let w = self.lanes[i].bounds.get().size.width;
                    let dt = -((x - *x0) / f32::from(w).max(1.0)) as f64 * (visible.1 - visible.0);
                    let (a, b) = (visible.0 + dt, visible.1 + dt);
                    self.clock.update(cx, |c, cx| c.set_visible(a, b, cx));
                }
            }
            Some(Drag::Edge { lane, index, edge, last }) => {
                let (lane, edge) = (*lane, *edge);
                let to = if edge == Edge::Body { t - *last } else { t };
                *last = t;
                if let Some(Lane::Events(track)) = self.lanes.get_mut(lane).map(|l| &mut l.lane) {
                    *index = track.drag(*index, edge, to);
                    self.lanes[lane].generation += 1;
                    cx.notify();
                }
            }
            None => {}
        }
    }

    pub(super) fn on_up(&mut self, i: usize, e: &MouseUpEvent, cx: &mut Context<Self>) {
        let Some((_, _, t)) = self.locate(i, e.position, cx) else { return };
        match self.drag.take() {
            Some(Drag::Pan { lane, y_frac, moved: false, add, .. }) => {
                self.clock.update(cx, |c, cx| c.seek(t, cx));
                if let Some(Lane::Raster(r)) = self.lanes.get(lane).map(|l| &l.lane)
                    && let (Some(entity), Some(row)) = (r.entity, r.row_at(y_frac))
                    && let Some(k) = row.instance
                {
                    let item = Selected { entity, instance: Some(k) };
                    self.selection.update(cx, |s, cx| if add { s.toggle(item, cx) } else { s.set(item, cx) });
                }
            }
            Some(Drag::Edge { lane, .. }) => cx.emit(TimePanelEvent::EventsEdited { lane }),
            _ => {}
        }
    }

    pub(super) fn on_key(&mut self, e: &KeyDownEvent, cx: &mut Context<Self>) {
        if !matches!(e.keystroke.key.as_str(), "delete" | "backspace") {
            return;
        }
        for i in 0..self.lanes.len() {
            if let Lane::Events(track) = &mut self.lanes[i].lane
                && track.remove_selected()
            {
                self.lanes[i].generation += 1;
                cx.emit(TimePanelEvent::EventsEdited { lane: i });
                cx.notify();
            }
        }
    }
}
