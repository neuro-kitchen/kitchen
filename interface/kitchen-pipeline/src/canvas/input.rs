//! Mouse, wheel, and keyboard input handlers for [`GraphCanvas`].

use std::collections::BTreeSet;

use gpui_kit::{
    Context, KeyDownEvent, KeyUpEvent, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ScrollEvent, Window,
    px,
};

use super::{DRAG_SLOP, Drag, GraphCanvas, NODE_W, snap};
use crate::graph::ItemId;

impl GraphCanvas {
    // ------------------------------------------------------------------------
    // Input
    // ------------------------------------------------------------------------

    pub(super) fn on_down(&mut self, e: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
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

    pub(super) fn on_move(&mut self, e: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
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

    pub(super) fn on_up(&mut self, e: &MouseUpEvent, _: &mut Window, cx: &mut Context<Self>) {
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

    pub(super) fn on_wheel(&mut self, e: &ScrollEvent, _: &mut Window, cx: &mut Context<Self>) {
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

    pub(super) fn on_key(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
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

    pub(super) fn on_key_up(&mut self, e: &KeyUpEvent, _: &mut Window, _: &mut Context<Self>) {
        if e.keystroke.key == "space" {
            self.space = false;
        }
    }
}
