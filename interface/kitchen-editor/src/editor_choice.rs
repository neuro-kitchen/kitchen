//! The user's editor for "Open in editor": a command line (`code -g {file}:{line}`, `zed
//! {file}:{line}`, `kitty nvim {file}`), kept in a file the app names ([`load`], [`save`]) and set
//! for the process ([`current`]), so every Code workspace opens the same one. Empty: found as
//! [`crate::external::resolve`] says (the environment, a known editor, the system's opener).
//!
//! Its block in Programs › Language servers ([`block`]): the command, what it opens now, and the
//! editors found on this machine to pick from.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::RwLock;

use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{Sizable as _, h_flex, v_flex};
use gpui_kit::{
    AnyElement, App, AppContext as _, Entity, IntoElement, ParentElement as _, SharedString, Styled as _, Subscription,
    Window, div, px,
};
use kitchen_ui::theme::{self, color};
use kitchen_ui::widgets::MenuSelect;

use crate::external;

static CURRENT: RwLock<Option<String>> = RwLock::new(None);

/// The process's editor command (`None`: found).
pub fn current() -> Option<String> {
    CURRENT.read().unwrap_or_else(|e| e.into_inner()).clone()
}

/// Sets the process's editor command; blank is none.
pub fn set_current(command: Option<String>) {
    *CURRENT.write().unwrap_or_else(|e| e.into_inner()) = command.filter(|c| !c.trim().is_empty());
}

/// The command kept at `path` (none when there is no file or it cannot be read).
pub fn load(path: &Path) -> Option<String> {
    let text = std::fs::read_to_string(path).ok()?;
    let kept: serde_json::Value = serde_json::from_str(&text).ok()?;
    kept.get("command")?.as_str().map(str::to_string).filter(|c| !c.trim().is_empty())
}

/// Keeps `command` at `path`.
pub fn save(path: &Path, command: Option<&str>) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    let kept = serde_json::json!({ "command": command.filter(|c| !c.trim().is_empty()) });
    let text = serde_json::to_string_pretty(&kept).map_err(|e| e.to_string())?;
    std::fs::write(path, text + "\n").map_err(|e| format!("{}: {e}", path.display()))
}

struct State {
    file: PathBuf,
    input: Option<(Entity<InputState>, Subscription)>,
    /// The known editors on the `PATH` (name, command), found when first drawn.
    found: Option<Vec<(String, String)>>,
}

/// The block, its choice kept at `file`. Loads it and sets it for the process.
pub fn block(file: PathBuf) -> impl Fn(&mut Window, &mut App) -> AnyElement + 'static {
    set_current(load(&file));
    let state = Rc::new(RefCell::new(State { file, input: None, found: None }));
    move |window, cx| draw(&state, window, cx)
}

/// Saves `command` and sets it for the process.
fn apply(file: &Path, command: Option<String>, cx: &mut App) {
    let command = command.filter(|c| !c.trim().is_empty());
    if let Err(e) = save(file, command.as_deref()) {
        eprintln!("editor: {e}");
    }
    set_current(command);
    cx.refresh_windows();
}

fn draw(state: &Rc<RefCell<State>>, window: &mut Window, cx: &mut App) -> AnyElement {
    let input = {
        let mut s = state.borrow_mut();
        if s.input.is_none() {
            let initial = current().unwrap_or_default();
            let input = cx.new(|cx| {
                InputState::new(window, cx)
                    .default_value(initial)
                    .placeholder("Found: see below (code -g {file}:{line})")
            });
            let file = s.file.clone();
            let sub = cx.subscribe(&input, move |input, e: &InputEvent, cx| {
                if matches!(e, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                    let typed = input.read(cx).value().to_string();
                    if Some(typed.trim()) != current().as_deref().map(str::trim) {
                        apply(&file, Some(typed), cx);
                    }
                }
            });
            s.input = Some((input, sub));
        }
        s.input.as_ref().map(|(i, _)| i.clone()).expect("made above")
    };
    let found = state
        .borrow_mut()
        .found
        .get_or_insert_with(|| {
            external::found_on_path().into_iter().map(|e| (e.name.clone(), e.command_line())).collect()
        })
        .clone();
    let now = external::resolve(current().as_deref());
    let mut options: Vec<SharedString> = vec!["Found automatically".into()];
    options.extend(found.iter().map(|(n, c)| SharedString::from(format!("{n} ({c})"))));
    let selected = match current() {
        None => Some(0),
        Some(c) => found.iter().position(|(_, f)| *f == c).map(|i| i + 1),
    };
    let pick = {
        let (state, input) = (state.clone(), input.clone());
        MenuSelect::new("editor-choice", options, selected, move |i, window, cx| {
            let command = i.checked_sub(1).and_then(|i| found.get(i)).map(|(_, c)| c.clone());
            input.update(cx, |s, cx| s.set_value(command.clone().unwrap_or_default(), window, cx));
            let file = state.borrow().file.clone();
            apply(&file, command, cx);
        })
        .placeholder("Command line")
    };
    v_flex()
        .gap(px(theme::SM))
        .child(div().text_sm().child("Editor"))
        .child(div().text_xs().text_color(color::text_muted()).child(
            "\"Open in editor\" (Ctrl+Shift+E) opens the script there. A command line with {file} and {line}; empty finds one ($KITCHEN_EDITOR, $VISUAL, a known editor, the system's).",
        ))
        .child(h_flex().gap(px(theme::SM)).child(div().flex_1().child(Input::new(&input).small())).child(pick))
        .child(
            div()
                .text_xs()
                .text_color(color::text_muted())
                .child(format!("Opens {}: {} {}", now.name, now.program, now.args.join(" "))),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_choice_is_kept_and_blank_is_none() {
        let dir = std::env::temp_dir().join(format!("kitchen-editor-choice-{}", std::process::id()));
        let file = dir.join("editor.json");
        assert_eq!(load(&file), None);
        save(&file, Some("zed {file}:{line}")).unwrap();
        assert_eq!(load(&file).as_deref(), Some("zed {file}:{line}"));
        save(&file, Some("  ")).unwrap();
        assert_eq!(load(&file), None);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
