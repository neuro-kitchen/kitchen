//! Edge geometry, flow animation, [`Render`] for [`GraphCanvas`] and [`DragGhost`], and tests.

use gpui_kit::component::v_flex;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Bounds, Context, FontWeight, InteractiveElement as _, IntoElement, MouseButton, ParentElement as _, PathBuilder,
    Render, SharedString, Styled as _, Window, canvas, div, fill, point, px, size,
};
use kitchen_ui::theme::{self, color};

use super::{Drag, EdgeLine, FLOW_DOT, FLOW_STEP, GRID, GraphCanvas, MAP_H, MAP_W, NODE_H, NODE_W, OpDrag, SNAP};
use crate::doc::NodeState;
use crate::graph::ItemId;

pub(super) fn snap(v: f32) -> f32 {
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
