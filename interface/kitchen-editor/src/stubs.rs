//! Type stubs in the scripts folder, so a language server knows what the app gives a script:
//! `import lucem` / `import dspk` (a module only the app's worker makes) is `<alias>.pyi`, and the
//! tables are `kitchen_tables.pyi` (`Table` with `.column`, `.polars()`…). Written when the
//! workspace opens, kept up to date (a stub that already says the same is not written again);
//! `.gitignore`d there.

use std::path::Path;

/// Writes the stubs for `aliases` (`kitchen`, `lucem`…) into `dir`.
pub fn write(dir: &Path, aliases: &[String]) {
    let mut files: Vec<(String, &str)> =
        aliases.iter().map(|a| (format!("{a}.pyi"), kitchen_scripts::PIPELINE_PY)).collect();
    files.push(("kitchen_tables.pyi".into(), kitchen_scripts::TABLES_PY));
    let mut names: Vec<String> = Vec::new();
    for (name, text) in &files {
        let path = dir.join(name);
        if std::fs::read_to_string(&path).ok().as_deref() != Some(*text) {
            let _ = std::fs::write(&path, text);
        }
        names.push(name.clone());
    }
    // Made by the app: not the person's scripts
    let ignore = dir.join(".gitignore");
    let mut kept = std::fs::read_to_string(&ignore).unwrap_or_default();
    let missing: Vec<&String> = names.iter().filter(|n| !kept.lines().any(|l| l.trim() == n.as_str())).collect();
    if !missing.is_empty() {
        if !kept.is_empty() && !kept.ends_with('\n') {
            kept.push('\n');
        }
        if !kept.contains("# Type stubs") {
            kept.push_str("# Type stubs the app writes (language servers read them)\n");
        }
        for n in missing {
            kept.push_str(n);
            kept.push('\n');
        }
        let _ = std::fs::write(&ignore, kept);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn stubs_are_written_once_and_ignored() {
        let dir = std::env::temp_dir().join(format!("kitchen-stubs-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let aliases = vec!["kitchen".to_string(), "lucem".to_string()];
        super::write(&dir, &aliases);
        super::write(&dir, &aliases);
        assert!(dir.join("lucem.pyi").is_file() && dir.join("kitchen_tables.pyi").is_file());
        let ignore = std::fs::read_to_string(dir.join(".gitignore")).unwrap();
        assert_eq!(ignore.matches("lucem.pyi").count(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
