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
const VIEW: [Option<&str>; 21] = [
    Some("code.zoom_in"),
    Some("code.zoom_out"),
    Some("code.zoom_reset"),
    None,
    Some("code.toggle_scripts"),
    Some("code.toggle_bottom"),
    Some("code.toggle_docks"),
    None,
    Some("code.split_right"),
    Some("code.split_down"),
    None,
    Some("code.show_console"),
    Some("code.show_output"),
    Some("code.show_problems"),
    Some("code.show_variables"),
    None,
    Some("code.go_to_line"),
    Some("code.go_to_symbol"),
    Some("code.next_problem"),
    Some("code.toggle_wrap"),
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
            // In the editor only (keys.rs): globally Ctrl+= / Ctrl+- are an app's (lucem's brush)
            .hint(with_key("The code's font size, in every editor", key))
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
        // The editor's commands: their keys are bound in the editor (keys.rs), so they act on the
        // code only while it has the focus; here they are for the palette and the menus
        type Run = fn(&mut CodeWorkspace, &mut Window, &mut Context<CodeWorkspace>);
        let edits: [(&str, &str, &str, &str, IconName, Run); 13] = [
            ("code.go_to_line", "Go to Line…", "Go", "go_to_line", IconName::ArrowRight, |w, window, cx| {
                w.open_goto(super::goto::GoKind::Line, "", window, cx)
            }),
            ("code.go_to_symbol", "Go to Symbol…", "Go", "go_to_symbol", IconName::Search, |w, window, cx| {
                w.open_goto(super::goto::GoKind::Symbol, "", window, cx)
            }),
            ("code.references", "Find References", "Go", "references", IconName::Search, |w, window, cx| {
                w.find_references(window, cx)
            }),
            ("code.rename", "Rename Symbol…", "Edit", "rename", IconName::Replace, |w, window, cx| {
                w.start_rename(window, cx)
            }),
            ("code.next_problem", "Next Problem", "Go", "next_problem", IconName::TriangleAlert, |w, window, cx| {
                w.next_problem(false, window, cx)
            }),
            (
                "code.previous_problem",
                "Previous Problem",
                "Go",
                "previous_problem",
                IconName::TriangleAlert,
                |w, window, cx| w.next_problem(true, window, cx),
            ),
            ("code.toggle_comment", "Toggle Comment", "Edit", "toggle_comment", IconName::Hash, |w, window, cx| {
                w.toggle_comment(window, cx)
            }),
            ("code.format", "Format Script", "Edit", "format", IconName::FileText, |w, window, cx| {
                w.format_script(window, cx)
            }),
            ("code.move_lines_up", "Move Lines Up", "Edit", "move_lines_up", IconName::ArrowUp, |w, window, cx| {
                w.move_lines(true, window, cx)
            }),
            (
                "code.move_lines_down",
                "Move Lines Down",
                "Edit",
                "move_lines_down",
                IconName::ArrowDown,
                |w, window, cx| w.move_lines(false, window, cx),
            ),
            ("code.duplicate_lines", "Duplicate Lines", "Edit", "duplicate_lines", IconName::Copy, |w, window, cx| {
                w.duplicate_lines(window, cx)
            }),
            (
                "code.select_next_match",
                "Select Next Match",
                "Edit",
                "select_next_match",
                IconName::TextCursor,
                |w, _, cx| w.select_next_match(cx),
            ),
            ("code.toggle_wrap", "Word Wrap", "View", "toggle_wrap", IconName::FileText, |w, window, cx| {
                w.toggle_wrap(window, cx)
            }),
        ];
        // No default keys: Ctrl+\\ is the shell's panels (kitchen-shell), and dragging a file to the
        // right of the editor splits too
        let splits: [(&str, &str, IconName, Run); 2] = [
            ("code.split_right", "Split Right", IconName::PanelRight, |w, window, cx| {
                w.split_tab(gpui_kit::base::Placement::Right, window, cx)
            }),
            ("code.split_down", "Split Down", IconName::PanelBottom, |w, window, cx| {
                w.split_tab(gpui_kit::base::Placement::Bottom, window, cx)
            }),
        ];
        for (id, title, icon, f) in splits {
            registry.add(
                CommandSpec::new(id, title, icon, on(&me, f))
                    .group("View")
                    .hint("The open script beside the others (or drag a file to the editor's right half)"),
            );
        }
        for (id, title, group, key, icon, f) in edits {
            registry.add(CommandSpec::new(id, title, icon, on(&me, f)).group(group).hint(with_key(title, key)));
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
                let _ = me.update(cx, |w, cx| w.toggle_part(part, window, cx));
            })
            .group("View")
            .hint(format!("Shows the {} tab, or hides its dock when it shows", part.name()));
            if let Some(key) = key {
                c = c.key(key);
            }
            registry.add(c);
        }
    }

    /// The status bar items: Scripts, the bottom dock and the tool tabs at the left (Problems with
    /// its count), the last message, `Ln:Col` and the language at the right.
    pub fn status_items(code: &Entity<Self>, cx: &mut App) -> StatusItems {
        let view = cx.new(|cx| CodeStatus { me: code.downgrade(), _follow: cx.observe(code, |_, _, cx| cx.notify()) });
        Rc::new(move |_, _| view.clone().into_any_element())
    }

    /// `spec` (the app's Code workspace) with the workspace's View menu items and status bar
    /// items, its commands registered in `registry`: one call for every app.
    pub fn in_frame(
        spec: kitchen_shell::frame::WorkspaceSpec,
        code: &Entity<Self>,
        registry: &Registry,
        cx: &mut App,
    ) -> kitchen_shell::frame::WorkspaceSpec {
        Self::register_view(registry, code.downgrade());
        spec.view_menu(Self::view_menu()).status(Self::status_items(code, cx))
    }

    /// The status bar row, drawn by [`CodeStatus`].
    fn status_row(me: &WeakEntity<Self>, cx: &mut App) -> AnyElement {
        {
            let me = me.clone();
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
            let problems: usize = w.all_problems(cx).iter().map(|g| g.2.len()).sum();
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
                format!("Ln {}, Col {}", line + 1, col + 1)
            });
            let language = w.selected().map(|s| match s.language {
                CodeLanguage::Python => "Python",
                CodeLanguage::Rust => "Rust",
                CodeLanguage::Sql => "SQL",
                _ => "Plain text",
            });
            let message = w.message.clone();
            let running = w.running.is_some();
            // The language servers on this script: ● green when running, a hollow one when missing
            let servers: Vec<(String, bool)> = w
                .attached
                .iter()
                .map(|c| (c.name().to_string(), true))
                .chain(w.missing_servers.iter().map(|n| (n.to_string(), false)))
                .collect();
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
                .children(servers.into_iter().map(|(name, on)| {
                    h_flex()
                        .id(SharedString::from(format!("code-status-server-{name}")))
                        .px(px(theme::XS))
                        .gap(px(4.))
                        .items_center()
                        .text_color(color::text_muted())
                        .child(
                            div()
                                .size(px(8.))
                                .rounded_full()
                                .when(on, |d| d.bg(color::success()))
                                .when(!on, |d| d.border_1().border_color(color::warning())),
                        )
                        .child(name.clone())
                        .tooltip(move |window, cx| {
                            let tip = if on {
                                format!("{name}: running on this script")
                            } else {
                                format!("{name}: not installed (Programs › Language servers)")
                            };
                            gpui_kit::component::tooltip::Tooltip::new(tip).build(window, cx)
                        })
                }))
                .into_any_element()
        }
    }
}

/// The workspace's status bar items as a view: it redraws when the workspace changes (its caret,
/// its problems), so the app has nothing to observe.
struct CodeStatus {
    me: WeakEntity<CodeWorkspace>,
    _follow: Subscription,
}

impl Render for CodeStatus {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        CodeWorkspace::status_row(&self.me, cx)
    }
}
