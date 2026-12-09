//! The editor's providers over a server: completions joined with the app's vocabulary, hover and
//! definitions the server's when it has them.

use std::rc::Rc;
use std::sync::Arc;

use anyhow::Result;
use gpui_kit::component::input::{CompletionProvider, DefinitionProvider, HoverProvider, Rope};
use gpui_kit::{App, Task, Window};
use lsp_types::{CompletionContext, CompletionResponse, GotoDefinitionResponse, Hover, LocationLink};
use serde_json::{Value, json};

use super::LspClient;

/// The editor's providers over ty's server for the script at `uri`, joined with the app's own
/// (`app`: completions and hover from the vocabulary).
pub struct ServerProvider {
    pub client: Arc<LspClient>,
    pub uri: String,
    pub app: Rc<dyn CompletionProvider>,
    pub app_hover: Rc<dyn HoverProvider>,
    /// Lines the server sees before the area's text and the user does not (`df: pl.DataFrame`):
    /// names the area is given. Empty for a file.
    pub prelude: Arc<str>,
}

impl ServerProvider {
    /// What the server sees: the prelude, then `text`; `offset` moved past the prelude.
    fn seen(&self, text: &Rope, offset: usize) -> (String, usize) {
        (format!("{}{}", self.prelude, text), self.prelude.len() + offset)
    }

    /// The prelude's lines, taken off a range the server gave.
    fn shift(&self) -> u32 {
        self.prelude.matches('\n').count() as u32
    }
}

/// `range` (a server's, in the text with the prelude) in the area's own lines.
fn unshift(range: &mut lsp_types::Range, lines: u32) {
    range.start.line = range.start.line.saturating_sub(lines);
    range.end.line = range.end.line.saturating_sub(lines);
}

impl CompletionProvider for ServerProvider {
    fn completions(
        &self,
        text: &Rope,
        offset: usize,
        trigger: CompletionContext,
        window: &mut Window,
        cx: &mut App,
    ) -> Task<Result<CompletionResponse>> {
        let own = self.app.completions(text, offset, trigger.clone(), window, cx);
        let replace = crate::complete::word_range(text, &text.to_string(), offset);
        let ((text, offset), lines) = (self.seen(text, offset), self.shift());
        let (client, uri) = (self.client.clone(), self.uri.clone());
        let theirs = cx.background_executor().spawn(async move {
            let trigger = serde_json::to_value(&trigger).unwrap_or(Value::Null);
            client.at("textDocument/completion", &uri, &text, offset, json!({"context": trigger}))
        });
        cx.spawn(async move |_| {
            let mut items = match own.await {
                Ok(CompletionResponse::Array(a)) => a,
                Ok(CompletionResponse::List(l)) => l.items,
                Err(_) => Vec::new(),
            };
            if let Ok(v) = theirs.await
                && let Ok(r) = serde_json::from_value::<CompletionResponse>(v)
            {
                let have: std::collections::HashSet<String> = items.iter().map(|i| i.label.clone()).collect();
                let mut more = match r {
                    CompletionResponse::Array(a) => a,
                    CompletionResponse::List(l) => l.items,
                };
                if lines > 0 {
                    for item in &mut more {
                        match &mut item.text_edit {
                            Some(lsp_types::CompletionTextEdit::Edit(e)) => unshift(&mut e.range, lines),
                            Some(lsp_types::CompletionTextEdit::InsertAndReplace(e)) => {
                                unshift(&mut e.insert, lines);
                                unshift(&mut e.replace, lines);
                            }
                            None => {}
                        }
                    }
                }
                // An item without an edit would replace the editor's idea of the word, dots
                // and all (`math.ac` → `acos`): it replaces the name after the last `.`
                for item in &mut more {
                    if item.text_edit.is_none() {
                        let new_text = item.insert_text.clone().unwrap_or_else(|| item.label.clone());
                        item.text_edit =
                            Some(lsp_types::CompletionTextEdit::Edit(lsp_types::TextEdit { range: replace, new_text }));
                    }
                }
                items.extend(more.into_iter().filter(|i| !have.contains(&i.label)));
            }
            Ok(CompletionResponse::Array(items))
        })
    }

    fn is_completion_trigger(&self, offset: usize, new_text: &str, cx: &mut App) -> bool {
        self.app.is_completion_trigger(offset, new_text, cx)
    }
}

impl HoverProvider for ServerProvider {
    fn hover(&self, text: &Rope, offset: usize, window: &mut Window, cx: &mut App) -> Task<Result<Option<Hover>>> {
        let own = self.app_hover.hover(text, offset, window, cx);
        let ((text, offset), lines) = (self.seen(text, offset), self.shift());
        let (client, uri) = (self.client.clone(), self.uri.clone());
        let theirs = cx
            .background_executor()
            .spawn(async move { client.at("textDocument/hover", &uri, &text, offset, json!({})) });
        cx.spawn(async move |_| {
            if let Ok(v) = theirs.await
                && let Ok(Some(mut h)) = serde_json::from_value::<Option<Hover>>(v)
            {
                if let Some(r) = &mut h.range {
                    unshift(r, lines);
                }
                return Ok(Some(h));
            }
            own.await
        })
    }
}

impl DefinitionProvider for ServerProvider {
    fn definitions(
        &self,
        text: &Rope,
        offset: usize,
        _window: &mut Window,
        cx: &mut App,
    ) -> Task<Result<Vec<LocationLink>>> {
        let ((text, offset), lines) = (self.seen(text, offset), self.shift());
        let (client, uri) = (self.client.clone(), self.uri.clone());
        cx.background_executor().spawn(async move {
            let v = client.at("textDocument/definition", &uri, &text, offset, json!({}))?;
            let mut links = match serde_json::from_value::<Option<GotoDefinitionResponse>>(v)? {
                None => Vec::new(),
                Some(GotoDefinitionResponse::Link(links)) => links,
                Some(GotoDefinitionResponse::Scalar(l)) => vec![link(l)],
                Some(GotoDefinitionResponse::Array(ls)) => ls.into_iter().map(link).collect(),
            };
            // Places in the area itself: in its own lines (the prelude is not shown)
            for l in &mut links {
                if l.target_uri.as_str() == uri {
                    unshift(&mut l.target_range, lines);
                    unshift(&mut l.target_selection_range, lines);
                }
            }
            Ok(links)
        })
    }
}

fn link(l: lsp_types::Location) -> LocationLink {
    LocationLink {
        origin_selection_range: None,
        target_uri: l.uri,
        target_range: l.range,
        target_selection_range: l.range,
    }
}
