//! The Pipeline canvas (lucem's and dsp-kitchen's, made one): the graph on an infinite plane,
//! navigated as in Figma. The wheel (or a two-finger swipe) pans, Ctrl / Cmd + wheel zooms at the
//! pointer, Space + drag, Alt + drag or the middle button drags the plane, and a drag on empty
//! space selects with a rectangle.
//!
//! Items are cards: a source (what the app feeds in), an operation node, an output (what the
//! pipeline writes). Inputs are handles on the left, outputs on the right, coloured by type.
//! Dragging from an output onto an input connects them when the types fit (onto a card's body:
//! its first free input that fits); dragging an input off its edge disconnects it. Delete removes
//! the selection and reconnects around it where the types allow (Shift+Delete removes it alone).
//! Selecting one item lights its path, upstream and downstream; the rest fades. Each node shows
//! its last run (state, time) and its preview (an image or a line), as the app reports them;
//! while a node runs, dots flow along the edges into it (not with reduced motion). With
//! [`CardStyle::Params`] a card lists its operation's parameters: numbers dragged left or right to
//! step them, or clicked to type one; choices from a menu; switches.
//!
//! Hit testing is geometric (card rectangles and handle circles in canvas units), so the cards
//! are plain elements and the plane handles every pointer event.

use std::cell::Cell;
use std::collections::{BTreeSet, HashMap};
use std::rc::Rc;

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::{
    App, AppContext as _, Bounds, Context, Entity, EventEmitter, FocusHandle, Focusable as _, Hsla, Pixels,
    SharedString, Subscription, Window,
};
use kitchen_contract::{ParamKind, ParamValue, Type};
use kitchen_ui::param_editor::label_of;

use crate::doc::{CardStyle, DocEvent, PipelineDoc};
use crate::graph::{COLUMN, ItemId};
use crate::params::{CardRow, card_rows, parse_typed, shown_rows, stepped};

mod cards;
mod input;
mod render;

use render::snap;
pub use render::{DragGhost, flow_points};
/// A node card's size (canvas units); sources and outputs are only their title.
pub const NODE_W: f32 = 216.;
/// A node card's height with a preview.
pub const NODE_H: f32 = 136.;
/// A compact card's height (title and one line).
pub const COMPACT_H: f32 = 64.;
/// The title area of a card (handles sit in it); a source or an output is this tall.
pub const HEADER_H: f32 = 56.;
/// A row of an operation's parameters under a card's title ([`CardStyle::Params`]).
pub const PARAM_ROW: f32 = 28.;
/// Space under a card's last parameter row.
const PARAM_PAD: f32 = 8.;
/// From this zoom the rows are controls (dragged, typed, picked); a control keeps its size, so it
/// needs the row at about this scale.
const PARAM_CONTROLS_ZOOM: f32 = 0.85;
/// From this zoom the rows are shown (as text below [`PARAM_CONTROLS_ZOOM`]).
const PARAM_TEXT_ZOOM: f32 = 0.5;
/// Spacing and radius of the dots that flow into a running node (screen px at zoom 1).
const FLOW_STEP: f32 = 14.;
const FLOW_DOT: f32 = 2.;
const HANDLE_R: f32 = 5.;
const HANDLE_GRAB: f32 = 11.;
const GRID: f32 = 24.;
const SNAP: f32 = 8.;
const MIN_ZOOM: f32 = 0.2;
const MAX_ZOOM: f32 = 2.5;
const DRAG_SLOP: f32 = 3.;
const MAP_W: f32 = 200.;
const MAP_H: f32 = 128.;
/// How long the canvas stays still before its floating controls come back (ms).
const SETTLE_MS: u64 = 600;

/// An operation dragged from a menu or a list onto the canvas.
#[derive(Debug, Clone)]
pub struct OpDrag {
    /// What the ghost shows.
    pub label: SharedString,
    /// The operation's id.
    pub op: String,
}

#[derive(Debug, Clone)]
enum Drag {
    Pan {
        mouse: (f32, f32),
        pan: (f32, f32),
    },
    Items {
        mouse: (f32, f32),
        origins: Vec<(ItemId, f32, f32)>,
        moved: bool,
    },
    /// A new edge from an output, its loose end at the pointer (canvas-local px).
    Connect {
        from: (ItemId, usize),
        to: (f32, f32),
    },
    Marquee {
        a: (f32, f32),
        b: (f32, f32),
        additive: bool,
    },
}

/// What the canvas tells the workspace.
#[derive(Debug, Clone, PartialEq)]
pub enum CanvasEvent {
    /// The selection changed.
    SelectionChanged,
    /// The view started or stopped moving (pan, wheel, zoom): see [`GraphCanvas::moving`].
    Moving,
}

/// A handle: an item, and `Ok(port)` an output or `Err(port)` an input.
type Handle = (ItemId, Result<usize, usize>);

/// An edge as drawn: from, to, colour, lit, dimmed, flowing (into a running node).
type EdgeLine = ((f32, f32), (f32, f32), Hsla, bool, bool, bool);

/// A parameter row being typed in.
struct ParamEdit {
    node: String,
    name: String,
    kind: ParamKind,
    input: Entity<InputState>,
    _sub: Subscription,
}

/// The canvas.
pub struct GraphCanvas {
    doc: Entity<PipelineDoc>,
    /// Its focus (keys go to it).
    pub focus: FocusHandle,
    pan: (f32, f32),
    zoom: f32,
    selected: BTreeSet<ItemId>,
    drag: Option<Drag>,
    live: HashMap<ItemId, (f32, f32)>,
    space: bool,
    /// The hand tool: a drag pans.
    pub hand: bool,
    /// The dot grid.
    pub show_grid: bool,
    /// The minimap.
    pub show_minimap: bool,
    /// How cards look (the host's choice).
    style: CardStyle,
    /// The parameter row typed in now.
    editing: Option<ParamEdit>,
    bounds: Rc<Cell<Bounds<Pixels>>>,
    fit_pending: bool,
    moving: bool,
    settle: Option<gpui_kit::Task<()>>,
    _subs: Vec<Subscription>,
}

impl EventEmitter<CanvasEvent> for GraphCanvas {}

impl GraphCanvas {
    /// The canvas of `doc`.
    pub fn new(doc: Entity<PipelineDoc>, cx: &mut Context<Self>) -> Self {
        let subs = vec![cx.subscribe(&doc, |this, d, e: &DocEvent, cx| {
            if *e == DocEvent::Changed {
                let g = d.read(cx).graph().clone();
                let before = this.selected.len();
                this.selected.retain(|i| g.contains(i));
                if this.selected.len() != before {
                    cx.emit(CanvasEvent::SelectionChanged);
                }
            }
            cx.notify();
        })];
        let style = doc.read(cx).host().card_style();
        Self {
            style,
            editing: None,
            doc,
            focus: cx.focus_handle(),
            pan: (40.0, 40.0),
            zoom: 1.0,
            selected: BTreeSet::new(),
            drag: None,
            live: HashMap::new(),
            space: false,
            hand: false,
            show_grid: true,
            show_minimap: false,
            bounds: Rc::new(Cell::new(Bounds::default())),
            fit_pending: true,
            moving: false,
            settle: None,
            _subs: subs,
        }
    }

    /// The document.
    pub fn doc(&self) -> &Entity<PipelineDoc> {
        &self.doc
    }

    /// The zoom (1: canvas units are pixels).
    pub fn zoom(&self) -> f32 {
        self.zoom
    }

    /// The selection.
    pub fn selected(&self) -> &BTreeSet<ItemId> {
        &self.selected
    }

    /// The one selected item.
    pub fn single(&self) -> Option<&ItemId> {
        (self.selected.len() == 1).then(|| self.selected.iter().next()).flatten()
    }

    /// How cards look.
    pub fn style(&self) -> CardStyle {
        self.style
    }

    /// `item`'s card height (canvas units).
    fn height(&self, item: &ItemId, cx: &App) -> f32 {
        match (item, self.style) {
            (ItemId::Node(_), CardStyle::Preview) => NODE_H,
            (ItemId::Node(id), CardStyle::Params) => {
                let d = self.doc.read(cx);
                match d.graph().spec(id, d.catalog()).map(|s| s.params.len()).unwrap_or(0) {
                    0 => COMPACT_H,
                    n => COMPACT_H + shown_rows(n) as f32 * PARAM_ROW + PARAM_PAD,
                }
            }
            (ItemId::Node(_), CardStyle::Compact) => COMPACT_H,
            _ => HEADER_H,
        }
    }

    /// The rows of node `id`'s card: its op's parameters and their values now.
    fn rows(&self, id: &str, cx: &App) -> Vec<CardRow> {
        let d = self.doc.read(cx);
        let g = d.graph();
        match (g.spec(id, d.catalog()), g.pipeline.nodes.get(id)) {
            (Some(spec), Some(node)) => card_rows(&spec.params, &node.params),
            _ => Vec::new(),
        }
    }

    /// Sets parameter `name` of node `id` (one undo step).
    fn set_param(&mut self, id: &str, name: &str, value: ParamValue, cx: &mut Context<Self>) {
        let (id, name) = (id.to_string(), name.to_string());
        self.doc.update(cx, |d, cx| {
            d.edit(cx, |g, _| {
                g.set_param(&id, &name, Some(value));
                Ok(())
            })
        });
    }

    /// Steps number `name` of node `id` once in direction `dir`, from its value now (a fast drag
    /// steps several times before the card is drawn again).
    pub fn step_param(&mut self, id: &str, name: &str, dir: f32, cx: &mut Context<Self>) {
        let Some(row) = self.rows(id, cx).into_iter().find(|r| r.spec.name == name) else { return };
        if let Some(next) = stepped(&row.value, &row.spec.kind, dir) {
            self.set_param(id, name, next, cx);
        }
    }

    /// Types parameter `row` of node `id`: a text field in its place, focused.
    fn begin_edit(&mut self, id: &str, row: &CardRow, window: &mut Window, cx: &mut Context<Self>) {
        let text = match &row.value {
            ParamValue::Number(v) => kitchen_ui::param_editor::trim_number(*v),
            other => crate::params::shown(other, &ParamKind::Text),
        };
        let input = cx.new(|cx| InputState::new(window, cx).default_value(text));
        let sub = cx.subscribe(&input, |c, _, e: &InputEvent, cx| {
            if matches!(e, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                c.commit_edit(cx);
            }
        });
        let focus = input.read(cx).focus_handle(cx);
        window.focus(&focus, cx);
        self.editing = Some(ParamEdit {
            node: id.to_string(),
            name: row.spec.name.clone(),
            kind: row.spec.kind.clone(),
            input,
            _sub: sub,
        });
        cx.notify();
    }

    /// Applies the value typed (one that does not fit its parameter is dropped, said in the status
    /// line).
    fn commit_edit(&mut self, cx: &mut Context<Self>) {
        let Some(e) = self.editing.take() else { return };
        let text = e.input.read(cx).value().to_string();
        match parse_typed(&text, &e.kind) {
            Ok(v) => self.set_param(&e.node, &e.name, v, cx),
            Err(why) => self.doc.update(cx, |d, cx| d.set_status(format!("{}: {why}", label_of(&e.name)), cx)),
        }
        cx.notify();
    }

    fn pos(&self, item: &ItemId, cx: &App) -> (f32, f32) {
        if let Some(p) = self.live.get(item) {
            return *p;
        }
        let d = self.doc.read(cx);
        d.graph().position(item, d.catalog())
    }

    fn local(&self, p: gpui_kit::Point<Pixels>) -> (f32, f32) {
        let o = self.bounds.get().origin;
        ((p.x - o.x).as_f32(), (p.y - o.y).as_f32())
    }

    fn world(&self, (x, y): (f32, f32)) -> (f32, f32) {
        ((x - self.pan.0) / self.zoom, (y - self.pan.1) / self.zoom)
    }

    fn screen(&self, (x, y): (f32, f32)) -> (f32, f32) {
        (x * self.zoom + self.pan.0, y * self.zoom + self.pan.1)
    }

    /// The y of port `port` of `n` on a side (canvas units from the card's top): in the title area.
    fn port_y(port: usize, n: usize) -> f32 {
        if n <= 1 { HEADER_H / 2.0 } else { 14.0 + port as f32 * ((HEADER_H - 20.0) / (n - 1) as f32).min(22.0) }
    }

    fn item_at(&self, p: (f32, f32), cx: &App) -> Option<ItemId> {
        let items = self.doc.read(cx).graph().items();
        items.into_iter().rev().find(|i| {
            let (x, y) = self.pos(i, cx);
            p.0 >= x && p.0 <= x + NODE_W && p.1 >= y && p.1 <= y + self.height(i, cx)
        })
    }

    fn handle_at(&self, p: (f32, f32), cx: &App) -> Option<Handle> {
        let grab = HANDLE_GRAB / self.zoom;
        let d = self.doc.read(cx);
        let (g, c) = (d.graph(), d.catalog());
        g.items().into_iter().rev().find_map(|i| {
            let (x, y) = self.pos(&i, cx);
            let near = |hx: f32, hy: f32| (p.0 - hx).hypot(p.1 - hy) <= grab;
            let outs = g.outputs(&i, c).len();
            if let Some(o) = (0..outs).find(|&o| near(x + NODE_W, y + Self::port_y(o, outs))) {
                return Some((i, Ok(o)));
            }
            let ins = g.inputs(&i, c).len();
            (0..ins).find(|&k| near(x, y + Self::port_y(k, ins))).map(|k| (i.clone(), Err(k)))
        })
    }

    /// Selects `items`.
    pub fn select(&mut self, items: impl IntoIterator<Item = ItemId>, cx: &mut Context<Self>) {
        self.selected = items.into_iter().collect();
        cx.emit(CanvasEvent::SelectionChanged);
        cx.notify();
    }

    // ------------------------------------------------------------------------
    // View
    // ------------------------------------------------------------------------

    /// Whether the view is moving (pan, wheel, zoom): floating controls step aside meanwhile.
    pub fn moving(&self) -> bool {
        self.moving
    }

    fn note_motion(&mut self, cx: &mut Context<Self>) {
        if !self.moving {
            self.moving = true;
            cx.emit(CanvasEvent::Moving);
        }
        self.settle = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(std::time::Duration::from_millis(SETTLE_MS)).await;
            let _ = this.update(cx, |c, cx| {
                c.moving = false;
                c.settle = None;
                cx.emit(CanvasEvent::Moving);
                cx.notify();
            });
        }));
    }

    /// Zooms by `factor` around `anchor` (canvas-local px; the centre when `None`).
    pub fn zoom_by(&mut self, factor: f32, anchor: Option<(f32, f32)>, cx: &mut Context<Self>) {
        self.note_motion(cx);
        let b = self.bounds.get().size;
        let anchor = anchor.unwrap_or((b.width.as_f32() / 2.0, b.height.as_f32() / 2.0));
        let w = self.world(anchor);
        self.zoom = (self.zoom * factor).clamp(MIN_ZOOM, MAX_ZOOM);
        self.pan = (anchor.0 - w.0 * self.zoom, anchor.1 - w.1 * self.zoom);
        cx.notify();
    }

    /// Zooms to `zoom`.
    pub fn zoom_to(&mut self, zoom: f32, cx: &mut Context<Self>) {
        self.zoom_by(zoom / self.zoom, None, cx);
    }

    fn extent(&self, cx: &App) -> Option<(f32, f32, f32, f32)> {
        let items = self.doc.read(cx).graph().items();
        let mut it = items.iter().map(|i| {
            let (x, y) = self.pos(i, cx);
            (x, y, x + NODE_W, y + self.height(i, cx))
        });
        let first = it.next()?;
        Some(it.fold(first, |(a, b, c, d), (x0, y0, x1, y1)| (a.min(x0), b.min(y0), c.max(x1), d.max(y1))))
    }

    /// Shows the whole graph.
    pub fn fit(&mut self, cx: &mut Context<Self>) {
        let b = self.bounds.get().size;
        let (w, h) = (b.width.as_f32(), b.height.as_f32());
        if w < 10.0 || h < 10.0 {
            self.fit_pending = true;
            return;
        }
        self.fit_pending = false;
        let Some((x0, y0, x1, y1)) = self.extent(cx) else {
            self.zoom = 1.0;
            self.pan = (40.0, 40.0);
            cx.notify();
            return;
        };
        let pad = 120.0;
        self.zoom = ((w - pad) / (x1 - x0).max(1.0)).min((h - pad) / (y1 - y0).max(1.0)).clamp(MIN_ZOOM, 1.2);
        self.pan = (w / 2.0 - (x0 + x1) / 2.0 * self.zoom, h / 2.0 - (y0 + y1) / 2.0 * self.zoom);
        cx.notify();
    }

    fn centre_on(&mut self, p: (f32, f32), cx: &mut Context<Self>) {
        let b = self.bounds.get().size;
        self.pan = (b.width.as_f32() / 2.0 - p.0 * self.zoom, b.height.as_f32() / 2.0 - p.1 * self.zoom);
        cx.notify();
    }

    fn new_place(&self, cx: &App) -> (f32, f32) {
        if let Some(i) = self.single() {
            let (x, y) = self.pos(i, cx);
            return (x + COLUMN, y);
        }
        let b = self.bounds.get().size;
        let (x, y) = self.world((b.width.as_f32() / 2.0, b.height.as_f32() / 2.0));
        (snap(x - NODE_W / 2.0), snap(y - NODE_H / 2.0))
    }

    // ------------------------------------------------------------------------
    // Editing
    // ------------------------------------------------------------------------

    /// Adds operation `op` at `at` (default: after the selected item, fed by it when it fits).
    pub fn add_op(&mut self, op: &str, at: Option<(f32, f32)>, cx: &mut Context<Self>) {
        let after = if at.is_none() { self.single().cloned() } else { None };
        let place = at.unwrap_or_else(|| self.new_place(cx));
        let op = op.to_string();
        let added = self.doc.update(cx, |d, cx| {
            d.edit(cx, |g, c| {
                let spec = c.get(&op).ok_or_else(|| format!("no operation {op}"))?;
                g.settle_positions(c);
                let id = ItemId::Node(g.add_node(spec, place));
                if let Some(a) = after {
                    let outs = g.outputs(&a, c).len();
                    if let Some((o, port)) = (0..outs).find_map(|o| g.port_for((&a, o), &id, c).map(|p| (o, p))) {
                        let _ = g.connect((&a, o), (&id, port), c);
                    }
                }
                Ok(id)
            })
        });
        if let Some(id) = added {
            self.select([id], cx);
        }
    }

    /// Adds a source `name` of `ty` (left of the graph, or at `at`).
    pub fn add_source(&mut self, name: &str, ty: Type, at: Option<(f32, f32)>, cx: &mut Context<Self>) {
        let place = at.unwrap_or_else(|| {
            let (x0, y0, _, y1) = self.extent(cx).unwrap_or((COLUMN, 0., 0., 0.));
            (x0 - COLUMN, if y1 > y0 { y1 + 24. } else { y0 })
        });
        let name = name.to_string();
        let added = self.doc.update(cx, |d, cx| {
            d.edit(cx, |g, c| {
                g.settle_positions(c);
                Ok(ItemId::Source(g.add_source(&name, ty, place)))
            })
        });
        if let Some(id) = added {
            self.select([id], cx);
        }
    }

    /// Writes the selected item's first output as an output of the pipeline.
    pub fn add_output_for_selected(&mut self, cx: &mut Context<Self>) {
        let Some(item) = self.single().cloned() else { return };
        let added = self.doc.update(cx, |d, cx| {
            d.edit(cx, |g, c| {
                g.settle_positions(c);
                g.add_output(&item, 0, c)
                    .map(ItemId::Output)
                    .ok_or_else(|| "this item has no output to write".to_string())
            })
        });
        if let Some(id) = added {
            self.select([id], cx);
        }
    }

    /// Deletes the selection; `bridge`: reconnects around each removed node where types allow.
    pub fn delete_selected(&mut self, bridge: bool, cx: &mut Context<Self>) {
        if self.selected.is_empty() {
            return;
        }
        let items: Vec<ItemId> = self.selected.iter().cloned().collect();
        self.doc.update(cx, |d, cx| {
            d.edit(cx, |g, c| {
                g.settle_positions(c);
                for i in &items {
                    if bridge { g.remove_bridging(i, c) } else { g.remove(i) }
                }
                Ok(())
            })
        });
        self.select([], cx);
    }

    /// Duplicates the selected nodes (and the edges between them), a little down and right.
    pub fn duplicate_selected(&mut self, cx: &mut Context<Self>) {
        let items: Vec<ItemId> = self.selected.iter().filter(|i| matches!(i, ItemId::Node(_))).cloned().collect();
        let copies = self.doc.update(cx, |d, cx| {
            d.edit(cx, |g, c| {
                g.settle_positions(c);
                let mut map: HashMap<ItemId, ItemId> = HashMap::new();
                for i in &items {
                    let ItemId::Node(id) = i else { continue };
                    let Some(node) = g.pipeline.nodes.get(id).cloned() else { continue };
                    let (x, y) = g.position(i, c);
                    let new = g.fresh_id(id);
                    let mut n = node;
                    n.at = Some([x + 32., y + 32.]);
                    g.pipeline.nodes.insert(new.clone(), n);
                    map.insert(i.clone(), ItemId::Node(new));
                }
                for (from, to) in g.links(c) {
                    if let (Some(a), Some(b)) = (map.get(&from.0), map.get(&to.0)) {
                        let _ = g.connect((a, from.1), (b, to.1), c);
                    }
                }
                Ok(map.into_values().collect::<Vec<_>>())
            })
        });
        if let Some(c) = copies {
            self.select(c, cx);
        }
    }

    /// Selects `item` and brings it to the middle.
    pub fn reveal(&mut self, item: &ItemId, cx: &mut Context<Self>) {
        let (x, y) = self.pos(item, cx);
        self.centre_on((x + NODE_W / 2.0, y + self.height(item, cx) / 2.0), cx);
        self.select([item.clone()], cx);
    }

    /// Selects everything.
    pub fn select_all(&mut self, cx: &mut Context<Self>) {
        let all = self.doc.read(cx).graph().items();
        self.select(all, cx);
    }

    fn open(&mut self, item: &ItemId, window: &mut Window, cx: &mut Context<Self>) {
        let host = self.doc.read(cx).host().clone();
        host.open(item, window, cx);
    }
}
