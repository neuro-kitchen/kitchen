//! What a colour means. Whoever draws turns it into a colour of its theme ([`crate::Palette`]).

use kitchen_scene::InstanceKey;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Ink {
    /// An instance's colour (a unit, a ROI, a body part): the same everywhere it is drawn.
    Instance(InstanceKey),
    /// Things of no listed instance (unsorted spikes).
    Unsorted,
    /// The probe's channels, the plot's grid.
    Grid,
    /// The axis text colour (medians, means over coloured marks).
    Text,
    /// The `i`-th series colour (groups without instances: conditions, channels).
    Series(usize),
    /// An exact colour, `0xRRGGBB` (a class the user coloured).
    Rgb(u32),
}

impl Ink {
    /// Instance `k`'s ink.
    pub fn instance(k: u64) -> Self {
        Ink::Instance(InstanceKey(k))
    }
}
