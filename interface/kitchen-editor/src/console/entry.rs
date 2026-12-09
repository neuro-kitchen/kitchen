//! One output of the Console: `[n]`, its language's chip, a title that goes back to what made it
//! (a cell, a script line, or the input), where it came from, then what it printed and its error.
//! A long one shows its first lines and "N more lines"; ▾ folds it. The header band has a line
//! under it; the newest card has a lighter accent outline.

use std::path::PathBuf;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Context, Div, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _, SharedString,
    StatefulInteractiveElement as _, Styled as _, div, px,
};
use kitchen_scripts::CellOutput;
use kitchen_ui::theme::{self, color, fonts};
use kitchen_ui::widgets::CodeLanguage;

use super::ConsoleView;

/// Lines of an output shown before "N more lines".
const SHOWN: usize = 12;
/// Lines of one output kept, and characters of a line: each line is drawn every frame.
const KEPT_LINES: usize = 300;
const LINE_CHARS: usize = 2000;

/// Where a run came from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Source {
    /// Typed in the Console's input.
    Typed,
    /// A cell of a cell document (`index` counts from 1).
    Cell {
        /// The document.
        file: PathBuf,
        /// The line of its `%%` mark.
        line: usize,
        /// Which cell.
        index: usize,
    },
    /// A line or a selection sent from a script (Shift+Enter).
    Line {
        /// The script.
        file: PathBuf,
        /// Its first line.
        line: usize,
    },
}

impl Source {
    /// How the output names it: `Console`, `amplitudes.py · cell 2`, `count.py:12`.
    pub fn label(&self) -> String {
        let name = |f: &PathBuf| f.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        match self {
            Source::Typed => "Console".into(),
            Source::Cell { file, index, .. } => format!("{} · cell {index}", name(file)),
            Source::Line { file, line } => format!("{}:{}", name(file), line + 1),
        }
    }
}

/// One output.
pub(super) struct Entry {
    pub(super) n: usize,
    pub(super) language: CodeLanguage,
    pub(super) code: String,
    pub(super) title: String,
    pub(super) source: Source,
    pub(super) ok: bool,
    pub(super) text: String,
    error: String,
    pub(super) folded: bool,
    pub(super) expanded: bool,
    /// A SQL result's first rows.
    pub(super) preview: Option<super::sql::Preview>,
    /// Its output and error as selectable text (made when it joins the log).
    pub(super) selectable: Option<gpui_kit::Entity<gpui_kit::component::text::TextViewState>>,
    /// The plot an example's answer offers (opened only when the person clicks it).
    pub(super) plot: Option<(kitchen_plot::catalog::PlotKind, kitchen_plot::table::Mapping)>,
}

impl Entry {
    pub(super) fn new(
        n: usize,
        language: CodeLanguage,
        code: &str,
        title: Option<String>,
        source: Source,
        out: &CellOutput,
    ) -> Self {
        let title = title.filter(|t| !t.is_empty()).unwrap_or_else(|| first_line(code));
        let error = out.error.as_deref().unwrap_or_default();
        Self {
            n,
            language,
            code: code.to_string(),
            title,
            source,
            ok: out.ok,
            text: kept(&out.text),
            error: kept(error),
            folded: false,
            expanded: false,
            preview: None,
            selectable: None,
            plot: None,
        }
    }

    /// Its code, output and error as one text, for the clipboard.
    pub(super) fn copied(&self) -> String {
        let mut out = self.code.trim_end().to_string();
        for part in [&self.text, &self.error] {
            if !part.trim().is_empty() {
                out.push_str("\n\n");
                out.push_str(part.trim_end());
            }
        }
        out.push('\n');
        out
    }

    /// Its output and error as markdown that shows them as they are: each in a fenced block
    /// (longer fences than any run of backticks inside).
    pub(super) fn as_markdown(&self) -> String {
        let fenced = |text: &str| {
            let longest = text.split(|c| c != '`').map(str::len).max().unwrap_or(0);
            let fence = "`".repeat(longest.max(2) + 1);
            format!("{fence}text\n{}\n{fence}\n", text.trim_end())
        };
        [&self.text, &self.error]
            .iter()
            .filter(|t| !t.trim().is_empty())
            .map(|t| fenced(t))
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// Whether the cell ended with an error.
    pub(super) fn failed(&self) -> bool {
        !self.ok || !self.error.is_empty()
    }
}

/// The first line that says something (not blank, not a comment).
fn first_line(code: &str) -> String {
    let said = |l: &&str| !l.trim().is_empty() && !["#", "--", "//"].iter().any(|c| l.trim_start().starts_with(c));
    code.lines().find(said).or_else(|| code.lines().next()).unwrap_or_default().trim().to_string()
}

/// The end of `text` kept: its last [`KEPT_LINES`] lines, long ones cut.
pub(super) fn kept(text: &str) -> String {
    let hidden = text.lines().count().saturating_sub(KEPT_LINES);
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

/// A language's short name and colour: `Py`, `SQL`, `Rs`.
pub fn language_label(language: CodeLanguage) -> (&'static str, gpui_kit::Hsla) {
    match language {
        CodeLanguage::Rust => ("Rs", theme::data(5)),
        CodeLanguage::Sql => ("SQL", theme::data(2)),
        _ => ("Py", theme::data(4)),
    }
}

/// A language's chip: `Py`, `SQL`, `Rs` on its colour (the editor's toolbar and marks use it too).
pub fn language_chip(language: CodeLanguage) -> Div {
    let (label, c) = language_label(language);
    div()
        .flex_none()
        .px(px(5.))
        .rounded(px(theme::RADIUS_SM))
        .bg(c)
        .text_color(gpui_kit::white())
        .text_size(px(10.))
        .font_weight(FontWeight::SEMIBOLD)
        .child(label)
}

impl ConsoleView {
    /// Output `i`, drawn.
    pub(super) fn entry_view(&self, i: usize, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let e = &self.entries[i];
        let hot = self.hot == Some(i);
        let newest = i + 1 == self.entries.len();
        let mono =
            |l: &str, c: gpui_kit::Hsla| div().text_xs().font_family(fonts::MONO).text_color(c).child(l.to_string());
        let lines: Vec<&str> = e.text.lines().chain(e.error.lines()).collect();
        let (n_text, more) = (e.text.lines().count(), lines.len().saturating_sub(SHOWN));
        let shown = if e.expanded { lines.len() } else { lines.len().min(SHOWN) };
        let head = h_flex()
            .gap(px(theme::SM))
            .px(px(theme::SM))
            .py(px(theme::XS))
            .items_center()
            .bg(color::panel())
            .child(
                div()
                    .flex_none()
                    .w(px(28.))
                    .text_xs()
                    .text_color(if e.ok { color::text_muted() } else { color::danger() })
                    .child(format!("[{}]", e.n)),
            )
            .child(language_chip(e.language))
            .child(
                div()
                    .id(SharedString::from(format!("console-title-{i}")))
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_xs()
                    .font_family(fonts::MONO)
                    .text_color(color::text())
                    .cursor_pointer()
                    .hover(|d| d.text_color(color::accent_mark()))
                    .on_click(cx.listener(move |me, _, window, cx| me.jump(i, window, cx)))
                    .child(e.title.clone()),
            )
            // Where it came from: a muted chip
            .child(
                div()
                    .flex_none()
                    .px(px(6.))
                    .rounded(px(theme::RADIUS_SM))
                    .bg(color::control())
                    .text_xs()
                    .text_color(color::text_muted())
                    .child(e.source.label()),
            )
            .child({
                let copied = e.copied();
                Button::new(SharedString::from(format!("console-copy-{i}")))
                    .ghost()
                    .xsmall()
                    .icon(Icon::new(IconName::Copy))
                    .tooltip("Copy the code and its output")
                    .on_click(move |_, _, cx| {
                        cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(copied.clone()))
                    })
            })
            .child(
                Button::new(SharedString::from(format!("console-fold-{i}")))
                    .ghost()
                    .xsmall()
                    .icon(Icon::new(if e.folded { IconName::ChevronRight } else { IconName::ChevronDown }))
                    .tooltip(if e.folded { "Show its output" } else { "Fold its output" })
                    .on_click(cx.listener(move |me, _, _, cx| {
                        me.entries[i].folded = !me.entries[i].folded;
                        cx.notify();
                    })),
            );
        let table = (!e.folded).then(|| e.preview.as_ref().map(|p| self.result_view(i, p, e.expanded, cx))).flatten();
        let open = !e.folded && (!lines.is_empty() || table.is_some());
        // The header band has a line under it while the output shows
        let head = head.when(open, |d| d.border_b_1().border_color(color::border()));
        // Every line shown: selectable text; else the first lines and "N more lines"
        let selectable = (shown == lines.len()).then(|| e.selectable.clone()).flatten();
        let body = open.then(|| {
            v_flex()
                .p(px(theme::SM))
                .bg(color::canvas())
                .when_some(selectable.clone(), |d, state| {
                    d.child(
                        div()
                            .w_full()
                            .min_w_0()
                            .text_xs()
                            .text_color(if e.ok { color::text() } else { color::danger() })
                            .child(gpui_kit::component::text::TextView::new(&state).selectable(true).w_full()),
                    )
                })
                .when(selectable.is_none(), |d| {
                    d.children(
                        lines[..shown]
                            .iter()
                            .enumerate()
                            .map(|(k, l)| mono(l, if k < n_text { color::text() } else { color::danger() })),
                    )
                })
                .children(table)
                // An example's answer offers its plot; it opens only on a click
                .when_some(e.plot.clone(), |d, (kind, mapping)| {
                    d.child(
                        h_flex().mt(px(theme::XS)).child(
                            Button::new(SharedString::from(format!("console-plot-{i}")))
                                .ghost()
                                .xsmall()
                                .icon(Icon::new(IconName::ChartColumn))
                                .label(format!("Open {}", kind.label()))
                                .tooltip("A plot of this answer, beside the table")
                                .on_click(cx.listener(move |_, _, _, cx| {
                                    cx.emit(super::ConsoleEvent::Plot { kind, mapping: mapping.clone() })
                                })),
                        ),
                    )
                })
                .when(more > 0 && !e.expanded, |d| {
                    d.child(
                        Button::new(SharedString::from(format!("console-more-{i}")))
                            .ghost()
                            .xsmall()
                            .label(format!("{more} more lines"))
                            .on_click(cx.listener(move |me, _, _, cx| {
                                me.entries[i].expanded = true;
                                cx.notify();
                            })),
                    )
                })
        });
        // flex_none: a card keeps its height and the log scrolls (they squashed onto each other)
        v_flex()
            .flex_none()
            .w_full()
            .min_w_0()
            .rounded(px(theme::RADIUS))
            .border_1()
            // The one at the caret's cell in the accent; the newest in a lighter one
            .border_color(if hot {
                color::accent_mark()
            } else if newest {
                color::accent_mark().opacity(0.4)
            } else {
                color::border()
            })
            .overflow_hidden()
            .child(head)
            .children(body)
            .when(e.folded, |d| d.opacity(0.85))
    }
}

impl ConsoleView {
    /// A SQL result: a small table, then "N more rows" and "Open in Table".
    fn result_view(
        &self,
        i: usize,
        p: &super::sql::Preview,
        expanded: bool,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        let shown = if expanded { p.rows.len() } else { p.rows.len().min(super::sql::SHOWN_ROWS) };
        let more = p.total - shown;
        let cell = |t: &str, head: bool| {
            div()
                .flex_1()
                .min_w(px(64.))
                .truncate()
                .text_right()
                .pr(px(theme::SM))
                .text_xs()
                .when(head, |d| d.font_weight(FontWeight::SEMIBOLD).text_color(color::text_muted()))
                .when(!head, |d| d.font_family(fonts::MONO).text_color(color::text()))
                .child(t.to_string())
        };
        let name = p.name.clone();
        // Columns as wide as they need: the grid scrolls sideways in the card when wider
        let grid = v_flex()
            .child(
                h_flex().border_b_1().border_color(color::border()).children(p.columns.iter().map(|c| cell(c, true))),
            )
            .children(p.rows[..shown].iter().map(|r| h_flex().children(r.iter().map(|v| cell(v, false)))));
        v_flex()
            .mt(px(theme::XS))
            .min_w_0()
            .child(div().id(SharedString::from(format!("console-grid-{i}"))).w_full().overflow_x_scroll().child(grid))
            .child(
                h_flex()
                    .mt(px(theme::XS))
                    .gap(px(theme::SM))
                    .when(more > 0 && p.rows.len() > shown, |d| {
                        d.child(
                            Button::new(SharedString::from(format!("console-rows-{i}")))
                                .ghost()
                                .xsmall()
                                .label(format!("{more} more rows"))
                                .on_click(cx.listener(move |me, _, _, cx| {
                                    me.entries[i].expanded = true;
                                    cx.notify();
                                })),
                        )
                    })
                    .child(
                        Button::new(SharedString::from(format!("console-open-{i}")))
                            .ghost()
                            .xsmall()
                            .icon(IconName::Table)
                            .label("Open in Table")
                            .on_click(cx.listener(move |me, _, _, cx| me.host.clone().open(&name, cx))),
                    ),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    /// A card copies its code, output and error; its text shows as fenced blocks, fences longer
    /// than any backticks inside.
    #[test]
    fn a_card_copies_its_code_and_output_and_fences_its_text() {
        let out = CellOutput { ok: false, text: "a ``` b\n".into(), error: Some("Boom".into()), ..Default::default() };
        let e = Entry::new(1, CodeLanguage::Python, "x = 1\n", None, Source::Typed, &out);
        assert_eq!(e.copied(), "x = 1\n\na ``` b\n\nBoom\n");
        let md = e.as_markdown();
        assert!(md.starts_with("````text\na ``` b\n````\n"), "{md}");
        assert!(md.contains("```text\nBoom\n```"), "{md}");
    }

    use super::*;

    #[test]
    fn a_long_output_keeps_its_end() {
        assert_eq!(kept("a\nb"), "a\nb\n");
        let many: String = (0..5000).map(|i| format!("{i}\n")).collect();
        let s = kept(&many);
        assert_eq!(s.lines().count(), KEPT_LINES + 1);
        assert!(s.starts_with("… 4700 earlier lines") && s.ends_with("4999\n"));
        assert!(kept(&"é".repeat(100_000)).chars().count() < LINE_CHARS + 30);
    }

    #[test]
    fn an_output_is_titled_by_its_first_line_that_says_something() {
        assert_eq!(first_line("-- loudest first\nSELECT unit\nFROM t"), "SELECT unit");
        assert_eq!(first_line("# only a comment"), "# only a comment");
        assert_eq!(Source::Cell { file: "/s/a.py".into(), line: 4, index: 2 }.label(), "a.py · cell 2");
        assert_eq!(Source::Line { file: "/s/c.py".into(), line: 11 }.label(), "c.py:12");
    }
}
