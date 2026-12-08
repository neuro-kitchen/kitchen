//! The dock under the editor: the script's Output and the Console, one shown at a time. Closed,
//! only its header shows and the editor has the space; its top edge drags it taller.

use super::*;

/// What the dock shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum DockTab {
    Output,
    Console,
}

/// The dock's state.
pub(super) struct Dock {
    pub(super) open: bool,
    pub(super) tab: DockTab,
    /// Its height while open.
    pub(super) h: f32,
    /// A drag of its top edge: where it began, and the height then.
    pub(super) drag: Option<(f32, f32)>,
}

impl Default for Dock {
    fn default() -> Self {
        Self { open: false, tab: DockTab::Output, h: 240., drag: None }
    }
}

impl CodeWorkspace {
    /// Opens the dock on `tab`.
    pub(super) fn show_dock(&mut self, tab: DockTab) {
        self.dock.open = true;
        self.dock.tab = tab;
    }

    /// A click on a tab: shows it, or closes the dock when it already shows.
    fn click_dock_tab(&mut self, tab: DockTab, cx: &mut Context<Self>) {
        if self.dock.open && self.dock.tab == tab {
            self.dock.open = false;
        } else {
            self.show_dock(tab);
        }
        cx.notify();
    }

    /// The dock's height follows a drag of its top edge.
    pub(super) fn drag_dock(&mut self, y: f32, pressed: bool, cx: &mut Context<Self>) {
        let Some((y0, h0)) = self.dock.drag else { return };
        if !pressed {
            self.dock.drag = None;
            return;
        }
        self.dock.h = (h0 - (y - y0)).clamp(120., 900.);
        cx.notify();
    }

    /// The dock: its header (Output, Console, what the script is), and the tab shown.
    pub(super) fn dock_view(
        &self,
        what: Option<String>,
        empty: &'static str,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let (open, tab) = (self.dock.open, self.dock.tab);
        let tab_button = |id: &'static str, label: &'static str, t: DockTab, cx: &mut Context<Self>| {
            Button::new(id)
                .ghost()
                .xsmall()
                .label(label)
                .selected(open && tab == t)
                .on_click(cx.listener(move |w, _, _, cx| w.click_dock_tab(t, cx)))
        };
        let running = self.running.is_some();
        let header = h_flex()
            .flex_none()
            .h(px(28.))
            .px(px(theme::SM))
            .gap(px(theme::XS))
            .items_center()
            .border_t_1()
            .border_color(color::border())
            .bg(color::panel())
            .child(tab_button("code-dock-output", "Output", DockTab::Output, cx))
            .children(self.repl.is_some().then(|| tab_button("code-dock-console", "Console", DockTab::Console, cx)))
            .when(running, |d| d.child(div().text_xs().text_color(color::warning()).child("Running…")))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_xs()
                    .text_color(color::accent_mark())
                    .child(if tab == DockTab::Output { what.unwrap_or_default() } else { String::new() }),
            )
            .child(
                Button::new("code-dock-toggle")
                    .ghost()
                    .xsmall()
                    .icon(if open { IconName::ChevronDown } else { IconName::ChevronUp })
                    .tooltip(if open { "Close the dock: the editor gets the space" } else { "Open the dock" })
                    .on_click(cx.listener(|w, _, _, cx| {
                        w.dock.open = !w.dock.open;
                        cx.notify();
                    })),
            );
        let body = open.then(|| match (tab, &self.repl) {
            (DockTab::Console, Some(console)) => {
                div().flex_1().min_h_0().w_full().child(console.clone()).into_any_element()
            }
            _ => self.output_view(empty).into_any_element(),
        });
        let edge = div().absolute().top(px(-3.)).left_0().right_0().h(px(6.)).cursor_row_resize().on_mouse_down(
            gpui_kit::MouseButton::Left,
            cx.listener(|w, e: &gpui_kit::MouseDownEvent, _, cx| {
                w.dock.drag = Some((e.position.y.as_f32(), w.dock.h));
                cx.stop_propagation();
            }),
        );
        v_flex()
            .relative()
            .flex_none()
            .w_full()
            .when(open, |d| d.h(px(self.dock.h)))
            .child(header)
            .children(body)
            .when(open, |d| d.child(edge))
    }

    /// The script's last run: the message, then its result, output and errors.
    fn output_view(&self, empty: &'static str) -> impl IntoElement + use<> {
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
}
