//! The editor part: the bar, the editor or a document, and the change marks' controls.

use super::*;

impl CodeWorkspace {
    /// The editor part (the dock's centre): the tab bar, banners and the editor or a document.
    pub(super) fn editor_part(&mut self, window: &mut Window, cx: &mut Context<Self>) -> gpui_kit::AnyElement {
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
            (None, None) if !self.cells.is_empty() => String::new(),
            (None, None) => "A plain script (add `kitchen: command = …` or `node = …` to its header)".into(),
        });
        // A cell document says so first
        let what = what.map(|w| match (self.cells.len(), w.is_empty()) {
            (0, _) => w,
            (n, true) => format!("Cell document · {n}"),
            (n, false) => format!("Cell document · {n} · {w}"),
        });
        let cells = !self.cells.is_empty();
        let is_node = selected.as_ref().is_some_and(|s| s.meta.node.is_some());

        // The bar: what the script is, then what the workspace does (the dock tab names it)
        let dirty = selected.is_some() && self.dirty;
        let tab_bar = h_flex()
            .flex_none()
            .h(px(40.))
            .px(px(theme::SM))
            .gap(px(theme::XS))
            .items_center()
            .border_b_1()
            .border_color(color::border())
            .bg(color::panel())
            .children(what.map(|w| {
                div()
                    .min_w_0()
                    .px(px(theme::SM))
                    .py(px(2.))
                    .rounded(px(theme::RADIUS_SM))
                    .bg(color::control())
                    .truncate()
                    .text_xs()
                    .text_color(color::text_muted())
                    .child(w)
            }))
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
            .when(dirty, |d| {
                d.child(
                    Button::new("code-save")
                        .ghost()
                        .small()
                        .icon(IconName::Save)
                        .label("Save")
                        .tooltip(with_key("Save", "save"))
                        .on_click(cx.listener(|w, _, _, cx| {
                            if let Err(e) = w.save(cx) {
                                w.message = Some((true, e));
                            }
                        })),
                )
            })
            .when(selected.is_some(), |d| {
                d.child(
                    Button::new("code-add-to-pipeline")
                        .ghost()
                        .small()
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
                .when(cells, |d| {
                    d.child(
                        Button::new("code-run-all")
                            .small()
                            .ghost()
                            .label("Run all")
                            .tooltip("Run every cell in order, in the Console")
                            .on_click(cx.listener(|w, _, _, cx| {
                                if let Err(e) = w.run_all_cells(cx) {
                                    w.message = Some((true, e));
                                }
                            })),
                    )
                    .child(
                        Button::new("code-run-cell")
                            .small()
                            .primary()
                            .icon(IconName::Play)
                            .label("Run cell")
                            .tooltip(with_key("Run the cell at the caret (Shift+Enter: and move on)", "run"))
                            .on_click(cx.listener(|w, _, _, cx| {
                                if let Err(e) = w.run_cell(cx) {
                                    w.message = Some((true, e));
                                }
                            })),
                    )
                })
                .when(!cells, |d| {
                    d.child(
                        Button::new("code-run")
                            .small()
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
                })
                .when(self.store.is_files(), |row| {
                    row.child(
                        Button::new("code-open-external")
                            .ghost()
                            .small()
                            .icon(IconName::ExternalLink)
                            .tooltip(with_key(&format!("Open in {}", self.external_editor().name), "open_external"))
                            .on_click(cx.listener(|w, _, _, cx| {
                                if let Err(e) = w.open_external(cx) {
                                    w.message = Some((true, e));
                                }
                            })),
                    )
                })
            });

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
                        .small()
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

        v_flex()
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
            // In a cell document Shift+Enter runs the cell and moves on, Alt+Enter runs it and
            // puts a new cell under it (elsewhere: a new line)
            .capture_key_down(cx.listener(|w, e: &gpui_kit::KeyDownEvent, window, cx| {
                let (k, m) = (&e.keystroke, &e.keystroke.modifiers);
                if k.key != "enter" || m.control || m.platform || !w.has_cells() || m.shift == m.alt {
                    return;
                }
                let ran = if m.shift { w.run_cell_and_move(window, cx) } else { w.run_cell_and_insert(window, cx) };
                if let Err(e) = ran {
                    w.message = Some((true, e));
                }
                cx.stop_propagation();
            }))
            .on_action(cx.listener(|w, _: &RunScript, _, cx| {
                // In a cell document Ctrl+Enter runs the cell at the caret
                let ran = if w.has_cells() { w.run_cell(cx) } else { w.run_selected(Value::Null, cx) };
                if let Err(e) = ran {
                    w.message = Some((true, e));
                }
            }))
            .size_full()
            .min_w_0()
            .bg(color::canvas())
            .child(tab_bar)
            .children(conflict)
            .child(body)
            .into_any_element()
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
                // One control, as the Console's languages: the baseline the marks compare with
                row.child(
                    h_flex()
                        .h(px(28.))
                        .px(px(2.))
                        .gap(px(2.))
                        .rounded(px(theme::RADIUS))
                        .bg(color::control())
                        .children(ChangeBase::ALL.into_iter().map(|base| {
                            let unavailable = base == ChangeBase::Commit && !has_commit;
                            Button::new(SharedString::from(format!("code-changes-{base:?}")))
                                .small()
                                .ghost()
                                .label(base.title())
                                .selected(self.change_base == base)
                                .disabled(unavailable)
                                .tooltip(if unavailable {
                                    "Not in a git repository with a commit"
                                } else {
                                    base.title()
                                })
                                .on_click(cx.listener(move |w, _, _, cx| {
                                    if let Err(e) = w.set_change_base(base, cx) {
                                        w.message = Some((true, e));
                                    }
                                }))
                        })),
                )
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
