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
        }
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
        let body = open.then(|| {
            v_flex()
                .p(px(theme::SM))
                .bg(color::canvas())
                .children(
                    lines[..shown]
                        .iter()
                        .enumerate()
                        .map(|(k, l)| mono(l, if k < n_text { color::text() } else { color::danger() })),
                )
                .children(table)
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
        v_flex()
            .mt(px(theme::XS))
            .child(
                h_flex().border_b_1().border_color(color::border()).children(p.columns.iter().map(|c| cell(c, true))),
            )
            .children(p.rows[..shown].iter().map(|r| h_flex().children(r.iter().map(|v| cell(v, false)))))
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
