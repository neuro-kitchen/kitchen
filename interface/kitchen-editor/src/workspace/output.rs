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
            // A run's messages show in the status bar (view_items), not here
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
            .when(self.output.is_none() && self.running.is_none(), |d| {
                d.child(div().text_xs().text_color(color::text_muted()).child(empty))
            })
    }

    /// The open script's problems (the editor's marks): one row each, a click goes to its line.
    pub(super) fn problems(&self, cx: &App) -> Vec<(usize, String)> {
        self.editor().map(|e| e.read(cx).error_list().to_vec()).unwrap_or_default()
    }

    /// Every script's problems, grouped by file (VS Code's Problems): the open script and the
    /// kept tabs from their editors, the other scripts from their headers. The open one first.
    pub(super) fn all_problems(&self, cx: &App) -> Vec<(PathBuf, String, Vec<(usize, String)>)> {
        let open = self.selected().map(|s| s.path.clone());
        let mut out: Vec<(PathBuf, String, Vec<(usize, String)>)> = self
            .scripts
            .iter()
            .map(|s| {
                let found = if open.as_ref() == Some(&s.path) {
                    self.problems(cx)
                } else if let Some(v) = self.tab_view(&s.path) {
                    v.read(cx).error_list().to_vec()
                } else {
                    s.meta.problems.clone()
                };
                (s.path.clone(), s.name().to_string(), found)
            })
            .filter(|(_, _, p)| !p.is_empty())
            .collect();
        out.sort_by_key(|(p, _, _)| Some(p) != open.as_ref());
        out
    }

    /// Opens `path` at `line` (1-based): a click on a problem.
    pub fn open_problem(&mut self, path: &Path, line: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.select_path(path, window, cx);
        if let Some(e) = self.editor() {
            e.update(cx, |e, cx| e.go_to_line(line, window, cx));
        }
    }

    /// How many problems each script has (its name), the open one first.
    pub fn problem_counts(&self, cx: &App) -> Vec<(String, usize)> {
        self.all_problems(cx).into_iter().map(|(_, name, p)| (name, p.len())).collect()
    }

    /// Problems, grouped by file: a click opens the file at the line.
    pub(super) fn problems_view(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let groups = self.all_problems(cx);
        let total: usize = groups.iter().map(|g| g.2.len()).sum();
        let mut rows: Vec<AnyElement> = Vec::new();
        for (g, (path, name, problems)) in groups.into_iter().enumerate() {
            let rel = path.strip_prefix(&self.dir).unwrap_or(&path).parent().map(|p| p.display().to_string());
            rows.push(
                h_flex()
                    .px(px(theme::SM))
                    .h(px(24.))
                    .gap(px(theme::SM))
                    .items_center()
                    .child(Icon::new(IconName::File).xsmall().text_color(color::text_muted()))
                    .child(div().text_xs().font_weight(gpui_kit::FontWeight::SEMIBOLD).child(name))
                    .children(
                        rel.filter(|r| !r.is_empty())
                            .map(|r| div().min_w_0().truncate().text_xs().text_color(color::text_muted()).child(r)),
                    )
                    .child(
                        div()
                            .px(px(6.))
                            .rounded(px(theme::RADIUS_SM))
                            .bg(color::control())
                            .text_xs()
                            .text_color(color::text_muted())
                            .child(problems.len().to_string()),
                    )
                    .into_any_element(),
            );
            for (i, (line, text)) in problems.into_iter().enumerate() {
                let path = path.clone();
                rows.push(
                    h_flex()
                        .id(SharedString::from(format!("code-problem-{g}-{i}")))
                        .pl(px(theme::XL))
                        .pr(px(theme::MD))
                        .h(px(24.))
                        .gap(px(theme::SM))
                        .items_center()
                        .cursor_pointer()
                        .hover(|d| d.bg(color::hover()))
                        .on_click(cx.listener(move |w, _, window, cx| w.open_problem(&path, line, window, cx)))
                        .child(Icon::new(IconName::TriangleAlert).xsmall().text_color(color::danger()))
                        .child(div().flex_1().min_w_0().truncate().text_xs().text_color(color::text()).child(text))
                        .child(
                            div()
                                .flex_none()
                                .text_xs()
                                .font_family(theme::fonts::MONO)
                                .text_color(color::text_muted())
                                .child(format!("Ln {line}")),
                        )
                        .into_any_element(),
                );
            }
        }
        v_flex()
            .id("code-problems")
            .size_full()
            .overflow_y_scroll()
            .bg(color::canvas())
            .py(px(theme::XS))
            .when(total == 0, |d| {
                d.child(div().px(px(theme::MD)).text_xs().text_color(color::text_muted()).child("No problems."))
            })
            .children(rows)
    }
}
