//! A new panel that works ([`new_panel`]): the guide's example, with its own name.

use std::path::{Path, PathBuf};

use crate::manifest::{MAIN, MANIFEST};
use crate::problem::Problem;

const PANEL: &str = include_str!("../example/panel.json");
const SCRIPT: &str = include_str!("../example/main.js");

/// Makes the panel `name` in a folder of its own in `folder`: it lists the open documents, says who
/// changed them last, and undoes. Answers its folder.
///
/// # Errors
///
/// The name is not an id, or something of that name is there.
pub fn new_panel(folder: &Path, name: &str) -> Result<PathBuf, Problem> {
    let plain = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_';
    if name.is_empty() || !name.chars().all(plain) {
        return Err(Problem::new(format!("{name:?} is not a panel's name"))
            .help("Lower-case letters, digits, - and _: spike-times."));
    }
    let made = folder.join(name);
    let write = |file: &str, text: String| {
        std::fs::write(made.join(file), text).map_err(|e| Problem::new(e.to_string()).at(made.join(file), None))
    };
    std::fs::create_dir_all(folder)
        .and_then(|()| std::fs::create_dir(&made))
        .map_err(|e| Problem::new(e.to_string()).at(&made, None))?;
    let mut title = name.replace(['-', '_'], " ");
    if let Some(first) = title.get_mut(..1) {
        first.make_ascii_uppercase();
    }
    write(
        MANIFEST,
        PANEL.replace("\"open-files\"", &format!("\"{name}\"")).replace("\"Open files\"", &format!("\"{title}\"")),
    )?;
    write(MAIN, SCRIPT.to_string())?;
    // The editor's files, which `kitchen-panels types` writes
    write(".gitignore", "gpui-kit.d.ts\njsconfig.json\n".into())?;
    Ok(made)
}
