//! What the Code workspace adds to the frame (after Zed): View menu commands (its docks, its
//! tool tabs, the code zoom, each with its key) and status bar items (panel toggles and Problems
//! at the left; the run's message, the caret's place and the language at the right). The app
//! hands them to its `WorkspaceSpec` ([`CodeWorkspace::view_menu`], [`CodeWorkspace::status_items`]).

use kitchen_shell::command::MenuItem;
use kitchen_shell::frame::StatusItems;
use kitchen_ui::widgets::{code_zoom, set_code_zoom};

use super::layout::Part;
use super::*;

/// The View commands' ids, in the menu's order (`None`: a separator).
const VIEW: [Option<&str>; 13] = [
    Some("code.zoom_in"),
    Some("code.zoom_out"),
    Some("code.zoom_reset"),
    None,
    Some("code.toggle_scripts"),
    Some("code.toggle_bottom"),
    Some("code.toggle_docks"),
    None,
    Some("code.show_console"),
    Some("code.show_output"),
    Some("code.show_problems"),
    Some("code.show_variables"),
    None,
];

impl CodeWorkspace {
    /// The workspace's View menu items (its commands, [`CodeWorkspace::register_view`]).
    pub fn view_menu() -> Vec<MenuItem> {
        let mut items: Vec<MenuItem> =
            VIEW.iter().map(|id| id.map_or(MenuItem::Separator, |id| MenuItem::command(id))).collect();
        items.pop();
        items
    }

    /// Registers the View commands in `registry`, acting on `me`.
    pub fn register_view(registry: &Registry, me: WeakEntity<Self>) {
        let zoom = |id: &'static str, title: &'static str, key: &'static str, to: fn(f32) -> f32| {
            CommandSpec::new(id, title, IconName::ZoomIn, move |window, _| {
                set_code_zoom(to(code_zoom()));
                window.refresh();
            })
            .group("View")
            .key(key)
            .hint("The code's font size, in every editor")
        };
        registry.add(zoom("code.zoom_in", "Zoom In", "secondary-=", |z| z + 0.1));
        registry.add(zoom("code.zoom_out", "Zoom Out", "secondary--", |z| z - 0.1));
        registry.add(zoom("code.zoom_reset", "Reset Zoom", "secondary-0", |_| 1.0));
        let on = |me: &WeakEntity<Self>, f: fn(&mut Self, &mut Window, &mut Context<Self>)| {
            let me = me.clone();
            move |window: &mut Window, cx: &mut App| {
                let _ = me.update(cx, |w, cx| f(w, window, cx));
            }
        };
        let toggles: [(&str, &str, &str, IconName, fn(&mut Self, &mut Window, &mut Context<Self>)); 3] = [
            ("code.toggle_scripts", "Toggle Scripts", "secondary-b", IconName::PanelLeft, |w, _, cx| {
                w.toggle_scripts(cx)
            }),
            ("code.toggle_bottom", "Toggle Bottom Dock", "secondary-j", IconName::PanelBottom, |w, window, cx| {
                w.toggle_bottom(window, cx)
            }),
            ("code.toggle_docks", "Toggle All Docks", "secondary-alt-y", IconName::PanelsTopLeft, |w, window, cx| {
                w.toggle_all(window, cx)
            }),
        ];
        for (id, title, key, icon, f) in toggles {
            registry.add(CommandSpec::new(id, title, icon, on(&me, f)).group("View").key(key));
        }
        let parts: [(&str, Part, Option<&str>); 4] = [
            ("code.show_console", Part::Console, Some("ctrl-`")),
            ("code.show_output", Part::Output, None),
            ("code.show_problems", Part::Problems, Some("secondary-shift-m")),
            ("code.show_variables", Part::Variables, None),
        ];
        for (id, part, key) in parts {
            let me = me.clone();
            let mut c = CommandSpec::new(id, part.name(), part.icon(), move |window, cx| {
                let _ = me.update(cx, |w, cx| w.show_part(part, window, cx));
            })
            .group("View")
            .hint(format!("Shows the {} tab", part.name()));
            if let Some(key) = key {
                c = c.key(key);
            }
            registry.add(c);
        }
    }

    /// The status bar items: Scripts, the bottom dock and the tool tabs at the left (Problems with
    /// its count), the last message, `Ln:Col` and the language at the right.
    pub fn status_items(me: WeakEntity<Self>) -> StatusItems {
        Rc::new(move |_, cx| {
            let Some(ws) = me.upgrade() else { return div().into_any_element() };
            let w = ws.read(cx);
            let toggle = |id: &'static str, icon: IconName, tip: &'static str, on: bool| {
                Button::new(id).ghost().xsmall().icon(Icon::new(icon)).tooltip(tip).selected(on)
            };
            let me1 = me.clone();
            let scripts = toggle("code-status-scripts", IconName::PanelLeft, "Scripts (Ctrl+B)", w.scripts_open())
                .on_click(move |_, _, cx| {
                    let _ = me1.update(cx, |w, cx| w.toggle_scripts(cx));
                });
            let me2 = me.clone();
            let bottom = toggle("code-status-bottom", IconName::PanelBottom, "Bottom dock (Ctrl+J)", w.bottom_open(cx))
                .on_click(move |_, window, cx| {
                    let _ = me2.update(cx, |w, cx| w.toggle_bottom(window, cx));
                });
            let problems = w.problems(cx).len();
            let part = |part: Part, label: Option<String>| {
                let me = me.clone();
                let id = SharedString::from(format!("code-status-{}", part.name().to_lowercase()));
                let b = Button::new(id).ghost().xsmall().icon(Icon::new(part.icon())).tooltip(part.name());
                (match label {
                    Some(l) => b.label(l),
                    None => b,
                })
                .on_click(move |_, window, cx| {
                    let _ = me.update(cx, |w, cx| w.show_part(part, window, cx));
                })
            };
            let caret = w.editor().map(|e| {
                let (line, col) = e.read(cx).cursor_point(cx);
                format!("{}:{}", line + 1, col + 1)
            });
            let language = w.selected().map(|s| match s.language {
                CodeLanguage::Python => "Python",
                CodeLanguage::Rust => "Rust",
                CodeLanguage::Sql => "SQL",
                _ => "Plain text",
            });
            let message = w.message.clone();
            let running = w.running.is_some();
            h_flex()
                .size_full()
                .gap(px(theme::XS))
                .items_center()
                .child(scripts)
                .child(bottom)
                .child(div().w(px(1.)).h(px(12.)).mx(px(theme::XS)).bg(color::border()))
                .child(part(Part::Problems, (problems > 0).then(|| problems.to_string())))
                .child(part(Part::Output, None))
                .child(part(Part::Console, None))
                .child(part(Part::Variables, None))
                .child(div().flex_1())
                .when(running, |d| d.child(div().text_color(color::accent_mark()).child("Running…")))
                .children(message.map(|(err, m)| {
                    div()
                        .max_w(px(360.))
                        .truncate()
                        .text_color(if err { color::danger() } else { color::text_muted() })
                        .child(m)
                }))
                .children(caret.map(|c| div().px(px(theme::XS)).text_color(color::text_muted()).child(c)))
                .children(language.map(|l| div().px(px(theme::XS)).text_color(color::text_muted()).child(l)))
                .into_any_element()
        })
    }
}
