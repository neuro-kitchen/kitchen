//! Whether a chart bound to time is built again when the clock moves.

use kitchen_time::{ClockState, TimeBinding};

/// A static chart never; one at the cursor or in a window whenever what it shows changed.
pub fn needs_rebuild(binding: &TimeBinding, before: &ClockState, now: &ClockState) -> bool {
    binding.needs_update(before, now)
}
