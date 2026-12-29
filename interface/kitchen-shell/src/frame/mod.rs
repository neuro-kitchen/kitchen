//! The frame every app shares ([`Shell`]): an app hands it its registry, its workspaces, its
//! menus and its Settings sections ([`ShellSpec`]), and the frame draws them the same way in
//! every app (Design System, "The frame"):
//!
//! - **Title bar**, left to right: the app's mark, the general menus (File · Edit · View · Help),
//!   search, a divider, then the app's views in one switcher (Explore, Sorting, Curation,
//!   Analysis…). At the right: the project, who works, where the app runs, the shared workspaces
//!   as icons in a switcher of their own (Pipeline, Code: the same in every app,
//!   [`Placement::Shared`]), the layout toggles and the theme. While a shared workspace is open the switcher shows no view as current.
//! - **File** keeps its usual items: Open… (the file picker, [`crate::picker_view`], only when the
//!   app says what it opens: [`OpenSpec`]), the app's own (Open recent, Save, Export…), Settings
//!   and Quit.
//! - **Menu row**: the current workspace's menus, built from the registry.
//! - **Body**: the current workspace's view, a card on the chrome, and around it the open panels
//!   ([`PanelSpec`]), where the layout says ([`crate::layout`]).
//! - **Status bar**: a status line, the running jobs ([`crate::jobs`]) with a cancel button each,
//!   and this computer's load (CPU, memory).
//! - **Settings** (Ctrl+,): sections on the left (Appearance, built in, then the app's), the
//!   section's settings on the right.
//! - **Search** (Ctrl+K, F3) over the registry.
//! - **Window frame**: where the app draws its own frame (client-side decorations on Linux), the
//!   window has rounded corners while it floats and resizes from its own edge; no shadow margin
//!   (compositors that do not draw it showed what was behind the window there).
//! - **Overlay**: one view of the app's over everything ([`Shell::set_overlay`]: a help sheet, a
//!   dialog).
//!
//! The frame adapts to the window's own width ([`TitleFit`]): under [`TITLE_COMPACT_W`] the
//! views show as icons; under [`PANELS_W`] a workspace's side panes move into the Panels drawer
//! ([`WorkspaceSpec::drawer`]; the app asks [`fit`] and leaves them out of its own layout); under
//! [`TITLE_NARROW_W`] the four general menus fold into one menu button, and the layout toggles and
//! the theme into a "More" menu.
//!
//! The frame adds its own commands to the registry (`shell.search`, `shell.settings`,
//! `shell.theme`, `shell.open`, `shell.quit`, `shell.panels`, `shell.workspace.<id>`), so they are
//! in the search and an agent's tools too. Keys: Ctrl/⌘+1…9 the views in order, Ctrl/⌘+Alt+P
//! Pipeline, Ctrl/⌘+Alt+C Code, Ctrl/⌘+O Open…, Ctrl/⌘+\ the Panels drawer, Ctrl/⌘+Alt+0 the built-in
//! layout again.

use gpui_kit::assets::IconName;
use gpui_kit::{
    AnyView, AppContext as _, Context, Entity, EventEmitter, FocusHandle, SharedString, Subscription, Window,
};
use kitchen_ui::theme::{self, Look};
use kitchen_ui::widgets::{AccentChanged, AccentPicker};
use serde_json::Value;

use crate::command::{CommandSpec, MenuItem, MenuSpec, Registry};
use crate::jobs;
use crate::picker::Picker;
use crate::picker_view::{FilePickerView, PickerEvent};
use crate::search::{Search, SearchEvent};

mod dialog;
mod panels;
mod programs;
mod render;
mod settings;
mod spec;

pub use panels::{PanelSpec, PanelView, RESTORE, RESTORE_KEY};
use render::{PEOPLE, frame_commands, people_commands};
pub use render::{frame_rounded, resize_edge};
pub use spec::*;

/// The frame.
pub struct Shell {
    app_name: SharedString,
    registry: Registry,
    file_menu: MenuSpec,
    edit_menu: Option<MenuSpec>,
    view_menu: MenuSpec,
    help_menu: MenuSpec,
    open: Option<OpenSpec>,
    picker: Option<(Entity<FilePickerView>, Subscription)>,
    /// Whether the Panels drawer is open (narrow windows).
    drawer_open: bool,
    workspaces: Vec<WorkspaceSpec>,
    /// The panels around the workspace, and where they are.
    panels: panels::Panels,
    sections: Vec<SettingsSection>,
    layout_toggles: Vec<SharedString>,
    remote: Option<RemoteSpec>,
    /// The People section, when the app records who works.
    people: Option<Entity<crate::people_view::PeopleSettings>>,
    status_items: Option<StatusItems>,
    title_centre: Option<StatusItems>,
    overlay: Option<AnyView>,
    current: usize,
    search: Option<(Entity<Search>, Subscription)>,
    /// The Settings section shown, when Settings is open.
    settings: Option<usize>,
    /// The Programs pages the app registered, and the one shown when the window is open.
    programs_pages: Vec<ProgramsPage>,
    programs: Option<usize>,
    accent: Entity<AccentPicker>,
    status: SharedString,
    project: Option<SharedString>,
    /// This computer's load: CPU %, memory used and installed (bytes).
    meters: Option<(f32, u64, u64)>,
    focus: FocusHandle,
    _subs: Vec<Subscription>,
}

impl EventEmitter<ShellEvent> for Shell {}

impl Shell {
    /// The frame for `spec`; adds the frame's commands to the registry and focuses the frame.
    /// Bind the keys after ([`Registry::bind_keys`]), once every command is registered.
    pub fn new(spec: ShellSpec, window: &mut Window, cx: &mut Context<Self>) -> Self {
        crate::closing::guard(window, cx);
        let me = cx.entity().downgrade();
        spec.registry.extend(frame_commands(&me, &spec.workspaces, spec.open.is_some()));
        let people = spec.people.then(|| {
            spec.registry.extend(people_commands(&me));
            spec.registry.provide("people", |_| crate::people_view::menu_items());
            cx.new(|cx| crate::people_view::PeopleSettings::new(window, cx))
        });
        let (panels, notice) = panels::Panels::new(spec.panels, spec.layout, spec.safe || crate::layout::safe_start());
        spec.registry.extend(panels.commands(&me));
        spec.registry.provide(panels::PANELS_MENU, panels.menu());
        // File: Open…, the app's items, Settings, Quit
        let mut file_items = Vec::new();
        if spec.open.is_some() {
            file_items.push(MenuItem::command("shell.open"));
        }
        file_items.extend(spec.file_menu);
        file_items.extend(spec.app_menu);
        if !file_items.is_empty() {
            file_items.push(MenuItem::Separator);
        }
        file_items.push(MenuItem::command("shell.settings"));
        file_items.push(MenuItem::Separator);
        file_items.push(MenuItem::command("shell.quit"));
        let edit_menu = (!spec.edit_menu.is_empty()).then(|| MenuSpec::new("Edit", spec.edit_menu));
        // View: the app's items, then the layout toggles, the Panels drawer and the theme
        let mut view_items = spec.view_menu;
        if !view_items.is_empty() {
            view_items.push(MenuItem::Separator);
        }
        view_items.extend(spec.layout_toggles.iter().map(|id| MenuItem::command(id.clone())));
        if spec.workspaces.iter().any(|w| w.drawer.is_some()) {
            view_items.push(MenuItem::command("shell.panels"));
        }
        // The side panels, when there are any
        view_items.push(MenuItem::provided(panels::PANELS_MENU));
        view_items.push(MenuItem::command("shell.theme"));
        let mut help_items = spec.help_menu;
        // Programs (when the app registered pages): a command, in Help and the title bar
        let has_programs = !spec.programs.is_empty();
        if has_programs {
            let m = me.clone();
            spec.registry.extend([CommandSpec::new(
                "shell.programs",
                "Programs…",
                IconName::Package,
                move |window, cx| {
                    let _ = m.update(cx, |s, cx| {
                        let open = if s.programs.is_some() { None } else { Some(0) };
                        s.show_programs(open, window, cx)
                    });
                },
            )
            .group("App")
            .hint("What is installed beside the app, where, and what can be")
            .read_only()]);
            help_items.push(MenuItem::command("shell.programs"));
        }
        // The links the app registered, as commands
        spec.registry.extend(spec.help_links.iter().map(|l| {
            let url = l.url.clone();
            CommandSpec::new(format!("help.{}", l.id), l.title.clone(), l.icon, move |_, cx| cx.open_url(&url))
                .group("Help")
                .hint(l.hint.clone())
                .read_only()
        }));
        help_items.extend(spec.help_links.iter().map(|l| MenuItem::command(format!("help.{}", l.id))));
        if !help_items.is_empty() {
            help_items.push(MenuItem::Separator);
        }
        help_items.push(MenuItem::command("shell.search"));
        let accent = cx.new(|cx| AccentPicker::new(theme::look().accent, window, cx));
        let mut subs = vec![cx.subscribe(&accent, |_, _, e: &AccentChanged, cx| {
            let look = theme::look().with_accent(e.0);
            theme::use_look(look, cx);
            cx.emit(ShellEvent::LookChanged(look));
            cx.notify();
        })];
        subs.push(cx.observe_window_appearance(window, |_, _, cx| cx.notify()));
        subs.extend(panels::Panels::save_at_the_end(cx));
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        // The keys go on working once the view that had them is gone
        subs.push(cx.on_focus_lost(window, |shell, window, cx| window.focus(&shell.focus, cx)));
        let shell = Self {
            app_name: spec.app_name.clone(),
            registry: spec.registry,
            file_menu: MenuSpec::new("File", file_items).hint("Open, save, export; Settings; Quit"),
            edit_menu,
            view_menu: MenuSpec::new("View", view_items),
            help_menu: MenuSpec::new("Help", help_items),
            open: spec.open,
            picker: None,
            drawer_open: false,
            workspaces: spec.workspaces,
            panels,
            sections: spec.settings,
            layout_toggles: {
                // Programs beside the layout toggles, when the app has pages
                let mut t = spec.layout_toggles;
                if has_programs {
                    t.push("shell.programs".into());
                }
                t
            },
            remote: spec.remote,
            people,
            status_items: spec.status_items,
            title_centre: spec.title_centre,
            overlay: None,
            current: 0,
            search: None,
            settings: None,
            programs_pages: spec.programs,
            programs: None,
            accent,
            status: notice.unwrap_or_else(|| "Ready".into()).into(),
            project: None,
            meters: None,
            focus,
            _subs: subs,
        };
        if let Some(w) = shell.workspaces.first() {
            crate::activity::focus(&w.title);
        }
        shell.watch_jobs(cx);
        if spec.meters {
            shell.watch_meters(cx);
        }
        shell
    }

    /// Redraws when a job starts, moves or ends.
    fn watch_jobs(&self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let mut seen = jobs::generation();
            loop {
                cx.background_executor().timer(std::time::Duration::from_millis(250)).await;
                let now = jobs::generation();
                if now != seen {
                    seen = now;
                    if this.update(cx, |_, cx| cx.notify()).is_err() {
                        break;
                    }
                }
            }
        })
        .detach();
    }

    /// CPU and memory meters (as VS Code's resource monitor), read off the UI thread every 2 s.
    fn watch_meters(&self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            // No meters where the system cannot be read
            let Ok(mut sys) = sysinfo::System::new() else { return };
            loop {
                let (s, m) = cx
                    .background_executor()
                    .spawn(async move {
                        sys.refresh_cpu_usage();
                        sys.refresh_memory();
                        let m = (sys.global_cpu_usage(), sys.used_memory(), sys.total_memory());
                        (sys, m)
                    })
                    .await;
                sys = s;
                let alive = this.update(cx, |s, cx| {
                    s.meters = Some(m);
                    cx.notify();
                });
                if alive.is_err() {
                    break;
                }
                cx.background_executor().timer(std::time::Duration::from_secs(2)).await;
            }
        })
        .detach();
    }

    /// The registry (the app's commands and the frame's).
    pub fn registry(&self) -> &Registry {
        &self.registry
    }

    /// The workspace shown.
    pub fn workspace(&self) -> &WorkspaceSpec {
        &self.workspaces[self.current]
    }

    /// Shows the workspace `id`; whether there is one.
    pub fn set_workspace(&mut self, id: &str, cx: &mut Context<Self>) -> bool {
        let Some(i) = self.workspaces.iter().position(|w| w.id == id) else { return false };
        if i != self.current {
            self.current = i;
            self.drawer_open = false;
            crate::activity::focus(&self.workspaces[i].title);
            cx.emit(ShellEvent::WorkspaceChanged(self.workspaces[i].id.clone()));
        }
        cx.notify();
        true
    }

    /// The id of the workspace shown.
    pub fn workspace_id(&self) -> SharedString {
        self.workspaces[self.current].id.clone()
    }

    /// The view of the app's shown, if the workspace shown is one (`None` while a shared one, Pipeline
    /// or Code, is open).
    pub fn current_view(&self) -> Option<SharedString> {
        let w = &self.workspaces[self.current];
        (w.placement == Placement::View).then(|| w.id.clone())
    }

    /// Opens the file picker (File → Open…); nothing when the app opens no files.
    pub fn open_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(open) = self.open.clone() else { return };
        let start =
            open.start.clone().or_else(crate::picker::home_dir).unwrap_or_else(|| std::path::PathBuf::from("/"));
        let picker = Picker::new(open.kinds.clone(), start).with_recent((open.recent)(cx));
        let view = cx.new(|cx| FilePickerView::new(picker, window, cx));
        let sub = cx.subscribe_in(&view, window, move |this, _, e: &PickerEvent, window, cx| {
            this.picker = None;
            window.focus(&this.focus, cx);
            if let PickerEvent::Open(path) = e {
                (open.open)(path.clone(), window, cx);
            }
            cx.notify();
        });
        self.picker = Some((view, sub));
        cx.notify();
    }

    /// The file picker, while it is open.
    pub fn picker(&self) -> Option<Entity<FilePickerView>> {
        self.picker.as_ref().map(|(p, _)| p.clone())
    }

    /// Opens or closes the Panels drawer.
    pub fn toggle_drawer(&mut self, cx: &mut Context<Self>) {
        self.drawer_open = !self.drawer_open && self.workspace().drawer.is_some();
        cx.notify();
    }

    /// Whether the Panels drawer is open.
    pub fn drawer_open(&self) -> bool {
        self.drawer_open
    }

    /// Replaces the menu row of the workspace `id`; whether there is one.
    pub fn set_menus(&mut self, id: &str, menus: Vec<MenuSpec>, cx: &mut Context<Self>) -> bool {
        let Some(w) = self.workspaces.iter_mut().find(|w| w.id == id) else { return false };
        w.menus = menus;
        cx.notify();
        true
    }

    /// Shows `view` over everything (a help sheet, a dialog), or takes it away (`None`).
    pub fn set_overlay(&mut self, view: Option<AnyView>, window: &mut Window, cx: &mut Context<Self>) {
        self.overlay = view;
        if self.overlay.is_none() {
            window.focus(&self.focus, cx);
        }
        cx.notify();
    }

    /// Whether an overlay is shown.
    pub fn has_overlay(&self) -> bool {
        self.overlay.is_some()
    }

    /// Whether the Settings section `title` exists (0 is Appearance, then the app's, then People
    /// when the app records who works).
    pub fn settings_index(&self, title: &str) -> Option<usize> {
        if title == "Appearance" {
            return Some(0);
        }
        if title == PEOPLE && self.people.is_some() {
            return Some(self.sections.len() + 1);
        }
        self.sections.iter().position(|s| s.title == title).map(|i| i + 1)
    }

    /// Sets the status line.
    pub fn set_status(&mut self, status: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.status = status.into();
        cx.notify();
    }

    /// The status line.
    pub fn status(&self) -> &SharedString {
        &self.status
    }

    /// Sets the project named in the title bar (`None`: none open).
    pub fn set_project(&mut self, project: Option<SharedString>, cx: &mut Context<Self>) {
        self.project = project;
        cx.notify();
    }

    /// The search, when open.
    pub fn search(&self) -> Option<Entity<Search>> {
        self.search.as_ref().map(|(s, _)| s.clone())
    }

    /// Opens the search over every command.
    pub fn open_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_search_with(None, window, cx);
    }

    /// Opens the search over the commands `filter` accepts, titled `title` (Process ▸ "Find an
    /// operation…": one kind of command); every command when `None`. Open already: closes it.
    pub fn open_search_with(
        &mut self,
        filter: Option<(SharedString, crate::search::Filter)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.search.take().is_some() {
            window.focus(&self.focus, cx);
            cx.notify();
            return;
        }
        let registry = self.registry.clone();
        let search = cx.new(|cx| {
            let s = Search::new(registry, window, cx);
            match filter {
                Some((title, f)) => s.title(title).filter(move |c| f(c)),
                None => s,
            }
        });
        let sub = cx.subscribe_in(&search, window, |this, _, e: &SearchEvent, window, cx| {
            this.search = None;
            window.focus(&this.focus, cx);
            if let SearchEvent::Run(id) = e {
                // Run once this update is over: the command may change the frame itself
                let (registry, id) = (this.registry.clone(), id.clone());
                let me = cx.entity().downgrade();
                window.defer(cx, move |window, cx| {
                    if let Err(e) =
                        registry.run_as(crate::activity::Actor::Person, "search", &id, Value::Null, window, cx)
                    {
                        let _ = me.update(cx, |s, cx| s.set_status(format!("{id}: {e}"), cx));
                    }
                });
            }
            cx.notify();
        });
        self.search = Some((search, sub));
        cx.notify();
    }

    /// The Settings section shown, when Settings is open (0 is Appearance).
    pub fn settings_section(&self) -> Option<usize> {
        self.settings
    }

    /// The index of the Programs page titled `title`.
    pub fn programs_index(&self, title: &str) -> Option<usize> {
        self.programs_pages.iter().position(|p| p.title == title)
    }

    /// The Programs page shown, when the window is open.
    pub fn programs_page(&self) -> Option<usize> {
        self.programs
    }

    /// Opens Programs at `page` (the app's pages in order), or closes it.
    pub fn show_programs(&mut self, page: Option<usize>, window: &mut Window, cx: &mut Context<Self>) {
        self.programs = page.filter(|_| !self.programs_pages.is_empty()).map(|p| p.min(self.programs_pages.len() - 1));
        if self.programs.is_none() {
            window.focus(&self.focus, cx);
        }
        cx.notify();
    }

    /// Opens Settings at `section` (0: Appearance, then the app's in order), or closes it.
    pub fn show_settings(&mut self, section: Option<usize>, window: &mut Window, cx: &mut Context<Self>) {
        self.settings = section.map(|s| s.min(self.sections.len() + usize::from(self.people.is_some())));
        if self.settings.is_none() {
            window.focus(&self.focus, cx);
        }
        cx.notify();
    }

    /// Sets the look and tells the app.
    pub fn set_look(&mut self, look: Look, cx: &mut Context<Self>) {
        theme::use_look(look, cx);
        cx.emit(ShellEvent::LookChanged(look));
        cx.notify();
    }
}
