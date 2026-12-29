use super::*;

#[test]
fn a_project_folder_is_laid_out_and_old_places_are_adopted() {
    let root = std::env::temp_dir().join(format!("kitchen-project-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join("rec.bin"), b"raw").unwrap();
    let p = ProjectLayout::of_data(&root.join("rec.bin"), "dspk");
    assert_eq!(p.session_file(), root.join(".dspk/session.json"));
    assert_eq!(p.result("a.sorting.zarr"), root.join("results/a.sorting.zarr"));
    assert_eq!(p.cached("v.processed.zarr"), root.join(".dspk/cache/v.processed.zarr"));
    assert_eq!(
        ProjectLayout::of_data(&p.cached("v.processed.zarr"), "dspk").root,
        root,
        "a processed view is the project's"
    );
    assert_eq!(
        ProjectLayout::of_data(&p.result("rec.v2.processed.zarr"), "dspk").result("rec.ks4.sorting.zarr"),
        root.join("results/rec.ks4.sorting.zarr"),
        "a result of a result stays in the project (never results/results/)"
    );
    assert!(p.writable());
    p.ensure().unwrap();
    assert_eq!(std::fs::read_to_string(root.join(".dspk/.gitignore")).unwrap(), "# Remade on demand\ncache/\n");
    // The session that sat beside the data moves once
    std::fs::write(root.join("session.json"), b"{}").unwrap();
    assert!(ProjectLayout::adopt(&root.join("session.json"), &p.session_file()).unwrap());
    assert!(!ProjectLayout::adopt(&root.join("session.json"), &p.session_file()).unwrap());
    assert!(p.session_file().is_file() && !root.join("session.json").exists());
    // Results: new place first, old ones still found
    std::fs::create_dir_all(root.join("rec.old.sorting.zarr")).unwrap();
    std::fs::create_dir_all(p.result("rec.new.sorting.zarr")).unwrap();
    let found = p.results_where(|n| n.starts_with("rec.") && n.ends_with(".sorting.zarr"));
    assert_eq!(found, [p.result("rec.new.sorting.zarr"), root.join("rec.old.sorting.zarr")]);
    assert_eq!(p.find_result("rec.old.sorting.zarr"), Some(root.join("rec.old.sorting.zarr")));
    // project.dspk.json beside the data, the file recorded once
    let d = DataFile { path: root.join("rec.bin"), bytes: 3, quick_sha256: None };
    let made = ProjectFile::record_data(&p, d.clone(), "dspk 0.0.15").unwrap();
    assert_eq!(made.data[0].path, PathBuf::from("rec.bin"));
    assert_eq!(ProjectFile::record_data(&p, d, "dspk 0.0.15").unwrap().data.len(), 1);
    assert!(root.join("project.dspk.json").is_file());
    // A library recipe becomes the project's
    let lib = root.join("lib.json");
    std::fs::write(&lib, b"{}").unwrap();
    let ours = ProjectLayout::take_from_library(&lib, &p.recipes_dir()).unwrap();
    assert_eq!(ours, root.join(".dspk/recipes/lib.json"));
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn results_are_listed_relative_and_the_apps_keys_are_kept() {
    let root = std::env::temp_dir().join(format!("kitchen-project-results-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let p = ProjectLayout::new(&root, "lucem");
    // The app's own keys are there first
    std::fs::write(p.project_file(), r#"{"kitchen_project":1,"name":"x","images":[{"id":"img1"}]}"#).unwrap();
    let run = p.result("rec.ks4.sorting.zarr");
    std::fs::create_dir_all(&run).unwrap();
    let r = ResultFile {
        path: run.clone(),
        kind: "sorting".into(),
        from: vec![root.join("rec.bin")],
        made_by: "lucem 0.0.8".into(),
        created_unix: 5,
    };
    let f = ProjectFile::record_result(&p, r.clone(), "lucem 0.0.8").unwrap();
    assert_eq!(f.results[0].path, PathBuf::from("results/rec.ks4.sorting.zarr"));
    assert_eq!(f.results[0].from, [PathBuf::from("rec.bin")]);
    assert_eq!(ProjectFile::record_result(&p, r, "lucem 0.0.8").unwrap().results.len(), 1, "one entry a path");
    let back = ProjectFile::read(&p).unwrap();
    assert_eq!(back.app["images"][0]["id"], "img1", "the app's keys survive kitchen's write");
    assert_eq!(back.results_of(&p, "sorting"), std::slice::from_ref(&run));
    assert!(back.results_of(&p, "table").is_empty());
    // The user's folder for results
    let mut moved = back.clone();
    moved.results_dir = Some(PathBuf::from("/elsewhere/out"));
    assert_eq!(moved.results_dir(&p), PathBuf::from("/elsewhere/out"));
    assert_eq!(back.results_dir(&p), root.join("results"));
    // Forgotten when deleted
    assert!(ProjectFile::forget_result(&p, &run).unwrap().unwrap().results.is_empty());
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_project_of_a_newer_app_is_read_and_not_written_over() {
    let root = std::env::temp_dir().join(format!("kitchen-project-newer-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let p = ProjectLayout::new(&root, "dspk");
    let newer = r#"{"kitchen_project":2,"name":"x","series":[1]}"#;
    std::fs::write(p.project_file(), newer).unwrap();
    assert_eq!(ProjectFile::read(&p).unwrap().name, "x");
    let d = DataFile { path: root.join("rec.bin"), bytes: 3, quick_sha256: None };
    let refused = ProjectFile::record_data(&p, d, "dspk 0.0.17").unwrap_err();
    assert!(refused.to_string().contains("newer app"), "{refused}");
    assert_eq!(std::fs::read_to_string(p.project_file()).unwrap(), newer);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_data_folder_named_results_with_its_own_project_is_its_own() {
    let root = std::env::temp_dir().join(format!("kitchen-project-results-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let data = root.join("results");
    std::fs::create_dir_all(&data).unwrap();
    std::fs::write(data.join("project.dspk.json"), b"{}").unwrap();
    assert_eq!(ProjectLayout::of_data(&data.join("rec.bin"), "dspk").root, data);
    let _ = std::fs::remove_dir_all(&root);
}
