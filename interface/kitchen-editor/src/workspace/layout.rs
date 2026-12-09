//! The workspace as a dock: Scripts on the left, the editor in the centre, the pinned group on the
//! right (Console, Output, Problems, Variables). Every part moves to another dock or zooms; none
//! closes, a dock minimises instead.

use std::sync::Arc;

use gpui_kit::base::dock::{DockArea, DockLayout, DockPlacement, Panel as BasePanel, PanelEvent, PanelId, PanelView};
use gpui_kit::component::dock::{Panel, PanelControl, panel_handle};
use gpui_kit::{EntityId, FocusHandle, Focusable};

use super::*;
use crate::console::ConsoleEvent;
use crate::panels::{self, PinnedPanel, VariablesView};

/// A part of the workspace, as a dock tab.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Part {
    Scripts,
    Editor,
    Output,
    Problems,
}

/// The dock and what it holds.
pub(super) struct Layout {
    area: Entity<DockArea>,
    /// The Console it was built with (another one rebuilds the pinned group).
    console: Option<EntityId>,
    output: PanelId,
    _console_events: Option<Subscription>,
}

/// The first width of the side docks.
const SCRIPTS_W: f32 = 248.;
const PINNED_W: f32 = 400.;

impl CodeWorkspace {
    /// Builds the dock, or the pinned group again when the Console changed.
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
        let output = PartPanel::new(me.clone(), Part::Output, cx);
        let output_id = PanelId::from(output.entity_id());
        let mut pinned: Vec<Arc<dyn PanelView>> =
            vec![panel_handle(output), panel_handle(PartPanel::new(me.clone(), Part::Problems, cx))];
        let mut events = None;
        if let Some(console) = &console {
            let variables = cx.new(|cx| VariablesView::new(console.clone(), cx));
            pinned.insert(0, panel_handle(PinnedPanel::new("kitchen.console", IconName::SquareTerminal, "Console", console.clone(), cx)));
            pinned.push(panel_handle(PinnedPanel::new("kitchen.variables", IconName::Table, "Variables", variables, cx)));
            events = Some(cx.subscribe_in(console, window, |w, _, e: &ConsoleEvent, window, cx| w.console_event(e, window, cx)));
        }
        let (scripts, editor) = (PartPanel::new(me.clone(), Part::Scripts, cx), PartPanel::new(me, Part::Editor, cx));
        area.update(cx, |a, cx| {
            if fresh {
                a.set_center(DockLayout::tabs().panel_view(panel_handle(editor), cx), window, cx);
                a.set_dock(DockPlacement::Left, DockLayout::tabs().panel_view(panel_handle(scripts), cx), window, cx);
                a.set_dock_size(DockPlacement::Left, px(SCRIPTS_W), window, cx);
            }
            a.set_dock(DockPlacement::Right, panels::group(pinned, cx), window, cx);
            if fresh {
                a.set_dock_size(DockPlacement::Right, px(PINNED_W), window, cx);
            }
        });
        self.layout = Some(Layout { area, console: console_id, output: output_id, _console_events: events });
    }

    /// The Console asked for the cell or line an output came from.
    fn console_event(&mut self, e: &ConsoleEvent, window: &mut Window, cx: &mut Context<Self>) {
        if let ConsoleEvent::Show { file, line } = e
            && self.open_path(file, window, cx)
            && let Some(editor) = self.editor()
        {
            let line = *line;
            editor.update(cx, |e, cx| e.go_to_line(line, window, cx));
        }
    }

    /// Shows or minimises the dock at `placement` (Scripts: left, the pinned group: right).
    pub(super) fn toggle_side(&mut self, placement: DockPlacement, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(l) = &self.layout {
            l.area.update(cx, |a, cx| a.toggle_dock(placement, window, cx));
        }
    }

    /// Whether the dock at `placement` shows.
    pub(super) fn side_open(&self, placement: DockPlacement, cx: &App) -> bool {
        self.layout.as_ref().is_some_and(|l| l.area.read(cx).is_dock_open(placement))
    }

    /// Brings the part asked for to the front, its dock opened.
    fn reveal_part(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(part), Some(l)) = (self.reveal.take(), &self.layout) else { return };
        if part != Part::Output {
            return;
        }
        let id = l.output;
        l.area.update(cx, |a, cx| {
            if !a.is_dock_open(DockPlacement::Right) {
                a.toggle_dock(DockPlacement::Right, window, cx);
            }
            a.select_panel(id, window, cx);
        });
    }
}

impl Render for CodeWorkspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.ensure_layout(window, cx);
        self.reveal_part(window, cx);
        div().size_full().min_w_0().children(self.layout.as_ref().map(|l| l.area.clone()))
    }
}

/// A part of the workspace as a dock tab that never closes.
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
            Part::Scripts => "kitchen.code.scripts",
            Part::Editor => "kitchen.code.editor",
            Part::Output => "kitchen.code.output",
            Part::Problems => "kitchen.code.problems",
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
        let (icon, text) = match self.part {
            Part::Scripts => (IconName::Folder, "Scripts".to_string()),
            Part::Editor => match w.selected() {
                Some(s) => (
                    if s.language == CodeLanguage::Rust { IconName::FileCode } else { IconName::FileText },
                    format!("{}{}", s.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| s.name()), if w.dirty { " ●" } else { "" }),
                ),
                None => (IconName::FileText, "Editor".into()),
            },
            Part::Output if w.running.is_some() => (IconName::SquareTerminal, "Output · running".into()),
            Part::Output => (IconName::SquareTerminal, "Output".into()),
            Part::Problems => match w.problems(cx).len() {
                0 => (IconName::TriangleAlert, "Problems".into()),
                n => (IconName::TriangleAlert, format!("Problems {n}")),
            },
        };
        panels::tab_title(icon, text)
    }

    fn zoom_control(&self, _: &App) -> Option<PanelControl> {
        Some(PanelControl::Toolbar)
    }
}

impl Render for PartPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let part = self.part;
        let body = self.ws.update(cx, |w, cx| match part {
            Part::Scripts => w.files_pane(cx).into_any_element(),
            Part::Editor => w.editor_part(window, cx),
            Part::Output => w.output_view().into_any_element(),
            Part::Problems => w.problems_view(cx).into_any_element(),
        });
        div().size_full().min_h_0().child(body)
    }
}
