//! The workspace's cards on the chrome, as every workspace lays them out (kitchen-ui `panes`): a
//! rail and the Scripts pane on the left, the editor in the centre, the pinned group and its rail
//! on the right. A rail shows one pane per side; a click on the shown one hides it. The pinned
//! group is a dock inside its card: Console, Output, Problems and Variables are tabs that move,
//! split and zoom there, and never close.

use std::sync::Arc;

use gpui_kit::base::dock::{DockArea, Panel as BasePanel, PanelEvent, PanelId, PanelView};
use gpui_kit::component::dock::{Panel, PanelControl, panel_handle};
use gpui_kit::{DragMoveEvent, EntityId, FocusHandle, Focusable};
use kitchen_ui::widgets::{PaneResize, PaneSide, RAIL_W, RailItem, pane, pane_drag_size, pane_edge, rail};

use super::*;
use crate::console::ConsoleEvent;
use crate::panels::{self, PinnedPanel, VariablesView};

/// A workspace part shown as a pinned tab.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Part {
    Console,
    Output,
    Problems,
    Variables,
}

impl Part {
    const ALL: [Part; 4] = [Part::Console, Part::Output, Part::Problems, Part::Variables];

    fn icon(self) -> IconName {
        match self {
            Part::Console => IconName::SquareTerminal,
            Part::Output => IconName::FileText,
            Part::Problems => IconName::TriangleAlert,
            Part::Variables => IconName::Table,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Part::Console => "Console",
            Part::Output => "Output",
            Part::Problems => "Problems",
            Part::Variables => "Variables",
        }
    }
}

/// The cards and the pinned group's dock.
pub(super) struct Layout {
    area: Entity<DockArea>,
    /// The Console it was built with (another one rebuilds the pinned group).
    console: Option<EntityId>,
    /// Each pinned tab there and its id in the dock.
    tabs: Vec<(Part, PanelId)>,
    scripts_open: bool,
    scripts_w: f32,
    pinned_open: bool,
    pinned_w: f32,
    /// The tab the rail last showed.
    shown: Part,
    _console_events: Option<Subscription>,
}

const SCRIPTS: &str = "code.scripts";
const PINNED: &str = "code.pinned";

impl CodeWorkspace {
    /// Builds the pinned group's dock, or again when the Console changed.
    fn ensure_layout(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let console = self.repl.clone();
        let console_id = console.as_ref().map(|c| c.entity_id());
        if self.layout.as_ref().is_some_and(|l| l.console == console_id) {
            return;
        }
        let me = cx.entity();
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
        area.update(cx, |a, cx| {
            let group = panels::group(handles, cx);
            a.set_center(group, window, cx)
        });
        let old = self.layout.take();
        let shown = tabs[0].0;
        self.layout = Some(Layout {
            area,
            console: console_id,
            tabs,
            scripts_open: old.as_ref().is_none_or(|l| l.scripts_open),
            scripts_w: old.as_ref().map_or(248., |l| l.scripts_w),
            pinned_open: old.as_ref().is_none_or(|l| l.pinned_open),
            pinned_w: old.as_ref().map_or(400., |l| l.pinned_w),
            shown,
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

    /// Shows pinned tab `part`, its card opened.
    fn show_part(&mut self, part: Part, window: &mut Window, cx: &mut Context<Self>) {
        let Some(l) = &mut self.layout else { return };
        let Some(id) = l.tabs.iter().find(|(p, _)| *p == part).map(|(_, id)| *id) else { return };
        l.pinned_open = true;
        l.shown = part;
        l.area.update(cx, |a, cx| a.select_panel(id, window, cx));
        cx.notify();
    }

    /// A click on a right-rail icon: shows its tab, or hides the card when it already shows.
    fn click_part(&mut self, part: Part, window: &mut Window, cx: &mut Context<Self>) {
        match &mut self.layout {
            Some(l) if l.pinned_open && l.shown == part => {
                l.pinned_open = false;
                cx.notify();
            }
            _ => self.show_part(part, window, cx),
        }
    }

    fn rails(&self, cx: &mut Context<Self>) -> (impl IntoElement + use<>, impl IntoElement + use<>) {
        let me = cx.entity().downgrade();
        let l = self.layout.as_ref();
        let scripts_open = l.is_some_and(|l| l.scripts_open);
        let left = rail(vec![RailItem {
            id: "code-rail-scripts".into(),
            icon: Icon::new(IconName::Folder),
            tip: "Scripts".into(),
            selected: scripts_open,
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
        }]);
        let present: Vec<Part> =
            Part::ALL.into_iter().filter(|p| l.is_some_and(|l| l.tabs.iter().any(|t| t.0 == *p))).collect();
        let right = rail(
            present
                .into_iter()
                .map(|part| {
                    let me = me.clone();
                    RailItem {
                        id: SharedString::from(format!("code-rail-{}", part.name().to_lowercase())),
                        icon: Icon::new(part.icon()),
                        tip: part.name().into(),
                        selected: l.is_some_and(|l| l.pinned_open && l.shown == part),
                        on_click: Box::new(move |window, cx| {
                            let _ = me.update(cx, |w, cx| w.click_part(part, window, cx));
                        }),
                    }
                })
                .collect(),
        );
        (left, right)
    }
}

impl Render for CodeWorkspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.ensure_layout(window, cx);
        if let Some(part) = self.reveal.take() {
            self.show_part(part, window, cx);
        }
        let (left_rail, right_rail) = self.rails(cx);
        let scripts = self.layout.as_ref().filter(|l| l.scripts_open).map(|l| l.scripts_w);
        let pinned = self.layout.as_ref().filter(|l| l.pinned_open).map(|l| (l.pinned_w, l.area.clone()));
        // A side pane starts after its rail and a gap
        let offset = RAIL_W + theme::PANE_GAP;
        let files = scripts.map(|w| {
            pane().relative().flex_none().w(px(w)).h_full().child(self.files_pane(cx)).child(pane_edge(
                SCRIPTS,
                PaneSide::Left,
                offset,
            ))
        });
        let editor = pane().flex_1().min_w_0().h_full().child(self.editor_part(window, cx));
        let pinned = pinned.map(|(w, area)| {
            pane().relative().flex_none().w(px(w)).h_full().child(area).child(pane_edge(
                PINNED,
                PaneSide::Right,
                offset,
            ))
        });
        div()
            .flex()
            .flex_row()
            .size_full()
            .p(px(theme::PANE_GAP))
            .gap(px(theme::PANE_GAP))
            .bg(color::chrome())
            .on_drag_move(cx.listener(|w, e: &DragMoveEvent<PaneResize>, _, cx| {
                let (key, size) = pane_drag_size(e, cx);
                if let Some(l) = &mut w.layout {
                    if key == SCRIPTS {
                        l.scripts_w = size;
                    } else if key == PINNED {
                        l.pinned_w = size;
                    }
                    cx.notify();
                }
            }))
            .child(left_rail)
            .children(files)
            .child(editor)
            .children(pinned)
            .child(right_rail)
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
