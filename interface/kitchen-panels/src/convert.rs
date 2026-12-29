//! JSON as the script engine passes it, and back. A script has one kind of number: whole ones
//! become JSON's integers, which is what a revision or an id is read as.

use gpui_shell::HostValue;
use serde_json::{Map, Number, Value};

/// Whole numbers up to here are exact in a script.
const EXACT: f64 = 9_007_199_254_740_992.;

pub(crate) fn to_json(value: &HostValue) -> Value {
    match value {
        HostValue::Null => Value::Null,
        HostValue::Bool(b) => Value::Bool(*b),
        HostValue::Number(n) if n.fract() == 0. && n.abs() <= EXACT => Value::Number((*n as i64).into()),
        // Not a number, infinity: JSON has none
        HostValue::Number(n) => Number::from_f64(*n).map_or(Value::Null, Value::Number),
        HostValue::Str(s) => Value::String(s.clone()),
        HostValue::Array(items) => Value::Array(items.iter().map(to_json).collect()),
        HostValue::Object(fields) => {
            Value::Object(fields.iter().map(|(k, v)| (k.clone(), to_json(v))).collect::<Map<_, _>>())
        }
    }
}

pub(crate) fn from_json(value: Value) -> HostValue {
    match value {
        Value::Null => HostValue::Null,
        Value::Bool(b) => HostValue::Bool(b),
        Value::Number(n) => n.as_f64().map_or(HostValue::Null, HostValue::Number),
        Value::String(s) => HostValue::Str(s),
        Value::Array(items) => HostValue::Array(items.into_iter().map(from_json).collect()),
        Value::Object(fields) => HostValue::Object(fields.into_iter().map(|(k, v)| (k, from_json(v))).collect()),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn json_goes_through_a_script_and_back() {
        let value = json!({ "ids": [1, 2, -3], "rate": 2.5, "name": "a", "none": null, "on": true });
        assert_eq!(to_json(&from_json(value.clone())), value);
        assert_eq!(to_json(&HostValue::Number(3.)).as_u64(), Some(3), "a revision is a whole number");
        assert_eq!(to_json(&HostValue::Number(f64::NAN)), Value::Null);
    }
}
