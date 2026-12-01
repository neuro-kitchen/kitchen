//! What a node card shows of its operation's parameters ([`CardStyle::Params`](crate::CardStyle)),
//! and how a dragged number steps. Plain functions of an op's [`ParamSpec`]s and a node's values:
//! the canvas draws them.

use std::collections::BTreeMap;

use kitchen_contract::{ParamKind, ParamSpec, ParamValue};
use kitchen_ui::param_editor::{label_of, trim_number};

/// Rows a card shows; the rest are counted ("+2 more") and edited in the inspector.
pub const ROWS_MAX: usize = 4;

/// One row of a node card: a parameter and its value now.
#[derive(Clone, Debug, PartialEq)]
pub struct CardRow {
    /// The parameter's spec.
    pub spec: ParamSpec,
    /// Its label ("Cutoff (Hz)").
    pub label: String,
    /// Its value now (the node's, else the default).
    pub value: ParamValue,
}

impl CardRow {
    /// The value as the card shows it.
    pub fn shown(&self) -> String {
        shown(&self.value, &self.spec.kind)
    }

    /// Whether it is a number dragged to step it.
    pub fn is_number(&self) -> bool {
        matches!(self.spec.kind, ParamKind::Number { .. } | ParamKind::Integer { .. })
    }
}

/// `value` as a card shows it (a choice by its label, a switch as on / off).
pub fn shown(value: &ParamValue, kind: &ParamKind) -> String {
    match (value, kind) {
        (ParamValue::Number(v), ParamKind::Number { unit: Some(u), .. }) => format!("{} {u}", trim_number(*v)),
        (ParamValue::Number(v), _) => trim_number(*v),
        (ParamValue::Integer(v), _) => v.to_string(),
        (ParamValue::Switch(b), _) => if *b { "on" } else { "off" }.to_string(),
        (ParamValue::Text(t), ParamKind::Choice { .. }) => label_of(t),
        (ParamValue::Text(t), _) => t.clone(),
    }
}

/// The rows of a node with `values` of an op with `specs`: numbers first, then choices, switches
/// and text, each in the op's order.
pub fn card_rows(specs: &[ParamSpec], values: &BTreeMap<String, ParamValue>) -> Vec<CardRow> {
    let mut rows: Vec<CardRow> = specs
        .iter()
        .map(|s| CardRow {
            spec: s.clone(),
            label: label_of(&s.name),
            value: values.get(&s.name).cloned().unwrap_or_else(|| s.default.clone()),
        })
        .collect();
    rows.sort_by_key(|r| match r.spec.kind {
        ParamKind::Number { .. } | ParamKind::Integer { .. } => 0,
        ParamKind::Choice { .. } => 1,
        ParamKind::Switch => 2,
        ParamKind::Text => 3,
    });
    rows
}

/// How many rows a card of `rows` parameters shows, with the "+N more" line counted as a row.
pub fn shown_rows(rows: usize) -> usize {
    rows.min(ROWS_MAX) + usize::from(rows > ROWS_MAX)
}

/// One drag step of `value` (of `kind`) in direction `dir` (−1 or +1), kept in the parameter's
/// range. Whole numbers step by one. Other numbers step by a hundredth of their range when it is
/// bounded on both sides (0–1 by 0.01, 0–20 000 Hz by 200), else by a tenth of their order of
/// magnitude (300 → 10, 6000 → 100, 0.5 → 0.01); the result is the next multiple of the step.
pub fn stepped(value: &ParamValue, kind: &ParamKind, dir: f32) -> Option<ParamValue> {
    let dir = if dir < 0.0 { -1.0 } else { 1.0 };
    match (kind, value) {
        (ParamKind::Integer { min, max }, ParamValue::Integer(v)) => {
            let next = v + dir as i64;
            Some(ParamValue::Integer(next.clamp(min.unwrap_or(i64::MIN), max.unwrap_or(i64::MAX))))
        }
        (ParamKind::Number { min, max, .. }, ParamValue::Number(v)) => {
            let step = match (min, max) {
                (Some(lo), Some(hi)) if hi > lo => nice((hi - lo) / 100.0),
                _ => magnitude_step(*v),
            };
            // The next multiple of the step in that direction (300 → 400 by 200, 400 → 600)
            let q = v / step;
            let next = if dir > 0.0 { ((q + 1e-6).floor() + 1.0) * step } else { ((q - 1e-6).ceil() - 1.0) * step };
            let next = next.clamp(min.unwrap_or(f64::NEG_INFINITY), max.unwrap_or(f64::INFINITY));
            // Rounding noise (0.30000000000000004) off
            Some(ParamValue::Number((next * 1e9).round() / 1e9))
        }
        // A number stored as a whole one (a pipeline file written by hand)
        (ParamKind::Number { .. }, ParamValue::Integer(v)) => stepped(&ParamValue::Number(*v as f64), kind, dir as f32),
        _ => None,
    }
}

/// A tenth of `value`'s order of magnitude (0.1 for zero).
fn magnitude_step(value: f64) -> f64 {
    let a = value.abs();
    if a < 1e-9 { 0.1 } else { 10f64.powf(a.log10().floor() - 1.0) }
}

/// `step` rounded to 1, 2 or 5 times a power of ten.
fn nice(step: f64) -> f64 {
    if step <= 0.0 {
        return 0.1;
    }
    let p = 10f64.powf(step.log10().floor());
    let m = step / p;
    let m = if m < 1.5 {
        1.0
    } else if m < 3.5 {
        2.0
    } else if m < 7.5 {
        5.0
    } else {
        10.0
    };
    m * p
}

/// What `text` typed into a number row means: a value of `kind` in its range, or why not.
pub fn parse_typed(text: &str, kind: &ParamKind) -> Result<ParamValue, String> {
    let t = text.trim();
    match kind {
        ParamKind::Integer { min, max } => match t.parse::<f64>() {
            Ok(v) => {
                let v = v.round() as i64;
                if min.is_some_and(|m| v < m) || max.is_some_and(|m| v > m) {
                    Err(format!("{v} is outside the allowed range"))
                } else {
                    Ok(ParamValue::Integer(v))
                }
            }
            Err(_) => Err(format!("{t:?} is not a number")),
        },
        ParamKind::Number { min, max, .. } => match t.parse::<f64>() {
            Ok(v) if min.is_some_and(|m| v < m) || max.is_some_and(|m| v > m) => Err(format!(
                "{v} is outside {}–{}",
                min.map(trim_number).unwrap_or("…".into()),
                max.map(trim_number).unwrap_or("…".into())
            )),
            Ok(v) => Ok(ParamValue::Number(v)),
            Err(_) => Err(format!("{t:?} is not a number")),
        },
        _ => Ok(ParamValue::Text(text.to_string())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn number(min: Option<f64>, max: Option<f64>) -> ParamKind {
        ParamKind::Number { min, max, unit: None }
    }

    #[test]
    fn numbers_step_by_their_range_or_their_size_and_stay_in_range() {
        let hz = number(Some(0.0), Some(20_000.0));
        assert_eq!(stepped(&ParamValue::Number(400.0), &hz, 1.0), Some(ParamValue::Number(600.0)));
        assert_eq!(
            stepped(&ParamValue::Number(0.0), &hz, -1.0),
            Some(ParamValue::Number(0.0)),
            "not below its minimum"
        );
        let open = number(None, None);
        assert_eq!(stepped(&ParamValue::Number(300.0), &open, 1.0), Some(ParamValue::Number(310.0)));
        assert_eq!(stepped(&ParamValue::Number(6000.0), &open, -1.0), Some(ParamValue::Number(5900.0)));
        assert_eq!(stepped(&ParamValue::Number(0.5), &open, 1.0), Some(ParamValue::Number(0.51)));
        let fraction = number(Some(0.0), Some(1.0));
        assert_eq!(stepped(&ParamValue::Number(0.3), &fraction, 1.0), Some(ParamValue::Number(0.31)));
        let order = ParamKind::Integer { min: Some(1), max: Some(10) };
        assert_eq!(stepped(&ParamValue::Integer(10), &order, 1.0), Some(ParamValue::Integer(10)));
        assert_eq!(stepped(&ParamValue::Integer(4), &order, -1.0), Some(ParamValue::Integer(3)));
        assert_eq!(stepped(&ParamValue::Switch(true), &ParamKind::Switch, 1.0), None);
    }

    #[test]
    fn rows_put_numbers_first_and_show_their_values() {
        let specs = vec![
            ParamSpec::choice("band", &["bandpass", "highpass"]),
            ParamSpec::number("low", 300.0),
            ParamSpec::integer("order", 5),
            ParamSpec::switch("zero_phase", true),
        ];
        let mut values = BTreeMap::new();
        values.insert("low".to_string(), ParamValue::Number(250.0));
        let rows = card_rows(&specs, &values);
        let names: Vec<&str> = rows.iter().map(|r| r.spec.name.as_str()).collect();
        assert_eq!(names, ["low", "order", "band", "zero_phase"]);
        assert_eq!(rows[0].shown(), "250");
        assert_eq!(rows[1].shown(), "5", "the default when the node gives none");
        assert_eq!(rows[3].shown(), "on");
        assert_eq!(shown_rows(6), ROWS_MAX + 1);
        assert_eq!(shown_rows(2), 2);
    }

    #[test]
    fn typed_numbers_are_checked_against_their_range() {
        let hz = number(Some(0.0), Some(100.0));
        assert_eq!(parse_typed(" 42 ", &hz), Ok(ParamValue::Number(42.0)));
        assert!(parse_typed("400", &hz).is_err());
        assert!(parse_typed("fast", &hz).is_err());
        assert_eq!(parse_typed("3.6", &ParamKind::Integer { min: None, max: None }), Ok(ParamValue::Integer(4)));
    }
}
