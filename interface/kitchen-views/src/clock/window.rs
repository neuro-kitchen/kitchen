//! The visible window: the span of time the time panel shows, zoomed and moved by the user,
//! paged along by playback so the cursor stays in it.

use gpui_kit::Context;

use super::{Clock, ClockEvent};

/// Narrowest window (s): a few samples of a 30 kHz recording.
const MIN_SPAN: f64 = 1e-4;

impl Clock {
    /// The span shown, when a view has set one.
    pub fn visible(&self) -> Option<(f64, f64)> {
        self.visible
    }

    /// Shows `start..end` (kept to at least [`MIN_SPAN`], and inside the range when it fits).
    pub fn set_visible(&mut self, start: f64, end: f64, cx: &mut Context<Self>) {
        let (mut a, mut b) = (start.min(end), start.max(end));
        if !(a.is_finite() && b.is_finite()) {
            return;
        }
        if b - a < MIN_SPAN {
            let mid = 0.5 * (a + b);
            (a, b) = (mid - MIN_SPAN / 2.0, mid + MIN_SPAN / 2.0);
        }
        if let Some((lo, hi)) = self.range
            && b - a <= hi - lo
        {
            let shift = (lo - a).max(0.0) - (b - hi).max(0.0);
            (a, b) = (a + shift, b + shift);
        }
        if self.visible != Some((a, b)) {
            self.visible = Some((a, b));
            cx.emit(ClockEvent::Visible(a, b));
            cx.notify();
        }
    }

    /// Zooms the window by `factor` (< 1: closer) around `at` (a time in it).
    pub fn zoom_visible(&mut self, factor: f64, at: f64, cx: &mut Context<Self>) {
        let Some((a, b)) = self.visible else { return };
        let f = ((at - a) / (b - a).max(MIN_SPAN)).clamp(0.0, 1.0);
        let span = (b - a) * factor;
        let start = at - span * f;
        self.set_visible(start, start + span, cx);
    }

    /// Moves the window by `dt` seconds.
    pub fn pan_visible(&mut self, dt: f64, cx: &mut Context<Self>) {
        if let Some((a, b)) = self.visible {
            self.set_visible(a + dt, b + dt, cx);
        }
    }

    /// After the cursor moved: a window it left pages so the cursor is back in it (at the
    /// window's start when it ran off the end, as a page turn).
    pub(super) fn keep_in_view(&mut self, cx: &mut Context<Self>) {
        let Some((a, b)) = self.visible else { return };
        let t = self.position;
        if t < a || t > b {
            let span = b - a;
            let start = if t > b && t - b < span { b } else { t - 0.1 * span };
            self.set_visible(start, start + span, cx);
        }
    }
}
