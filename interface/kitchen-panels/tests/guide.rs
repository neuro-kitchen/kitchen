//! The guide says what the code does: its example is the one `new` makes, and every function, field
//! and call is in it. And a new panel passes its own check.
#![cfg(not(target_family = "wasm"))]

use std::path::Path;

use kitchen_panels::{DECLARATIONS, MAIN, MANIFEST, Manifest, check, new_panel};

fn guide() -> String {
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/src/content/docs/apps/panels.md");
    std::fs::read_to_string(file).unwrap()
}

#[test]
fn the_guide_has_the_example_whole() {
    let guide = guide();
    assert!(guide.contains(include_str!("../example/main.js")));
    assert!(guide.contains(include_str!("../example/panel.json")));
}

#[test]
fn the_guide_names_every_function_and_field() {
    let guide = guide();
    let functions = DECLARATIONS.lines().filter_map(|l| l.strip_prefix("export function ")?.split('(').next());
    for function in functions {
        assert!(guide.contains(&format!("`{function}(")), "{function} is not in the guide");
    }
    for field in Manifest::schema()["properties"].as_object().unwrap().keys() {
        assert!(guide.contains(&format!("| `{field}` |")), "{field} is not in the guide");
    }
}

#[test]
fn a_new_panel_has_its_name_and_nothing_wrong() {
    let root = std::env::temp_dir().join(format!("kitchen-panels-new-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let made = new_panel(&root, "spike-times").unwrap();
    let report = check(&made, None);
    assert!(report.problems.is_empty(), "{:?}", report.problems);
    let manifest = report.manifest.unwrap();
    assert_eq!((manifest.id.as_str(), manifest.title.as_str()), ("spike-times", "Spike times"));
    assert!(made.join(MAIN).is_file() && made.join(MANIFEST).is_file());
    assert!(new_panel(&root, "spike-times").is_err(), "it is there");
    assert!(new_panel(&root, "Spike Times").is_err());
    let _ = std::fs::remove_dir_all(&root);
}
