//! The Console's input: one line that grows to six, under the outputs. Enter runs, Shift+Enter is
//! a new line, Alt+↑/↓ walk what was typed before; the language is picked by its chips or a
//! `%py` / `%sql` / `%rs` at the start.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{Disableable as _, Icon, Selectable as _, Sizable as _, h_flex};
use gpui_kit::{
    App, AppContext as _, Context, Entity, IntoElement, ParentElement as _, SharedString, Styled as _, Window, div, px,
};
use kitchen_ui::theme::{self, color};
use kitchen_ui::widgets::{CodeLanguage, CodeView};

use super::ConsoleView;
use crate::cells;

/// Lines the input grows to before it scrolls.
const MAX_LINES: usize = 6;
/// One line of the input, and its padding (px).
const LINE_H: f32 = 18.;
const PAD: f32 = 10.;

/// The input.
pub(super) struct Input {
    pub(super) editor: Entity<CodeView>,
    pub(super) language: CodeLanguage,
    /// Which earlier typed run Alt+↑/↓ shows (none: the text being written).
    pub(super) recall: Option<usize>,
}

impl Input {
    pub(super) fn new(window: &mut Window, cx: &mut App) -> Self {
        let editor = cx.new(|cx| {
            CodeView::new(CodeLanguage::Python, "", window, cx)
                .editable(true)
                .max_lines(MAX_LINES)
                .borderless()
                .input("Enter runs")
        });
        Self { editor, language: CodeLanguage::Python, recall: None }
    }

    /// Its height: its lines, up to [`MAX_LINES`].
    pub(super) fn height(&self, cx: &App) -> f32 {
        let lines = self.editor.read(cx).text(cx).split('\n').count().clamp(1, MAX_LINES);
        lines as f32 * LINE_H + PAD
    }
}

/// The input box's height at one line: the language chips and Run line up with it.
const BOX_MIN: f32 = 28.;

/// `code`'s language when it starts with `%py`, `%sql` or `%rs`, and the code after it.
pub(super) fn prefixed(code: &str) -> Option<(CodeLanguage, &str)> {
    let rest = code.trim_start().strip_prefix('%')?;
    let (word, after) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
    Some((cells::named(word)?, after))
}

impl ConsoleView {
    /// Runs what is typed: in its `%` language when it has one, else the chips'.
    pub(super) fn run_input(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let code = self.input.editor.read(cx).text(cx);
        if self.running || code.trim().is_empty() {
            return;
        }
        let (language, code) = match prefixed(&code) {
            Some((l, rest)) => (l, rest.to_string()),
            None => (self.input.language, code),
        };
        self.input.recall = None;
        self.input.editor.update(cx, |e, cx| e.set_text(String::new(), window, cx));
        self.run_code(&code, language, None, super::Source::Typed, cx);
    }

    /// An earlier typed run back in the input (`-1`: the one before).
    pub(super) fn recall(&mut self, by: isize, window: &mut Window, cx: &mut Context<Self>) {
        let typed: Vec<(String, CodeLanguage)> = self
            .entries
            .iter()
            .filter(|e| e.source == super::Source::Typed)
            .map(|e| (e.code.clone(), e.language))
            .collect();
        let n = typed.len();
        let at = self.input.recall.unwrap_or(n) as isize + by;
        if at < 0 || at > n as isize {
            return;
        }
        self.input.recall = Some(at as usize);
        let (text, language) = typed.get(at as usize).cloned().unwrap_or((String::new(), self.input.language));
        self.set_language(language, cx);
        self.input.editor.update(cx, |e, cx| e.set_text(text, window, cx));
    }

    /// The chips' language.
    pub(super) fn set_language(&mut self, language: CodeLanguage, cx: &mut Context<Self>) {
        self.input.language = language;
        self.input.editor.update(cx, |e, cx| e.set_language(language, cx));
        cx.notify();
    }

    /// The input's row: the chips, the editor, ▶.
    pub(super) fn input_view(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let chip = |language: CodeLanguage, label: &'static str, cx: &mut Context<Self>| {
            let sql_missing = language == CodeLanguage::Sql && !self.has_sql();
            Button::new(SharedString::from(format!("console-lang-{label}")))
                .ghost()
                .small()
                .label(label)
                .selected(self.input.language == language)
                .disabled(sql_missing)
                .tooltip(if sql_missing { "SQL cells are not in this build yet" } else { "The language typed here" })
                .on_click(cx.listener(move |me, _, _, cx| me.set_language(language, cx)))
        };
        h_flex()
            .flex_none()
            .gap(px(theme::SM))
            .p(px(theme::SM))
            .items_start()
            .border_t_1()
            .border_color(color::border())
            .bg(color::panel())
            .child(
                h_flex()
                    .flex_none()
                    .h(px(BOX_MIN))
                    .px(px(2.))
                    .rounded(px(theme::RADIUS))
                    .bg(color::control())
                    .child(chip(CodeLanguage::Python, "Py", cx))
                    .child(chip(CodeLanguage::Sql, "SQL", cx))
                    .child(chip(CodeLanguage::Rust, "Rs", cx)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h(px(self.input.height(cx).max(BOX_MIN)))
                    .flex()
                    .items_center()
                    .px(px(theme::SM))
                    .rounded(px(theme::RADIUS))
                    .border_1()
                    .border_color(color::border())
                    .bg(color::canvas())
                    .overflow_hidden()
                    .child(self.input.editor.clone()),
            )
            .child(
                div().flex_none().h(px(BOX_MIN)).flex().items_center().child(
                    Button::new("console-run")
                        .primary()
                        .small()
                        .icon(Icon::new(IconName::Play))
                        .tooltip("Run (Enter) · Shift+Enter: a new line · Alt+↑: what you typed before")
                        .disabled(self.running)
                        .on_click(cx.listener(|me, _, window, cx| me.run_input(window, cx))),
                ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_percent_word_picks_the_language() {
        assert_eq!(prefixed("%sql SELECT 1"), Some((CodeLanguage::Sql, "SELECT 1")));
        assert_eq!(prefixed("  %rs\nlet x = 1;").map(|p| p.0), Some(CodeLanguage::Rust));
        assert_eq!(prefixed("%time x"), None);
        assert_eq!(prefixed("x % 2"), None);
    }
}
