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

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, Selectable as _, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::TestSupportExt as _;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenu, PopupMenuItem};
use gpui_kit::{
    AnyElement, App, AppContext as _, Bounds, Context, Entity, EventEmitter, FocusHandle, Focusable as _, FontWeight,
    Hsla, InteractiveElement as _, IntoElement, KeyDownEvent, KeyUpEvent, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, ObjectFit, ParentElement as _, PathBuilder, Pixels, Render, ScrollEvent, SharedString,
    StatefulInteractiveElement as _, Styled as _, StyledImage as _, Subscription, WeakEntity, Window, canvas, div,
    fill, img, point, px, size,
};
use kitchen_contract::{ParamKind, ParamValue, Type};
use kitchen_ui::param_editor::label_of;
use kitchen_ui::theme::{self, color, fonts};
use kitchen_ui::widgets::{icon_button, scrub_field, scrub_label};

use crate::doc::{CardStyle, DocEvent, NodePreview, NodeState, PipelineDoc};
use crate::graph::{COLUMN, ItemId};
use crate::params::{CardRow, ROWS_MAX, card_rows, parse_typed, shown_rows, stepped};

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
        self.editing =
            Some(ParamEdit { node: id.to_string(), name: row.spec.name.clone(), kind: row.spec.kind.clone(), input, _sub: sub });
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

    // ------------------------------------------------------------------------
    // Input
    // ------------------------------------------------------------------------

    fn on_down(&mut self, e: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        let local = self.local(e.position);
        if e.button == MouseButton::Middle || self.space || self.hand || e.modifiers.alt {
            self.drag = Some(Drag::Pan { mouse: local, pan: self.pan });
            return;
        }
        let p = self.world(local);
        let additive = e.modifiers.shift || e.modifiers.control || e.modifiers.platform;
        if let Some((item, port)) = self.handle_at(p, cx) {
            match port {
                Ok(o) => {
                    self.drag = Some(Drag::Connect { from: (item, o), to: local });
                    return;
                }
                Err(k) => {
                    // Pull an input off its edge: the edge follows the pointer from its source
                    let from = {
                        let d = self.doc.read(cx);
                        d.graph().feed(&item, k, d.catalog()).and_then(|e| d.graph().from_endpoint(&e, d.catalog()))
                    };
                    if let Some(from) = from {
                        self.doc.update(cx, |d, cx| {
                            d.edit(cx, |g, c| {
                                g.disconnect(&item, k, c);
                                Ok(())
                            })
                        });
                        self.drag = Some(Drag::Connect { from, to: local });
                        return;
                    }
                }
            }
        }
        if let Some(item) = self.item_at(p, cx) {
            if e.click_count == 2 {
                self.open(&item, window, cx);
                return;
            }
            if additive {
                let mut s = self.selected.clone();
                if !s.remove(&item) {
                    s.insert(item.clone());
                }
                self.select(s, cx);
            } else if !self.selected.contains(&item) {
                self.select([item.clone()], cx);
            }
            let origins = self.selected.iter().map(|i| {
                let (x, y) = self.pos(i, cx);
                (i.clone(), x, y)
            });
            self.drag = Some(Drag::Items { mouse: local, origins: origins.collect(), moved: false });
            return;
        }
        if !additive && !self.selected.is_empty() {
            self.select([], cx);
        }
        self.drag = Some(Drag::Marquee { a: local, b: local, additive });
    }

    fn on_move(&mut self, e: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        if e.pressed_button.is_none() {
            if self.drag.take().is_some() {
                self.live.clear();
                cx.notify();
            }
            return;
        }
        let local = self.local(e.position);
        let zoom = self.zoom;
        let mut panned = false;
        match &mut self.drag {
            Some(Drag::Pan { mouse, pan }) => {
                self.pan = (pan.0 + local.0 - mouse.0, pan.1 + local.1 - mouse.1);
                panned = true;
            }
            Some(Drag::Items { mouse, origins, moved }) => {
                let (dx, dy) = (local.0 - mouse.0, local.1 - mouse.1);
                if !*moved && dx.hypot(dy) < DRAG_SLOP {
                    return;
                }
                *moved = true;
                self.live =
                    origins.iter().map(|(i, x, y)| (i.clone(), (snap(x + dx / zoom), snap(y + dy / zoom)))).collect();
            }
            Some(Drag::Connect { to, .. }) => *to = local,
            Some(Drag::Marquee { b, .. }) => *b = local,
            None => return,
        }
        if panned {
            self.note_motion(cx);
        }
        cx.notify();
    }

    fn on_up(&mut self, e: &MouseUpEvent, _: &mut Window, cx: &mut Context<Self>) {
        let Some(drag) = self.drag.take() else { return };
        match drag {
            Drag::Pan { .. } => {}
            Drag::Items { moved, .. } => {
                if moved {
                    let moves: Vec<(ItemId, (f32, f32))> = self.live.iter().map(|(i, p)| (i.clone(), *p)).collect();
                    self.doc.update(cx, |d, cx| {
                        d.edit(cx, |g, c| {
                            g.settle_positions(c);
                            for (i, p) in &moves {
                                g.set_position(i, *p);
                            }
                            Ok(())
                        })
                    });
                }
            }
            Drag::Connect { from, .. } => {
                let p = self.world(self.local(e.position));
                let target = match self.handle_at(p, cx) {
                    Some((i, Err(k))) => Some((i, Some(k))),
                    _ => self.item_at(p, cx).map(|i| (i, None)),
                };
                if let Some((to, port)) = target.filter(|(t, _)| *t != from.0) {
                    let done = self.doc.update(cx, |d, cx| {
                        d.edit(cx, |g, c| {
                            let port = port
                                .or_else(|| g.port_for((&from.0, from.1), &to, c))
                                .ok_or_else(|| format!("{}'s output fits no input of {}", from.0.name(), to.name()))?;
                            g.connect((&from.0, from.1), (&to, port), c)
                        })
                    });
                    if done.is_some() {
                        self.select([to], cx);
                    }
                }
            }
            Drag::Marquee { a, b, additive } => {
                let (wa, wb) = (self.world(a), self.world(b));
                let (x0, x1, y0, y1) = (wa.0.min(wb.0), wa.0.max(wb.0), wa.1.min(wb.1), wa.1.max(wb.1));
                if (x1 - x0) * self.zoom > 2.0 || (y1 - y0) * self.zoom > 2.0 {
                    let items = self.doc.read(cx).graph().items();
                    let hit: Vec<ItemId> = items
                        .into_iter()
                        .filter(|i| {
                            let (x, y) = self.pos(i, cx);
                            x < x1 && x + NODE_W > x0 && y < y1 && y + self.height(i, cx) > y0
                        })
                        .collect();
                    let mut s = if additive { self.selected.clone() } else { BTreeSet::new() };
                    s.extend(hit);
                    self.select(s, cx);
                }
            }
        }
        self.live.clear();
        cx.notify();
    }

    fn on_wheel(&mut self, e: &ScrollEvent, _: &mut Window, cx: &mut Context<Self>) {
        let d = e.delta.pixel_delta(px(20.));
        let (dx, dy) = (d.x.as_f32(), d.y.as_f32());
        let m = e.modifiers;
        if m.control || m.platform {
            self.zoom_by((dy * 0.003).exp(), Some(self.local(e.position)), cx);
        } else if m.shift && dx == 0.0 {
            self.pan.0 += dy;
            self.note_motion(cx);
        } else {
            self.pan = (self.pan.0 + dx, self.pan.1 + dy);
            self.note_motion(cx);
        }
        cx.stop_propagation();
        cx.notify();
    }

    fn on_key(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let k = &e.keystroke;
        let cmd = k.modifiers.control || k.modifiers.platform;
        match k.key.as_str() {
            "space" => self.space = true,
            "delete" | "backspace" => self.delete_selected(!k.modifiers.shift, cx),
            "escape" => self.select([], cx),
            "a" if cmd => self.select_all(cx),
            "d" if cmd => self.duplicate_selected(cx),
            "z" if cmd && k.modifiers.shift => {
                self.doc.update(cx, |d, cx| d.redo(cx));
            }
            "z" if cmd => {
                self.doc.update(cx, |d, cx| d.undo(cx));
            }
            "y" if cmd => {
                self.doc.update(cx, |d, cx| d.redo(cx));
            }
            "0" if cmd => self.zoom_to(1.0, cx),
            "=" | "+" if cmd => self.zoom_by(1.25, None, cx),
            "-" if cmd => self.zoom_by(0.8, None, cx),
            "f" if !cmd => self.fit(cx),
            "v" if !cmd => {
                self.hand = false;
                cx.notify();
            }
            "h" if !cmd => {
                self.hand = true;
                cx.notify();
            }
            "enter" => {
                if let Some(i) = self.single().cloned() {
                    self.open(&i, window, cx);
                }
            }
            _ => return,
        }
        cx.stop_propagation();
    }

    fn on_key_up(&mut self, e: &KeyUpEvent, _: &mut Window, _: &mut Context<Self>) {
        if e.keystroke.key == "space" {
            self.space = false;
        }
    }

    // ------------------------------------------------------------------------
    // Drawing
    // ------------------------------------------------------------------------

    fn highlight(&self, cx: &App) -> Option<BTreeSet<ItemId>> {
        let i = self.single()?;
        let d = self.doc.read(cx);
        let mut set = d.graph().upstream(i, d.catalog());
        set.extend(d.graph().downstream(i, d.catalog()));
        set.insert(i.clone());
        Some(set)
    }

    /// Title, line under it, icon and accent of `item`.
    fn describe(&self, item: &ItemId, cx: &App) -> (SharedString, SharedString, IconName, Hsla) {
        let d = self.doc.read(cx);
        let (g, c, host) = (d.graph(), d.catalog(), d.host());
        match item {
            ItemId::Source(n) => {
                let ty = g.pipeline.sources.get(n).cloned().unwrap_or_else(|| Type::new("any"));
                let sub = host.describe_source(n, &ty, cx).unwrap_or_else(|| format!("source · {ty}").into());
                (n.clone().into(), sub, IconName::LogIn, host.type_color(&ty))
            }
            ItemId::Output(n) => {
                let from = g.pipeline.outputs.get(n).map(|e| e.to_string()).unwrap_or_default();
                let kind = host.output_kind(n);
                (n.clone().into(), format!("{} · {from}", kind.word()).into(), kind.icon(), color::text_muted())
            }
            ItemId::Node(id) => {
                let node = g.pipeline.nodes.get(id);
                match g.spec(id, c) {
                    Some(s) => {
                        let title = node.and_then(|n| n.label.clone()).unwrap_or_else(|| s.title.clone());
                        let ins: Vec<&str> = s.inputs.iter().map(|p| p.ty.as_str()).collect();
                        let outs: Vec<&str> = s.outputs.iter().map(|p| p.ty.as_str()).collect();
                        let accent =
                            s.outputs.first().map(|p| host.type_color(&p.ty)).unwrap_or_else(color::accent_mark);
                        (
                            title.into(),
                            format!("{} → {}", ins.join(", "), outs.join(", ")).into(),
                            host.family_icon(&s.family),
                            accent,
                        )
                    }
                    None => {
                        let op = node.map(|n| n.op.clone()).unwrap_or_default();
                        (
                            id.clone().into(),
                            format!("{op}: not in this app").into(),
                            IconName::TriangleAlert,
                            color::danger(),
                        )
                    }
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn card(
        &self,
        item: &ItemId,
        (sx, sy): (f32, f32),
        selected: bool,
        faded: bool,
        me: WeakEntity<Self>,
        cx: &App,
    ) -> impl IntoElement + use<> {
        let z = self.zoom;
        let compact = self.style != CardStyle::Preview;
        let (title, sub, icon, accent) = self.describe(item, cx);
        let d = self.doc.read(cx);
        let (g, c, host) = (d.graph(), d.catalog(), d.host());
        let enabled = match item {
            ItemId::Node(id) => g.pipeline.nodes.get(id).is_none_or(|n| n.enabled),
            _ => true,
        };
        let state = if let ItemId::Node(id) = item { d.state(id).cloned() } else { None };
        let preview = if let ItemId::Node(id) = item { d.preview(id).cloned() } else { None };
        let r = (HANDLE_R * z.max(0.6)).max(3.0);
        let handle = |top: f32, left: bool, col: Hsla, connected: bool| {
            div()
                .absolute()
                .top(px(top * z - r))
                .when(left, |d| d.left(px(-r)))
                .when(!left, |d| d.right(px(-r)))
                .size(px(r * 2.0))
                .rounded_full()
                .border_2()
                .border_color(col)
                .bg(if connected { col } else { color::panel() })
        };
        let ins = g.inputs(item, c);
        let outs = g.outputs(item, c);
        let links = g.links(c);
        let in_handles: Vec<_> = ins
            .iter()
            .enumerate()
            .map(|(k, p)| {
                handle(
                    Self::port_y(k, ins.len()),
                    true,
                    p.ty.as_ref().map(|t| host.type_color(t)).unwrap_or_else(color::text_muted),
                    g.feed(item, k, c).is_some(),
                )
            })
            .collect();
        let out_handles: Vec<_> = outs
            .iter()
            .enumerate()
            .map(|(o, p)| {
                let used = links.iter().any(|(f, _)| f.0 == *item && f.1 == o);
                handle(
                    Self::port_y(o, outs.len()),
                    false,
                    p.ty.as_ref().map(|t| host.type_color(t)).unwrap_or_else(color::text_muted),
                    used,
                )
            })
            .collect();
        let h = self.height(item, cx);
        let status = state.map(|s| {
            let bad = matches!(s, NodeState::Failed(_));
            let warn = matches!(s, NodeState::Running(_) | NodeState::Queued);
            div()
                .flex_none()
                .text_size(px(10.0 * z))
                .text_color(if bad {
                    color::danger()
                } else if warn {
                    color::warning()
                } else {
                    color::text_muted()
                })
                .child(s.word())
        });
        let sub = match (&preview, compact) {
            (Some(NodePreview::Text(t)), true) => t.clone(),
            _ => sub,
        };
        let params = match item {
            ItemId::Node(id) if self.style == CardStyle::Params && z >= PARAM_TEXT_ZOOM => {
                let rows = self.rows(id, cx);
                (!rows.is_empty()).then(|| self.param_rows(id, &rows, me.clone(), cx))
            }
            _ => None,
        };
        let body = (matches!(item, ItemId::Node(_)) && !compact).then(|| {
            div()
                .flex_1()
                .min_h_0()
                .mx(px(8.0 * z))
                .mb(px(8.0 * z))
                .rounded(px(6.0 * z))
                .overflow_hidden()
                .bg(color::canvas())
                .flex()
                .items_center()
                .justify_center()
                .px(px(6.0 * z))
                .map(|d| match &preview {
                    Some(NodePreview::Image(p)) => d.child(img(p.clone()).size_full().object_fit(ObjectFit::Contain)),
                    Some(NodePreview::Text(t)) => d.child(
                        div()
                            .w_full()
                            .text_center()
                            .line_clamp(3)
                            .text_size(px(11.0 * z))
                            .font_family(fonts::MONO)
                            .text_color(color::text())
                            .child(t.clone()),
                    ),
                    None => {
                        d.child(div().text_size(px(11.0 * z)).text_color(color::text_muted()).child("no result yet"))
                    }
                })
        });
        div()
            .id(SharedString::from(format!("pipeline-{}", item.key())))
            .absolute()
            .left(px(sx))
            .top(px(sy))
            .w(px(NODE_W * z))
            .h(px(h * z))
            .rounded(px(10.0 * z))
            .when(selected, |d| d.border_2())
            .when(!selected, |d| d.border_1())
            .border_color(if selected { color::accent_mark() } else { color::border() })
            .bg(color::raised())
            .shadow_sm()
            .when(faded, |d| d.opacity(0.35))
            .when(!enabled && !faded, |d| d.opacity(0.55))
            .when(compact, |d| {
                d.child(
                    div()
                        .absolute()
                        .left_0()
                        .top(px(10. * z))
                        .bottom(px(10. * z))
                        .w(px(3.0 * z.max(0.6)))
                        .rounded_r(px(2.))
                        .bg(accent),
                )
            })
            .child(
                v_flex()
                    .size_full()
                    .overflow_hidden()
                    .rounded(px(10.0 * z))
                    .when(!compact, |d| d.child(div().w_full().h(px(3.0 * z.max(0.5))).bg(accent)))
                    .child(
                        v_flex()
                            .flex_none()
                            .h(px(match self.style {
                                CardStyle::Compact => h * z,
                                CardStyle::Params => COMPACT_H.min(h) * z,
                                CardStyle::Preview => (HEADER_H - 3.0) * z,
                            }))
                            .w_full()
                            .min_w_0()
                            .px(px(12.0 * z))
                            .gap(px(3.0 * z))
                            .justify_center()
                            .child(
                                h_flex()
                                    .gap(px(6.0 * z))
                                    .min_w_0()
                                    .child(Icon::new(icon).size(px(14.0 * z)).text_color(accent))
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .truncate()
                                            .text_size(px(13.0 * z))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(color::text())
                                            .child(title),
                                    )
                                    .when(!enabled, |d| {
                                        d.child(
                                            div()
                                                .flex_none()
                                                .text_size(px(10.0 * z))
                                                .text_color(color::text_muted())
                                                .child("off"),
                                        )
                                    })
                                    .children(status),
                            )
                            .when(z >= 0.45, |d| {
                                d.child(
                                    div()
                                        .truncate()
                                        .text_size(px(11.0 * z))
                                        .font_family(fonts::MONO)
                                        .text_color(color::text_muted())
                                        .child(sub),
                                )
                            }),
                    )
                    .children(body)
                    .children(params),
            )
            .children(in_handles)
            .children(out_handles)
    }

    /// The parameter rows under a card's title: controls from [`PARAM_CONTROLS_ZOOM`], text
    /// below it, at most [`ROWS_MAX`] and a line counting the rest.
    fn param_rows(&self, id: &str, rows: &[CardRow], me: WeakEntity<Self>, cx: &App) -> AnyElement {
        let z = self.zoom;
        let controls = z >= PARAM_CONTROLS_ZOOM;
        let more = rows.len().saturating_sub(ROWS_MAX);
        let (me2, id2) = (me.clone(), id.to_string());
        v_flex()
            .id(SharedString::from(format!("pipeline-params-{id}")))
            .w_full()
            .px(px(12.0 * z))
            .pb(px(PARAM_PAD * z))
            // The rows' controls take the pointer: no card drag or selection box from them
            .when(controls, |d| d.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()))
            .children(rows.iter().take(ROWS_MAX).map(|r| self.param_row(id, r, controls, me.clone(), cx)))
            .when(more > 0, |d| {
                d.child(
                    div()
                        .id(SharedString::from(format!("pipeline-params-more-{id}")))
                        .h(px(PARAM_ROW * z))
                        .flex()
                        .items_center()
                        .text_size(px(11.0 * z))
                        .text_color(color::text_muted())
                        .cursor_pointer()
                        .hover(|d| d.text_color(color::text()))
                        .child(format!("+{more} more in the inspector"))
                        .on_click(move |_, _, cx| {
                            let _ = me2.update(cx, |c, cx| c.select([ItemId::Node(id2.clone())], cx));
                        })
                        .test_support(),
                )
            })
            .test_support()
            .into_any_element()
    }

    /// One parameter row: its label, and its value as a control (or as text when zoomed out).
    fn param_row(&self, id: &str, row: &CardRow, controls: bool, me: WeakEntity<Self>, _cx: &App) -> AnyElement {
        let z = self.zoom;
        let key = format!("{id}-{}", row.spec.name);
        let label = div()
            .flex_1()
            .min_w_0()
            .truncate()
            .text_size(px(11.0 * z))
            .text_color(color::text_muted())
            .child(row.label.clone());
        let text = |s: String| {
            div()
                .flex_none()
                .max_w(px(110.0 * z))
                .truncate()
                .text_size(px(11.0 * z))
                .font_family(fonts::MONO)
                .text_color(color::text())
                .child(s)
                .into_any_element()
        };
        let editing = self.editing.as_ref().filter(|e| e.node == id && e.name == row.spec.name);
        let value: AnyElement = if !controls {
            text(row.shown())
        } else if let Some(edit) = editing {
            div().flex_none().w(px(96.)).child(Input::new(&edit.input).xsmall()).into_any_element()
        } else {
            let (node, name) = (id.to_string(), row.spec.name.clone());
            match &row.spec.kind {
                ParamKind::Number { .. } | ParamKind::Integer { .. } => {
                    let (m1, m2, r) = (me.clone(), me, row.clone());
                    let (n1, f1, n2) = (node.clone(), name.clone(), node);
                    scrub_field(
                        format!("pipeline-param-{key}"),
                        row.shown(),
                        move |dir, _, cx| {
                            let _ = m1.update(cx, |c, cx| c.step_param(&n1, &f1, dir, cx));
                        },
                        move |window, cx| {
                            let _ = m2.update(cx, |c, cx| c.begin_edit(&n2, &r, window, cx));
                        },
                    )
                    .into_any_element()
                }
                ParamKind::Choice { options } => {
                    let options = options.clone();
                    let current = match &row.value {
                        ParamValue::Text(t) => t.clone(),
                        _ => String::new(),
                    };
                    Button::new(SharedString::from(format!("pipeline-param-{key}")))
                        .ghost()
                        .xsmall()
                        .label(label_of(&current))
                        .dropdown_menu(move |mut m: PopupMenu, _, _| {
                            for o in &options {
                                let (me, node, name, o) = (me.clone(), node.clone(), name.clone(), o.clone());
                                m = m.item(PopupMenuItem::new(label_of(&o)).checked(o == current).on_click(
                                    move |_, _, cx| {
                                        let _ = me.update(cx, |c, cx| c.set_param(&node, &name, ParamValue::Text(o.clone()), cx));
                                    },
                                ));
                            }
                            m
                        })
                        .into_any_element()
                }
                ParamKind::Switch => Checkbox::new(SharedString::from(format!("pipeline-param-{key}")))
                    .checked(matches!(row.value, ParamValue::Switch(true)))
                    .small()
                    .on_click(move |v: &bool, _, cx| {
                        let v = *v;
                        let _ = me.update(cx, |c, cx| c.set_param(&node, &name, ParamValue::Switch(v), cx));
                    })
                    .into_any_element(),
                ParamKind::Text => text(row.shown()),
            }
        };
        h_flex().h(px(PARAM_ROW * z)).gap(px(6.0 * z)).items_center().child(label).child(value).into_any_element()
    }

    /// Buttons over the selected item.
    fn item_toolbar(&self, item: &ItemId, (sx, sy): (f32, f32), cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let me = cx.entity().downgrade();
        let mut bar = h_flex().gap(px(2.));
        let button = |name: &'static str,
                      icon: IconName,
                      tip: &'static str,
                      f: fn(&mut GraphCanvas, &mut Context<GraphCanvas>)| {
            let me = me.clone();
            icon_button(SharedString::from(format!("pipeline-item-{name}")), Icon::new(icon), tip).xsmall().on_click(
                move |_, _, cx| {
                    let _ = me.update(cx, f);
                },
            )
        };
        if let ItemId::Node(id) = item {
            let enabled = self.doc.read(cx).pipeline().nodes.get(id).is_none_or(|n| n.enabled);
            let (icon, tip) = if enabled {
                (IconName::EyeOff, "Turn off (kept, passes its input on)")
            } else {
                (IconName::Eye, "Turn on")
            };
            let (doc, id) = (self.doc.clone(), id.clone());
            bar = bar.child(icon_button("pipeline-item-enable", Icon::new(icon), tip).xsmall().on_click(
                move |_, _, cx| {
                    doc.update(cx, |d, cx| {
                        d.edit(cx, |g, _| {
                            g.set_enabled(&id, !enabled);
                            Ok(())
                        })
                    });
                },
            ));
            bar = bar.child(button("write", IconName::LogOut, "Write its result (add an output)", |c, cx| {
                c.add_output_for_selected(cx)
            }));
            bar =
                bar.child(button("duplicate", IconName::Copy, "Duplicate (Ctrl+D)", |c, cx| c.duplicate_selected(cx)));
        }
        bar = bar.child(button("delete", IconName::Trash, "Delete, reconnecting around it (Del)", |c, cx| {
            c.delete_selected(true, cx)
        }));
        div()
            .absolute()
            .left(px(sx))
            .top(px(sy - 34.0))
            .p(px(2.))
            .rounded(px(theme::RADIUS))
            .border_1()
            .border_color(color::border())
            .bg(color::raised())
            .shadow_md()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(bar)
    }

    /// The zoom bar, bottom left.
    fn controls(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let me = cx.entity().downgrade();
        let b = |name: &'static str,
                 icon: IconName,
                 tip: &'static str,
                 f: fn(&mut GraphCanvas, &mut Context<GraphCanvas>)| {
            let me = me.clone();
            icon_button(SharedString::from(format!("pipeline-canvas-{name}")), Icon::new(icon), tip).on_click(
                move |_, _, cx| {
                    let _ = me.update(cx, f);
                },
            )
        };
        h_flex()
            .absolute()
            .left_3()
            .bottom_3()
            .gap(px(2.))
            .p(px(2.))
            .rounded(px(theme::RADIUS))
            .border_1()
            .border_color(color::border())
            .bg(color::raised())
            .shadow_md()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(b("zoom-out", IconName::ZoomOut, "Zoom out (Ctrl −)", |c, cx| c.zoom_by(0.8, None, cx)))
            .child(div().w(px(48.)).text_xs().child({
                let me = me.clone();
                scrub_label("pipeline-canvas-zoom", format!("{:.0} %", self.zoom * 100.0), move |d, _, cx| {
                    let _ = me.update(cx, |c, cx| c.zoom_by(if d > 0.0 { 1.05 } else { 1.0 / 1.05 }, None, cx));
                })
            }))
            .child(b("zoom-in", IconName::ZoomIn, "Zoom in (Ctrl +)", |c, cx| c.zoom_by(1.25, None, cx)))
            .child(b("fit", IconName::Maximize, "Fit the graph (F)", |c, cx| c.fit(cx)))
            .child(
                b("grid", IconName::Grip, "Dot grid", |c, cx| {
                    c.show_grid = !c.show_grid;
                    cx.notify();
                })
                .selected(self.show_grid),
            )
            .child(
                b("minimap", IconName::Map, "Minimap", |c, cx| {
                    c.show_minimap = !c.show_minimap;
                    cx.notify();
                })
                .selected(self.show_minimap),
            )
    }

    fn minimap(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let (x0, y0, x1, y1) = self.extent(cx)?;
        let size_now = self.bounds.get().size;
        let (vw0, vh0) = self.world((0.0, 0.0));
        let (vw1, vh1) = self.world((size_now.width.as_f32(), size_now.height.as_f32()));
        let (ex0, ey0, ex1, ey1) = (x0.min(vw0), y0.min(vh0), x1.max(vw1), y1.max(vh1));
        let scale = ((MAP_W - 12.0) / (ex1 - ex0).max(1.0)).min((MAP_H - 12.0) / (ey1 - ey0).max(1.0));
        let items = self.doc.read(cx).graph().items();
        let rects: Vec<((f32, f32, f32, f32), Hsla)> = items
            .iter()
            .map(|i| {
                let (x, y) = self.pos(i, cx);
                let (_, _, _, accent) = self.describe(i, cx);
                (
                    (
                        (x - ex0) * scale + 6.0,
                        (y - ey0) * scale + 6.0,
                        NODE_W * scale,
                        self.height(i, cx) * scale,
                    ),
                    accent,
                )
            })
            .collect();
        let view = ((vw0 - ex0) * scale + 6.0, (vh0 - ey0) * scale + 6.0, (vw1 - vw0) * scale, (vh1 - vh0) * scale);
        let frame = color::accent_mark();
        let me = cx.entity().downgrade();
        let to_world = move |local: (f32, f32)| ((local.0 - 6.0) / scale + ex0, (local.1 - 6.0) / scale + ey0);
        let map_bounds = Rc::new(Cell::new(Bounds::<Pixels>::default()));
        let mb = map_bounds.clone();
        Some(
            div()
                .id("pipeline-minimap")
                .absolute()
                .right_3()
                .bottom_3()
                .w(px(MAP_W))
                .h(px(MAP_H))
                .rounded(px(theme::RADIUS))
                .border_1()
                .border_color(color::border())
                .bg(color::raised())
                .shadow_md()
                .overflow_hidden()
                .on_mouse_down(MouseButton::Left, move |e, _, cx| {
                    cx.stop_propagation();
                    let o = map_bounds.get().origin;
                    let p = to_world(((e.position.x - o.x).as_f32(), (e.position.y - o.y).as_f32()));
                    let _ = me.update(cx, |c, cx| c.centre_on(p, cx));
                })
                .child(
                    canvas(
                        move |bounds, _, _| mb.set(bounds),
                        move |bounds, _, window, _| {
                            let o = bounds.origin;
                            for ((x, y, w, h), c) in &rects {
                                window.paint_quad(fill(
                                    Bounds {
                                        origin: point(o.x + px(*x), o.y + px(*y)),
                                        size: size(px(w.max(2.0)), px(h.max(2.0))),
                                    },
                                    c.opacity(0.85),
                                ));
                            }
                            let (x, y, w, h) = view;
                            let r = Bounds { origin: point(o.x + px(x), o.y + px(y)), size: size(px(w), px(h)) };
                            window.paint_quad(gpui_kit::outline(r, frame, gpui_kit::BorderStyle::Solid));
                        },
                    )
                    .size_full(),
                ),
        )
    }
}

fn snap(v: f32) -> f32 {
    (v / SNAP).round() * SNAP
}

/// The control points of the edge from `a` (an output) to `b` (an input): a cubic leaving `a`
/// to the right and entering `b` from the left.
fn edge_controls(a: (f32, f32), b: (f32, f32)) -> [(f32, f32); 4] {
    let dx = ((b.0 - a.0).abs() * 0.5).max(40.0);
    [a, (a.0 + dx, a.1), (b.0 - dx, b.1), b]
}

/// Points every `step` px along the edge from `a` to `b` (its curve, measured along it), shifted
/// by `phase` (0..step): data flowing into a running node.
pub fn flow_points(a: (f32, f32), b: (f32, f32), step: f32, phase: f32) -> Vec<(f32, f32)> {
    let [p0, p1, p2, p3] = edge_controls(a, b);
    let at = |t: f32| {
        let u = 1.0 - t;
        let (w0, w1, w2, w3) = (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
        (w0 * p0.0 + w1 * p1.0 + w2 * p2.0 + w3 * p3.0, w0 * p0.1 + w1 * p1.1 + w2 * p2.1 + w3 * p3.1)
    };
    const PIECES: usize = 48;
    let line: Vec<(f32, f32)> = (0..=PIECES).map(|i| at(i as f32 / PIECES as f32)).collect();
    let mut out = Vec::new();
    let mut carry = phase.max(0.0);
    if step <= 0.0 {
        return out;
    }
    for w in line.windows(2) {
        let (p, q) = (w[0], w[1]);
        let len = (q.0 - p.0).hypot(q.1 - p.1);
        let mut d = carry;
        while d < len {
            let f = d / len;
            out.push((p.0 + (q.0 - p.0) * f, p.1 + (q.1 - p.1) * f));
            d += step;
        }
        carry = d - len;
    }
    out
}

fn edge_path(a: (f32, f32), b: (f32, f32), width: f32) -> Option<gpui_kit::Path> {
    let mut p = PathBuilder::stroke(px(width));
    let [_, c1, c2, _] = edge_controls(a, b);
    p.move_to(point(px(a.0), px(a.1)));
    p.cubic_bezier_to(point(px(b.0), px(b.1)), point(px(c1.0), px(c1.1)), point(px(c2.0), px(c2.1)));
    p.build().ok()
}

impl Render for GraphCanvas {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (graph, catalog, host) = {
            let d = self.doc.read(cx);
            (d.graph().clone(), d.catalog().clone(), d.host().clone())
        };
        let z = self.zoom;
        let me = cx.entity().downgrade();
        let calm = host.reduced_motion(cx);
        let highlight = self.highlight(cx);
        let faded = |i: &ItemId| highlight.as_ref().is_some_and(|h| !h.contains(i));
        let items = graph.items();

        // Edges coloured by what they carry
        let mut edges: Vec<EdgeLine> = Vec::new();
        for (from, to) in graph.links(&catalog) {
            let pa = self.pos(&from.0, cx);
            let pb = self.pos(&to.0, cx);
            let outs = graph.outputs(&from.0, &catalog);
            let n_in = graph.inputs(&to.0, &catalog).len().max(1);
            let a = self.screen((pa.0 + NODE_W, pa.1 + Self::port_y(from.1, outs.len())));
            let b = self.screen((pb.0, pb.1 + Self::port_y(to.1, n_in)));
            let col = outs
                .get(from.1)
                .and_then(|p| p.ty.as_ref())
                .map(|t| host.type_color(t))
                .unwrap_or_else(color::text_muted);
            let lit = highlight.as_ref().is_some_and(|h| h.contains(&from.0) && h.contains(&to.0));
            let dim = highlight.is_some() && !lit;
            let flow = !calm
                && matches!(&to.0, ItemId::Node(id) if matches!(self.doc.read(cx).state(id), Some(NodeState::Running(_))));
            edges.push((a, b, col, lit, dim, flow));
        }
        let pending = match &self.drag {
            Some(Drag::Connect { from, to }) => {
                let p = self.pos(&from.0, cx);
                let outs = graph.outputs(&from.0, &catalog);
                let col = outs
                    .get(from.1)
                    .and_then(|p| p.ty.as_ref())
                    .map(|t| host.type_color(t))
                    .unwrap_or_else(color::text_muted);
                Some((self.screen((p.0 + NODE_W, p.1 + Self::port_y(from.1, outs.len()))), *to, col))
            }
            _ => None,
        };
        let marquee = match &self.drag {
            Some(Drag::Marquee { a, b, .. }) => Some((*a, *b)),
            _ => None,
        };
        let (pan, show_grid) = (self.pan, self.show_grid);
        let (dot, sel_line, flow_color) = (color::grid(), color::accent_mark(), color::warning());
        let bounds_cell = self.bounds.clone();
        let plane = canvas(
            move |bounds, _, _| bounds_cell.set(bounds),
            move |bounds, _, window, _| {
                let o = bounds.origin;
                let (w, h) = (bounds.size.width.as_f32(), bounds.size.height.as_f32());
                if show_grid {
                    let mut step = GRID * z;
                    while step < 10.0 {
                        step *= 2.0;
                    }
                    let r = (1.6 * z.clamp(0.6, 1.4)).max(1.2);
                    let mut x = pan.0.rem_euclid(step);
                    while x < w {
                        let mut y = pan.1.rem_euclid(step);
                        while y < h {
                            window.paint_quad(fill(
                                Bounds {
                                    origin: point(o.x + px(x - r / 2.0), o.y + px(y - r / 2.0)),
                                    size: size(px(r), px(r)),
                                },
                                dot,
                            ));
                            y += step;
                        }
                        x += step;
                    }
                }
                let at = |p: (f32, f32)| (p.0 + o.x.as_f32(), p.1 + o.y.as_f32());
                let mut order: Vec<&EdgeLine> = edges.iter().collect();
                order.sort_by_key(|e| e.3);
                // Data flowing into running nodes: dots moving along their edges
                let phase = web_time::SystemTime::now()
                    .duration_since(web_time::UNIX_EPOCH)
                    .map_or(0.0, |d| (d.as_millis() % 1000) as f32 / 1000.0);
                let mut flowing = false;
                for (a, b, _, _, _, flow) in order.iter().copied() {
                    if !*flow {
                        continue;
                    }
                    flowing = true;
                    let step = FLOW_STEP * z.clamp(0.7, 1.3);
                    let r = FLOW_DOT * z.clamp(0.7, 1.3);
                    for (x, y) in flow_points(at(*a), at(*b), step, phase * step) {
                        window.paint_quad(
                            fill(
                                Bounds { origin: point(px(x - r), px(y - r)), size: size(px(2.0 * r), px(2.0 * r)) },
                                flow_color,
                            )
                            .corner_radii(px(r)),
                        );
                    }
                }
                if flowing {
                    window.request_animation_frame();
                }
                for (a, b, c, lit, dim, _) in order {
                    let (col, width) = if *lit {
                        (*c, 3.0)
                    } else if *dim {
                        (c.opacity(0.2), 1.5)
                    } else {
                        (c.opacity(0.75), 2.0)
                    };
                    if let Some(p) = edge_path(at(*a), at(*b), width * z.clamp(0.7, 1.3)) {
                        window.paint_path(p, col);
                    }
                }
                if let Some((a, b, c)) = pending
                    && let Some(p) = edge_path(at(a), at(b), 2.0)
                {
                    window.paint_path(p, c);
                }
                if let Some((a, b)) = marquee {
                    let (a, b) = (at(a), at(b));
                    let r = Bounds {
                        origin: point(px(a.0.min(b.0)), px(a.1.min(b.1))),
                        size: size(px((a.0 - b.0).abs()), px((a.1 - b.1).abs())),
                    };
                    window.paint_quad(fill(r, sel_line.opacity(0.1)));
                    window.paint_quad(gpui_kit::outline(r, sel_line, gpui_kit::BorderStyle::Solid));
                }
            },
        )
        .absolute()
        .size_full();

        let cards: Vec<_> = items
            .iter()
            .map(|i| {
                let sp = self.screen(self.pos(i, cx));
                self.card(i, sp, self.selected.contains(i), faded(i), me.clone(), cx).into_any_element()
            })
            .collect();
        let toolbar = self.single().cloned().map(|i| {
            let sp = self.screen(self.pos(&i, cx));
            self.item_toolbar(&i, sp, cx).into_any_element()
        });
        let empty =
            items.is_empty().then(|| {
                v_flex()
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .items_center()
                    .justify_center()
                    .gap_1()
                    .child(
                        div()
                            .text_lg()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(color::text())
                            .child("An empty pipeline"),
                    )
                    .child(div().text_sm().text_color(color::text_muted()).child(
                        "Add a source and operations from the inspector or the menus, or drop an operation here.",
                    ))
            });
        // Never over a pane too small to work around it
        let roomy = {
            let b = self.bounds.get().size;
            b.height.as_f32() > 2.0 * MAP_H && b.width.as_f32() > 2.0 * MAP_W
        };
        let minimap =
            if self.show_minimap && roomy { self.minimap(cx).map(IntoElement::into_any_element) } else { None };
        if self.fit_pending && self.bounds.get().size.width.as_f32() > 10.0 {
            self.fit_pending = false;
            let me = cx.entity().downgrade();
            cx.defer(move |cx| {
                let _ = me.update(cx, |c, cx| c.fit(cx));
            });
        }
        let cursor = match self.drag {
            Some(Drag::Pan { .. }) => gpui_kit::CursorStyle::ClosedHand,
            _ if self.space || self.hand => gpui_kit::CursorStyle::OpenHand,
            _ => gpui_kit::CursorStyle::Arrow,
        };
        div()
            .id("pipeline-canvas")
            .track_focus(&self.focus)
            .key_context("PipelineCanvas")
            .relative()
            .size_full()
            .overflow_hidden()
            .bg(color::canvas())
            .cursor(cursor)
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_down))
            .on_mouse_down(MouseButton::Middle, cx.listener(Self::on_down))
            .on_mouse_move(cx.listener(Self::on_move))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_up))
            .on_mouse_up(MouseButton::Middle, cx.listener(Self::on_up))
            .on_scroll(cx.listener(Self::on_wheel))
            .on_key_down(cx.listener(Self::on_key))
            .on_key_up(cx.listener(Self::on_key_up))
            .on_drop(cx.listener(|this, d: &OpDrag, window, cx| {
                let local = this.local(window.mouse_position());
                let (x, y) = this.world(local);
                this.add_op(&d.op, Some((snap(x - NODE_W / 2.0), snap(y - NODE_H / 2.0))), cx);
            }))
            .child(plane)
            .when(!items.is_empty(), |d| {
                d.child(
                    div().absolute().left_0().right_0().bottom(px(52.)).flex().justify_center().child(
                        div()
                            .text_xs()
                            .text_color(color::text_muted())
                            .child("Drag operations here, or add them from Operations and the inspector"),
                    ),
                )
            })
            .children(cards)
            .children(toolbar)
            .children(empty)
            .child(self.controls(cx))
            .children(minimap)
    }
}

/// What a dragged operation looks like under the pointer.
pub struct DragGhost(pub SharedString);

impl Render for DragGhost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .px_2()
            .py_1()
            .rounded(px(theme::RADIUS))
            .border_1()
            .border_color(color::accent_mark())
            .bg(color::raised())
            .shadow_md()
            .text_sm()
            .child(self.0.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dots_flow_evenly_along_an_edge_and_move_with_the_phase() {
        let pts = flow_points((0.0, 0.0), (200.0, 0.0), 10.0, 0.0);
        assert!(pts.len() >= 19 && pts.len() <= 21, "{}", pts.len());
        assert_eq!(pts[0], (0.0, 0.0));
        let later = flow_points((0.0, 0.0), (200.0, 0.0), 10.0, 5.0);
        assert!((later[0].0 - 5.0).abs() < 0.5, "{:?}", later[0]);
        // A bent edge: every dot between its ends
        for (x, y) in flow_points((0.0, 0.0), (100.0, 80.0), 10.0, 3.0) {
            assert!((-1.0..=101.0).contains(&x) && (-1.0..=81.0).contains(&y), "({x}, {y})");
        }
        assert!(flow_points((0.0, 0.0), (10.0, 0.0), 0.0, 0.0).is_empty());
    }
}
