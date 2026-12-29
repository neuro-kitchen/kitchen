//! The Pipeline workspace on a dsp-kitchen-shaped catalog: band-pass, notch, CAR, remap and
//! crossings over a `signal`, a view output and a written output, so every lift dsp-kitchen needs
//! shows here before dsp-kitchen switches to kitchen's canvas: parameter rows on the cards, data
//! flowing into a running node, the Layers and Recipes pane, presets, a custom parameter editor,
//! op links and explainer, the tool bar's dock and the narrow-window rule, shown and written
//! outputs. `cargo run -p kitchen-pipeline --example pipeline-gallery`; the tests open the same
//! window.

#![allow(dead_code)]

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::TestSupportExt as _;
use gpui_kit::assets::IconName;
use gpui_kit::{
    AnyView, AnyWindowHandle, App, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, SharedString, Styled as _, WeakEntity, Window, WindowOptions, div,
};
use kitchen_contract::{
    Catalog, Edge, Endpoint, Margin, Node, OpSource, OpSpec, ParamSpec, ParamValue, Pipeline, PortSpec, Type,
};
use kitchen_pipeline::{
    CardStyle, HostAction, NodeState, OpHelp, OpLink, PipelineDoc, PipelineHost, PipelineWorkspace, Preset,
    RecipeEntry, RecipeOrigin, SourceOption,
};
use kitchen_shell::{Registry, Shell, ShellSpec, WorkspaceSpec};
use kitchen_ui::theme::color;

/// The type every op of the fixture reads and writes.
pub const SIGNAL: &str = "signal";
/// The type crossings give.
pub const EVENTS: &str = "events";

/// The fixture catalog: dsp-kitchen's most used operations, as contract ops.
pub fn catalog() -> Catalog {
    let mut c = Catalog::new([Type::new(SIGNAL), Type::new(EVENTS)]);
    let signal_op = |id: &str, title: &str, family: &str| {
        OpSpec::new(id, title)
            .family(family)
            .input(PortSpec::new("signal", SIGNAL))
            .output(PortSpec::new("signal", SIGNAL))
    };
    let ops = [
        signal_op("dspk:bandpass", "Band-pass", "Filters")
            .summary("IIR band-pass, zero phase")
            .param(ParamSpec::number("low", 300.0).range(0.0, 20_000.0).unit("Hz").hint("Lower cutoff"))
            .param(ParamSpec::number("high", 6000.0).range(0.0, 20_000.0).unit("Hz").hint("Upper cutoff"))
            .param(ParamSpec::integer("order", 5).range(1.0, 10.0))
            .param(ParamSpec::choice("design", &["butterworth", "bessel", "chebyshev"]))
            .param(ParamSpec::switch("zero_phase", true))
            .margin(Margin::time(2048, 2048)),
        signal_op("dspk:notch", "Notch", "Filters")
            .summary("Removes line noise")
            .param(ParamSpec::number("frequency", 60.0).range(1.0, 1000.0).unit("Hz"))
            .param(ParamSpec::number("q", 30.0).range(1.0, 100.0)),
        signal_op("dspk:car", "Common average", "Referencing").summary("Subtracts the mean over channels"),
        signal_op("dspk:remap", "Remap channels", "Channels")
            .summary("Reorders, drops and renames channels")
            .param(ParamSpec::text("channels", "0-31").hint("Edited in the channel table")),
        OpSpec::new("dspk:crossings", "Crossings")
            .family("Detection")
            .summary("Events where the signal crosses a threshold")
            .input(PortSpec::new("signal", SIGNAL))
            .output(PortSpec::new("events", EVENTS))
            .param(ParamSpec::number("threshold", -4.5).range(-20.0, 20.0).hint("In noise units"))
            .param(ParamSpec::choice("direction", &["negative", "positive", "both"])),
    ];
    for op in ops {
        c.add(op).unwrap();
    }
    let mut recipe = signal_op("recipe:spikes", "Spikes", "Recipes").summary("Band-pass 300–6000 Hz, CAR");
    recipe.source = OpSource::Recipe { hash: "sha256:gallery".into() };
    c.add(recipe).unwrap();
    c
}

/// The fixture pipeline: a recording, band-pass, notch, CAR, crossings; a view of the CAR and the
/// crossings written.
pub fn chain() -> Pipeline {
    let mut p = Pipeline::new("dspk");
    p.sources.insert("recording".into(), Type::new(SIGNAL));
    let mut prev = Endpoint::source("recording");
    for (id, op, at) in [
        ("bandpass", "dspk:bandpass", [260., 0.]),
        ("notch", "dspk:notch", [520., 0.]),
        ("car", "dspk:car", [780., 0.]),
    ] {
        let mut n = Node::new(op);
        n.at = Some(at);
        p.nodes.insert(id.into(), n);
        p.edges.push(Edge(prev, Endpoint::port(id, "signal")));
        prev = Endpoint::port(id, "signal");
    }
    let mut x = Node::new("dspk:crossings");
    x.at = Some([1040., 0.]);
    p.nodes.insert("crossings".into(), x);
    p.edges.push(Edge(prev.clone(), Endpoint::port("crossings", "signal")));
    p.outputs.insert("view:traces".into(), prev);
    p.outputs.insert("spikes".into(), Endpoint::port("crossings", "events"));
    p
}

/// The channel table dsp-kitchen draws for `channels`: here a stand-in that says which node it
/// edits.
pub struct ChannelTable {
    node: String,
}

impl Render for ChannelTable {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .id(SharedString::from(format!("channel-table-{}", self.node)))
            .p_2()
            .rounded_md()
            .border_1()
            .border_color(color::border())
            .text_xs()
            .child(format!("Channel table of {} (the app's own editor)", self.node))
            .test_support()
    }
}

/// The fixture host: every new [`PipelineHost`] method answered.
#[derive(Default)]
pub struct DspkLike {
    /// The channel tables made, one per node.
    tables: RefCell<HashMap<String, Entity<ChannelTable>>>,
    /// Runs asked for.
    pub runs: RefCell<usize>,
}

/// "Send to devices" clicks (the fixture's tool bar action).
pub static SENT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

impl PipelineHost for DspkLike {
    fn catalog(&self, _cx: &App) -> Arc<Catalog> {
        Arc::new(catalog())
    }

    fn sources(&self, _cx: &App) -> Vec<SourceOption> {
        vec![SourceOption { name: "recording".into(), title: "The open recording".into(), ty: Type::new(SIGNAL) }]
    }

    fn describe_source(&self, _name: &str, _ty: &Type, _cx: &App) -> Option<SharedString> {
        Some("32 ch · 24.4 kHz · 47 min".into())
    }

    fn name(&self) -> SharedString {
        "dsp-kitchen".into()
    }

    fn card_style(&self) -> CardStyle {
        CardStyle::Params
    }

    fn family_icon(&self, family: &str) -> IconName {
        match family {
            "Filters" => IconName::AudioWaveform,
            "Detection" => IconName::Zap,
            _ => IconName::Workflow,
        }
    }

    fn quick_ops(&self, _cx: &App) -> Vec<String> {
        ["dspk:bandpass", "dspk:notch", "dspk:car"].map(String::from).to_vec()
    }

    fn recipes(&self, _cx: &App) -> Vec<RecipeEntry> {
        vec![
            RecipeEntry::new("recipe:spikes", "Spikes", "Band-pass 300–6000 Hz, notch, CAR", RecipeOrigin::BuiltIn)
                .version(1)
                .labels(["filter", "reference", "ephys"]),
        ]
    }

    fn recipes_place(&self, _cx: &App) -> Option<SharedString> {
        Some("~/.local/share/gallery/recipes".into())
    }

    fn makes_recipes(&self) -> bool {
        true
    }

    fn actions(&self, _cx: &App) -> Vec<HostAction> {
        vec![HostAction {
            id: "send".into(),
            label: "Send to devices".into(),
            icon: IconName::Send,
            tip: "Send the chain to the devices (a revision while recording)".into(),
            enabled: true,
        }]
    }

    fn act(&self, id: &str, _pipeline: &Pipeline, _window: &mut Window, _cx: &mut App) {
        if id == "send" {
            SENT.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        }
    }

    fn note(&self, _cx: &App) -> Option<(SharedString, bool)> {
        Some(("1 change not sent".into(), true))
    }

    fn log(&self, _cx: &App) -> Vec<SharedString> {
        vec!["ephys-01: chain warm".into(), "ephys-01: recording run_1".into()]
    }

    fn presets(&self, op: &str, _cx: &App) -> Vec<Preset> {
        if op != "dspk:bandpass" {
            return Vec::new();
        }
        let p = |name: &str, low: f64, high: f64| Preset {
            name: name.to_string().into(),
            params: BTreeMap::from([
                ("low".to_string(), ParamValue::Number(low)),
                ("high".to_string(), ParamValue::Number(high)),
            ]),
        };
        vec![
            p("Spikes", 300.0, 6000.0),
            p("LFP", 1.0, 300.0),
            p("band-pass 250–7500 Hz (Butterworth 3), the long name", 250.0, 7500.0),
        ]
    }

    fn param_editor(
        &self,
        node: &str,
        param: &ParamSpec,
        _doc: &Entity<PipelineDoc>,
        _window: &mut Window,
        cx: &mut App,
    ) -> Option<AnyView> {
        if param.name != "channels" {
            return None;
        }
        let view = self
            .tables
            .borrow_mut()
            .entry(node.to_string())
            .or_insert_with(|| cx.new(|_| ChannelTable { node: node.to_string() }))
            .clone();
        Some(view.into())
    }

    fn op_help(&self, op: &str) -> Option<OpHelp> {
        let page = op.strip_prefix("dspk:")?;
        Some(OpHelp {
            explainer: Some(format!("# {page}\n\nWhat **{page}** does, and when to use it.")),
            links: vec![
                OpLink::docs(format!("https://neuro-kitchen.github.io/dsp-kitchen/operations/#{page}")),
                OpLink::source(format!(
                    "https://github.com/neuro-kitchen/dsp-kitchen/blob/main/lib/dspk-ops/src/{page}.rs"
                )),
                OpLink::kernel(format!(
                    "https://github.com/neuro-kitchen/dsp-kitchen/blob/main/lib/dspk-ops/src/kernels/{page}.rs"
                )),
            ],
        })
    }

    fn run(&self, pipeline: Pipeline, doc: WeakEntity<PipelineDoc>, _window: &mut Window, cx: &mut App) {
        *self.runs.borrow_mut() += 1;
        // The first node runs (dots flow into it), the others are queued
        let _ = doc.update(cx, |d, cx| {
            for (k, id) in pipeline.nodes.keys().enumerate() {
                d.set_state(id, if k == 0 { NodeState::Running(Some(0.4)) } else { NodeState::Queued }, cx);
            }
            d.set_status("Running on the CPU (the gallery runs nothing)", cx);
        });
    }
}

/// The workspace over the fixture, its commands registered.
pub fn workspace(
    registry: &Registry,
    host: Rc<DspkLike>,
    window: &mut Window,
    cx: &mut App,
) -> Entity<PipelineWorkspace> {
    let ws = cx.new(|cx| PipelineWorkspace::new(host, chain(), window, cx));
    PipelineWorkspace::register(ws.downgrade(), registry);
    ws
}

/// The workspace in the shared frame, in a window.
#[allow(clippy::type_complexity)]
pub fn open(
    options: WindowOptions,
    cx: &mut App,
) -> gpui_kit::Task<gpui_kit::Result<(AnyWindowHandle, Entity<Shell>, Entity<PipelineWorkspace>, Registry, Rc<DspkLike>)>>
{
    let registry = Registry::new(Vec::new());
    let host = Rc::new(DspkLike::default());
    let (r, h) = (registry.clone(), host.clone());
    let build = move |window: &mut Window, cx: &mut App| {
        let (registry, host) = (r, h);
        let pipeline = workspace(&registry, host.clone(), window, cx);
        let spec = ShellSpec::new(
            "dspk-like",
            registry.clone(),
            vec![
                WorkspaceSpec::new("explore", "Explore", IconName::Map, cx.new(|_| Empty)),
                WorkspaceSpec::pipeline(pipeline.clone()).menus(PipelineWorkspace::menu_specs()),
            ],
        );
        (cx.new(|cx| Shell::new(spec, window, cx)), pipeline)
    };
    kitchen_ui::window::open(options, cx, build, move |window, shell, ws, _| (window, shell, ws, registry, host))
}

/// The app's own view, empty here.
pub struct Empty;

impl Render for Empty {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().child("Explore (the app's view)")
    }
}

fn main() {
    use gpui_kit::{Bounds, TitlebarOptions, WindowBounds, px, size};
    use kitchen_ui::icons::AppAssets;
    use kitchen_ui::theme::{self, Look, Palette};

    let light = std::env::args().any(|a| a == "--light");
    gpui_kit::application().with_assets(AppAssets::new().all_icons()).run(move |cx| {
        gpui_kit::init(cx);
        theme::use_look(Look::new(Palette::LIME).with_dark(!light), cx);
        cx.on_window_closed(|cx, _| cx.quit()).detach();
        let options = WindowOptions {
            titlebar: Some(TitlebarOptions { title: Some("kitchen-pipeline gallery".into()), ..Default::default() }),
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, size(px(1280.), px(800.)), cx))),
            ..Default::default()
        };
        let opening = open(options, cx);
        cx.spawn(async move |cx| -> gpui_kit::Result<()> {
            let (_, shell, _, registry, _) = opening.await?;
            cx.update(|cx| {
                for b in registry.bind_keys(None, cx) {
                    eprintln!("key not bound: {b}");
                }
                shell.update(cx, |s, cx| s.set_workspace("pipeline", cx));
            });
            Ok(())
        })
        .detach();
        cx.activate(true);
    });
}
