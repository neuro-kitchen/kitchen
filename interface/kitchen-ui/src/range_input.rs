//! The part of a recording to work on, chosen the same way everywhere (sorting, analysis,
//! export, a pipeline run): **Whole**, **Visible** (what the app shows now), **Epoch** (one of
//! the recording's epochs, by its label, with its start and end) or **Custom** (a start and a
//! duration). The app registers what there is to choose from ([`RangeInput::set_epochs`],
//! [`RangeInput::set_window`], [`RangeInput::set_duration`]); nothing here knows a format.
//! Times are seconds from the recording's start.

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{Disableable as _, Selectable as _, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AppContext as _, Context, Entity, EventEmitter, Hsla, InteractiveElement as _, IntoElement, ParentElement as _,
    Render, SharedString, StatefulInteractiveElement as _, Styled as _, Subscription, Window, div, px,
};

use crate::theme::{self, color, fonts};

/// How the range is chosen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RangeMode {
    /// The whole recording.
    Whole,
    /// What the app shows now.
    Visible,
    /// One of the recording's epochs.
    Epoch,
    /// A start and a duration typed in.
    Custom,
}

/// An epoch to choose from (the app's: its label, kind and colour, its times).
#[derive(Debug, Clone, PartialEq)]
pub struct RangeEpoch {
    /// Its label.
    pub name: SharedString,
    /// Its kind (baseline, stimulus…), shown beside the label.
    pub kind: SharedString,
    /// Its colour (the kind's).
    pub color: Hsla,
    /// Its start (s from the recording's start).
    pub start: f64,
    /// Its end (s).
    pub end: f64,
}

/// The choice changed.
pub struct RangeChanged;

/// The chooser (a view: hold it as an entity, read [`RangeInput::range`]).
pub struct RangeInput {
    mode: RangeMode,
    epochs: Vec<RangeEpoch>,
    epoch: usize,
    window: Option<(f64, f64)>,
    duration: Option<f64>,
    start: Entity<InputState>,
    length: Entity<InputState>,
    _subs: Vec<Subscription>,
}

impl EventEmitter<RangeChanged> for RangeInput {}

/// `75.5` → `1:15.5`; under a minute `12.0 s`.
pub fn clock(s: f64) -> String {
    let m = (s / 60.0).floor();
    if m >= 1.0 { format!("{}:{:04.1}", m as u64, s - m * 60.0) } else { format!("{s:.1} s") }
}

impl RangeInput {
    /// Custom, from the start, `default_length` seconds long (empty: to the end).
    pub fn new(default_length: Option<f64>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let start = cx.new(|cx| InputState::new(window, cx).default_value("0"));
        let length = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("to the end")
                .default_value(default_length.map(|l| l.to_string()).unwrap_or_default())
        });
        let changed = |_: &mut Self, _: Entity<InputState>, e: &InputEvent, cx: &mut Context<Self>| {
            if matches!(e, InputEvent::Change) {
                cx.emit(RangeChanged);
                cx.notify();
            }
        };
        let subs = vec![cx.subscribe(&start, changed), cx.subscribe(&length, changed)];
        Self { mode: RangeMode::Custom, epochs: Vec::new(), epoch: 0, window: None, duration: None, start, length, _subs: subs }
    }

    /// The recording's epochs (Epoch lists them).
    pub fn set_epochs(&mut self, epochs: Vec<RangeEpoch>, cx: &mut Context<Self>) {
        if self.epochs != epochs {
            self.epochs = epochs;
            self.epoch = self.epoch.min(self.epochs.len().saturating_sub(1));
            cx.notify();
        }
    }

    /// What the app shows now (Visible).
    pub fn set_window(&mut self, window: Option<(f64, f64)>, cx: &mut Context<Self>) {
        if self.window != window {
            self.window = window;
            cx.notify();
        }
    }

    /// The recording's length (Whole, and Custom's open end).
    pub fn set_duration(&mut self, duration: Option<f64>, cx: &mut Context<Self>) {
        if self.duration != duration {
            self.duration = duration;
            cx.notify();
        }
    }

    /// How the range is chosen now.
    pub fn mode(&self) -> RangeMode {
        self.mode
    }

    /// Chooses the range by `mode`.
    pub fn set_mode(&mut self, mode: RangeMode, cx: &mut Context<Self>) {
        self.mode = mode;
        cx.emit(RangeChanged);
        cx.notify();
    }

    /// Start and end (seconds; no end: to the end of the recording), or why the choice is not one.
    pub fn range(&self, cx: &gpui_kit::App) -> Result<(f64, Option<f64>), String> {
        let num = |e: &Entity<InputState>, what: &str| -> Result<Option<f64>, String> {
            let t = e.read(cx).value().trim().to_string();
            if t.is_empty() {
                return Ok(None);
            }
            t.parse::<f64>().map(Some).map_err(|_| format!("{what}: {t:?} is not a number of seconds"))
        };
        match self.mode {
            RangeMode::Whole => Ok((0.0, None)),
            RangeMode::Visible => self.window.map(|(a, b)| (a, Some(b))).ok_or_else(|| "Nothing is shown yet".to_string()),
            RangeMode::Epoch => {
                self.epochs.get(self.epoch).map(|e| (e.start, Some(e.end))).ok_or_else(|| "No epoch to choose".to_string())
            }
            RangeMode::Custom => {
                let a = num(&self.start, "Start")?.unwrap_or(0.0).max(0.0);
                Ok((a, num(&self.length, "Duration")?.map(|d| a + d)))
            }
        }
    }

    /// One line for summaries: `Stimulus 1 · 2:00.0 – 3:00.0 (60.0 s)`.
    pub fn label(&self, cx: &gpui_kit::App) -> String {
        let Ok((a, b)) = self.range(cx) else { return "—".into() };
        let what = match self.mode {
            RangeMode::Whole => "whole · ".to_string(),
            RangeMode::Visible => "visible · ".to_string(),
            RangeMode::Epoch => self.epochs.get(self.epoch).map(|e| format!("{} · ", e.name)).unwrap_or_default(),
            RangeMode::Custom => String::new(),
        };
        match b.or(self.duration) {
            Some(b) => format!("{what}{} – {} ({:.1} s)", clock(a), clock(b), b - a),
            None => format!("{what}{} – end", clock(a)),
        }
    }

    fn summary(&self, text: &str, a: f64, b: Option<f64>) -> impl IntoElement {
        h_flex()
            .gap(px(theme::SM))
            .px(px(theme::SM))
            .py(px(theme::XS))
            .rounded(px(theme::RADIUS))
            .bg(color::control())
            .text_sm()
            .child(div().flex_1().min_w_0().truncate().child(text.to_string()))
            .child(div().flex_none().font_family(fonts::MONO).text_xs().child(match b {
                Some(b) => format!("{} – {}", clock(a), clock(b)),
                None => format!("{} – end", clock(a)),
            }))
    }
}

impl Render for RangeInput {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mode_button = |m: RangeMode, label: &'static str, off: Option<&'static str>, cx: &mut Context<Self>| {
            Button::new(SharedString::from(format!("range-{label}")))
                .ghost()
                .xsmall()
                .flex_1()
                .label(label)
                .selected(self.mode == m)
                .disabled(off.is_some())
                .when_some(off, |b, why| b.tooltip(why))
                .on_click(cx.listener(move |this, _, _, cx| this.set_mode(m, cx)))
        };
        let modes = h_flex()
            .w_full()
            .gap(px(2.))
            .p(px(2.))
            .rounded(px(theme::RADIUS))
            .bg(color::control())
            .child(mode_button(RangeMode::Whole, "Whole", None, cx))
            .child(mode_button(RangeMode::Visible, "Visible", self.window.is_none().then_some("Nothing is shown yet"), cx))
            .child(mode_button(RangeMode::Epoch, "Epoch", self.epochs.is_empty().then_some("This recording has no epochs"), cx))
            .child(mode_button(RangeMode::Custom, "Custom", None, cx));
        let body = match self.mode {
            RangeMode::Whole => self.summary("The whole recording", 0.0, self.duration).into_any_element(),
            RangeMode::Visible => {
                let (a, b) = self.window.unwrap_or((0.0, 0.0));
                v_flex()
                    .gap(px(theme::XS))
                    .child(self.summary("What is shown now", a, Some(b)))
                    .child(div().text_xs().text_color(color::text_muted()).child("Follows the view until it runs; the run keeps these times."))
                    .into_any_element()
            }
            RangeMode::Epoch => v_flex()
                .id("range-epochs")
                .max_h(px(180.))
                .overflow_y_scroll()
                .gap(px(1.))
                .p(px(2.))
                .rounded(px(theme::RADIUS))
                .border_1()
                .border_color(color::border())
                .children(self.epochs.iter().enumerate().map(|(i, e)| {
                    h_flex()
                        .id(SharedString::from(format!("range-epoch-{i}")))
                        .gap(px(theme::SM))
                        .px(px(theme::SM))
                        .py(px(3.))
                        .items_center()
                        .rounded(px(theme::RADIUS_SM))
                        .cursor_pointer()
                        .hover(|d| d.bg(color::hover()))
                        .when(i == self.epoch, |d| d.bg(color::control()))
                        .child(div().flex_none().size(px(8.)).rounded(px(2.)).bg(e.color))
                        .child(div().flex_1().min_w_0().truncate().text_sm().child(e.name.clone()))
                        .child(div().flex_none().text_xs().text_color(color::text_muted()).child(e.kind.clone()))
                        .child(
                            div()
                                .flex_none()
                                .font_family(fonts::MONO)
                                .text_xs()
                                .text_color(color::text_muted())
                                .child(format!("{} – {}", clock(e.start), clock(e.end))),
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.epoch = i;
                            cx.emit(RangeChanged);
                            cx.notify();
                        }))
                }))
                .into_any_element(),
            RangeMode::Custom => {
                let field = |label: &'static str, input: &Entity<InputState>| {
                    v_flex()
                        .flex_1()
                        .gap(px(2.))
                        .child(div().text_xs().text_color(color::text_muted()).child(label))
                        .child(Input::new(input).small().suffix(div().text_xs().text_color(color::text_muted()).child("s")))
                };
                h_flex().gap(px(theme::SM)).child(field("Start", &self.start)).child(field("Duration", &self.length)).into_any_element()
            }
        };
        v_flex().w_full().gap(px(theme::SM)).child(modes).child(body)
    }
}

#[cfg(test)]
mod tests {
    use super::clock;

    #[test]
    fn clock_reads_minutes_past_one() {
        assert_eq!(clock(12.0), "12.0 s");
        assert_eq!(clock(75.5), "1:15.5");
        assert_eq!(clock(600.0), "10:00.0");
    }
}
