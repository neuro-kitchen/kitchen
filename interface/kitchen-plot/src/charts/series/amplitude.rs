//! Each spike's amplitude over the recording, by unit: drift and lost spikes show; a lasso on
//! it picks spikes to split off.

use crate::charts::XyGroup;
use crate::charts::xy::scatter;
use crate::model::Chart;

/// `groups` of (time s, amplitude) points, each spike a row of its sorting.
pub fn amplitude(groups: Vec<XyGroup>, y_label: &str) -> Option<Chart> {
    scatter(groups, 1.2, "time (s)", y_label)
}
