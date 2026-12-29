//! The video view: the frame at the clock's moment, an app's overlays over it, and what a
//! researcher needs under it (the frame number, the time on both clocks, dropped frames, how well
//! the clocks are aligned).
//!
//! It follows the workspace's [`Clock`]: on every move it maps the reference time onto the video's
//! clock ([`Alignment`]), finds the frame shown then ([`crate::video::FrameTimes::frame_at`]), and
//! shows the best picture it has **at once**, then better ones as they come ([`Quality`]):
//!
//! 1. a thumbnail ([`crate::video::thumbs`]: every frame small, in memory), when nothing better is
//!    ready;
//! 2. the proxy's frame ([`VideoView::use_proxy`]: every frame a keyframe, one in-process decode,
//!    under a millisecond at camera sizes);
//! 3. the original's own frame, decoded once the cursor rests ([`SETTLE_MS`]) — what is shown at
//!    rest is always the recording's exact frame, and the status line says when it is not.
//!
//! Two lanes decode off the UI thread, the proxy's and the original's; each decodes only the
//! latest frame asked for (scrubbing fast does not queue up). Around the shown frame both sides
//! are decoded ahead from the proxy ([`AROUND`]); while the clock plays, the original's next frames
//! ([`PREFETCH`]). Frames are made ready to draw where they are decoded, never on the UI thread.
//! Opening a video sets the clock's step to its frame interval, so frame steps land on frames.
//!
//! Overlays ([`Overlay`]) are what an app paints over the frame without the view knowing what
//! they are: segmentation outlines on a time-lapse (lucem), ROIs of calcium imaging or spike-time
//! markers (dspk). Each is told where the frame is drawn and which frame it is ([`OverlayFrame`]).

mod display;
mod images;
#[cfg(feature = "h264")]
pub mod live;

use std::cell::Cell;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, Bounds, Context, Entity, EventEmitter, InteractiveElement as _, IntoElement, ObjectFit, ParentElement as _,
    Pixels, Point, Render, RenderImage, SharedString, Styled as _, StyledImage as _, Subscription, Window, canvas, div,
    img, point, px,
};
use kitchen_ui::theme::{self, color};

use crate::clock::{Clock, ClockEvent, Faster, JumpBack, JumpForward, Slower, StepBack, StepForward, TogglePlay};
use crate::sync::Alignment;
use crate::video::thumbs::Thumbs;
use crate::video::{VideoInfo, VideoSource};
pub use display::{Levels, Orientation, VideoDisplay, VideoFit, display_settings};
pub use images::Quality;
use images::{Decoder, Images, Look, bgra_image};
#[cfg(feature = "h264")]
pub use live::LiveVideoView;

/// Where the shown frame is drawn and which it is, for an overlay to place what it paints:
/// a point `(x, y)` in the video's pixels is at `origin + (x, y) · scale` in the window.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OverlayFrame {
    pub index: usize,
    /// On the video's own clock, in seconds.
    pub time: f64,
    pub width: u32,
    pub height: u32,
    pub origin: Point<Pixels>,
    pub scale: f32,
    /// How the picture is turned and flipped ([`VideoDisplay::orientation`]).
    pub orientation: Orientation,
}

impl OverlayFrame {
    /// A point in the video's pixels, in the window (through the picture's turn and flips).
    pub fn at(&self, x: f32, y: f32) -> Point<Pixels> {
        let (x, y) = self.orientation.map(x, y, self.width, self.height);
        point(self.origin.x + px(x * self.scale), self.origin.y + px(y * self.scale))
    }
}

/// Something an app paints over the video at the shown frame.
pub type Overlay = Rc<dyn Fn(&mut Window, OverlayFrame)>;

/// Where a video of `width` × `height` pixels is drawn inside `bounds` (scaled to fit, centred):
/// its origin and scale.
pub fn fit(bounds: Bounds<Pixels>, width: u32, height: u32) -> (Point<Pixels>, f32) {
    let (bw, bh) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
    let scale = (bw / width.max(1) as f32).min(bh / height.max(1) as f32);
    let (w, h) = (width as f32 * scale, height as f32 * scale);
    (point(bounds.origin.x + px((bw - w) / 2.0), bounds.origin.y + px((bh - h) / 2.0)), scale)
}

/// The original's frames kept for scrubbing (bytes).
const CACHE_BYTES: usize = 512 << 20;
/// The proxy's frames kept (bytes).
const PROXY_BYTES: usize = 256 << 20;
/// The original's frames decoded ahead of the shown one while the clock plays (at least; more
/// for a fast video or a fast rate: [`PREFETCH_SEC`] of playback).
pub const PREFETCH: usize = 12;
/// How much playback the frames decoded ahead cover, in seconds.
pub const PREFETCH_SEC: f64 = 0.25;
/// The proxy's frames decoded on each side of the shown one.
pub const AROUND: usize = 24;
/// The display's refresh rate assumed until an app tells the view ([`VideoView::set_display_rate`]).
pub const DISPLAY_HZ: f64 = 60.0;
/// Frames made ready to draw while playing, per screen refresh at most (a little above one, so
/// a frame is ready for every refresh even as the two clocks drift).
pub const FRAMES_PER_REFRESH: f64 = 1.25;

/// How long the cursor rests before the original's frame is decoded (while it moves, the
/// proxy's and the thumbnails answer).
pub const SETTLE_MS: u64 = 40;

/// Which decoder a lane runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Which {
    Proxy,
    Exact,
}

/// A decoder off the UI thread: running, and the latest frame asked for meanwhile.
#[derive(Default)]
struct Lane {
    busy: bool,
    wanted: Option<usize>,
    /// Decoding ahead is running; set `stop` to end it early.
    ahead: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
}

/// A video in a view, following a clock.
pub struct VideoView {
    /// The original's decoder, on its own thread.
    source: Arc<Decoder>,
    /// The proxy's, once made or found ([`VideoView::use_proxy`]).
    proxy: Option<Arc<Decoder>>,
    thumbs: Option<Arc<Thumbs>>,
    info: VideoInfo,
    clock: Entity<Clock>,
    alignment: Alignment,
    images: Arc<Mutex<Images>>,
    proxied: Arc<Mutex<Images>>,
    /// The frame the clock is on.
    target: Option<usize>,
    /// What is drawn: its frame index (a thumbnail's may be before the target), image, quality.
    shown: Option<(usize, Arc<RenderImage>, Quality)>,
    exact: Lane,
    fast: Lane,
    /// What the proxy is doing, for the status line (`making a proxy…`).
    proxy_note: Option<String>,
    /// Stops the thumbnails and the proxy's making when the view goes.
    cancel: Arc<AtomicBool>,
    overlays: Vec<Overlay>,
    error: Option<String>,
    /// How the picture is shown; the decoders read it as they make frames ready.
    display: VideoDisplay,
    look: Look,
    /// The screen's refresh rate (frames shown a second at most).
    display_hz: f64,
    /// Where the picture area was last laid out (for placing the picture and overlays).
    area: Rc<Cell<Bounds<Pixels>>>,
    _clock: Subscription,
}

/// What a video view tells its app.
#[derive(Clone, Debug, PartialEq)]
pub enum VideoViewEvent {
    /// The display changed (an app keeps it with its session).
    DisplayChanged(VideoDisplay),
}

impl EventEmitter<VideoViewEvent> for VideoView {}

impl Drop for VideoView {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
        self.exact.stop.store(true, Ordering::Relaxed);
        self.fast.stop.store(true, Ordering::Relaxed);
    }
}

impl VideoView {
    /// `source` in a view following `clock`, its time mapped onto the clock's by `alignment`.
    /// Thumbnails of a video file start at once (with `ffmpeg`).
    pub fn new(
        source: Box<dyn VideoSource>,
        clock: Entity<Clock>,
        alignment: Alignment,
        cx: &mut Context<Self>,
    ) -> Self {
        let info = source.info().clone();
        let sub = cx.subscribe(&clock, |this, _, e: &ClockEvent, cx| {
            match e {
                ClockEvent::Moved(t) => this.show_time(*t, cx),
                // Paused: the exact frame at the cursor (playing showed the newest one decoded)
                ClockEvent::Playing(false) => {
                    if let Some(index) = this.target.filter(|i| this.shown_frame() != Some(*i)) {
                        this.target = None;
                        this.show(index, cx);
                    }
                }
                _ => {}
            }
        });
        // The clock steps by this video's frames, and runs over it
        let step = info.times.median_interval();
        let span = info.times.span().map(|(a, b)| (alignment.to_reference(a), alignment.to_reference(b)));
        clock.update(cx, |c, cx| {
            if let Some(s) = step {
                c.set_step(s * alignment.slope);
            }
            if let Some((a, b)) = span {
                let (a0, b0) = c.range().unwrap_or((a, b));
                c.set_range(a.min(a0), b.max(b0), cx);
            }
        });
        let cancel = Arc::new(AtomicBool::new(false));
        let thumbs = (info.path.is_file() && crate::video::ffmpeg::available())
            .then(|| Thumbs::start(&info.path, info.width, info.height, info.frames(), cancel.clone()).ok())
            .flatten();
        let look: Look = Arc::new(Mutex::new(VideoDisplay::default()));
        let mut view = Self {
            source: Arc::new(Decoder::new(source, "original", look.clone())),
            proxy: None,
            thumbs,
            info,
            clock: clock.clone(),
            alignment,
            images: Arc::new(Mutex::new(Images::new(CACHE_BYTES))),
            proxied: Arc::new(Mutex::new(Images::new(PROXY_BYTES))),
            target: None,
            shown: None,
            exact: Lane::default(),
            fast: Lane::default(),
            proxy_note: None,
            cancel,
            overlays: Vec::new(),
            error: None,
            display: VideoDisplay::default(),
            look,
            display_hz: DISPLAY_HZ,
            area: Rc::new(Cell::new(Bounds::default())),
            _clock: sub,
        };
        let t = clock.read(cx).position();
        view.show_time(t, cx);
        view
    }

    /// Finds the video's proxy in `cache` (the app's cache folder, `.<app>/cache/`), or makes it
    /// there in the background ([`crate::video::proxy`]); from then on frames answer in under a
    /// millisecond while the cursor moves. Without the `h264` feature, or for an image sequence,
    /// nothing happens.
    pub fn use_proxy(&mut self, cache: std::path::PathBuf, cx: &mut Context<Self>) {
        #[cfg(feature = "h264")]
        {
            if !self.info.path.is_file() || self.proxy.is_some() || !crate::video::ffmpeg::available() {
                return;
            }
            let (path, frames, cancel) = (self.info.path.clone(), self.info.frames(), self.cancel.clone());
            if let Some(found) = crate::video::proxy::open(&path, &cache, frames) {
                self.set_proxy(Box::new(found), cx);
                return;
            }
            self.proxy_note = Some("making a proxy…".into());
            cx.notify();
            cx.spawn(async move |this, cx| {
                // Seconds of ffmpeg: a thread of its own, not the shared executor's
                let (tx, rx) = futures_channel::oneshot::channel();
                let _ = std::thread::Builder::new().name("video proxy".into()).spawn(move || {
                    let _ = tx.send(crate::video::proxy::make(&path, &cache, frames, &cancel));
                });
                let Ok(made) = rx.await else { return };
                let _ = this.update(cx, |v, cx| match made {
                    Ok(proxy) => v.set_proxy(Box::new(proxy), cx),
                    Err(e) => {
                        v.proxy_note = Some(format!("no proxy: {e}"));
                        cx.notify();
                    }
                });
            })
            .detach();
        }
        #[cfg(not(feature = "h264"))]
        let _ = (cache, cx);
    }

    fn set_proxy(&mut self, proxy: Box<dyn VideoSource>, cx: &mut Context<Self>) {
        self.proxy = Some(Arc::new(Decoder::new(proxy, "proxy", self.look.clone())));
        self.proxy_note = None;
        if let Some(index) = self.target {
            self.decode_around(index);
        }
        cx.notify();
    }

    pub fn info(&self) -> &VideoInfo {
        &self.info
    }

    /// How the picture is shown.
    pub fn display(&self) -> &VideoDisplay {
        &self.display
    }

    /// Shows the picture as `display` says; frames kept are made again when its pixels change
    /// (turn, flips, levels). Tells the app ([`VideoViewEvent::DisplayChanged`]).
    pub fn set_display(&mut self, display: VideoDisplay, cx: &mut Context<Self>) {
        if display == self.display {
            return;
        }
        let remake = display.changes_pixels(&self.display);
        self.display = display;
        *self.look.lock().unwrap_or_else(|e| e.into_inner()) = display;
        if remake {
            self.exact.stop.store(true, Ordering::Relaxed);
            self.fast.stop.store(true, Ordering::Relaxed);
            self.images.lock().unwrap_or_else(|e| e.into_inner()).clear();
            self.proxied.lock().unwrap_or_else(|e| e.into_inner()).clear();
            // The frame at the cursor again, made as now shown (the old picture until then)
            self.target = None;
            if let Some(s) = &mut self.shown {
                s.2 = Quality::Thumbnail;
            }
            let t = self.clock.read(cx).position();
            self.show_time(t, cx);
        }
        cx.emit(VideoViewEvent::DisplayChanged(display));
        cx.notify();
    }

    /// The screen's refresh rate (Hz): while playing, at most about [`FRAMES_PER_REFRESH`]
    /// frames a refresh are made ready to draw, every other frame only read past.
    pub fn set_display_rate(&mut self, hz: f64) {
        if hz.is_finite() && hz > 1.0 {
            self.display_hz = hz;
        }
    }

    /// While playing, every `hop`-th frame is made ready to draw: the frames a second played
    /// (the video's rate × the clock's speed) over those the screen shows.
    fn hop(&self, cx: &App) -> usize {
        let fps = self.info.times.rate().unwrap_or(30.0) * self.clock.read(cx).rate().abs().max(f64::MIN_POSITIVE);
        hop_for(fps, self.display_hz)
    }

    /// Maps the video's clock onto the reference with `alignment` (a sync-pulse fit, or a shift
    /// set by hand); the frame shown follows.
    pub fn set_alignment(&mut self, alignment: Alignment, cx: &mut Context<Self>) {
        self.alignment = alignment;
        let t = self.clock.read(cx).position();
        self.show_time(t, cx);
    }

    /// Paints `overlay` over every frame shown, after the ones added before.
    pub fn add_overlay(&mut self, overlay: Overlay, cx: &mut Context<Self>) {
        self.overlays.push(overlay);
        cx.notify();
    }

    /// Removes every overlay.
    pub fn clear_overlays(&mut self, cx: &mut Context<Self>) {
        self.overlays.clear();
        cx.notify();
    }

    /// The frame index shown, when one is (a thumbnail's may be shortly before the clock's).
    pub fn shown_frame(&self) -> Option<usize> {
        self.shown.as_ref().map(|(i, ..)| *i)
    }

    /// What the shown picture is.
    pub fn shown_quality(&self) -> Option<Quality> {
        self.shown.as_ref().map(|(.., q)| *q)
    }

    /// Shows the frame at reference time `t`.
    fn show_time(&mut self, t: f64, cx: &mut Context<Self>) {
        let Some(index) = self.info.times.frame_at(self.alignment.to_source(t)) else { return };
        self.show(index, cx);
    }

    /// Draws `image` (frame `index`, of `quality`) when it is the target's and better than what is
    /// drawn.
    fn offer(&mut self, index: usize, image: Arc<RenderImage>, quality: Quality, cx: &mut Context<Self>) {
        let better = match &self.shown {
            Some((i, _, q)) => *i != index || quality > *q,
            None => true,
        };
        if self.target == Some(index) && better {
            self.shown = Some((index, image, quality));
            self.error = None;
            cx.notify();
        }
    }

    /// Shows frame `index`: the best picture ready at once, better ones as they are decoded.
    fn show(&mut self, index: usize, cx: &mut Context<Self>) {
        if self.target == Some(index) {
            return;
        }
        self.target = Some(index);
        let exact = self.images.lock().unwrap_or_else(|e| e.into_inner()).get(index);
        if let Some(image) = exact {
            self.offer(index, image, Quality::Exact, cx);
            self.decode_around(index);
            self.decode_ahead(index, cx);
            return;
        }
        // Playing: the frames decoded ahead are the way. A frame asked for alone comes back after
        // the clock moved on (a 119 fps video moves 2 frames a screen refresh) and is thrown
        // away; so the newest decoded frame just before stands in, and decoding ahead goes on
        // from here
        if self.clock.read(cx).is_playing() {
            let n = self.prefetch(cx);
            let behind = {
                let mut images = self.images.lock().unwrap_or_else(|e| e.into_inner());
                (index.saturating_sub(n)..index).rev().find_map(|i| images.get(i).map(|im| (i, im)))
            };
            match behind {
                Some((i, image)) => {
                    self.shown = Some((i, image, Quality::Exact));
                    cx.notify();
                }
                None => self.show_thumbnail(index, cx),
            }
            self.decode_ahead(index, cx);
            return;
        }
        // Frames decoded ahead are not what is wanted now
        self.exact.stop.store(true, Ordering::Relaxed);
        let proxied = self.proxied.lock().unwrap_or_else(|e| e.into_inner()).get(index);
        match proxied {
            Some(image) => {
                self.offer(index, image, Quality::Proxy, cx);
                self.decode_around(index);
            }
            None => {
                self.show_thumbnail(index, cx);
                if self.proxy.is_some() {
                    self.fast.stop.store(true, Ordering::Relaxed);
                    self.request(Which::Proxy, index, cx);
                }
            }
        }
        self.request(Which::Exact, index, cx);
    }

    /// The thumbnail at or before `index`, drawn at once (small: made here, on the UI thread).
    fn show_thumbnail(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(thumbs) = &self.thumbs else { return };
        let Some((at, bgra)) = thumbs.at(index) else { return };
        let (w, h, bgra) = self.display.apply(thumbs.width, thumbs.height, bgra);
        if let Some(image) = bgra_image(w, h, bgra) {
            self.shown = Some((at, image, Quality::Thumbnail));
            cx.notify();
        }
    }

    fn lane(&mut self, which: Which) -> &mut Lane {
        match which {
            Which::Proxy => &mut self.fast,
            Which::Exact => &mut self.exact,
        }
    }

    /// Frame `index` decoded by `which` off the UI thread (the original's once the cursor rests);
    /// while the lane is busy, only the latest frame asked for is kept.
    fn request(&mut self, which: Which, index: usize, cx: &mut Context<Self>) {
        let source = match which {
            Which::Proxy => match &self.proxy {
                Some(p) => p.clone(),
                None => return,
            },
            Which::Exact => self.source.clone(),
        };
        let lane = self.lane(which);
        if lane.busy {
            lane.wanted = Some(index);
            return;
        }
        lane.busy = true;
        let settle = which == Which::Exact && !self.clock.read(cx).is_playing();
        let cache = match which {
            Which::Proxy => self.proxied.clone(),
            Which::Exact => self.images.clone(),
        };
        cx.spawn(async move |this, cx| {
            if settle {
                cx.background_executor().timer(Duration::from_millis(SETTLE_MS)).await;
            }
            // Still the frame wanted (the cursor rested on it)?
            let current = this.update(cx, |v, _| v.target == Some(index) && v.lane(which).wanted.is_none());
            let decoded = match current {
                Ok(true) => Some(source.decode(index).await),
                Ok(false) => None,
                Err(_) => return,
            };
            let _ = this.update(cx, |v, cx| {
                v.lane(which).busy = false;
                match decoded {
                    Some(Ok((image, bytes))) => {
                        cache.lock().unwrap_or_else(|e| e.into_inner()).put(index, image.clone(), bytes);
                        let quality = if which == Which::Exact { Quality::Exact } else { Quality::Proxy };
                        v.offer(index, image, quality, cx);
                    }
                    Some(Err(e)) if which == Which::Exact => {
                        v.error = Some(e.to_string());
                        cx.notify();
                    }
                    _ => {}
                }
                match v.lane(which).wanted.take() {
                    Some(next) => v.request(which, next, cx),
                    None if which == Which::Exact => v.decode_ahead(index, cx),
                    None => v.decode_around(index),
                }
                // The target moved on while this lane waited: its frame too
                if let Some(t) = v.target.filter(|t| *t != index && !v.lane(which).busy) {
                    let have = match which {
                        Which::Exact => v.images.lock().unwrap_or_else(|e| e.into_inner()).contains(t),
                        Which::Proxy => v.proxied.lock().unwrap_or_else(|e| e.into_inner()).contains(t),
                    };
                    if !have {
                        v.request(which, t, cx);
                    }
                }
            });
        })
        .detach();
    }

    /// The proxy's frames on both sides of `index` (nearest first) decoded into its cache, so
    /// stepping and scrubbing nearby answer at once. Ended early when another frame is asked for.
    fn decode_around(&mut self, index: usize) {
        let Some(proxy) = self.proxy.clone() else { return };
        if self.fast.ahead.load(Ordering::Relaxed) {
            return;
        }
        let frames = self.info.frames();
        let todo: Vec<usize> = {
            let have = self.proxied.lock().unwrap_or_else(|e| e.into_inner());
            (1..=AROUND)
                .flat_map(|d| [index.checked_add(d).filter(|i| *i < frames), index.checked_sub(d)])
                .flatten()
                .filter(|i| !have.contains(*i))
                .collect()
        };
        run_ahead(&self.fast, &proxy, self.proxied.clone(), todo);
    }

    /// While the clock plays: the original's [`PREFETCH`] frames after `index` (before it,
    /// playing backwards) decoded into the cache. Ended early when another frame is asked for.
    fn decode_ahead(&mut self, index: usize, cx: &mut Context<Self>) {
        let clock = self.clock.read(cx);
        if !clock.is_playing() || clock.rate() == 0.0 || self.exact.ahead.load(Ordering::Relaxed) {
            return;
        }
        let forward = clock.rate() > 0.0;
        let n = self.prefetch(cx);
        let hop = self.hop(cx);
        let todo: Vec<usize> = {
            let have = self.images.lock().unwrap_or_else(|e| e.into_inner());
            // From the shown frame on (it too, when it is not decoded yet); only the frames the
            // screen can show (every `hop`-th, on one grid so later calls agree)
            let next: Vec<usize> = if forward {
                (index..(index + 1 + n).min(self.info.frames())).collect()
            } else {
                (index.saturating_sub(n)..=index).rev().collect()
            };
            next.into_iter().filter(|i| i % hop == 0 && !have.contains(*i)).collect()
        };
        run_ahead(&self.exact, &self.source, self.images.clone(), todo);
    }

    /// Frames to decode ahead while playing: [`PREFETCH_SEC`] at this video's rate and the
    /// clock's speed, [`PREFETCH`] frames shown at least.
    fn prefetch(&self, cx: &App) -> usize {
        let fps = self.info.times.rate().unwrap_or(30.0);
        let speed = self.clock.read(cx).rate().abs().max(1.0);
        ((PREFETCH_SEC * fps * speed).ceil() as usize).max(PREFETCH * self.hop(cx))
    }

    fn status(&self, cx: &App) -> String {
        let clock = self.clock.read(cx);
        let frames = self.info.frames();
        let index = self.shown_frame().map_or("–".to_string(), |i| (i + 1).to_string());
        let t_video = self.shown_frame().and_then(|i| self.info.times.time(i)).unwrap_or(0.0);
        let gaps = self.info.times.gaps();
        let dropped: usize = gaps.iter().map(|g| g.missing).sum();
        let mut parts = vec![
            format!("frame {index} / {frames}"),
            format!("video {t_video:.3} s"),
            format!("reference {:.3} s", clock.position()),
        ];
        if let Some(label) = self.shown_quality().and_then(Quality::label) {
            parts.push(label.to_string());
        }
        if let Some(rate) = self.info.times.rate() {
            parts.push(format!("{rate:.2} fps"));
        }
        if dropped > 0 {
            parts.push(format!("{dropped} dropped in {} gaps", gaps.len()));
        }
        if self.alignment.pulses > 0 {
            parts.push(format!("aligned on {} pulses, {:.2} ms rms", self.alignment.pulses, self.alignment.rms * 1e3));
        }
        if (clock.rate() - 1.0).abs() > 1e-9 {
            parts.push(format!("{}×", clock.rate()));
        }
        if let Some(note) = &self.proxy_note {
            parts.push(note.clone());
        }
        parts.join(" · ")
    }
}

/// Every how many frames one is shown, playing `fps` frames a second on a screen of `hz`: at
/// most about [`FRAMES_PER_REFRESH`] a refresh.
pub fn hop_for(fps: f64, hz: f64) -> usize {
    if !(fps.is_finite() && hz.is_finite()) || fps <= 0.0 || hz <= 0.0 {
        return 1;
    }
    ((fps / (hz * FRAMES_PER_REFRESH)).ceil() as usize).max(1)
}

/// Queues `todo` on `decoder`'s thread into `cache`, one run per lane at a time, skipped once
/// the lane's `stop` is set.
fn run_ahead(lane: &Lane, decoder: &Decoder, cache: Arc<Mutex<Images>>, todo: Vec<usize>) {
    if todo.is_empty() || lane.ahead.swap(true, Ordering::Relaxed) {
        return;
    }
    lane.stop.store(false, Ordering::Relaxed);
    decoder.ahead(todo, cache, lane.stop.clone(), lane.ahead.clone());
}

impl Render for VideoView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (w, h) = (self.info.width, self.info.height);
        let display = self.display;
        let (pw, ph) = display.orientation.size(w, h);
        let scale_factor = window.scale_factor();
        // The picture's place in the area laid out last (the area is measured as it is painted;
        // a new size draws again)
        let area = self.area.get();
        let (origin, scale) = display.place(area, pw, ph, scale_factor);
        let measure = {
            let cell = self.area.clone();
            canvas(
                move |bounds, _, _| bounds,
                move |bounds, _, window, cx| {
                    if cell.get() != bounds {
                        cell.set(bounds);
                        // Once this frame is over: a window told to draw again during one does not
                        window.defer(cx, |window, _| window.refresh());
                    }
                },
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full()
        };
        let overlay = self.shown_frame().filter(|_| !self.overlays.is_empty()).map(|index| {
            let (overlays, time) = (self.overlays.clone(), self.info.times.time(index).unwrap_or(0.0));
            let orientation = display.orientation;
            canvas(
                |_, _, _| (),
                move |bounds, _, window, _| {
                    let (origin, scale) = display.place(bounds, pw, ph, window.scale_factor());
                    let frame = OverlayFrame { index, time, width: w, height: h, origin, scale, orientation };
                    for paint in &overlays {
                        paint(window, frame);
                    }
                },
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full()
        });
        let stamp = self.shown_frame().filter(|_| display.frame_overlay).map(|i| {
            let t = self.info.times.time(i).unwrap_or(0.0);
            div()
                .absolute()
                .top(px(6.))
                .left(px(8.))
                .px_1()
                .rounded(px(3.))
                .bg(gpui_kit::black().opacity(0.6))
                .text_xs()
                .font_family("monospace")
                .text_color(gpui_kit::white())
                .child(format!("frame {} · {t:.3} s", i + 1))
        });
        let picture = match &self.shown {
            Some((_, image, _)) => div()
                .relative()
                .size_full()
                .overflow_hidden()
                .child(measure)
                .when(area.size.width > px(0.), |d| {
                    d.child(
                        img(image.clone())
                            .absolute()
                            .left(origin.x - area.origin.x)
                            .top(origin.y - area.origin.y)
                            .w(px(pw as f32 * scale))
                            .h(px(ph as f32 * scale))
                            .object_fit(ObjectFit::Fill),
                    )
                })
                .children(overlay)
                .children(stamp)
                .into_any_element(),
            None => div()
                .relative()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .text_sm()
                .text_color(color::text_muted())
                .child(measure)
                .child(SharedString::from(self.error.clone().unwrap_or_else(|| "Decoding…".into())))
                .into_any_element(),
        };
        let clock = self.clock.clone();
        let step = move |frames: i64, cx: &mut App| clock.update(cx, |c, cx| c.step_by(frames, cx));
        let (s1, s2, s3, s4) = (step.clone(), step.clone(), step.clone(), step);
        let (c1, c2, c3) = (self.clock.clone(), self.clock.clone(), self.clock.clone());
        v_flex()
            .size_full()
            .bg(gpui_kit::black())
            .on_action(move |_: &StepForward, _, cx| s1(1, cx))
            .on_action(move |_: &StepBack, _, cx| s2(-1, cx))
            .on_action(move |_: &JumpForward, _, cx| s3(10, cx))
            .on_action(move |_: &JumpBack, _, cx| s4(-10, cx))
            .on_action(move |_: &TogglePlay, _, cx| c1.update(cx, |c, cx| c.toggle_play(cx)))
            .on_action(move |_: &Faster, _, cx| c2.update(cx, |c, cx| c.change_rate(true, cx)))
            .on_action(move |_: &Slower, _, cx| c3.update(cx, |c, cx| c.change_rate(false, cx)))
            .child(div().flex_1().min_h_0().child(picture))
            .when(display.status_line, |d| {
                d.child(
                    h_flex()
                        .flex_none()
                        .px(px(theme::SM))
                        .py(px(theme::XS))
                        .gap(px(theme::SM))
                        .bg(color::panel())
                        .border_t_1()
                        .border_color(color::border())
                        .text_xs()
                        .font_family("monospace")
                        .text_color(color::text_muted())
                        .child(div().flex_1().min_w_0().truncate().child(self.status(cx)))
                        .child(div().flex_none().child(SharedString::from(self.info.format.clone()))),
                )
            })
            .children(
                self.error
                    .clone()
                    .filter(|_| self.shown.is_some())
                    .map(|e| div().px(px(theme::SM)).text_xs().text_color(color::danger()).child(e)),
            )
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::size;

    use super::*;

    #[test]
    fn videos_fit_their_bounds_centred() {
        let bounds = Bounds { origin: point(px(0.), px(0.)), size: size(px(200.), px(100.)) };
        let (origin, scale) = fit(bounds, 100, 100);
        assert_eq!((f32::from(origin.x), f32::from(origin.y), scale), (50.0, 0.0, 1.0));
        let frame = OverlayFrame {
            index: 0,
            time: 0.0,
            width: 100,
            height: 100,
            origin,
            scale,
            orientation: Orientation::default(),
        };
        assert_eq!(f32::from(frame.at(10.0, 20.0).x), 60.0);
        // Turned a quarter: the top left corner goes to the top right
        let turned = OverlayFrame { orientation: Orientation { quarter_turns: 1, ..Orientation::default() }, ..frame };
        assert_eq!(f32::from(turned.at(0.0, 0.0).x), 150.0);
    }

    #[test]
    fn playing_shows_about_a_frame_a_refresh() {
        // The 119 fps clip on a 60 Hz screen: every second frame; on 144 Hz, every one
        assert_eq!(hop_for(119.0, 60.0), 2);
        assert_eq!(hop_for(119.0, 144.0), 1);
        assert_eq!(hop_for(30.0, 60.0), 1);
        // 4× of 119 fps at 60 Hz
        assert_eq!(hop_for(476.0, 60.0), 7);
    }
}
