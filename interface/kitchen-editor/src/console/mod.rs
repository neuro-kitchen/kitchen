//! The Console: one output per run, newest at the bottom, and a short input under them. A run
//! comes from the input, a cell of a cell document ([`crate::cells`]) or a line sent from a script;
//! its title goes back to what made it ([`ConsoleEvent::Show`]). The app gives the tables
//! ([`ConsoleHost`]); the project's Console session runs the code, every language
//! ([`kitchen_scripts::Session`]; one session, shown by several views, each its own history).
//! What Python holds is [`ConsoleView::made`], for the Variables panel.
//!
//! - [`entry`]: one output.
//! - [`input`]: the input.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::rc::Rc;

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, AppContext as _, Context, EventEmitter, InteractiveElement as _, IntoElement, ParentElement as _, Render,
    ScrollHandle, StatefulInteractiveElement as _, Styled as _, Window, div, px,
};
use kitchen_scripts::{Made, Sent, Session, Variables};
use kitchen_ui::theme::{self, color};
use kitchen_ui::widgets::CodeLanguage;

mod entry;
mod input;
mod sql;
#[cfg(not(target_arch = "wasm32"))]
pub mod table;
#[cfg(target_arch = "wasm32")]
#[path = "table_none.rs"]
mod table;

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
#[derive(Clone, Debug)]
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
    /// On a table: step `step` (from 1) answered; its answer is the table to show.
    Answer { step: usize, table: std::sync::Arc<kitchen_scripts::languages::sql::Table> },
    /// On a table: the steps were written as a script at `path`; open it in the Code view.
    Convert { path: PathBuf },
    /// A line for the status bar.
    Status(String),
    /// On a table: the person asked for the plot an example's answer offers (its card's button;
    /// never on its own): kitchen-plot's catalog kind and columns.
    Plot { kind: kitchen_plot::catalog::PlotKind, mapping: kitchen_plot::table::Mapping },
    /// On a table: Restart or Clear; show the table as it was before the steps again.
    Reset,
}

/// Outputs kept.
const KEPT: usize = 200;

/// The Console.
pub struct ConsoleView {
    host: Rc<dyn ConsoleHost>,
    session: Session,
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
    /// On a table ([`ConsoleView::for_table`]): the rows are `df` / `t`, a step's answer is shown
    /// next. None: cells run as typed.
    table: Option<table::TableMode>,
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
    /// A Console for the project in `folder`, its files in `dir`: a session of its own. Apps
    /// that show the Console in more than one place make one [`Session`] and use
    /// [`ConsoleView::on_session`] for each.
    pub fn new(
        host: Rc<dyn ConsoleHost>,
        folder: PathBuf,
        dir: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        Self::on_session(host, Session::new(&folder, &dir), window, cx)
    }

    /// A Console showing `session` (shared with the other views on it), its own history.
    pub fn on_session(host: Rc<dyn ConsoleHost>, session: Session, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let dir = session.dir().to_path_buf();
        Self::build(host, session, None, Default::default(), "", &dir, "console_cell", window, cx)
    }

    #[allow(clippy::too_many_arguments)]
    fn build(
        host: Rc<dyn ConsoleHost>,
        session: Session,
        table: Option<table::TableMode>,
        words: crate::complete::Vocabulary,
        prelude: &str,
        dir: &std::path::Path,
        name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let input = input::Input::new(window, cx);
        // The app's tables and their columns complete besides Python's names
        let names = crate::complete::Vocabulary { live: Some(input.names.clone()), ..Default::default() }.with(words);
        crate::inline_lsp::attach_with(&input.editor, CodeLanguage::Python, dir, name, names, prelude, cx);
        Self {
            host,
            session,
            input,
            entries: Vec::new(),
            next: 1,
            hot: None,
            made: Vec::new(),
            running: false,
            queue: VecDeque::new(),
            scroll: ScrollHandle::new(),
            table,
        }
    }

    /// The prompt's language.
    pub fn input_language(&self) -> CodeLanguage {
        self.input.language
    }

    /// `text` in the input, in `language` (an example, a step opened again).
    pub fn set_input(&mut self, language: CodeLanguage, text: String, window: &mut Window, cx: &mut Context<Self>) {
        self.set_language(language, cx);
        self.input.recall = None;
        self.input.editor.update(cx, |e, cx| e.set_text(text, window, cx));
    }

    /// The session it shows.
    pub fn session(&self) -> &Session {
        &self.session
    }

    /// The code of the cells that ran without an error, oldest first, in their language (what
    /// Convert to script writes).
    pub fn cells(&self) -> Vec<(CodeLanguage, String)> {
        self.entries.iter().filter(|e| !e.failed()).map(|e| (e.language, e.code.clone())).collect()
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
        // Every language runs in the session; one whose program is missing says so
        let prepared = match &self.table {
            Some(t) => t.variables(cx).map(|v| (table::wrap(language, code), v)),
            None => Ok((code.to_string(), self.host.variables(cx))),
        };
        let (ran, variables) = match prepared {
            Ok(p) => p,
            Err(why) => {
                let failed = kitchen_scripts::CellOutput { error: Some(why), ..Default::default() };
                self.push(Entry::new(0, language, code.trim_end(), title, source, &failed), cx);
                return;
            }
        };
        self.running = true;
        let (session, id) = (self.session.clone(), language.name());
        // A table's rows as `df` need pandas or polars: said before the run (once), not as an
        // ImportError from inside it
        let frames = self.table.is_some() && language == CodeLanguage::Python;
        let task = cx.background_spawn(async move {
            let missing = if frames { session.has_frames().err() } else { None };
            (missing, session.run(id, &ran, variables.as_ref()))
        });
        let code = code.trim_end().to_string();
        cx.spawn(async move |this, cx| {
            let (missing, output) = task.await;
            let _ = this.update(cx, |me, cx| {
                me.running = false;
                if let Some(why) = missing {
                    cx.emit(ConsoleEvent::Status(why));
                }
                if let Some(made) = &output.made {
                    me.made = made.clone();
                    cx.emit(ConsoleEvent::Made);
                } else if language == CodeLanguage::Python {
                    me.made.clear();
                    cx.emit(ConsoleEvent::Made);
                }
                if me.table.is_some() {
                    me.table_ran(language, &code, &output, cx);
                } else if !output.sent.is_empty() {
                    me.host.clone().sent(output.sent.clone(), cx);
                }
                let mut entry = Entry::new(0, language, &code, title, source, &output);
                entry.preview = output.answer.as_ref().map(|a| sql::Preview::of(&a.name, &a.table));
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
        // Its text selectable (and copied with the copy button on its card)
        let markdown = entry.as_markdown();
        if !markdown.is_empty() {
            entry.selectable = Some(cx.new(|cx| {
                gpui_kit::component::text::TextViewState::markdown(&markdown, cx).selectable(true)
            }));
        }
        // A table step's answer that came before its card: its plot, offered on the card
        if let Some(t) = self.table.as_mut()
            && t.unplaced_plot.as_ref().is_some_and(|(code, _)| code == entry.code.trim())
        {
            entry.plot = t.unplaced_plot.take().map(|(_, p)| p);
        }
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
        self.session.stop();
    }

    fn restart(&mut self, cx: &mut Context<Self>) {
        self.queue.clear();
        self.session.stop();
        let session = self.session.clone();
        cx.background_spawn(async move { session.reset() }).detach();
        self.made.clear();
        cx.emit(ConsoleEvent::Made);
        self.table_reset(cx);
        cx.notify();
    }

    fn bar(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let tables: Vec<String> = match self.table {
            Some(_) => vec!["df / t (the table before the steps)".into()],
            None => self.host.variables(cx).list().into_iter().map(|v| v.name).collect(),
        };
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
                me.table_reset(cx);
                cx.notify();
            })))
    }
}

impl ConsoleView {
    /// The log's scroll kept between its top and its end. gpui-fast 0.1.22's wheel handler adds
    /// each turn to the offset unclamped (it only checks the clamped offset would differ, which
    /// past the end it always does), and its fast path paints without the layout that clamps:
    /// the log scrolled on into empty space with no end (found 2026-12-09). Run on every draw;
    /// the wheel draws the view again, so it holds after each turn.
    fn keep_scroll_in_bounds(&self) {
        let (offset, max) = (self.scroll.offset(), self.scroll.max_offset());
        let y = offset.y.clamp(-max.y, px(0.));
        let x = offset.x.clamp(-max.x, px(0.));
        if (x, y) != (offset.x, offset.y) {
            self.scroll.set_offset(gpui_kit::point(x, y));
        }
    }
}

impl Render for ConsoleView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.refresh_names(cx);
        self.keep_scroll_in_bounds();
        let log = v_flex()
            .id("console-log")
            .flex_1()
            .min_h_0()
            .min_w_0()
            .w_full()
            // Up and down only: a wide answer scrolls inside its own card, the log never
            // sideways around empty space
            .overflow_y_scroll()
            .overflow_x_hidden()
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
            .min_w_0()
            .overflow_hidden()
            .bg(color::canvas())
            // The input's top edge being dragged (it may leave the box: followed over the
            // whole Console)
            .on_mouse_move(cx.listener(|me, e: &gpui_kit::MouseMoveEvent, _, cx| {
                let Some((y0, h0)) = me.input.resizing else { return };
                if e.pressed_button != Some(gpui_kit::MouseButton::Left) {
                    me.input.resizing = None;
                    return;
                }
                me.input.set_fixed(Some(h0 + (y0 - e.position.y / px(1.))), cx);
                cx.notify();
            }))
            .on_mouse_up(
                gpui_kit::MouseButton::Left,
                cx.listener(|me, _, _, _| me.input.resizing = None),
            )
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
            .children(self.table_bar(cx))
            .child(self.bar(cx))
            .child(log)
            .child(self.input_view(cx))
    }
}
