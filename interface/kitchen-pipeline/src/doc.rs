//! The app's part ([`PipelineHost`]) and the document every view of the pipeline edits
//! ([`PipelineDoc`]): the graph, its undo history, what the last run said of each node.

use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::{App, Context, EventEmitter, Hsla, RenderImage, SharedString, WeakEntity, Window};
use kitchen_contract::{Catalog, Pipeline, Problem, Type};

use crate::graph::{Graph, ItemId};

/// A source the app can add to the pipeline (an image's channel, a recording, the open table).
#[derive(Clone, Debug, PartialEq)]
pub struct SourceOption {
    /// The source's name in the pipeline (`table`, `dapi`).
    pub name: String,
    /// What the menu says ("Open table: Fisher's Iris").
    pub title: SharedString,
    /// What it carries.
    pub ty: Type,
}

/// What the last run said of a node.
#[derive(Clone, Debug, PartialEq)]
pub enum NodeState {
    /// Waiting for a worker.
    Queued,
    /// Running, with its progress (0–1) when known.
    Running(Option<f32>),
    /// Done in `ms`.
    Done {
        /// How long it took.
        ms: f64,
    },
    /// Taken from an earlier identical run.
    Reused,
    /// Failed, and why.
    Failed(String),
}

impl NodeState {
    /// Its word on the card.
    pub fn word(&self) -> String {
        match self {
            NodeState::Queued => "queued".into(),
            NodeState::Running(Some(p)) => format!("{:.0}%", p * 100.),
            NodeState::Running(None) => "running".into(),
            NodeState::Done { ms } if *ms >= 1000. => format!("{:.1} s", ms / 1000.),
            NodeState::Done { ms } => format!("{ms:.0} ms"),
            NodeState::Reused => "reused".into(),
            NodeState::Failed(_) => "failed".into(),
        }
    }
}

/// What a node's card shows under its title: its result.
#[derive(Clone)]
pub enum NodePreview {
    /// An image (a mask, a plot, a trace).
    Image(Arc<RenderImage>),
    /// A line of text ("150 rows · 5 columns", "F(2, 147) = 119.3, p < 0.0001").
    Text(SharedString),
}

/// What an app gives the Pipeline workspace: its operations, the sources it offers, how a run is
/// made, and the colours of its types. Everything else (the canvas, the inspector, the toolbar,
/// undo) is kitchen's.
pub trait PipelineHost: 'static {
    /// The app's operations (their ports and parameters draw the nodes and the inspector).
    fn catalog(&self, cx: &App) -> Arc<Catalog>;

    /// The sources a person can add now.
    fn sources(&self, _cx: &App) -> Vec<SourceOption> {
        Vec::new()
    }

    /// One line on what source `name` holds now ("Fisher's Iris · 150 rows").
    fn describe_source(&self, _name: &str, _ty: &Type, _cx: &App) -> Option<SharedString> {
        None
    }

    /// The app's name, on the canvas's title ("garnish pipeline").
    fn name(&self) -> SharedString {
        "Pipeline".into()
    }

    /// Whether node cards hold a preview (an image under the title, lucem's); otherwise they are
    /// compact, their result one line under the title (dsp-kitchen's, garnish's).
    fn previews(&self) -> bool {
        false
    }

    /// A type's colour: its ports and edges (default: a data colour picked by its name).
    fn type_color(&self, ty: &Type) -> Hsla {
        let h = ty.0.bytes().fold(0u32, |h, b| h.wrapping_mul(31).wrapping_add(b as u32));
        kitchen_ui::theme::data(h as usize % 6)
    }

    /// An operation family's icon.
    fn family_icon(&self, _family: &str) -> IconName {
        IconName::Workflow
    }

    /// Operations offered as one-click buttons in the inspector, by id.
    fn quick_ops(&self, _cx: &App) -> Vec<String> {
        Vec::new()
    }

    /// The run button's words ("Run", "Run on view").
    fn run_label(&self) -> SharedString {
        "Run".into()
    }

    /// Runs the pipeline; reports each node's state and preview back into `doc`
    /// ([`PipelineDoc::set_state`], [`PipelineDoc::set_preview`]).
    fn run(&self, pipeline: Pipeline, doc: WeakEntity<PipelineDoc>, window: &mut Window, cx: &mut App);

    /// Whether "Make recipe" is offered.
    fn makes_recipes(&self) -> bool {
        false
    }

    /// Saves the pipeline as a recipe.
    fn make_recipe(&self, _pipeline: &Pipeline, _window: &mut Window, _cx: &mut App) {}

    /// A double-click on an item (show a source or a result in the app's view).
    fn open(&self, _item: &ItemId, _window: &mut Window, _cx: &mut App) {}

    /// The pipeline changed (keep it in the project, a file).
    fn changed(&self, _pipeline: &Pipeline, _cx: &mut App) {}
}

/// What the document tells its views.
#[derive(Clone, Debug, PartialEq)]
pub enum DocEvent {
    /// The graph changed.
    Changed,
    /// A run's states or previews changed.
    Results,
}

/// The pipeline being edited, shared by the canvas, the inspector and the app.
pub struct PipelineDoc {
    host: Rc<dyn PipelineHost>,
    graph: Graph,
    catalog: Arc<Catalog>,
    undo: Vec<Pipeline>,
    redo: Vec<Pipeline>,
    states: HashMap<String, NodeState>,
    previews: HashMap<String, NodePreview>,
    status: Option<SharedString>,
}

impl EventEmitter<DocEvent> for PipelineDoc {}

/// Undo steps kept.
const HISTORY: usize = 200;

impl PipelineDoc {
    /// The document of `pipeline`, for `host`.
    pub fn new(host: Rc<dyn PipelineHost>, pipeline: Pipeline, cx: &mut Context<Self>) -> Self {
        let catalog = host.catalog(cx);
        Self {
            host,
            graph: Graph::new(pipeline),
            catalog,
            undo: Vec::new(),
            redo: Vec::new(),
            states: HashMap::new(),
            previews: HashMap::new(),
            status: None,
        }
    }

    /// The app's part.
    pub fn host(&self) -> &Rc<dyn PipelineHost> {
        &self.host
    }

    /// The graph.
    pub fn graph(&self) -> &Graph {
        &self.graph
    }

    /// The pipeline file.
    pub fn pipeline(&self) -> &Pipeline {
        &self.graph.pipeline
    }

    /// The operations.
    pub fn catalog(&self) -> &Arc<Catalog> {
        &self.catalog
    }

    /// Reads the app's operations again (a script was added, a plugin installed).
    pub fn refresh_catalog(&mut self, cx: &mut Context<Self>) {
        self.catalog = self.host.catalog(cx);
        cx.emit(DocEvent::Changed);
        cx.notify();
    }

    /// Replaces the pipeline (a file opened, a recipe applied); undo returns to the old one.
    pub fn replace(&mut self, pipeline: Pipeline, cx: &mut Context<Self>) {
        self.edit(cx, |g, _| {
            g.pipeline = pipeline;
            Ok(())
        });
    }

    /// Edits the graph; an error leaves it as it was and becomes the status line.
    pub fn edit<R>(
        &mut self,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut Graph, &Catalog) -> Result<R, String>,
    ) -> Option<R> {
        let before = self.graph.pipeline.clone();
        match f(&mut self.graph, &self.catalog) {
            Ok(r) => {
                if self.graph.pipeline != before {
                    self.undo.push(before);
                    if self.undo.len() > HISTORY {
                        self.undo.remove(0);
                    }
                    self.redo.clear();
                    self.status = None;
                    self.host.changed(&self.graph.pipeline, cx);
                    cx.emit(DocEvent::Changed);
                }
                cx.notify();
                Some(r)
            }
            Err(why) => {
                self.graph.pipeline = before;
                self.status = Some(why.into());
                cx.notify();
                None
            }
        }
    }

    /// Back one edit.
    pub fn undo(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(p) = self.undo.pop() else { return false };
        self.redo.push(std::mem::replace(&mut self.graph.pipeline, p));
        self.host.changed(&self.graph.pipeline, cx);
        cx.emit(DocEvent::Changed);
        cx.notify();
        true
    }

    /// Forward one edit.
    pub fn redo(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(p) = self.redo.pop() else { return false };
        self.undo.push(std::mem::replace(&mut self.graph.pipeline, p));
        self.host.changed(&self.graph.pipeline, cx);
        cx.emit(DocEvent::Changed);
        cx.notify();
        true
    }

    /// Whether there is something to undo.
    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    /// Whether there is something to redo.
    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// What the graph lacks to run (every problem at once), none when it can run.
    pub fn problems(&self) -> Vec<Problem> {
        self.graph.pipeline.check(&self.catalog).err().unwrap_or_default()
    }

    /// The last refusal or note ("table does not fit an input that takes stats").
    pub fn status(&self) -> Option<&SharedString> {
        self.status.as_ref()
    }

    /// Sets the status line.
    pub fn set_status(&mut self, s: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.status = Some(s.into());
        cx.notify();
    }

    /// Node `id`'s last run.
    pub fn state(&self, id: &str) -> Option<&NodeState> {
        self.states.get(id)
    }

    /// Sets node `id`'s state (the host, while it runs).
    pub fn set_state(&mut self, id: &str, state: NodeState, cx: &mut Context<Self>) {
        self.states.insert(id.to_string(), state);
        cx.emit(DocEvent::Results);
        cx.notify();
    }

    /// Node `id`'s preview.
    pub fn preview(&self, id: &str) -> Option<&NodePreview> {
        self.previews.get(id)
    }

    /// Sets node `id`'s preview (the host, after a run).
    pub fn set_preview(&mut self, id: &str, preview: NodePreview, cx: &mut Context<Self>) {
        self.previews.insert(id.to_string(), preview);
        cx.emit(DocEvent::Results);
        cx.notify();
    }

    /// Forgets every state and preview (before a new run).
    pub fn clear_results(&mut self, cx: &mut Context<Self>) {
        self.states.clear();
        self.previews.clear();
        cx.emit(DocEvent::Results);
        cx.notify();
    }

    /// Runs the pipeline through the host, when it can run.
    pub fn run(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let problems = self.problems();
        if let Some(p) = problems.first() {
            let more = if problems.len() > 1 { format!(" (and {} more)", problems.len() - 1) } else { String::new() };
            self.set_status(format!("Cannot run: {}{more}", p.message), cx);
            return;
        }
        self.clear_results(cx);
        for id in self.graph.pipeline.nodes.keys().cloned().collect::<Vec<_>>() {
            self.states.insert(id, NodeState::Queued);
        }
        self.status = Some("Running…".into());
        let (host, pipeline, me) = (self.host.clone(), self.graph.pipeline.clone(), cx.entity().downgrade());
        cx.defer_in(window, move |_, window, cx| host.run(pipeline, me, window, cx));
        cx.notify();
    }
}
