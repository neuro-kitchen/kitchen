//! The timeline drawn: a header (collapse, title, the clock), the axis, one row per group or
//! lane, the window bracket and the head over the tracks.

use gpui_kit::assets::IconName;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, EventEmitter, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _, Render,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, px, relative,
};

use super::model::{Folds, Mark, MarkShape, Row, Tracks, axis_ticks, frac, rows};
use crate::theme::{self, color};
use crate::widgets::MenuSelect;

/// A row's height (px).
pub const TRACK_ROW_H: f32 = 22.;
/// The names' column (px).
pub const TRACK_LABEL_W: f32 = 180.;
const HEADER_H: f32 = 28.;
const AXIS_H: f32 = 18.;

/// What the person did on the timeline.
#[derive(Clone, Debug, PartialEq)]
pub enum TracksEvent {
    /// A mark clicked: its group, its lane (none: the group's own), its index there.
    Mark {
        /// The group's id.
        group: SharedString,
        /// The lane's id (none: the group's own row).
        lane: Option<SharedString>,
        /// The mark's index on that row.
        index: usize,
    },
    /// Another clock picked (its index in the list given).
    Clock(usize),
    /// The timeline collapsed to its header, or opened.
    Collapsed(bool),
}

/// The timeline.
pub struct TrackTimeline {
    title: SharedString,
    tracks: Tracks,
    folds: Folds,
    collapsed: bool,
    clocks: Vec<SharedString>,
    clock: usize,
    /// Something the app puts at the header's right (a "follow" toggle, a count).
    summary: Option<SharedString>,
}

impl EventEmitter<TracksEvent> for TrackTimeline {}

impl TrackTimeline {
    /// An empty timeline titled `title`; groups open until folded when `open_by_default`.
    pub fn new(title: impl Into<SharedString>, open_by_default: bool) -> Self {
        Self {
            title: title.into(),
            tracks: Tracks::default(),
            folds: Folds::new(open_by_default),
            collapsed: false,
            clocks: Vec::new(),
            clock: 0,
            summary: None,
        }
    }

    /// Show `tracks` (the folds stay).
    pub fn set_tracks(&mut self, tracks: Tracks, cx: &mut Context<Self>) {
        if self.tracks != tracks {
            self.tracks = tracks;
            cx.notify();
        }
    }

    /// The clocks it can read in, `selected` the current one.
    pub fn set_clocks(&mut self, clocks: Vec<SharedString>, selected: usize, cx: &mut Context<Self>) {
        self.clocks = clocks;
        self.clock = selected;
        cx.notify();
    }

    /// A short summary at the header's right.
    pub fn set_summary(&mut self, summary: Option<SharedString>, cx: &mut Context<Self>) {
        self.summary = summary;
        cx.notify();
    }

    /// Which groups are open.
    pub fn folds(&self) -> &Folds {
        &self.folds
    }

    /// Open or fold `group`.
    pub fn toggle_group(&mut self, group: &str, cx: &mut Context<Self>) {
        self.folds.toggle(group);
        cx.notify();
    }

    /// Whether only the header shows.
    pub fn collapsed(&self) -> bool {
        self.collapsed
    }

    /// Show only the header, or everything.
    pub fn set_collapsed(&mut self, collapsed: bool, cx: &mut Context<Self>) {
        if self.collapsed != collapsed {
            self.collapsed = collapsed;
            cx.emit(TracksEvent::Collapsed(collapsed));
            cx.notify();
        }
    }

    /// The height it wants (px): the header, and when open the axis and its rows.
    pub fn wanted_height(&self) -> f32 {
        if self.collapsed {
            HEADER_H
        } else {
            HEADER_H + AXIS_H + rows(&self.tracks, &self.folds).len() as f32 * TRACK_ROW_H + theme::XS
        }
    }

    fn header(&self, cx: &mut Context<Self>) -> AnyElement {
        let collapsed = self.collapsed;
        let me = cx.entity().downgrade();
        let clock = (self.clocks.len() > 1).then(|| {
            let me = me.clone();
            div().w(px(170.)).child(MenuSelect::new(
                "tracks-clock",
                self.clocks.clone(),
                Some(self.clock),
                move |i, _, cx| {
                    let _ = me.update(cx, |t, cx| {
                        t.clock = i;
                        cx.emit(TracksEvent::Clock(i));
                        cx.notify();
                    });
                },
            ))
        });
        h_flex()
            .id("tracks-header")
            .flex_none()
            .h(px(HEADER_H))
            .px(px(theme::SM))
            .gap(px(theme::SM))
            .items_center()
            .border_b_1()
            .border_color(color::border())
            .child(
                div()
                    .id("tracks-collapse")
                    .cursor_pointer()
                    .tooltip(move |window, cx| {
                        Tooltip::new(if collapsed { "Show the timeline" } else { "Fold the timeline to this line" })
                            .build(window, cx)
                    })
                    .on_click(cx.listener(move |t, _, _, cx| t.set_collapsed(!collapsed, cx)))
                    .child(Icon::new(if collapsed { IconName::ChevronRight } else { IconName::ChevronDown }).xsmall()),
            )
            .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).child(self.title.clone()))
            .children(clock)
            .child(div().flex_1())
            .children(
                self.summary
                    .clone()
                    .map(|s| div().min_w_0().truncate().text_xs().text_color(color::text_muted()).child(s)),
            )
            .into_any_element()
    }

    fn axis(&self) -> impl IntoElement {
        let (t0, t1) = (self.tracks.start, self.tracks.end);
        let ticks = axis_ticks(t0, t1, 8).into_iter().map(move |(t, label)| {
            div()
                .absolute()
                .left(relative(frac(t, t0, t1)))
                .top_0()
                .h_full()
                .border_l_1()
                .border_color(color::border())
                .pl(px(2.))
                .text_xs()
                .text_color(color::text_muted())
                .whitespace_nowrap()
                .child(label)
        });
        h_flex()
            .flex_none()
            .h(px(AXIS_H))
            .child(div().flex_none().w(px(TRACK_LABEL_W)))
            .child(div().relative().flex_1().h_full().overflow_hidden().children(ticks))
    }

    fn mark(&self, key: String, mark: &Mark, event: TracksEvent, cx: &mut Context<Self>) -> AnyElement {
        let (t0, t1) = (self.tracks.start, self.tracks.end);
        let left = frac(mark.start, t0, t1);
        let width = (frac(mark.end, t0, t1) - left).max(0.002);
        let c = mark.color;
        let base = div().id(SharedString::from(key)).absolute().left(relative(left)).cursor_pointer();
        let el = match mark.shape {
            MarkShape::Segment => base.w(relative(width)).top(px(7.)).h(px(8.)).rounded(px(2.)).bg(c),
            MarkShape::Hatched => base
                .w(relative(width))
                .top(px(7.))
                .h(px(8.))
                .rounded(px(2.))
                .bg(c.opacity(0.3))
                .border_1()
                .border_color(c.opacity(0.8)),
            MarkShape::Tick => base.w(px(1.)).top(px(4.)).h(px(14.)).bg(c),
            MarkShape::Flag => base
                .top(px(2.))
                .h(px(18.))
                .border_l_2()
                .border_color(c)
                .pl(px(2.))
                .text_xs()
                .text_color(c)
                .whitespace_nowrap()
                .children(mark.label.clone()),
            MarkShape::Diamond => base.ml(px(-5.)).top(px(3.)).text_xs().text_color(c).child("◆"),
            MarkShape::Span => base
                .w(relative(width))
                .top(px(3.))
                .h(px(16.))
                .px(px(3.))
                .rounded(px(3.))
                .bg(c.opacity(0.25))
                .border_1()
                .border_color(c.opacity(0.7))
                .overflow_hidden()
                .text_xs()
                .truncate()
                .children(mark.label.clone()),
        };
        el.when_some(mark.tip.clone(), |d, tip| {
            d.tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
        })
        .on_click(cx.listener(move |_, _, _, cx| cx.emit(event.clone())))
        .into_any_element()
    }

    fn row(&self, i: usize, row: &Row, cx: &mut Context<Self>) -> AnyElement {
        let (label, marks, group_id, lane_id, openable, open, indent) = match row {
            Row::Group { group, open, marks } => {
                let g = &self.tracks.groups[*group];
                let dot = g.color.map(|c| div().flex_none().size(px(8.)).rounded_full().bg(c));
                let label = h_flex()
                    .min_w_0()
                    .gap(px(theme::XS))
                    .children(dot)
                    .child(div().min_w_0().truncate().text_sm().child(g.title.clone()))
                    .children(
                        g.detail.clone().map(|d| div().flex_none().text_xs().text_color(color::text_muted()).child(d)),
                    );
                (label, marks.clone(), g.id.clone(), None, g.lanes.len() > 1, *open, 0.)
            }
            Row::Lane { group, lane } => {
                let g = &self.tracks.groups[*group];
                let l = &g.lanes[*lane];
                let label = h_flex()
                    .min_w_0()
                    .gap(px(theme::XS))
                    .child(div().min_w_0().truncate().text_xs().child(l.title.clone()))
                    .children(
                        l.detail.clone().map(|d| div().flex_none().text_xs().text_color(color::text_muted()).child(d)),
                    );
                (label, l.marks.clone(), g.id.clone(), Some(l.id.clone()), false, false, 18.)
            }
        };
        let chevron = openable.then(|| {
            let g = group_id.clone();
            div()
                .id(SharedString::from(format!("tracks-fold-{g}")))
                .flex_none()
                .cursor_pointer()
                .on_click(cx.listener(move |t, _, _, cx| t.toggle_group(&g, cx)))
                .child(Icon::new(if open { IconName::ChevronDown } else { IconName::ChevronRight }).xsmall())
        });
        let marks: Vec<AnyElement> = marks
            .iter()
            .enumerate()
            .map(|(k, m)| {
                let event = TracksEvent::Mark { group: group_id.clone(), lane: lane_id.clone(), index: k };
                self.mark(format!("tracks-m-{i}-{k}"), m, event, cx)
            })
            .collect();
        h_flex()
            .flex_none()
            .h(px(TRACK_ROW_H))
            .border_b_1()
            .border_color(color::border().opacity(0.5))
            .child(
                h_flex()
                    .flex_none()
                    .w(px(TRACK_LABEL_W))
                    .min_w_0()
                    .pl(px(theme::SM + indent))
                    .pr(px(theme::XS))
                    .gap(px(theme::XS))
                    .children(chevron)
                    .child(label),
            )
            .child(div().relative().flex_1().h_full().overflow_hidden().children(marks))
            .into_any_element()
    }

    /// The window bracket and the head, over the tracks' column.
    fn overlay(&self) -> Option<impl IntoElement> {
        let (t0, t1) = (self.tracks.start, self.tracks.end);
        let window = self.tracks.window.map(|(a, b)| {
            let left = frac(a, t0, t1);
            div()
                .absolute()
                .top_0()
                .h_full()
                .left(relative(left))
                .w(relative((frac(b, t0, t1) - left).max(0.002)))
                .bg(color::accent().opacity(0.08))
                .border_l_1()
                .border_r_1()
                .border_color(color::accent())
        });
        let head = self
            .tracks
            .head
            .map(|t| div().absolute().top_0().h_full().left(relative(frac(t, t0, t1))).w(px(1.)).bg(color::danger()));
        (window.is_some() || head.is_some()).then(|| {
            h_flex()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .child(div().flex_none().w(px(TRACK_LABEL_W)))
                .child(div().relative().flex_1().h_full().children(window).children(head))
        })
    }
}

impl Render for TrackTimeline {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let header = self.header(cx);
        let body = if self.collapsed {
            None
        } else {
            let rows = rows(&self.tracks, &self.folds);
            let mut drawn = Vec::with_capacity(rows.len());
            for (i, r) in rows.iter().enumerate() {
                drawn.push(self.row(i, r, cx));
            }
            Some(
                v_flex()
                    .id("tracks-body")
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(self.axis())
                    .children(drawn)
                    .children(self.overlay()),
            )
        };
        v_flex().size_full().bg(color::panel()).child(header).children(body)
    }
}
