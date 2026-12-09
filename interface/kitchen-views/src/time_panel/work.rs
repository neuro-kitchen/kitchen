//! Drawing the lanes in the background: a lane is drawn again only when its data, the window,
//! its size, the theme or the selection changed; a newer frame cancels the older one.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use gpui_kit::{AppContext as _, Context};
use kitchen_plot::Palette;
use kitchen_time::TimeRange;

use super::TimePanel;
use super::lane::LaneRequest;

/// What a lane's image was drawn for: generation, window, size, dark, selection.
pub(crate) type DrawKey = (u64, [u64; 2], u32, u32, bool, u64);

/// Physical px per logical px the lanes are drawn at.
const SCALE: f32 = 1.5;
/// How soon a lane drawn before its data was complete (a pyramid building) is drawn again.
const AGAIN: Duration = Duration::from_millis(250);

impl TimePanel {
    pub(super) fn request_draws(&mut self, palette: Palette, range: TimeRange, cx: &mut Context<Self>) {
        let selection = Arc::new(self.selection.read(cx).get().clone());
        let generation = self.selection_generation;
        for i in 0..self.lanes.len() {
            let lane = &mut self.lanes[i];
            let size = lane.bounds.get().size;
            let (w, h) = ((f32::from(size.width) * SCALE) as u32, (f32::from(size.height) * SCALE) as u32);
            if w < 4 || h < 4 {
                continue;
            }
            let key = (lane.generation, [range.start.to_bits(), range.end.to_bits()], w, h, palette.dark, generation);
            if lane.drawn == Some(key) {
                continue;
            }
            lane.drawn = Some(key);
            lane.cancel.store(true, Ordering::Relaxed);
            let cancel = Arc::new(AtomicBool::new(false));
            lane.cancel = cancel.clone();
            let job = lane.lane.job(range);
            let req = LaneRequest {
                range,
                width: w,
                height: h,
                scale: SCALE,
                palette,
                selection: selection.clone(),
                scale_hint: lane.scale_hint,
            };
            let work = cx.background_spawn(async move {
                let out = job.draw(&req, &cancel)?;
                Some((kitchen_plot::gpui::to_image(out.frame), out.scale, out.complete))
            });
            lane.task = Some(cx.spawn(async move |this, cx| {
                let Some((image, scale, complete)) = work.await else { return };
                let _ = this.update(cx, |p, cx| {
                    if let Some(l) = p.lanes.get_mut(i) {
                        l.image = image;
                        l.scale_hint = scale;
                    }
                    cx.notify();
                });
                if !complete {
                    cx.background_executor().timer(AGAIN).await;
                    let _ = this.update(cx, |p, cx| {
                        if let Some(l) = p.lanes.get_mut(i) {
                            l.drawn = None;
                        }
                        cx.notify();
                    });
                }
            }));
        }
    }
}
