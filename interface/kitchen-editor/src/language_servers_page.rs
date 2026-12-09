//! Programs › Language servers: each language's server and formatter, where it is, its version
//! and its health (✓ answers, ✗ not found…), with Install (a job, its log shown) and Check
//! again; under them, the Python tools' choices (which program, format on save, which servers).
//! Above them, the editor "Open in editor" starts ([`crate::editor_choice`]).

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{Disableable as _, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{AnyElement, App, IntoElement, ParentElement as _, SharedString, Styled as _, div, px};
use kitchen_ui::theme::{self, color, fonts};

use crate::language_servers::{self, Health, Tool};

#[derive(Default)]
struct State {
    /// (language, tool, its health); `None`: not checked yet.
    health: Option<Vec<(&'static str, Tool, Health)>>,
    checking: bool,
    /// The tool being installed, and the last install's log.
    installing: Option<&'static str>,
    log: Option<(bool, String)>,
}

/// The page; the Python tools' choices kept at `python_tools_file`.
pub fn page(python_tools_file: PathBuf) -> kitchen_shell::ProgramsPage {
    let state = Rc::new(RefCell::new(State::default()));
    // The editor's choice kept beside the Python tools' (`editor.json`)
    let editor = crate::editor_choice::block(python_tools_file.with_file_name("editor.json"));
    let python = crate::python_tools::section_body(python_tools_file);
    kitchen_shell::ProgramsPage::new("Language servers", IconName::FileCode, move |window, cx| {
        let editor = editor(window, cx);
        v_flex().gap(px(theme::XL)).child(editor).child(body(&state, &python, cx)).into_any_element()
    })
}

/// Checks every tool off the UI thread, then redraws.
fn check_all(state: &Rc<RefCell<State>>, cx: &mut App) {
    if std::mem::replace(&mut state.borrow_mut().checking, true) {
        return;
    }
    let state = state.clone();
    let work = cx.background_executor().spawn(async move {
        language_servers::languages()
            .into_iter()
            .flat_map(|l| l.tools.into_iter().map(move |t| (l.name, t)))
            .map(|(l, t)| {
                let h = language_servers::check(&t);
                (l, t, h)
            })
            .collect::<Vec<_>>()
    });
    cx.spawn(async move |cx| {
        let found = work.await;
        {
            let mut s = state.borrow_mut();
            s.health = Some(found);
            s.checking = false;
        }
        cx.update(|cx| cx.refresh_windows());
    })
    .detach();
}

fn install(state: &Rc<RefCell<State>>, tool: Tool, cx: &mut App) {
    state.borrow_mut().installing = Some(tool.name);
    let job = kitchen_shell::jobs::start("install", &format!("Installing {}", tool.name), false).ok();
    let state = state.clone();
    let t = tool.clone();
    let work = cx.background_executor().spawn(async move { language_servers::install(&t) });
    cx.spawn(async move |cx| {
        let r = work.await;
        drop(job);
        {
            let mut s = state.borrow_mut();
            s.installing = None;
            s.log = Some(match r {
                Ok(text) => (true, format!("{} installed.\n{text}", tool.name)),
                Err(text) => (false, format!("{} was not installed.\n{text}", tool.name)),
            });
        }
        cx.update(|cx| {
            check_all(&state, cx);
            cx.refresh_windows();
        });
    })
    .detach();
}

fn body(state: &Rc<RefCell<State>>, python: &dyn Fn(&mut App) -> AnyElement, cx: &mut App) -> AnyElement {
    if state.borrow().health.is_none() {
        check_all(state, cx);
    }
    let s = state.borrow();
    let head = |t: &'static str, w: f32| div().w(px(w)).flex_none().text_xs().text_color(color::text_muted()).child(t);
    let mut table = v_flex().gap(px(theme::XS)).child(
        h_flex()
            .gap(px(theme::SM))
            .child(head("Language", 70.))
            .child(head("Program", 110.))
            .child(head("Version", 130.))
            .child(head("Health", 200.))
            .child(div().flex_1()),
    );
    match &s.health {
        None => table = table.child(div().text_xs().text_color(color::text_muted()).child("Checking…")),
        Some(rows) => {
            for (i, (lang, tool, h)) in rows.iter().enumerate() {
                let tone = if h.ok() { color::success() } else { color::danger() };
                let where_ = h.found.as_ref().map(|p| p.display().to_string()).unwrap_or_default();
                let action = (!h.ok() && h.found.is_none()).then(|| {
                    let (st, t) = (state.clone(), tool.clone());
                    let busy = s.installing.is_some();
                    let hint = tool.install.command().unwrap_or_else(|| "Its page".into());
                    Button::new(SharedString::from(format!("lsp-install-{i}")))
                        .xsmall()
                        .primary()
                        .label(if s.installing == Some(tool.name) { "Installing…" } else { "Install" })
                        .tooltip(hint)
                        .disabled(busy)
                        .on_click(move |_, _, cx| install(&st, t.clone(), cx))
                });
                table = table.child(
                    h_flex()
                        .gap(px(theme::SM))
                        .text_sm()
                        .child(div().w(px(70.)).flex_none().child(*lang))
                        .child(div().w(px(110.)).flex_none().font_family(fonts::MONO).child(tool.name))
                        .child(
                            div()
                                .w(px(130.))
                                .flex_none()
                                .truncate()
                                .text_xs()
                                .child(h.version.clone().unwrap_or_else(|| "—".into())),
                        )
                        .child(div().w(px(200.)).flex_none().truncate().text_xs().text_color(tone).child(h.summary()))
                        .child(
                            div().flex_1().min_w_0().truncate().text_xs().text_color(color::text_muted()).child(where_),
                        )
                        .children(action),
                );
            }
        }
    }
    let st = state.clone();
    let checking = s.checking;
    let log = s.log.clone();
    drop(s);
    v_flex()
        .gap(px(theme::LG))
        .child(
            div()
                .text_xs()
                .text_color(color::text_muted())
                .child("Code completes, explains and checks scripts through these. Install runs uv or rustup; nothing is downloaded from elsewhere."),
        )
        .child(table)
        .child(
            Button::new("lsp-check")
                .small()
                .outline()
                .label(if checking { "Checking…" } else { "Check again" })
                .disabled(checking)
                .on_click(move |_, _, cx| {
                    st.borrow_mut().health = None;
                    check_all(&st, cx);
                }),
        )
        .when_some(log, |d, (ok, text)| {
            d.child(
                div()
                    .p(px(theme::SM))
                    .rounded(px(theme::RADIUS))
                    .bg(color::raised())
                    .text_xs()
                    .font_family(fonts::MONO)
                    .text_color(if ok { color::text() } else { color::danger() })
                    .child(text),
            )
        })
        .child(div().text_sm().font_weight(gpui_kit::FontWeight::SEMIBOLD).child("Python tools"))
        .child(python(cx))
        .into_any_element()
}
