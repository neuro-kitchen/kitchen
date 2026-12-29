//! Frames ready to draw: GPUI images made off the UI thread and kept within a byte budget, and
//! what each shown picture is (a thumbnail, the proxy's frame, the original's).

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};

use futures_channel::oneshot;

use gpui_kit::RenderImage;
use smallvec::SmallVec;

use super::display::VideoDisplay;
use crate::video::{Frame, VideoError, VideoSource};

/// What a shown picture is, worst to best.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Quality {
    /// A small copy of this frame or one shortly before it.
    Thumbnail,
    /// The frame, from the proxy (visually lossless, not byte-exact).
    Proxy,
    /// The original's own frame.
    Exact,
}

impl Quality {
    /// How the status line names it (nothing for the original's frame).
    pub fn label(self) -> Option<&'static str> {
        match self {
            Quality::Thumbnail => Some("preview"),
            Quality::Proxy => Some("proxy"),
            Quality::Exact => None,
        }
    }
}

/// Frames ready to draw, by index, least recently used out first within a byte budget.
pub(super) struct Images {
    kept: VecDeque<(usize, Arc<RenderImage>, usize)>,
    used: usize,
    budget: usize,
}

impl Images {
    pub(super) fn new(budget: usize) -> Self {
        Self { kept: VecDeque::new(), used: 0, budget }
    }

    pub(super) fn get(&mut self, index: usize) -> Option<Arc<RenderImage>> {
        let at = self.kept.iter().position(|(i, ..)| *i == index)?;
        let entry = self.kept.remove(at)?;
        let image = entry.1.clone();
        self.kept.push_back(entry);
        Some(image)
    }

    /// Forgets every frame (they are made again: the display changed).
    pub(super) fn clear(&mut self) {
        self.kept.clear();
        self.used = 0;
    }

    pub(super) fn contains(&self, index: usize) -> bool {
        self.kept.iter().any(|(i, ..)| *i == index)
    }

    pub(super) fn put(&mut self, index: usize, image: Arc<RenderImage>, bytes: usize) {
        if let Some(at) = self.kept.iter().position(|(i, ..)| *i == index) {
            let old = self.kept.remove(at).expect("found");
            self.used -= old.2;
        }
        self.used += bytes;
        self.kept.push_back((index, image, bytes));
        while self.used > self.budget && self.kept.len() > 1 {
            let old = self.kept.pop_front().expect("more than one");
            self.used -= old.2;
        }
    }
}

/// A frame ready to draw and its bytes (for a cache's budget).
pub(super) type Ready = Result<(Arc<RenderImage>, usize), VideoError>;

type Job = Box<dyn FnOnce(&mut dyn VideoSource) + Send>;

/// A decoder on a thread of its own, taking jobs in order: video never waits behind other
/// background work (the trace lanes' drawing, a store's reads) on the shared executor, and a
/// decoder keeps its state (an ffmpeg going on, OpenH264's buffers) between frames.
pub(super) struct Decoder {
    jobs: mpsc::Sender<Job>,
    /// How frames are shown (turns, flips, levels are applied as they are made ready).
    look: Look,
}

/// The display a decoder's frames are made for, shared with the view.
pub(super) type Look = Arc<Mutex<VideoDisplay>>;

impl Decoder {
    pub(super) fn new(mut source: Box<dyn VideoSource>, name: &str, look: Look) -> Self {
        let (jobs, queue) = mpsc::channel::<Job>();
        let spawned = std::thread::Builder::new().name(format!("video {name}")).spawn(move || {
            while let Ok(job) = queue.recv() {
                job(source.as_mut());
            }
        });
        if let Err(e) = spawned {
            eprintln!("video {name}: no decoder thread: {e}");
        }
        Self { jobs, look }
    }

    /// Frame `index`, decoded and made ready to draw on the decoder's thread.
    pub(super) fn decode(&self, index: usize) -> impl Future<Output = Ready> + use<> {
        let (tx, rx) = oneshot::channel();
        let look = self.look.clone();
        let sent = self.jobs.send(Box::new(move |source: &mut dyn VideoSource| {
            let _ = tx.send(ready(source, index, &look));
        }));
        async move {
            match sent {
                Ok(()) => rx.await.unwrap_or_else(|_| Err(VideoError::Decode("the decoder stopped".into()))),
                Err(_) => Err(VideoError::Decode("the decoder stopped".into())),
            }
        }
    }

    /// `todo` decoded into `cache` after the jobs already queued; skipped once `stop` is set
    /// (queued frames return at once when another frame is wanted). `ahead` is cleared at the end.
    /// Frames are decoded in order; only those in `todo` are made ready to draw (playing faster
    /// than the screen shows, the frames between are read past, never converted or kept).
    pub(super) fn ahead(
        &self,
        todo: Vec<usize>,
        cache: Arc<Mutex<Images>>,
        stop: Arc<AtomicBool>,
        ahead: Arc<AtomicBool>,
    ) {
        for i in todo {
            let (cache, stop, look) = (cache.clone(), stop.clone(), self.look.clone());
            let _ = self.jobs.send(Box::new(move |source: &mut dyn VideoSource| {
                if stop.load(Ordering::Relaxed) || cache.lock().unwrap_or_else(|e| e.into_inner()).contains(i) {
                    return;
                }
                if let Ok((image, bytes)) = ready(source, i, &look) {
                    cache.lock().unwrap_or_else(|e| e.into_inner()).put(i, image, bytes);
                }
            }));
        }
        let sent = self.jobs.send(Box::new(move |_: &mut dyn VideoSource| ahead.store(false, Ordering::Relaxed)));
        if sent.is_err() {
            // No thread: nothing runs ahead
        }
    }
}

/// Frame `index` of `source`, decoded and made ready to draw as `look` shows it.
fn ready(source: &mut dyn VideoSource, index: usize, look: &Look) -> Ready {
    let frame = source.frame(index)?;
    let bytes = frame.bytes();
    let display = *look.lock().unwrap_or_else(|e| e.into_inner());
    Ok((render_image(&frame, &display)?, bytes))
}

/// `frame` as an image GPUI draws (BGRA), as `display` shows it.
pub(super) fn render_image(frame: &Frame, display: &VideoDisplay) -> Result<Arc<RenderImage>, VideoError> {
    let mut bgra = frame.rgba.as_ref().clone();
    for px in bgra.as_chunks_mut::<4>().0 {
        px.swap(0, 2);
    }
    let (w, h, bgra) = display.apply(frame.width, frame.height, bgra);
    bgra_image(w, h, bgra).ok_or_else(|| VideoError::Decode(format!("frame {}: wrong size", frame.index)))
}

/// BGRA bytes as an image GPUI draws.
pub(super) fn bgra_image(width: u32, height: u32, bgra: Vec<u8>) -> Option<Arc<RenderImage>> {
    let buffer = image::RgbaImage::from_raw(width, height, bgra)?;
    let frames: SmallVec<[image::Frame; 1]> = SmallVec::from_elem(image::Frame::new(buffer), 1);
    Some(Arc::new(RenderImage::new(frames)))
}
