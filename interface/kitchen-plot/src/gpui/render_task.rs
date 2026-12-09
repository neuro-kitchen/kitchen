//! Drawing in the background: only when the chart, the range, the size or the theme changed,
//! and only the latest asked for (a newer request replaces the task, which drops the older).

use super::element::to_image;
use super::view::{ChartView, DrawKey};
use crate::Palette;
use gpui_kit::{AppContext as _, Context};
use std::sync::{Arc, OnceLock};
// std::time::Instant panics in a browser page ("time not implemented on this platform")
use web_time::Instant;

/// Physical px per logical px the image is drawn at (sharp on HiDPI, cheap on the rest).
const SCALE: f32 = 1.5;

impl ChartView {
    pub(super) fn request_draw(&mut self, palette: Palette, cx: &mut Context<Self>) {
        let b = self.plot.get().size;
        let (w, h) = ((f32::from(b.width) * SCALE) as u32, (f32::from(b.height) * SCALE) as u32);
        if w < 8 || h < 8 || self.grid.is_empty() {
            // Not laid out yet: the plot's first layout asks again
            return;
        }
        let r = self.range();
        let key: DrawKey = (Arc::as_ptr(&self.grid) as usize, r.bits(), w, h, palette.dark);
        if self.drawn == Some(key) {
            return;
        }
        self.drawn = Some(key);
        let grid = self.grid.clone();
        let asked = Instant::now();
        let work = cx.background_spawn(async move {
            let t = Instant::now();
            let image = to_image(crate::draw(&grid, &r, w, h, &palette, SCALE));
            (image, t.elapsed())
        });
        self._draw = Some(cx.spawn(async move |this, cx| {
            let (image, drawn) = work.await;
            if timing() {
                eprintln!(
                    "kitchen-plot: {w}x{h} drawn in {:.1} ms, shown {:.1} ms after asked",
                    drawn.as_secs_f64() * 1e3,
                    asked.elapsed().as_secs_f64() * 1e3
                );
            }
            let _ = this.update(cx, |v, cx| {
                v.image = image;
                cx.notify();
            });
        }));
    }
}

/// `KITCHEN_PLOT_TIMING=1` prints each draw's time to stderr (frame-time measurements in the apps).
fn timing() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("KITCHEN_PLOT_TIMING").is_some_and(|v| v != "0"))
}
