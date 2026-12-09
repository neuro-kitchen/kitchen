//! The Console: one output per run, newest at the bottom, and a short input under them. A run
//! comes from the input, a cell of a cell document ([`crate::cells`]) or a line sent from a script;
//! its title goes back to what made it ([`ConsoleEvent::Show`]). The app gives the tables
//! ([`ConsoleHost`]); kitchen-scripts runs the code ([`kitchen_scripts::Console`]). What Python
//! holds is [`ConsoleView::made`], for the Variables panel.
//!
//! - [`entry`]: one output.
//! - [`input`]: the input.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, AppContext as _, Context, EventEmitter, InteractiveElement as _, IntoElement, ParentElement as _, Render,
    ScrollHandle, StatefulInteractiveElement as _, Styled as _, Window, div, px,
};
use kitchen_contract::Language;
use kitchen_scripts::{CellOutput, Console, Made, Sent, Stop, Variables};
use kitchen_ui::theme::{self, color};
use kitchen_ui::widgets::CodeLanguage;

mod entry;
mod input;
mod sql;

use entry::Entry;
pub use entry::{Source, language_chip, language_label};
pub use sql::Preview;

/// The app's part.
pub trait ConsoleHost {
    /// Its tables, as they are now.
    fn variables(&self, cx: &App) -> Box<dyn Variables>;
    /// A person clicked a table: show it.
    fn open(&self, name: &str, cx: &mut App);
    /// The code handed tables over.
    fn sent(&self, tables: Vec<Sent>, cx: &mut App);
}

/// What the Console tells its owner.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ConsoleEvent {
    /// An output's title was clicked: show `file` at `line` (the cell or line that made it).
    Show {
        /// The script.
        file: PathBuf,
        /// The line (0-based).
        line: usize,
    },
    /// What Python holds changed (the Variables panel redraws).
    Made,
}

/// Outputs kept.
const KEPT: usize = 200;

/// The Console.
pub struct ConsoleView {
    host: Rc<dyn ConsoleHost>,
    console: Arc<Mutex<Console>>,
    stops: [Stop; 2],
    input: input::Input,
    entries: Vec<Entry>,
    /// The number the next output gets.
    next: usize,
    /// The newest output (outlined).
    hot: Option<usize>,
    made: Vec<Made>,
    running: bool,
    /// Runs asked for while one runs (Run all): taken in order.
    queue: VecDeque<Queued>,
    scroll: ScrollHandle,
    /// The Console's files (SQL results are written under `results/`).
    dir: PathBuf,
    /// SQL results, by name (`q1`…): later SQL cells name them.
    results: Vec<(String, Arc<kitchen_dataframe::Table>)>,
}

/// A run waiting its turn.
struct Queued {
    code: String,
    language: CodeLanguage,
    title: Option<String>,
    source: Source,
}

impl EventEmitter<ConsoleEvent> for ConsoleView {}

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
        let input = input::Input::new(window, cx);
        // The app's tables and their columns complete besides Python's names
        let names = crate::complete::Vocabulary { live: Some(input.names.clone()), ..Default::default() };
        crate::inline_lsp::attach(&input.editor, CodeLanguage::Python, &dir, "console_cell", names, cx);
        let dir = dir.clone();
        Self {
            host,
            console: Arc::new(Mutex::new(console)),
            stops,
            input,
            entries: Vec::new(),
            next: 1,
            hot: None,
            made: Vec::new(),
            running: false,
            queue: VecDeque::new(),
            scroll: ScrollHandle::new(),
            dir,
            results: Vec::new(),
        }
    }

    /// What Python holds now.
    pub fn made(&self) -> &[Made] {
        &self.made
    }

    /// The app's part (the Variables panel lists its tables).
    pub fn host(&self) -> Rc<dyn ConsoleHost> {
        self.host.clone()
    }

    /// The outputs, oldest first: where each came from and what it printed.
    pub fn outputs(&self) -> Vec<(String, String)> {
        self.entries.iter().map(|e| (e.source.label(), e.text.clone())).collect()
    }

    /// Whether code runs now, or waits its turn.
    pub fn is_busy(&self) -> bool {
        self.running || !self.queue.is_empty()
    }

    /// Whether a run is going.
    pub fn is_running(&self) -> bool {
        self.running
    }

    /// Whether SQL cells run here (kitchen-editor feature `sql`).
    fn has_sql(&self) -> bool {
        sql::HAS_SQL
    }

    /// Runs what is typed (Enter, ▶).
    pub fn run(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.run_input(window, cx);
    }

    /// Runs `code` in `language` off the UI thread: a cell (`title` its mark's), a line, or what
    /// was typed; its output joins the others.
    pub fn run_code(
        &mut self,
        code: &str,
        language: CodeLanguage,
        title: Option<String>,
        source: Source,
        cx: &mut Context<Self>,
    ) {
        if code.trim().is_empty() {
            return;
        }
        if self.running {
            self.queue.push_back(Queued { code: code.to_string(), language, title, source });
            cx.notify();
            return;
        }
        let run_as = match language {
            CodeLanguage::Rust => Language::Rust,
            CodeLanguage::Sql => return self.run_sql(code, title, source, cx),
            _ => Language::Python,
        };
        self.running = true;
        let (console, variables, text) = (self.console.clone(), self.host.variables(cx), code.to_string());
        let task = cx.background_spawn(async move {
            console.lock().unwrap_or_else(|e| e.into_inner()).run(run_as, &text, variables.as_ref())
        });
        let code = code.trim_end().to_string();
        cx.spawn(async move |this, cx| {
            let output = task.await;
            let _ = this.update(cx, |me, cx| {
                me.running = false;
                if let Some(made) = &output.made {
                    me.made = made.clone();
                    cx.emit(ConsoleEvent::Made);
                } else if run_as == Language::Python {
                    me.made.clear();
                    cx.emit(ConsoleEvent::Made);
                }
                if !output.sent.is_empty() {
                    me.host.clone().sent(output.sent.clone(), cx);
                }
                me.finish(Entry::new(0, language, &code, title, source, &output), cx);
            });
        })
        .detach();
        cx.notify();
    }

    /// A SQL cell: DataFusion over the tables it names and the earlier results. The result is
    /// kept as `q1`… for later SQL cells, and handed to the app (Python and Variables see it).
    fn run_sql(&mut self, code: &str, title: Option<String>, source: Source, cx: &mut Context<Self>) {
        self.running = true;
        let name = format!("q{}", self.results.len() + 1);
        let file = self.dir.join("results").join(format!("{name}.arrow"));
        let (variables, text, kept, n) =
            (self.host.variables(cx), code.to_string(), self.results.clone(), name.clone());
        let task = cx.background_spawn(async move {
            let (table, preview, took) = sql::run(&text, &n, variables.as_ref(), &kept)?;
            let bytes = kitchen_dataframe::ipc::to_ipc(&table).map_err(|e| e.to_string())?;
            std::fs::create_dir_all(file.parent().unwrap_or(&file)).map_err(|e| e.to_string())?;
            std::fs::write(&file, bytes).map_err(|e| format!("{}: {e}", file.display()))?;
            Ok::<_, String>((table, preview, took, file))
        });
        let code = code.trim_end().to_string();
        cx.spawn(async move |this, cx| {
            let done = task.await;
            let _ = this.update(cx, |me, cx| {
                me.running = false;
                let entry = match done {
                    Ok((table, preview, took, file)) => {
                        let out = CellOutput {
                            ok: true,
                            text: format!("{name}: {} rows · DataFusion · {} ms", preview.total, took.as_millis()),
                            ..CellOutput::default()
                        };
                        me.results.push((name.clone(), table));
                        me.host.clone().sent(vec![Sent { name, file }], cx);
                        let mut e = Entry::new(0, CodeLanguage::Sql, &code, title, source, &out);
                        e.preview = Some(preview);
                        e
                    }
                    Err(error) => {
                        let out = CellOutput { error: Some(error), ..CellOutput::default() };
                        Entry::new(0, CodeLanguage::Sql, &code, title, source, &out)
                    }
                };
                me.finish(entry, cx);
            });
        })
        .detach();
        cx.notify();
    }

    /// A run's output joins the others; the next run waiting starts.
    fn finish(&mut self, entry: Entry, cx: &mut Context<Self>) {
        self.push(entry, cx);
        if let Some(q) = self.queue.pop_front() {
            self.run_code(&q.code, q.language, q.title, q.source, cx);
        }
    }

    /// Adds an output, numbered, as the newest.
    fn push(&mut self, mut entry: Entry, cx: &mut Context<Self>) {
        entry.n = self.next;
        self.next += 1;
        self.entries.push(entry);
        if self.entries.len() > KEPT {
            self.entries.remove(0);
        }
        self.hot = Some(self.entries.len() - 1);
        self.scroll.scroll_to_bottom();
        cx.notify();
    }

    /// An output's title: back to what made it.
    fn jump(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(e) = self.entries.get(i) else { return };
        self.hot = Some(i);
        match e.source.clone() {
            Source::Typed => {
                let (code, language) = (e.code.clone(), e.language);
                self.set_language(language, cx);
                self.input.editor.update(cx, |ed, cx| ed.set_text(code, window, cx));
            }
            Source::Cell { file, line, .. } => cx.emit(ConsoleEvent::Show { file, line: line + 1 }),
            Source::Line { file, line } => cx.emit(ConsoleEvent::Show { file, line }),
        }
        cx.notify();
    }

    /// Stops the run and drops the runs waiting.
    pub(super) fn stop(&mut self) {
        self.queue.clear();
        for s in &self.stops {
            s.stop();
        }
    }

    fn restart(&mut self, cx: &mut Context<Self>) {
        self.queue.clear();
        for s in &self.stops {
            s.stop();
        }
        let console = self.console.clone();
        cx.background_spawn(async move { console.lock().unwrap_or_else(|e| e.into_inner()).reset() }).detach();
        self.made.clear();
        cx.emit(ConsoleEvent::Made);
        cx.notify();
    }

    fn bar(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let tables: Vec<String> = self.host.variables(cx).list().into_iter().map(|v| v.name).collect();
        let all_folded = !self.entries.is_empty() && self.entries.iter().all(|e| e.folded);
        let button = |id: &'static str, label: &'static str, tip: &'static str| {
            Button::new(id).ghost().xsmall().label(label).tooltip(tip)
        };
        h_flex()
            .flex_none()
            .h(px(28.))
            .px(px(theme::SM))
            .gap(px(theme::XS))
            .items_center()
            .border_b_1()
            .border_color(color::border())
            .child(div().flex_1().min_w_0().truncate().text_xs().text_color(color::text_muted()).child(
                if tables.is_empty() { "No tables open".to_string() } else { format!("Tables: {}", tables.join(", ")) },
            ))
            .when(self.running, |d| {
                d.child(
                    button("console-stop", "Stop", "Stop the run and the runs waiting")
                        .on_click(cx.listener(|me, _, _, _| me.stop())),
                )
            })
            .child(
                button(
                    "console-fold-all",
                    if all_folded { "Show all" } else { "Fold all" },
                    "Fold or show every output",
                )
                .on_click(cx.listener(move |me, _, _, cx| {
                    me.entries.iter_mut().for_each(|e| e.folded = !all_folded);
                    cx.notify();
                })),
            )
            .child(
                button("console-restart", "Restart", "Stop, and forget what Python holds (Rust cells keep nothing)")
                    .on_click(cx.listener(|me, _, _, cx| me.restart(cx))),
            )
            .child(button("console-clear", "Clear", "Clear the outputs").on_click(cx.listener(|me, _, _, cx| {
                me.entries.clear();
                me.hot = None;
                cx.notify();
            })))
    }
}

impl Render for ConsoleView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.refresh_names(cx);
        let log = v_flex()
            .id("console-log")
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .p(px(theme::SM))
            .gap(px(theme::SM))
            .when(self.entries.is_empty(), |d| {
                d.child(
                    div()
                        .text_xs()
                        .text_color(color::text_muted())
                        .child("Outputs show here, one per run: type below, or run a script's cells."),
                )
            })
            .children((0..self.entries.len()).map(|i| self.entry_view(i, cx)).collect::<Vec<_>>());
        v_flex()
            .size_full()
            .min_h_0()
            .bg(color::canvas())
            .capture_key_down(cx.listener(|me, e: &gpui_kit::KeyDownEvent, window, cx| {
                let k = &e.keystroke;
                let m = &k.modifiers;
                // The completion menu takes Enter (the name is put in; the next Enter runs)
                if me.input.editor.read(cx).menu_open(cx) {
                    return;
                }
                let done = match k.key.as_str() {
                    "enter" if !m.shift && !m.alt => {
                        me.run_input(window, cx);
                        true
                    }
                    "up" if m.alt => {
                        me.recall(-1, window, cx);
                        true
                    }
                    "down" if m.alt => {
                        me.recall(1, window, cx);
                        true
                    }
                    // A terminal's history: ↑ on the first line, ↓ on the last
                    "up" if !m.shift && !m.control && !m.platform => me.history_key(true, window, cx),
                    "down" if !m.shift && !m.control && !m.platform => me.history_key(false, window, cx),
                    "l" if m.alt => {
                        me.next_language(cx);
                        true
                    }
                    _ => false,
                };
                if done {
                    cx.stop_propagation();
                }
            }))
            .child(self.bar(cx))
            .child(log)
            .child(self.input_view(cx))
    }
}
