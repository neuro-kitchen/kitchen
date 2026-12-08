//! The Console: a cell in Python or Rust, what ran above it, and the variables beside it: the app's
//! tables (there by name) and what Python made. The app gives the tables ([`ConsoleHost`]);
//! kitchen-scripts runs the cells ([`kitchen_scripts::Console`]).

use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{Disableable as _, Icon, Selectable as _, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, AppContext as _, Context, Entity, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _,
    Render, ScrollHandle, SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, px,
};
use kitchen_contract::Language;
use kitchen_scripts::{CellOutput, Console, Made, Sent, Stop, Variable, Variables};
use kitchen_ui::theme::{self, color, fonts};
use kitchen_ui::widgets::{CodeLanguage, CodeView};

/// The app's part.
pub trait ConsoleHost {
    /// Its tables, as they are now.
    fn variables(&self, cx: &App) -> Box<dyn Variables>;
    /// A person clicked a table: show it.
    fn open(&self, name: &str, cx: &mut App);
    /// The code handed tables over.
    fn sent(&self, tables: Vec<Sent>, cx: &mut App);
}

/// One cell that ran.
struct Ran {
    code: SharedString,
    /// Its code, output and error, as shown.
    shown: [String; 3],
}

impl Ran {
    fn new(language: Language, code: &str, output: &CellOutput) -> Self {
        let mark = if language == Language::Python { ">>> " } else { "rs> " };
        let marked: String =
            code.lines().enumerate().map(|(i, l)| format!("{}{l}\n", if i == 0 { mark } else { "... " })).collect();
        let error = output.error.as_deref().unwrap_or_default();
        Self { code: code.to_string().into(), shown: [shortened(&marked), shortened(&output.text), shortened(error)] }
    }

    fn lines(&self) -> usize {
        self.shown.iter().map(|t| t.lines().count()).sum()
    }
}

/// Cells kept (Alt+Up).
const KEPT: usize = 60;
/// Lines of one cell's output, code or error shown, and of all cells: each line is drawn every frame.
const CELL_LINES: usize = 300;
const ALL_LINES: usize = 1000;
/// Characters of a line shown.
const LINE_CHARS: usize = 2000;

/// The end of `text` as the screen shows it: its last [`CELL_LINES`] lines, long ones cut.
fn shortened(text: &str) -> String {
    let hidden = text.lines().count().saturating_sub(CELL_LINES);
    let mut out = if hidden > 0 { format!("… {hidden} earlier lines not shown\n") } else { String::new() };
    for line in text.lines().skip(hidden) {
        match line.char_indices().nth(LINE_CHARS) {
            Some((at, _)) => out.extend([&line[..at], " … (line cut)"]),
            None => out.push_str(line),
        }
        out.push('\n');
    }
    out
}

/// The first cell shown, given each one's lines: the newest that fit, and always the last.
fn first_shown(lines: impl DoubleEndedIterator<Item = usize> + ExactSizeIterator) -> usize {
    let (mut first, mut total) = (lines.len(), 0);
    for n in lines.rev() {
        total += n;
        if total > ALL_LINES && total > n {
            break;
        }
        first -= 1;
    }
    first
}

/// The Console.
pub struct ConsoleView {
    host: Rc<dyn ConsoleHost>,
    console: Arc<Mutex<Console>>,
    stops: [Stop; 2],
    language: Language,
    editor: Entity<CodeView>,
    ran: Vec<Ran>,
    made: Vec<Made>,
    running: bool,
    /// The cells that ran, for Alt+Up; and where in them.
    recall: Option<usize>,
    scroll: ScrollHandle,
    /// The Console's folder (the language server sees the cell there).
    dir: PathBuf,
    /// The tables and variables beside the cells show.
    show_variables: bool,
}

impl ConsoleView {
    /// A Console for the project in `folder`, its files in `dir`.
    pub fn new(
        host: Rc<dyn ConsoleHost>,
        folder: PathBuf,
        dir: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let console = Console::new(&folder, &dir);
        let stops = console.stops();
        let editor = cx.new(|cx| CodeView::new(CodeLanguage::Python, "", window, cx).editable(true));
        crate::inline_lsp::attach(&editor, CodeLanguage::Python, &dir, "console_cell", Default::default(), cx);
        Self {
            host,
            console: Arc::new(Mutex::new(console)),
            stops,
            language: Language::Python,
            editor,
            ran: Vec::new(),
            made: Vec::new(),
            running: false,
            recall: None,
            scroll: ScrollHandle::new(),
            dir,
            show_variables: true,
        }
    }

    fn set_language(&mut self, language: Language, window: &mut Window, cx: &mut Context<Self>) {
        if self.language == language {
            return;
        }
        self.language = language;
        let shown = if language == Language::Python { CodeLanguage::Python } else { CodeLanguage::Rust };
        self.editor = cx.new(|cx| CodeView::new(shown, "", window, cx).editable(true));
        let dir = self.dir.clone();
        crate::inline_lsp::attach(&self.editor, shown, &dir, "console_cell", Default::default(), cx);
        cx.notify();
    }

    /// Runs the cell off the UI thread.
    pub fn run(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let code = self.editor.read(cx).text(cx);
        if self.running || code.trim().is_empty() {
            return;
        }
        self.running = true;
        self.recall = None;
        let (console, variables, language) = (self.console.clone(), self.host.variables(cx), self.language);
        let text = code.clone();
        let task = cx.background_spawn(async move {
            console.lock().unwrap_or_else(|e| e.into_inner()).run(language, &text, variables.as_ref())
        });
        self.editor.update(cx, |e, cx| e.set_text(String::new(), window, cx));
        cx.spawn(async move |this, cx| {
            let output = task.await;
            let _ = this.update(cx, |me, cx| {
                me.running = false;
                if let Some(made) = &output.made {
                    me.made = made.clone();
                } else if language == Language::Python {
                    me.made.clear();
                }
                if !output.sent.is_empty() {
                    me.host.clone().sent(output.sent.clone(), cx);
                }
                me.ran.push(Ran::new(language, code.trim_end(), &output));
                if me.ran.len() > KEPT {
                    me.ran.remove(0);
                }
                me.scroll.scroll_to_bottom();
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// An earlier cell back in the editor (`-1`: the one before).
    fn recall(&mut self, by: isize, window: &mut Window, cx: &mut Context<Self>) {
        let n = self.ran.len();
        let at = self.recall.unwrap_or(n) as isize + by;
        if at < 0 || at > n as isize {
            return;
        }
        self.recall = Some(at as usize);
        let text = self.ran.get(at as usize).map(|r| r.code.to_string()).unwrap_or_default();
        self.editor.update(cx, |e, cx| e.set_text(text, window, cx));
    }

    fn restart(&mut self, cx: &mut Context<Self>) {
        for s in &self.stops {
            s.stop();
        }
        let console = self.console.clone();
        cx.background_spawn(async move { console.lock().unwrap_or_else(|e| e.into_inner()).reset() }).detach();
        self.made.clear();
        cx.notify();
    }

    fn variable_row(
        &self,
        name: &str,
        what: String,
        title: Option<String>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let (host, open) = (self.host.clone(), name.to_string());
        let is_table = title.is_some();
        h_flex()
            .id(SharedString::from(format!("console-var-{name}")))
            .px(px(theme::SM))
            .py(px(3.))
            .gap(px(theme::SM))
            .items_center()
            .when(is_table, |d| d.cursor_pointer().hover(|d| d.bg(color::hover())))
            .when(is_table, |d| d.on_click(cx.listener(move |_, _, _, cx| host.open(&open, cx))))
            .child(
                Icon::new(if is_table { IconName::Table } else { IconName::Dash })
                    .xsmall()
                    .text_color(color::text_muted()),
            )
            .child(
                div().flex_none().text_xs().font_family(fonts::MONO).text_color(color::text()).child(name.to_string()),
            )
            .child(div().flex_1().min_w_0().truncate().text_xs().text_color(color::text_muted()).child(what))
    }

    fn variables_pane(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let tables: Vec<Variable> = self.host.variables(cx).list();
        let heading = |t: &'static str| {
            div()
                .px(px(theme::SM))
                .pt(px(theme::SM))
                .text_xs()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(color::text_muted())
                .child(t)
        };
        let mut pane = v_flex()
            .id("console-variables")
            .flex_none()
            .w(px(200.))
            .h_full()
            .overflow_y_scroll()
            .border_l_1()
            .border_color(color::border())
            .bg(color::panel());
        pane = pane.child(heading("Tables"));
        if tables.is_empty() {
            pane = pane.child(
                div().px(px(theme::SM)).text_xs().text_color(color::text_muted()).child("Open a table to use it here."),
            );
        }
        for v in &tables {
            pane = pane.child(self.variable_row(
                &v.name,
                format!("{} × {}", v.rows, v.columns.len()),
                Some(v.title.clone()),
                cx,
            ));
        }
        if !self.made.is_empty() {
            pane = pane.child(heading("Made in Python"));
            for m in &self.made {
                pane = pane.child(self.variable_row(&m.name, format!("{} · {}", m.ty, m.shape), None, cx));
            }
        }
        pane
    }
}

impl Render for ConsoleView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let running = self.running;
        let tab = |id: &'static str, label: &'static str, language: Language, cx: &mut Context<Self>| {
            Button::new(id)
                .ghost()
                .xsmall()
                .label(label)
                .selected(self.language == language)
                .on_click(cx.listener(move |me, _, window, cx| me.set_language(language, window, cx)))
        };
        let hint = match self.language {
            Language::Python => {
                "Tables are here by name. send(table, \"name\") gives one to the app. Ctrl+Enter runs, Alt+Up recalls."
            }
            Language::Rust => {
                "Tables are here by name. send(&table, \"name\")? gives one to the app; what a cell makes is not kept. Ctrl+Enter runs."
            }
        };
        let n_tables = self.host.variables(cx).list().len();
        let bar = h_flex()
            .flex_none()
            .h(px(28.))
            .px(px(theme::SM))
            .gap(px(theme::XS))
            .items_center()
            .border_b_1()
            .border_color(color::border())
            .child(tab("console-python", "Python", Language::Python, cx))
            .child(tab("console-rust", "Rust", Language::Rust, cx))
            .child(Button::new("console-hint").ghost().xsmall().icon(Icon::new(IconName::Info)).tooltip(hint))
            .child(div().flex_1().min_w_0())
            .child(
                Button::new("console-variables")
                    .ghost()
                    .xsmall()
                    .icon(Icon::new(IconName::Table))
                    .label(format!("Tables {n_tables}"))
                    .selected(self.show_variables)
                    .tooltip("Show or hide the tables and what Python made")
                    .on_click(cx.listener(|me, _, _, cx| {
                        me.show_variables = !me.show_variables;
                        cx.notify();
                    })),
            )
            .child(
                Button::new("console-restart")
                    .ghost()
                    .xsmall()
                    .icon(Icon::new(IconName::Trash))
                    .tooltip("Stop, and forget what Python holds")
                    .on_click(cx.listener(|me, _, _, cx| me.restart(cx))),
            )
            .when(running, |d| {
                d.child(Button::new("console-stop").xsmall().label("Stop").on_click(cx.listener(|me, _, _, _| {
                    for s in &me.stops {
                        s.stop();
                    }
                })))
            })
            .child(
                Button::new("console-run")
                    .primary()
                    .xsmall()
                    .icon(Icon::new(IconName::Play))
                    .label(if running { "Running…" } else { "Run" })
                    .tooltip("Run the cell (Ctrl+Enter). Alt+Up: an earlier cell")
                    .disabled(running)
                    .on_click(cx.listener(|me, _, window, cx| me.run(window, cx))),
            );
        let mono = |text: &str, c: gpui_kit::Hsla| {
            v_flex().children(
                text.lines()
                    .map(|l| div().text_xs().font_family(fonts::MONO).text_color(c).child(l.to_string()))
                    .collect::<Vec<_>>(),
            )
        };
        let first = first_shown(self.ran.iter().map(Ran::lines));
        let log = v_flex()
            .id("console-log")
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .p(px(theme::SM))
            .gap(px(theme::SM))
            .when(first > 0, |d| {
                d.child(
                    div().text_xs().text_color(color::text_muted()).child(format!("… {first} earlier cells not shown")),
                )
            })
            .children(self.ran[first..].iter().map(|r| {
                let [code, text, error] = &r.shown;
                v_flex()
                    .gap(px(2.))
                    .child(mono(code, color::text_muted()))
                    .child(mono(text, color::text()))
                    .child(mono(error, color::danger()))
            }));
        v_flex()
            .size_full()
            .min_h_0()
            .bg(color::canvas())
            .capture_key_down(cx.listener(|me, e: &gpui_kit::KeyDownEvent, window, cx| {
                let k = &e.keystroke;
                let done = match k.key.as_str() {
                    "enter" if k.modifiers.control || k.modifiers.platform => {
                        me.run(window, cx);
                        true
                    }
                    "up" if k.modifiers.alt => {
                        me.recall(-1, window, cx);
                        true
                    }
                    "down" if k.modifiers.alt => {
                        me.recall(1, window, cx);
                        true
                    }
                    _ => false,
                };
                if done {
                    cx.stop_propagation();
                }
            }))
            .child(bar)
            .child(
                h_flex()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .child(
                        v_flex().flex_1().min_w_0().h_full().child(log).child(
                            div()
                                .flex_none()
                                .h(px(110.))
                                .w_full()
                                .border_t_1()
                                .border_color(color::border())
                                .child(self.editor.clone()),
                        ),
                    )
                    .when(self.show_variables, |d| d.child(self.variables_pane(cx))),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_output_shows_its_end() {
        assert_eq!(shortened("a\nb"), "a\nb\n");
        let many: String = (0..5000).map(|i| format!("{i}\n")).collect();
        let s = shortened(&many);
        assert_eq!(s.lines().count(), CELL_LINES + 1);
        assert!(s.starts_with("… 4700 earlier lines") && s.ends_with("4999\n"));
        assert!(shortened(&"é".repeat(100_000)).chars().count() < LINE_CHARS + 30);
    }

    #[test]
    fn the_newest_cells_that_fit_are_shown() {
        assert_eq!(first_shown([1, 2, 3].into_iter()), 0);
        assert_eq!(first_shown([600, 600, 300].into_iter()), 1);
        assert_eq!(first_shown([10, 5000].into_iter()), 1, "the last always");
        assert_eq!(first_shown(std::iter::empty::<usize>()), 0);
    }
}
