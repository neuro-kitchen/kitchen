//! One selection per workspace, shared by every view: selecting a unit in the raster
//! highlights its spikes in the plots, its keypoints over the video. The data is kitchen-scene's
//! [`Selection`]; this entity tells the views when it changes.

use gpui_kit::{Context, EventEmitter};
use kitchen_scene::{EntityId, InstanceKey, Selected, Selection};

/// The selection changed.
#[derive(Clone, Debug, PartialEq)]
pub struct SelectionChanged;

/// The workspace's selection.
#[derive(Default)]
pub struct SelectionModel {
    selection: Selection,
}

impl EventEmitter<SelectionChanged> for SelectionModel {}

impl SelectionModel {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn get(&self) -> &Selection {
        &self.selection
    }

    /// Only `item` (a click).
    pub fn set(&mut self, item: Selected, cx: &mut Context<Self>) {
        self.change(cx, |s| s.set(item));
    }

    /// `item` added, or removed when it was there (Ctrl+click).
    pub fn toggle(&mut self, item: Selected, cx: &mut Context<Self>) {
        self.change(cx, |s| s.toggle(item));
    }

    /// `items` added (a lasso).
    pub fn extend(&mut self, items: Vec<Selected>, cx: &mut Context<Self>) {
        if !items.is_empty() {
            self.change(cx, |s| s.extend(items));
        }
    }

    /// Replaced by `items` (a lasso without Shift).
    pub fn replace(&mut self, items: Vec<Selected>, cx: &mut Context<Self>) {
        self.change(cx, |s| {
            s.clear();
            s.extend(items);
        });
    }

    pub fn clear(&mut self, cx: &mut Context<Self>) {
        if !self.selection.is_empty() {
            self.change(cx, Selection::clear);
        }
    }

    /// Whether instance `key` of `entity` is selected (or the entity itself).
    pub fn has(&self, entity: EntityId, key: InstanceKey) -> bool {
        self.selection.items().iter().any(|i| i.entity == entity && i.instance.is_none_or(|k| k == key))
    }

    fn change(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut Selection)) {
        let before = self.selection.clone();
        f(&mut self.selection);
        if self.selection != before {
            cx.emit(SelectionChanged);
            cx.notify();
        }
    }
}
