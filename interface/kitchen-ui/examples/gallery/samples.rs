//! Sample data and models for the kitchen-ui gallery.

#![allow(dead_code)]

use gpui_kit::{Hsla, SharedString};
use kitchen_table::{Column, TableData};
use kitchen_ui::chat::{ChatMessage, ToolCall};
use kitchen_ui::diff::{CONTEXT, Diff};
use kitchen_ui::theme::color;
use kitchen_ui::{Look, Palette, Params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// A band filter, standing in for an app's op in the parameter editor.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DemoFilter {
    pub band: String,
    pub cutoff: Vec<f64>,
    pub order: u32,
    pub zero_phase: bool,
    pub taps: Vec<f64>,
}

impl Default for DemoFilter {
    fn default() -> Self {
        DemoFilter {
            band: "bandpass".into(),
            cutoff: vec![300.0, 6000.0],
            order: 4,
            zero_phase: true,
            taps: vec![0.1, 0.2, 0.4, 0.2, 0.1],
        }
    }
}

impl Params for DemoFilter {
    fn choices(field: &str) -> Option<&'static [&'static str]> {
        (field == "band").then_some(&["lowpass", "highpass", "bandpass"][..])
    }

    fn element_label(field: &str, len: usize, i: usize) -> String {
        match (field, len, i) {
            ("cutoff", 2, 0) => "Low (Hz)".into(),
            ("cutoff", 2, 1) => "High (Hz)".into(),
            ("cutoff", _, _) => "Cutoff (Hz)".into(),
            _ => format!("{} {}", kitchen_ui::param_editor::label_of(field), i + 1),
        }
    }

    fn on_choice(value: &mut Value, field: &str, choice: &str) {
        if field != "band" {
            return;
        }
        let cut: Vec<f64> =
            value["cutoff"].as_array().map(|a| a.iter().filter_map(Value::as_f64).collect()).unwrap_or_default();
        let (lo, hi) = (cut.first().copied().unwrap_or(300.0), cut.last().copied().unwrap_or(6000.0));
        value["cutoff"] = match choice {
            "lowpass" => json!([hi]),
            "highpass" => json!([lo]),
            _ if cut.len() == 2 => json!(cut),
            _ => json!([lo, if hi > lo { hi } else { lo * 10.0 }]),
        };
    }
}

/// A morning at the app, as the timeline's activity log would hold it: the person, an agent,
/// jobs and the workspace in focus. Returns the activities and the time it ends.
pub fn timeline_sample() -> (Vec<kitchen_ui::timeline::Activity>, f64) {
    use kitchen_ui::timeline::Activity;
    // 09:00 local time, today
    let nine = jiff::ZonedDateTime::now()
        .with()
        .hour(9)
        .minute(0)
        .second(0)
        .subsec_nanosecond(0)
        .build()
        .map(|z| z.timestamp().as_second() as f64)
        .unwrap_or(0.0);
    let at = |min: f64| nine + min * 60.0;
    let act = |m: f64, lane: &str, kind: &str, title: &str, detail: &str, source: &str, assets: &[&str]| Activity {
        start: at(m),
        end: at(m),
        lane: lane.to_string().into(),
        kind: kind.to_string().into(),
        title: title.to_string().into(),
        detail: detail.to_string().into(),
        source: source.to_string().into(),
        assets: assets.iter().map(|a| a.to_string().into()).collect(),
        by: "Ada".into(),
    };
    let span = |m0: f64, m1: f64, lane: &str, kind: &str, title: &str| Activity {
        start: at(m0),
        end: at(m1),
        lane: lane.to_string().into(),
        kind: kind.to_string().into(),
        title: title.to_string().into(),
        ..Default::default()
    };
    let mut items = vec![
        span(0.0, 25.0, "Focus", "Explore", "In Explore"),
        span(25.0, 70.0, "Focus", "Pipeline", "In Pipeline"),
        span(70.0, 150.0, "Focus", "Analyze", "In Analyze"),
        span(150.0, 180.0, "Focus", "Agents", "In Agents"),
        span(31.0, 44.0, "Jobs", "histology", "Finding cells"),
        span(96.0, 101.0, "Jobs", "export", "Exporting"),
    ];
    for k in 0..9 {
        items.push(act(
            1.0 + k as f64 * 2.0,
            "You",
            "File",
            if k == 0 { "Open image or OME-Zarr…" } else { "Show an image" },
            "file.open {\"path\": \"slides/case-12.ome.zarr\"}",
            "Explore · menu",
            &[],
        ));
    }
    for k in 0..14 {
        items.push(act(
            26.0 + k as f64 * 3.0,
            "You",
            "Filter",
            ["Gaussian blur", "Median", "Threshold"][k % 3],
            "process.op.gaussian_blur {\"node\": true}",
            "Pipeline · search",
            &[],
        ));
    }
    items.push(act(
        30.0,
        "You",
        "Analyze",
        "Find cells",
        "hist.find_cells  → {\"cells\": 2539}",
        "Pipeline · menu",
        &["cells.parquet", "nuclei labels"],
    ));
    for k in 0..12 {
        items.push(act(
            72.0 + k as f64 * 5.0,
            "You",
            "Analyze",
            ["Show in the table", "Add a plot", "Export CSV…"][k % 3],
            "analyze.show {\"what\": \"cells\"}",
            "Analyze · menu",
            if k % 3 == 2 { &["table.csv"] } else { &[] },
        ));
    }
    items.push(act(
        100.0,
        "You",
        "File",
        "Export cell measurements",
        "file.export_cells",
        "Analyze · key",
        &["case-12.ome.zarr/lumen/cells.parquet", "provenance.json"],
    ));
    for k in 0..10 {
        items.push(act(
            152.0 + k as f64 * 2.5,
            "Agent",
            ["Analyze", "Filter", "Analyze"][k % 3],
            ["Find cells", "Gaussian blur", "Density map"][k % 3],
            "hist.find_cells {\"model\": \"stardist-he\"}",
            "Agents · agent",
            if k == 9 { &["session.json"] } else { &[] },
        ));
    }
    (items, at(180.0))
}

/// A Rust snippet with a type error on line 6.
pub const RUST_SAMPLE: &str = r#"use std::collections::HashMap;

/// Mean intensity of the cells in each class.
fn mean_by_class(cells: &[Cell]) -> HashMap<String, f32> {
    let mut sums: HashMap<String, (f32, usize)> = HashMap::new();
    let total: f32 = cells.len();
    for c in cells {
        let e = sums.entry(c.class.clone()).or_default();
        e.0 += c.intensity;
        e.1 += 1;
    }
    sums.into_iter().map(|(k, (s, n))| (k, s / n as f32)).collect()
}
"#;

/// An editable Python script.
pub const PYTHON_SAMPLE: &str = r#"def find_cells(image, threshold=0.5):
    """Labels the nuclei of an H&E image."""
    mask = image.hematoxylin() > threshold
    labels = label(mask)
    return [c for c in regions(labels) if c.area > 20]
"#;

/// Notes in light markdown.
pub const NOTES_SAMPLE: &str = r#"## Cell finding

The cells were found with `hist.find_cells` on **slide-01**, then classified:

- `tumor`: 1,204 cells
- `stroma`: 1,508 cells

```rust
let cells = hist::find_cells(&image, Model::StarDist)?;
```
"#;

/// A project's session before and after an agent's run: reordered keys, a changed threshold, a
/// new step, more cells.
pub fn session_sample() -> (String, String) {
    let display = json!({"brightness": 0.0, "contrast": 1.0, "gamma": 1.0, "channels": ["hematoxylin", "eosin", "residual"], "lut": "grays", "invert": false, "zoom": 0.5, "x": 1200, "y": 860});
    let old = json!({
        "version": 2,
        "image": "slide-01.ome.tiff",
        "display": display.clone(),
        "steps": [{"op": "hist.find_cells", "model": "stardist-he", "threshold": 0.5}],
        "cells": (0..2539).collect::<Vec<_>>(),
        "classes": ["tumor", "stroma"],
        "notes": "first pass",
    });
    let new = json!({
        "notes": "first pass",
        "classes": ["tumor", "stroma"],
        "cells": (0..2712).collect::<Vec<_>>(),
        "steps": [
            {"threshold": 0.45, "model": "stardist-he", "op": "hist.find_cells"},
            {"op": "hist.classify", "classes": ["tumor", "stroma"]},
        ],
        "display": display,
        "image": "slide-01.ome.tiff",
        "version": 2,
    });
    (serde_json::to_string_pretty(&old).unwrap_or_default(), serde_json::to_string_pretty(&new).unwrap_or_default())
}

/// Snapshot diffs of `PYTHON_SAMPLE`: 0 = Base, 1 = Agent Turn 1, 2 = Working Tree.
pub fn script_snapshot_diff(snapshot: usize) -> Diff {
    let target = match snapshot {
        0 => PYTHON_SAMPLE.to_string(),
        1 => PYTHON_SAMPLE.replace("threshold=0.5", "threshold=0.45"),
        _ => PYTHON_SAMPLE
            .replace("threshold=0.5", "threshold=0.45")
            .replace("c.area > 20", "c.area > 30 and c.solidity > 0.8"),
    };
    Diff::code(PYTHON_SAMPLE, &target, CONTEXT)
}

/// A short conversation with a tool call.
pub fn conversation_sample() -> Vec<ChatMessage> {
    vec![
        ChatMessage::User { text: "Find the cells in this slide and count them by class.".into() },
        ChatMessage::Agent { text: "I'll run the cell finder with the StarDist model first.".into() },
        ChatMessage::Tool(
            ToolCall::new("hist.find_cells", json!({"image": "slide-01", "model": "stardist-he", "threshold": 0.45}))
                .finished(json!({"cells": 2539, "seconds": 4.2, "layer": "cells"}), "2,539 cells"),
        ),
        ChatMessage::Agent { text: "Found **2,539 cells**. By class:\n\n- `tumor`: 1,204\n- `stroma`: 1,335".into() },
    ]
}

/// The look the gallery opens with.
pub fn initial_look(light: bool) -> Look {
    Look::new(Palette::LIME).with_dark(!light)
}

/// Units in the sample sorting.
pub const UNITS: usize = 279;

/// A unit's colour in the plots (and its row mark).
pub fn unit_color(u: usize) -> Hsla {
    color::data(u % 6)
}

/// A unit's made-up features: its label, channel, firing rate (Hz), amplitude (µV) and ISI
/// violations (%), the same every run.
pub fn unit_features(u: usize) -> (&'static str, f64, f64, f64, f64) {
    // A small hash, so the sample needs no random-number crate
    let h = |k: u64| {
        let mut x = (u as u64 + 1).wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ k.wrapping_mul(0xbf58_476d_1ce4_e5b9);
        x ^= x >> 31;
        x = x.wrapping_mul(0x94d0_49bb_1331_11eb);
        (x >> 11) as f64 / (1u64 << 53) as f64
    };
    let label = match h(1) {
        x if x < 0.55 => "good",
        x if x < 0.85 => "mua",
        _ => "noise",
    };
    let channel = (h(2) * 384.).floor();
    let rate = 0.2 + h(3).powi(2) * 40.;
    let amplitude = 30. + h(4) * 220.;
    let isi = if label == "good" { h(5) * 0.5 } else { h(5) * 6. };
    (label, channel, rate, amplitude, isi)
}

/// The sample sorting's units as a table.
pub fn units_sample() -> TableData {
    let f: Vec<_> = (0..UNITS).map(unit_features).collect();
    TableData::new(
        "units",
        vec![
            Column::numbers("unit", (0..UNITS).map(|u| Some(u as f64)).collect()),
            Column::text("label", f.iter().map(|x| Some(SharedString::from(x.0))).collect()),
            Column::numbers("channel", f.iter().map(|x| Some(x.1)).collect()),
            Column::numbers("rate", f.iter().map(|x| Some(x.2)).collect()).unit("Hz"),
            Column::numbers("amplitude", f.iter().map(|x| Some(x.3)).collect()).unit("µV").bar(),
            Column::numbers("ISI violations", f.iter().map(|x| (x.0 != "noise").then_some(x.4)).collect()).unit("%"),
        ],
    )
}

/// The units most like `unit` (by channel and amplitude), best first, with their similarity
/// from 0 to 1.
pub fn similar_units(unit: usize, count: usize) -> Vec<(usize, f64)> {
    let (_, ch, _, amp, _) = unit_features(unit);
    let mut all: Vec<(usize, f64)> = (0..UNITS)
        .filter(|&u| u != unit)
        .map(|u| {
            let (_, c, _, a, _) = unit_features(u);
            (u, (-((c - ch).abs() / 24.) - ((a - amp).abs() / 60.)).exp())
        })
        .collect();
    all.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
    all.truncate(count);
    all
}
