//! The pipeline as the canvas sees it: kitchen's [`Pipeline`] (the file every app reads and runs),
//! drawn as items with typed ports, and the edits the canvas and the inspector make to it.
//!
//! An item is a source (one output: what the app feeds in), an operation node (its op's inputs
//! and outputs, from the [`Catalog`]) or an output (one input: what the pipeline writes). An edge
//! carries an output port into an input port when the types fit ([`Type::feeds`]), replacing what
//! that input had. Positions are the file's own ([`Node::at`], [`Pipeline::layout`]); an item
//! without one is placed by its depth in the graph.
//!
//! Every function here is plain data in, data out: the canvas holds the [`Graph`] in a
//! [`crate::PipelineDoc`], which keeps the undo history.

use std::collections::{BTreeMap, BTreeSet};

use kitchen_contract::{Catalog, Endpoint, Node, OpSpec, ParamValue, Pipeline, Type};

/// Spacing of items placed by depth (canvas units).
pub const COLUMN: f32 = 260.;
/// Spacing of items in a column (canvas units).
pub const ROW: f32 = 140.;

/// An item on the canvas.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ItemId {
    /// A source, by name.
    Source(String),
    /// An operation node, by id.
    Node(String),
    /// An output, by name.
    Output(String),
}

impl ItemId {
    /// A key unique across kinds (element ids, maps).
    pub fn key(&self) -> String {
        match self {
            ItemId::Source(n) => format!("source.{n}"),
            ItemId::Node(n) => format!("node.{n}"),
            ItemId::Output(n) => format!("output.{n}"),
        }
    }

    /// Its name or id.
    pub fn name(&self) -> &str {
        match self {
            ItemId::Source(n) | ItemId::Node(n) | ItemId::Output(n) => n,
        }
    }
}

/// A port of an item: its name (empty for a source's or an output's one port), its type (`None`:
/// takes anything) and whether it may stay empty.
#[derive(Clone, Debug, PartialEq)]
pub struct Port {
    /// Its name (`image`), empty for a source's output or an output's input.
    pub name: String,
    /// What it carries; `None`: anything (an output's input).
    pub ty: Option<Type>,
    /// An input that may stay unconnected.
    pub optional: bool,
}

/// The pipeline, its catalog, and the canvas's questions and edits.
#[derive(Clone, Debug)]
pub struct Graph {
    /// The file.
    pub pipeline: Pipeline,
}

impl Graph {
    /// The graph of `pipeline`.
    pub fn new(pipeline: Pipeline) -> Self {
        Self { pipeline }
    }

    /// Every item: sources, then nodes, then outputs (each in name order).
    pub fn items(&self) -> Vec<ItemId> {
        let p = &self.pipeline;
        p.sources
            .keys()
            .map(|n| ItemId::Source(n.clone()))
            .chain(p.nodes.keys().map(|n| ItemId::Node(n.clone())))
            .chain(p.outputs.keys().map(|n| ItemId::Output(n.clone())))
            .collect()
    }

    /// Whether `item` is in the graph.
    pub fn contains(&self, item: &ItemId) -> bool {
        let p = &self.pipeline;
        match item {
            ItemId::Source(n) => p.sources.contains_key(n),
            ItemId::Node(n) => p.nodes.contains_key(n),
            ItemId::Output(n) => p.outputs.contains_key(n),
        }
    }

    /// The op of node `id`, when the catalog has it.
    pub fn spec<'a>(&self, id: &str, catalog: &'a Catalog) -> Option<&'a OpSpec> {
        self.pipeline.nodes.get(id).and_then(|n| catalog.get(&n.op))
    }

    /// `item`'s inputs.
    pub fn inputs(&self, item: &ItemId, catalog: &Catalog) -> Vec<Port> {
        match item {
            ItemId::Source(_) => Vec::new(),
            ItemId::Output(_) => vec![Port { name: String::new(), ty: None, optional: false }],
            ItemId::Node(id) => self
                .spec(id, catalog)
                .map(|s| {
                    s.inputs
                        .iter()
                        .map(|p| Port { name: p.name.clone(), ty: Some(p.ty.clone()), optional: p.optional })
                        .collect()
                })
                .unwrap_or_default(),
        }
    }

    /// `item`'s outputs.
    pub fn outputs(&self, item: &ItemId, catalog: &Catalog) -> Vec<Port> {
        match item {
            ItemId::Source(n) => self
                .pipeline
                .sources
                .get(n)
                .map(|t| vec![Port { name: String::new(), ty: Some(t.clone()), optional: false }])
                .unwrap_or_default(),
            ItemId::Output(_) => Vec::new(),
            ItemId::Node(id) => self
                .spec(id, catalog)
                .map(|s| {
                    s.outputs
                        .iter()
                        .map(|p| Port { name: p.name.clone(), ty: Some(p.ty.clone()), optional: p.optional })
                        .collect()
                })
                .unwrap_or_default(),
        }
    }

    /// The endpoint of output port `port` of `item`.
    pub fn out_endpoint(&self, item: &ItemId, port: usize, catalog: &Catalog) -> Option<Endpoint> {
        match item {
            ItemId::Source(n) => (port == 0).then(|| Endpoint::source(n.clone())),
            ItemId::Output(_) => None,
            ItemId::Node(id) => {
                self.outputs(item, catalog).get(port).map(|p| Endpoint::port(id.clone(), p.name.clone()))
            }
        }
    }

    /// The item and output port an endpoint names.
    pub fn from_endpoint(&self, e: &Endpoint, catalog: &Catalog) -> Option<(ItemId, usize)> {
        match &e.port {
            None => self.pipeline.sources.contains_key(&e.node).then(|| (ItemId::Source(e.node.clone()), 0)),
            Some(port) => {
                let item = ItemId::Node(e.node.clone());
                let i = self.outputs(&item, catalog).iter().position(|p| &p.name == port)?;
                Some((item, i))
            }
        }
    }

    /// What feeds input `port` of `item`.
    pub fn feed(&self, item: &ItemId, port: usize, catalog: &Catalog) -> Option<Endpoint> {
        match item {
            ItemId::Source(_) => None,
            ItemId::Output(n) => self.pipeline.outputs.get(n).cloned(),
            ItemId::Node(id) => {
                let name = self.inputs(item, catalog).get(port)?.name.clone();
                let to = Endpoint::port(id.clone(), name);
                self.pipeline.edges.iter().find(|e| e.1 == to).map(|e| e.0.clone())
            }
        }
    }

    /// Every connection as drawn: (from item, its output port) → (to item, its input port).
    pub fn links(&self, catalog: &Catalog) -> Vec<((ItemId, usize), (ItemId, usize))> {
        let mut out = Vec::new();
        for e in &self.pipeline.edges {
            let Some(from) = self.from_endpoint(&e.0, catalog) else { continue };
            let Some(port) = &e.1.port else { continue };
            let to = ItemId::Node(e.1.node.clone());
            if let Some(i) = self.inputs(&to, catalog).iter().position(|p| &p.name == port) {
                out.push((from, (to, i)));
            }
        }
        for (name, e) in &self.pipeline.outputs {
            if let Some(from) = self.from_endpoint(e, catalog) {
                out.push((from, (ItemId::Output(name.clone()), 0)));
            }
        }
        out
    }

    /// Whether output port `from_port` of `from` fits input `to_port` of `to`.
    pub fn fits(
        &self,
        (from, from_port): (&ItemId, usize),
        (to, to_port): (&ItemId, usize),
        catalog: &Catalog,
    ) -> bool {
        let Some(out) = self.outputs(from, catalog).get(from_port).cloned() else { return false };
        let Some(input) = self.inputs(to, catalog).get(to_port).cloned() else { return false };
        match (out.ty, input.ty) {
            (_, None) => true,
            (Some(o), Some(i)) => o.feeds(&i),
            (None, Some(_)) => false,
        }
    }

    /// The first input of `to` that output `from_port` of `from` fits: an empty one first.
    pub fn port_for(&self, (from, from_port): (&ItemId, usize), to: &ItemId, catalog: &Catalog) -> Option<usize> {
        let n = self.inputs(to, catalog).len();
        let fitting: Vec<usize> = (0..n).filter(|&i| self.fits((from, from_port), (to, i), catalog)).collect();
        fitting.iter().copied().find(|&i| self.feed(to, i, catalog).is_none()).or(fitting.first().copied())
    }

    /// Items `item` reads from, directly or not.
    pub fn upstream(&self, item: &ItemId, catalog: &Catalog) -> BTreeSet<ItemId> {
        let links = self.links(catalog);
        let mut seen = BTreeSet::new();
        let mut todo = vec![item.clone()];
        while let Some(i) = todo.pop() {
            for (from, to) in &links {
                if to.0 == i && seen.insert(from.0.clone()) {
                    todo.push(from.0.clone());
                }
            }
        }
        seen
    }

    /// Items that read `item`, directly or not.
    pub fn downstream(&self, item: &ItemId, catalog: &Catalog) -> BTreeSet<ItemId> {
        let links = self.links(catalog);
        let mut seen = BTreeSet::new();
        let mut todo = vec![item.clone()];
        while let Some(i) = todo.pop() {
            for (from, to) in &links {
                if from.0 == i && seen.insert(to.0.clone()) {
                    todo.push(to.0.clone());
                }
            }
        }
        seen
    }

    /// Connects output `from_port` of `from` to input `to_port` of `to`, replacing its feed.
    pub fn connect(
        &mut self,
        (from, from_port): (&ItemId, usize),
        (to, to_port): (&ItemId, usize),
        catalog: &Catalog,
    ) -> Result<(), String> {
        if from == to {
            return Err("an item cannot feed itself".into());
        }
        if !self.fits((from, from_port), (to, to_port), catalog) {
            let out =
                self.outputs(from, catalog).get(from_port).and_then(|p| p.ty.clone()).map(|t| t.0).unwrap_or_default();
            let inp = self.inputs(to, catalog).get(to_port).and_then(|p| p.ty.clone()).map(|t| t.0).unwrap_or_default();
            return Err(format!("{out} does not fit an input that takes {inp}"));
        }
        if self.upstream(from, catalog).contains(to) {
            return Err("that would make a loop".into());
        }
        let ep = self.out_endpoint(from, from_port, catalog).ok_or("no such output")?;
        match to {
            ItemId::Output(n) => {
                self.pipeline.outputs.insert(n.clone(), ep);
            }
            ItemId::Node(id) => {
                let name = self.inputs(to, catalog)[to_port].name.clone();
                self.pipeline.connect(ep, Endpoint::port(id.clone(), name));
            }
            ItemId::Source(_) => return Err("a source has no input".into()),
        }
        Ok(())
    }

    /// Empties input `port` of `item` (an output: it is removed, having nothing to write).
    pub fn disconnect(&mut self, item: &ItemId, port: usize, catalog: &Catalog) {
        match item {
            ItemId::Output(n) => {
                self.pipeline.outputs.remove(n);
                self.pipeline.layout.outputs.remove(n);
            }
            ItemId::Node(id) => {
                if let Some(p) = self.inputs(item, catalog).get(port) {
                    let to = Endpoint::port(id.clone(), p.name.clone());
                    self.pipeline.edges.retain(|e| e.1 != to);
                }
            }
            ItemId::Source(_) => {}
        }
    }

    /// Removes `item`, its edges and the outputs it fed.
    pub fn remove(&mut self, item: &ItemId) {
        let p = &mut self.pipeline;
        match item {
            ItemId::Source(n) => {
                p.sources.remove(n);
                p.layout.sources.remove(n);
                p.edges.retain(|e| !(e.0.node == *n && e.0.port.is_none()));
                let gone: Vec<String> = p
                    .outputs
                    .iter()
                    .filter(|(_, e)| e.node == *n && e.port.is_none())
                    .map(|(k, _)| k.clone())
                    .collect();
                for k in gone {
                    p.outputs.remove(&k);
                    p.layout.outputs.remove(&k);
                }
            }
            ItemId::Node(id) => {
                p.nodes.remove(id);
                p.edges.retain(|e| !((e.0.node == *id && e.0.port.is_some()) || e.1.node == *id));
                let gone: Vec<String> = p
                    .outputs
                    .iter()
                    .filter(|(_, e)| e.node == *id && e.port.is_some())
                    .map(|(k, _)| k.clone())
                    .collect();
                for k in gone {
                    p.outputs.remove(&k);
                    p.layout.outputs.remove(&k);
                }
            }
            ItemId::Output(n) => {
                p.outputs.remove(n);
                p.layout.outputs.remove(n);
            }
        }
    }

    /// Removes node `id`, reconnecting what fed its first input to what its outputs fed, where
    /// the types fit (Delete; Shift+Delete removes it alone).
    pub fn remove_bridging(&mut self, item: &ItemId, catalog: &Catalog) {
        let ItemId::Node(id) = item else {
            self.remove(item);
            return;
        };
        let feed = self.feed(item, 0, catalog);
        let readers: Vec<(ItemId, usize)> =
            self.links(catalog).into_iter().filter(|(f, _)| f.0 == *item).map(|(_, t)| t).collect();
        let feed_item = feed.as_ref().and_then(|e| self.from_endpoint(e, catalog));
        let _ = id;
        self.remove(item);
        if let Some((fi, fp)) = feed_item {
            for (to, port) in readers {
                if self.contains(&to) && self.fits((&fi, fp), (&to, port), catalog) {
                    let _ = self.connect((&fi, fp), (&to, port), catalog);
                } else if let ItemId::Output(n) = &to {
                    // An output whose node went: written from the node's feed when it fits
                    if let Some(e) = self.out_endpoint(&fi, fp, catalog) {
                        self.pipeline.outputs.insert(n.clone(), e);
                    }
                }
            }
        }
    }

    /// A node id not yet used, from `base` (`gaussian_blur`, `gaussian_blur_2`, …).
    pub fn fresh_id(&self, base: &str) -> String {
        let base: String = base
            .rsplit(':')
            .next()
            .unwrap_or(base)
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() || c == '_' { c } else { '_' })
            .collect();
        let taken = |s: &str| self.pipeline.nodes.contains_key(s) || self.pipeline.sources.contains_key(s);
        if !taken(&base) {
            return base;
        }
        (2..).map(|i| format!("{base}_{i}")).find(|s| !taken(s)).unwrap_or(base)
    }

    /// An output name not yet used, from `base`.
    pub fn fresh_output(&self, base: &str) -> String {
        if !self.pipeline.outputs.contains_key(base) {
            return base.to_string();
        }
        (2..)
            .map(|i| format!("{base}_{i}"))
            .find(|s| !self.pipeline.outputs.contains_key(s))
            .unwrap_or_else(|| base.to_string())
    }

    /// Adds a node running `op` at `at`; its id.
    pub fn add_node(&mut self, op: &OpSpec, at: (f32, f32)) -> String {
        let id = self.fresh_id(&op.id);
        let mut n = Node::new(op.id.clone());
        n.at = Some([at.0, at.1]);
        self.pipeline.nodes.insert(id.clone(), n);
        id
    }

    /// Adds a source `name` of `ty` at `at` (its name made unique).
    pub fn add_source(&mut self, name: &str, ty: Type, at: (f32, f32)) -> String {
        let name = self.fresh_id(name);
        self.pipeline.sources.insert(name.clone(), ty);
        self.pipeline.layout.sources.insert(name.clone(), [at.0, at.1]);
        name
    }

    /// Writes output port `port` of `item` as a new output, placed right of it; its name.
    pub fn add_output(&mut self, item: &ItemId, port: usize, catalog: &Catalog) -> Option<String> {
        let ep = self.out_endpoint(item, port, catalog)?;
        let base = match (item, &ep.port) {
            (ItemId::Node(id), Some(p)) => format!("{id}_{p}"),
            _ => ep.node.clone(),
        };
        let name = self.fresh_output(&base);
        let (x, y) = self.position(item, catalog);
        self.pipeline.outputs.insert(name.clone(), ep);
        self.pipeline.layout.outputs.insert(name.clone(), [x + COLUMN, y]);
        Some(name)
    }

    /// Sets parameter `name` of node `id` (`None`: back to its default).
    pub fn set_param(&mut self, id: &str, name: &str, value: Option<ParamValue>) {
        if let Some(n) = self.pipeline.nodes.get_mut(id) {
            match value {
                Some(v) => {
                    n.params.insert(name.to_string(), v);
                }
                None => {
                    n.params.remove(name);
                }
            }
        }
    }

    /// Turns node `id` on or off (off: it passes its input on).
    pub fn set_enabled(&mut self, id: &str, on: bool) {
        if let Some(n) = self.pipeline.nodes.get_mut(id) {
            n.enabled = on;
        }
    }

    /// Where `item` is drawn: its own place, else by its depth in the graph.
    pub fn position(&self, item: &ItemId, catalog: &Catalog) -> (f32, f32) {
        let p = &self.pipeline;
        let own = match item {
            ItemId::Source(n) => p.layout.sources.get(n).copied(),
            ItemId::Node(n) => p.nodes.get(n).and_then(|n| n.at),
            ItemId::Output(n) => p.layout.outputs.get(n).copied(),
        };
        if let Some([x, y]) = own {
            return (x, y);
        }
        self.auto_layout(catalog).get(item).copied().unwrap_or((0., 0.))
    }

    /// Every item's place by depth: sources in the first column, each node one column past what
    /// feeds it, outputs past their node; rows in name order.
    pub fn auto_layout(&self, catalog: &Catalog) -> BTreeMap<ItemId, (f32, f32)> {
        let links = self.links(catalog);
        let mut depth: BTreeMap<ItemId, usize> = self.items().into_iter().map(|i| (i, 0)).collect();
        // Longest path from a source; the graph has no loops (connect refuses them)
        for _ in 0..depth.len() {
            let mut changed = false;
            for (from, to) in &links {
                let d = depth.get(&from.0).copied().unwrap_or(0) + 1;
                if depth.get(&to.0).copied().unwrap_or(0) < d {
                    depth.insert(to.0.clone(), d);
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
        let mut rows: BTreeMap<usize, usize> = BTreeMap::new();
        depth
            .into_iter()
            .map(|(item, d)| {
                let r = rows.entry(d).or_default();
                let at = (d as f32 * COLUMN, *r as f32 * ROW);
                *r += 1;
                (item, at)
            })
            .collect()
    }

    /// Moves `item` to `at`.
    pub fn set_position(&mut self, item: &ItemId, at: (f32, f32)) {
        let p = &mut self.pipeline;
        let v = [at.0, at.1];
        match item {
            ItemId::Source(n) => {
                p.layout.sources.insert(n.clone(), v);
            }
            ItemId::Node(n) => {
                if let Some(node) = p.nodes.get_mut(n) {
                    node.at = Some(v);
                }
            }
            ItemId::Output(n) => {
                p.layout.outputs.insert(n.clone(), v);
            }
        }
    }

    /// Gives every item without a place its place by depth (so dragging one moves only it).
    pub fn settle_positions(&mut self, catalog: &Catalog) {
        let auto = self.auto_layout(catalog);
        for item in self.items() {
            let has = match &item {
                ItemId::Source(n) => self.pipeline.layout.sources.contains_key(n),
                ItemId::Node(n) => self.pipeline.nodes.get(n).is_some_and(|n| n.at.is_some()),
                ItemId::Output(n) => self.pipeline.layout.outputs.contains_key(n),
            };
            if !has && let Some(&at) = auto.get(&item) {
                self.set_position(&item, at);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kitchen_contract::{ParamSpec, PortSpec};

    fn catalog() -> Catalog {
        let mut c = Catalog::new([Type::new("table"), Type::new("stats")]);
        c.add(
            OpSpec::new("t:describe", "Describe")
                .input(PortSpec::new("table", "table"))
                .output(PortSpec::new("result", "stats"))
                .param(ParamSpec::number("confidence", 0.95)),
        )
        .unwrap();
        c.add(
            OpSpec::new("t:filter", "Filter")
                .input(PortSpec::new("table", "table"))
                .output(PortSpec::new("table", "table")),
        )
        .unwrap();
        c
    }

    fn graph() -> Graph {
        let c = catalog();
        let mut g = Graph::new(Pipeline::new("t"));
        g.add_source("iris", Type::new("table"), (0., 0.));
        let f = g.add_node(c.get("t:filter").unwrap(), (260., 0.));
        let d = g.add_node(c.get("t:describe").unwrap(), (520., 0.));
        g.connect((&ItemId::Source("iris".into()), 0), (&ItemId::Node(f.clone()), 0), &c).unwrap();
        g.connect((&ItemId::Node(f), 0), (&ItemId::Node(d.clone()), 0), &c).unwrap();
        g.add_output(&ItemId::Node(d), 0, &c).unwrap();
        g
    }

    #[test]
    fn connects_by_type_and_refuses_misfits_and_loops() {
        let c = catalog();
        let mut g = graph();
        assert_eq!(g.links(&c).len(), 3);
        assert!(g.pipeline.check(&c).is_ok(), "{:?}", g.pipeline.check(&c).err());
        let (desc, filt) = (ItemId::Node("describe".into()), ItemId::Node("filter".into()));
        // stats does not feed a table input
        assert!(g.connect((&desc, 0), (&filt, 0), &c).is_err());
        // a second filter fed by the first, then the first fed by the second: a loop
        let f2 = ItemId::Node(g.add_node(c.get("t:filter").unwrap(), (0., 200.)));
        g.connect((&filt, 0), (&f2, 0), &c).unwrap();
        assert!(g.connect((&f2, 0), (&filt, 0), &c).unwrap_err().contains("loop"));
        assert_eq!(g.port_for((&ItemId::Source("iris".into()), 0), &f2, &c), Some(0));
    }

    #[test]
    fn removing_with_a_bridge_reconnects_around_the_node() {
        let c = catalog();
        let mut g = graph();
        g.remove_bridging(&ItemId::Node("filter".into()), &c);
        assert!(!g.pipeline.nodes.contains_key("filter"));
        assert_eq!(g.feed(&ItemId::Node("describe".into()), 0, &c), Some(Endpoint::source("iris")));
        // Removing the describe node takes its output with it
        g.remove(&ItemId::Node("describe".into()));
        assert!(g.pipeline.outputs.is_empty());
    }

    #[test]
    fn items_without_a_place_are_placed_by_depth() {
        let c = catalog();
        let mut g = graph();
        g.pipeline.layout = Default::default();
        for n in g.pipeline.nodes.values_mut() {
            n.at = None;
        }
        assert_eq!(g.position(&ItemId::Source("iris".into()), &c), (0., 0.));
        assert_eq!(g.position(&ItemId::Node("filter".into()), &c), (COLUMN, 0.));
        assert_eq!(g.position(&ItemId::Node("describe".into()), &c), (2. * COLUMN, 0.));
        g.settle_positions(&c);
        assert_eq!(g.pipeline.nodes["describe"].at, Some([2. * COLUMN, 0.]));
        // The layout round-trips through the file
        let back = Pipeline::from_json(&g.pipeline.to_json()).unwrap();
        assert_eq!(back, g.pipeline);
        assert_eq!(g.fresh_id("t:filter"), "filter_2");
    }
}
