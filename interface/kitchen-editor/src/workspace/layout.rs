//! The workspace's cards on the chrome, as every workspace lays them out (kitchen-ui `panes`): one
//! rail on the left with every pane's icon, the editor in the centre, the Scripts pane and the
//! pinned group around it. Each sits left, right or at the bottom (after JetBrains' tool windows):
//! an icon's context menu or the pane's own moves it, and moving onto the other's side swaps
//! them. A click on the shown pane's icon hides it. The pinned group is a dock inside its card:
//! Console, Output, Problems and Variables are tabs that move, split and zoom there, and never
//! close.

use std::sync::Arc;

use gpui_kit::base::dock::{DockArea, Panel as BasePanel, PanelEvent, PanelId, PanelView};
use gpui_kit::component::dock::{Panel, PanelControl, panel_handle};
use gpui_kit::{AnyElement, DragMoveEvent, EntityId, FocusHandle, Focusable, WeakEntity};
use kitchen_ui::widgets::{
    PaneResize, PaneSide, RAIL_W, RailItem, RailMenu, pane, pane_corners, pane_drag_size, pane_edge, rail_groups,
};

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
    scripts_side: PaneSide,
    /// Its width at a side, its height at the bottom.
    scripts_w: f32,
    scripts_h: f32,
    pinned_open: bool,
    pinned_side: PaneSide,
    pinned_w: f32,
    pinned_h: f32,
    /// The tab the rail last showed.
    shown: Part,
    _console_events: Option<Subscription>,
}

const SCRIPTS: &str = "code.scripts";
const PINNED: &str = "code.pinned";

/// The two movable panes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Group {
    Scripts,
    Pinned,
}

/// The sides a pane moves to, with their menu names.
const SIDES: [(PaneSide, &str); 3] =
    [(PaneSide::Left, "Move to Left"), (PaneSide::Right, "Move to Right"), (PaneSide::Bottom, "Move to Bottom")];

/// A pane at `mine` moved to `side`, and the other pane (at `other`): it takes `mine` when it
/// sat at `side`.
fn moved(mine: PaneSide, other: PaneSide, side: PaneSide) -> (PaneSide, PaneSide) {
    (side, if other == side { mine } else { other })
}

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
            scripts_side: old.as_ref().map_or(PaneSide::Left, |l| l.scripts_side),
            scripts_w: old.as_ref().map_or(248., |l| l.scripts_w),
            scripts_h: old.as_ref().map_or(220., |l| l.scripts_h),
            pinned_open: old.as_ref().is_none_or(|l| l.pinned_open),
            pinned_side: old.as_ref().map_or(PaneSide::Right, |l| l.pinned_side),
            pinned_w: old.as_ref().map_or(400., |l| l.pinned_w),
            pinned_h: old.as_ref().map_or(280., |l| l.pinned_h),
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

    /// A click on a pinned tab's rail icon: shows its tab, or hides the card when it already shows.
    fn click_part(&mut self, part: Part, window: &mut Window, cx: &mut Context<Self>) {
        match &mut self.layout {
            Some(l) if l.pinned_open && l.shown == part => {
                l.pinned_open = false;
                cx.notify();
            }
            _ => self.show_part(part, window, cx),
        }
    }

    /// Moves `group` to `side`; the other pane, when it sits there, takes `group`'s old side.
    pub(super) fn move_group(&mut self, group: Group, side: PaneSide, cx: &mut Context<Self>) {
        let Some(l) = &mut self.layout else { return };
        let (mine, other) = match group {
            Group::Scripts => (&mut l.scripts_side, &mut l.pinned_side),
            Group::Pinned => (&mut l.pinned_side, &mut l.scripts_side),
        };
        (*mine, *other) = moved(*mine, *other, side);
        match group {
            Group::Scripts => l.scripts_open = true,
            Group::Pinned => l.pinned_open = true,
        }
        cx.notify();
    }

    /// Where `group` sits.
    pub(super) fn group_side(&self, group: Group) -> PaneSide {
        match (&self.layout, group) {
            (Some(l), Group::Scripts) => l.scripts_side,
            (Some(l), Group::Pinned) => l.pinned_side,
            (None, Group::Scripts) => PaneSide::Left,
            (None, Group::Pinned) => PaneSide::Right,
        }
    }

    /// The rail: each pane's icons, the side panes' at its head and the bottom ones' at its foot.
    fn rail(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let me = cx.entity().downgrade();
        let l = self.layout.as_ref();
        let menu = |group: Group| -> RailMenu {
            let (me, side) = (me.clone(), self.group_side(group));
            Rc::new(move |m, _, _| move_items(m, me.clone(), group, side))
        };
        let scripts = vec![RailItem {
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
            menu: Some(menu(Group::Scripts)),
        }];
        let pinned_menu = menu(Group::Pinned);
        let pinned: Vec<RailItem> = Part::ALL
            .into_iter()
            .filter(|p| l.is_some_and(|l| l.tabs.iter().any(|t| t.0 == *p)))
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
                    menu: Some(pinned_menu.clone()),
                }
            })
            .collect();
        // Left first, then right; the bottom ones at the foot
        let mut groups = [(self.group_side(Group::Scripts), scripts), (self.group_side(Group::Pinned), pinned)];
        groups.sort_by_key(|(side, _)| *side as u8);
        let (mut top, mut bottom) = (Vec::new(), Vec::new());
        for (side, items) in groups {
            if side == PaneSide::Bottom { bottom.push(items) } else { top.push(items) }
        }
        rail_groups(top, bottom)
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
        // A pane, sized for its side, with its handle; the left one starts after the rail
        let card = |key: &'static str, side: PaneSide, w: f32, h: f32, body: AnyElement| {
            let card = pane().relative().flex_none();
            let card = match side {
                PaneSide::Bottom => card.flex_1().min_w_0().h(px(h)),
                _ => card.w(px(w)).h_full(),
            };
            let offset = match side {
                PaneSide::Left => RAIL_W + 2. * gap,
                _ => gap,
            };
            card.child(body).child(pane_corners()).child(pane_edge(key, side, offset)).into_any_element()
        };
        let mut sides: Vec<(PaneSide, AnyElement)> = Vec::new();
        if l.scripts_open {
            let body = self.files_pane(cx).into_any_element();
            sides.push((l.scripts_side, card(SCRIPTS, l.scripts_side, l.scripts_w, l.scripts_h, body)));
        }
        if l.pinned_open {
            let body = div().size_full().child(l.area.clone()).into_any_element();
            sides.push((l.pinned_side, card(PINNED, l.pinned_side, l.pinned_w, l.pinned_h, body)));
        }
        let mut take = |side: PaneSide| sides.iter().position(|(s, _)| *s == side).map(|i| sides.remove(i).1);
        let (left, right, bottom) = (take(PaneSide::Left), take(PaneSide::Right), take(PaneSide::Bottom));
        let editor =
            pane().relative().flex_1().min_w_0().h_full().child(self.editor_part(window, cx)).child(pane_corners());
        let row = h_flex().flex_1().min_h_0().gap(px(gap)).children(left).child(editor).children(right);
        h_flex()
            .size_full()
            .p(px(gap))
            .gap(px(gap))
            .bg(color::chrome())
            .on_drag_move(cx.listener(|w, e: &DragMoveEvent<PaneResize>, _, cx| {
                let (key, size) = pane_drag_size(e, cx);
                let bottom = e.drag(cx).side == PaneSide::Bottom;
                if let Some(l) = &mut w.layout {
                    match (key, bottom) {
                        (SCRIPTS, false) => l.scripts_w = size,
                        (SCRIPTS, true) => l.scripts_h = size,
                        (PINNED, false) => l.pinned_w = size,
                        (PINNED, true) => l.pinned_h = size,
                        _ => {}
                    }
                    cx.notify();
                }
            }))
            .child(rail)
            .child(v_flex().flex_1().min_w_0().h_full().gap(px(gap)).child(row).children(bottom))
            .into_any_element()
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

    fn dropdown_menu(&mut self, menu: PopupMenu, _: &mut Window, cx: &mut Context<Self>) -> PopupMenu {
        let side = self.ws.read(cx).group_side(Group::Pinned);
        move_items(menu, self.ws.downgrade(), Group::Pinned, side)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn moving_onto_the_other_panes_side_swaps_them() {
        use PaneSide::*;
        assert_eq!(moved(Left, Right, Right), (Right, Left));
        assert_eq!(moved(Right, Left, Bottom), (Bottom, Left));
        assert_eq!(moved(Bottom, Left, Left), (Left, Bottom));
    }
}
