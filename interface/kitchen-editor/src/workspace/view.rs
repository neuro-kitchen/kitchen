//! The workspace on screen: the bar, the editor, the run panel and the change marks' controls.

use super::*;

impl Render for CodeWorkspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(text) = self.formatted.take()
            && let Some(editor) = self.editor()
        {
            self.shown_formatted = Some(text.clone());
            editor.update(cx, |e, cx| e.set_text(text, window, cx));
        }
        let running = self.running.is_some();
        let document = self.document_view(window, cx);
        let document_name = self.document().map(|(name, _)| SharedString::from(name.to_string()));
        // A document in front: no script's buttons
        let selected = self.selected().cloned().filter(|_| document.is_none());
        let what = selected.as_ref().map(|s| match (&s.meta.command, &s.meta.node) {
            (Some(c), Some((i, o))) => format!("Command \"{c}\" · node {} → {}", ports(i), ports(o)),
            (Some(c), None) => format!("Command \"{c}\""),
            (None, Some((i, o))) => format!("Node {} → {}", ports(i), ports(o)),
            (None, None) => "A plain script (add `kitchen: command = …` or `node = …` to its header)".into(),
        });
        let is_node = selected.as_ref().is_some_and(|s| s.meta.node.is_some());

        // The tab bar: the open script, then what the workspace does
        let tab = selected.as_ref().map(|s| {
            h_flex()
                .flex_none()
                .min_w_0()
                .max_w(px(260.))
                .px(px(theme::SM))
                .h(px(24.))
                .gap(px(6.))
                .items_center()
                .rounded(px(theme::RADIUS))
                .bg(color::control())
                .child(
                    Icon::new(if s.language == CodeLanguage::Rust { IconName::FileCode } else { IconName::FileText })
                        .xsmall()
                        .text_color(color::accent_mark()),
                )
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_xs()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(color::text())
                        .child(format!("{}{}", s.name(), if self.dirty { " •" } else { "" })),
                )
                .when(self.dirty, |d| {
                    d.child(
                        Button::new("code-save")
                            .ghost()
                            .xsmall()
                            .icon(IconName::Save)
                            .tooltip(with_key("Save", "save"))
                            .on_click(cx.listener(|w, _, _, cx| {
                                if let Err(e) = w.save(cx) {
                                    w.message = Some((true, e));
                                }
                            })),
                    )
                })
        });
        let tab_bar = h_flex()
            .flex_none()
            .h(px(34.))
            .px(px(theme::SM))
            .gap(px(theme::XS))
            .items_center()
            .border_b_1()
            .border_color(color::border())
            .bg(color::panel())
            .children(tab)
            .children(document_name.map(|name| {
                h_flex()
                    .flex_none()
                    .px(px(theme::SM))
                    .h(px(24.))
                    .gap(px(6.))
                    .items_center()
                    .rounded(px(theme::RADIUS))
                    .bg(color::control())
                    .child(Icon::new(IconName::Workflow).xsmall().text_color(color::accent_mark()))
                    .child(div().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(color::text()).child(name))
                    .child(div().text_xs().text_color(color::text_muted()).child("view only"))
            }))
            .child(div().flex_1().min_w_0())
            .when(selected.is_some(), |d| d.child(self.changes_controls(cx)))
            .when(selected.is_some(), |d| {
                d.child(
                    Button::new("code-add-to-pipeline")
                        .ghost()
                        .xsmall()
                        .icon(IconName::Workflow)
                        .tooltip(if is_node {
                            "Add this step to the open pipeline"
                        } else {
                            "Declare `node = …` in its header first"
                        })
                        .disabled(!is_node)
                        .on_click(cx.listener(|w, _, _, cx| {
                            if let Err(e) = w.add_to_pipeline(cx) {
                                w.message = Some((true, e));
                            }
                        })),
                )
                .child(
                    Button::new("code-run")
                        .xsmall()
                        .primary()
                        .icon(IconName::Play)
                        .label(if running { "Running…" } else { "Run" })
                        .tooltip(with_key("Run", "run"))
                        .disabled(running)
                        .on_click(cx.listener(|w, _, _, cx| {
                            if let Err(e) = w.run_selected(Value::Null, cx) {
                                w.message = Some((true, e));
                            }
                        })),
                )
                .when(self.store.is_files(), |row| {
                    row.child(
                        Button::new("code-open-external")
                            .ghost()
                            .xsmall()
                            .icon(IconName::ExternalLink)
                            .tooltip(with_key(&format!("Open in {}", self.external_editor().name), "open_external"))
                            .on_click(cx.listener(|w, _, _, cx| {
                                if let Err(e) = w.open_external(cx) {
                                    w.message = Some((true, e));
                                }
                            })),
                    )
                })
            })
            .child(
                Button::new("code-toggle-scripts")
                    .ghost()
                    .xsmall()
                    .icon(IconName::PanelRight)
                    .selected(self.sidebar_open)
                    .tooltip("Show or hide the scripts")
                    .on_click(cx.listener(|w, _, _, cx| {
                        w.sidebar_open = !w.sidebar_open;
                        cx.notify();
                    })),
            );

        let conflict = (self.conflict.is_some() && document.is_none()).then(|| {
            h_flex()
                .flex_none()
                .gap(px(theme::SM))
                .px(px(theme::MD))
                .py(px(theme::SM))
                .items_center()
                .bg(color::raised())
                .border_b_1()
                .border_color(color::warning())
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_sm()
                        .child("Changed in another editor while edited here. Which text do you keep?"),
                )
                .child(
                    Button::new("code-conflict-theirs")
                        .small()
                        .outline()
                        .label("Use the file's")
                        .on_click(cx.listener(|w, _, window, cx| w.resolve_conflict(true, window, cx))),
                )
                .child(
                    Button::new("code-conflict-mine")
                        .small()
                        .outline()
                        .label("Keep mine")
                        .on_click(cx.listener(|w, _, window, cx| w.resolve_conflict(false, window, cx))),
                )
        });

        // The dock under the editor: Output and the Console
        let empty = if selected.is_some() {
            "Run the script to see its output here."
        } else if document.is_some() {
            "This document follows the app and is view only."
        } else {
            "Select a script, or start one with + in the scripts list."
        };
        let dock = self.dock_view(what.clone(), empty, cx);

        let shown = document.clone().or_else(|| self.editor());
        // A server that is on but not installed: said once, with the way to install it
        let missing = (document.is_none() && !self.missing_servers.is_empty()).then(|| {
            let names = self.missing_servers.join(", ");
            h_flex()
                .flex_none()
                .gap(px(theme::SM))
                .px(px(theme::MD))
                .py(px(theme::XS))
                .border_b_1()
                .border_color(color::border())
                .text_xs()
                .text_color(color::warning())
                .child(format!("{names} not found: completions, hover and checks from it are off."))
                .child(
                    Button::new("code-install-servers")
                        .xsmall()
                        .outline()
                        .label("Install…")
                        .tooltip("Programs › Language servers")
                        .on_click(|_, window, cx| {
                            window.dispatch_action(
                                Box::new(kitchen_shell::RunCommand { id: "shell.programs".into() }),
                                cx,
                            )
                        }),
                )
        });
        let body = match &shown {
            Some(editor) => v_flex()
                .flex_1()
                .min_h_0()
                .w_full()
                .children(missing)
                .child(div().flex_1().min_h_0().w_full().child(editor.clone()))
                .into_any_element(),
            None => div()
                .flex_1()
                .min_h_0()
                .child(EmptyState::new(
                    IconName::SquareTerminal,
                    "No script",
                    format!(
                        "Scripts in {} become commands and pipeline nodes. Start one with + in the scripts list.",
                        self.dir.display()
                    ),
                ))
                .into_any_element(),
        };

        let sidebar = self.sidebar_open.then(|| self.files_pane(cx));
        let left = self.files_left;
        let (files_left, files_right) = if left { (sidebar, None) } else { (None, sidebar) };

        h_flex()
            .id("code-workspace")
            .key_context(keys::CONTEXT)
            .on_action(cx.listener(|w, _: &ToggleChanges, _, cx| w.toggle_changes(cx)))
            .on_action(cx.listener(|w, _: &SaveScript, _, cx| {
                if let Err(e) = w.save(cx) {
                    w.message = Some((true, e));
                }
            }))
            .on_action(cx.listener(|w, _: &OpenExternal, _, cx| {
                if let Err(e) = w.open_external(cx) {
                    w.message = Some((true, e));
                }
            }))
            .on_action(cx.listener(|w, _: &RunScript, _, cx| {
                if let Err(e) = w.run_selected(Value::Null, cx) {
                    w.message = Some((true, e));
                }
            }))
            .size_full()
            .p(px(theme::PANE_GAP))
            .gap(px(theme::PANE_GAP))
            .bg(color::chrome())
            .on_mouse_move(cx.listener(|w, e: &gpui_kit::MouseMoveEvent, _, cx| {
                w.drag_dock(e.position.y.as_f32(), e.pressed_button.is_some(), cx);
                if let Some((x0, w0)) = w.files_drag {
                    if e.pressed_button.is_none() {
                        w.files_drag = None;
                        return;
                    }
                    let dx = e.position.x.as_f32() - x0;
                    w.files_w = (if w.files_left { w0 + dx } else { w0 - dx }).clamp(180., 520.);
                    cx.notify();
                }
            }))
            .on_mouse_up(
                gpui_kit::MouseButton::Left,
                cx.listener(|w, _, _, _| {
                    w.files_drag = None;
                    w.dock.drag = None;
                }),
            )
            .children(files_left)
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .rounded(px(theme::RADIUS_LG))
                    .overflow_hidden()
                    .bg(color::canvas())
                    .child(tab_bar)
                    .children(conflict)
                    .child(body)
                    .child(dock),
            )
            .children(files_right)
    }
}

impl CodeWorkspace {
    /// The change marks' toggle, and while on, what they compare against with the count.
    fn changes_controls(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let on = self.show_changes;
        let has_commit = self.tracking.as_ref().is_some_and(|t| t.has_commit());
        h_flex()
            .gap(px(theme::XS))
            .items_center()
            .child(
                Button::new("code-changes")
                    .small()
                    .ghost()
                    .icon(IconName::GitCompare)
                    .label(self.changes_text.clone().unwrap_or_else(|| "Changes".into()))
                    .selected(on)
                    .tooltip(with_key("Mark changed lines, git style", "toggle_changes"))
                    .on_click(cx.listener(|w, _, _, cx| w.toggle_changes(cx))),
            )
            .when(on, |row| {
                row.children(ChangeBase::ALL.into_iter().map(|base| {
                    let unavailable = base == ChangeBase::Commit && !has_commit;
                    Button::new(SharedString::from(format!("code-changes-{base:?}")))
                        .xsmall()
                        .ghost()
                        .label(base.title())
                        .selected(self.change_base == base)
                        .disabled(unavailable)
                        .tooltip(if unavailable { "Not in a git repository with a commit" } else { base.title() })
                        .on_click(cx.listener(move |w, _, _, cx| {
                            if let Err(e) = w.set_change_base(base, cx) {
                                w.message = Some((true, e));
                            }
                        }))
                }))
            })
    }
}

fn ports(p: &[Port]) -> String {
    if p.is_empty() {
        "nothing".into()
    } else {
        p.iter().map(|p| format!("{}:{}", p.name, p.ty)).collect::<Vec<_>>().join(", ")
    }
}
