//! The Pipeline's inspector (lucem's, on the contract): with nothing selected, the pipeline (its
//! sources, its size, what it lacks to run), Add operation, Add source, Run, Make recipe and the
//! app's quick operations; with one node, its operation, its parameters (from the op's
//! [`ParamSpec`]s: numbers typed, switches, choices, text), its inputs and what feeds them, its
//! outputs and its last run; with a source or an output, what it is.
//!
//! The host adds to a node's page: named presets of its parameters ([`PipelineHost::presets`]),
//! its own editor for a parameter ([`PipelineHost::param_editor`], dsp-kitchen's channel table),
//! its own section for a node ([`PipelineHost::node_editor`], a recipe's definition),
//! and the op's help ([`PipelineHost::op_help`]: links to its docs, source and kernel, and its
//! Markdown explainer).
//!
//! [`PipelineHost::presets`]: crate::PipelineHost::presets
//! [`PipelineHost::param_editor`]: crate::PipelineHost::param_editor
//! [`PipelineHost::node_editor`]: crate::PipelineHost::node_editor
//! [`PipelineHost::op_help`]: crate::PipelineHost::op_help

use std::collections::BTreeMap;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenu, PopupMenuItem};
use gpui_kit::component::{Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, AppContext as _, Context, Entity, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _,
    Render, SharedString, StatefulInteractiveElement as _, Styled as _, Subscription, Window, div, img, px,
};
use kitchen_contract::{ParamKind, ParamSpec, ParamValue};
use kitchen_ui::param_editor::{label_of, trim_number};
use kitchen_ui::theme::{self, color, fonts};
use kitchen_ui::widgets::{MenuSelect, Section, TextView, row};

use crate::canvas::{CanvasEvent, GraphCanvas};
use crate::doc::{NodePreview, NodeState, PipelineDoc};
use crate::graph::ItemId;

/// A parameter typed in.
struct Field {
    name: String,
    input: Entity<InputState>,
}

/// The inspector.
pub struct Inspector {
    doc: Entity<PipelineDoc>,
    canvas: Entity<GraphCanvas>,
    /// The node whose fields are built, and the values they were built from.
    target: Option<(String, BTreeMap<String, ParamValue>)>,
    fields: Vec<Field>,
    error: Option<String>,
    _subs: Vec<Subscription>,
    field_subs: Vec<Subscription>,
    /// The explainer shown, and the op it was made for.
    explainer: Option<(String, Entity<TextView>)>,
}

impl Inspector {
    /// The inspector of `canvas`'s selection in `doc`.
    pub fn new(doc: Entity<PipelineDoc>, canvas: Entity<GraphCanvas>, cx: &mut Context<Self>) -> Self {
        let subs = vec![
            cx.observe(&doc, |_, _, cx| cx.notify()),
            cx.subscribe(&canvas, |this, _, e: &CanvasEvent, cx| {
                if *e == CanvasEvent::SelectionChanged {
                    this.error = None;
                    cx.notify();
                }
            }),
        ];
        Self {
            doc,
            canvas,
            target: None,
            fields: Vec::new(),
            error: None,
            _subs: subs,
            field_subs: Vec::new(),
            explainer: None,
        }
    }

    /// Builds the typed fields of node `id` when it, or its values, changed.
    fn sync_fields(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let (params, specs) = {
            let d = self.doc.read(cx);
            let params = d.pipeline().nodes.get(id).map(|n| n.params.clone()).unwrap_or_default();
            let specs = d.graph().spec(id, d.catalog()).map(|s| s.params.clone()).unwrap_or_default();
            (params, specs)
        };
        if self.target.as_ref().is_some_and(|(t, p)| t == id && *p == params) {
            return;
        }
        self.target = Some((id.to_string(), params.clone()));
        self.fields.clear();
        self.field_subs.clear();
        for spec in specs
            .iter()
            .filter(|s| matches!(s.kind, ParamKind::Number { .. } | ParamKind::Integer { .. } | ParamKind::Text))
        {
            let value = params.get(&spec.name).unwrap_or(&spec.default);
            let text = match value {
                ParamValue::Number(v) => trim_number(*v),
                ParamValue::Integer(v) => v.to_string(),
                ParamValue::Text(t) => t.clone(),
                ParamValue::Switch(b) => b.to_string(),
            };
            let input = cx.new(|cx| InputState::new(window, cx).default_value(text));
            let (name, kind) = (spec.name.clone(), spec.kind.clone());
            let node = id.to_string();
            self.field_subs.push(cx.subscribe(&input, move |this, input, e: &InputEvent, cx| {
                if matches!(e, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                    let text = input.read(cx).value().to_string();
                    this.commit(&node, &name, &kind, &text, cx);
                }
            }));
            self.fields.push(Field { name: spec.name.clone(), input });
        }
    }

    /// A typed value, checked against its kind, into the node.
    fn commit(&mut self, node: &str, name: &str, kind: &ParamKind, text: &str, cx: &mut Context<Self>) {
        let t = text.trim();
        let value = match kind {
            ParamKind::Number { min, max, .. } => match t.parse::<f64>() {
                Ok(v) if min.is_some_and(|m| v < m) || max.is_some_and(|m| v > m) => Err(format!(
                    "{}: {v} is outside {}–{}",
                    label_of(name),
                    min.map(trim_number).unwrap_or("…".into()),
                    max.map(trim_number).unwrap_or("…".into())
                )),
                Ok(v) => Ok(ParamValue::Number(v)),
                Err(_) => Err(format!("{}: {t:?} is not a number", label_of(name))),
            },
            ParamKind::Integer { min, max } => match t.parse::<i64>() {
                Ok(v) if min.is_some_and(|m| v < m) || max.is_some_and(|m| v > m) => {
                    Err(format!("{}: {v} is outside the allowed range", label_of(name)))
                }
                Ok(v) => Ok(ParamValue::Integer(v)),
                Err(_) => Err(format!("{}: {t:?} is not a whole number", label_of(name))),
            },
            _ => Ok(ParamValue::Text(text.to_string())),
        };
        match value {
            Ok(v) => {
                self.error = None;
                set_param(&self.doc, node, name, Some(v), cx);
            }
            Err(e) => {
                self.error = Some(e);
                cx.notify();
            }
        }
    }

    fn overview(&self, cx: &mut Context<Self>) -> AnyElement {
        let d = self.doc.read(cx);
        let p = d.pipeline();
        let host = d.host().clone();
        let (n_nodes, n_links) = (p.nodes.len(), d.graph().links(d.catalog()).len());
        let problems = d.problems();
        let sources: Vec<AnyElement> = p
            .sources
            .iter()
            .map(|(n, ty)| {
                let line = host.describe_source(n, ty, cx).unwrap_or_else(|| ty.0.clone().into());
                row(n.clone(), div().min_w_0().truncate().text_sm().child(line)).into_any_element()
            })
            .collect();
        let catalog = d.catalog().clone();
        let offered = host.sources(cx);
        let can_write = crate::outputs::unwritten(p, d.catalog());
        let empty = p.nodes.is_empty() && p.sources.is_empty();
        // One Add: an operation, a source, an output
        let add = {
            let selected: Vec<crate::graph::ItemId> = self.canvas.read(cx).selected().iter().cloned().collect();
            let next = crate::outputs::next(p, d.catalog(), &selected);
            let (doc, canvas) = (self.doc.clone(), self.canvas.downgrade());
            Button::new("pipeline-add")
                .outline()
                .small()
                .icon(Icon::new(IconName::Plus))
                .label("Add")
                .tooltip("An operation, a source or an output")
                .dropdown_menu(move |m: PopupMenu, w, cx| {
                    let (catalog, canvas_ops) = (catalog.clone(), canvas.clone());
                    let m = m.submenu("Operation", w, cx, move |mut m, w, cx| {
                        for (family, ops) in catalog.by_family() {
                            let items: Vec<(String, String)> =
                                ops.iter().map(|o| (o.id.clone(), o.title.clone())).collect();
                            let canvas = canvas_ops.clone();
                            m = m.submenu(family, w, cx, move |mut sub, _, _| {
                                for (id, title) in &items {
                                    let (canvas, id) = (canvas.clone(), id.clone());
                                    sub = sub.item(PopupMenuItem::new(title.clone()).on_click(move |_, _, cx| {
                                        let _ = canvas.update(cx, |c, cx| c.add_op(&id, None, cx));
                                    }));
                                }
                                sub
                            });
                        }
                        m
                    });
                    let (offered, canvas_src) = (offered.clone(), canvas.clone());
                    let m = m.submenu("Source", w, cx, move |mut m, _, _| {
                        if offered.is_empty() {
                            return m.label("Nothing to add yet: open some data first");
                        }
                        for s in &offered {
                            let (canvas, s) = (canvas_src.clone(), s.clone());
                            m = m.item(PopupMenuItem::new(s.title.clone()).on_click(move |_, _, cx| {
                                let _ = canvas.update(cx, |c, cx| c.add_source(&s.name, s.ty.clone(), None, cx));
                            }));
                        }
                        m
                    });
                    // One Output: what it writes comes from its input (the selection, else the
                    // end of the chain)
                    match next.clone() {
                        Some(u) => {
                            let (doc, canvas) = (doc.clone(), canvas.clone());
                            m.item(PopupMenuItem::new(format!("Output ({})", u.label)).on_click(move |_, _, cx| {
                                crate::outputs::write(&doc, &canvas, &u, cx);
                            }))
                        }
                        None => m.label(if empty {
                            "Output: nothing to write yet"
                        } else {
                            "Output: the end of each chain is written"
                        }),
                    }
                })
        };
        // "nothing is written": one click writes the result at the end of the graph
        let write_last =
            (p.outputs.is_empty()).then(|| can_write.first().filter(|u| u.last).cloned()).flatten().map(|u| {
                let (doc, canvas) = (self.doc.clone(), self.canvas.downgrade());
                Button::new("pipeline-write-last")
                    .primary()
                    .xsmall()
                    .icon(Icon::new(IconName::LogOut))
                    .label(format!("Write {}", u.label))
                    .on_click(move |_, _, cx| crate::outputs::write(&doc, &canvas, &u, cx))
            });
        let doc = self.doc.clone();
        let run = Button::new("pipeline-run")
            .primary()
            .small()
            .icon(Icon::new(IconName::Play))
            .label(host.run_label())
            .on_click(move |_, window, cx| doc.update(cx, |d, cx| d.run(window, cx)));
        let recipe = host.makes_recipes().then(|| {
            let doc = self.doc.clone();
            Button::new("pipeline-make-recipe")
                .outline()
                .small()
                .icon(Icon::new(IconName::Package))
                .label("Make recipe")
                .on_click(move |_, window, cx| {
                    let (host, p) = {
                        let d = doc.read(cx);
                        (d.host().clone(), d.pipeline().clone())
                    };
                    host.make_recipe(&p, window, cx);
                })
        });
        let quick: Vec<AnyElement> = host
            .quick_ops(cx)
            .into_iter()
            .filter_map(|id| d.catalog().get(&id).map(|s| (id, s.title.clone())))
            .map(|(id, title)| {
                let canvas = self.canvas.downgrade();
                h_flex()
                    .id(SharedString::from(format!("pipeline-quick-{id}")))
                    .px(px(10.))
                    .h(px(26.))
                    .gap(px(5.))
                    .items_center()
                    .rounded(px(999.))
                    .border_1()
                    .border_color(color::border())
                    .bg(color::panel())
                    .hover(|d| d.bg(color::hover()))
                    .cursor_pointer()
                    .text_xs()
                    .text_color(color::text())
                    .child(Icon::new(IconName::Plus).xsmall().text_color(color::accent_mark()))
                    .child(div().truncate().child(title))
                    .on_click(move |_, _, cx| {
                        let _ = canvas.update(cx, |c, cx| c.add_op(&id, None, cx));
                    })
                    .into_any_element()
            })
            .collect();
        let needs = (!problems.is_empty() && !p.nodes.is_empty()).then(|| {
            let mut s = Section::new("To run");
            for pr in problems.iter().take(6) {
                let at = pr.node.clone().map(|n| format!("{n}: ")).unwrap_or_default();
                s = s.child(div().text_xs().text_color(color::warning()).child(format!("{at}{}", pr.message)));
            }
            s.children(write_last)
        });
        v_flex()
            .gap(px(theme::MD))
            .child(Section::new("Pipeline").children(sources).child(row(
                "Graph",
                div().text_sm().font_family(fonts::MONO).child(format!("{n_nodes} nodes · {n_links} edges")),
            )))
            .child(h_flex().gap(px(theme::SM)).flex_wrap().child(add).child(run).children(recipe))
            .when(!quick.is_empty(), |d| {
                d.child(
                    v_flex()
                        .p(px(theme::SM))
                        .gap(px(theme::SM))
                        .rounded(px(theme::RADIUS_LG))
                        .bg(color::raised())
                        .child(
                            div()
                                .text_xs()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(color::text_muted())
                                .child("QUICK OPERATIONS"),
                        )
                        .child(h_flex().flex_wrap().gap(px(6.)).children(quick)),
                )
            })
            .children(needs)
            .child(
                div()
                    .text_xs()
                    .text_color(color::text_muted())
                    .child("Select a node to edit its parameters, or drag an output handle onto an input."),
            )
            .into_any_element()
    }

    fn node(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        self.sync_fields(id, window, cx);
        let d = self.doc.read(cx);
        let (g, c, host) = (d.graph().clone(), d.catalog().clone(), d.host().clone());
        let (state, preview) = (d.state(id).cloned(), d.preview(id).cloned());
        let item = ItemId::Node(id.to_string());
        let Some(node) = g.pipeline.nodes.get(id).cloned() else { return div().into_any_element() };
        let Some(spec) = g.spec(id, &c).cloned() else {
            return Section::new(id.to_string())
                .child(div().text_sm().text_color(color::danger()).child(format!(
                    "{} is not an operation of this app: install its plugin, or remove the node.",
                    node.op
                )))
                .into_any_element();
        };
        // Its place in the run order, when the graph can run
        let step = g.pipeline.check(&c).ok().and_then(|plan| plan.order.iter().position(|n| n == id)).map(|i| i + 1);
        let header = v_flex()
            .gap(px(2.))
            .child(
                h_flex().gap(px(theme::SM)).min_w_0().child(Icon::new(host.family_icon(&spec.family)).small()).child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_sm()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(color::text())
                        .child(node.label.clone().unwrap_or(spec.title.clone())),
                ),
            )
            .child(div().text_xs().text_color(color::text_muted()).child(spec.summary.clone()))
            .children(step.map(|n| {
                div().text_xs().text_color(color::text_muted()).child(format!("step {n} of {}", g.pipeline.nodes.len()))
            }))
            .child(
                div()
                    .text_xs()
                    .font_family(fonts::MONO)
                    .text_color(color::text_muted())
                    .truncate()
                    .child(format!("{id} · {}", spec.id)),
            );
        let on = node.enabled;
        let doc = self.doc.clone();
        let id_on = id.to_string();
        let enabled = Checkbox::new("pipeline-node-on").checked(on).label("On (off: passes its input on)").on_click(
            move |v: &bool, _, cx| {
                let v = *v;
                doc.update(cx, |d, cx| {
                    d.edit(cx, |g, _| {
                        g.set_enabled(&id_on, v);
                        Ok(())
                    })
                });
            },
        );
        let presets = host.presets(&spec.id, cx);
        let preset_menu = (!presets.is_empty()).then(|| {
            let names: Vec<SharedString> = presets.iter().map(|p| p.name.clone()).collect();
            let current = presets.iter().position(|p| p.params.iter().all(|(k, v)| node.params.get(k) == Some(v)));
            let (doc, id_p) = (self.doc.clone(), id.to_string());
            row(
                "Preset",
                MenuSelect::new("pipeline-preset", names, current, move |i, _, cx| {
                    let Some(p) = presets.get(i) else { return };
                    let values = p.params.clone();
                    let id = id_p.clone();
                    doc.update(cx, |d, cx| {
                        d.edit(cx, |g, _| {
                            for (k, v) in &values {
                                g.set_param(&id, k, Some(v.clone()));
                            }
                            Ok(())
                        })
                    });
                })
                .placeholder("Custom"),
            )
        });
        let shown: Vec<&ParamSpec> = spec.params.iter().filter(|p| !host.hides_param(&spec.id, &p.name)).collect();
        let params = (!shown.is_empty()).then(|| {
            let mut sec = Section::new("Parameters").boxed().children(preset_menu);
            for p in shown {
                let own = host.param_editor(id, p, &self.doc, window, cx);
                sec = sec.child(match own {
                    Some(view) => v_flex()
                        .gap(px(2.))
                        .child(div().text_xs().text_color(color::text_muted()).child(label_of(&p.name)))
                        .child(view)
                        .into_any_element(),
                    None => self.param_row(id, p, node.params.get(&p.name).unwrap_or(&p.default).clone(), cx),
                });
            }
            sec
        });
        let own_section = host.node_editor(id, &self.doc, window, cx);
        let help = host.op_help(&spec.id);
        let explainer = help.as_ref().and_then(|h| h.explainer.clone()).map(|text| match &self.explainer {
            Some((op, view)) if *op == spec.id => view.clone(),
            _ => {
                let view = cx.new(|cx| TextView::new(text, cx));
                self.explainer = Some((spec.id.clone(), view.clone()));
                view
            }
        });
        let links = help.map(|h| h.links).unwrap_or_default();
        let help = (!links.is_empty() || explainer.is_some()).then(|| {
            let buttons = links.into_iter().enumerate().map(|(k, l)| {
                let url = l.url.clone();
                Button::new(SharedString::from(format!("pipeline-op-link-{k}")))
                    .ghost()
                    .xsmall()
                    .icon(Icon::new(l.icon))
                    .label(l.label)
                    .tooltip(SharedString::from(l.url))
                    .on_click(move |_, _, cx| cx.open_url(&url))
            });
            Section::new("About")
                .boxed()
                .child(h_flex().flex_wrap().gap(px(theme::XS)).children(buttons))
                .children(explainer.map(|v| div().w_full().text_sm().child(v)))
        });
        let inputs = (!spec.inputs.is_empty()).then(|| {
            let mut sec = Section::new("Inputs").boxed();
            for (k, p) in spec.inputs.iter().enumerate() {
                let feed = g.feed(&item, k, &c).map(|e| e.to_string());
                let (doc, it) = (self.doc.clone(), item.clone());
                sec = sec.child(
                    h_flex()
                        .gap(px(theme::SM))
                        .min_w_0()
                        .child(div().flex_none().size(px(8.)).rounded_full().bg(host.type_color(&p.ty)))
                        .child(div().flex_none().w(px(88.)).truncate().text_sm().child(p.name.clone()))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_sm()
                                .font_family(fonts::MONO)
                                .text_color(if feed.is_some() {
                                    color::text()
                                } else if p.optional {
                                    color::text_muted()
                                } else {
                                    color::warning()
                                })
                                .child(feed.clone().unwrap_or_else(|| {
                                    if p.optional { "optional".into() } else { "not connected".into() }
                                })),
                        )
                        .when(feed.is_some(), |r| {
                            r.child(
                                Button::new(SharedString::from(format!("pipeline-unlink-{k}")))
                                    .ghost()
                                    .xsmall()
                                    .icon(Icon::new(IconName::Unlink))
                                    .tooltip("Disconnect")
                                    .on_click(move |_, _, cx| {
                                        doc.update(cx, |d, cx| {
                                            d.edit(cx, |g, c| {
                                                g.disconnect(&it, k, c);
                                                Ok(())
                                            })
                                        });
                                    }),
                            )
                        }),
                );
            }
            sec
        });
        let outputs = {
            let mut sec = Section::new("Outputs").boxed();
            for (o, p) in spec.outputs.iter().enumerate() {
                let written: Vec<String> = g
                    .pipeline
                    .outputs
                    .iter()
                    .filter(|(_, e)| e.node == id && e.port.as_deref() == Some(p.name.as_str()))
                    .map(|(n, _)| n.clone())
                    .collect();
                let canvas = self.canvas.downgrade();
                let doc = self.doc.clone();
                let it = item.clone();
                sec = sec.child(
                    h_flex()
                        .gap(px(theme::SM))
                        .min_w_0()
                        .child(div().flex_none().size(px(8.)).rounded_full().bg(host.type_color(&p.ty)))
                        .child(div().flex_none().w(px(88.)).truncate().text_sm().child(p.name.clone()))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_sm()
                                .font_family(fonts::MONO)
                                .text_color(color::text_muted())
                                .child(if written.is_empty() {
                                    p.ty.0.clone()
                                } else {
                                    format!("written as {}", written.join(", "))
                                }),
                        )
                        .when(written.is_empty(), |r| {
                            r.child(
                                Button::new(SharedString::from(format!("pipeline-write-{o}")))
                                    .ghost()
                                    .xsmall()
                                    .icon(Icon::new(IconName::LogOut))
                                    .tooltip("Write it (add an output)")
                                    .on_click(move |_, _, cx| {
                                        let added = doc.update(cx, |d, cx| {
                                            d.edit(cx, |g, c| {
                                                g.add_output(&it, o, c).ok_or_else(|| "no such output".to_string())
                                            })
                                        });
                                        if let Some(n) = added {
                                            let _ = canvas.update(cx, |c, cx| c.select([ItemId::Output(n)], cx));
                                        }
                                    }),
                            )
                        }),
                );
            }
            sec
        };
        let result = (state.is_some() || preview.is_some()).then(|| {
            let mut sec = Section::new("Result").boxed();
            if let Some(s) = &state {
                let (text, col) = match s {
                    NodeState::Failed(why) => (format!("Failed: {why}"), color::danger()),
                    NodeState::Reused => ("Reused from an earlier identical run".to_string(), color::info()),
                    NodeState::Live(figure) => (format!("Running: {figure}"), color::success()),
                    NodeState::Refused(why) => (format!("Refused: {why}"), color::warning()),
                    other => (format!("Last run: {}", other.word()), color::text_muted()),
                };
                sec = sec.child(div().text_xs().text_color(col).child(text));
            }
            match preview {
                Some(NodePreview::Image(p)) => {
                    sec = sec.child(
                        div()
                            .w_full()
                            .h(px(200.))
                            .rounded(px(theme::RADIUS))
                            .overflow_hidden()
                            .bg(color::canvas())
                            .child(gpui_kit::StyledImage::object_fit(img(p).size_full(), gpui_kit::ObjectFit::Contain)),
                    )
                }
                Some(NodePreview::Text(t)) => {
                    sec = sec.child(div().text_sm().font_family(fonts::MONO).text_color(color::text()).child(t))
                }
                None => {}
            }
            sec
        });
        v_flex()
            .gap(px(theme::XL))
            .child(header)
            .child(enabled)
            .children(params)
            .children(own_section)
            .children(self.error.clone().map(|e| div().text_xs().text_color(color::danger()).child(e)))
            .children(inputs)
            .child(outputs)
            .children(result)
            .children(help)
            .into_any_element()
    }

    fn param_row(&self, node: &str, p: &ParamSpec, value: ParamValue, _cx: &mut Context<Self>) -> AnyElement {
        let label = label_of(&p.name);
        let doc = self.doc.clone();
        let (node, name) = (node.to_string(), p.name.clone());
        let control: AnyElement = match &p.kind {
            ParamKind::Switch => {
                let on = matches!(value, ParamValue::Switch(true));
                Checkbox::new(SharedString::from(format!("pipeline-param-{name}")))
                    .checked(on)
                    .on_click(move |v: &bool, _, cx| set_param(&doc, &node, &name, Some(ParamValue::Switch(*v)), cx))
                    .into_any_element()
            }
            ParamKind::Choice { options } => {
                let current = match &value {
                    ParamValue::Text(t) => options.iter().position(|o| o == t),
                    _ => None,
                };
                let opts = options.clone();
                MenuSelect::new(
                    SharedString::from(format!("pipeline-param-{name}")),
                    options.iter().map(|o| SharedString::from(o.clone())).collect(),
                    current,
                    move |i, _, cx| {
                        if let Some(o) = opts.get(i) {
                            set_param(&doc, &node, &name, Some(ParamValue::Text(o.clone())), cx);
                        }
                    },
                )
                .into_any_element()
            }
            ParamKind::Number { unit, .. } => {
                let field = self.fields.iter().find(|f| f.name == p.name).map(|f| f.input.clone());
                h_flex()
                    .w_full()
                    .min_w_0()
                    .gap(px(theme::XS))
                    .children(field.map(|f| div().flex_1().min_w_0().child(Input::new(&f).small())))
                    .children(
                        unit.clone().map(|u| div().flex_none().text_xs().text_color(color::text_muted()).child(u)),
                    )
                    .into_any_element()
            }
            ParamKind::Integer { .. } | ParamKind::Text => {
                let field = self.fields.iter().find(|f| f.name == p.name).map(|f| f.input.clone());
                div().w_full().min_w_0().children(field.map(|f| Input::new(&f).small())).into_any_element()
            }
        };
        let is_default = value == p.default;
        let reset = (!is_default).then(|| {
            let (doc, node, name) = (self.doc.clone(), node_of(&p.name, &self.target), p.name.clone());
            Button::new(SharedString::from(format!("pipeline-reset-{}", p.name)))
                .ghost()
                .xsmall()
                .icon(Icon::new(IconName::RotateCcw))
                .tooltip("Back to its default")
                .on_click(move |_, _, cx| set_param(&doc, &node, &name, None, cx))
        });
        let tip = (!p.hint.is_empty()).then(|| p.hint.clone());
        v_flex()
            .gap(px(2.))
            .child(
                h_flex().gap(px(theme::XS)).child(div().flex_1().min_w_0().child(row(label, control))).children(reset),
            )
            .children(tip.map(|t| div().text_xs().text_color(color::text_muted()).child(t)))
            .into_any_element()
    }
}

fn node_of(_param: &str, target: &Option<(String, BTreeMap<String, ParamValue>)>) -> String {
    target.as_ref().map(|t| t.0.clone()).unwrap_or_default()
}

fn set_param(doc: &Entity<PipelineDoc>, node: &str, name: &str, value: Option<ParamValue>, cx: &mut gpui_kit::App) {
    let (node, name) = (node.to_string(), name.to_string());
    doc.update(cx, |d, cx| {
        d.edit(cx, |g, _| {
            g.set_param(&node, &name, value);
            Ok(())
        })
    });
}

impl Render for Inspector {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let selected: Vec<ItemId> = self.canvas.read(cx).selected().iter().cloned().collect();
        let body = match selected.as_slice() {
            [] => {
                self.target = None;
                self.overview(cx)
            }
            [ItemId::Node(id)] => {
                let id = id.clone();
                self.node(&id, window, cx)
            }
            [ItemId::Source(n)] => {
                let d = self.doc.read(cx);
                let ty = d.pipeline().sources.get(n).cloned();
                let line = ty.as_ref().and_then(|t| d.host().describe_source(n, t, cx));
                let host = d.host().clone();
                let own = host.source_editor(n, window, cx);
                Section::new("Source")
                    .child(row("Name", div().text_sm().font_family(fonts::MONO).truncate().child(n.clone())))
                    .child(row(
                        "Type",
                        div().text_sm().font_family(fonts::MONO).child(ty.map(|t| t.0).unwrap_or_default()),
                    ))
                    .children(line.map(|l| row("Now", div().text_sm().truncate().child(l))))
                    .child(
                        div()
                            .text_xs()
                            .text_color(color::text_muted())
                            .child("What the app feeds in when the pipeline runs."),
                    )
                    .children(own)
                    .into_any_element()
            }
            [ItemId::Output(n)] => {
                let d = self.doc.read(cx);
                let from = d.pipeline().outputs.get(n).map(|e| e.to_string()).unwrap_or_default();
                let shown = d.host().output_kind(n) == crate::doc::OutputKind::Shown;
                let (title, verb, note) = if shown {
                    ("View", "Shows", "What a view of the app shows; the run does not write it.")
                } else {
                    ("Output", "Writes", "What the run keeps: a result in the store, under this name.")
                };
                Section::new(title)
                    .child(row("Name", div().text_sm().font_family(fonts::MONO).truncate().child(n.clone())))
                    .child(row(verb, div().text_sm().font_family(fonts::MONO).truncate().child(from)))
                    .child(div().text_xs().text_color(color::text_muted()).child(note))
                    .into_any_element()
            }
            many => {
                let canvas = self.canvas.downgrade();
                Section::new(format!("{} selected", many.len()))
                    .child(
                        div()
                            .text_xs()
                            .text_color(color::text_muted())
                            .child("Drag one to move them together; Ctrl+D duplicates the nodes with their edges."),
                    )
                    .child(Button::new("pipeline-delete-many").outline().small().label("Delete them").on_click(
                        move |_, _, cx| {
                            let _ = canvas.update(cx, |c, cx| c.delete_selected(true, cx));
                        },
                    ))
                    .into_any_element()
            }
        };
        let status = self.doc.read(cx).status().cloned();
        v_flex()
            .id("pipeline-inspector")
            .size_full()
            .child(
                div().id("pipeline-inspector-body").flex_1().min_h_0().overflow_y_scroll().p(px(theme::MD)).child(body),
            )
            .children(status.map(|s| {
                div()
                    .flex_none()
                    .px(px(theme::MD))
                    .py(px(theme::SM))
                    .border_t_1()
                    .border_color(color::border())
                    .text_xs()
                    .text_color(color::text_muted())
                    .child(s)
            }))
    }
}
