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
}
