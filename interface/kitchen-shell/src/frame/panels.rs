//! The panels around the workspace: what an app or a script registers ([`PanelSpec`]), drawn as
//! tabs in a card at the left, at the right or under the workspace, where the [`Layout`] says.
//! With none open the workspace fills the window. A narrow window shows them all in one card under
//! the workspace.
//!
//! A panel's view is made when it opens and dropped when it closes: what must last is in the
//! app's core, not in the view.
//!
//! **Restoring the built-in layout** (`shell.layout.reset`, [`RESTORE_KEY`]) puts every panel back
//! where the app has it and turns script panels off; it works on the layout alone, so a panel that
//! fails cannot stop it. The layout it replaces is kept beside the file. A safe start
//! ([`crate::layout::safe_start`]) shows the same without touching the file.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::DropdownMenu as _;
use gpui_kit::component::resizable::{HandleEdge, resize_handle};
use gpui_kit::component::{Selectable as _, Sizable as _, h_flex, v_flex};
use gpui_kit::{
    AnyElement, AnyView, App, AppContext as _, Axis, Context, DragMoveEvent, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, SharedString, StatefulInteractiveElement as _, Styled as _, Subscription, Task,
    WeakEntity, Window, div, px, relative,
};
use kitchen_ui::icons::standard;
use kitchen_ui::theme::{self, color};
use kitchen_ui::widgets::{EmptyState, MIN_PANE, PaneSide, icon_button, pane, pane_corners, pane_edge_look};
use serde_json::{Value, json};

use super::{Shell, TitleFit};
use crate::command::{CommandSpec, MenuItem};
use crate::layout::{self, Layout, LayoutFiles, SIDES};

/// The key that restores the built-in layout.
pub const RESTORE_KEY: &str = "secondary-alt-0";
/// The command that restores the built-in layout.
pub const RESTORE: &str = "shell.layout.reset";
/// The menu provider listing the panels.
pub(super) const PANELS_MENU: &str = "shell.side_panels";
/// The layout a restore replaced, and one that could not be read, beside the file.
const PREVIOUS: &str = "layout.previous.json";
const BROKEN: &str = "layout.broken.json";
/// How long a layout stays still before it is written (a dragged edge is one write).
const SETTLED: Duration = Duration::from_millis(300);
/// Height of a panel card's tabs.
const TABS_H: f32 = 32.;

/// Makes a panel's view, when it opens.
pub type PanelView = Rc<dyn Fn(&mut Window, &mut App) -> AnyView>;

/// A panel beside the workspace, whichever workspace shows.
#[derive(Clone)]
pub struct PanelSpec {
    /// Its id (`units`): the layout names it so, and the command `panel.<id>` shows and hides it.
    pub id: SharedString,
    /// Its name on the tab.
    pub title: SharedString,
    /// Its icon on the tab.
    pub icon: IconName,
    /// What it is for, in one line.
    pub hint: SharedString,
    /// The sides it may be on, its own first; never empty.
    pub sides: Vec<PaneSide>,
    /// Whether it is open in the built-in layout.
    pub open: bool,
    /// Whether it is a script: restoring the built-in layout and a safe start turn it off.
    pub script: bool,
    /// Makes its view.
    pub view: PanelView,
}

impl PanelSpec {
    /// A panel `id` titled `title`, at the right, closed until it is opened.
    pub fn new(
        id: impl Into<SharedString>,
        title: impl Into<SharedString>,
        icon: IconName,
        view: impl Fn(&mut Window, &mut App) -> AnyView + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            icon,
            hint: SharedString::default(),
            sides: vec![PaneSide::Right, PaneSide::Left, PaneSide::Bottom],
            open: false,
            script: false,
            view: Rc::new(view),
        }
    }

    /// Sets what it is for.
    pub fn hint(mut self, hint: impl Into<SharedString>) -> Self {
        self.hint = hint.into();
        self
    }

    /// Sets the sides it may be on, its own first (none: left as they are).
    pub fn sides(mut self, sides: Vec<PaneSide>) -> Self {
        if !sides.is_empty() {
            self.sides = sides;
        }
        self
    }

    /// Opens it in the built-in layout.
    pub fn open(mut self) -> Self {
        self.open = true;
        self
    }

    /// Marks it as a script's.
    pub fn script(mut self) -> Self {
        self.script = true;
        self
    }

    fn home(&self) -> PaneSide {
        self.sides.first().copied().unwrap_or(PaneSide::Right)
    }
}

/// The panels registered and the layout, shared with the commands and the menu (which are asked
/// while the frame draws).
#[derive(Default)]
struct Held {
    specs: Vec<PanelSpec>,
    layout: Layout,
}

impl Held {
    fn spec(&self, id: &str) -> Option<&PanelSpec> {
        self.specs.iter().find(|p| p.id.as_ref() == id)
    }

    /// Whether the tab `id` is drawn: a panel the app has not is (its place is kept), a script
    /// panel turned off is not.
    fn shown(&self, id: &str) -> bool {
        self.layout.scripts || self.spec(id).is_none_or(|p| !p.script)
    }

    /// Gives a place to the panels the layout says nothing of and that open by themselves.
    fn settle(&mut self) {
        for p in &self.specs {
            if p.open && !self.layout.knows(&p.id) && (self.layout.scripts || !p.script) {
                self.layout.side_mut(p.home()).tabs.push(p.id.to_string());
            }
        }
    }

    /// Whether panel `id` is in view: open, turned on and its side's tab.
    fn in_view(&self, id: &str) -> bool {
        self.layout.side_of(id).is_some_and(|s| self.layout.side(s).active(|t| self.shown(t)) == Some(id))
    }
}

/// One write of a layout.
struct Write {
    path: PathBuf,
    text: String,
    keep: Option<&'static str>,
}

impl Write {
    fn run(&self) -> Result<(), String> {
        layout::write(&self.path, &self.text, self.keep).map_err(|e| format!("{}: {e}", self.path.display()))
    }
}

/// What a file (or none) gave.
struct Loaded {
    layout: Layout,
    /// It is the project's.
    project: bool,
    /// Why the file could not be read; the built-in layout stands in.
    broken: Option<String>,
}

/// Reads the project's layout when there is one, else the person's, else none: the built-in.
fn load(files: &LayoutFiles) -> Loaded {
    for (path, project) in [(&files.project, true), (&files.user, false)] {
        match path.as_deref().and_then(layout::read) {
            Some(Ok(layout)) => return Loaded { layout, project, broken: None },
            Some(Err(e)) => return Loaded { layout: Layout::default(), project, broken: Some(e) },
            None => {}
        }
    }
    Loaded { layout: Layout::default(), project: false, broken: None }
}

/// The frame's panels.
pub(super) struct Panels {
    held: Rc<RefCell<Held>>,
    /// The views of the open panels.
    views: Vec<(SharedString, AnyView)>,
    files: LayoutFiles,
    /// The layout in use is the project's.
    project: bool,
    /// Started safe: the file is left as it is until the user restores or turns scripts on.
    safe: bool,
    unsaved: bool,
    keep: Option<&'static str>,
    saving: Option<Task<()>>,
    /// The tab shown in a narrow window's one card.
    narrow: Option<String>,
}

impl Panels {
    /// The panels `specs` as the files have them, and what to tell the user.
    pub(super) fn new(specs: Vec<PanelSpec>, files: LayoutFiles, safe: bool) -> (Self, Option<String>) {
        let found = if safe {
            Loaded { layout: Layout { scripts: false, ..Layout::default() }, project: false, broken: None }
        } else {
            load(&files)
        };
        let notice = match &found.broken {
            Some(e) => Some(format!("Layout not read, the built-in one is shown: {e}")),
            None if safe => Some("Safe start: the built-in layout, script panels off".into()),
            None => None,
        };
        let mut held = Held { specs, layout: found.layout };
        held.settle();
        let panels = Self {
            held: Rc::new(RefCell::new(held)),
            views: Vec::new(),
            files,
            project: found.project,
            safe,
            unsaved: false,
            keep: found.broken.is_some().then_some(BROKEN),
            saving: None,
            narrow: None,
        };
        (panels, notice)
    }

    /// The write that is due, when one is.
    fn due(&mut self) -> Option<Write> {
        if !std::mem::take(&mut self.unsaved) || self.safe {
            return None;
        }
        let path = if self.project { self.files.project.clone() } else { self.files.user.clone() }?;
        Some(Write { path, text: self.held.borrow().layout.text(), keep: self.keep.take() })
    }

    /// Writes what is still due when the frame or the app goes away.
    pub(super) fn save_at_the_end(cx: &mut Context<Shell>) -> [Subscription; 2] {
        let last = |shell: &mut Shell| {
            if let Some(Err(e)) = shell.panels.due().map(|w| w.run()) {
                eprintln!("layout not saved: {e}");
            }
        };
        [
            cx.on_release(move |shell, _| last(shell)),
            cx.on_app_quit(move |shell, _| {
                last(shell);
                async {}
            }),
        ]
    }

    /// The commands about panels, and one for each.
    pub(super) fn commands(&self, me: &WeakEntity<Shell>) -> Vec<CommandSpec> {
        #[derive(serde::Deserialize, schemars::JsonSchema)]
        struct Move {
            /// The panel's id.
            panel: String,
            /// left, right or bottom.
            side: String,
        }
        let (m1, m2, m3, m4) = (me.clone(), me.clone(), me.clone(), me.clone());
        let (h1, h2) = (self.held.clone(), self.held.clone());
        let mut out = vec![
            CommandSpec::new(RESTORE, "Restore the built-in layout", IconName::RotateCcw, move |window, cx| {
                let _ = m1.update(cx, |s, cx| s.restore_layout(window, cx));
            })
            .group("View")
            .hint("Put every panel back where the app has it and turn script panels off")
            .key(RESTORE_KEY),
            CommandSpec::new("shell.layout.scripts", "Script panels", standard::CODE, move |window, cx| {
                let _ = m2.update(cx, |s, cx| {
                    let on = !s.layout().scripts;
                    s.set_script_panels(on, window, cx)
                });
            })
            .group("View")
            .hint("Show or hide the panels made of scripts")
            .checked(move |_| h1.borrow().layout.scripts)
            .enabled(move |_| match h2.borrow().specs.iter().any(|p| p.script) {
                true => Ok(()),
                false => Err("There are no script panels".into()),
            }),
            CommandSpec::with_args("shell.layout.move", "Move a panel", standard::PANELS, move |a: Move, _, cx| {
                let side = match a.side.as_str() {
                    "left" => PaneSide::Left,
                    "right" => PaneSide::Right,
                    "bottom" => PaneSide::Bottom,
                    other => return Err(format!("side {other:?}: left, right or bottom")),
                };
                m3.update(cx, |s, cx| s.open_panel(&a.panel, Some(side), cx)).map_err(|e| e.to_string())??;
                Ok(Value::Null)
            })
            .group("View")
            .hint("Open a panel at the left, at the right or under the workspace"),
            CommandSpec::new(
                "shell.layout.project",
                "Keep the layout with the project",
                IconName::Folder,
                move |_, cx| {
                    let _ = m4.update(cx, |s, cx| s.keep_layout_in_project(cx));
                },
            )
            .group("View")
            .hint("Save this layout in the project's folder: whoever opens the project gets it"),
        ];
        out.extend(self.held.borrow().specs.iter().map(|p| self.command(p, me)));
        out
    }

    /// The command showing and hiding panel `p`.
    fn command(&self, p: &PanelSpec, me: &WeakEntity<Shell>) -> CommandSpec {
        let (me, id) = (me.clone(), p.id.clone());
        let (h1, i1) = (self.held.clone(), p.id.clone());
        let (h2, script) = (self.held.clone(), p.script);
        let hint =
            if p.hint.is_empty() { format!("Show or hide the {} panel", p.title).into() } else { p.hint.clone() };
        CommandSpec::new(format!("panel.{}", p.id), p.title.clone(), p.icon, move |window, cx| {
            let _ = me.update(cx, |s, cx| s.toggle_panel(&id, window, cx));
        })
        .group("Panels")
        .hint(hint)
        .checked(move |_| {
            let held = h1.borrow();
            held.in_view(&i1) && held.shown(&i1)
        })
        .enabled(move |_| match script && !h2.borrow().layout.scripts {
            true => Err("Script panels are off (View, Side panels, Script panels)".into()),
            false => Ok(()),
        })
    }

    /// The panels as entries of the View menu; none without panels.
    pub(super) fn menu(&self) -> impl Fn(&App) -> Vec<MenuItem> + use<> {
        let held = self.held.clone();
        move |_| {
            let held = held.borrow();
            if held.specs.is_empty() {
                return Vec::new();
            }
            let mut items: Vec<MenuItem> =
                held.specs.iter().map(|p| MenuItem::command(format!("panel.{}", p.id))).collect();
            items.push(MenuItem::Separator);
            for id in ["shell.layout.scripts", "shell.layout.project", RESTORE] {
                items.push(MenuItem::command(id));
            }
            vec![MenuItem::submenu_with_icon("Side panels", standard::PANELS, items)]
        }
    }
}

/// What a panel edge's drag carries: its side.
#[derive(Clone, Copy)]
struct PanelResize(PaneSide);

impl Render for PanelResize {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

fn name(side: PaneSide) -> &'static str {
    match side {
        PaneSide::Left => "left",
        PaneSide::Right => "right",
        PaneSide::Bottom => "bottom",
    }
}

impl Shell {
    /// Where the panels are now.
    pub fn layout(&self) -> Layout {
        self.panels.held.borrow().layout.clone()
    }

    /// Whether panel `id` shows now.
    pub fn panel_shown(&self, id: &str) -> bool {
        self.panels.held.borrow().in_view(id)
    }

    /// Adds panel `spec` with its command, or replaces the one with its id (its view is made
    /// again).
    pub fn add_panel(&mut self, spec: PanelSpec, cx: &mut Context<Self>) {
        self.registry.add(self.panels.command(&spec, &cx.entity().downgrade()));
        self.panels.views.retain(|(id, _)| *id != spec.id);
        {
            let mut held = self.panels.held.borrow_mut();
            match held.specs.iter_mut().find(|p| p.id == spec.id) {
                Some(p) => *p = spec,
                None => held.specs.push(spec),
            }
            held.settle();
        }
        cx.notify();
    }

    /// Takes panel `id` away, and its command; whether there was one. Its place is kept.
    pub fn remove_panel(&mut self, id: &str, cx: &mut Context<Self>) -> bool {
        self.panels.views.retain(|(p, _)| p.as_ref() != id);
        let gone = {
            let mut held = self.panels.held.borrow_mut();
            let before = held.specs.len();
            held.specs.retain(|p| p.id.as_ref() != id);
            held.specs.len() != before
        };
        if gone {
            self.registry.remove(&format!("panel.{id}"));
            cx.notify();
        }
        gone
    }

    /// Opens panel `id` and shows it: on `side`, else where it is, else on its own side.
    ///
    /// # Errors
    ///
    /// There is no such panel, or it may not be on `side`.
    pub fn open_panel(&mut self, id: &str, side: Option<PaneSide>, cx: &mut Context<Self>) -> Result<(), String> {
        {
            let mut held = self.panels.held.borrow_mut();
            let p = held.spec(id).ok_or_else(|| format!("there is no panel {id:?}"))?;
            if let Some(side) = side.filter(|s| !p.sides.contains(s)) {
                return Err(format!("the {} panel may not be at the {}", p.title, name(side)));
            }
            let home = p.home();
            let side = side.or_else(|| held.layout.side_of(id)).unwrap_or(home);
            held.layout.open(id, side);
        }
        self.panels.narrow = Some(id.to_string());
        self.layout_changed(cx);
        Ok(())
    }

    /// Closes panel `id`; its view is dropped.
    pub fn close_panel(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.panels.held.borrow_mut().layout.close(id);
        self.panels.views.retain(|(p, _)| p.as_ref() != id);
        window.focus(&self.focus, cx);
        self.layout_changed(cx);
    }

    /// Closes panel `id` when it shows, else opens it.
    pub fn toggle_panel(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.panel_shown(id) {
            self.close_panel(id, window, cx);
        } else if let Err(e) = self.open_panel(id, None, cx) {
            self.set_status(e, cx);
        }
    }

    /// Puts every panel back where the app has it and turns script panels off. The layout there
    /// was is kept beside the file (`layout.previous.json`).
    pub fn restore_layout(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        {
            let mut held = self.panels.held.borrow_mut();
            held.layout = Layout { scripts: false, ..Layout::default() };
            held.settle();
        }
        self.panels.views.clear();
        self.panels.safe = false;
        if self.panels.keep.is_none() {
            self.panels.keep = Some(PREVIOUS);
        }
        window.focus(&self.focus, cx);
        self.set_status("The built-in layout; script panels are off (View, Side panels)", cx);
        self.layout_changed(cx);
    }

    /// Turns the panels made of scripts on or off.
    pub fn set_script_panels(&mut self, on: bool, window: &mut Window, cx: &mut Context<Self>) {
        if on && std::mem::take(&mut self.panels.safe) && self.panels.files != LayoutFiles::default() {
            // The layout a safe start left alone
            self.load_layout(None, true, cx);
            return;
        }
        {
            let mut held = self.panels.held.borrow_mut();
            held.layout.scripts = on;
            held.settle();
            let scripts: Vec<SharedString> = held.specs.iter().filter(|p| p.script).map(|p| p.id.clone()).collect();
            if !on {
                self.panels.views.retain(|(id, _)| !scripts.contains(id));
            }
        }
        if !on {
            window.focus(&self.focus, cx);
        }
        self.layout_changed(cx);
    }

    /// The layout file of the project now open ([`crate::layout::project_file`]), or none: its
    /// layout is used when it has one, else the person's.
    pub fn set_project_layout(&mut self, file: Option<PathBuf>, cx: &mut Context<Self>) {
        self.set_layout_files(LayoutFiles { project: file, ..self.panels.files.clone() }, cx);
    }

    /// Keeps the layout in `files` from now on, and shows the one that is there; with none there,
    /// the built-in one (an app whose panels come and go with a setting).
    pub fn set_layout_files(&mut self, files: LayoutFiles, cx: &mut Context<Self>) {
        if self.panels.files == files {
            return;
        }
        let due = self.panels.due();
        self.panels.files = files;
        if !self.panels.safe {
            self.load_layout(due, false, cx);
        }
    }

    fn keep_layout_in_project(&mut self, cx: &mut Context<Self>) {
        if self.panels.files.project.is_none() {
            self.set_status("No project is open: the layout is kept for you", cx);
            return;
        }
        (self.panels.project, self.panels.safe) = (true, false);
        self.set_status("The layout is kept with the project", cx);
        self.layout_changed(cx);
    }

    /// Reads the layout again, off the UI thread, after the write `due`; `scripts`: with script
    /// panels on whatever it says.
    fn load_layout(&mut self, due: Option<Write>, scripts: bool, cx: &mut Context<Self>) {
        let files = self.panels.files.clone();
        self.panels.saving = Some(cx.spawn(async move |this, cx| {
            let (found, failed) = cx
                .background_executor()
                .spawn(async move {
                    let failed = due.and_then(|w| w.run().err());
                    (load(&files), failed)
                })
                .await;
            let _ = this.update(cx, |s, cx| {
                s.panels.project = found.project;
                s.panels.keep = found.broken.is_some().then_some(BROKEN);
                {
                    let mut held = s.panels.held.borrow_mut();
                    held.layout = found.layout;
                    held.layout.scripts |= scripts;
                    held.settle();
                }
                if let Some(e) = found.broken.or(failed) {
                    s.set_status(format!("Layout: {e}"), cx);
                }
                cx.notify();
            });
        }));
    }

    /// Draws the layout as it is now, and writes it once it stays still.
    fn layout_changed(&mut self, cx: &mut Context<Self>) {
        self.panels.unsaved = true;
        self.panels.saving = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SETTLED).await;
            let Ok(Some(write)) = this.update(cx, |s, _| s.panels.due()) else { return };
            let done = cx.background_executor().spawn(async move { write.run() }).await;
            if let Err(e) = done {
                let _ = this.update(cx, |s, cx| s.set_status(format!("Layout not saved: {e}"), cx));
            }
        }));
        cx.notify();
    }

    /// The panels around `workspace` (its card).
    pub(super) fn with_panels(
        &mut self,
        workspace: AnyElement,
        fit: TitleFit,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        // The views of panels that are closed now go
        {
            let held = self.panels.held.borrow();
            self.panels.views.retain(|(id, _)| held.layout.side_of(id).is_some() && held.shown(id));
        }
        let middle = h_flex().flex_1().min_h_0().w_full().gap(px(theme::PANE_GAP));
        let body = v_flex().size_full().gap(px(theme::PANE_GAP));
        if fit.drawer() {
            // One card under the workspace holds every panel
            let (tabs, size) = {
                let held = self.panels.held.borrow();
                let tabs = SIDES.into_iter().flat_map(|s| held.layout.side(s).tabs.clone());
                (tabs.filter(|t| held.shown(t)).collect::<Vec<_>>(), held.layout.bottom.size)
            };
            let active = self.panels.narrow.clone().filter(|a| tabs.contains(a)).or_else(|| tabs.first().cloned());
            let card = active.map(|active| self.panel_card(PaneSide::Bottom, &tabs, &active, size, window, cx));
            return body.child(middle.child(workspace)).children(card).into_any_element();
        }
        let [left, right, bottom] = SIDES.map(|side| {
            let (tabs, active, size) = {
                let held = self.panels.held.borrow();
                let at = held.layout.side(side);
                let active = at.active(|t| held.shown(t)).map(String::from);
                (at.tabs.iter().filter(|t| held.shown(t)).cloned().collect::<Vec<_>>(), active, at.size)
            };
            active.map(|active| self.panel_card(side, &tabs, &active, size, window, cx))
        });
        body.child(middle.children(left).child(workspace).children(right)).children(bottom).into_any_element()
    }

    /// The card of one side: its tabs, its menu, the panel shown.
    fn panel_card(
        &mut self,
        side: PaneSide,
        tabs: &[String],
        active: &str,
        size: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let buttons: Vec<AnyElement> = tabs
            .iter()
            .map(|id| {
                let spec = self.panels.held.borrow().spec(id).cloned();
                let (title, icon, hint) = match spec {
                    Some(p) => (p.title, p.icon, p.hint),
                    None => (id.clone().into(), IconName::TriangleAlert, "This panel is not here".into()),
                };
                let button = Button::new(SharedString::from(format!("panel-tab-{id}")))
                    .ghost()
                    .small()
                    .icon(icon)
                    .label(title)
                    .selected(id == active);
                let button = if hint.is_empty() { button } else { button.tooltip(hint) };
                let id = id.clone();
                button.on_click(cx.listener(move |s, _, _, cx| s.show_tab(&id, cx))).into_any_element()
            })
            .collect();
        let spec = self.panels.held.borrow().spec(active).cloned();
        let moves: Vec<MenuItem> = spec
            .iter()
            .flat_map(|p| p.sides.iter())
            .filter(|s| self.panels.held.borrow().layout.side_of(active) != Some(**s))
            .map(|s| {
                let args = json!({ "panel": active, "side": name(*s) });
                let title = match s {
                    PaneSide::Left => "Move to the left",
                    PaneSide::Right => "Move to the right",
                    PaneSide::Bottom => "Move to the bottom",
                };
                let icon = match s {
                    PaneSide::Left => IconName::PanelLeft,
                    PaneSide::Right => IconName::PanelRight,
                    PaneSide::Bottom => IconName::PanelBottom,
                };
                MenuItem::run(title, "shell.layout.move", args).icon(icon)
            })
            .collect();
        let menu = (!moves.is_empty()).then(|| {
            let (registry, items) = (self.registry.clone(), Rc::new(moves));
            icon_button(
                SharedString::from(format!("panel-menu-{}", name(side))),
                IconName::Ellipsis,
                "Where this panel is",
            )
            .dropdown_menu(move |m, window, cx| registry.fill_menu(m, &items, window, cx))
        });
        let closing = active.to_string();
        let close =
            icon_button(SharedString::from(format!("panel-close-{}", name(side))), IconName::Close, "Close this panel")
                .on_click(cx.listener(move |s, _, window, cx| s.close_panel(&closing, window, cx)));
        let content = match spec {
            Some(p) => self.panel_view(&p, window, cx).into_any_element(),
            None => EmptyState::new(
                standard::PANELS,
                format!("No panel {active:?}"),
                "The layout has a panel this app does not have now. Its place is kept: it comes back with its panel, \
                 or close it here.",
            )
            .into_any_element(),
        };
        let (axis, edge) = match side {
            PaneSide::Left => (Axis::Horizontal, HandleEdge::Trailing),
            PaneSide::Right => (Axis::Horizontal, HandleEdge::Leading),
            PaneSide::Bottom => (Axis::Vertical, HandleEdge::Leading),
        };
        let handle =
            resize_handle::<PanelResize, PanelResize>(SharedString::from(format!("panel-edge-{}", name(side))), axis)
                .inside(edge)
                .with_appearance(Rc::new(pane_edge_look))
                .on_drag(PanelResize(side), |d, _, _, cx| cx.new(|_| *d));
        let card = pane().relative().flex().flex_col().flex_none();
        let card = match side {
            PaneSide::Bottom => card.w_full().h(px(size)).max_h(relative(0.7)),
            _ => card.h_full().w(px(size)).max_w(relative(0.45)),
        };
        let bar = h_flex()
            .flex_none()
            .w_full()
            .h(px(TABS_H))
            .px(px(theme::XS))
            .gap(px(theme::XS))
            .items_center()
            .border_b_1()
            .border_color(color::border())
            .child(
                h_flex()
                    .id(SharedString::from(format!("panel-tabs-{}", name(side))))
                    .flex_1()
                    .min_w_0()
                    .gap(px(2.))
                    .overflow_x_scroll()
                    .children(buttons),
            )
            .children(menu)
            .child(close);
        card.child(bar)
            .child(div().flex_1().min_h_0().w_full().overflow_hidden().child(content))
            .child(pane_corners())
            .child(handle)
            .into_any_element()
    }

    /// The view of panel `p`, made the first time it shows.
    fn panel_view(&mut self, p: &PanelSpec, window: &mut Window, cx: &mut Context<Self>) -> AnyView {
        if let Some((_, view)) = self.panels.views.iter().find(|(id, _)| *id == p.id) {
            return view.clone();
        }
        let view = (p.view)(window, cx);
        self.panels.views.push((p.id.clone(), view.clone()));
        view
    }

    fn show_tab(&mut self, id: &str, cx: &mut Context<Self>) {
        {
            let mut held = self.panels.held.borrow_mut();
            let Some(side) = held.layout.side_of(id) else { return };
            held.layout.side_mut(side).active = Some(id.to_string());
        }
        self.panels.narrow = Some(id.to_string());
        self.layout_changed(cx);
    }

    /// Follows a panel edge's drag over the body.
    fn follow_panel_edge(&mut self, e: &DragMoveEvent<PanelResize>, cx: &mut Context<Self>) {
        let PanelResize(side) = *e.drag(cx);
        let (b, p) = (e.bounds, e.event.position);
        let (w, h) = (b.size.width.as_f32(), b.size.height.as_f32());
        let size = match side {
            PaneSide::Left => (p.x - b.origin.x).as_f32(),
            PaneSide::Right => (b.origin.x + b.size.width - p.x).as_f32(),
            PaneSide::Bottom => (b.origin.y + b.size.height - p.y).as_f32(),
        };
        let size = match side {
            PaneSide::Bottom => size.clamp(80., (h * 0.7).max(80.)),
            _ => size.clamp(MIN_PANE, (w * 0.45).max(MIN_PANE)),
        };
        self.panels.held.borrow_mut().layout.side_mut(side).size = size.round();
        self.layout_changed(cx);
    }
}

/// Lets the panels' edges be dragged over `body`.
pub(super) fn resizes(body: gpui_kit::Div, cx: &mut Context<Shell>) -> gpui_kit::Div {
    body.on_drag_move(cx.listener(|s, e: &DragMoveEvent<PanelResize>, _, cx| s.follow_panel_edge(e, cx)))
}
