//! Aligning clocks. A camera, an ephys probe and a behaviour rig each count time on their own
//! oscillator: the same moment reads differently on each, and the difference drifts (tens of
//! parts per million is common). Rigs share **sync pulses**: one TTL line recorded by every
//! device. The times of the same pulses on two clocks give the map between them, a line:
//!
//! `t_reference = slope · t_source + offset`
//!
//! [`fit()`] finds it from the two lists of pulse times, without assuming they start together or
//! that no pulse was lost: the pulses are paired by their intervals (irregular intervals, a
//! "barcode", pair unambiguously; perfectly regular pulses are paired from the first one), the
//! line is fitted by least squares, pulses that sit off it are dropped, and the line is fitted
//! again. The [`Alignment`] keeps how good it is (residuals), so a view can say "aligned to
//! 0.2 ms" or warn.
//!
//! Plain data (serde): an alignment is saved as an artifact beside the sources, with its
//! provenance, and every app and the orchestrator use the same one.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// A map from a source's clock to the reference clock.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Alignment {
    pub slope: f64,
    pub offset: f64,
    /// Pulses the line was fitted on (0: set by hand).
    pub pulses: usize,
    /// Root mean square of the residuals of those pulses, in seconds.
    pub rms: f64,
    /// The largest residual, in seconds.
    pub max: f64,
    /// The pulses were regular, so they were paired from the first one: right only when both
    /// recordings saw that first pulse.
    pub ambiguous: bool,
}

impl Alignment {
    /// Same clock.
    pub fn identity() -> Self {
        Self::offset(0.0)
    }

    /// A constant shift (`t_reference = t_source + seconds`), set by hand.
    pub fn offset(seconds: f64) -> Self {
        Self { slope: 1.0, offset: seconds, pulses: 0, rms: 0.0, max: 0.0, ambiguous: false }
    }

    /// A source time on the reference clock.
    pub fn to_reference(&self, t: f64) -> f64 {
        self.slope * t + self.offset
    }

    /// A reference time on the source's clock.
    pub fn to_source(&self, t: f64) -> f64 {
        (t - self.offset) / self.slope
    }

    /// The drift, in parts per million (`+20`: the source's clock runs 20 ppm slow).
    pub fn drift_ppm(&self) -> f64 {
        (self.slope - 1.0) * 1e6
    }
}

/// Why clocks could not be aligned.
#[derive(Clone, Debug, PartialEq)]
pub enum SyncError {
    /// Fewer than two pulses in one of the lists.
    TooFewPulses { source: usize, reference: usize },
    /// No pairing of the pulses agrees with a line.
    NoMatch,
}

impl std::fmt::Display for SyncError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SyncError::TooFewPulses { source, reference } => write!(
                f,
                "too few sync pulses to align: {source} in the source, {reference} in the reference (at least 2 each)"
            ),
            SyncError::NoMatch => {
                write!(f, "the sync pulses of the two recordings do not line up: are they the same TTL line?")
            }
        }
    }
}

impl std::error::Error for SyncError {}

/// The rising edges of a digital line sampled at `rate` Hz, in seconds: where it goes from
/// `false` to `true`. `start` is the time of the first sample.
pub fn rising_edges(line: &[bool], rate: f64, start: f64) -> Vec<f64> {
    line.windows(2).enumerate().filter(|(_, w)| !w[0] && w[1]).map(|(i, _)| start + (i + 1) as f64 / rate).collect()
}

/// The rising edges of an analog channel crossing `threshold` upwards.
pub fn threshold_edges(samples: &[f32], threshold: f32, rate: f64, start: f64) -> Vec<f64> {
    let line: Vec<bool> = samples.iter().map(|&v| v > threshold).collect();
    rising_edges(&line, rate, start)
}

mod fit;
pub use fit::fit;
