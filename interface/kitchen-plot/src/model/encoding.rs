//! Which columns of a table a chart draws, and how it follows time: what a view keeps to build
//! its chart again when the data or the clock changes.

use kitchen_time::TimeBinding;
use serde::{Deserialize, Serialize};

/// A visual channel and the column it shows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Channel {
    pub column: String,
    /// The axis name with its unit ("amplitude (µV)"); the column's name when empty.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub label: String,
}

impl Channel {
    pub fn new(column: impl Into<String>) -> Self {
        Self { column: column.into(), label: String::new() }
    }

    pub fn labelled(column: impl Into<String>, label: impl Into<String>) -> Self {
        Self { column: column.into(), label: label.into() }
    }

    /// The axis name.
    pub fn title(&self) -> &str {
        if self.label.is_empty() { &self.column } else { &self.label }
    }
}

/// x, y, the colour (by instance) and the size of marks, and the time binding.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Encoding {
    pub x: Channel,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub y: Option<Channel>,
    /// The column of each row's instance (a unit, a body part): its colour.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<Channel>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<Channel>,
    /// What part of time the chart shows (none: every row).
    #[serde(default = "TimeBinding::fixed")]
    pub time: TimeBinding,
}

impl Encoding {
    /// `x` against `y`, every row.
    pub fn xy(x: Channel, y: Channel) -> Self {
        Self { x, y: Some(y), color: None, size: None, time: TimeBinding::fixed() }
    }

    /// One column (a histogram, a KDE).
    pub fn one(x: Channel) -> Self {
        Self { x, y: None, color: None, size: None, time: TimeBinding::fixed() }
    }

    pub fn colored_by(mut self, color: Channel) -> Self {
        self.color = Some(color);
        self
    }

    pub fn with_time(mut self, time: TimeBinding) -> Self {
        self.time = time;
        self
    }
}
