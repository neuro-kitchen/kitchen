//! The gallery's Live page: the widgets of a live session (kind chips, tiles, help dots, a page
//! bar, a nudge, cut text) and the track timeline with a sample session.

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, IntoElement, ParentElement as _, SharedString, Styled as _, div,
    px,
};
use kitchen_ui::theme::{self, color};
use kitchen_ui::tracks::{Mark, MarkShape, TrackGroup, TrackLane, TrackTimeline, Tracks};
use kitchen_ui::widgets::{
    Chip, PageItem, Section, Tone, help_dot, kind_chips, metric_tile, nudge, page_bar, tile_grid, truncated,
};

/// A session's timeline: two devices (ephys with two streams, video with one) and the session's
/// runs, notes, revisions and epochs.
pub fn sample_tracks() -> Tracks {
    let seg = |a: f64, b: f64, c| Mark::new(MarkShape::Segment, a, b, c);
    let lane = |id: &str, detail: &str, marks: Vec<Mark>| TrackLane {
        id: id.to_string().into(),
        title: id.to_string().into(),
        detail: Some(detail.to_string().into()),
        marks,
    };
    Tracks {
        groups: vec![
            TrackGroup {
                id: "session".into(),
                title: "Session".into(),
                detail: None,
                color: None,
                marks: vec![],
                lanes: vec![
                    lane(
                        "runs",
                        "",
                        vec![
                            Mark::new(MarkShape::Hatched, 0., 60., color::success()).tip("preview"),
                            seg(60., 420., color::danger()).tip("run_1_baseline"),
                        ],
                    ),
                    lane("marks", "", vec![Mark::new(MarkShape::Flag, 200., 200., color::warning()).label("stim on")]),
                    lane(
                        "revisions",
                        "",
                        vec![Mark::new(MarkShape::Diamond, 300., 300., color::accent()).tip("rev 2: highpass 250 Hz")],
                    ),
                    lane(
                        "epochs",
                        "",
                        vec![Mark::new(MarkShape::Span, 120., 240., color::info()).label("baseline 2:00–4:00")],
                    ),
                ],
            },
            TrackGroup {
                id: "ephys-01".into(),
                title: "ephys-01".into(),
                detail: Some("385 ch".into()),
                color: Some(color::data(0)),
                marks: vec![],
                lanes: vec![
                    lane("filtered", "30 kHz", vec![seg(0., 420., color::data(0))]),
                    lane("spikes", "events", vec![seg(60., 420., color::data(1))]),
                ],
            },
            TrackGroup {
                id: "video-01".into(),
                title: "video-01".into(),
                detail: Some("119 fps".into()),
                color: Some(color::data(2)),
                marks: vec![],
                lanes: vec![lane("cam0", "", vec![seg(5., 420., color::data(2))])],
            },
        ],
        start: 0.,
        end: 480.,
        window: Some((400., 420.)),
        head: Some(420.),
    }
}

/// The timeline, filled.
pub fn new_tracks(cx: &mut App) -> Entity<TrackTimeline> {
    cx.new(|cx| {
        let mut t = TrackTimeline::new("Timeline", true);
        t.set_tracks(sample_tracks(), cx);
        t.set_clocks(vec!["Session clock".into(), "ephys-01 samples".into()], 0, cx);
        t.set_summary(Some("1 run · 1 note · 1 revision".into()), cx);
        t
    })
}

/// The page.
pub fn page<V: 'static>(tracks: &Entity<TrackTimeline>, _: &mut Context<V>) -> AnyElement {
    let chips = kind_chips(
        "kinds",
        vec![
            Chip::new("traces", "Traces"),
            Chip::new("heatmap", "Heatmap"),
            Chip::new("raster", "Raster").disabled("Samples draw no raster"),
        ],
        Some(SharedString::from("traces")),
        |_, _, _| {},
    );
    let tiles = tile_grid()
        .child(metric_tile("Ingest", "30 000").unit("Hz").note("0 lost").tone(Tone::Good))
        .child(metric_tile("Device → screen", "18").unit("ms p50").note("41 ms p99"))
        .child(metric_tile("Dropped · late", "0 · 3").tone(Tone::Warn))
        .child(metric_tile("Disk", "412").unit("GB free"));
    let pages = page_bar(
        "pages",
        vec![
            PageItem::new("session", "Session"),
            PageItem::new("nwb", "NWB metadata").owner("neuroscience").badge("4 to fill", Tone::Warn),
        ],
        "nwb",
        |_, _, _| {},
    );
    let left = v_flex()
        .w(px(420.))
        .gap(px(theme::LG))
        .child(Section::new("Kind chips").child(chips))
        .child(Section::new("Help dot").child(h_flex().gap(px(theme::XS)).child("int16").child(help_dot(
            "help-int16",
            "Whole numbers from −32 768 to 32 767, two bytes each: what most acquisition boards store.",
        ))))
        .child(
            Section::new("Cut text")
                .child(div().w(px(160.)).child(truncated("cut", "mouse04_closed_loop_session_2026-12-11"))),
        )
        .child(Section::new("Nudge").child(nudge(
            "nudge",
            "NWB metadata is not complete",
            "4 required fields are empty. Record now and fill them in later, or fill them in first.",
            "Fill in now",
            "Record anyway",
            |_, _, _, _| {},
        )));
    v_flex()
        .size_full()
        .gap(px(theme::PANE_GAP))
        .child(
            h_flex()
                .flex_1()
                .min_h_0()
                .gap(px(theme::LG))
                .child(pages)
                .child(left)
                .child(v_flex().flex_1().min_w_0().child(Section::new("Metric tiles").child(tiles))),
        )
        .child(div().h(px(220.)).flex_none().child(tracks.clone()))
        .into_any_element()
}
