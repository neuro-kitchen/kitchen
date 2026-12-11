//! Card rendering, parameter rows, item toolbar, floating controls, and minimap for [`GraphCanvas`].

use std::cell::Cell;
use std::collections::BTreeSet;
use std::rc::Rc;

use gpui_kit::TestSupportExt as _;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::Input;
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenu, PopupMenuItem};
use gpui_kit::component::{Icon, Selectable as _, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Bounds, Context, FontWeight, Hsla, InteractiveElement as _, IntoElement, MouseButton, ObjectFit,
    ParentElement as _, Pixels, SharedString, StatefulInteractiveElement as _, Styled as _, StyledImage as _,
    WeakEntity, canvas, div, fill, img, point, px, size,
};
use kitchen_contract::{ParamKind, ParamValue, Type};
use kitchen_ui::param_editor::label_of;
use kitchen_ui::theme::{self, color, fonts};
use kitchen_ui::widgets::{icon_button, scrub_field, scrub_label};

use super::{
    COMPACT_H, GraphCanvas, HANDLE_R, HEADER_H, MAP_H, MAP_W, NODE_W, PARAM_CONTROLS_ZOOM, PARAM_PAD, PARAM_ROW,
    PARAM_TEXT_ZOOM,
};
use crate::doc::{CardStyle, NodePreview, NodeState};
use crate::graph::ItemId;
use crate::params::{CardRow, ROWS_MAX};

impl GraphCanvas {
    // ------------------------------------------------------------------------
    // Drawing
    // ------------------------------------------------------------------------

    pub(super) fn highlight(&self, cx: &App) -> Option<BTreeSet<ItemId>> {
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
                        let sub = node
                            .and_then(|n| host.call_line(&n.op, &n.params))
                            .unwrap_or_else(|| format!("{} → {}", ins.join(", "), outs.join(", ")).into());
                        (title.into(), sub, host.family_icon(&s.family), accent)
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
    pub(super) fn card(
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
        let refused = matches!(state, Some(NodeState::Refused(_)));
        let status = state.map(|s| {
            let bad = matches!(s, NodeState::Failed(_));
            let warn = matches!(s, NodeState::Running(_) | NodeState::Queued | NodeState::Refused(_));
            let live = matches!(s, NodeState::Live(_));
            div()
                .flex_none()
                .min_w_0()
                .truncate()
                .text_size(px(10.0 * z))
                .text_color(if bad {
                    color::danger()
                } else if live {
                    color::success()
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
            .border_color(if selected {
                color::accent_mark()
            } else if refused {
                color::warning()
            } else {
                color::border()
            })
            .when(refused, |d| d.border_dashed())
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
                                        let _ = me.update(cx, |c, cx| {
                                            c.set_param(&node, &name, ParamValue::Text(o.clone()), cx)
                                        });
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
    pub(super) fn item_toolbar(
        &self,
        item: &ItemId,
        (sx, sy): (f32, f32),
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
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
    pub(super) fn controls(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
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

    pub(super) fn minimap(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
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
                (((x - ex0) * scale + 6.0, (y - ey0) * scale + 6.0, NODE_W * scale, self.height(i, cx) * scale), accent)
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
