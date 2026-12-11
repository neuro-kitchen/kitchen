//! A live video in a view (feature `h264`): the newest frame of a [`LiveVideo`] as it is
//! decoded, or, when not following, the frame at a moment of the look-back ring. Frames are made
//! ready to draw off the UI thread; the status line says the size, the rate decoded, what was
//! dropped and the decoder's latency (or that it waits for a keyframe).

use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::{
    Context, IntoElement, ObjectFit, ParentElement as _, Render, RenderImage, SharedString, Styled as _,
    StyledImage as _, Task, Window, div, img, px,
};
use kitchen_ui::theme::{self, color};

use super::images::render_image;
use crate::video::Frame;
use crate::video::live::{LiveStats, LiveVideo};

/// How often the view looks for a new frame (a 240 Hz display's frame).
const TICK: Duration = Duration::from_millis(4);

/// What is drawn: its frame number and time, size, and image.
type Shown = (usize, f64, (u32, u32), Arc<RenderImage>);

/// A live video in a view.
pub struct LiveVideoView {
    video: LiveVideo,
    /// The stream's name, for the status line.
    name: SharedString,
    /// Following the newest frame; else showing the frame at [`LiveVideoView::show_time`]'s time.
    follow: bool,
    /// The time shown when not following.
    at: Option<f64>,
    shown: Option<Shown>,
    /// The generation last drawn, and whether an image is being made.
    drawn: u64,
    busy: bool,
    /// Frames decoded a second, measured over the last second.
    rate: Option<f64>,
    rate_from: (Instant, u64),
    _ticker: Task<()>,
}

impl LiveVideoView {
    /// `video` in a view named `name`, following its newest frame.
    pub fn new(video: LiveVideo, name: impl Into<SharedString>, cx: &mut Context<Self>) -> Self {
        let ticker = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(TICK).await;
                if this.update(cx, |v, cx| v.tick(cx)).is_err() {
                    break;
                }
            }
        });
        Self {
            video,
            name: name.into(),
            follow: true,
            at: None,
            shown: None,
            drawn: 0,
            busy: false,
            rate: None,
            rate_from: (Instant::now(), 0),
            _ticker: ticker,
        }
    }

    /// The stream shown.
    pub fn video(&self) -> &LiveVideo {
        &self.video
    }

    /// Following the newest frame.
    pub fn following(&self) -> bool {
        self.follow
    }

    /// Follows the newest frame (`true`), or holds the one shown (`false`).
    pub fn set_follow(&mut self, follow: bool, cx: &mut Context<Self>) {
        self.follow = follow;
        if !follow {
            self.at = self.shown.as_ref().map(|s| s.1);
        }
        self.drawn = 0;
        cx.notify();
    }

    /// Stops following and shows the frame at `time` (on the source's clock) from the ring.
    pub fn show_time(&mut self, time: f64, cx: &mut Context<Self>) {
        self.follow = false;
        self.at = Some(time);
        self.drawn = 0;
        cx.notify();
    }

    /// The frame number and time drawn.
    pub fn shown(&self) -> Option<(usize, f64)> {
        self.shown.as_ref().map(|s| (s.0, s.1))
    }

    fn tick(&mut self, cx: &mut Context<Self>) {
        let stats = self.video.stats();
        let (since, from) = self.rate_from;
        if since.elapsed() >= Duration::from_secs(1) {
            self.rate = Some((stats.decoded - from) as f64 / since.elapsed().as_secs_f64());
            self.rate_from = (Instant::now(), stats.decoded);
            cx.notify();
        }
        let generation = self.video.generation();
        if self.busy || generation == self.drawn {
            return;
        }
        let frame = match (self.follow, self.at) {
            (true, _) | (false, None) => self.video.latest(),
            (false, Some(t)) => self.video.at(t),
        };
        let Some(frame) = frame else { return };
        if self.shown.as_ref().is_some_and(|s| s.0 == frame.index) {
            self.drawn = generation;
            return;
        }
        self.busy = true;
        let ready = cx.background_executor().spawn(async move { draw(frame) });
        cx.spawn(async move |this, cx| {
            let ready = ready.await;
            let _ = this.update(cx, |v, cx| {
                v.busy = false;
                v.drawn = generation;
                if let Some(shown) = ready {
                    v.shown = Some(shown);
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn status(&self) -> String {
        let s: LiveStats = self.video.stats();
        let mut parts = vec![self.name.to_string()];
        if let Some((_, _, (w, h), _)) = &self.shown {
            parts.push(format!("{w}×{h}"));
        }
        if let Some(r) = self.rate {
            parts.push(format!("{r:.0} fps"));
        }
        if s.dropped > 0 {
            parts.push(format!("{} dropped", s.dropped));
        }
        if let Some(l) = s.decode_latency {
            parts.push(format!("decode {:.1} ms", l * 1e3));
        }
        if !self.follow
            && let Some((_, t, ..)) = &self.shown
        {
            parts.push(format!("held at {t:.3} s"));
        }
        if s.waiting {
            parts.push("waiting for a keyframe".into());
        }
        parts.join(" · ")
    }
}

/// `frame` ready to draw, with what the view keeps of it.
fn draw(frame: Frame) -> Option<Shown> {
    let image = render_image(&frame, &super::display::VideoDisplay::default()).ok()?;
    Some((frame.index, frame.time, (frame.width, frame.height), image))
}

impl Render for LiveVideoView {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let picture = match &self.shown {
            Some((.., image)) => div().size_full().child(img(image.clone()).size_full().object_fit(ObjectFit::Contain)),
            None => div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .text_sm()
                .text_color(color::text_muted())
                .child("Waiting for the first keyframe…"),
        };
        v_flex().size_full().bg(gpui_kit::black()).child(div().flex_1().min_h_0().child(picture)).child(
            h_flex()
                .flex_none()
                .px(px(theme::SM))
                .py(px(theme::XS))
                .bg(color::panel())
                .border_t_1()
                .border_color(color::border())
                .text_xs()
                .font_family("monospace")
                .text_color(color::text_muted())
                .child(div().flex_1().min_w_0().truncate().child(SharedString::from(self.status()))),
        )
    }
}
