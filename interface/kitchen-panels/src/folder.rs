//! The folders panels are in: what is there now ([`scan`]), and what changed ([`Watch`]), told by
//! the system: nothing is read while no file changes.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use notify::{Config, Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher as _};

use crate::manifest::{MAIN, MANIFEST, Manifest};
use crate::problem::Problem;

/// What editors and the engine write beside a script, which is not the script.
const NOT_THE_PANELS: [&str; 4] = ["gpui-kit.d.ts", "kitchen.d.ts", "jsconfig.json", "tsconfig.json"];

/// A panel's folder as it was read.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Found {
    /// Its whole path, as the engine names files.
    pub folder: PathBuf,
    pub manifest: Result<Manifest, Problem>,
}

impl Found {
    /// The id a folder whose `panel.json` cannot be read goes by.
    pub(crate) fn name(&self) -> String {
        let name = self.folder.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
        name.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' { c } else { '_' }).collect()
    }
}

/// The panels in `folders`, one folder each. A panel in a later folder replaces an earlier one of
/// its id: a person's copy, the app's.
pub(crate) fn scan(folders: &[PathBuf]) -> Vec<Found> {
    let mut all: Vec<Found> = Vec::new();
    for root in folders {
        let Ok(entries) = std::fs::read_dir(root) else { continue };
        let mut inside: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
        inside.sort();
        let mut here: Vec<Found> = Vec::new();
        for folder in inside {
            if !folder.join(MANIFEST).is_file() && !folder.join(MAIN).is_file() {
                continue;
            }
            let Ok(folder) = folder.canonicalize() else { continue };
            let mut manifest = Manifest::read(&folder);
            if let Ok(m) = &manifest
                && let Some(other) = here.iter().find(|f| f.manifest.as_ref().is_ok_and(|o| o.id == m.id))
            {
                let why = format!("the id {:?} is taken by {}", m.id, other.folder.display());
                manifest = Err(Problem::new(why).at(folder.join(MANIFEST), None).help("Give it one of its own."));
            }
            here.push(Found { folder, manifest });
        }
        let ids: BTreeSet<String> =
            here.iter().filter_map(|f| f.manifest.as_ref().ok().map(|m| m.id.clone())).collect();
        all.retain(|f| f.manifest.as_ref().map_or(true, |m| !ids.contains(&m.id)));
        all.append(&mut here);
    }
    all
}

/// The files changed since they were last taken; `None` when the system lost count.
type Changed = Arc<Mutex<Option<BTreeSet<PathBuf>>>>;

/// Watches folders while it lives.
pub(crate) struct Watch {
    _watcher: Option<RecommendedWatcher>,
    changed: Changed,
    /// Something changed.
    pub poke: async_channel::Receiver<()>,
}

impl Watch {
    /// Watches `folders`, everything in them. Those that cannot be watched are said in the log:
    /// their panels work, and are loaded again when they are opened again.
    pub(crate) fn new(folders: &[PathBuf]) -> Self {
        let changed: Changed = Arc::new(Mutex::new(Some(BTreeSet::new())));
        let (give, poke) = async_channel::bounded(1);
        let noted = changed.clone();
        let watcher = RecommendedWatcher::new(
            move |event: notify::Result<Event>| {
                if note(&noted, event) {
                    // Full: it is known already
                    let _ = give.try_send(());
                }
            },
            Config::default().with_follow_symlinks(false),
        );
        let watcher = match watcher {
            Ok(mut watcher) => {
                for folder in folders {
                    if let Err(e) = watcher.watch(folder, RecursiveMode::Recursive) {
                        eprintln!("panels: changes in {} are not seen: {e}", folder.display());
                    }
                }
                Some(watcher)
            }
            Err(e) => {
                eprintln!("panels: changes are not seen: {e}");
                None
            }
        };
        Self { _watcher: watcher, changed, poke }
    }

    /// The files changed since the last time.
    pub(crate) fn take(&self) -> Touched {
        Touched(self.changed.lock().unwrap_or_else(|e| e.into_inner()).replace(BTreeSet::new()))
    }
}

/// Notes what `event` says; whether it is anything to a panel. Reading a file is an event too.
fn note(changed: &Changed, event: notify::Result<Event>) -> bool {
    let mut changed = changed.lock().unwrap_or_else(|e| e.into_inner());
    let Ok(event) = event else {
        *changed = None;
        return true;
    };
    if event.need_rescan() {
        *changed = None;
        return true;
    }
    if matches!(event.kind, EventKind::Access(_)) {
        return false;
    }
    let mut any = false;
    for path in event.paths.into_iter().filter(|p| is_the_panels(p)) {
        any = true;
        if let Some(changed) = changed.as_mut() {
            changed.insert(path);
        }
    }
    any
}

/// Not an editor's own file: a swap file, a backup, a declaration.
fn is_the_panels(path: &Path) -> bool {
    let Some(name) = path.file_name().map(|n| n.to_string_lossy()) else { return false };
    !name.starts_with('.') && !name.ends_with('~') && !NOT_THE_PANELS.contains(&name.as_ref())
}

/// Files that changed.
pub(crate) struct Touched(Option<BTreeSet<PathBuf>>);

impl Touched {
    /// Whether anything in `folder` did.
    pub(crate) fn folder(&self, folder: &Path) -> bool {
        self.0.as_ref().is_none_or(|paths| paths.iter().any(|p| p.starts_with(folder)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn panel(root: &Path, folder: &str, manifest: &str) -> PathBuf {
        let dir = root.join(folder);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(MANIFEST), manifest).unwrap();
        std::fs::write(dir.join(MAIN), "").unwrap();
        dir
    }

    #[test]
    fn a_persons_panel_replaces_the_apps_and_a_broken_one_is_there() {
        let root = std::env::temp_dir().join(format!("kitchen-panels-scan-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (app, own) = (root.join("app"), root.join("own"));
        panel(&app, "units", r#"{ "id": "units", "title": "The app's" }"#);
        panel(&app, "Bad One", "{");
        panel(&app, "zz", r#"{ "id": "units", "title": "Again" }"#);
        std::fs::create_dir_all(app.join("not-a-panel")).unwrap();
        let mine = panel(&own, "mine", r#"{ "id": "units", "title": "Mine" }"#);
        let found = scan(&[app.clone(), own, root.join("not-there")]);
        let units: Vec<_> = found.iter().filter_map(|f| f.manifest.as_ref().ok()).collect();
        assert_eq!(units.iter().map(|m| m.title.as_str()).collect::<Vec<_>>(), ["Mine"]);
        assert_eq!(found.last().unwrap().folder, mine.canonicalize().unwrap());
        let broken: Vec<String> = found.iter().filter(|f| f.manifest.is_err()).map(Found::name).collect();
        assert_eq!(broken, ["bad_one", "zz"]);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn only_a_panels_own_files_count() {
        let changed: Changed = Arc::new(Mutex::new(Some(BTreeSet::new())));
        let event = |kind, path: &str| Ok(Event::new(kind).add_path(path.into()));
        let modified = EventKind::Modify(notify::event::ModifyKind::Any);
        assert!(!note(&changed, event(modified, "/p/units/.main.js.swp")));
        assert!(!note(&changed, event(modified, "/p/units/gpui-kit.d.ts")));
        assert!(!note(&changed, event(EventKind::Access(notify::event::AccessKind::Read), "/p/units/main.js")));
        assert!(note(&changed, event(modified, "/p/units/main.js")));
        let touched = Touched(changed.lock().unwrap().clone());
        assert!(touched.folder(Path::new("/p/units")) && !touched.folder(Path::new("/p/quality")));
        assert!(Touched(None).folder(Path::new("/p/quality")), "the system lost count: all of them");
    }
}
