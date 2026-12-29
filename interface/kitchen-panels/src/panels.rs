//! The script panels of an app ([`Panels`]): found in their folders, given to the frame as panels
//! like its own, and kept as the files are.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::assets::IconName;
use gpui_kit::{AnyWindowHandle, App, AppContext as _, Context, Entity, Task, WeakEntity};
use kitchen_client::Runtime;
use kitchen_shell::{PanelSpec, Shell};

use crate::check::NoApp;
use crate::folder::{Found, Touched, Watch, scan};
use crate::manifest::{Manifest, Side, icon_named};
use crate::session::Who;
use crate::values::Values;
use crate::view::{Given, PanelView};

/// How long files stay still before their panel is loaded again: an editor writes one in steps.
const SETTLED: Duration = Duration::from_millis(80);

/// What a panel's call answers before the app has anything open.
const NOTHING_OPEN: &str = "no project is open";

/// What an app gives its script panels.
pub struct Host {
    runtime: Arc<dyn Runtime>,
    who: Who,
    values: Values,
    folders: Vec<PathBuf>,
    own: Vec<PathBuf>,
}

impl Host {
    /// Panels that work with `runtime` as its clients, for whoever `who` says works here now (the
    /// name documents and runs are signed with).
    pub fn new(runtime: Arc<dyn Runtime>, who: impl Fn() -> String + Send + Sync + 'static) -> Self {
        Self { runtime, who: Arc::new(who), values: Values::default(), folders: Vec::new(), own: Vec::new() }
    }

    /// Panels of an app with nothing open yet: every call is refused until [`Panels::set_runtime`].
    pub fn nothing_open(who: impl Fn() -> String + Send + Sync + 'static) -> Self {
        Self::new(Arc::new(NoApp(NOTHING_OPEN)), who)
    }

    /// Adds the panels in `folder`, one folder each. A later one replaces an earlier one of its id.
    pub fn folder(mut self, folder: impl Into<PathBuf>) -> Self {
        self.folders.push(folder.into());
        self
    }

    /// Adds the person's own folder of panels, made when it is not there.
    pub fn own_folder(mut self, folder: impl Into<PathBuf>) -> Self {
        let folder = folder.into();
        self.own.push(folder.clone());
        self.folders.push(folder);
        self
    }

    /// Shares `values` with the panels.
    pub fn values(mut self, values: Values) -> Self {
        self.values = values;
        self
    }
}

type Known = Rc<RefCell<BTreeMap<String, Entry>>>;

/// A panel the frame has.
#[derive(Clone)]
struct Entry {
    found: Found,
    /// Its last `panel.json` that could be read, which the frame shows it by.
    manifest: Option<Manifest>,
}

impl Entry {
    /// What the frame shows of it: another one of these is another panel to the frame.
    fn looks(&self) -> Option<(&str, &str, &str, &[Side], bool)> {
        self.manifest.as_ref().map(|m| (m.title.as_str(), m.icon.as_str(), m.hint.as_str(), m.sides.as_slice(), m.open))
    }
}

type Open = Rc<RefCell<Vec<(String, AnyWindowHandle, WeakEntity<PanelView>)>>>;

/// The script panels of one frame. Keep it while the frame is there: dropped, files saved are no
/// longer seen.
pub struct Panels {
    shell: WeakEntity<Shell>,
    given: Rc<RefCell<Given>>,
    known: Known,
    open: Open,
    _files: Task<()>,
}

impl Panels {
    /// Offers the panels of `host` in `shell` and keeps them as their files are. The folders are
    /// read off the UI thread; until then a layout that names one shows its place. A safe start and
    /// a restored layout load no script.
    pub fn open(host: Host, shell: &Entity<Shell>, cx: &mut App) -> Entity<Self> {
        let Host { runtime, who, values, folders, own } = host;
        let shell = shell.downgrade();
        let status = shell.clone();
        let notify = move |title: &str, message: String, cx: &mut App| {
            let _ = status.update(cx, |s, cx| s.set_status(format!("{title}: {message}"), cx));
        };
        let given = Rc::new(RefCell::new(Given { runtime, values, who, notify: Rc::new(notify) }));
        cx.new(|cx| {
            let files = cx.spawn(async move |this: gpui_kit::WeakEntity<Self>, cx| {
                let background = cx.background_executor().clone();
                let (watch, folders, mut found) = background
                    .spawn(async move {
                        for folder in own {
                            if let Err(e) = std::fs::create_dir_all(&folder) {
                                eprintln!("panels: {}: {e}", folder.display());
                            }
                        }
                        // As the system names the files in them
                        let folders: Vec<PathBuf> = folders.iter().filter_map(|f| f.canonicalize().ok()).collect();
                        // Watched before they are read: nothing is saved in between
                        let watch = Watch::new(&folders);
                        let found = scan(&folders);
                        (watch, folders, found)
                    })
                    .await;
                let mut touched = watch.take();
                loop {
                    if this.update(cx, |panels, cx| panels.took(found, &touched, cx)).is_err() {
                        return;
                    }
                    if watch.poke.recv().await.is_err() {
                        // Nothing is watched: what is there stays
                        return;
                    }
                    background.timer(SETTLED).await;
                    touched = watch.take();
                    let folders = folders.clone();
                    found = background.spawn(async move { scan(&folders) }).await;
                }
            });
            Self { shell, given, known: Known::default(), open: Open::default(), _files: files }
        })
    }

    /// Makes `runtime` the one the panels work with (another project was opened; `None`: none is).
    /// The open ones are loaded again, and leave the last one's documents.
    pub fn set_runtime(&mut self, runtime: Option<Arc<dyn Runtime>>, cx: &mut Context<Self>) {
        self.given.borrow_mut().runtime = runtime.unwrap_or_else(|| Arc::new(NoApp(NOTHING_OPEN)));
        let ids: Vec<String> = self.known.borrow().keys().cloned().collect();
        for id in ids {
            self.load_again(&id, cx);
        }
    }

    /// Takes every panel away from the frame, and sees no file any more: the app turned them off. The
    /// layout keeps their places.
    pub fn close(&mut self, cx: &mut Context<Self>) {
        self._files = Task::ready(());
        self.open.borrow_mut().clear();
        let known = self.known.take();
        let _ = self.shell.update(cx, |shell, cx| {
            for id in known.keys() {
                shell.remove_panel(id, cx);
            }
        });
    }

    /// Makes the frame's panels those `found`; the open ones `touched` are loaded again.
    fn took(&mut self, found: Vec<Found>, touched: &Touched, cx: &mut Context<Self>) {
        let before = self.known.take();
        let mut now = BTreeMap::new();
        for found in found {
            // One that cannot be read any more is still the panel it was
            let was = before.iter().find(|(_, e)| e.found.folder == found.folder);
            let (id, manifest) = match &found.manifest {
                Ok(m) => (m.id.clone(), Some(m.clone())),
                Err(_) => match was {
                    Some((id, entry)) => (id.clone(), entry.manifest.clone()),
                    None => (found.name(), None),
                },
            };
            // A broken one does not push out one that works
            if found.manifest.is_ok() || !now.contains_key(&id) {
                now.insert(id, Entry { found, manifest });
            }
        }
        *self.known.borrow_mut() = now.clone();
        let gone: Vec<&String> = before.keys().filter(|id| !now.contains_key(*id)).collect();
        let changed: Vec<PanelSpec> = now
            .iter()
            .filter(|(id, entry)| before.get(*id).is_none_or(|was| was.looks() != entry.looks()))
            .map(|(id, entry)| self.spec(id, entry))
            .collect();
        let again: Vec<String> = now
            .iter()
            .filter(|(id, entry)| {
                let same = !changed.iter().any(|spec| spec.id.as_ref() == id.as_str());
                let moved = before.get(*id).is_some_and(|was| was.found != entry.found);
                same && (moved || touched.folder(&entry.found.folder))
            })
            .map(|(id, _)| id.clone())
            .collect();
        let _ = self.shell.update(cx, |shell, cx| {
            for id in gone {
                shell.remove_panel(id, cx);
            }
            for spec in changed {
                shell.add_panel(spec, cx);
            }
        });
        for id in again {
            self.load_again(&id, cx);
        }
    }

    /// Loads the open views of panel `id` again.
    fn load_again(&self, id: &str, cx: &mut Context<Self>) {
        let Some(found) = self.known.borrow().get(id).map(|e| e.found.clone()) else { return };
        let mut open = self.open.borrow_mut();
        open.retain(|(_, _, view)| view.upgrade().is_some());
        let views: Vec<_> = open.iter().filter(|(of, ..)| of == id).cloned().collect();
        drop(open);
        for (_, window, view) in views {
            let found = found.clone();
            // Not in this update: a script may ask for anything while it loads
            cx.defer(move |cx| {
                let _ = window.update(cx, |_, window, cx| view.update(cx, |view, cx| view.load(&found, window, cx)));
            });
        }
    }

    fn spec(&self, id: &str, entry: &Entry) -> PanelSpec {
        let (given, known, open) = (self.given.clone(), self.known.clone(), self.open.clone());
        let fallback = entry.found.clone();
        let of = id.to_string();
        let make = move |window: &mut gpui_kit::Window, cx: &mut App| {
            let found = known.borrow().get(&of).map_or_else(|| fallback.clone(), |e| e.found.clone());
            let given = given.clone();
            let view = cx.new(|cx| PanelView::new(found, given, window, cx));
            open.borrow_mut().push((of.clone(), window.window_handle(), view.downgrade()));
            view.into()
        };
        match &entry.manifest {
            Some(m) => {
                let icon = icon_named(&m.icon).unwrap_or(IconName::LayoutGrid);
                let sides = m.sides.iter().copied().map(Into::into).collect();
                let spec = PanelSpec::new(id.to_string(), m.title.clone(), icon, make)
                    .hint(m.hint.clone())
                    .sides(sides)
                    .script();
                if m.open { spec.open() } else { spec }
            }
            None => PanelSpec::new(id.to_string(), id.to_string(), IconName::TriangleAlert, make)
                .hint("Its panel.json cannot be read")
                .script(),
        }
    }
}
