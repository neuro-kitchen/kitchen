//! What a pipeline could write and does not yet: the inspector's Add output menu, and the
//! one-click fix for "nothing is written".

use gpui_kit::{App, Entity, WeakEntity};
use kitchen_contract::{Catalog, Pipeline};

use crate::canvas::GraphCanvas;
use crate::doc::PipelineDoc;
use crate::graph::ItemId;

/// A node's output port that no pipeline output writes.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Unwritten {
    pub item: ItemId,
    pub port: usize,
    /// `Gaussian blur → image`.
    pub label: String,
    /// No other node reads it: a result at the end of the graph.
    pub last: bool,
}

/// Every unwritten output port, those at the end of the graph first; then the sources no output
/// writes (a pipeline can write its input as it is: a copy, a format change).
pub(crate) fn unwritten(p: &Pipeline, catalog: &Catalog) -> Vec<Unwritten> {
    let mut out = Vec::new();
    for (id, node) in &p.nodes {
        let Some(spec) = catalog.get(&node.op) else { continue };
        for (o, port) in spec.outputs.iter().enumerate() {
            let is = |e: &kitchen_contract::Endpoint| e.node == *id && e.port.as_deref() == Some(port.name.as_str());
            if p.outputs.values().any(is) {
                continue;
            }
            out.push(Unwritten {
                item: ItemId::Node(id.clone()),
                port: o,
                label: format!("{} → {}", spec.title, port.name),
                last: !p.edges.iter().any(|e| is(&e.0)),
            });
        }
    }
    out.sort_by_key(|u| !u.last);
    for name in p.sources.keys() {
        let is = |e: &kitchen_contract::Endpoint| e.node == *name && e.port.is_none();
        if p.outputs.values().any(is) {
            continue;
        }
        out.push(Unwritten {
            item: ItemId::Source(name.clone()),
            port: 0,
            label: format!("{name} (source)"),
            last: false,
        });
    }
    out
}

/// What one **Output** writes: its input decides, so there is nothing to pick from a list. The
/// selected step (or source) when it has a result not written yet; else the end of the graph.
/// A source is written only when it is the one selected.
pub(crate) fn next(p: &Pipeline, catalog: &Catalog, selected: &[ItemId]) -> Option<Unwritten> {
    let all = unwritten(p, catalog);
    if let Some(u) = all.iter().find(|u| selected.contains(&u.item)) {
        return Some(u.clone());
    }
    all.into_iter().find(|u| u.last)
}

/// Writes `u` as an output of the pipeline and selects it.
pub(crate) fn write(doc: &Entity<PipelineDoc>, canvas: &WeakEntity<GraphCanvas>, u: &Unwritten, cx: &mut App) {
    let (item, port) = (u.item.clone(), u.port);
    let added = doc.update(cx, |d, cx| {
        d.edit(cx, |g, c| {
            g.settle_positions(c);
            g.add_output(&item, port, c).ok_or_else(|| "no such output".to_string())
        })
    });
    if let Some(n) = added {
        let _ = canvas.update(cx, |c, cx| c.select([ItemId::Output(n)], cx));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::graph::Graph;
    use kitchen_contract::{OpSpec, PortSpec, Type};

    #[test]
    fn unwritten_outputs_put_the_end_of_the_graph_first() {
        let mut c = Catalog::new([Type::new("image")]);
        for (id, title) in [("blur", "Blur"), ("threshold", "Threshold")] {
            c.add(
                OpSpec::new(id, title).input(PortSpec::new("image", "image")).output(PortSpec::new("image", "image")),
            )
            .unwrap();
        }
        let mut g = Graph::new(Pipeline::new("t"));
        let a = ItemId::Node(g.add_node(c.get("blur").unwrap(), (0., 0.)));
        let b = ItemId::Node(g.add_node(c.get("threshold").unwrap(), (260., 0.)));
        g.connect((&a, 0), (&b, 0), &c).unwrap();
        let u = unwritten(&g.pipeline, &c);
        let seen: Vec<(&str, bool)> = u.iter().map(|u| (u.label.as_str(), u.last)).collect();
        assert_eq!(seen, [("Threshold → image", true), ("Blur → image", false)]);
        g.add_output(&b, 0, &c).unwrap();
        assert_eq!(unwritten(&g.pipeline, &c).len(), 1);
    }

    #[test]
    fn a_source_alone_can_be_written() {
        let c = Catalog::new([Type::new("image")]);
        let mut g = Graph::new(Pipeline::new("t"));
        let s = g.add_source("img", Type::new("image"), (0., 0.));
        let u = unwritten(&g.pipeline, &c);
        assert_eq!(u.iter().map(|u| u.label.as_str()).collect::<Vec<_>>(), ["img (source)"]);
        g.add_output(&ItemId::Source(s), 0, &c).unwrap();
        assert!(unwritten(&g.pipeline, &c).is_empty());
    }

    #[test]
    fn one_output_writes_what_is_selected_else_the_end_of_the_chain() {
        let mut c = Catalog::new([Type::new("image")]);
        for (id, title) in [("blur", "Blur"), ("otsu", "Otsu")] {
            c.add(
                OpSpec::new(id, title).input(PortSpec::new("image", "image")).output(PortSpec::new("image", "image")),
            )
            .unwrap();
        }
        let mut g = Graph::new(Pipeline::new("t"));
        let s = ItemId::Source(g.add_source("img_ch0", Type::new("image"), (0., 0.)));
        let a = ItemId::Node(g.add_node(c.get("blur").unwrap(), (260., 0.)));
        let b = ItemId::Node(g.add_node(c.get("otsu").unwrap(), (520., 0.)));
        g.connect((&s, 0), (&a, 0), &c).unwrap();
        g.connect((&a, 0), (&b, 0), &c).unwrap();
        // Nothing selected: the end of the chain, never a source
        assert_eq!(next(&g.pipeline, &c, &[]).map(|u| u.item), Some(b.clone()));
        // A step selected: that step
        assert_eq!(next(&g.pipeline, &c, &[a.clone()]).map(|u| u.item), Some(a.clone()));
        // The source selected: the source
        assert_eq!(next(&g.pipeline, &c, &[s.clone()]).map(|u| u.item), Some(s));
        // Its end written: nothing more at the end
        g.add_output(&b, 0, &c).unwrap();
        assert_eq!(next(&g.pipeline, &c, &[]), None);
    }
}
