//! The go bar over the editor, after VS Code's quick open: Go to Line (Ctrl+G), Go to Symbol
//! (Ctrl+Shift+O, the script's functions, classes and cells), the references of the name at the
//! caret (Shift+F12) and Rename (F2), both from the language server. Typing filters, ↑/↓ pick,
//! Enter goes (or renames), Escape closes.

use gpui_kit::component::input::{Input, InputEvent, InputState};

use super::*;
use crate::line_ops;
use kitchen_ui::widgets::CodeLanguage;

/// What the go bar does.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum GoKind {
    Line,
    Symbol,
    /// The lines the name is used on (0-based line, the line's text).
    References(Vec<(usize, String)>),
    /// Renames the name at this byte offset.
    Rename(usize),
}

/// The open go bar.
pub(super) struct GoTo {
    kind: GoKind,
    input: Entity<InputState>,
    cursor: usize,
    _sub: Subscription,
}

impl CodeWorkspace {
    /// Opens the go bar for `kind` (`initial` typed in it).
    pub(super) fn open_goto(&mut self, kind: GoKind, initial: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.editor().is_none() {
            return;
        }
        let input = cx.new(|cx| InputState::new(window, cx).default_value(initial.to_string()));
        input.update(cx, |i, cx| i.focus(window, cx));
        let sub = cx.subscribe_in(&input, window, |w, _, e: &InputEvent, window, cx| match e {
            InputEvent::PressEnter { .. } => w.accept_goto(window, cx),
            InputEvent::Change => {
                if let Some(g) = &mut w.goto {
                    g.cursor = 0;
                }
                cx.notify();
            }
            _ => {}
        });
        self.goto = Some(GoTo { kind, input, cursor: 0, _sub: sub });
        cx.notify();
    }

    /// Closes the go bar, the editor focused again.
    pub(super) fn close_goto(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.goto = None;
        if let Some(e) = self.editor() {
            e.update(cx, |e, cx| e.focus(window, cx));
        }
        cx.notify();
    }

    /// The rows the go bar offers now (0-based line, label).
    fn goto_rows(&self, cx: &App) -> Vec<(usize, String)> {
        let Some(g) = &self.goto else { return Vec::new() };
        let typed = g.input.read(cx).value().to_lowercase();
        let text = self.editor().map(|e| e.read(cx).text(cx)).unwrap_or_default();
        match &g.kind {
            GoKind::Line => {
                let n = text.split('\n').count();
                match typed.trim().parse::<usize>() {
                    Ok(l) if (1..=n).contains(&l) => vec![(l - 1, format!("Go to line {l}"))],
                    _ => vec![],
                }
            }
            GoKind::Symbol => {
                crate::languages::symbols(self.selected().map_or(CodeLanguage::Plain, |s| s.language), &text)
                    .into_iter()
                    .filter(|(_, s)| typed.is_empty() || s.to_lowercase().contains(typed.trim()))
                    .collect()
            }
            GoKind::References(rows) => rows
                .iter()
                .filter(|(_, s)| typed.is_empty() || s.to_lowercase().contains(typed.trim()))
                .cloned()
                .collect(),
            GoKind::Rename(_) => vec![],
        }
    }

    /// ↑ / ↓ in the go bar.
    pub(super) fn move_goto(&mut self, by: isize, cx: &mut Context<Self>) {
        let n = self.goto_rows(cx).len();
        if let Some(g) = &mut self.goto
            && n > 0
        {
            g.cursor = (g.cursor as isize + by).rem_euclid(n as isize) as usize;
            cx.notify();
        }
    }

    /// Enter in the go bar: goes to the picked row, or renames.
    fn accept_goto(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(g) = &self.goto else { return };
        if let GoKind::Rename(offset) = g.kind {
            let name = g.input.read(cx).value().trim().to_string();
            self.close_goto(window, cx);
            if let Err(e) = self.rename_at(offset, &name, window, cx) {
                self.message = Some((true, e));
            }
            return;
        }
        let rows = self.goto_rows(cx);
        let pick = rows.get(g.cursor).or(rows.first()).map(|r| r.0);
        self.close_goto(window, cx);
        if let (Some(line), Some(editor)) = (pick, self.editor()) {
            editor.update(cx, |e, cx| e.go_to_line(line + 1, window, cx));
        }
    }

    /// The go bar, over the editor's top.
    pub(super) fn goto_view(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let g = self.goto.as_ref()?;
        let rows = self.goto_rows(cx);
        let hint = match &g.kind {
            GoKind::Line => "Line number, then Enter".to_string(),
            GoKind::Symbol => format!("{} functions, classes and cells", rows.len()),
            GoKind::References(all) => format!("{} uses in this script", all.len()),
            GoKind::Rename(_) => "New name, then Enter (every use in this script)".to_string(),
        };
        let cursor = g.cursor;
        let list = rows.into_iter().enumerate().take(12).map(|(i, (line, label))| {
            h_flex()
                .id(SharedString::from(format!("code-go-{i}")))
                .h(px(24.))
                .px(px(theme::SM))
                .gap(px(theme::SM))
                .rounded(px(theme::RADIUS_SM))
                .when(i == cursor, |d| d.bg(color::selection()))
                .hover(|d| d.bg(color::hover()))
                .cursor_pointer()
                .on_click(cx.listener(move |w, _, window, cx| {
                    if let Some(g) = &mut w.goto {
                        g.cursor = i;
                    }
                    w.accept_goto(window, cx);
                }))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .font_family(kitchen_ui::theme::fonts::MONO)
                        .text_xs()
                        .child(label),
                )
                .child(div().flex_none().text_xs().text_color(color::text_muted()).child(format!("{}", line + 1)))
        });
        Some(
            v_flex()
                .id("code-go")
                .absolute()
                .top(px(theme::SM))
                .left_0()
                .right_0()
                .mx_auto()
                .w(px(480.))
                .p(px(theme::XS))
                .gap(px(theme::XS))
                .rounded(px(theme::RADIUS))
                .border_1()
                .border_color(color::border())
                .bg(color::raised())
                .shadow_lg()
                .capture_key_down(cx.listener(|w, e: &gpui_kit::KeyDownEvent, window, cx| {
                    match e.keystroke.key.as_str() {
                        "escape" => w.close_goto(window, cx),
                        "up" => w.move_goto(-1, cx),
                        "down" => w.move_goto(1, cx),
                        _ => return,
                    }
                    cx.stop_propagation();
                }))
                .child(Input::new(&g.input).small())
                .child(div().px(px(theme::SM)).text_xs().text_color(color::text_muted()).child(hint))
                .children(list)
                .into_any_element(),
        )
    }

    /// The name at the caret's byte offset, and the open script's text and uri.
    fn at_caret(&self, cx: &App) -> Option<(usize, String, String, String)> {
        let editor = self.editor()?;
        let text = editor.read(cx).text(cx);
        let offset = editor.read(cx).selections(cx).first().map_or(0, |r| r.start);
        let is_word = |c: char| c.is_alphanumeric() || c == '_';
        let start = text[..offset].rfind(|c| !is_word(c)).map_or(0, |i| i + 1);
        let end = text[offset..].find(|c| !is_word(c)).map_or(text.len(), |i| offset + i);
        let uri = crate::lsp::uri(&self.selected()?.path);
        Some((offset, text[start..end].to_string(), text, uri))
    }

    /// Shift+F12: the uses of the name at the caret, from the language server.
    pub(super) fn find_references(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((offset, word, text, uri)) = self.at_caret(cx) else { return };
        let Some(client) = self.attached.first().cloned() else {
            self.message = Some((true, "No language server for this script (Settings › Python tools)".into()));
            cx.notify();
            return;
        };
        let (u, t) = (uri.clone(), text.clone());
        let task = cx.background_spawn(async move {
            client.at("textDocument/references", &u, &t, offset, json!({"context": {"includeDeclaration": true}}))
        });
        cx.spawn_in(window, async move |w, cx| {
            let found = task.await;
            let _ = w.update_in(cx, |w, window, cx| {
                let lines: Vec<&str> = text.split('\n').collect();
                let mut rows: Vec<(usize, String)> = found
                    .ok()
                    .and_then(|v| v.as_array().cloned())
                    .unwrap_or_default()
                    .iter()
                    .filter(|l| l["uri"].as_str() == Some(uri.as_str()))
                    .filter_map(|l| l["range"]["start"]["line"].as_u64())
                    .map(|l| (l as usize, lines.get(l as usize).map_or("", |s| s.trim()).to_string()))
                    .collect();
                rows.sort();
                rows.dedup();
                if rows.is_empty() {
                    w.message = Some((false, format!("No uses of `{word}` found")));
                    cx.notify();
                } else {
                    w.open_goto(GoKind::References(rows), "", window, cx);
                }
            });
        })
        .detach();
    }

    /// F2: the go bar asks the new name of the name at the caret.
    pub(super) fn start_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((offset, word, _, _)) = self.at_caret(cx) else { return };
        if word.is_empty() {
            return;
        }
        self.open_goto(GoKind::Rename(offset), &word, window, cx);
    }

    /// Renames the name at `offset` to `name` with the language server's edits to this script.
    fn rename_at(
        &mut self,
        offset: usize,
        name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        if name.is_empty() {
            return Ok(());
        }
        let (_, _, text, uri) = self.at_caret(cx).ok_or("No script is open")?;
        let client = self.attached.first().cloned().ok_or("No language server for this script")?;
        let (u, t, n) = (uri.clone(), text.clone(), name.to_string());
        let task =
            cx.background_spawn(async move { client.at("textDocument/rename", &u, &t, offset, json!({"newName": n})) });
        cx.spawn_in(window, async move |w, cx| {
            let answer = task.await;
            let _ = w.update_in(cx, |w, window, cx| {
                let edits = answer.ok().map(|v| rename_edits(&v, &uri)).unwrap_or_default();
                let (Some(editor), false) = (w.editor(), edits.is_empty()) else {
                    w.message = Some((true, "The language server could not rename it".into()));
                    cx.notify();
                    return;
                };
                let caret = editor.read(cx).cursor_point(cx);
                let new = line_ops::apply_edits(&text, edits);
                editor.update(cx, |e, cx| e.edit_all(new, caret, window, cx));
            });
        })
        .detach();
        Ok(())
    }
}

/// A rename answer's edits to the document `uri` (both shapes a server may send).
fn rename_edits(v: &Value, uri: &str) -> Vec<((usize, usize), (usize, usize), String)> {
    let pos = |p: &Value| (p["line"].as_u64().unwrap_or(0) as usize, p["character"].as_u64().unwrap_or(0) as usize);
    let list = v["changes"][uri].as_array().cloned().or_else(|| {
        v["documentChanges"].as_array().and_then(|d| {
            d.iter()
                .find(|c| c["textDocument"]["uri"].as_str() == Some(uri))
                .and_then(|c| c["edits"].as_array().cloned())
        })
    });
    list.unwrap_or_default()
        .iter()
        .map(|e| (pos(&e["range"]["start"]), pos(&e["range"]["end"]), e["newText"].as_str().unwrap_or("").to_string()))
        .collect()
}
