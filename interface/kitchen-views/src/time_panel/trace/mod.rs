//! Signal traces: one per channel, stacked, or every channel as a heat map; drawn from the
//! source's min/max envelope at the panel's width (zoomed out from its pyramid, zoomed in from
//! samples), so every spike shows at any zoom. Moved from dsp-kitchen's trace renderer.

pub mod draw;
pub mod heatmap;
pub mod memory;
pub mod scale;
#[cfg(feature = "store")]
pub mod store;

use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use kitchen_scene::Envelope;
use kitchen_time::TimeRange;

pub use draw::draw;
pub use memory::MemoryTraces;
#[cfg(feature = "store")]
pub use store::StoreTraces;

/// A signal a trace lane reads: kitchen-scene-store's series, an app's own reader, memory.
pub trait TraceSource: Send + Sync {
    fn channels(&self) -> usize;
    /// The reference time it covers.
    fn span(&self) -> TimeRange;
    /// Its values' unit ("µV", "mV", "AU"): what the scale bar says.
    fn unit(&self) -> String;
    fn channel_name(&self, channel: usize) -> String {
        format!("ch {channel}")
    }
    /// `[min, max]` of `channels` in `columns` equal columns over `range` (inside the span);
    /// `None` when it cannot answer or `cancel` was set.
    fn envelope(&self, channels: &[usize], range: TimeRange, columns: usize, cancel: &AtomicBool) -> Option<Envelope>;
}

/// How a trace lane shows its channels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TraceMode {
    #[default]
    Traces,
    /// Every channel a row, coloured by its peak |amplitude| per column.
    Heatmap,
}

/// A trace lane's source and settings.
#[derive(Clone)]
pub struct TraceLane {
    pub source: Arc<dyn TraceSource>,
    /// Channels shown, top to bottom.
    pub channels: Vec<usize>,
    pub mode: TraceMode,
    /// Fit the amplitude to what is visible (else `nominal` fills a channel's row).
    pub auto_scale: bool,
    /// The amplitude filling a row when not auto-scaled (80 µV for voltages).
    pub nominal: f32,
    pub gain: f32,
    /// Subtract each channel's offset over the window.
    pub remove_dc: bool,
    pub scale_bar: bool,
}

impl TraceLane {
    /// Every channel of `source`, auto-scaled.
    pub fn new(source: Arc<dyn TraceSource>) -> Self {
        let channels = (0..source.channels()).collect();
        let nominal = scale::nominal_amplitude(&source.unit());
        Self {
            source,
            channels,
            mode: TraceMode::Traces,
            auto_scale: true,
            nominal,
            gain: 1.0,
            remove_dc: true,
            scale_bar: true,
        }
    }
}
