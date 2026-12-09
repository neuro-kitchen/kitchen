//! One chart: its layers, axis names, and the extent of its data.

use serde::{Deserialize, Serialize};

use super::layer::Layer;

/// Layers in the data's units, the axis names (with units), the full extent of the data.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Chart {
    pub layers: Vec<Layer>,
    pub x_label: String,
    pub y_label: String,
    pub x: (f32, f32),
    pub y: (f32, f32),
    /// The y range follows what is visible (histograms: from 0 to the tallest visible bar).
    #[serde(default)]
    pub y_fit: bool,
    /// A title drawn in the cell (grid cells: the pair of units, the channel).
    #[serde(default)]
    pub title: String,
    /// Categories at x = 0, 1, 2… (bars, boxes, violins): their names, under the axis.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub x_categories: Vec<String>,
}

/// How much a chart's range is widened past its data on each side.
pub const PAD: f32 = 0.06;

impl Chart {
    /// `layers` with their extent padded by [`PAD`]; `None` when no layer has a finite value.
    pub fn of(layers: Vec<Layer>, x_label: impl Into<String>, y_label: impl Into<String>) -> Option<Self> {
        let (x, y) = extent(&layers)?;
        let (x, y) = (pad(x, PAD), pad(y, PAD));
        Some(Self {
            layers,
            x_label: x_label.into(),
            y_label: y_label.into(),
            x,
            y,
            y_fit: false,
            title: String::new(),
            x_categories: Vec::new(),
        })
    }

    /// `layers` over a given extent (a view that must not jump while its layers change).
    pub fn with_extent(
        layers: Vec<Layer>,
        x: (f32, f32),
        y: (f32, f32),
        x_label: impl Into<String>,
        y_label: impl Into<String>,
    ) -> Self {
        Self {
            layers,
            x_label: x_label.into(),
            y_label: y_label.into(),
            x,
            y,
            y_fit: false,
            title: String::new(),
            x_categories: Vec::new(),
        }
    }

    pub fn titled(mut self, title: impl Into<String>) -> Self {
        self.title = title.into();
        self
    }

    /// y from 0 (counts, densities, rates): the range starts at zero, not below it.
    pub fn from_zero(mut self) -> Self {
        self.y.0 = 0.0;
        self
    }

    pub fn fit_y(mut self) -> Self {
        self.y_fit = true;
        self
    }

    pub fn with_categories(mut self, names: Vec<String>) -> Self {
        if !names.is_empty() {
            self.x = (-0.6, names.len() as f32 - 0.4);
        }
        self.x_categories = names;
        self
    }
}

/// The x and y extent of every finite value of `layers`.
pub fn extent(layers: &[Layer]) -> Option<((f32, f32), (f32, f32))> {
    let mut acc: Option<((f32, f32), (f32, f32))> = None;
    for l in layers {
        if let Some((x, y)) = l.extent() {
            acc = Some(match acc {
                None => (x, y),
                Some((ax, ay)) => ((ax.0.min(x.0), ax.1.max(x.1)), (ay.0.min(y.0), ay.1.max(y.1))),
            });
        }
    }
    acc
}

/// `r` widened by `frac` of its span on each side (a zero span by a small width).
pub fn pad(r: (f32, f32), frac: f32) -> (f32, f32) {
    let p = (r.1 - r.0).abs().max(1e-6) * frac;
    (r.0 - p, r.1 + p)
}
