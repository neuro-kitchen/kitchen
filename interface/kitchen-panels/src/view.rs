//! A panel as it is drawn ([`PanelView`]): its script, and over it what is wrong with the version
//! just saved. That version is tried out of sight first; until it has drawn once, the last that
//! worked stays.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::{Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Context, Entity, InteractiveElement as _, IntoElement, ParentElement as _, Render, StatefulInteractiveElement as _,
    Styled as _, TestSupportExt as _, Window, div, px,
};
use gpui_shell::ScriptView;
use kitchen_client::Runtime;
use kitchen_ui::theme::{self, color};
use kitchen_ui::widgets::EmptyState;

use crate::engine;
use crate::folder::Found;
use crate::manifest::Manifest;
use crate::module::{self, Notify};
use crate::problem::Problem;
use crate::session::{Session, Who};
use crate::values::Values;

/// What every panel of an app is loaded with.
#[derive(Clone)]
pub(crate) struct Given {
    pub runtime: Arc<dyn Runtime>,
    pub values: Values,
    pub who: Who,
    /// Tells the user what the panel titled so says.
    pub notify: Rc<dyn Fn(&str, String, &mut gpui_kit::App)>,
}

/// One open panel.
pub(crate) struct PanelView {
    given: Rc<RefCell<Given>>,
    folder: PathBuf,
    /// The version that works.
    current: Option<Entity<ScriptView>>,
    /// The version just loaded, until it has drawn once.
    tried: Option<Entity<ScriptView>>,
    /// Why there is no version, or none newer.
    problem: Option<Problem>,
}

impl PanelView {
    /// The panel `found`, loaded once this frame is done.
    pub(crate) fn new(found: Found, given: Rc<RefCell<Given>>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let folder = found.folder.clone();
        cx.defer_in(window, move |view, window, cx| view.load(&found, window, cx));
        Self { given, folder, current: None, tried: None, problem: None }
    }

    /// Loads the panel as `found` has it.
    pub(crate) fn load(&mut self, found: &Found, window: &mut Window, cx: &mut Context<Self>) {
        self.folder.clone_from(&found.folder);
        self.tried = None;
        let loaded = found.manifest.clone().and_then(|manifest| self.script(&manifest, window, cx));
        match loaded {
            Ok(view) => self.tried = Some(view),
            Err(problem) => self.problem = Some(problem),
        }
        cx.notify();
    }

    fn script(
        &self,
        manifest: &Manifest,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<Entity<ScriptView>, Problem> {
        let given = self.given.borrow().clone();
        let session =
            Session::new(given.runtime.clone(), given.values.clone(), given.who.clone(), &manifest.id, &manifest.calls);
        let (tell, title) = (given.notify.clone(), manifest.title.clone());
        let notify: Notify = Rc::new(move |message, cx| tell(&title, message, cx));
        engine::load(&self.folder, &manifest.id, module::module(&session, notify), window, cx)
    }

    /// Reads the folder and loads it again.
    fn again(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let found = Found { folder: self.folder.clone(), manifest: Manifest::read(&self.folder) };
        self.load(&found, window, cx);
    }

    /// Takes the version tried, now that it has drawn, or says why not.
    fn judge(&mut self, cx: &mut Context<Self>) {
        let Some(tried) = &self.tried else { return };
        let failed = {
            let view = tried.read(cx);
            if view.build_error().is_none() && view.snapshot().is_none() {
                // Not drawn yet
                return;
            }
            view.build_error().map(|e| Problem::of_script(&self.folder, e))
        };
        let tried = self.tried.take();
        self.problem = failed;
        if self.problem.is_none() {
            self.current = tried;
        }
        cx.notify();
    }

    fn banner(&self, problem: &Problem, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        v_flex()
            .id("panel-problem")
            .test_support()
            .flex_none()
            .max_h(px(180.))
            .overflow_y_scroll()
            .gap(px(theme::XS))
            .p(px(theme::SM))
            .border_b_1()
            .border_color(color::danger())
            .text_sm()
            .child(
                h_flex()
                    .justify_between()
                    .gap(px(theme::SM))
                    .child(
                        div()
                            .text_color(color::danger())
                            .child("The saved version does not work. This is the last that did."),
                    )
                    .child(self.reload(cx)),
            )
            .child(div().text_color(color::text_muted()).child(problem.short()))
    }

    fn reload(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        Button::new("panel-reload")
            .small()
            .label("Load again")
            .on_click(cx.listener(|view, _, window, cx| view.again(window, cx)))
    }
}

impl Render for PanelView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.tried.is_some() {
            // Its script runs while this frame is drawn
            cx.defer_in(window, |view, _, cx| view.judge(cx));
        }
        let problem = self.problem.clone();
        v_flex()
            .size_full()
            .overflow_hidden()
            .map(|d| match (&self.current, &problem) {
                (Some(_), Some(problem)) => d.child(self.banner(problem, cx)),
                (None, Some(problem)) => d.child(
                    EmptyState::new(IconName::TriangleAlert, "This panel does not work", problem.to_string())
                        .child(self.reload(cx)),
                ),
                _ => d,
            })
            .children(self.current.clone().map(|script| div().flex_1().min_h_0().overflow_hidden().child(script)))
            .children(
                self.tried
                    .clone()
                    .map(|script| div().id("panel-tried").absolute().size_0().overflow_hidden().child(script)),
            )
    }
}
