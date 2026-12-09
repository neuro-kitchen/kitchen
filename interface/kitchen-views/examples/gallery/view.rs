//! The gallery's window: the frame view and the path chart side by side, the time panel under.

use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::{
    AppContext as _, Context, Entity, InteractiveElement as _, IntoElement, ParentElement as _, Render,
    StatefulInteractiveElement as _, Styled as _, Window, div, px,
};
use kitchen_plot::{ChartGrid, Ink};
use kitchen_scene::EntityId;
use kitchen_time::{Alignment, FrameTimes, TimeBinding, TimeMode};
use kitchen_ui::theme::color;
use kitchen_views::frame_view::{ImageStack, OverlayLayer};
use kitchen_views::time_panel::{Lane, RasterLane, SpectrogramLane, TraceLane, TraceMode};
use kitchen_views::{Clock, FrameView, PlotView, SelectionModel, TimePanel, VideoView};

use crate::data;

pub struct Gallery {
    clock: Entity<Clock>,
    frame: Entity<FrameView>,
    plot: Entity<PlotView>,
    panel: Entity<TimePanel>,
}

impl Gallery {
    pub fn new(_: &mut Window, cx: &mut Context<Self>) -> Self {
        let clock = cx.new(|_| Clock::new());
        let selection = cx.new(|_| SelectionModel::new());
        let (sorting, body) = (EntityId::new(), EntityId::new());

        let frames = FrameTimes::constant((data::FPS * data::SECONDS) as usize, data::FPS, 0.0);
        let stack = ImageStack::new(Box::new(data::Blob), frames, (0.0, 1.0), "arena");
        let video = cx.new(|cx| VideoView::new(Box::new(stack), clock.clone(), Alignment::identity(), cx));
        let sel = selection.clone();
        let frame = cx.new(|cx| {
            let mut f = FrameView::new(video, sel, Some(body), cx);
            f.add_layer(OverlayLayer::Keypoints(Arc::new(data::keypoints())), cx);
            f
        });

        // The path up to the clock: a chart that grows as the clock runs
        let times: Vec<f64> = (0..(data::FPS * data::SECONDS) as usize).map(|i| i as f64 / data::FPS).collect();
        let path: Vec<(f32, f32)> = times.iter().map(|&t| data::position(t)).collect();
        let binding = TimeBinding::on_reference(TimeMode::Accumulate);
        let b2 = binding.clone();
        let build = Rc::new(move |clock: &kitchen_time::ClockState, _: &kitchen_scene::Selection| {
            let shown = kitchen_plot::time::visible_rows(&times, &b2, clock);
            kitchen_plot::charts::spatial2d::trajectory(&path, shown, Ink::Series(0), "px").map(ChartGrid::one)
        });
        let plot = cx.new(|cx| PlotView::new(build, binding, None, clock.clone(), selection.clone(), cx));

        let units = data::units();
        let traces = Arc::new(data::traces(&units));
        let (c, s) = (clock.clone(), selection.clone());
        let panel = cx.new(|cx| {
            let mut p = TimePanel::new(c, s, cx);
            p.add_lane("Traces", Lane::Trace(TraceLane::new(traces.clone())), cx);
            let mut heat = TraceLane::new(traces);
            heat.mode = TraceMode::Heatmap;
            p.add_lane("All channels", Lane::Trace(heat), cx);
            p.add_lane("Units", Lane::Raster(RasterLane::new(units, Some(sorting))), cx);
            p.add_lane("Spectrogram", Lane::Spectrogram(SpectrogramLane::new(Arc::new(data::Chirp))), cx);
            p.add_lane("Bouts", Lane::Events(data::bouts()), cx);
            p
        });
        Self { clock, frame, plot, panel }
    }
}

impl Render for Gallery {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let play = div()
            .id("play")
            .px_3()
            .py_1()
            .rounded_md()
            .bg(color::control())
            .cursor_pointer()
            .text_sm()
            .child(if self.clock.read(cx).is_playing() { "Pause" } else { "Play" })
            .on_click(cx.listener(|this, _, _, cx| this.clock.update(cx, |c, cx| c.toggle_play(cx))));
        let at = format!("{:.3} s", self.clock.read(cx).position());
        v_flex()
            .size_full()
            .bg(color::panel())
            .text_color(color::text())
            .child(
                h_flex()
                    .h(px(40.))
                    .px_3()
                    .gap_3()
                    .items_center()
                    .child(play)
                    .child(div().text_sm().text_color(color::text_muted()).child(at)),
            )
            .child(
                h_flex()
                    .h(px(360.))
                    .flex_none()
                    .gap_1()
                    .child(div().flex_1().h_full().child(self.frame.clone()))
                    .child(div().flex_1().h_full().child(self.plot.clone())),
            )
            .child(div().flex_1().min_h_0().child(self.panel.clone()))
    }
}
