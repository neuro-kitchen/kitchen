//! The scene manifest's JSON Schema, generated from the types into `standard/schemas/scene.json`
//! (as kitchen-contract's). Regenerate: `UPDATE_SCHEMAS=1 cargo xtask test -- schema::`.

use std::path::PathBuf;

use kitchen_scene::Scene;
use schemars::schema_for;

fn sorted(value: serde_json::Value) -> serde_json::Value {
    use serde_json::Value;
    match value {
        Value::Object(map) => {
            let mut entries: Vec<(String, Value)> = map.into_iter().map(|(k, v)| (k, sorted(v))).collect();
            entries.sort_by(|a, b| a.0.cmp(&b.0));
            Value::Object(entries.into_iter().collect())
        }
        Value::Array(items) => Value::Array(items.into_iter().map(sorted).collect()),
        other => other,
    }
}

#[test]
fn the_committed_scene_schema_is_current() {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../standard/schemas/scene.json");
    let schema = sorted(serde_json::to_value(schema_for!(Scene)).unwrap());
    if std::env::var_os("UPDATE_SCHEMAS").is_some() {
        std::fs::write(&path, serde_json::to_string_pretty(&schema).unwrap() + "\n").unwrap();
    }
    let committed: Option<serde_json::Value> =
        std::fs::read_to_string(&path).ok().and_then(|t| serde_json::from_str(&t).ok());
    assert_eq!(committed.map(sorted), Some(schema), "{} is stale: run with UPDATE_SCHEMAS=1", path.display());
}
