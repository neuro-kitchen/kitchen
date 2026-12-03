//! The Pipeline's left pane, two tabs:
//!
//! - **Layers**: the graph as a tree, one branch per source: each item under the item that feeds
//!   it, its outputs and views under it, nodes fed by nothing at the end. A branch folds; a click
//!   selects the item and brings it to the middle of the canvas.
//! - **Recipes**: the host's recipes ([`PipelineHost::recipes`]), by where they come from (this
//!   project, built in, the person's library): Apply adds one after the selection, and each lists
//!   the nodes that use it.
//!
//! [`PipelineHost::recipes`]: crate::PipelineHost::recipes

use std::collections::{BTreeMap, BTreeSet};

use gpui_kit::TestSupportExt as _;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{Disableable as _, Icon, Selectable as _, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, AppContext as _, Context, Entity, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _,
    Render, SharedString, StatefulInteractiveElement as _, Styled as _, Subscription, Window, div, px,
};
use kitchen_ui::theme::{self, color, fonts};

use crate::canvas::{CanvasEvent, DragGhost, GraphCanvas, OpDrag};
use crate::doc::{PipelineDoc, RecipeOrigin};
use crate::graph::{Graph, ItemId};

/// The pane's tabs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PaneTab {
    /// The graph as a tree.
    Layers,
    /// The recipes.
    Recipes,
}

/// One line of the Layers tree.
#[derive(Clone, Debug, PartialEq)]
pub struct LayerRow {
    /// The item.
    pub item: ItemId,
    /// How deep it sits (0: a source, or a node fed by nothing).
    pub depth: usize,
    /// Whether items sit under it.
    pub has_children: bool,
}

/// The Layers tree of `graph`, without the branches under `folded` items: each source, then what
/// it feeds (depth first, each item once, under the first item that feeds it), then the nodes no
/// source reaches.
pub fn layer_rows(graph: &Graph, catalog: &kitchen_contract::Catalog, folded: &BTreeSet<ItemId>) -> Vec<LayerRow> {
    let mut children: BTreeMap<ItemId, Vec<ItemId>> = BTreeMap::new();
    let mut fed: BTreeSet<ItemId> = BTreeSet::new();
    for (from, to) in graph.links(catalog) {
        let list = children.entry(from.0).or_default();
        if !list.contains(&to.0) {
            list.push(to.0.clone());
        }
        fed.insert(to.0);
    }
    let mut rows = Vec::new();
    let mut seen = BTreeSet::new();
    fn walk(
        item: &ItemId,
        depth: usize,
        children: &BTreeMap<ItemId, Vec<ItemId>>,
        folded: &BTreeSet<ItemId>,
        seen: &mut BTreeSet<ItemId>,
        rows: &mut Vec<LayerRow>,
    ) {
        if !seen.insert(item.clone()) {
            return;
        }
        let kids = children.get(item).cloned().unwrap_or_default();
        let kids: Vec<ItemId> = kids.into_iter().filter(|k| !seen.contains(k)).collect();
        rows.push(LayerRow { item: item.clone(), depth, has_children: !kids.is_empty() });
        if folded.contains(item) {
            // Still taken: a folded branch's items do not show again elsewhere
            let mut hidden = Vec::new();
            for k in &kids {
                walk(k, depth + 1, children, &BTreeSet::new(), seen, &mut hidden);
            }
            return;
        }
        for k in &kids {
            walk(k, depth + 1, children, folded, seen, rows);
        }
    }
    let items = graph.items();
    let roots = items
        .iter()
        .filter(|i| matches!(i, ItemId::Source(_)))
        .chain(items.iter().filter(|i| !matches!(i, ItemId::Source(_)) && !fed.contains(i)));
    for root in roots {
        walk(root, 0, &children, folded, &mut seen, &mut rows);
    }
    // In a cycle with no way in: still listed
    for i in &items {
        walk(i, 0, &children, folded, &mut seen, &mut rows);
    }
    rows
}

/// The left pane.
pub struct SidePane {
    doc: Entity<PipelineDoc>,
    canvas: Entity<GraphCanvas>,
    tab: PaneTab,
    folded: BTreeSet<ItemId>,
    _subs: Vec<Subscription>,
}

impl SidePane {
    /// The pane over `doc`, selecting on `canvas`.
    pub fn new(doc: Entity<PipelineDoc>, canvas: Entity<GraphCanvas>, cx: &mut Context<Self>) -> Self {
        let subs = vec![
            cx.observe(&doc, |_, _, cx| cx.notify()),
            cx.subscribe(&canvas, |_, _, e: &CanvasEvent, cx| {
                if *e == CanvasEvent::SelectionChanged {
                    cx.notify();
                }
            }),
        ];
        Self { doc, canvas, tab: PaneTab::Layers, folded: BTreeSet::new(), _subs: subs }
    }

    /// The tab shown.
    pub fn tab(&self) -> PaneTab {
        self.tab
    }

    /// Shows `tab`.
    pub fn show(&mut self, tab: PaneTab, cx: &mut Context<Self>) {
        self.tab = tab;
        cx.notify();
    }

    fn layers(&self, cx: &mut Context<Self>) -> AnyElement {
        let d = self.doc.read(cx);
        let (graph, catalog, host) = (d.graph().clone(), d.catalog().clone(), d.host().clone());
        let rows = layer_rows(&graph, &catalog, &self.folded);
        if rows.is_empty() {
            return div()
                .text_xs()
                .text_color(color::text_muted())
                .child("Nothing yet: add a source, then operations after it.")
                .into_any_element();
        }
        let selected = self.canvas.read(cx).selected().clone();
        let lines = rows.into_iter().map(|r| {
            let (title, icon) = match &r.item {
                ItemId::Source(n) => (n.clone(), IconName::LogIn),
                ItemId::Output(n) => (n.clone(), host.output_kind(n).icon()),
                ItemId::Node(id) => {
                    let spec = graph.spec(id, &catalog);
                    let label = graph.pipeline.nodes.get(id).and_then(|n| n.label.clone());
                    (
                        label.or_else(|| spec.map(|s| s.title.clone())).unwrap_or_else(|| id.clone()),
                        spec.map(|s| host.family_icon(&s.family)).unwrap_or(IconName::TriangleAlert),
                    )
                }
            };
            let on = selected.contains(&r.item);
            let folded = self.folded.contains(&r.item);
            let (fold_item, pick_item) = (r.item.clone(), r.item.clone());
            let canvas = self.canvas.downgrade();
            let fold = div().flex_none().w(px(16.)).when(r.has_children, |d| {
                d.child(
                    div()
                        .id(SharedString::from(format!("pipeline-layer-fold-{}", r.item.key())))
                        .cursor_pointer()
                        .child(
                            Icon::new(if folded { IconName::ChevronRight } else { IconName::ChevronDown })
                                .xsmall()
                                .text_color(color::text_muted()),
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if !this.folded.remove(&fold_item) {
                                this.folded.insert(fold_item.clone());
                            }
                            cx.stop_propagation();
                            cx.notify();
                        })),
                )
            });
            h_flex()
                .id(SharedString::from(format!("pipeline-layer-{}", r.item.key())))
                .h(px(26.))
                .pl(px(4. + 14. * r.depth as f32))
                .pr(px(theme::SM))
                .gap(px(4.))
                .items_center()
                .rounded(px(theme::RADIUS))
                .cursor_pointer()
                .when(on, |d| d.bg(color::hover()))
                .hover(|d| d.bg(color::hover()))
                .child(fold)
                .child(Icon::new(icon).xsmall().text_color(color::text_muted()))
                .child(div().flex_1().min_w_0().truncate().text_sm().text_color(color::text()).child(title))
                .on_click(move |_, _, cx| {
                    let _ = canvas.update(cx, |c, cx| c.reveal(&pick_item, cx));
                })
                .test_support()
                .into_any_element()
        });
        v_flex().gap(px(1.)).children(lines).into_any_element()
    }

    fn recipes(&self, cx: &mut Context<Self>) -> AnyElement {
        let d = self.doc.read(cx);
        let (host, pipeline, catalog) = (d.host().clone(), d.pipeline().clone(), d.catalog().clone());
        let mut recipes = host.recipes(cx);
        if recipes.is_empty() {
            let how = if host.makes_recipes() {
                "No recipes yet. Make one from a chain with Make recipe; it is listed here and can be applied to other data."
            } else {
                "This app offers no recipes."
            };
            return div().text_xs().text_color(color::text_muted()).child(how).into_any_element();
        }
        recipes.sort_by_key(|r| r.origin);
        let mut groups: Vec<(RecipeOrigin, Vec<AnyElement>)> = Vec::new();
        for (k, r) in recipes.into_iter().enumerate() {
            let uses: Vec<String> =
                pipeline.nodes.iter().filter(|(_, n)| n.op == r.op).map(|(id, _)| id.clone()).collect();
            let known = catalog.get(&r.op).is_some();
            let canvas = self.canvas.downgrade();
            let op = r.op.clone();
            let apply = Button::new(SharedString::from(format!("pipeline-recipe-apply-{k}")))
                .outline()
                .xsmall()
                .label("Apply")
                .disabled(!known)
                .tooltip(if known { "Add it after the selection" } else { "Not in this app's operations" })
                .on_click(move |_, _, cx| {
                    let _ = canvas.update(cx, |c, cx| c.add_op(&op, None, cx));
                });
            let used = (!uses.is_empty()).then(|| {
                h_flex()
                    .flex_wrap()
                    .gap(px(4.))
                    .child(div().text_xs().text_color(color::text_muted()).child("Used by"))
                    .children(uses.into_iter().map(|id| {
                        let canvas = self.canvas.downgrade();
                        let item = ItemId::Node(id.clone());
                        div()
                            .id(SharedString::from(format!("pipeline-recipe-use-{k}-{id}")))
                            .text_xs()
                            .font_family(fonts::MONO)
                            .text_color(color::accent_mark())
                            .cursor_pointer()
                            .child(id)
                            .on_click(move |_, _, cx| {
                                let _ = canvas.update(cx, |c, cx| c.reveal(&item, cx));
                            })
                    }))
            });
            let labels = (!r.labels.is_empty()).then(|| {
                h_flex().flex_wrap().gap(px(4.)).children(r.labels.iter().map(|l| {
                    div()
                        .px(px(4.))
                        .rounded(px(3.))
                        .border_1()
                        .border_color(color::border())
                        .text_xs()
                        .text_color(color::text_muted())
                        .child(l.clone())
                }))
            });
            let version = (r.version > 0).then(|| {
                div()
                    .text_xs()
                    .font_family(fonts::MONO)
                    .text_color(color::text_muted())
                    .child(format!("v{}", r.version))
            });
            let drag = OpDrag { label: r.title.clone(), op: r.op.clone() };
            let card = v_flex()
                .id(SharedString::from(format!("pipeline-recipe-{k}")))
                .when(known, |d| {
                    d.cursor_grab().on_drag(drag, |d: &OpDrag, _, _, cx| cx.new(|_| DragGhost(d.label.clone())))
                })
                .p(px(theme::SM))
                .gap(px(4.))
                .rounded(px(theme::RADIUS))
                .border_1()
                .border_color(color::border())
                .bg(color::raised())
                .child(
                    h_flex()
                        .gap(px(theme::SM))
                        .items_center()
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_sm()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(color::text())
                                .child(r.title.clone()),
                        )
                        .children(version)
                        .child(apply),
                )
                .when(!r.summary.is_empty(), |d| {
                    d.child(div().text_xs().text_color(color::text_muted()).line_clamp(2).child(r.summary.clone()))
                })
                .children(labels)
                .children(used)
                .into_any_element();
            match groups.last_mut() {
                Some((o, cards)) if *o == r.origin => cards.push(card),
                _ => groups.push((r.origin, vec![card])),
            }
        }
        let place = host
            .recipes_place(cx)
            .map(|p| div().text_xs().text_color(color::text_muted()).truncate().child(format!("Library: {p}")));
        v_flex()
            .gap(px(theme::MD))
            .child(div().text_xs().text_color(color::text_muted()).child(if host.makes_recipes() {
                "Drag one onto the canvas, or Apply it after the selection. Select a chain, then Make recipe to add yours."
            } else {
                "Drag one onto the canvas, or Apply it after the selection."
            }))
            .children(groups.into_iter().map(|(origin, cards)| {
                v_flex()
                    .gap(px(theme::XS))
                    .child(
                        div()
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(color::text_muted())
                            .child(origin.title().to_uppercase()),
                    )
                    .children(cards)
            }))
            .children(place)
            .into_any_element()
    }
}

impl Render for SidePane {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tab = |id: &'static str, label: &'static str, which: PaneTab, on: bool, cx: &mut Context<Self>| {
            Button::new(id).ghost().xsmall().label(label).selected(on).on_click(cx.listener(move |this, _, _, cx| {
                this.show(which, cx);
            }))
        };
        let body = match self.tab {
            PaneTab::Layers => self.layers(cx),
            PaneTab::Recipes => self.recipes(cx),
        };
        v_flex()
            .id("pipeline-side-pane")
            .size_full()
            .child(
                h_flex()
                    .flex_none()
                    .h(px(32.))
                    .px(px(theme::SM))
                    .gap(px(2.))
                    .items_center()
                    .border_b_1()
                    .border_color(color::border())
                    .child(tab("pipeline-tab-layers", "Layers", PaneTab::Layers, self.tab == PaneTab::Layers, cx))
                    .child(tab("pipeline-tab-recipes", "Recipes", PaneTab::Recipes, self.tab == PaneTab::Recipes, cx)),
            )
            .child(
                div().id("pipeline-side-pane-body").flex_1().min_h_0().overflow_y_scroll().p(px(theme::SM)).child(body),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kitchen_contract::{Catalog, OpSpec, ParamSpec, Pipeline, PortSpec, Type};

    fn catalog() -> Catalog {
        let mut c = Catalog::new([Type::new("signal")]);
        for id in ["bandpass", "car"] {
            c.add(
                OpSpec::new(id, id)
                    .input(PortSpec::new("signal", "signal"))
                    .output(PortSpec::new("signal", "signal"))
                    .param(ParamSpec::number("x", 1.0)),
            )
            .unwrap();
        }
        c
    }

    #[test]
    fn layers_follow_the_chain_from_each_source_and_fold() {
        let c = catalog();
        let mut g = Graph::new(Pipeline::new("test"));
        g.add_source("rec", Type::new("signal"), (0., 0.));
        let a = g.add_node(c.get("bandpass").unwrap(), (260., 0.));
        let b = g.add_node(c.get("car").unwrap(), (520., 0.));
        let lone = g.add_node(c.get("car").unwrap(), (520., 200.));
        let (src, na, nb) = (ItemId::Source("rec".into()), ItemId::Node(a), ItemId::Node(b));
        g.connect((&src, 0), (&na, 0), &c).unwrap();
        g.connect((&na, 0), (&nb, 0), &c).unwrap();
        let out = g.add_output(&nb, 0, &c).unwrap();
        let rows = layer_rows(&g, &c, &BTreeSet::new());
        let depths: Vec<(ItemId, usize)> = rows.iter().map(|r| (r.item.clone(), r.depth)).collect();
        assert_eq!(
            depths,
            vec![(src.clone(), 0), (na.clone(), 1), (nb.clone(), 2), (ItemId::Output(out), 3), (ItemId::Node(lone), 0)]
        );
        assert!(rows[0].has_children);
        // Folding the band-pass hides what it feeds, which is not listed elsewhere either
        let folded: BTreeSet<ItemId> = [na.clone()].into();
        let rows = layer_rows(&g, &c, &folded);
        assert_eq!(rows.len(), 3);
        assert!(!rows.iter().any(|r| r.item == nb));
    }
}
