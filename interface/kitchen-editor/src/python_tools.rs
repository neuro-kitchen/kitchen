//! Settings › Python tools: which uv, ruff and ty the app uses (found, another path, or off), each
//! with its version or its install page, and what they do in the editor (format on save, the
//! language servers). The choices are kept in the file the app names and set for the process
//! (`kitchen_services::python_tools`), so the Code workspace, the scripts' runs and every app on
//! this kitchen find the same tools.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::v_flex;
use gpui_kit::component::{Sizable as _, h_flex};
use gpui_kit::{
    AnyElement, App, IntoElement, ParentElement as _, PathPromptOptions, SharedString, Styled as _, div, px,
};
use kitchen_services::python_env;
use kitchen_services::python_tools::{self, Choice, PyTool, PythonTools, Status};
use kitchen_shell::SettingsSection;
use kitchen_ui::theme::{self, color};
use kitchen_ui::widgets::{MenuSelect, row};

/// The section, its choices kept at `file`. Loads them and sets them for the process.
pub fn settings_section(file: PathBuf) -> SettingsSection {
    let body = section_body(file);
    SettingsSection::new("Python tools", IconName::FileCode, move |_, cx| body(cx))
}

/// The choices' body (Programs › Language servers shows it under the health table). Loads them
/// and sets them for the process.
pub fn section_body(file: PathBuf) -> impl Fn(&mut App) -> AnyElement + 'static {
    let tools = python_tools::load(&file);
    python_tools::set_current(tools.clone());
    let state = Rc::new(RefCell::new(State { file, tools, statuses: None, note: None }));
    move |cx| body(&state, cx)
}

struct State {
    file: PathBuf,
    tools: PythonTools,
    /// Each tool's status, found when the section is first drawn and after each change.
    statuses: Option<Vec<Status>>,
    /// Why the last environment change was refused.
    note: Option<String>,
}

/// Saves `tools`, sets them for the process and finds the tools again.
fn apply(state: &Rc<RefCell<State>>, tools: PythonTools, cx: &mut App) {
    let mut s = state.borrow_mut();
    if let Err(e) = python_tools::save(&s.file, &tools) {
        eprintln!("python tools: {e}");
    }
    python_tools::set_current(tools.clone());
    s.tools = tools;
    s.statuses = None;
    cx.refresh_windows();
}

fn body(state: &Rc<RefCell<State>>, cx: &mut App) -> AnyElement {
    let (tools, statuses) = {
        let mut s = state.borrow_mut();
        let tools = s.tools.clone();
        let statuses = s
            .statuses
            .get_or_insert_with(|| PyTool::ALL.iter().map(|t| python_tools::status(*t, &tools)).collect())
            .clone();
        (tools, statuses)
    };
    let rows = PyTool::ALL.iter().zip(statuses).map(|(&tool, status)| tool_row(state, &tools, tool, status, cx));
    let switch = |id: &'static str, label: &'static str, on: bool, set: fn(&mut PythonTools, bool)| {
        let (state, tools) = (state.clone(), tools.clone());
        Checkbox::new(id).checked(on).label(label).on_click(move |v: &bool, _, cx| {
            let mut t = tools.clone();
            set(&mut t, *v);
            apply(&state, t, cx);
        })
    };
    v_flex()
        .gap(px(theme::LG))
        .child(
            div()
                .text_xs()
                .text_color(color::text_muted())
                .child("Install missing ones above. $UV, $RUFF and $TY win over these choices; a project's pyproject.toml or ruff.toml configures them."),
        )
        .child(environment(state, &tools))
        .children(rows)
        .child(
            v_flex()
                .gap(px(theme::SM))
                .child(switch("python-format-on-save", "Format with ruff when a script is saved", tools.format_on_save, |t, v| t.format_on_save = v))
                .child(switch("python-ty-server", "ty's language server in the editor (types as you type, hover, completions, definitions)", tools.ty_server, |t, v| t.ty_server = v))
                .child(switch("python-ruff-server", "ruff's language server in the editor (lint problems and fixes as you type)", tools.ruff_server, |t, v| t.ruff_server = v)),
        )
        .into_any_element()
}

/// One tool: what it is for, the choice, and what was found.
fn tool_row(
    state: &Rc<RefCell<State>>,
    tools: &PythonTools,
    tool: PyTool,
    status: Status,
    _cx: &mut App,
) -> AnyElement {
    let choice = tools.choice(tool).clone();
    let items: Vec<SharedString> = vec!["Look for it".into(), "Another path…".into(), "Off".into()];
    let selected = match choice {
        Choice::Found => 0,
        Choice::Path(_) => 1,
        Choice::Off => 2,
    };
    let (st, base) = (state.clone(), tools.clone());
    let select = MenuSelect::new(
        SharedString::from(format!("python-tool-{}", tool.name())),
        items,
        Some(selected),
        move |i, _, cx| match i {
            0 | 2 => {
                let mut t = base.clone();
                t.set_choice(tool, if i == 0 { Choice::Found } else { Choice::Off });
                apply(&st, t, cx);
            }
            _ => {
                let picked = cx.prompt_for_paths(PathPromptOptions {
                    files: true,
                    directories: false,
                    multiple: false,
                    prompt: Some(format!("The {} program", tool.name()).into()),
                });
                let (st, base) = (st.clone(), base.clone());
                cx.spawn(async move |cx| {
                    if let Ok(Ok(Some(paths))) = picked.await
                        && let Some(path) = paths.into_iter().next()
                    {
                        let mut t = base;
                        t.set_choice(tool, Choice::Path(path));
                        let _ = cx.update(|cx| apply(&st, t, cx));
                    }
                })
                .detach();
            }
        },
    );
    let found = match status {
        Status::Used { program, version, from_env } => format!(
            "{} · {}{}",
            version.unwrap_or_else(|| "version unknown".into()),
            program.display(),
            if from_env { format!(" (${})", tool.env_var()) } else { String::new() }
        ),
        Status::Off => "Off".into(),
        Status::Missing => format!("Not found: install it from {}", tool.install_url()),
    };
    v_flex()
        .gap(px(2.))
        .child(row(tool.name(), div().w_full().child(select)))
        .child(div().text_xs().text_color(color::text_muted()).child(tool.purpose()))
        .child(div().text_xs().text_color(color::text_muted()).child(found))
        .into_any_element()
}

/// A folder picked in the system's dialog, then `then` with it.
fn pick_folder(prompt: &'static str, cx: &mut App, then: impl FnOnce(PathBuf, &mut App) + 'static) {
    let picked = cx.prompt_for_paths(PathPromptOptions {
        files: false,
        directories: true,
        multiple: false,
        prompt: Some(prompt.into()),
    });
    cx.spawn(async move |cx| {
        if let Ok(Ok(Some(paths))) = picked.await
            && let Some(path) = paths.into_iter().next()
        {
            let _ = cx.update(|cx| then(path, cx));
        }
    })
    .detach();
}

/// Which Python runs scripts: the open project's environment (attached, or its `.venv`), and the
/// one for projects without their own.
fn environment(state: &Rc<RefCell<State>>, tools: &PythonTools) -> AnyElement {
    let muted = |t: String| div().text_xs().text_color(color::text_muted()).child(t);
    let project = python_env::project();
    let used = python_env::for_project(project.as_deref());
    let using = match &used {
        Some(e) => format!("Scripts run with {} ({})", e.python.display(), e.source.title()),
        None => "Scripts run with python3 on the PATH: no environment found".into(),
    };
    // Every project's: kept with the tools' choices
    let (st, base) = (state.clone(), tools.clone());
    let choose = Button::new("python-env-choose").outline().xsmall().label("Choose…").on_click(move |_, _, cx| {
        let (st, base) = (st.clone(), base.clone());
        pick_folder("A Python environment (a venv folder)", cx, move |path, cx| {
            if kitchen_services::env::venv_python(&path).is_none() {
                st.borrow_mut().note = Some(format!("{} has no bin/python: not an environment", path.display()));
                cx.refresh_windows();
                return;
            }
            let mut t = base;
            t.python_env = Some(path);
            st.borrow_mut().note = None;
            apply(&st, t, cx);
        });
    });
    let (st, base) = (state.clone(), tools.clone());
    let clear = Button::new("python-env-clear").ghost().xsmall().label("Clear").on_click(move |_, _, cx| {
        let mut t = base.clone();
        t.python_env = None;
        apply(&st, t, cx);
    });
    let every = h_flex()
        .gap(px(theme::SM))
        .items_center()
        .child(div().flex_1().min_w_0().truncate().text_sm().child(match &tools.python_env {
            Some(p) => p.display().to_string(),
            None => "None: python3 on the PATH".into(),
        }))
        .child(choose)
        .children(tools.python_env.is_some().then_some(clear));
    // The open project's: kept in its project.<app>.json
    let this = match project {
        None => muted("Open a project to attach an environment to it.".into()).into_any_element(),
        Some(folder) => {
            let attached = python_env::attached(&folder);
            let (st, f) = (state.clone(), folder.clone());
            let attach =
                Button::new("python-env-attach").outline().xsmall().label("Attach…").on_click(move |_, _, cx| {
                    let (st, f) = (st.clone(), f.clone());
                    pick_folder("The project's Python environment (a venv folder)", cx, move |path, cx| {
                        st.borrow_mut().note = python_env::attach(&f, Some(&path)).err();
                        cx.refresh_windows();
                    });
                });
            let (st, f) = (state.clone(), folder.clone());
            let detach = Button::new("python-env-detach").ghost().xsmall().label("Detach").on_click(move |_, _, cx| {
                st.borrow_mut().note = python_env::attach(&f, None).err();
                cx.refresh_windows();
            });
            h_flex()
                .gap(px(theme::SM))
                .items_center()
                .child(div().flex_1().min_w_0().truncate().text_sm().child(match &attached {
                    Some(p) => format!("Attached: {}", p.display()),
                    None => "Its .venv when there is one".into(),
                }))
                .child(attach)
                .children(attached.is_some().then_some(detach))
                .into_any_element()
        }
    };
    let note = state.borrow().note.clone();
    v_flex()
        .gap(px(theme::XS))
        .child(row("This project", div().w_full().child(this)))
        .child(row("Every project", div().w_full().child(every)))
        .child(muted(using))
        .children(note.map(|n| div().text_xs().text_color(color::danger()).child(n)))
        .into_any_element()
}
