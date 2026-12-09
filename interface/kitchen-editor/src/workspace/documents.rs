//! Documents the app shows in Code, view only: what it keeps itself (its pipeline as JSON), read
//! beside the scripts and always current. The script open stays open, its edits kept.

use super::*;

/// A document as shown.
pub(super) struct Document {
    pub(super) name: SharedString,
    language: CodeLanguage,
    text: String,
    /// Its view once opened, and the text in it.
    view: Option<Entity<CodeView>>,
    shown: String,
}

impl CodeWorkspace {
    /// Shows `text` as the view-only document `name` (`pipeline.json`; its extension says its
    /// language), or its newer text when it is there. It is listed above the scripts.
    pub fn set_document(&mut self, name: impl Into<SharedString>, text: impl Into<String>, cx: &mut Context<Self>) {
        let (name, text) = (name.into(), text.into());
        match self.documents.iter_mut().find(|d| d.name == name) {
            Some(d) if d.text == text => return,
            Some(d) => d.text = text,
            None => {
                let language = CodeLanguage::from_name(name.rsplit('.').next().unwrap_or_default());
                self.documents.push(Document { name, language, text, view: None, shown: String::new() });
            }
        }
        cx.notify();
    }

    /// Shows `docs` as the documents named under `prefix` (`runs/`): the ones under it not in
    /// `docs` go (the open one too: Code shows the script again).
    pub fn set_documents(&mut self, prefix: &str, docs: Vec<(SharedString, String)>, cx: &mut Context<Self>) {
        let open = self.document.map(|i| self.documents[i].name.clone());
        let before = self.documents.len();
        self.documents.retain(|d| !d.name.starts_with(prefix) || docs.iter().any(|(n, _)| *n == d.name));
        if self.documents.len() != before {
            self.document = open.and_then(|n| self.documents.iter().position(|d| d.name == n));
            cx.notify();
        }
        for (name, text) in docs {
            self.set_document(name, text, cx);
        }
    }

    /// Opens the document `name` in place of the script; `false` when there is none.
    pub fn open_document(&mut self, name: &str, cx: &mut Context<Self>) -> bool {
        self.document = self.documents.iter().position(|d| d.name.as_ref() == name);
        cx.notify();
        self.document.is_some()
    }

    /// The document open, with its text (`None`: a script, or nothing).
    pub fn document(&self) -> Option<(&str, &str)> {
        let d = &self.documents[self.document?];
        Some((d.name.as_ref(), d.text.as_str()))
    }

    /// The open document's view, its text current.
    pub(super) fn document_view(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<Entity<CodeView>> {
        let d = &mut self.documents[self.document?];
        let view = match &d.view {
            Some(v) => v.clone(),
            None => {
                let v = cx.new(|cx| CodeView::new(d.language, d.text.clone(), window, cx));
                d.shown = d.text.clone();
                d.view.insert(v).clone()
            }
        };
        if d.shown != d.text {
            d.shown = d.text.clone();
            view.update(cx, |v, cx| v.set_text(d.text.clone(), window, cx));
        }
        Some(view)
    }

    /// Refuses `what` while a document is open (it is about the script, which is not shown).
    pub(super) fn not_a_document(&self, what: &str) -> Result<(), String> {
        match self.document() {
            Some((name, _)) => Err(format!("{name} is view only: {what}")),
            None => Ok(()),
        }
    }

    /// The documents' rows of the scripts list.
    pub(super) fn document_rows(&self, cx: &mut Context<Self>) -> Vec<gpui_kit::AnyElement> {
        self.documents
            .iter()
            .enumerate()
            .map(|(i, d)| {
                let on = self.document == Some(i);
                h_flex()
                    .id(SharedString::from(format!("document-{}", d.name)))
                    .h(px(24.))
                    .px(px(theme::SM))
                    .gap(px(theme::XS))
                    .items_center()
                    .rounded(px(theme::RADIUS_SM))
                    .when(on, |d| d.bg(color::selection()).border_l_2().border_color(color::selection_edge()))
                    .when(!on, |d| d.hover(|d| d.bg(color::hover())))
                    .cursor_pointer()
                    .on_click(cx.listener(move |w, _, _, cx| {
                        w.document = Some(i);
                        cx.notify();
                    }))
                    .child(Icon::new(IconName::Workflow).small().text_color(color::accent_mark()))
                    .child(
                        div().flex_1().min_w_0().truncate().text_sm().text_color(color::text()).child(d.name.clone()),
                    )
                    .child(div().flex_none().text_xs().text_color(color::text_muted()).child("view only"))
                    .into_any_element()
            })
            .collect()
    }
}
