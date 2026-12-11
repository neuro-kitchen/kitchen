//! The Pipeline workspace: the canvas filling the pane with its floating tool bar (docked at the
//! top, bottom, left or right: [`ToolbarDock`]), the Layers and Recipes pane on the left and the
//! inspector on the right (each hidden and shown again from its corner), and the commands and
//! menus the frame shows for it (Sources, Operations, Pipeline). Under [`NARROW_W`] the two panes
//! float over the canvas instead of taking its width. An app makes one with its
//! [`PipelineHost`] and hands it to kitchen-shell's `WorkspaceSpec::pipeline`.

use std::cell::Cell;
use std::rc::Rc;

use gpui_kit::TestSupportExt as _;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{Disableable as _, Icon, Selectable as _, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, AppContext as _, Bounds, Context, Entity, FontWeight, InteractiveElement as _, IntoElement,
    ParentElement as _, Pixels, Render, SharedString, StatefulInteractiveElement as _, Styled as _, WeakEntity, Window,
    canvas, div, px,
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
use crate::panes::SidePane;

/// The inspector's width.
pub const INSPECTOR_W: f32 = 320.;
/// The Layers and Recipes pane's width.
pub const PANE_W: f32 = 240.;
/// Under this width the side panes float over the canvas.
pub const NARROW_W: f32 = 760.;

/// Where the floating tool bar sits on the canvas.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ToolbarDock {
    /// Along the top edge (the default).
    #[default]
    Top,
    /// Along the bottom edge.
    Bottom,
    /// Down the left edge.
    Left,
    /// Down the right edge.
    Right,
}

impl ToolbarDock {
    /// Every place, in the menu's order.
    pub const ALL: [ToolbarDock; 4] = [Self::Top, Self::Bottom, Self::Left, Self::Right];

    /// Its name (`top`), also the command's (`pipeline.toolbar.top`).
    pub fn name(self) -> &'static str {
        match self {
            Self::Top => "top",
            Self::Bottom => "bottom",
            Self::Left => "left",
            Self::Right => "right",
        }
    }

    fn vertical(self) -> bool {
        matches!(self, Self::Left | Self::Right)
    }
}

/// The workspace.
pub struct PipelineWorkspace {
    doc: Entity<PipelineDoc>,
    canvas: Entity<GraphCanvas>,
    inspector: Entity<Inspector>,
    inspector_open: bool,
    pane: Entity<SidePane>,
    pane_open: bool,
    dock: ToolbarDock,
    /// The workspace's bounds as last drawn (the narrow-window rule).
    bounds: Rc<Cell<Bounds<Pixels>>>,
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
struct OutputArgs {
    /// The node whose output is written (or `source`).
    #[serde(default)]
    node: Option<String>,
    /// The source written as it is (or `node`).
    #[serde(default)]
    source: Option<String>,
    /// The node's output port (0: its first).
    #[serde(default)]
    port: usize,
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
        let pane = cx.new(|cx| SidePane::new(doc.clone(), canvas.clone(), cx));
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
        Self {
            doc,
            canvas,
            inspector,
            inspector_open: true,
            pane,
            pane_open: true,
            dock: ToolbarDock::Top,
            bounds: Rc::new(Cell::new(Bounds::default())),
            run_open: true,
            validated: None,
        }
    }

    /// The document (the app reads the pipeline from it, and reports runs into it).
    pub fn doc(&self) -> &Entity<PipelineDoc> {
        &self.doc
    }

    /// The canvas.
    pub fn canvas(&self) -> &Entity<GraphCanvas> {
        &self.canvas
    }

    /// The Layers and Recipes pane.
    pub fn pane(&self) -> &Entity<SidePane> {
        &self.pane
    }

    /// Where the tool bar sits.
    pub fn toolbar_dock(&self) -> ToolbarDock {
        self.dock
    }

    /// Moves the tool bar to `dock`.
    pub fn set_toolbar_dock(&mut self, dock: ToolbarDock, cx: &mut Context<Self>) {
        self.dock = dock;
        cx.notify();
    }

    /// Shows or hides the Layers and Recipes pane.
    pub fn set_pane_open(&mut self, open: bool, cx: &mut Context<Self>) {
        self.pane_open = open;
        cx.notify();
    }

    /// Shows or hides the inspector.
    pub fn set_inspector_open(&mut self, open: bool, cx: &mut Context<Self>) {
        self.inspector_open = open;
        cx.notify();
    }

    /// Whether the window is narrow: the side panes float over the canvas.
    pub fn narrow(&self) -> bool {
        let w = self.bounds.get().size.width.as_f32();
        w > 1.0 && w < NARROW_W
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
        registry.add(CommandSpec::with_args(
            "pipeline.add_output",
            "Write a result as an output",
            IconName::LogOut,
            move |a: OutputArgs, _, cx| {
                let Some(w) = t.upgrade() else { return Ok(Value::Null) };
                let (doc, canvas) = {
                    let w = w.read(cx);
                    (w.doc.clone(), w.canvas.downgrade())
                };
                let item = match (a.node, a.source) {
                    (Some(n), _) => crate::graph::ItemId::Node(n),
                    (None, Some(s)) => crate::graph::ItemId::Source(s),
                    (None, None) => return Err("name a node or a source".into()),
                };
                let u = crate::outputs::Unwritten { item, port: a.port, label: String::new(), last: false };
                crate::outputs::write(&doc, &canvas, &u, cx);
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
        for dock in ToolbarDock::ALL {
            let t = this.clone();
            registry.add(CommandSpec::new(
                format!("pipeline.toolbar.{}", dock.name()),
                format!("Tool bar at the {}", dock.name()),
                match dock {
                    ToolbarDock::Top => IconName::PanelTop,
                    ToolbarDock::Bottom => IconName::PanelBottom,
                    ToolbarDock::Left => IconName::PanelLeft,
                    ToolbarDock::Right => IconName::PanelRight,
                },
                move |_, cx| {
                    if let Some(w) = t.upgrade() {
                        w.update(cx, |w, cx| w.set_toolbar_dock(dock, cx));
                    }
                },
            ));
        }
        let t = this.clone();
        registry.add(CommandSpec::new(
            "pipeline.layers",
            "Show the layers and recipes",
            IconName::Layers,
            move |_, cx| {
                if let Some(w) = t.upgrade() {
                    w.update(cx, |w, cx| {
                        let open = !w.pane_open;
                        w.set_pane_open(open, cx)
                    });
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
        let t = this.clone();
        registry.provide("pipeline.outputs", move |cx| {
            let Some(w) = t.upgrade() else { return Vec::new() };
            let w = w.read(cx);
            let selected: Vec<crate::graph::ItemId> = w.canvas.read(cx).selected().iter().cloned().collect();
            let d = w.doc.read(cx);
            // One Output: what it writes comes from its input (the selection, else the end of
            // the chain), never a list to pick from
            match crate::outputs::next(d.pipeline(), d.catalog(), &selected) {
                Some(u) => {
                    let args = match &u.item {
                        crate::graph::ItemId::Node(n) => json!({"node": n, "port": u.port}),
                        crate::graph::ItemId::Source(s) => json!({"source": s}),
                        crate::graph::ItemId::Output(_) => json!({}),
                    };
                    vec![MenuItem::run(format!("Output ({})", u.label), "pipeline.add_output", args)]
                }
                None => {
                    let why = if d.pipeline().nodes.is_empty() && d.pipeline().sources.is_empty() {
                        "Nothing to write yet: add a source or an operation"
                    } else {
                        "The end of each chain is written: select a step to write it too"
                    };
                    vec![MenuItem::label(why)]
                }
            }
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
            MenuSpec::new("Outputs", vec![MenuItem::provided("pipeline.outputs")]),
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
                    MenuItem::Separator,
                    MenuItem::command("pipeline.layers"),
                    MenuItem::submenu(
                        "Tool bar",
                        ToolbarDock::ALL
                            .iter()
                            .map(|d| MenuItem::command(format!("pipeline.toolbar.{}", d.name())))
                            .collect(),
                    ),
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
        let vertical = self.dock.vertical();
        let sep = move || {
            if vertical {
                div().h(px(1.)).w(px(18.)).my(px(2.)).bg(color::border())
            } else {
                div().w(px(1.)).h(px(18.)).mx(px(2.)).bg(color::border())
            }
        };
        let doc = self.doc.clone();
        let run = Button::new("pipeline-tool-run")
            .ghost()
            .small()
            .icon(Icon::new(IconName::Play))
            .when(!vertical, |b| b.label(host.run_label()))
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
                .when(!vertical, |b| b.label("Make recipe"))
                .tooltip("Make a recipe of the pipeline")
                .on_click(move |_, window, cx| {
                    let (host, p) = {
                        let d = doc.read(cx);
                        (d.host().clone(), d.pipeline().clone())
                    };
                    host.make_recipe(&p, window, cx);
                })
        });
        let actions: Vec<_> = {
            let p = self.doc.read(cx).pipeline().clone();
            host.actions(cx)
                .into_iter()
                .map(|a| {
                    let (host, p, id) = (host.clone(), p.clone(), a.id.clone());
                    Button::new(SharedString::from(format!("pipeline-tool-host-{}", a.id)))
                        .ghost()
                        .small()
                        .icon(Icon::new(a.icon))
                        .when(!vertical, |b| b.label(a.label.clone()))
                        .tooltip(a.tip.clone())
                        .disabled(!a.enabled)
                        .on_click(move |_, window, cx| host.act(&id, &p, window, cx))
                })
                .collect()
        };
        let dock = self.dock;
        let pill = div()
            .id("pipeline-toolbar-pill")
            .flex()
            .when(dock.vertical(), |d| d.flex_col())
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
            .children(recipe)
            .children(actions)
            .test_support();
        let bar = div().id("pipeline-toolbar").absolute().flex().when(moving, |d| d.opacity(0.));
        let bar = match dock {
            ToolbarDock::Top => bar.top_3().left_0().right_0().justify_center(),
            ToolbarDock::Bottom => bar.bottom(px(52.)).left_0().right_0().justify_center(),
            ToolbarDock::Left => bar.left_3().top_0().bottom_0().flex_col().justify_center(),
            ToolbarDock::Right => bar.right_3().top_0().bottom_0().flex_col().justify_center(),
        };
        bar.child(pill)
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
        let note = d.host().note(cx);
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
            .children(note.map(|(text, attention)| {
                div()
                    .flex_none()
                    .text_xs()
                    .text_color(if attention { color::warning() } else { color::text_muted() })
                    .child(text)
            }))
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
                Some(NodeState::Failed(why) | NodeState::Refused(why)) => Some((id.clone(), why.clone())),
                _ => None,
            })
            .collect();
        let validated = self.validated.clone();
        let log = d.host().log(cx);
        // Nothing written yet: one click writes the result at the end of the graph
        let write_last = d
            .pipeline()
            .outputs
            .is_empty()
            .then(|| crate::outputs::unwritten(d.pipeline(), d.catalog()).into_iter().next())
            .flatten()
            .map(|u| {
                let (doc, canvas) = (self.doc.clone(), self.canvas.downgrade());
                Button::new("pipeline-run-write-last")
                    .primary()
                    .xsmall()
                    .icon(Icon::new(IconName::LogOut))
                    .label(format!("Write {}", u.label))
                    .on_click(move |_, _, cx| crate::outputs::write(&doc, &canvas, &u, cx))
            });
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
            .children(
                log.into_iter()
                    .map(|l| div().text_xs().font_family(theme::fonts::MONO).text_color(color::text_muted()).child(l)),
            )
            .children(write_last.map(|b| h_flex().pt(px(4.)).child(b)))
    }
}

impl PipelineWorkspace {
    /// A side pane's frame: its header (title, hide button) over its body; floating over the
    /// canvas when the window is narrow.
    fn pane_frame(
        &self,
        id: &'static str,
        title: &'static str,
        width: f32,
        right: bool,
        body: AnyElement,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let narrow = self.narrow();
        let hide = Button::new(if right { "pipeline-inspector-close" } else { "pipeline-pane-close" })
            .ghost()
            .xsmall()
            .icon(Icon::new(if right { IconName::PanelRight } else { IconName::PanelLeft }))
            .tooltip(if right { "Hide the inspector" } else { "Hide the layers and recipes" })
            .on_click(cx.listener(move |this, _, _, cx| {
                if right {
                    this.inspector_open = false;
                } else {
                    this.pane_open = false;
                }
                cx.notify();
            }));
        v_flex()
            .id(id)
            .flex_none()
            .w(px(width))
            .h_full()
            .rounded(px(theme::RADIUS_LG))
            .overflow_hidden()
            .bg(color::panel())
            .when(narrow, |d| {
                d.absolute()
                    .top(px(theme::PANE_GAP))
                    .bottom(px(theme::PANE_GAP))
                    .h_auto()
                    .when(right, |d| d.right(px(theme::PANE_GAP)))
                    .when(!right, |d| d.left(px(theme::PANE_GAP)))
                    .border_1()
                    .border_color(color::border())
                    .shadow_lg()
                    .occlude()
            })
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
                            .child(title),
                    )
                    .child(hide),
            )
            .child(div().flex_1().min_h_0().child(body))
            .into_any_element()
    }
}

impl Render for PipelineWorkspace {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (inspector_open, pane_open) = (self.inspector_open, self.pane_open);
        let reopen_inspector = (!inspector_open).then(|| {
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
        let reopen_pane = (!pane_open).then(|| {
            div().absolute().top_3().left_3().occlude().child(
                Button::new("pipeline-pane-open")
                    .outline()
                    .small()
                    .icon(Icon::new(IconName::Layers))
                    .tooltip("Show the layers and recipes")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.pane_open = true;
                        cx.notify();
                    })),
            )
        });
        let pane = pane_open.then(|| {
            let body = self.pane.clone().into_any_element();
            self.pane_frame("pipeline-pane", "LAYERS", PANE_W, false, body, cx)
        });
        let inspector = inspector_open.then(|| {
            let body = self.inspector.clone().into_any_element();
            self.pane_frame("pipeline-inspector-pane", "INSPECTOR", INSPECTOR_W, true, body, cx)
        });
        let bounds = self.bounds.clone();
        let was_narrow = self.narrow();
        let me = cx.entity().downgrade();
        let measure = canvas(
            move |b, _, cx| {
                let before = bounds.replace(b);
                let narrow = |w: f32| w > 1.0 && w < NARROW_W;
                if narrow(before.size.width.as_f32()) != narrow(b.size.width.as_f32())
                    || narrow(b.size.width.as_f32()) != was_narrow
                {
                    let me = me.clone();
                    cx.defer(move |cx| {
                        let _ = me.update(cx, |_, cx| cx.notify());
                    });
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .size_full();
        h_flex()
            .id("pipeline-workspace")
            .relative()
            .size_full()
            .p(px(theme::PANE_GAP))
            .gap(px(theme::PANE_GAP))
            .bg(color::chrome())
            .child(measure)
            .children(pane)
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
                            .children(reopen_inspector)
                            .children(reopen_pane),
                    )
                    .when(self.run_open, |d| d.child(self.run_panel(cx))),
            )
            .children(inspector)
    }
}
