//! The gallery: every widget and token of kitchen-ui, in the current look, on six pages
//! (widgets; code, diffs and text; the agent chat; the timeline; the table; live). The header switches
//! the page, dark and light, the palette and the text size. Also drawn by the headless test
//! (`tests/gallery.rs`).

#![allow(dead_code)]

use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{Selectable as _, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, FontWeight, Hsla, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, SharedString, StatefulInteractiveElement as _, Styled as _, Subscription, Window, div,
    px,
};
use kitchen_table::{
    Column, Density, Lines, Selection, SummaryStart, TableData, TableEvent, TableOptions, TableStyle, TableView,
    Toolbar,
};
use kitchen_ui::chat::{ChatContext, ChatEvent, ChatMessage, ChatPane, Location, ToolCall};
use kitchen_ui::diff::{DiffComment, LineKind, SnapshotRef};
use kitchen_ui::theme::{self, color, palette::hsla_rgb};
use kitchen_ui::widgets::{
    AccentChanged, AccentPicker, CodeChanged, CodeLanguage, CodeView, DiffEvent, DiffView, EmptyState, HunkDecision,
    MenuSelect, Section, TextView, icon_button, row, scrub_field, scrub_label, slider, stepper, swatch,
};
use kitchen_ui::{Commit, Palette, ParamEditor};
use serde_json::json;

#[path = "live_page.rs"]
mod live_page;
#[path = "samples.rs"]
mod samples;
pub use samples::*;

/// The gallery's pages.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    /// Tokens, controls, the parameter editor.
    Widgets,
    /// CodeView, DiffView, TextView.
    Code,
    /// The agent chat.
    Chat,
    /// The activity timeline (episodic memory).
    Timeline,
    /// The table: a sorting's units and the units similar to the one selected.
    Table,
    /// A live session's widgets and its track timeline.
    Live,
}

impl Page {
    pub const ALL: [Page; 6] = [Page::Widgets, Page::Code, Page::Chat, Page::Timeline, Page::Table, Page::Live];

    fn title(self) -> &'static str {
        match self {
            Page::Widgets => "Widgets",
            Page::Code => "Code and diffs",
            Page::Chat => "Chat",
            Page::Timeline => "Timeline",
            Page::Table => "Table",
            Page::Live => "Live",
        }
    }

    fn id(self) -> &'static str {
        match self {
            Page::Widgets => "page-widgets",
            Page::Code => "page-code",
            Page::Chat => "page-chat",
            Page::Timeline => "page-timeline",
            Page::Table => "page-table",
            Page::Live => "page-live",
        }
    }
}

/// The gallery page.
pub struct Gallery {
    pub level: f32,
    pub choice: Option<usize>,
    pub count: i32,
    pub gain: f32,
    pub filter: DemoFilter,
    pub page: Page,
    /// What the editable script holds (from its `CodeChanged`).
    pub script_text: String,
    /// The hunk decisions the session diff reported.
    pub decisions: Vec<HunkDecision>,
    /// Interactive diff events emitted by `text_diff`.
    pub diff_events: Vec<DiffEvent>,
    /// The prompts the chat sent.
    pub chat_sent: Vec<String>,
    /// How many times the chat asked to stop.
    pub chat_stops: usize,
    params: Entity<ParamEditor<DemoFilter>>,
    accent: Entity<AccentPicker>,
    pub code: Entity<CodeView>,
    pub script: Entity<CodeView>,
    pub notes: Entity<TextView>,
    pub session_diff: Entity<DiffView>,
    pub text_diff: Entity<DiffView>,
    pub chat: Entity<ChatPane>,
    pub timeline: Entity<kitchen_ui::timeline::Timeline>,
    /// The episodes the timeline said were clicked.
    pub timeline_picks: Vec<Option<usize>>,
    /// A live session's track timeline.
    pub tracks: Entity<kitchen_ui::tracks::TrackTimeline>,
    /// A sorting's units: row marks, a filter on the label, selection, a bar column, the summary
    /// folded.
    pub units: Entity<TableView>,
    /// The units most like the one selected: a compact list, the similarity as a bar.
    pub similar: Entity<TableView>,
    /// The unit the similar list is about.
    pub similar_to: Option<usize>,
    /// The selections the units table reported.
    pub unit_picks: Vec<Vec<usize>>,
    /// The filters the units table reported.
    pub unit_filters: Vec<Option<SharedString>>,
    _subs: Vec<Subscription>,
}

impl Gallery {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let accent = cx.new(|cx| AccentPicker::new(theme::look().accent, window, cx));
        // An app would also store the pick in its preferences
        let sub = cx.subscribe(&accent, |_, _, e: &AccentChanged, cx| {
            theme::use_look(theme::look().with_accent(e.0), cx);
            cx.notify();
        });
        let params = cx.new(|_| ParamEditor::new());

        let code = cx.new(|cx| {
            CodeView::new(CodeLanguage::Rust, RUST_SAMPLE, window, cx)
                .errors(vec![(6, "mismatched types: expected `f32`, found `usize`".into())])
        });
        let script = cx.new(|cx| CodeView::new(CodeLanguage::Python, PYTHON_SAMPLE, window, cx).editable(true));
        let script_sub = cx.subscribe(&script, |g: &mut Self, _, e: &CodeChanged, cx| {
            g.script_text = e.0.clone();
            cx.notify();
        });
        let notes = cx.new(|cx| TextView::new(NOTES_SAMPLE, cx));
        let (old, new) = session_sample();
        let session_diff =
            cx.new(|_| DiffView::json("session-diff", &old, &new).title("session.json").reviewable(true));
        let diff_sub = cx.subscribe(&session_diff, |g: &mut Self, _, e: &HunkDecision, cx| {
            g.decisions.push(*e);
            cx.notify();
        });
        let initial_script_diff = script_snapshot_diff(2);
        let first_added = initial_script_diff.lines.iter().position(|l| l.kind == LineKind::Added).unwrap_or(0);
        let initial_comment = DiffComment {
            id: "c-threshold".into(),
            anchor: initial_script_diff.anchor(first_added).unwrap_or(kitchen_ui::diff::DiffLineAnchor {
                line_index: first_added,
                old_line: None,
                new_line: Some(1),
            }),
            author: "Ada".into(),
            timestamp: Some("09:42".into()),
            body: "Keep 0.45 only for H&E slides; fluorescence needs higher contrast.".into(),
            resolved: false,
            badge: None,
        };
        let snapshots = vec![
            SnapshotRef { id: "base".into(), label: "Base".into(), summary: Some("0".into()) },
            SnapshotRef { id: "turn-1".into(), label: "Agent Turn 1".into(), summary: Some("+1 −1".into()) },
            SnapshotRef { id: "working".into(), label: "Working Tree".into(), summary: Some("+2 −2".into()) },
        ];
        let text_diff = cx.new(|_| {
            DiffView::new("script-diff", initial_script_diff)
                .title("find_cells.py")
                .snapshots(snapshots, 2)
                .commentable(true)
                .comments(vec![initial_comment])
                .comment_actions(vec![("promote".into(), "Promote to Lesson".into())])
        });
        let text_diff_sub = cx.subscribe(&text_diff, |g: &mut Self, view, e: &DiffEvent, cx| {
            g.diff_events.push(e.clone());
            match e {
                DiffEvent::SnapshotSelected(idx) => {
                    let next = script_snapshot_diff(*idx);
                    view.update(cx, |v, cx| v.set_diff(next, cx));
                }
                DiffEvent::CommentAdded { anchor, body } => {
                    view.update(cx, |v, cx| {
                        let mut list = v.comment_list().to_vec();
                        list.push(DiffComment {
                            id: format!("c-{}", list.len() + 1),
                            anchor: *anchor,
                            author: "You".into(),
                            timestamp: Some("now".into()),
                            body: body.clone(),
                            resolved: false,
                            badge: None,
                        });
                        v.set_comments(list, cx);
                    });
                }
                DiffEvent::CommentAction { id, action } if action == "promote" => {
                    view.update(cx, |v, cx| {
                        let mut list = v.comment_list().to_vec();
                        if let Some(c) = list.iter_mut().find(|c| c.id == *id) {
                            c.badge = Some("Promoted: Lesson".into());
                        }
                        v.set_comments(list, cx);
                    });
                }
                _ => {}
            }
            cx.notify();
        });

        let timeline = cx.new(|_| kitchen_ui::timeline::Timeline::new("A morning's work"));
        let (items, end) = timeline_sample();
        timeline.update(cx, |t, cx| t.set_activities(items, end, cx));
        let timeline_sub = cx.subscribe(&timeline, |g: &mut Self, _, e: &kitchen_ui::timeline::TimelineEvent, cx| {
            let kitchen_ui::timeline::TimelineEvent::Selected(i) = e;
            g.timeline_picks.push(*i);
            cx.notify();
        });
        let chat = cx.new(|cx| {
            let mut pane = ChatPane::new(window, cx);
            pane.set_context(
                ChatContext { workspace: "slide-01".into(), location: Location::Local, model: "agent-model".into() },
                cx,
            );
            pane.set_messages(conversation_sample(), cx);
            pane
        });
        let chat_sub = cx.subscribe(&chat, |g: &mut Self, chat, e: &ChatEvent, cx| {
            match e {
                ChatEvent::Send(text) => g.chat_sent.push(text.clone()),
                ChatEvent::Stop => {
                    g.chat_stops += 1;
                    chat.update(cx, |c, cx| {
                        c.append_agent("Stopped.", cx);
                        c.set_running(false, cx);
                    });
                }
            }
            cx.notify();
        });

        let units = cx.new(|cx| {
            let options = TableOptions::default()
                .summary(SummaryStart::Folded)
                .selection(Selection::Multiple)
                .toolbar(Toolbar::new(1).all("All labels").noun("units"));
            let mut t = TableView::new("units").with_options(options);
            t.set_data(Arc::new(units_sample()), cx);
            t.set_row_colors((0..UNITS).map(|u| Some(unit_color(u))).collect(), cx);
            t
        });
        let similar = cx.new(|_| {
            let options = TableOptions::default().summary(SummaryStart::Off).selection(Selection::Single).compact(true);
            let style = TableStyle { density: Density::Compact, lines: Lines::None, ..TableStyle::default() };
            TableView::new("similar").with_options(options).with_style(style)
        });
        let units_sub = cx.subscribe(&units, |g: &mut Self, _, e: &TableEvent, cx| {
            match e {
                TableEvent::RowsSelected(rows) => {
                    g.unit_picks.push(rows.clone());
                    g.show_similar(rows.first().copied(), cx);
                }
                TableEvent::FilterChanged(f) => g.unit_filters.push(f.clone()),
                _ => {}
            }
            cx.notify();
        });

        Gallery {
            level: 0.4,
            choice: Some(1),
            count: 3,
            gain: 1.0,
            filter: DemoFilter::default(),
            page: Page::Widgets,
            script_text: PYTHON_SAMPLE.to_string(),
            decisions: Vec::new(),
            diff_events: Vec::new(),
            chat_sent: Vec::new(),
            chat_stops: 0,
            params,
            accent,
            code,
            script,
            notes,
            session_diff,
            text_diff,
            chat,
            timeline,
            timeline_picks: Vec::new(),
            tracks: live_page::new_tracks(cx),
            units,
            similar,
            similar_to: None,
            unit_picks: Vec::new(),
            unit_filters: Vec::new(),
            _subs: vec![sub, script_sub, diff_sub, text_diff_sub, chat_sub, timeline_sub, units_sub],
        }
    }

    /// The page tabs.
    fn tabs(&self, cx: &mut Context<Self>) -> impl IntoElement {
        h_flex().gap(px(theme::XS)).children(Page::ALL.map(|p| {
            Button::new(p.id()).small().ghost().label(p.title()).selected(self.page == p).on_click(cx.listener(
                move |g, _, _, cx| {
                    g.page = p;
                    cx.notify();
                },
            ))
        }))
    }

    fn header(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let look = theme::look();
        let current = Palette::APPS.iter().position(|p| p.name == look.palette.name);
        let names: Vec<SharedString> = Palette::APPS.iter().map(|p| SharedString::from(p.name)).collect();
        let this = cx.entity().downgrade();
        let pick_palette = MenuSelect::new("gallery-palette", names, current, move |i, _, cx| {
            theme::use_look(theme::look().with_palette(Palette::APPS[i]), cx);
            let _ = this.update(cx, |_, cx| cx.notify());
        });
        let this = cx.entity().downgrade();
        let font = stepper("gallery-font", format!("{} px", look.font_size), move |step, _, cx| {
            let l = theme::look();
            theme::use_look(l.with_font_size(l.font_size + step), cx);
            let _ = this.update(cx, |_, cx| cx.notify());
        });
        let (icon, tip) = if look.dark { (IconName::Sun, "Light theme") } else { (IconName::Moon, "Dark theme") };
        let toggle = icon_button("gallery-theme", icon, tip).on_click(cx.listener(|_, _, _, cx| {
            let l = theme::look();
            theme::use_look(l.with_dark(!l.dark), cx);
            cx.notify();
        }));
        h_flex()
            .flex_none()
            .w_full()
            .px(px(theme::LG))
            .py(px(theme::SM))
            .flex_wrap()
            .gap_y(px(theme::SM))
            .gap_x(px(theme::LG))
            .bg(color::chrome())
            // The window's title names the gallery: the header keeps its width for the pages
            .child(self.tabs(cx))
            .child(div().flex_1())
            .child(
                h_flex()
                    .gap(px(theme::SM))
                    .child(div().text_sm().text_color(color::text_muted()).child("App"))
                    .child(div().w(px(140.)).child(pick_palette)),
            )
            .child(
                h_flex()
                    .gap(px(theme::SM))
                    .child(div().text_sm().text_color(color::text_muted()).child("Accent"))
                    .child(self.accent.clone()),
            )
            .child(
                h_flex()
                    .gap(px(theme::SM))
                    .child(div().text_sm().text_color(color::text_muted()).child("Text"))
                    .child(font),
            )
            .child(toggle)
    }

    /// The labelled rows, in whatever width the pane gives them.
    fn rows(&self, prefix: &str, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let this = cx.entity().downgrade();
        let level = slider(
            format!("{prefix}-level"),
            self.level,
            (0.0, 1.0),
            |v| format!("{v:.2}"),
            move |v, _, _, cx| {
                let _ = this.update(cx, |g, cx| {
                    g.level = v;
                    cx.notify();
                });
            },
        );
        let this = cx.entity().downgrade();
        let options: Vec<SharedString> =
            ["Nearest", "Bilinear", "A much longer option that cannot fit and ends in an ellipsis"]
                .map(SharedString::from)
                .to_vec();
        let pick =
            MenuSelect::new(SharedString::from(format!("{prefix}-pick")), options, self.choice, move |i, _, cx| {
                let _ = this.update(cx, |g, cx| {
                    g.choice = Some(i);
                    cx.notify();
                });
            });
        let this = cx.entity().downgrade();
        let count = stepper(format!("{prefix}-count"), self.count.to_string(), move |s, _, cx| {
            let _ = this.update(cx, |g, cx| {
                g.count = (g.count + s as i32).clamp(0, 99);
                cx.notify();
            });
        });
        let this = cx.entity().downgrade();
        let gain = scrub_label(format!("{prefix}-gain"), format!("{:.1}×", self.gain), move |s, _, cx| {
            let _ = this.update(cx, |g, cx| {
                g.gain = (g.gain + s * 0.1).clamp(0.0, 10.0);
                cx.notify();
            });
        });
        // The field form: chevrons; a click (no drag) is where an app swaps in its text input
        let this = cx.entity().downgrade();
        let field = scrub_field(
            format!("{prefix}-gain-field"),
            format!("{:.1}×", self.gain),
            move |s, _, cx| {
                let _ = this.update(cx, |g, cx| {
                    g.gain = (g.gain + s * 0.1).clamp(0.0, 10.0);
                    cx.notify();
                });
            },
            |_, _| {},
        );
        vec![
            row("Level", level).into_any_element(),
            row("Resampling", pick).into_any_element(),
            row("Count", count).into_any_element(),
            row("Gain (drag the number)", gain).into_any_element(),
            row("Gain (drag, or click to type)", field).into_any_element(),
            row("A label long enough to wrap onto two lines", div().text_sm().child("Value")).into_any_element(),
        ]
    }

    fn tokens(&self) -> impl IntoElement {
        let c = theme::colors();
        let colours: [(&str, Hsla); 16] = [
            ("chrome", c.chrome),
            ("panel", c.panel),
            ("raised", c.raised),
            ("control", c.control),
            ("hover", c.hover),
            ("border", c.border),
            ("text", c.text),
            ("text_muted", c.text_muted),
            ("text_disabled", c.text_disabled),
            ("accent", c.accent),
            ("accent_hover", c.accent_hover),
            ("on_accent", c.on_accent),
            ("accent_mark", c.accent_mark),
            ("danger", c.danger),
            ("success", c.success),
            ("warning", c.warning),
        ];
        let swatches = v_flex().gap(px(theme::XS)).children(colours.map(|(name, col)| {
            h_flex().gap(px(theme::SM)).child(swatch(col, 16.)).child(div().flex_1().text_sm().child(name)).child(
                div()
                    .text_xs()
                    .font_family("monospace")
                    .text_color(color::text_muted())
                    .child(format!("#{:06x}", hsla_rgb(col))),
            )
        }));
        let type_scale = v_flex()
            .gap(px(theme::XS))
            .child(div().text_xs().text_color(color::text_muted()).child("Caption · text_xs"))
            .child(div().text_sm().child("Body · text_sm"))
            .child(div().text_base().font_weight(FontWeight::SEMIBOLD).child("Title · text_base"))
            .child(div().text_lg().font_weight(FontWeight::SEMIBOLD).child("Heading · text_lg"));
        let spacing = v_flex().gap(px(theme::XS)).children(
            [
                ("XS", theme::XS),
                ("SM", theme::SM),
                ("MD", theme::MD),
                ("LG", theme::LG),
                ("XL", theme::XL),
                ("XXL", theme::XXL),
            ]
            .map(|(name, v)| {
                h_flex()
                    .gap(px(theme::SM))
                    .child(div().w(px(36.)).text_xs().text_color(color::text_muted()).child(name))
                    .child(div().w(px(v)).h(px(8.)).rounded(px(2.)).bg(color::accent_mark()))
                    .child(
                        div()
                            .text_xs()
                            .font_family("monospace")
                            .text_color(color::text_muted())
                            .child(format!("{v} px")),
                    )
            }),
        );
        let accent_button = div()
            .px(px(theme::MD))
            .py(px(theme::XS))
            .rounded(px(theme::RADIUS))
            .bg(color::accent())
            .text_color(color::on_accent())
            .text_sm()
            .font_weight(FontWeight::SEMIBOLD)
            .child("Text on the accent");
        v_flex()
            .gap(px(theme::LG))
            .child(Section::new("Colours").child(swatches).child(accent_button))
            .child(Section::new("Type scale").child(type_scale))
            .child(Section::new("Spacing").child(spacing))
    }
}

/// A pane: a rounded card on the chrome, scrolling when its content is taller.
fn pane(id: &'static str, title: &str, body: impl IntoElement) -> impl IntoElement {
    v_flex()
        .id(id)
        .h_full()
        .min_w_0()
        .overflow_y_scroll()
        .p(px(theme::LG))
        .gap(px(theme::LG))
        .rounded(px(theme::RADIUS_LG))
        .bg(color::panel())
        .child(div().text_base().font_weight(FontWeight::SEMIBOLD).child(title.to_string()))
        .child(body)
}

impl Gallery {
    /// Tokens, controls, the parameter editor and the empty state.
    fn widgets_page(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let this = cx.entity().downgrade();
        let commit: Commit<DemoFilter> = Rc::new(move |f: DemoFilter, cx: &mut App| {
            if f.cutoff.iter().any(|c| *c <= 0.0) {
                return Err("Cutoffs must be above 0 Hz.".into());
            }
            this.update(cx, |g, cx| {
                g.filter = f;
                cx.notify();
            })
            .map_err(|e| e.to_string())
        });
        let filter = self.filter.clone();
        self.params.update(cx, |p, cx| p.set_target("demo", &filter, commit, window, cx));

        let wide = self.rows("gallery", cx);
        let narrow = self.rows("narrow", cx);
        let this = cx.entity().downgrade();
        let reset = icon_button("gallery-reset", IconName::Undo2, "Reset the values").on_click(move |_, _, cx| {
            let _ = this.update(cx, |g, cx| {
                g.level = 0.4;
                g.count = 3;
                g.gain = 1.0;
                cx.notify();
            });
        });
        let controls = v_flex()
            .gap(px(theme::XL))
            .child(Section::new("Rows").extra(reset).children(wide))
            .child(
                Section::new("Boxed section")
                    .boxed()
                    .child(row(
                        "Swatches",
                        h_flex().gap(px(theme::XS)).children(
                            [0xe15759u32, 0x59a14f, 0x4e79a7, 0xedc948].map(|c| swatch(theme::rgb_hsla(c), 16.)),
                        ),
                    ))
                    .child(row(
                        "Disabled text",
                        div().text_sm().text_color(color::text_disabled()).child("Not available"),
                    )),
            )
            .child(
                Section::new("Icon buttons").child(
                    h_flex()
                        .gap(px(theme::SM))
                        .child(icon_button("gallery-plus", IconName::Plus, "Add"))
                        .child(icon_button("gallery-search", IconName::Search, "Search"))
                        .child(icon_button("gallery-settings", IconName::Settings, "Settings"))
                        .child(icon_button("gallery-close", IconName::Close, "Close")),
                ),
            );
        let narrow_pane = v_flex()
            .gap(px(theme::SM))
            .child(
                div()
                    .text_xs()
                    .text_color(color::text_muted())
                    .child("The same rows in a narrow pane: controls drop under their labels."),
            )
            .child(Section::new("Rows").children(narrow));
        let empty = div().h(px(280.)).rounded(px(theme::RADIUS_LG)).border_1().border_color(color::border()).child(
            EmptyState::new(
                IconName::Microscope,
                "No image open",
                "Open an image or a project to start. Drop a file here, or use File › Open.",
            )
            .child(gpui_kit::component::button::Button::new("gallery-open").child("Open…").map(|b| {
                use gpui_kit::component::button::ButtonVariants as _;
                b.primary()
            })),
        );
        let right = v_flex()
            .gap(px(theme::XL))
            .child(Section::new("Parameter editor").child(self.params.clone()))
            .child(Section::new("Empty state").child(empty));
        h_flex()
            .size_full()
            .items_start()
            .gap(px(theme::PANE_GAP))
            .child(div().flex_1().h_full().min_w_0().child(pane("pane-controls", "Controls", controls)))
            .child(div().w(px(232.)).flex_none().h_full().child(pane("pane-narrow", "Narrow", narrow_pane)))
            .child(div().flex_1().h_full().min_w_0().child(pane("pane-editor", "Editor and empty state", right)))
            .child(div().w(px(300.)).flex_none().h_full().child(pane("pane-tokens", "Tokens", self.tokens())))
            .into_any_element()
    }

    /// CodeView (read-only with an error, editable), TextView, DiffView (JSON under review, text).
    fn code_page(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let caption = |s: &'static str| div().text_xs().text_color(color::text_muted()).child(s);
        let lines = self.script_text.lines().count();
        let code = v_flex()
            .gap(px(theme::XL))
            .child(
                Section::new("CodeView · Rust, read-only, one error")
                    .child(caption("Select and copy; the error is marked in the gutter, underlined, and listed (a click goes to its line)."))
                    .child(div().h(px(300.)).child(self.code.clone())),
            )
            .child(
                Section::new("CodeView · Python, editable")
                    .extra(div().text_xs().text_color(color::text_muted()).child(format!("{lines} lines")))
                    .child(div().h(px(150.)).child(self.script.clone())),
            )
            .child(Section::new("TextView · light markdown").child(self.notes.clone()));
        let this = cx.entity().downgrade();
        let decided = self.decisions.len();
        let diffs = v_flex()
            .size_full()
            .gap(px(theme::LG))
            .child(caption("An agent's proposed change to session.json, compared by key: reordered keys are no change, the cell list is one line. Accept or reject each hunk."))
            .child(div().h(px(270.)).flex_none().child(self.session_diff.clone()))
            .child(h_flex().gap(px(theme::SM)).child(caption("Decisions reported:")).child(div().text_xs().child(decided.to_string())).child(
                icon_button("gallery-diff-reset", IconName::Undo2, "Review again").on_click(move |_, _, cx| {
                    let _ = this.update(cx, |g, cx| {
                        g.decisions.clear();
                        let (old, new) = session_sample();
                        g.session_diff.update(cx, |d, cx| d.set_diff(kitchen_ui::diff::Diff::json(&old, &new, kitchen_ui::diff::CONTEXT, kitchen_ui::diff::ARRAY_SUMMARY), cx));
                        cx.notify();
                    });
                }),
            ))
            .child(div().h(px(400.)).flex_none().child(self.text_diff.clone()));
        h_flex()
            .size_full()
            .items_start()
            .gap(px(theme::PANE_GAP))
            .child(div().flex_1().h_full().min_w_0().child(pane("pane-code", "Code and text", code)))
            .child(div().flex_1().h_full().min_w_0().child(pane("pane-diff", "Diffs", diffs)))
            .into_any_element()
    }

    /// The chat pane docked at the right, the events it sent at the left.
    fn chat_page(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let running = self.chat.read(cx).is_running();
        let chat = self.chat.downgrade();
        let stream =
            Button::new("gallery-chat-stream").small().outline().label("Stream a reply").on_click(move |_, _, cx| {
                let _ = chat.update(cx, |c, cx| {
                    c.set_running(true, cx);
                    c.append_agent("Classifying the cells… ", cx);
                });
            });
        let chat = self.chat.downgrade();
        let tool = Button::new("gallery-chat-tool").small().outline().label("Run a tool").on_click(move |_, _, cx| {
            let _ = chat.update(cx, |c, cx| {
                c.set_running(true, cx);
                let i = c.push(
                    ChatMessage::Tool(ToolCall::new("hist.classify", json!({"classes": ["tumor", "stroma"]}))),
                    cx,
                );
                c.set_tool_result(i, Ok((json!({"tumor": 1204, "stroma": 1335}), "2 classes".into())), cx);
            });
        });
        let chat = self.chat.downgrade();
        let finish =
            Button::new("gallery-chat-finish").small().outline().label("Finish the run").on_click(move |_, _, cx| {
                let _ = chat.update(cx, |c, cx| c.set_running(false, cx));
            });
        let sent = v_flex()
            .gap(px(theme::XS))
            .children(self.chat_sent.iter().map(|s| div().text_sm().child(format!("Send: {s}"))))
            .when(self.chat_stops > 0, |d| d.child(div().text_sm().child(format!("Stop × {}", self.chat_stops))));
        let events = v_flex()
            .gap(px(theme::XL))
            .child(
                Section::new("The app's side")
                    .child(div().text_sm().text_color(color::text_muted()).child("The pane has no agent: it emits Send and Stop, and the app pushes messages in. These buttons stand in for an agent."))
                    .child(h_flex().gap(px(theme::SM)).flex_wrap().child(stream).child(tool).child(finish))
                    .child(row("Running", div().text_sm().child(if running { "yes" } else { "no" }))),
            )
            .child(Section::new("Events").child(sent));
        h_flex()
            .size_full()
            .items_start()
            .gap(px(theme::PANE_GAP))
            .child(div().flex_1().h_full().min_w_0().child(pane("pane-chat-app", "Chat", events)))
            .child(div().w(px(440.)).flex_none().h_full().child(self.chat.clone()))
            .into_any_element()
    }
}

impl Render for Gallery {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let page = match self.page {
            Page::Widgets => self.widgets_page(window, cx),
            Page::Code => self.code_page(cx),
            Page::Chat => self.chat_page(cx),
            Page::Timeline => div().size_full().child(self.timeline.clone()).into_any_element(),
            Page::Table => self.table_page(),
            Page::Live => live_page::page(&self.tracks, cx),
        };
        v_flex()
            .size_full()
            .bg(color::chrome())
            .text_color(color::text())
            .child(self.header(cx))
            .child(div().flex_1().min_h_0().w_full().p(px(theme::PANE_GAP)).child(page))
    }
}

impl Gallery {
    /// Shows the units similar to `unit` in the side list (none: empty).
    pub fn show_similar(&mut self, unit: Option<usize>, cx: &mut Context<Self>) {
        self.similar_to = unit;
        let list = unit.map(|u| similar_units(u, 8)).unwrap_or_default();
        let data = TableData::new(
            "similar",
            vec![
                Column::text("unit", list.iter().map(|(u, _)| Some(SharedString::from(format!("#{u}")))).collect()),
                Column::numbers("similarity", list.iter().map(|(_, s)| Some(*s)).collect()).bar_range(0., 1.),
            ],
        );
        let colors = list.iter().map(|(u, _)| Some(unit_color(*u))).collect();
        self.similar.update(cx, |t, cx| {
            t.set_data(Arc::new(data), cx);
            t.set_row_colors(colors, cx);
        });
    }

    /// The units table and, beside it, the units similar to the one selected.
    fn table_page(&mut self) -> AnyElement {
        let caption = |s: String| div().text_xs().text_color(color::text_muted()).child(s);
        let about = match self.similar_to {
            Some(u) => format!("Similar to #{u}"),
            None => "Select a unit to list the units most like it.".into(),
        };
        let picked = self.unit_picks.last().map(|r| r.len()).unwrap_or(0);
        let side = v_flex()
            .size_full()
            .gap(px(theme::SM))
            .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).child("Similar units"))
            .child(caption(about))
            .child(div().flex_1().min_h(px(240.)).child(self.similar.clone()))
            .child(caption(format!(
                "Events: {} selections (last: {picked} units), {} filters",
                self.unit_picks.len(),
                self.unit_filters.len()
            )));
        h_flex()
            .size_full()
            .items_start()
            .gap(px(theme::PANE_GAP))
            .child(
                v_flex()
                    .flex_1()
                    .h_full()
                    .min_w_0()
                    .p(px(theme::LG))
                    .gap(px(theme::SM))
                    .rounded(px(theme::RADIUS_LG))
                    .bg(color::panel())
                    .child(div().text_base().font_weight(FontWeight::SEMIBOLD).child("Units"))
                    .child(caption("Row marks in each unit's colour; filter by label; click, shift-click, ctrl- or cmd-click to select; amplitude as a bar; the summary starts folded.".into()))
                    .child(div().flex_1().min_h_0().child(self.units.clone())),
            )
            .child(
                div()
                    .w(px(280.))
                    .flex_none()
                    .h_full()
                    .p(px(theme::LG))
                    .rounded(px(theme::RADIUS_LG))
                    .bg(color::panel())
                    .child(side),
            )
            .into_any_element()
    }
}
