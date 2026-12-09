//! A browser build has no table Console (its steps run programs): this stands in for
//! `console/table` so the Console compiles the same; nothing here is ever made.

use gpui_kit::{App, Context, Div};
use kitchen_scripts::{CellOutput, Variables};
use kitchen_ui::widgets::CodeLanguage;

use super::ConsoleView;

/// Never made in a browser build.
pub(super) enum TableMode {}

impl TableMode {
    pub(super) fn variables(&self, _: &mut App) -> Result<Box<dyn Variables>, String> {
        match *self {}
    }

    pub(super) fn take_plot_for(
        &mut self,
        _: &str,
    ) -> Option<(kitchen_plot::catalog::PlotKind, kitchen_plot::table::Mapping)> {
        match *self {}
    }
}

pub(super) fn wrap(_: CodeLanguage, code: &str) -> String {
    code.to_string()
}

impl ConsoleView {
    pub(super) fn table_ran(&mut self, _: CodeLanguage, _: &str, _: &CellOutput, _: &mut Context<Self>) {}

    pub(super) fn table_bar(&self, _: &mut Context<Self>) -> Option<Div> {
        None
    }

    pub(super) fn table_reset(&mut self, _: &mut Context<Self>) {}
}
