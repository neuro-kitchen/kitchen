//! The pinned group's workspace parts: the script's Output (its last run) and Problems (the open
//! script's, a click goes to the line).

use super::*;

impl CodeWorkspace {
    /// The script's last run: the message, then its result, output and errors.
    pub(super) fn output_view(&self) -> impl IntoElement + use<> {
        let empty = if self.selected.is_some() {
            "Run the script to see its output here."
        } else if self.document.is_some() {
            "This document follows the app and is view only."
        } else {
            "Open a script to run it."
        };
        let mono = |l: &str, c: gpui_kit::Hsla| {
            div().text_xs().font_family(theme::fonts::MONO).text_color(c).child(l.to_string())
        };
        v_flex()
            .id("code-output")
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_y_scroll()
            .bg(color::canvas())
            .px(px(theme::MD))
            .py(px(theme::XS))
            .gap(px(2.))
            .children(self.message.clone().map(|(err, m)| {
                div().text_xs().text_color(if err { color::danger() } else { color::text_muted() }).child(m)
            }))
            .children(self.output.clone().map(|o| {
                v_flex()
                    .gap(px(2.))
                    .child(
                        div()
                            .text_xs()
                            .text_color(if o.ok { color::success() } else { color::danger() })
                            .child(if o.ok { "Finished" } else { "Failed" }),
                    )
                    .children(o.result.map(|r| mono(&format!("Result: {r}"), color::text())))
                    .children(o.stdout.lines().map(|l| mono(l, color::text_muted())).collect::<Vec<_>>())
                    .children(o.stderr.lines().map(|l| mono(l, color::danger())).collect::<Vec<_>>())
            }))
            .when(self.message.is_none() && self.output.is_none() && self.running.is_none(), |d| {
                d.child(div().text_xs().text_color(color::text_muted()).child(empty))
            })
    }

    /// The open script's problems (the editor's marks): one row each, a click goes to its line.
    pub(super) fn problems(&self, cx: &App) -> Vec<(usize, String)> {
        self.editor().map(|e| e.read(cx).error_list().to_vec()).unwrap_or_default()
    }

    /// Problems.
    pub(super) fn problems_view(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let problems = self.problems(cx);
        v_flex()
            .id("code-problems")
            .size_full()
            .overflow_y_scroll()
            .bg(color::canvas())
            .py(px(theme::XS))
            .when(problems.is_empty(), |d| {
                d.child(div().px(px(theme::MD)).text_xs().text_color(color::text_muted()).child("No problems."))
            })
            .children(problems.into_iter().enumerate().map(|(i, (line, text))| {
                h_flex()
                    .id(("code-problem", i))
                    .px(px(theme::MD))
                    .py(px(2.))
                    .gap(px(theme::SM))
                    .cursor_pointer()
                    .hover(|d| d.bg(color::hover()))
                    .on_click(cx.listener(move |w, _, window, cx| {
                        if let Some(e) = w.editor() {
                            e.update(cx, |e, cx| e.go_to_line(line, window, cx));
                        }
                    }))
                    .child(Icon::new(IconName::TriangleAlert).xsmall().text_color(color::danger()))
                    .child(
                        div()
                            .flex_none()
                            .text_xs()
                            .font_family(theme::fonts::MONO)
                            .text_color(color::text_muted())
                            .child(format!("{}", line + 1)),
                    )
                    .child(div().flex_1().min_w_0().truncate().text_xs().text_color(color::text()).child(text))
            }))
    }
}
