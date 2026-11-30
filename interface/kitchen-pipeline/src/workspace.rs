//! The Pipeline workspace: the canvas filling the pane with its floating tool bar on top, the
//! inspector on the right (hidden and shown again from its corner), and the commands and menus
//! the frame shows for it (Sources, Operations, Pipeline). An app makes one with its
//! [`PipelineHost`] and hands it to kitchen-shell's `WorkspaceSpec::pipeline`.

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{Disableable as _, Icon, Selectable as _, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AppContext as _, Context, Entity, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _, Render,
    StatefulInteractiveElement as _, Styled as _, WeakEntity, Window, div, px,
};
use kitchen_contract::{Pipeline, Type};
use kitchen_shell::{CommandSpec, MenuItem, MenuSpec, Registry};
use kitchen_ui::theme::{self, color};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::canvas::{CanvasEvent, GraphCanvas};
use crate::doc::{NodeState, PipelineDoc, PipelineHost};
use crate::inspector::Inspector;

/// The inspector's width.
pub const INSPECTOR_W: f32 = 320.;

/// The workspace.
pub struct PipelineWorkspace {
    doc: Entity<PipelineDoc>,
    canvas: Entity<GraphCanvas>,
    inspector: Entity<Inspector>,
    inspector_open: bool,
    /// The run panel under the canvas shows.
    run_open: bool,
    /// The last Validate: the problems it found (empty: valid).
    validated: Option<Vec<String>>,
}

#[derive(Deserialize, JsonSchema)]
struct OpArgs {
    /// The operation's id.
    op: String,
}

#[derive(Deserialize, JsonSchema)]
struct SourceArgs {
    /// The source's name in the pipeline.
    name: String,
    /// What it carries.
    ty: String,
}

impl PipelineWorkspace {
    /// The workspace of `pipeline`, for `host`.
    pub fn new(host: Rc<dyn PipelineHost>, pipeline: Pipeline, _window: &mut Window, cx: &mut Context<Self>) -> Self {
        let doc = cx.new(|cx| PipelineDoc::new(host, pipeline, cx));
        let canvas = cx.new(|cx| GraphCanvas::new(doc.clone(), cx));
        let inspector = cx.new(|cx| Inspector::new(doc.clone(), canvas.clone(), cx));
        cx.subscribe(&canvas, |_, _, e: &CanvasEvent, cx| {
            if *e == CanvasEvent::Moving {
                cx.notify();
            }
        })
        .detach();
        cx.observe(&canvas, |_, _, cx| cx.notify()).detach();
        cx.observe(&doc, |this, _, cx| {
            this.validated = None;
            cx.notify();
        })
        .detach();
        Self { doc, canvas, inspector, inspector_open: true, run_open: true, validated: None }
    }

    /// The document (the app reads the pipeline from it, and reports runs into it).
    pub fn doc(&self) -> &Entity<PipelineDoc> {
        &self.doc
    }

    /// The canvas.
    pub fn canvas(&self) -> &Entity<GraphCanvas> {
        &self.canvas
    }

    /// The commands the frame's menus and search run, and the providers of its Sources and
    /// Operations menus.
    pub fn register(this: WeakEntity<Self>, registry: &Registry) {
        let on_canvas = |this: &WeakEntity<Self>,
                         cx: &mut gpui_kit::App,
                         f: &dyn Fn(&mut GraphCanvas, &mut Context<GraphCanvas>)| {
            if let Some(w) = this.upgrade() {
                let canvas = w.read(cx).canvas.clone();
                canvas.update(cx, |c, cx| f(c, cx));
            }
        };
        let t = this.clone();
        registry.add(CommandSpec::with_args(
            "pipeline.add_op",
            "Add an operation",
            IconName::Plus,
            move |a: OpArgs, _, cx| {
                on_canvas(&t, cx, &|c, cx| c.add_op(&a.op, None, cx));
                Ok(Value::Null)
            },
        ));
        let t = this.clone();
        registry.add(CommandSpec::with_args(
            "pipeline.add_source",
            "Add a source",
            IconName::LogIn,
            move |a: SourceArgs, _, cx| {
                on_canvas(&t, cx, &|c, cx| c.add_source(&a.name, Type::new(&a.ty), None, cx));
                Ok(Value::Null)
            },
        ));
        let t = this.clone();
        registry.add(CommandSpec::new("pipeline.run", "Run the pipeline", IconName::Play, move |window, cx| {
            if let Some(w) = t.upgrade() {
                let doc = w.read(cx).doc.clone();
                doc.update(cx, |d, cx| d.run(window, cx));
            }
        }));
        let t = this.clone();
        registry.add(CommandSpec::new("pipeline.fit", "Fit the graph", IconName::Maximize, move |_, cx| {
            on_canvas(&t, cx, &|c, cx| c.fit(cx))
        }));
        let t = this.clone();
        registry.add(CommandSpec::new(
            "pipeline.write",
            "Write the selected result",
            IconName::LogOut,
            move |_, cx| on_canvas(&t, cx, &|c, cx| c.add_output_for_selected(cx)),
        ));
        let t = this.clone();
        registry.add(CommandSpec::new(
            "pipeline.duplicate",
            "Duplicate the selection",
            IconName::Copy,
            move |_, cx| on_canvas(&t, cx, &|c, cx| c.duplicate_selected(cx)),
        ));
        let t = this.clone();
        registry.add(CommandSpec::new("pipeline.delete", "Delete the selection", IconName::Trash, move |_, cx| {
            on_canvas(&t, cx, &|c, cx| c.delete_selected(true, cx))
        }));
        let t = this.clone();
        registry.add(CommandSpec::new("pipeline.undo", "Undo in the pipeline", IconName::Undo2, move |_, cx| {
            if let Some(w) = t.upgrade() {
                let doc = w.read(cx).doc.clone();
                doc.update(cx, |d, cx| d.undo(cx));
            }
        }));
        let t = this.clone();
        registry.add(CommandSpec::new("pipeline.redo", "Redo in the pipeline", IconName::Redo2, move |_, cx| {
            if let Some(w) = t.upgrade() {
                let doc = w.read(cx).doc.clone();
                doc.update(cx, |d, cx| d.redo(cx));
            }
        }));
        let t = this.clone();
        registry.add(CommandSpec::new(
            "pipeline.recipe",
            "Make a recipe of the pipeline",
            IconName::Package,
            move |window, cx| {
                if let Some(w) = t.upgrade() {
                    let (host, p) = {
                        let d = w.read(cx).doc.read(cx);
                        (d.host().clone(), d.pipeline().clone())
                    };
                    host.make_recipe(&p, window, cx);
                }
            },
        ));
        let t = this.clone();
        registry.provide("pipeline.operations", move |cx| {
            let Some(w) = t.upgrade() else { return Vec::new() };
            let d = w.read(cx).doc.read(cx);
            let (catalog, host) = (d.catalog().clone(), d.host().clone());
            catalog
                .by_family()
                .into_iter()
                .map(|(family, ops)| {
                    let icon = host.family_icon(&family);
                    MenuItem::submenu_with_icon(
                        family,
                        icon,
                        ops.iter()
                            .map(|o| MenuItem::run(o.title.clone(), "pipeline.add_op", json!({"op": o.id})))
                            .collect(),
                    )
                })
                .collect()
        });
        let t = this;
        registry.provide("pipeline.sources", move |cx| {
            let Some(w) = t.upgrade() else { return Vec::new() };
            let host = w.read(cx).doc.read(cx).host().clone();
            let offered = host.sources(cx);
            if offered.is_empty() {
                return vec![MenuItem::label("Nothing to add yet: open some data first")];
            }
            offered
                .into_iter()
                .map(|s| MenuItem::run(s.title, "pipeline.add_source", json!({"name": s.name, "ty": s.ty.0})))
                .collect()
        });
    }

    /// The menus the frame shows for the workspace.
    pub fn menu_specs() -> Vec<MenuSpec> {
        vec![
            MenuSpec::new("Sources", vec![MenuItem::provided("pipeline.sources")]),
            MenuSpec::new("Operations", vec![MenuItem::provided("pipeline.operations")]),
            MenuSpec::new(
                "Pipeline",
                vec![
                    MenuItem::command("pipeline.run"),
                    MenuItem::command("pipeline.recipe"),
                    MenuItem::Separator,
                    MenuItem::command("pipeline.write"),
                    MenuItem::command("pipeline.duplicate"),
                    MenuItem::command("pipeline.delete"),
                    MenuItem::Separator,
                    MenuItem::command("pipeline.undo"),
                    MenuItem::command("pipeline.redo"),
                    MenuItem::command("pipeline.fit"),
                ],
            ),
        ]
    }

    fn toolbar(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let c = self.canvas.read(cx);
        let (hand, selected, moving) = (c.hand, !c.selected().is_empty(), c.moving());
        let host = self.doc.read(cx).host().clone();
        let canvas = self.canvas.downgrade();
        let tool = |id: &'static str,
                    icon: IconName,
                    tip: &'static str,
                    on: bool,
                    f: fn(&mut GraphCanvas, &mut Context<GraphCanvas>)| {
            let canvas = canvas.clone();
            Button::new(id).ghost().small().icon(Icon::new(icon)).tooltip(tip).selected(on).on_click(move |_, _, cx| {
                let _ = canvas.update(cx, f);
            })
        };
        let sep = || div().w(px(1.)).h(px(18.)).mx(px(2.)).bg(color::border());
        let doc = self.doc.clone();
        let run = Button::new("pipeline-tool-run")
            .ghost()
            .small()
            .icon(Icon::new(IconName::Play))
            .label(host.run_label())
            .tooltip("Run the pipeline (Ctrl+Enter)")
            .on_click(move |_, window, cx| {
                doc.update(cx, |d, cx| d.run(window, cx));
            });
        let recipe = host.makes_recipes().then(|| {
            let doc = self.doc.clone();
            Button::new("pipeline-tool-recipe")
                .ghost()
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
        let pill = h_flex()
            .id("pipeline-toolbar-pill")
            .items_center()
            .gap(px(2.))
            .p(px(theme::XS))
            .rounded(px(theme::RADIUS_LG))
            .border_1()
            .border_color(color::border())
            .bg(color::raised())
            .shadow_lg()
            .occlude()
            .child(tool("pipeline-tool-select", IconName::MousePointer2, "Select (V)", !hand, |c, cx| {
                c.hand = false;
                cx.notify();
            }))
            .child(tool("pipeline-tool-hand", IconName::Hand, "Move the canvas (H, or hold Space)", hand, |c, cx| {
                c.hand = true;
                cx.notify();
            }))
            .child(sep())
            .child(
                tool("pipeline-tool-duplicate", IconName::Copy, "Duplicate (Ctrl+D)", false, |c, cx| {
                    c.duplicate_selected(cx)
                })
                .disabled(!selected),
            )
            .child(
                tool(
                    "pipeline-tool-delete",
                    IconName::Trash,
                    "Delete, reconnecting around it (Del; Shift+Del alone)",
                    false,
                    |c, cx| c.delete_selected(true, cx),
                )
                .disabled(!selected),
            )
            .child(sep())
            .child(tool("pipeline-tool-fit", IconName::Maximize, "Fit the graph (F)", false, |c, cx| c.fit(cx)))
            .child(run)
            .children(recipe);
        div()
            .id("pipeline-toolbar")
            .absolute()
            .top_3()
            .left_0()
            .right_0()
            .flex()
            .justify_center()
            .when(moving, |d| d.opacity(0.))
            .child(pill)
    }
}

impl PipelineWorkspace {
    /// Checks the graph and says so in the run panel.
    pub fn validate(&mut self, cx: &mut Context<Self>) {
        let problems = self.doc.read(cx).problems();
        self.validated = Some(
            problems
                .into_iter()
                .map(|p| match p.node {
                    Some(n) => format!("{n}: {}", p.message),
                    None => p.message,
                })
                .collect(),
        );
        self.run_open = true;
        cx.notify();
    }

    /// The strip over the canvas: the pipeline's name, its size and whether it can run.
    fn title_strip(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let d = self.doc.read(cx);
        let name = d.host().name();
        let steps = d.pipeline().nodes.len();
        let problems = d.problems().len();
        let state = if steps == 0 {
            "empty".to_string()
        } else if problems == 0 {
            format!("{steps} step{} · valid", if steps == 1 { "" } else { "s" })
        } else {
            format!("{steps} step{} · {problems} to fix", if steps == 1 { "" } else { "s" })
        };
        h_flex()
            .flex_none()
            .h(px(32.))
            .px(px(theme::MD))
            .gap(px(theme::SM))
            .items_center()
            .border_b_1()
            .border_color(color::border())
            .bg(color::panel())
            .child(
                div()
                    .flex_none()
                    .text_sm()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(color::text())
                    .child(format!("{name} pipeline")),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_xs()
                    .text_color(if problems == 0 { color::text_muted() } else { color::warning() })
                    .child(state),
            )
            .child(
                Button::new("pipeline-validate")
                    .ghost()
                    .xsmall()
                    .icon(Icon::new(IconName::Check))
                    .label("Validate")
                    .tooltip("Check every step's inputs against what feeds them")
                    .on_click(cx.listener(|this, _, _, cx| this.validate(cx))),
            )
            .child(
                Button::new("pipeline-run-panel").ghost().xsmall().label("Run panel").selected(self.run_open).on_click(
                    cx.listener(|this, _, _, cx| {
                        this.run_open = !this.run_open;
                        cx.notify();
                    }),
                ),
            )
    }

    /// The run panel under the canvas: the last Validate, then the last run.
    fn run_panel(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let d = self.doc.read(cx);
        let status = d.status().cloned();
        let failed: Vec<(String, String)> = d
            .pipeline()
            .nodes
            .keys()
            .filter_map(|id| match d.state(id) {
                Some(NodeState::Failed(why)) => Some((id.clone(), why.clone())),
                _ => None,
            })
            .collect();
        let validated = self.validated.clone();
        v_flex()
            .id("pipeline-run-output")
            .flex_none()
            .h(px(104.))
            .overflow_y_scroll()
            .px(px(theme::MD))
            .py(px(theme::SM))
            .gap(px(2.))
            .border_t_1()
            .border_color(color::border())
            .bg(color::panel())
            .child(div().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(color::text_muted()).child("RUN"))
            .children(validated.map(|v| {
                if v.is_empty() {
                    div()
                        .text_xs()
                        .text_color(color::success())
                        .child("Validated: every step's inputs match the outputs before it")
                        .into_any_element()
                } else {
                    v_flex()
                        .gap(px(2.))
                        .children(v.into_iter().map(|p| div().text_xs().text_color(color::warning()).child(p)))
                        .into_any_element()
                }
            }))
            .children(
                status.map(|s| div().text_xs().font_family(theme::fonts::MONO).text_color(color::text()).child(s)),
            )
            .children(
                failed
                    .into_iter()
                    .map(|(id, why)| div().text_xs().text_color(color::danger()).child(format!("{id}: {why}"))),
            )
    }
}

impl Render for PipelineWorkspace {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let open = self.inspector_open;
        let reopen = (!open).then(|| {
            div().absolute().top_3().right_3().occlude().child(
                Button::new("pipeline-inspector-open")
                    .outline()
                    .small()
                    .icon(Icon::new(IconName::PanelRight))
                    .tooltip("Show the inspector")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.inspector_open = true;
                        cx.notify();
                    })),
            )
        });
        h_flex()
            .id("pipeline-workspace")
            .size_full()
            .p(px(theme::PANE_GAP))
            .gap(px(theme::PANE_GAP))
            .bg(color::chrome())
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .rounded(px(theme::RADIUS_LG))
                    .overflow_hidden()
                    .child(self.title_strip(cx))
                    .child(
                        div()
                            .relative()
                            .flex_1()
                            .min_h_0()
                            .child(self.canvas.clone())
                            .child(self.toolbar(cx))
                            .children(reopen),
                    )
                    .when(self.run_open, |d| d.child(self.run_panel(cx))),
            )
            .when(open, |d| {
                d.child(
                    v_flex()
                        .flex_none()
                        .w(px(INSPECTOR_W))
                        .h_full()
                        .rounded(px(theme::RADIUS_LG))
                        .overflow_hidden()
                        .bg(color::panel())
                        .child(
                            h_flex()
                                .flex_none()
                                .h(px(32.))
                                .px(px(theme::MD))
                                .items_center()
                                .border_b_1()
                                .border_color(color::border())
                                .child(
                                    div()
                                        .flex_1()
                                        .text_xs()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(color::text_muted())
                                        .child("INSPECTOR"),
                                )
                                .child(
                                    Button::new("pipeline-inspector-close")
                                        .ghost()
                                        .xsmall()
                                        .icon(Icon::new(IconName::PanelRight))
                                        .tooltip("Hide the inspector")
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.inspector_open = false;
                                            cx.notify();
                                        })),
                                ),
                        )
                        .child(div().flex_1().min_h_0().child(self.inspector.clone())),
                )
            })
    }
}
