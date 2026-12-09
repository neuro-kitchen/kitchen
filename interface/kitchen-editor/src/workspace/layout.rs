//! The workspace's cards on the chrome (kitchen-ui `panes`): the rail, the Scripts pane on the
//! left or the right, and one card with the editor and the tool tabs (after Zed and JetBrains).
//! The editor is the dock's centre; Console, Output, Problems and Variables start in its bottom
//! dock, and a tab dragged by its title goes anywhere: beside the editor's tab, a split beside or
//! under it, back to the bottom. The rail's foot shows and hides the bottom dock. Tabs never
//! close.

use std::sync::Arc;

use gpui_kit::base::dock::{DockArea, DockPlacement, Panel as BasePanel, PanelEvent, PanelId, PanelView};
use gpui_kit::component::dock::{Panel, PanelControl, panel_handle};
use gpui_kit::{DragMoveEvent, EntityId, FocusHandle, Focusable, WeakEntity};
use kitchen_ui::widgets::{
    PaneResize, PaneSide, RAIL_W, RailItem, RailMenu, pane, pane_corners, pane_drag_size, pane_edge, rail_groups,
};

use super::*;
use crate::console::ConsoleEvent;
use crate::panels::{self, PinnedPanel, VariablesView};

/// A workspace part shown as a tool tab.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Part {
    Console,
    Output,
    Problems,
    Variables,
}

impl Part {
    pub(super) fn icon(self) -> IconName {
        match self {
            Part::Console => IconName::SquareTerminal,
            Part::Output => IconName::FileText,
            Part::Problems => IconName::TriangleAlert,
            Part::Variables => IconName::Table,
        }
    }

    pub(super) fn name(self) -> &'static str {
        match self {
            Part::Console => "Console",
            Part::Output => "Output",
            Part::Problems => "Problems",
            Part::Variables => "Variables",
        }
    }
}

/// The Scripts pane and the dock of the editor and the tool tabs.
pub(super) struct Layout {
    area: Entity<DockArea>,
    /// The Console it was built with (another one rebuilds the tool tabs).
    console: Option<EntityId>,
    /// Each tool tab and its id in the dock.
    tabs: Vec<(Part, PanelId)>,
    scripts_open: bool,
    scripts_side: PaneSide,
    scripts_w: f32,
    _console_events: Option<Subscription>,
}

const SCRIPTS: &str = "code.scripts";
/// The bottom dock's height at the start (px).
const TOOLS_H: f32 = 280.;

/// The movable pane (Scripts).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Group {
    Scripts,
}

/// The sides Scripts moves to, with their menu names.
const SIDES: [(PaneSide, &str); 2] = [(PaneSide::Left, "Move to Left"), (PaneSide::Right, "Move to Right")];

/// `m` with the Move to items of `group` (at `current`).
pub(super) fn move_items(m: PopupMenu, me: WeakEntity<CodeWorkspace>, group: Group, current: PaneSide) -> PopupMenu {
    SIDES.iter().fold(m, |m, (side, name)| {
        let (me, side) = (me.clone(), *side);
        m.item(PopupMenuItem::new(*name).checked(side == current).on_click(move |_, _, cx| {
            let _ = me.update(cx, |w, cx| w.move_group(group, side, cx));
        }))
    })
}

impl CodeWorkspace {
    /// Builds the dock: the editor in the centre, the tool tabs at the bottom (again when the
    /// Console changed).
    fn ensure_layout(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let console = self.repl.clone();
        let console_id = console.as_ref().map(|c| c.entity_id());
        if self.layout.as_ref().is_some_and(|l| l.console == console_id) {
            return;
        }
        let me = cx.entity();
        let fresh = self.layout.is_none();
        let area = match &self.layout {
            Some(l) => l.area.clone(),
            None => kitchen_shell::container::new_tabbed_dock("kitchen-code", window, cx),
        };
        let mut tabs = Vec::new();
        let mut handles: Vec<Arc<dyn PanelView>> = Vec::new();
        let mut events = None;
        if let Some(console) = &console {
            let p = PinnedPanel::new("kitchen.console", Part::Console.icon(), "Console", console.clone(), cx);
            tabs.push((Part::Console, PanelId::from(p.entity_id())));
            handles.push(panel_handle(p));
            events =
                Some(cx.subscribe_in(console, window, |w, _, e: &ConsoleEvent, window, cx| {
                    w.console_event(e, window, cx)
                }));
        }
        for part in [Part::Output, Part::Problems] {
            let p = PartPanel::new(me.clone(), part, cx);
            tabs.push((part, PanelId::from(p.entity_id())));
            handles.push(panel_handle(p));
        }
        if let Some(console) = &console {
            let variables = cx.new(|cx| VariablesView::new(console.clone(), cx));
            let p = PinnedPanel::new("kitchen.variables", Part::Variables.icon(), "Variables", variables, cx);
            tabs.push((Part::Variables, PanelId::from(p.entity_id())));
            handles.push(panel_handle(p));
        }
        let editor = panel_handle(EditorPanel::new(me.clone(), cx));
        area.update(cx, |a, cx| {
            a.set_center(panels::group(vec![editor], cx), window, cx);
            a.set_dock(DockPlacement::Bottom, panels::group(handles, cx), window, cx);
            if fresh {
                a.set_dock_size(DockPlacement::Bottom, px(TOOLS_H), window, cx);
            }
        });
        let old = self.layout.take();
        self.layout = Some(Layout {
            area,
            console: console_id,
            tabs,
            scripts_open: old.as_ref().is_none_or(|l| l.scripts_open),
            scripts_side: old.as_ref().map_or(PaneSide::Left, |l| l.scripts_side),
            scripts_w: old.as_ref().map_or(248., |l| l.scripts_w),
            _console_events: events,
        });
    }

    /// The Console asked for the cell or line an output came from.
    fn console_event(&mut self, e: &ConsoleEvent, window: &mut Window, cx: &mut Context<Self>) {
        if let ConsoleEvent::Show { file, line } = e
            && self.open_path(file, window, cx)
            && let Some(editor) = self.editor()
        {
            // The event's line counts from 0, go_to_line's from 1
            let line = *line + 1;
            editor.update(cx, |e, cx| e.go_to_line(line, window, cx));
        }
    }

    /// Shows tool tab `part` wherever it is, the bottom dock opened.
    pub(super) fn show_part(&mut self, part: Part, window: &mut Window, cx: &mut Context<Self>) {
        let Some(l) = &mut self.layout else { return };
        let Some(id) = l.tabs.iter().find(|(p, _)| *p == part).map(|(_, id)| *id) else { return };
        l.area.update(cx, |a, cx| {
            // Only the dock that holds the tab opens (opening another shows that dock's own tab)
            for place in [DockPlacement::Bottom, DockPlacement::Left, DockPlacement::Right] {
                if a.layout(place).is_some_and(|t| t.contains_panel(id)) && !a.is_dock_open(place) {
                    a.toggle_dock(place, window, cx);
                }
            }
            a.select_panel(id, window, cx)
        });
        cx.notify();
    }

    /// Scripts shows.
    pub(super) fn scripts_open(&self) -> bool {
        self.layout.as_ref().is_some_and(|l| l.scripts_open)
    }

    /// Shows or hides Scripts.
    pub(super) fn toggle_scripts(&mut self, cx: &mut Context<Self>) {
        if let Some(l) = &mut self.layout {
            l.scripts_open = !l.scripts_open;
        }
        cx.notify();
    }

    /// The bottom dock shows.
    pub(super) fn bottom_open(&self, cx: &App) -> bool {
        self.layout.as_ref().is_some_and(|l| l.area.read(cx).is_dock_open(DockPlacement::Bottom))
    }

    /// Shows or hides the bottom dock.
    pub(super) fn toggle_bottom(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(l) = &self.layout {
            l.area.update(cx, |a, cx| a.toggle_dock(DockPlacement::Bottom, window, cx));
        }
        cx.notify();
    }

    /// Hides Scripts and the bottom dock, or shows both when both are hidden.
    pub(super) fn toggle_all(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let any = self.scripts_open() || self.bottom_open(cx);
        if self.scripts_open() == any {
            self.toggle_scripts(cx);
        }
        if self.bottom_open(cx) == any {
            self.toggle_bottom(window, cx);
        }
    }

    /// Moves `group` to `side`.
    pub(super) fn move_group(&mut self, group: Group, side: PaneSide, cx: &mut Context<Self>) {
        let Some(l) = &mut self.layout else { return };
        match group {
            Group::Scripts => {
                l.scripts_side = side;
                l.scripts_open = true;
            }
        }
        cx.notify();
    }

    /// Where `group` sits.
    pub(super) fn group_side(&self, group: Group) -> PaneSide {
        match (&self.layout, group) {
            (Some(l), Group::Scripts) => l.scripts_side,
            (None, Group::Scripts) => PaneSide::Left,
        }
    }

    /// The rail: Scripts (the status bar toggles the bottom dock).
    fn rail(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let me = cx.entity().downgrade();
        let l = self.layout.as_ref();
        let menu: RailMenu = {
            let (me, side) = (me.clone(), self.group_side(Group::Scripts));
            Rc::new(move |m, _, _| move_items(m, me.clone(), Group::Scripts, side))
        };
        let scripts = RailItem {
            id: "code-rail-scripts".into(),
            icon: Icon::new(IconName::Folder),
            tip: "Scripts".into(),
            selected: l.is_some_and(|l| l.scripts_open),
            on_click: Box::new({
                let me = me.clone();
                move |_, cx| {
                    let _ = me.update(cx, |w, cx| {
                        if let Some(l) = &mut w.layout {
                            l.scripts_open = !l.scripts_open;
                        }
                        cx.notify();
                    });
                }
            }),
            menu: Some(menu),
        };
        rail_groups(vec![vec![scripts]], vec![])
    }
}

impl Render for CodeWorkspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.ensure_layout(window, cx);
        if let Some(part) = self.reveal.take() {
            self.show_part(part, window, cx);
        }
        let rail = self.rail(cx);
        let Some(l) = self.layout.as_ref() else { return div().into_any_element() };
        let gap = theme::PANE_GAP;
        let side = l.scripts_side;
        let scripts = l.scripts_open.then(|| {
            // A left pane starts after the rail; a right one at the root's edge
            let offset = if side == PaneSide::Left { RAIL_W + 2. * gap } else { gap };
            pane()
                .relative()
                .flex_none()
                .w(px(l.scripts_w))
                .h_full()
                .child(self.files_pane(cx))
                .child(pane_corners())
                .child(pane_edge(SCRIPTS, side, offset))
        });
        let (left, right) = if side == PaneSide::Left { (scripts, None) } else { (None, scripts) };
        let dock = pane().relative().flex_1().min_w_0().h_full().child(l.area.clone()).child(pane_corners());
        h_flex()
            .size_full()
            .p(px(gap))
            .gap(px(gap))
            .bg(color::chrome())
            .on_drag_move(cx.listener(|w, e: &DragMoveEvent<PaneResize>, _, cx| {
                let (key, size) = pane_drag_size(e, cx);
                if let Some(l) = &mut w.layout
                    && key == SCRIPTS
                {
                    l.scripts_w = size;
                    cx.notify();
                }
            }))
            .child(rail)
            .children(left)
            .child(dock)
            .children(right)
            .into_any_element()
    }
}

/// The editor as the dock's centre tab: the open script's name, its bar and code.
pub struct EditorPanel {
    ws: Entity<CodeWorkspace>,
    focus: FocusHandle,
    _ws: Subscription,
}

impl EditorPanel {
    fn new(ws: Entity<CodeWorkspace>, cx: &mut App) -> Entity<Self> {
        cx.new(|cx| {
            let _ws = cx.observe(&ws, |_, _, cx| cx.notify());
            Self { ws, focus: cx.focus_handle(), _ws }
        })
    }
}

impl EventEmitter<PanelEvent> for EditorPanel {}

impl Focusable for EditorPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl BasePanel for EditorPanel {
    fn panel_name(&self) -> &'static str {
        "kitchen.code.editor"
    }

    fn closable(&self, _: &App) -> bool {
        false
    }

    fn zoomable(&self, _: &App) -> bool {
        true
    }
}

impl Panel for EditorPanel {
    fn title(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let w = self.ws.read(cx);
        let name = w.selected().map_or_else(
            || "Editor".to_string(),
            |s| s.path.file_name().map_or_else(|| "Editor".into(), |n| n.to_string_lossy().into_owned()),
        );
        let text = if w.dirty { format!("{name} ●") } else { name };
        panels::tab_title(IconName::FileCode, text)
    }

    fn zoom_control(&self, _: &App) -> Option<PanelControl> {
        Some(PanelControl::Toolbar)
    }

    fn inner_padding(&self, _: &App) -> bool {
        false
    }
}

impl Render for EditorPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let body = self.ws.update(cx, |w, cx| w.editor_part(window, cx));
        div().size_full().min_h_0().child(body)
    }
}

/// A workspace part as a pinned tab (Output, Problems).
pub struct PartPanel {
    ws: Entity<CodeWorkspace>,
    part: Part,
    focus: FocusHandle,
    _ws: Subscription,
}

impl PartPanel {
    fn new(ws: Entity<CodeWorkspace>, part: Part, cx: &mut App) -> Entity<Self> {
        cx.new(|cx| {
            let _ws = cx.observe(&ws, |_, _, cx| cx.notify());
            Self { ws, part, focus: cx.focus_handle(), _ws }
        })
    }
}

impl EventEmitter<PanelEvent> for PartPanel {}

impl Focusable for PartPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl BasePanel for PartPanel {
    fn panel_name(&self) -> &'static str {
        match self.part {
            Part::Problems => "kitchen.code.problems",
            _ => "kitchen.code.output",
        }
    }

    fn closable(&self, _: &App) -> bool {
        false
    }

    fn zoomable(&self, _: &App) -> bool {
        true
    }
}

impl Panel for PartPanel {
    fn title(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let w = self.ws.read(cx);
        let text = match self.part {
            Part::Output if w.running.is_some() => "Output · running".to_string(),
            Part::Problems => match w.problems(cx).len() {
                0 => "Problems".into(),
                n => format!("Problems {n}"),
            },
            p => p.name().into(),
        };
        panels::tab_title(self.part.icon(), text)
    }

    fn zoom_control(&self, _: &App) -> Option<PanelControl> {
        Some(PanelControl::Toolbar)
    }
}

impl Render for PartPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let part = self.part;
        let body = self.ws.update(cx, |w, cx| match part {
            Part::Problems => w.problems_view(cx).into_any_element(),
            _ => w.output_view().into_any_element(),
        });
        div().size_full().min_h_0().child(body)
    }
}
