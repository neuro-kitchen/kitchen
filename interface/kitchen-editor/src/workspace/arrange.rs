//! Arranging the dock from keys and menus: a tool tab toggled (Ctrl+` shows the Console, or hides
//! its dock when it is the tab showing), and a script tab moved into a group beside its own (Split
//! Right / Split Down) to see two scripts side by side.

use gpui_kit::base::Placement;
use gpui_kit::base::dock::{DockPlacement, InsertTarget, PaneRef, PanelId};

use super::layout::Part;
use super::*;

impl CodeWorkspace {
    /// Whether `part` is the tab showing in an open side dock.
    pub(super) fn part_showing(&self, part: Part, cx: &App) -> Option<DockPlacement> {
        let l = self.layout.as_ref()?;
        let id = l.tabs.iter().find(|(p, _)| *p == part)?.1;
        let a = l.area.read(cx);
        [DockPlacement::Bottom, DockPlacement::Left, DockPlacement::Right]
            .into_iter()
            .find(|place| a.is_dock_open(*place) && a.layout(*place).is_some_and(|t| active_in(t, id)))
    }

    /// Shows `part`, or hides its dock when it is the tab showing there (VS Code's Ctrl+`).
    pub(super) fn toggle_part(&mut self, part: Part, window: &mut Window, cx: &mut Context<Self>) {
        match (self.part_showing(part, cx), &self.layout) {
            (Some(place), Some(l)) => {
                l.area.update(cx, |a, cx| a.toggle_dock(place, window, cx));
                cx.notify();
            }
            _ => self.show_part(part, window, cx),
        }
    }

    /// Moves the open script's tab into a new group beside its own (`Right` or `Bottom`), so two
    /// scripts show side by side. Its group needs another tab to keep.
    pub(super) fn split_tab(&mut self, placement: Placement, window: &mut Window, cx: &mut Context<Self>) {
        let Some(path) = self.selected().map(|s| s.path.clone()) else { return };
        let Some(l) = &self.layout else { return };
        let Some(id) = l.editors.iter().find(|e| e.0 == path).map(|e| e.1) else { return };
        let area = l.area.clone();
        let (node, alone) = {
            let a = area.read(cx);
            let Some(tree) = a.layout(DockPlacement::Center) else { return };
            let Some(node) = tree.find_panel_node(id) else { return };
            let alone = tree
                .find_node(node)
                .is_some_and(|n| matches!(n.kind(), PaneRef::Tabs { panels, .. } if panels.len() < 2));
            (node, alone)
        };
        if alone {
            self.message = Some((false, "Open another script in this group first, then split".into()));
            cx.notify();
            return;
        }
        area.update(cx, |a, cx| {
            a.move_panel(id, InsertTarget::Split { node, placement, size: None }, window, cx);
            a.select_panel(id, window, cx);
        });
        cx.notify();
    }
}

impl CodeWorkspace {
    /// How many groups of script tabs the editor shows (two side by side after a split).
    pub fn editor_groups(&self, cx: &App) -> usize {
        let Some(l) = &self.layout else { return 0 };
        let Some(tree) = l.area.read(cx).layout(DockPlacement::Center) else { return 0 };
        let mut n = 0;
        tree.root().walk(&mut |node| {
            if let PaneRef::Tabs { panels, .. } = node.kind()
                && panels.iter().any(|p| l.editors.iter().any(|e| e.1 == *p))
            {
                n += 1;
            }
        });
        n
    }

    /// A script dropped on the editor: opened in a tab, and with `beside` moved into a new group
    /// to the right. A folder is not opened.
    pub(super) fn open_dropped(&mut self, path: &Path, beside: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(i) = self.scripts.iter().position(|s| s.path == path) else { return };
        self.select(i, window, cx);
        if beside {
            self.split_tab(Placement::Right, window, cx);
        }
    }
}

/// Whether panel `id` is the active tab of its group in `tree`.
fn active_in(tree: &gpui_kit::base::dock::PaneTree, id: PanelId) -> bool {
    tree.find_panel_node(id).and_then(|n| tree.find_node(n)).is_some_and(|n| match n.kind() {
        PaneRef::Tabs { panels, active_ix } => panels.get(active_ix) == Some(&id),
        PaneRef::Split { .. } => false,
    })
}
