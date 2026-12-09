//! The pinned group every workspace can dock: Console, Variables, Output and Problems. Each is a
//! dock tab that moves but never closes ([`PinnedPanel`]: `closable` is false); its dock
//! minimises instead. The Code workspace docks all four; Table docks Console and Variables.
//!
//! - [`variables`]: the app's tables and what Python holds.

use gpui_kit::base::dock::{Panel as BasePanel, PanelEvent};
use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::base::dock::{DockLayout, PanelView};
use gpui_kit::component::dock::{Panel, PanelControl};
use gpui_kit::component::{Icon, Sizable as _, h_flex};
use gpui_kit::{
    AnyView, App, AppContext as _, Context, Entity, EventEmitter, FocusHandle, Focusable, IntoElement,
    ParentElement as _, Render, SharedString, Styled as _, Window, div, px,
};
use kitchen_ui::theme::color;

pub mod variables;

pub use variables::VariablesView;

/// A view as a pinned dock tab.
pub struct PinnedPanel {
    name: &'static str,
    icon: IconName,
    title: SharedString,
    view: AnyView,
    focus: FocusHandle,
}

impl PinnedPanel {
    /// `view` as the tab `title`; `name` keeps it in a saved layout (`kitchen.console`).
    pub fn new(
        name: &'static str,
        icon: IconName,
        title: &str,
        view: impl Into<AnyView>,
        cx: &mut App,
    ) -> Entity<Self> {
        let (title, view) = (SharedString::from(title.to_string()), view.into());
        cx.new(|cx| Self { name, icon, title, view, focus: cx.focus_handle() })
    }
}

impl EventEmitter<PanelEvent> for PinnedPanel {}

impl Focusable for PinnedPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl BasePanel for PinnedPanel {
    fn panel_name(&self) -> &'static str {
        self.name
    }

    fn closable(&self, _: &App) -> bool {
        false
    }

    fn zoomable(&self, _: &App) -> bool {
        true
    }
}

impl Panel for PinnedPanel {
    fn title(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        tab_title(self.icon, self.title.clone())
    }

    fn zoom_control(&self, _: &App) -> Option<PanelControl> {
        Some(PanelControl::Toolbar)
    }
}

impl Render for PinnedPanel {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().min_h_0().child(self.view.clone())
    }
}

/// A dock tab's title: a small icon and the name, as every workspace tab shows it.
pub fn tab_title(icon: IconName, text: impl Into<SharedString>) -> impl IntoElement {
    h_flex()
        .gap(px(5.))
        .items_center()
        .text_xs()
        .child(Icon::new(icon).xsmall().text_color(color::text_muted()))
        .child(text.into())
}

/// Panels as one tab group, in their order (the first shown).
pub fn group(panels: Vec<Arc<dyn PanelView>>, cx: &App) -> DockLayout {
    panels.into_iter().fold(DockLayout::tabs(), |l, p| l.panel_view(p, cx))
}
