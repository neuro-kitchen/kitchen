//! An app's JSON Schemas as MCP takes them: a tool's arguments are one JSON object, whose schema
//! holds its definitions at its root.

use serde_json::{Map, Value, json};

/// How a call's body is made from a tool's arguments.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Body {
    /// The arguments are the body.
    Whole,
    /// The body is the argument `body`: it is not an object, or its schema is a choice, which
    /// agents' tools do not take at the root.
    Under,
    /// The call takes nothing.
    Nothing,
}

impl Body {
    /// The body in `arguments`.
    pub(crate) fn of(self, mut arguments: Value) -> Result<Value, String> {
        match self {
            Self::Whole => Ok(arguments),
            Self::Nothing => Ok(Value::Null),
            Self::Under => arguments.get_mut("body").map(Value::take).ok_or_else(|| "`body` is missing".into()),
        }
    }
}

/// The object schema of `properties`, of which `required` must be given.
pub(crate) fn object(properties: Value, required: &[&str]) -> Value {
    json!({ "type": "object", "properties": properties, "required": required, "additionalProperties": false })
}

/// The schema of a tool that makes a call whose body is as `takes` says.
pub(crate) fn arguments(takes: &Value) -> (Value, Body) {
    let kind = takes.get("type").and_then(Value::as_str);
    if kind == Some("null") {
        return (object(json!({}), &[]), Body::Nothing);
    }
    let choice = ["oneOf", "anyOf", "allOf", "$ref"].iter().any(|k| takes.get(k).is_some());
    if kind == Some("object") && !choice {
        let (mut schema, definitions) = placed(takes, "#");
        define(&mut schema, definitions);
        if let Some(schema) = schema.as_object_mut() {
            schema.entry("properties").or_insert_with(|| json!({}));
        }
        return (schema, Body::Whole);
    }
    let (body, definitions) = placed(takes, "#/properties/body");
    let mut schema = object(json!({ "body": body }), &["body"]);
    define(&mut schema, definitions);
    (schema, Body::Under)
}

/// `schema` as a part of a larger one, at `at`, and the definitions to put at that one's root.
pub(crate) fn placed(schema: &Value, at: &str) -> (Value, Map<String, Value>) {
    let mut schema = schema.clone();
    let mut definitions = Map::new();
    if let Some(fields) = schema.as_object_mut() {
        fields.remove("$schema");
        for name in ["$defs", "definitions"] {
            definitions.extend(fields.remove(name).map(|d| (name.to_string(), d)));
        }
    }
    point(&mut schema, at);
    for d in definitions.values_mut() {
        point(d, at);
    }
    (schema, definitions)
}

/// Puts `definitions` at the root of `schema`.
pub(crate) fn define(schema: &mut Value, definitions: Map<String, Value>) {
    if let Some(fields) = schema.as_object_mut() {
        fields.extend(definitions);
    }
}

/// The references to the schema's own root, or into it, lead to `at` now; those to a definition stay.
fn point(schema: &mut Value, at: &str) {
    match schema {
        Value::Object(fields) => {
            for (key, value) in fields {
                if key != "$ref" {
                    point(value, at);
                } else if let Value::String(to) = value {
                    let defined = to.starts_with("#/$defs/") || to.starts_with("#/definitions/");
                    if let (false, Some(rest)) = (defined, to.strip_prefix('#')) {
                        *to = format!("{at}{rest}");
                    }
                }
            }
        }
        Value::Array(items) => items.iter_mut().for_each(|i| point(i, at)),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_object_is_the_arguments_and_anything_else_is_under_body() {
        let (schema, body) = arguments(&json!({ "$schema": "x", "type": "object", "$defs": { "A": {} } }));
        assert_eq!(
            (schema["$defs"].clone(), schema["properties"].clone(), body),
            (json!({ "A": {} }), json!({}), Body::Whole)
        );
        assert!(schema.get("$schema").is_none());
        assert_eq!(body.of(json!({ "x": 1 })), Ok(json!({ "x": 1 })));

        for takes in [json!({}), json!(true), json!({ "type": "object", "oneOf": [] }), json!({ "type": "string" })] {
            let (schema, body) = arguments(&takes);
            assert_eq!((schema["type"].as_str(), body), (Some("object"), Body::Under), "{takes}");
            assert_eq!(schema["properties"]["body"], takes);
            assert_eq!(body.of(json!({ "body": [1] })), Ok(json!([1])));
            assert!(body.of(json!({})).is_err() && body.of(Value::Null).is_err());
        }
        let (schema, body) = arguments(&json!({ "type": "null" }));
        assert_eq!((schema["properties"].clone(), body.of(json!({}))), (json!({}), Ok(Value::Null)));
    }

    #[test]
    fn references_still_lead_where_they_did() {
        let edit = json!({
            "oneOf": [{ "$ref": "#/$defs/Merge" }, { "$ref": "#/properties/x" }],
            "$defs": { "Merge": { "items": { "$ref": "#" } } },
        });
        let (placed, definitions) = placed(&edit, "#/properties/edits/items");
        assert_eq!(placed["oneOf"][0]["$ref"], "#/$defs/Merge");
        assert_eq!(placed["oneOf"][1]["$ref"], "#/properties/edits/items/properties/x");
        assert_eq!(definitions["$defs"]["Merge"]["items"]["$ref"], "#/properties/edits/items");
    }
}
