//! The Console on a table, the same in every app: a Python, Rust or SQL step runs on the table as
//! it was before the steps (`df`; `t` in SQL: never changed) and its answer (`result`; a query's
//! rows) is the table shown next ([`ConsoleEvent::Answer`]). Restart or Clear shows the table
//! before the steps again ([`ConsoleEvent::Reset`]). The steps
//! that answered are kept, opened again, and turned into one script ([`ConsoleEvent::Convert`]: the
//! app opens it in its Code view).
//!
//! Its examples are written for the table ([`examples`]): they name its columns, and their
//! answer's card offers a plot of it (opened on a click: [`ConsoleEvent::Plot`]).
//!
//! It runs on the project's one Console session (the Code view's too) with its own history
//! (plan 66 row 6, the user 2026-12-09). The app gives the rows ([`TableHost`]).

pub mod examples;
pub mod language;
mod rows;
mod vocabulary;

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{Disableable as _, Icon, Selectable as _, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, AppContext as _, Context, FontWeight, IntoElement, ParentElement as _, SharedString, Styled as _, Window, div,
    px,
};
use kitchen_dataframe::Table;
use kitchen_scripts::{CellOutput, Sent, Session, Variables};
use kitchen_ui::theme::{self, color};
use kitchen_ui::widgets::CodeLanguage;

pub use language::{PYTHON_PRELUDE, TableLanguage, export, wrapped};

use super::{ConsoleEvent, ConsoleHost, ConsoleView};
use crate::table_variables::TableVariables;

/// The rows shown, made into a table off the UI thread.
pub type Rows = Box<dyn FnOnce() -> Result<Table, String> + Send>;

/// The app's part of a table Console.
pub trait TableHost {
    /// The table the steps run on: the rows shown before any step answered (a step's answer,
    /// shown in its place, is not it: every step reads the same `df`). None: no table is shown.
    /// Called from the Console's own update.
    fn rows(&self, cx: &mut App) -> Option<Rows>;
    /// Where Convert to script writes the steps: a file named `name` (`table_steps.py`) in the
    /// app's Code view's scripts folder, so it opens there.
    fn script_path(&self, name: &str, cx: &App) -> PathBuf;
    /// The shown table's columns (name, holds numbers), for the examples; none: examples that
    /// name no column.
    fn columns(&self, _cx: &App) -> Vec<(String, bool)> {
        Vec::new()
    }
}

/// A step that answered.
#[derive(Clone, Debug)]
pub struct TableStep {
    pub language: TableLanguage,
    pub code: String,
    /// The rows of its answer.
    pub rows: usize,
}

/// What a Console on a table holds besides the Console's own.
pub(super) struct TableMode {
    host: Rc<dyn TableHost>,
    steps: Vec<TableStep>,
    /// Where the steps were written (`lucem's Analyze`), for the script.
    from: String,
    examples: Vec<(TableLanguage, String)>,
    /// The example put in the input and the plot of its answer, until it runs.
    pending_plot: Option<(String, kitchen_plot::catalog::PlotKind, kitchen_plot::table::Mapping)>,
    /// An example's answer whose card is not in the log yet (an SQL answer comes first): the
    /// step's code and the plot its card offers.
    pub(super) unplaced_plot: Option<(String, (kitchen_plot::catalog::PlotKind, kitchen_plot::table::Mapping))>,
    /// Its own files: the rows as columns.
    dir: PathBuf,
}

impl TableMode {
    /// The plot an example's answer offers, when it is `code`'s (its card is being added).
    pub(super) fn take_plot_for(
        &mut self,
        code: &str,
    ) -> Option<(kitchen_plot::catalog::PlotKind, kitchen_plot::table::Mapping)> {
        if self.unplaced_plot.as_ref().is_some_and(|(c, _)| c == code) {
            return self.unplaced_plot.take().map(|(_, p)| p);
        }
        None
    }

    /// The variables a step runs on: the rows shown, read when the cell first asks (off the UI
    /// thread). None shown: why.
    pub(super) fn variables(&self, cx: &mut App) -> Result<Box<dyn Variables>, String> {
        let rows = self.host.rows(cx).ok_or("No table is shown to run the step on")?;
        Ok(Box::new(rows::ShownRows::new(rows, self.dir.join("variables"))))
    }

    /// `language`'s example: the app's own, else one written for the table shown (with the plot
    /// of its answer).
    fn example_for(&self, language: TableLanguage, cx: &App) -> examples::Example {
        match self.examples.iter().rev().find(|(l, _)| *l == language) {
            Some((_, t)) => examples::Example { code: t.clone(), plot: None },
            None => examples::example(language, &self.host.columns(cx)),
        }
    }
}

/// The code run for a step typed in `language`: its answer comes back as `result`.
pub(super) fn wrap(language: CodeLanguage, code: &str) -> String {
    TableLanguage::of(language).map_or_else(|| code.to_string(), |l| wrapped(l, code))
}

/// A table Console's own host: it shows no tables of the app's (the rows are `df` / `t`).
struct RowsOnly;

impl ConsoleHost for RowsOnly {
    fn variables(&self, _: &App) -> Box<dyn Variables> {
        Box::new(TableVariables::new(Path::new(""), Vec::new()))
    }
    fn open(&self, _: &str, _: &mut App) {}
    fn sent(&self, _: Vec<Sent>, _: &mut App) {}
}

impl ConsoleView {
    /// A Console on the table the app shows, on the project's `session`, its own history; `from`
    /// names the place in the app (`lucem's Analyze`).
    pub fn for_table(
        host: Rc<dyn TableHost>,
        session: Session,
        from: impl Into<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let dir = session.dir().join("table");
        let mode = TableMode {
            host,
            steps: Vec::new(),
            from: from.into(),
            examples: Vec::new(),
            pending_plot: None,
            unplaced_plot: None,
            dir: dir.clone(),
        };
        let words = vocabulary::vocabulary(TableLanguage::Python);
        let mut me =
            Self::build(Rc::new(RowsOnly), session, Some(mode), words, PYTHON_PRELUDE, &dir, "table_steps", window, cx);
        // The plain example now; the one for the table shown once the app's update that made
        // this Console ends (the host reads the app's view for the columns)
        me.set_input(CodeLanguage::Python, TableLanguage::Python.example().to_string(), window, cx);
        cx.defer_in(window, |me, window, cx| me.show_example(TableLanguage::Python, window, cx));
        me
    }

    /// The app's own example for `language` (its column names), shown instead of kitchen's.
    pub fn example(
        mut self,
        language: TableLanguage,
        text: impl Into<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let Some(t) = self.table.as_mut() else { return self };
        t.examples.push((language, text.into()));
        if TableLanguage::of(self.input.language) == Some(language) {
            self.show_example(language, window, cx);
        }
        self
    }

    /// `language`'s example in the input; when it runs and answers, its plot is asked for.
    pub fn show_example(&mut self, language: TableLanguage, window: &mut Window, cx: &mut Context<Self>) {
        let Some(t) = self.table.as_mut() else { return };
        let e = t.example_for(language, cx);
        t.pending_plot = e.plot.map(|(kind, mapping)| (e.code.trim().to_string(), kind, mapping));
        self.set_input(language.code_language(), e.code, window, cx);
    }

    /// The steps that answered so far (none: not on a table).
    pub fn steps(&self) -> &[TableStep] {
        self.table.as_ref().map_or(&[], |t| &t.steps)
    }

    /// Step `i` back in the input, in its language.
    pub fn open_step(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(step) = self.steps().get(i).cloned() else { return };
        self.set_input(step.language.code_language(), step.code, window, cx);
    }

    /// Writes the steps as one script, in the first step's language: where it was written.
    pub fn export(&self, cx: &mut Context<Self>) -> Option<PathBuf> {
        let t = self.table.as_ref()?;
        let language = t.steps.first()?.language;
        let steps: Vec<(TableLanguage, String)> = t.steps.iter().map(|s| (s.language, s.code.clone())).collect();
        let path = t.host.script_path(&format!("table_steps.{}", language.extension()), cx);
        let written = path
            .parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .and_then(|()| std::fs::write(&path, export(&t.from, language, &steps)));
        match written {
            Ok(()) => {
                cx.emit(ConsoleEvent::Status(format!("Steps written to {}", path.display())));
                Some(path)
            }
            Err(e) => {
                cx.emit(ConsoleEvent::Status(format!("Could not write the steps: {e}")));
                None
            }
        }
    }

    /// The steps as a script, opened in the app's Code view.
    pub fn convert(&mut self, cx: &mut Context<Self>) {
        if let Some(path) = self.export(cx) {
            cx.emit(ConsoleEvent::Convert { path });
        }
    }

    /// A step ran: its answer (an SQL answer, else the table sent as `result`) becomes a step,
    /// read off the UI thread.
    pub(super) fn table_ran(
        &mut self,
        language: CodeLanguage,
        code: &str,
        output: &CellOutput,
        cx: &mut Context<Self>,
    ) {
        let Some(language) = TableLanguage::of(language) else { return };
        if !output.ok || output.error.is_some() {
            return;
        }
        let code = code.to_string();
        if let Some(a) = &output.answer {
            self.answered(language, code, a.table.clone(), cx);
            return;
        }
        let Some(result) = output.sent.iter().rev().find(|s| s.name == "result").map(|s| s.file.clone()) else {
            cx.emit(ConsoleEvent::Status("The step gave no table".into()));
            return;
        };
        let sent: Vec<PathBuf> = output.sent.iter().map(|s| s.file.clone()).collect();
        let read = cx.background_spawn(async move {
            let table = read_sent(&result);
            for f in sent {
                let _ = std::fs::remove_file(f);
            }
            table
        });
        cx.spawn(async move |this, cx| {
            let table = read.await;
            let _ = this.update(cx, |me, cx| match table {
                Ok(t) => me.answered(language, code, Arc::new(t), cx),
                Err(e) => cx.emit(ConsoleEvent::Status(format!("The step's answer was not read: {e}"))),
            });
        })
        .detach();
    }

    /// Restart or Clear on a table: the steps forgotten, the table before them shown again.
    pub(super) fn table_reset(&mut self, cx: &mut Context<Self>) {
        let Some(t) = self.table.as_mut() else { return };
        t.steps.clear();
        t.pending_plot = None;
        t.unplaced_plot = None;
        cx.emit(ConsoleEvent::Reset);
    }

    fn answered(&mut self, language: TableLanguage, code: String, table: Arc<Table>, cx: &mut Context<Self>) {
        let Some(t) = self.table.as_mut() else { return };
        let rows = table.height();
        // The example that ran: its plot of the answer
        let plot = t.pending_plot.take_if(|(text, _, _)| text == code.trim()).map(|(_, kind, mapping)| (kind, mapping));
        let trimmed = code.trim().to_string();
        t.steps.push(TableStep { language, code, rows });
        let step = t.steps.len();
        cx.emit(ConsoleEvent::Answer { step, table });
        // The plot is offered on the step's card, opened only when the person clicks it (the
        // user, 2026-12-09); its card is in the log already (Python, Rust) or comes next (SQL)
        if let Some(plot) = plot {
            match self.entries.iter_mut().rev().find(|e| e.code.trim() == trimmed) {
                Some(e) => e.plot = Some(plot),
                None => {
                    if let Some(t) = self.table.as_mut() {
                        t.unplaced_plot = Some((trimmed, plot));
                    }
                }
            }
        }
        cx.emit(ConsoleEvent::Status(format!("Step {step}: {rows} rows")));
        cx.notify();
    }

    /// The table's bar, above the Console's: the step languages, Example, Convert to script, and
    /// what a step is given.
    pub(super) fn table_bar(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let t = self.table.as_ref()?;
        let current = TableLanguage::of(self.input.language).unwrap_or(TableLanguage::Python);
        let langs = TableLanguage::all().into_iter().map(|l| {
            Button::new(SharedString::from(format!("table-code-{}", l.extension())))
                .ghost()
                .xsmall()
                .label(l.title())
                .selected(current == l)
                .on_click(cx.listener(move |me, _, window, cx| {
                    me.show_example(l, window, cx);
                }))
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
            .child(Button::new("table-code-example").ghost().xsmall().label("Example").on_click(cx.listener(
                move |me, _, window, cx| {
                    me.show_example(current, window, cx);
                },
            )))
            .child(
                Button::new("table-code-convert")
                    .ghost()
                    .xsmall()
                    .icon(Icon::new(IconName::SquareTerminal))
                    .label("Convert to script")
                    .tooltip("Write the steps as one script and open it in the Code view")
                    .disabled(t.steps.is_empty())
                    .on_click(cx.listener(|me, _, _, cx| me.convert(cx))),
            )
            .child(div().flex_1().min_w_0())
            .child(div().min_w_0().truncate().text_xs().text_color(color::text_muted()).child(current.hint()));
        Some(v_flex().flex_none().bg(color::chrome()).child(bar).when(current == TableLanguage::Python, |d| {
            d.children(crate::inline_lsp::missing_row("table-code-install-ty"))
        }))
    }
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
