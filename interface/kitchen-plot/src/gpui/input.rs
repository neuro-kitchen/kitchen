//! The pointer on the plot: wheel zoom, drag pan, lasso, click, double-click.

use gpui_kit::{Context, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point, ScrollEvent, Window, px};

use super::view::{ChartEvent, ChartView, Tool};
use crate::interact::{Lasso, nearest};
use crate::scale::{ZOOM_PER_PX, pan, zoom_view};

/// A press let go within this fraction of the plot is a click.
const CLICK: f32 = 0.01;
/// How near a click must be to a point (fraction of the plot).
const PICK: f32 = 0.02;

impl ChartView {
    /// Fractions (0–1) of the plot under `p` (y from the top).
    pub(super) fn frac(&self, p: Point<Pixels>) -> (f32, f32) {
        let b = self.plot.get();
        (
            (f32::from(p.x - b.origin.x) / f32::from(b.size.width).max(1.0)).clamp(0.0, 1.0),
            (f32::from(p.y - b.origin.y) / f32::from(b.size.height).max(1.0)).clamp(0.0, 1.0),
        )
    }

    pub(super) fn on_scroll(&mut self, e: &ScrollEvent, _: &mut Window, cx: &mut Context<Self>) {
        let d = f32::from(e.delta.pixel_delta(px(20.)).y);
        let next = zoom_view(
            self.range(),
            (d * ZOOM_PER_PX).exp(),
            self.frac(e.position),
            !e.modifiers.alt,
            !e.modifiers.shift,
        );
        self.set_view(Some(next), cx);
        cx.stop_propagation();
    }

    pub(super) fn on_down(&mut self, e: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        if e.click_count == 2 {
            self.set_view(None, cx);
            return;
        }
        let f = self.frac(e.position);
        if self.tool == Tool::Lasso && !e.modifiers.shift {
            self.lasso = Some(Lasso::start(f));
        } else {
            self.press = Some((f, self.range()));
        }
        cx.notify();
    }

    pub(super) fn on_move(&mut self, e: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        if e.pressed_button != Some(gpui_kit::MouseButton::Left) {
            self.press = None;
            return;
        }
        let f = self.frac(e.position);
        if let Some(l) = self.lasso.as_mut().filter(|_| self.press.is_none()) {
            l.extend(f);
        } else if let Some((start, r0)) = self.press {
            self.view = Some(pan(r0, start, f));
        }
        cx.notify();
    }

    pub(super) fn on_up(&mut self, e: &MouseUpEvent, _: &mut Window, cx: &mut Context<Self>) {
        let f = self.frac(e.position);
        if let Some((start, r)) = self.press.take() {
            if (f.0 - start.0).hypot(f.1 - start.1) < CLICK {
                let (sx, sy) = (r.x.1 - r.x.0, r.y.1 - r.y.0);
                let at = r.at(f);
                let hit = self.index.as_ref().and_then(|i| nearest(i, at, sx * PICK, sy * PICK));
                cx.emit(ChartEvent::Picked { hit, at, add: e.modifiers.shift || e.modifiers.control });
            } else {
                cx.emit(ChartEvent::Viewed(self.range()));
            }
        }
        if let Some(l) = &self.lasso {
            if l.is_closed() {
                let polygon = l.polygon(&self.range());
                let hits = self.index.as_ref().map(|i| i.in_polygon(&polygon)).unwrap_or_default();
                cx.emit(ChartEvent::Lasso { hits, polygon });
            } else {
                self.lasso = None;
            }
        }
        cx.notify();
    }
}
