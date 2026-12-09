//! The Console's input, after JetBrains' console: one box with the language as its prompt chip
//! (a click, Alt+L or a `%py` / `%sql` / `%rs` at the start picks another), the code (one line
//! that grows to six), and Run, Stop while a run goes. Enter runs, Shift+Enter is a new line,
//! ↑ on the first line and ↓ on the last walk what was typed before; while empty, the keys show
//! at the right. The app's tables and their columns complete (`cells.` offers its columns).

use std::cell::RefCell;
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenu, PopupMenuItem};
use gpui_kit::component::{Icon, Sizable as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement, ParentElement as _, Styled as _,
    Window, div, px,
};
use kitchen_ui::theme::{self, color};
use kitchen_ui::widgets::{CodeLanguage, CodeView};

use super::{ConsoleView, language_label};
use crate::cells;
use crate::complete::{Entry, EntryKind, Vocabulary};

/// Lines the input grows to before it scrolls.
const MAX_LINES: usize = 6;
/// One line of the input, and its padding (px).
const LINE_H: f32 = 18.;
const PAD: f32 = 10.;
/// The box's height at one line.
const BOX_MIN: f32 = 32.;

/// The input.
pub(super) struct Input {
    pub(super) editor: Entity<CodeView>,
    pub(super) language: CodeLanguage,
    /// Which earlier typed run ↑/↓ shows (none: the text being written).
    pub(super) recall: Option<usize>,
    /// The app's tables and their columns, as completions (kept in step with the tables).
    pub(super) names: Rc<RefCell<Vocabulary>>,
    /// The tables the names were made from (rebuilt when they change).
    pub(super) names_of: String,
}

impl Input {
    pub(super) fn new(window: &mut Window, cx: &mut App) -> Self {
        let editor = cx.new(|cx| {
            CodeView::new(CodeLanguage::Python, "", window, cx)
                .editable(true)
                .max_lines(MAX_LINES)
                .borderless()
                .input("")
        });
        Self { editor, language: CodeLanguage::Python, recall: None, names: Rc::default(), names_of: String::new() }
    }

    /// Its height: its lines, up to [`MAX_LINES`].
    pub(super) fn height(&self, cx: &App) -> f32 {
        (self.lines(cx).clamp(1, MAX_LINES) as f32 * LINE_H + PAD).max(BOX_MIN)
    }

    /// How many lines are typed.
    pub(super) fn lines(&self, cx: &App) -> usize {
        self.editor.read(cx).text(cx).split('\n').count()
    }
}

/// The languages in the prompt chip's order.
const LANGUAGES: [(CodeLanguage, &str); 3] =
    [(CodeLanguage::Python, "Python"), (CodeLanguage::Sql, "SQL"), (CodeLanguage::Rust, "Rust")];

/// `code`'s language when it starts with `%py`, `%sql` or `%rs`, and the code after it.
pub(super) fn prefixed(code: &str) -> Option<(CodeLanguage, &str)> {
    let rest = code.trim_start().strip_prefix('%')?;
    let (word, after) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
    Some((cells::named(word)?, after))
}

impl ConsoleView {
    /// Runs what is typed: in its `%` language when it has one, else the prompt's (queued while
    /// another run goes).
    pub(super) fn run_input(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let code = self.input.editor.read(cx).text(cx);
        if code.trim().is_empty() {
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

    /// ↑ on the first line or ↓ on the last walks the history; elsewhere the caret moves.
    pub(super) fn history_key(&mut self, up: bool, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let editor = self.input.editor.read(cx);
        let line = editor.cursor_line(cx);
        let last = self.input.lines(cx).saturating_sub(1);
        if (up && line > 0) || (!up && line < last) {
            return false;
        }
        self.recall(if up { -1 } else { 1 }, window, cx);
        true
    }

    /// The next language the prompt offers (SQL only when this build runs it).
    pub(super) fn next_language(&mut self, cx: &mut Context<Self>) {
        let at = LANGUAGES.iter().position(|(l, _)| *l == self.input.language).unwrap_or(0);
        let next = (1..=LANGUAGES.len())
            .map(|i| LANGUAGES[(at + i) % LANGUAGES.len()].0)
            .find(|l| *l != CodeLanguage::Sql || self.has_sql())
            .unwrap_or(CodeLanguage::Python);
        self.set_language(next, cx);
    }

    /// The app's tables and their columns as completions, made again when the tables change.
    pub(super) fn refresh_names(&mut self, cx: &App) {
        let tables = self.host.variables(cx).list();
        let of: String = tables.iter().map(|t| format!("{}:{};", t.name, t.columns.len())).collect();
        if of == self.input.names_of {
            return;
        }
        let top = tables
            .iter()
            .map(|t| {
                Entry::new(&t.name, EntryKind::Variable, &format!("table · {} × {}", t.rows, t.columns.len()), &t.title)
            })
            .collect();
        let members = tables
            .iter()
            .map(|t| {
                let columns = t
                    .columns
                    .iter()
                    .map(|(c, numeric)| {
                        Entry::new(c, EntryKind::Variable, if *numeric { "number column" } else { "column" }, "")
                    })
                    .collect();
                (vec![t.name.clone()], columns)
            })
            .collect();
        *self.input.names.borrow_mut() = Vocabulary { top, members, ..Default::default() };
        self.input.names_of = of;
    }

    /// The prompt's language.
    pub(super) fn set_language(&mut self, language: CodeLanguage, cx: &mut Context<Self>) {
        self.input.language = language;
        self.input.editor.update(cx, |e, cx| e.set_language(language, cx));
        cx.notify();
    }

    /// The input's box: the prompt chip, the code, Run (Stop while a run goes).
    pub(super) fn input_view(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let (label, fill) = language_label(self.input.language);
        let me = cx.entity().downgrade();
        let has_sql = self.has_sql();
        let current = self.input.language;
        let prompt = Button::new("console-language")
            .small()
            .ghost()
            .child(
                h_flex()
                    .gap(px(theme::XS))
                    .items_center()
                    .child(
                        div()
                            .px(px(5.))
                            .rounded(px(theme::RADIUS_SM))
                            .bg(fill)
                            .text_xs()
                            .text_color(gpui_kit::white())
                            .child(label),
                    )
                    .child(div().text_xs().text_color(color::text_muted()).child("›")),
            )
            .tooltip("The language typed here: click or Alt+L for another, or start with %py, %sql, %rs")
            .dropdown_menu(move |m: PopupMenu, _, _| {
                LANGUAGES.iter().fold(m, |m, (language, name)| {
                    let (me, language) = (me.clone(), *language);
                    let off = language == CodeLanguage::Sql && !has_sql;
                    m.item(
                        PopupMenuItem::new(if off {
                            format!("{name} (not in this build yet)")
                        } else {
                            name.to_string()
                        })
                        .checked(language == current)
                        .disabled(off)
                        .on_click(move |_, _, cx| {
                            let _ = me.update(cx, |c, cx| c.set_language(language, cx));
                        }),
                    )
                })
            });
        let empty = self.input.editor.read(cx).text(cx).is_empty();
        let waiting = self.queue.len();
        let run = if self.running {
            Button::new("console-stop-run")
                .small()
                .ghost()
                .icon(Icon::new(IconName::Square))
                .tooltip("Stop the run and the runs waiting")
                .on_click(cx.listener(|me, _, _, _| me.stop()))
        } else {
            Button::new("console-run")
                .small()
                .ghost()
                .icon(Icon::new(IconName::Play))
                .tooltip("Run (Enter)")
                .on_click(cx.listener(|me, _, window, cx| me.run_input(window, cx)))
        };
        h_flex().flex_none().p(px(theme::SM)).border_t_1().border_color(color::border()).bg(color::panel()).child(
            h_flex()
                .id("console-input-box")
                .relative()
                .flex_1()
                .min_w_0()
                .h(px(self.input.height(cx)))
                .pl(px(theme::XS))
                .pr(px(theme::XS))
                .gap(px(theme::XS))
                .items_center()
                .rounded(px(theme::RADIUS))
                .border_1()
                .border_color(color::border())
                .bg(color::canvas())
                .child(div().flex_none().child(prompt))
                .child(div().flex_1().min_w_0().h_full().flex().items_center().child(self.input.editor.clone()))
                .when(empty, |d| {
                    d.child(
                        div()
                            .absolute()
                            .right(px(40.))
                            .text_xs()
                            .text_color(color::text_disabled())
                            .child("Enter runs · ⇧Enter new line · ↑ history"),
                    )
                })
                .when(waiting > 0, |d| {
                    d.child(
                        div().flex_none().text_xs().text_color(color::text_muted()).child(format!("{waiting} waiting")),
                    )
                })
                .child(div().flex_none().child(run)),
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
