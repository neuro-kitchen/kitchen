//! Headless UI tests: the gallery (every widget) drawn with each app palette and a few custom
//! accents, dark and light; the accent picker; a slider that follows a click; the code, diff and
//! chat pages in both themes, a hunk accepted, a prompt sent from the chat pane.

#[path = "../examples/gallery/view.rs"]
mod view;

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{
    AnyWindowHandle, AppContext as _, Bounds, Point, TestAppContext, WindowBounds, WindowOptions, point, px, size,
};
use kitchen_ui::chat::ChatMessage;
use kitchen_ui::theme::{self, Palette, Rgb};
use kitchen_ui::widgets::HunkDecision;

/// Draws a frame and lets the UI settle.
fn frame(cx: &mut TestAppContext, window: AnyWindowHandle) {
    cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
    cx.run_until_parked();
}

/// Opens the gallery in a test window, in the light theme.
fn open(cx: &mut TestAppContext) -> (AnyWindowHandle, gpui_kit::Entity<view::Gallery>) {
    let opening = cx.update(|cx| {
        gpui_kit::init(cx);
        theme::use_look(view::initial_look(false), cx);
        let bounds = Bounds { origin: Point::default(), size: size(px(1440.), px(860.)) };
        let options = WindowOptions { window_bounds: Some(WindowBounds::Windowed(bounds)), ..Default::default() };
        gpui_kit::open_window(options, cx, |window, cx| cx.new(|cx| view::Gallery::new(window, cx)))
    });
    cx.run_until_parked();
    let (window, gallery) = kitchen_ui::window::ready(opening).expect("open test window");
    frame(cx, window);
    (window, gallery)
}

#[gpui_kit::test]
fn gallery_draws_in_every_look_and_the_slider_follows_a_click(cx: &mut TestAppContext) {
    let (window, gallery) = open(cx);
    let accents = [None, Some(Rgb(0xfffacd)), Some(Rgb(0x0a1030)), Some(Rgb(0xff0000))];
    for p in Palette::APPS {
        for accent in accents {
            for dark in [true, false] {
                cx.update(|cx| theme::use_look(theme::look().with_palette(p).with_accent(accent).with_dark(dark), cx));
                frame(cx, window);
            }
        }
    }

    // Picking a suggested accent applies it; "App" goes back to the app's palette
    cx.update_window(window, |_, window, cx| window.click("accent-52b7be", cx)).unwrap();
    frame(cx, window);
    assert_eq!(cx.update(|_| theme::look().accent), Some(Rgb(0x52b7be)));
    cx.update_window(window, |_, window, cx| window.click("accent-app", cx)).unwrap();
    frame(cx, window);
    assert_eq!(cx.update(|_| theme::look().accent), None);

    // A click at three quarters of the track sets the value to about 0.75
    cx.update_window(window, |_, window, cx| {
        let b = window.find("gallery-level-track").bounds();
        window.click_at("gallery-level-track", point(b.size.width * 0.75, b.size.height / 2.), cx);
    })
    .unwrap();
    frame(cx, window);
    let level = cx.update(|cx| gallery.read(cx).level);
    assert!((level - 0.75).abs() < 0.03, "slider value after the click: {level}");
}

#[gpui_kit::test]
fn code_diff_and_chat_pages_draw_in_both_themes(cx: &mut TestAppContext) {
    let (window, gallery) = open(cx);
    for page in view::Page::ALL {
        cx.update_window(window, |_, window, cx| window.click(page_id(page), cx)).unwrap();
        frame(cx, window);
        assert_eq!(cx.update(|cx| gallery.read(cx).page), page);
        for dark in [true, false, true] {
            cx.update(|cx| theme::use_look(theme::look().with_dark(dark), cx));
            frame(cx, window);
        }
    }

    // The code page: the error is listed; the session diff has hunks to review
    cx.update_window(window, |_, window, cx| window.click("page-code", cx)).unwrap();
    frame(cx, window);
    let errors = cx.update(|cx| gallery.read(cx).code.read(cx).error_list().to_vec());
    assert_eq!(errors.len(), 1);
    assert_eq!(errors[0].0, 6);
    let hunks = cx.update(|cx| gallery.read(cx).session_diff.read(cx).diff().hunks.len());
    assert!(hunks >= 2, "the session diff has {hunks} hunks");
    let summary = cx.update(|cx| {
        gallery.read(cx).session_diff.read(cx).diff().lines.iter().any(|l| l.text.trim() == "cells: 2,539 → 2,712")
    });
    assert!(summary, "the cell list is one summary line");
    cx.update_window(window, |_, window, cx| window.click("session-diff-accept-0", cx)).unwrap();
    frame(cx, window);
    cx.update_window(window, |_, window, cx| window.click("session-diff-reject-1", cx)).unwrap();
    frame(cx, window);
    assert_eq!(
        cx.update(|cx| gallery.read(cx).decisions.clone()),
        vec![HunkDecision { hunk: 0, accept: true }, HunkDecision { hunk: 1, accept: false }]
    );
    // A folded run of unchanged lines opens
    cx.update_window(window, |_, window, cx| window.click("session-diff-gap-0", cx)).unwrap();
    frame(cx, window);

    // The chat page: the Send button sends the prompt
    cx.update_window(window, |_, window, cx| window.click("page-chat", cx)).unwrap();
    frame(cx, window);
    let chat = cx.update(|cx| gallery.read(cx).chat.clone());
    let before = cx.update(|cx| chat.read(cx).messages().len());
    cx.update_window(window, |_, window, cx| {
        chat.update(cx, |c, cx| c.set_prompt("Count the cells by class", window, cx))
    })
    .unwrap();
    frame(cx, window);
    cx.update_window(window, |_, window, cx| window.click("chat-send", cx)).unwrap();
    frame(cx, window);
    assert_eq!(cx.update(|cx| gallery.read(cx).chat_sent.clone()), vec!["Count the cells by class".to_string()]);
    assert_eq!(cx.update(|cx| chat.read(cx).messages().len()), before + 1);
    assert_eq!(
        cx.update(|cx| chat.read(cx).messages().last().cloned()),
        Some(ChatMessage::User { text: "Count the cells by class".into() })
    );
    assert!(cx.update(|cx| chat.read(cx).prompt_text(cx).is_empty()), "the prompt is cleared");
    assert!(cx.update(|cx| chat.read(cx).is_running()));

    // While the agent runs, the button is Stop
    cx.update_window(window, |_, window, cx| window.click("chat-stop", cx)).unwrap();
    frame(cx, window);
    assert_eq!(cx.update(|cx| gallery.read(cx).chat_stops), 1);
    assert!(!cx.update(|cx| chat.read(cx).is_running()));

    // Enter sends; Shift+Enter is a newline
    cx.update_window(window, |_, window, cx| chat.update(cx, |c, cx| c.focus_prompt(window, cx))).unwrap();
    frame(cx, window);
    cx.simulate_input(window, "Now the tumor");
    cx.simulate_keystrokes(window, "shift-enter");
    cx.simulate_input(window, "cells only");
    frame(cx, window);
    assert_eq!(cx.update(|cx| chat.read(cx).prompt_text(cx)), "Now the tumor\ncells only");
    assert_eq!(cx.update(|cx| gallery.read(cx).chat_sent.len()), 1, "Shift+Enter does not send");
    cx.simulate_keystrokes(window, "enter");
    frame(cx, window);
    assert_eq!(
        cx.update(|cx| gallery.read(cx).chat_sent.last().cloned()),
        Some("Now the tumor\ncells only".to_string())
    );

    // A tool call opens to its arguments and result
    cx.update(|cx| chat.update(cx, |c, cx| c.toggle_tool(2, cx)));
    frame(cx, window);
}

fn page_id(page: view::Page) -> &'static str {
    match page {
        view::Page::Widgets => "page-widgets",
        view::Page::Code => "page-code",
        view::Page::Chat => "page-chat",
        view::Page::Timeline => "page-timeline",
        view::Page::Table => "page-table",
        view::Page::Live => "page-live",
    }
}

/// The table page: a sorting's units with row marks, a filter on the label, selection (click,
/// shift for a range, ctrl for one more), a bar column and the summary folded; the units similar
/// to the one selected in a compact list, their similarity as a bar.
#[gpui_kit::test]
fn the_units_table_filters_selects_and_lists_similar_units(cx: &mut TestAppContext) {
    use gpui_kit::Modifiers;
    use kitchen_table::TableEvent;
    let (window, gallery) = open(cx);
    cx.update_window(window, |_, window, cx| window.click("page-table", cx)).unwrap();
    frame(cx, window);
    let (units, similar) = cx.update(|cx| (gallery.read(cx).units.clone(), gallery.read(cx).similar.clone()));
    assert_eq!(cx.update(|cx| units.read(cx).shown_rows().len()), view::UNITS);
    assert!(!cx.update(|cx| units.read(cx).spec().summary), "the summary starts folded");
    assert_eq!(cx.update(|cx| units.read(cx).filter_values().to_vec()), ["good", "mua", "noise"]);

    // A click selects a unit and lists the units like it; shift adds the range, ctrl one more
    cx.update_window(window, |_, window, cx| window.click("units-row-0", cx)).unwrap();
    frame(cx, window);
    assert_eq!(cx.update(|cx| units.read(cx).selected_rows()), vec![0]);
    assert_eq!(cx.update(|cx| gallery.read(cx).similar_to), Some(0));
    assert_eq!(cx.update(|cx| similar.read(cx).data().rows()), 8);
    cx.update_window(window, |_, window, cx| window.click_with_modifiers("units-row-2", Modifiers::shift(), cx))
        .unwrap();
    frame(cx, window);
    assert_eq!(cx.update(|cx| units.read(cx).selected_rows()), vec![0, 1, 2]);
    cx.update_window(window, |_, window, cx| window.click_with_modifiers("units-row-1", Modifiers::control(), cx))
        .unwrap();
    frame(cx, window);
    assert_eq!(cx.update(|cx| units.read(cx).selected_rows()), vec![0, 2]);
    assert_eq!(cx.update(|cx| gallery.read(cx).unit_picks.len()), 3);

    // The label filter keeps the good units only
    cx.update(|cx| units.update(cx, |t, cx| t.set_filter(Some("good".into()), cx)));
    frame(cx, window);
    let good = cx.update(|cx| units.read(cx).shown_rows());
    assert!(!good.is_empty() && good.len() < view::UNITS);
    assert!(good.iter().all(|&u| view::unit_features(u).0 == "good"));
    cx.update(|cx| {
        units.update(cx, |t, cx| {
            t.set_filter(None, cx);
            cx.emit(TableEvent::FilterChanged(None));
        })
    });
    frame(cx, window);
    assert_eq!(cx.update(|cx| units.read(cx).shown_rows().len()), view::UNITS);
    assert_eq!(cx.update(|cx| gallery.read(cx).unit_filters.clone()), vec![None]);

    // Unfolding the summary computes it; both themes, every density and line style draw
    cx.update(|cx| units.update(cx, |t, cx| t.toggle_summary(cx)));
    frame(cx, window);
    assert_eq!(cx.update(|cx| units.read(cx).summaries().map(|s| s.len())), Some(6));
    for (density, lines, dark) in [
        (kitchen_table::Density::Comfortable, kitchen_table::Lines::Grid, true),
        (kitchen_table::Density::Compact, kitchen_table::Lines::None, false),
    ] {
        cx.update(|cx| {
            theme::use_look(theme::look().with_dark(dark), cx);
            units.update(cx, |t, cx| {
                let style = kitchen_table::TableStyle {
                    density,
                    lines,
                    header: kitchen_table::HeaderStyle::Plain,
                    numbers_sans: true,
                    bar: kitchen_table::BarColor::Accent,
                    ..Default::default()
                };
                t.set_style(style, cx)
            });
        });
        frame(cx, window);
    }
    // A click in the similar list selects one there (a single selection)
    cx.update_window(window, |_, window, cx| window.click("similar-row-1", cx)).unwrap();
    frame(cx, window);
    assert_eq!(cx.update(|cx| similar.read(cx).selected_rows()), vec![1]);
}

/// The timeline page: the morning's actions summarised to a few episodes, every action on demand,
/// a click selects an episode and shows its context cards, a second click clears it.
#[gpui_kit::test]
fn the_timeline_summarises_and_shows_where_things_came_from(cx: &mut TestAppContext) {
    let (window, gallery) = open(cx);
    cx.update_window(window, |_, window, cx| window.click("page-timeline", cx)).unwrap();
    frame(cx, window);
    let timeline = cx.update(|cx| gallery.read(cx).timeline.clone());
    let (episodes, actions) = cx.update(|cx| (timeline.read(cx).shown().len(), timeline.read(cx).activities().len()));
    assert!(actions > 40, "{actions} actions");
    assert!(episodes < actions / 3, "{episodes} episodes from {actions} actions");
    // A click on a bar selects its episode; its actions keep their provenance
    cx.update_window(window, |_, window, cx| window.click("timeline-bar-1", cx)).unwrap();
    frame(cx, window);
    let picked = cx.update(|cx| timeline.read(cx).selected().cloned()).expect("an episode is selected");
    assert!(!picked.items.is_empty());
    assert_eq!(cx.update(|cx| gallery.read(cx).timeline_picks.clone()), vec![Some(1)]);
    cx.update_window(window, |_, window, cx| window.click("timeline-bar-1", cx)).unwrap();
    frame(cx, window);
    assert!(cx.update(|cx| timeline.read(cx).selected().is_none()), "a second click clears it");
    // Every action
    cx.update(|cx| timeline.update(cx, |t, cx| t.set_summary(false, cx)));
    frame(cx, window);
    assert_eq!(cx.update(|cx| timeline.read(cx).shown().len()), actions);
    // Both themes
    cx.update(|cx| kitchen_ui::theme::use_look(kitchen_ui::theme::look().with_dark(false), cx));
    frame(cx, window);
}

/// Upgraded `DiffView`: unified <-> split toggle, snapshot pills, clicking a line to open/edit/submit
/// an inline comment draft, resolving/reopening a comment, and custom comment actions.
#[gpui_kit::test]
fn diff_view_modes_snapshots_comments_and_actions_work(cx: &mut TestAppContext) {
    use kitchen_ui::widgets::{DiffEvent, DiffMode};

    let (window, gallery) = open(cx);
    cx.update_window(window, |_, window, cx| window.click("page-code", cx)).unwrap();
    frame(cx, window);
    let text_diff = cx.update(|cx| gallery.read(cx).text_diff.clone());

    // 1. Unified <-> Split mode toggle
    assert_eq!(cx.update(|cx| text_diff.read(cx).current_mode()), DiffMode::Unified);
    cx.update_window(window, |_, window, cx| window.click("script-diff-mode-toggle", cx)).unwrap();
    frame(cx, window);
    assert_eq!(cx.update(|cx| text_diff.read(cx).current_mode()), DiffMode::Split);
    assert!(cx.update(|cx| gallery.read(cx).diff_events.contains(&DiffEvent::ModeChanged(DiffMode::Split))));
    cx.update_window(window, |_, window, cx| window.click("script-diff-mode-toggle", cx)).unwrap();
    frame(cx, window);
    assert_eq!(cx.update(|cx| text_diff.read(cx).current_mode()), DiffMode::Unified);
    assert!(cx.update(|cx| gallery.read(cx).diff_events.contains(&DiffEvent::ModeChanged(DiffMode::Unified))));

    // 2. Snapshot pill selection
    assert_eq!(cx.update(|cx| text_diff.read(cx).selected_snapshot()), Some(2));
    cx.update_window(window, |_, window, cx| window.click("script-diff-snapshot-1", cx)).unwrap();
    frame(cx, window);
    assert_eq!(cx.update(|cx| text_diff.read(cx).selected_snapshot()), Some(1));
    assert!(cx.update(|cx| gallery.read(cx).diff_events.contains(&DiffEvent::SnapshotSelected(1))));
    assert_eq!(cx.update(|cx| text_diff.read(cx).diff().added()), 1);
    cx.update_window(window, |_, window, cx| window.click("script-diff-snapshot-2", cx)).unwrap();
    frame(cx, window);
    assert_eq!(cx.update(|cx| text_diff.read(cx).diff().added()), 2);

    // 3. Resolve & custom action ("Promote to Lesson") on the initial comment
    cx.update_window(window, |_, window, cx| window.click("script-diff-comment-resolve-c-threshold", cx)).unwrap();
    frame(cx, window);
    assert!(cx.update(|cx| {
        gallery.read(cx).diff_events.contains(&DiffEvent::CommentResolved { id: "c-threshold".into(), resolved: true })
    }));
    assert!(cx.update(|cx| text_diff.read(cx).comment_list()[0].resolved));

    cx.update_window(window, |_, window, cx| window.click("script-diff-comment-action-c-threshold-promote", cx))
        .unwrap();
    frame(cx, window);
    assert!(cx.update(|cx| {
        gallery
            .read(cx)
            .diff_events
            .contains(&DiffEvent::CommentAction { id: "c-threshold".into(), action: "promote".into() })
    }));
    assert_eq!(
        cx.update(|cx| text_diff.read(cx).comment_list()[0].badge.as_deref().map(str::to_string)),
        Some("Promoted: Lesson".into())
    );

    // 4. Clicking a diff line -> entering draft text -> submitting inline comment
    let expected_anchor = cx.update(|cx| text_diff.read(cx).diff().anchor(2).unwrap());
    cx.update_window(window, |_, window, cx| window.click("script-diff-line-2", cx)).unwrap();
    frame(cx, window);
    assert_eq!(cx.update(|cx| text_diff.read(cx).draft_line()), Some(2));
    assert!(cx.update(|cx| gallery.read(cx).diff_events.contains(&DiffEvent::LineClicked(expected_anchor))));

    cx.update_window(window, |_, window, cx| {
        text_diff.update(cx, |v, cx| v.set_draft_text("Validate solidity > 0.8 on dense tissue", window, cx))
    })
    .unwrap();
    frame(cx, window);
    cx.update_window(window, |_, window, cx| window.click("script-diff-draft-submit", cx)).unwrap();
    frame(cx, window);
    assert_eq!(cx.update(|cx| text_diff.read(cx).draft_line()), None, "draft closes after submit");
    assert!(cx.update(|cx| {
        gallery.read(cx).diff_events.contains(&DiffEvent::CommentAdded {
            anchor: expected_anchor,
            body: "Validate solidity > 0.8 on dense tissue".into(),
        })
    }));
    assert_eq!(cx.update(|cx| text_diff.read(cx).comment_list().len()), 2);

    // Render Split mode with multiple comment cards in both themes
    cx.update_window(window, |_, window, cx| window.click("script-diff-mode-toggle", cx)).unwrap();
    for dark in [true, false] {
        cx.update(|cx| theme::use_look(theme::look().with_dark(dark), cx));
        frame(cx, window);
    }
}

/// A 2,000-line diff takes the virtualized `uniform_list` path in both Unified and Split modes and
/// in both dark and light themes.
#[gpui_kit::test]
fn large_two_thousand_line_diff_renders_via_virtualized_list_in_both_themes(cx: &mut TestAppContext) {
    use kitchen_ui::diff::Diff;
    use kitchen_ui::widgets::{DiffMode, DiffView};

    let old: String = (0..2_000).map(|i| format!("let sample_{i} = signal[{i}] * gain;\n")).collect();
    let new: String = (0..2_000)
        .map(|i| {
            if i % 4 == 0 {
                format!("let sample_{i} = (signal[{i}] - baseline) * calibrated_gain;\n")
            } else {
                format!("let sample_{i} = signal[{i}] * gain;\n")
            }
        })
        .collect();
    let diff = Diff::code(&old, &new, 2);

    let opening = cx.update(|cx| {
        gpui_kit::init(cx);
        theme::use_look(view::initial_look(false), cx);
        let bounds = Bounds { origin: Point::default(), size: size(px(1280.), px(800.)) };
        let options = WindowOptions { window_bounds: Some(WindowBounds::Windowed(bounds)), ..Default::default() };
        gpui_kit::open_window(options, cx, |_, cx| {
            cx.new(|_| DiffView::new("big-diff", diff).title("large_pipeline.rs").reviewable(true))
        })
    });
    cx.run_until_parked();
    let (window, view) = kitchen_ui::window::ready(opening).expect("open large diff test window");
    frame(cx, window);
    assert!(cx.update(|cx| view.read(cx).is_virtualized()), "2,000-line diff uses uniform_list virtualization");

    for dark in [true, false] {
        cx.update(|cx| theme::use_look(theme::look().with_dark(dark), cx));
        frame(cx, window);
    }

    // Switch to Split mode on the 2,000-line diff and draw both themes via the virtualized list
    cx.update_window(window, |_, window, cx| window.click("big-diff-mode-toggle", cx)).unwrap();
    frame(cx, window);
    assert_eq!(cx.update(|cx| view.read(cx).current_mode()), DiffMode::Split);
    assert!(cx.update(|cx| view.read(cx).is_virtualized()));
    for dark in [true, false] {
        cx.update(|cx| theme::use_look(theme::look().with_dark(dark), cx));
        frame(cx, window);
    }
}
