//! Async, viewport-only, cached row thumbnails drawn by the app off the UI thread.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;

use gpui_kit::{RenderImage, SharedString};
use serde::{Deserialize, Serialize};
use smallvec::SmallVec;

/// Default thumbnail slot width (px) when thumbnails are enabled.
pub const DEFAULT_THUMBNAIL_WIDTH: f32 = 44.;
/// Maximum cached thumbnails kept in memory.
pub const MAX_CACHED_THUMBNAILS: usize = 512;

/// One named thumbnail rendering style offered by an app (e.g. "Template", "Template with SEM",
/// "Outline", "DAPI").
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThumbnailStyle {
    /// Stable identifier persisted in session state.
    pub id: SharedString,
    /// Human-readable label shown in the table's menu.
    pub label: SharedString,
}

impl ThumbnailStyle {
    /// Creates a thumbnail style with stable `id` and display `label`.
    pub fn new(id: impl Into<SharedString>, label: impl Into<SharedString>) -> Self {
        Self { id: id.into(), label: label.into() }
    }
}

/// Request passed to [`ThumbnailProvider::render`] off the UI thread.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ThumbnailRequest {
    /// Table row index (in table order, not view order).
    pub row: usize,
    /// Target width in physical pixels.
    pub width: u32,
    /// Target height in physical pixels.
    pub height: u32,
    /// Active [`ThumbnailStyle::id`].
    pub style: SharedString,
}

/// RGBA8 pixel buffer returned by [`ThumbnailProvider::render`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThumbnailPixels {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// Tightly packed RGBA8 bytes (`width * height * 4`).
    pub rgba: Vec<u8>,
}

impl ThumbnailPixels {
    /// Creates a pixel buffer if `rgba.len() == width * height * 4`.
    pub fn new(width: u32, height: u32, rgba: Vec<u8>) -> Option<Self> {
        let expected = (width as usize).checked_mul(height as usize)?.checked_mul(4)?;
        (rgba.len() == expected && width > 0 && height > 0).then_some(Self { width, height, rgba })
    }

    /// Converts RGBA8 pixels into a GPUI [`RenderImage`] (BGRA).
    pub fn to_render_image(&self) -> Option<Arc<RenderImage>> {
        let mut bgra = self.rgba.clone();
        for px in bgra.as_chunks_mut::<4>().0 {
            px.swap(0, 2);
        }
        let buffer = image::RgbaImage::from_raw(self.width, self.height, bgra)?;
        let frames: SmallVec<[image::Frame; 1]> = SmallVec::from_elem(image::Frame::new(buffer), 1);
        Some(Arc::new(RenderImage::new(frames)))
    }
}

/// Persisted row-thumbnail preferences for a table (saved with the app's session).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ThumbnailState {
    /// Whether the left-hand thumbnail column is shown.
    pub enabled: bool,
    /// Active [`ThumbnailStyle::id`] (`None` picks the provider's first style).
    pub style: Option<SharedString>,
    /// Slot width in logical pixels.
    pub width: f32,
}

impl Default for ThumbnailState {
    fn default() -> Self {
        Self { enabled: false, style: None, width: DEFAULT_THUMBNAIL_WIDTH }
    }
}

/// Renders row thumbnails for a table off the UI thread.
pub trait ThumbnailProvider: Send + Sync + 'static {
    /// The styles this provider supports (in menu order).
    fn styles(&self) -> Vec<ThumbnailStyle>;

    /// Renders the thumbnail for `request` (`None` if unavailable for that row).
    fn render(&self, request: &ThumbnailRequest) -> Option<ThumbnailPixels>;
}

/// Bounded in-memory cache of rendered row thumbnails for the active style and data generation.
pub(crate) struct ThumbnailCache {
    pub(crate) provider: Arc<dyn ThumbnailProvider>,
    pub(crate) styles: Vec<ThumbnailStyle>,
    pub(crate) state: ThumbnailState,
    pub(crate) generation: u64,
    images: HashMap<usize, Option<Arc<RenderImage>>>,
    order: VecDeque<usize>,
    in_flight: HashSet<usize>,
}

impl ThumbnailCache {
    pub(crate) fn new(provider: Arc<dyn ThumbnailProvider>, mut state: ThumbnailState) -> Self {
        let styles = provider.styles();
        if state.style.is_none() || !styles.iter().any(|s| Some(&s.id) == state.style.as_ref()) {
            state.style = styles.first().map(|s| s.id.clone());
        }
        Self {
            provider,
            styles,
            state,
            generation: 0,
            images: HashMap::new(),
            order: VecDeque::new(),
            in_flight: HashSet::new(),
        }
    }

    pub(crate) fn active_style(&self) -> Option<SharedString> {
        self.state.style.clone().or_else(|| self.styles.first().map(|s| s.id.clone()))
    }

    pub(crate) fn clear(&mut self) {
        self.generation += 1;
        self.images.clear();
        self.order.clear();
        self.in_flight.clear();
    }

    pub(crate) fn set_enabled(&mut self, enabled: bool) {
        self.state.enabled = enabled;
        if !enabled {
            self.in_flight.clear();
        }
    }

    pub(crate) fn set_style(&mut self, style: SharedString) {
        if self.state.style.as_ref() != Some(&style) {
            self.state.style = Some(style);
            self.clear();
        }
    }

    /// Returns `Some(Some(img))` if cached, `Some(None)` if provider returned no image, or `None`
    /// if not yet fetched.
    pub(crate) fn get(&self, row: usize) -> Option<Option<&Arc<RenderImage>>> {
        self.images.get(&row).map(|o| o.as_ref())
    }

    /// Marks `row` as in-flight if it is neither cached nor already requested.
    pub(crate) fn request(&mut self, row: usize) -> bool {
        self.state.enabled && !self.images.contains_key(&row) && self.in_flight.insert(row)
    }

    /// Stores a completed thumbnail if `generation` matches the current cache generation.
    pub(crate) fn arrived(&mut self, generation: u64, row: usize, image: Option<Arc<RenderImage>>) {
        if generation != self.generation {
            return;
        }
        self.in_flight.remove(&row);
        if self.images.insert(row, image).is_none() {
            self.order.push_back(row);
            while self.order.len() > MAX_CACHED_THUMBNAILS {
                if let Some(old) = self.order.pop_front() {
                    self.images.remove(&old);
                }
            }
        }
    }

    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.images.len()
    }
}
