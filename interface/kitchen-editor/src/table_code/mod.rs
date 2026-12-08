//! Code on a table, the same in every app: a Python, Rust or SQL step run on the rows shown, its
//! answer the table shown next; the steps kept, opened again and exported as one script.
//!
//! Python and Rust run in a [`Console`] of their own (the rows are `df`, sent back as `result`);
//! SQL is kitchen-dataframe's SQL Step (`t`, feature `sql`). The app gives the rows and shows the
//! answers ([`TableCodeHost`], [`TableCodeEvent`]).

mod language;
mod vocabulary;

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{Disableable as _, Icon, Selectable as _, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, AppContext as _, Context, Entity, EventEmitter, FontWeight, InteractiveElement as _, IntoElement,
    KeyDownEvent, ParentElement as _, Render, SharedString, StatefulInteractiveElement as _, Styled as _, Window, div,
    px,
};
use kitchen_dataframe::Table;
use kitchen_scripts::{Console, Stop};
use kitchen_ui::theme::{self, color, fonts};
use kitchen_ui::widgets::CodeView;

pub use language::{PYTHON_PRELUDE, TableLanguage, export, wrapped};

use crate::table_variables::TableVariables;

/// The rows shown, made into a table off the UI thread.
pub type Rows = Box<dyn FnOnce() -> Result<Table, String> + Send>;

/// The app's part.
pub trait TableCodeHost {
    /// The rows shown now (none: no table is shown). Called from the pane's own update.
    fn rows(&self, cx: &mut App) -> Option<Rows>;
    /// Where exported steps are written: a file named `name` (`table_steps.py`).
    fn export_path(&self, name: &str, cx: &App) -> PathBuf;
}

/// What the app shows.
pub enum TableCodeEvent {
    /// Step `step` (from 1) ran: its answer is the table to show.
    Ran { step: usize, table: Arc<Table> },
    /// A line for the status bar.
    Status(String),
}

/// A step that ran.
#[derive(Clone, Debug)]
pub struct TableStep {
    pub language: TableLanguage,
    pub code: String,
    /// The rows of its answer.
    pub rows: usize,
}

/// The pane: language, Run, Example, Export, the editor; the app places it (under its table).
pub struct TableCode {
    host: Rc<dyn TableCodeHost>,
    console: Arc<Mutex<Console>>,
    stops: [Stop; 2],
    language: TableLanguage,
    editor: Entity<CodeView>,
    steps: Vec<TableStep>,
    running: bool,
    /// What the last step printed, and whether it failed.
    said: Option<(bool, String)>,
    /// TableCode's own files: the Console's, the rows as columns, ty's view of the step.
    dir: PathBuf,
    /// Where the steps were written (`lucem's Analyze`), for the exported file.
    from: String,
    examples: Vec<(TableLanguage, String)>,
}

impl EventEmitter<TableCodeEvent> for TableCode {}

impl TableCode {
    /// The pane for the project in `folder` (its Python), its own files in `dir`; `from` names the
    /// place in the app (`lucem's Analyze`).
    pub fn new(
        host: Rc<dyn TableCodeHost>,
        folder: &Path,
        dir: PathBuf,
        from: impl Into<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let console = Console::new(folder, &dir.join("console"));
        let stops = console.stops();
        let language = TableLanguage::Python;
        let editor = Self::editor(language, language.example(), &dir, window, cx);
        Self {
            host,
            console: Arc::new(Mutex::new(console)),
            stops,
            language,
            editor,
            steps: Vec::new(),
            running: false,
            said: None,
            dir,
            from: from.into(),
            examples: Vec::new(),
        }
    }

    /// The app's own example for `language` (its column names), shown instead of kitchen's.
    pub fn example(
        mut self,
        language: TableLanguage,
        text: impl Into<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        self.examples.push((language, text.into()));
        if language == self.language {
            let text = self.example_for(language);
            self.editor.update(cx, |e, cx| e.set_text(text, window, cx));
        }
        self
    }

    fn example_for(&self, language: TableLanguage) -> String {
        self.examples
            .iter()
            .rev()
            .find(|(l, _)| *l == language)
            .map_or_else(|| language.example().to_string(), |(_, t)| t.clone())
    }

    fn editor(language: TableLanguage, text: &str, dir: &Path, window: &mut Window, cx: &mut App) -> Entity<CodeView> {
        let shown = language.code_language();
        let editor = cx.new(|cx| CodeView::new(shown, text, window, cx).editable(true));
        let names = vocabulary::vocabulary(language);
        crate::inline_lsp::attach_with(&editor, shown, dir, "table_steps", names, language.prelude(), cx);
        editor
    }

    /// The steps run so far.
    pub fn steps(&self) -> &[TableStep] {
        &self.steps
    }

    pub fn language(&self) -> TableLanguage {
        self.language
    }

    /// Another language: the editor starts from its example.
    pub fn set_language(&mut self, language: TableLanguage, window: &mut Window, cx: &mut Context<Self>) {
        if self.language == language {
            return;
        }
        self.language = language;
        let text = self.example_for(language);
        self.editor = Self::editor(language, &text, &self.dir, window, cx);
        cx.notify();
    }

    /// Step `i` back in the editor, in its language.
    pub fn open_step(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(step) = self.steps.get(i).cloned() else { return };
        self.set_language(step.language, window, cx);
        self.editor.update(cx, |e, cx| e.set_text(step.code, window, cx));
        cx.notify();
    }

    /// Runs the editor's step on the rows shown, off the UI thread.
    pub fn run(&mut self, cx: &mut Context<Self>) {
        let code = self.editor.read(cx).text(cx);
        if self.running || code.trim().is_empty() {
            return;
        }
        let Some(rows) = self.host.rows(cx) else {
            cx.emit(TableCodeEvent::Status("No table is shown to run the step on".into()));
            return;
        };
        let (language, console, columns) = (self.language, self.console.clone(), self.dir.join("variables"));
        self.running = true;
        self.said = None;
        let text = code.clone();
        let work = cx.background_executor().spawn(async move { run_step(language, &text, rows, &console, &columns) });
        cx.spawn(async move |this, cx| {
            let (answer, printed) = work.await;
            let _ = this.update(cx, |me, cx| {
                me.running = false;
                match answer {
                    Ok(table) => {
                        let rows = table.height();
                        me.steps.push(TableStep { language, code, rows });
                        let step = me.steps.len();
                        me.said = (!printed.trim().is_empty()).then(|| (false, printed));
                        cx.emit(TableCodeEvent::Ran { step, table: Arc::new(table) });
                        cx.emit(TableCodeEvent::Status(format!("Step {step}: {rows} rows")));
                    }
                    Err(e) => {
                        me.said = Some((true, if printed.trim().is_empty() { e } else { format!("{printed}{e}") }))
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn stop(&self) {
        for s in &self.stops {
            s.stop();
        }
    }

    /// Writes the steps as one script, in the first step's language.
    pub fn export(&self, cx: &mut Context<Self>) {
        let Some(first) = self.steps.first() else { return };
        let language = first.language;
        let steps: Vec<(TableLanguage, String)> = self.steps.iter().map(|s| (s.language, s.code.clone())).collect();
        let path = self.host.export_path(&format!("table_steps.{}", language.extension()), cx);
        let msg = match std::fs::write(&path, export(&self.from, language, &steps)) {
            Ok(()) => format!("Steps written to {}", path.display()),
            Err(e) => format!("Could not write the steps: {e}"),
        };
        cx.emit(TableCodeEvent::Status(msg));
    }
}

/// A step's answer, and what it printed. Blocking.
fn run_step(
    language: TableLanguage,
    code: &str,
    rows: Rows,
    console: &Mutex<Console>,
    columns: &Path,
) -> (Result<Table, String>, String) {
    let input = match rows() {
        Ok(t) => t,
        Err(e) => return (Err(e), String::new()),
    };
    let Some(script) = language.script() else { return (sql(&input, code), String::new()) };
    // The rows as columns anew each run (a column written once is not written again)
    let _ = std::fs::remove_dir_all(columns);
    let version = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    let variables = TableVariables::new(columns, vec![("df".into(), Arc::new(input), version.to_string())]);
    let out = console.lock().unwrap_or_else(|e| e.into_inner()).run(script, &wrapped(language, code), &variables);
    let answer = match (out.error, out.sent.iter().rev().find(|s| s.name == "result")) {
        (Some(e), _) => Err(e),
        (None, Some(sent)) => read_sent(&sent.file),
        (None, None) => Err("the step gave no table".into()),
    };
    for s in &out.sent {
        let _ = std::fs::remove_file(&s.file);
    }
    (answer, out.text)
}

/// A table the Console was handed: Arrow (Polars) or CSV.
fn read_sent(file: &Path) -> Result<Table, String> {
    let bytes = std::fs::read(file).map_err(|e| format!("{}: {e}", file.display()))?;
    let table = if file.extension().is_some_and(|e| e == "arrow") {
        kitchen_dataframe::ipc::from_arrow(&bytes)
    } else {
        kitchen_dataframe::parse_csv(&String::from_utf8_lossy(&bytes))
    };
    table.map_err(|e| e.to_string())
}

#[cfg(feature = "sql")]
fn sql(input: &Table, query: &str) -> Result<Table, String> {
    input.apply(&kitchen_dataframe::Step::Sql { query: query.to_string() }).map_err(|e| e.to_string())
}

#[cfg(not(feature = "sql"))]
fn sql(_: &Table, _: &str) -> Result<Table, String> {
    Err("SQL is not in this build".into())
}

impl Render for TableCode {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (running, language) = (self.running, self.language);
        let langs = TableLanguage::all().into_iter().map(|l| {
            Button::new(SharedString::from(format!("table-code-{}", l.extension())))
                .ghost()
                .xsmall()
                .label(l.title())
                .selected(language == l)
                .on_click(cx.listener(move |me, _, window, cx| me.set_language(l, window, cx)))
        });
        let bar = h_flex()
            .flex_none()
            .h(px(32.))
            .px(px(theme::SM))
            .gap(px(theme::XS))
            .items_center()
            .child(Icon::new(IconName::SquareTerminal).small())
            .child(div().text_xs().font_weight(FontWeight::SEMIBOLD).child("Code on the table"))
            .children(langs)
            .child(
                Button::new("table-code-run")
                    .primary()
                    .xsmall()
                    .icon(Icon::new(IconName::Play))
                    .label(if running { "Running…" } else { "Run" })
                    .tooltip("Run the step on the rows shown (Ctrl+Enter)")
                    .disabled(running)
                    .on_click(cx.listener(|me, _, _, cx| me.run(cx))),
            )
            .when(running, |d| {
                d.child(
                    Button::new("table-code-stop")
                        .xsmall()
                        .label("Stop")
                        .on_click(cx.listener(|me, _, _, _| me.stop())),
                )
            })
            .child(Button::new("table-code-example").ghost().xsmall().label("Example").on_click(cx.listener(
                |me, _, window, cx| {
                    let text = me.example_for(me.language);
                    me.editor.update(cx, |e, cx| e.set_text(text, window, cx));
                },
            )))
            .child(
                Button::new("table-code-export")
                    .ghost()
                    .xsmall()
                    .icon(Icon::new(IconName::Download))
                    .label("Export steps")
                    .disabled(self.steps.is_empty())
                    .on_click(cx.listener(|me, _, _, cx| me.export(cx))),
            )
            .child(div().flex_1().min_w_0())
            .child(div().min_w_0().truncate().text_xs().text_color(color::text_muted()).child(language.hint()));
        v_flex()
            .size_full()
            .min_h_0()
            .bg(color::chrome())
            .capture_key_down(cx.listener(|me, e: &KeyDownEvent, _, cx| {
                let k = &e.keystroke;
                if k.key == "enter" && (k.modifiers.control || k.modifiers.platform) {
                    me.run(cx);
                    cx.stop_propagation();
                }
            }))
            .child(bar)
            .when(language == TableLanguage::Python, |d| {
                d.children(crate::inline_lsp::missing_row("table-code-install-ty"))
            })
            .children(self.said.clone().map(|(failed, text)| {
                div()
                    .id("table-code-said")
                    .flex_none()
                    .max_h(px(96.))
                    .overflow_y_scroll()
                    .px(px(theme::SM))
                    .text_xs()
                    .font_family(fonts::MONO)
                    .text_color(if failed { color::danger() } else { color::text_muted() })
                    .child(text)
            }))
            .child(div().flex_1().min_h_0().px(px(theme::SM)).pb(px(theme::SM)).child(self.editor.clone()))
    }
}
