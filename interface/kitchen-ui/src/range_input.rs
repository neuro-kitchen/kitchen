//! The part of a recording to work on, chosen the same way everywhere (sorting, analysis,
//! export, a pipeline run): a start and a duration, filled by **Whole**, **Visible** (the window
//! shown now) or one of the recording's epochs (a list, by label, with start and end). Typing a
//! time makes it custom. The app registers what there is to choose
//! ([`RangeInput::set_epochs`], [`RangeInput::set_window`], [`RangeInput::set_duration`]);
//! nothing here knows a format. Times are seconds from the recording's start.

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{Disableable as _, Selectable as _, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AppContext as _, Context, Entity, EventEmitter, Hsla, IntoElement, ParentElement as _, Render, SharedString,
    Styled as _, Subscription, Window, div, px,
};

use crate::theme::{self, color};
use crate::widgets::MenuSelect;

/// What filled the times.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RangePreset {
    /// The whole recording.
    Whole,
    /// What the app shows now (follows the view until the times are typed).
    Visible,
    /// The recording's epoch at this index.
    Epoch(usize),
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
    preset: Option<RangePreset>,
    epochs: Vec<RangeEpoch>,
    window: Option<(f64, f64)>,
    duration: Option<f64>,
    start: Entity<InputState>,
    length: Entity<InputState>,
    /// Times to put in the fields at the next draw (set where there is no window).
    pending: Option<(f64, Option<f64>)>,
    /// The fields are being filled (their change is not the user's).
    filling: bool,
    _subs: Vec<Subscription>,
}

impl EventEmitter<RangeChanged> for RangeInput {}

/// `75.5` → `1:15.5`; under a minute `12.0 s`.
pub fn clock(s: f64) -> String {
    let m = (s / 60.0).floor();
    if m >= 1.0 { format!("{}:{:04.1}", m as u64, s - m * 60.0) } else { format!("{s:.1} s") }
}

fn trim(v: f64) -> String {
    let t = format!("{v:.3}");
    t.trim_end_matches('0').trim_end_matches('.').to_string()
}

impl RangeInput {
    /// Custom, from the start, `default_length` seconds long (none: to the end).
    pub fn new(default_length: Option<f64>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let start = cx.new(|cx| InputState::new(window, cx).default_value("0"));
        let length = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("to the end")
                .default_value(default_length.map(trim).unwrap_or_default())
        });
        let changed = |this: &mut Self, _: Entity<InputState>, e: &InputEvent, cx: &mut Context<Self>| {
            if matches!(e, InputEvent::Change) {
                if !this.filling {
                    this.preset = None;
                }
                cx.emit(RangeChanged);
                cx.notify();
            }
        };
        let subs = vec![cx.subscribe(&start, changed), cx.subscribe(&length, changed)];
        Self {
            preset: None,
            epochs: Vec::new(),
            window: None,
            duration: None,
            start,
            length,
            pending: None,
            filling: false,
            _subs: subs,
        }
    }

    /// The recording's epochs (the list offers them).
    pub fn set_epochs(&mut self, epochs: Vec<RangeEpoch>, cx: &mut Context<Self>) {
        if self.epochs != epochs {
            if matches!(self.preset, Some(RangePreset::Epoch(i)) if i >= epochs.len()) {
                self.preset = None;
            }
            self.epochs = epochs;
            cx.notify();
        }
    }

    /// What the app shows now (Visible; followed while it is the choice).
    pub fn set_window(&mut self, window: Option<(f64, f64)>, cx: &mut Context<Self>) {
        if self.window != window {
            self.window = window;
            if self.preset == Some(RangePreset::Visible) {
                match window {
                    Some((a, b)) => self.pending = Some((a, Some(b - a))),
                    None => self.preset = None,
                }
            }
            cx.notify();
        }
    }

    /// The recording's length (shown with the whole recording and an open end).
    pub fn set_duration(&mut self, duration: Option<f64>, cx: &mut Context<Self>) {
        if self.duration != duration {
            self.duration = duration;
            cx.notify();
        }
    }

    /// Puts `start` and `end` (none: to the end) in the fields, as typed (a saved choice read back).
    pub fn set_times(&mut self, start: f64, end: Option<f64>, cx: &mut Context<Self>) {
        self.preset = None;
        self.pending = Some((start, end.map(|e| (e - start).max(0.0))));
        cx.notify();
    }

    /// What filled the times (none: typed).
    pub fn preset(&self) -> Option<RangePreset> {
        self.preset
    }

    /// Fills the times from `preset`.
    pub fn pick(&mut self, preset: RangePreset, window: &mut Window, cx: &mut Context<Self>) {
        let times = match preset {
            RangePreset::Whole => Some((0.0, None)),
            RangePreset::Visible => self.window.map(|(a, b)| (a, Some(b - a))),
            RangePreset::Epoch(i) => self.epochs.get(i).map(|e| (e.start, Some(e.end - e.start))),
        };
        let Some(times) = times else { return };
        self.fill(times, window, cx);
        self.preset = Some(preset);
        cx.emit(RangeChanged);
        cx.notify();
    }

    fn fill(&mut self, (a, d): (f64, Option<f64>), window: &mut Window, cx: &mut Context<Self>) {
        self.filling = true;
        self.start.update(cx, |i, cx| i.set_value(trim(a), window, cx));
        self.length.update(cx, |i, cx| i.set_value(d.map(trim).unwrap_or_default(), window, cx));
        self.filling = false;
    }

    /// Start and end (seconds; no end: to the end of the recording), or why the times are not.
    pub fn range(&self, cx: &gpui_kit::App) -> Result<(f64, Option<f64>), String> {
        let num = |e: &Entity<InputState>, what: &str| -> Result<Option<f64>, String> {
            let t = e.read(cx).value().trim().to_string();
            if t.is_empty() {
                return Ok(None);
            }
            t.parse::<f64>()
                .ok()
                .filter(|v| v.is_finite() && *v >= 0.0)
                .map(Some)
                .ok_or_else(|| format!("{what}: {t:?} is not a number of seconds"))
        };
        let a = num(&self.start, "Start")?.unwrap_or(0.0);
        Ok((a, num(&self.length, "Duration")?.map(|d| a + d)))
    }

    /// One line for summaries: `Stimulus 1 · 2:00.0 – 3:00.0 (60.0 s)`.
    pub fn label(&self, cx: &gpui_kit::App) -> String {
        let Ok((a, b)) = self.range(cx) else { return "—".into() };
        let what = match self.preset {
            Some(RangePreset::Whole) => "whole · ".to_string(),
            Some(RangePreset::Visible) => "visible · ".to_string(),
            Some(RangePreset::Epoch(i)) => self.epochs.get(i).map(|e| format!("{} · ", e.name)).unwrap_or_default(),
            None => String::new(),
        };
        match b.or(self.duration) {
            Some(b) => format!("{what}{} – {} ({:.1} s)", clock(a), clock(b), b - a),
            None => format!("{what}{} – end", clock(a)),
        }
    }
}

impl Render for RangeInput {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(times) = self.pending.take() {
            self.fill(times, window, cx);
            cx.emit(RangeChanged);
        }
        let me = cx.entity().downgrade();
        let button = |id: &'static str, label: &'static str, p: RangePreset, off: Option<&'static str>| {
            let me = me.clone();
            Button::new(id)
                .xsmall()
                .ghost()
                .label(label)
                .selected(self.preset == Some(p))
                .disabled(off.is_some())
                .when_some(off, |b, why| b.tooltip(why))
                .on_click(move |_, window, cx| {
                    let _ = me.update(cx, |r, cx| r.pick(p, window, cx));
                })
        };
        let whole = button("range-whole", "Whole", RangePreset::Whole, None);
        let visible = button(
            "range-visible",
            "Visible",
            RangePreset::Visible,
            self.window.is_none().then_some("Nothing is shown yet"),
        );
        let at = match self.preset {
            Some(RangePreset::Epoch(i)) => Some(i),
            _ => None,
        };
        let names: Vec<SharedString> = self
            .epochs
            .iter()
            .map(|e| format!("{} ({}) · {} – {}", e.name, e.kind, clock(e.start), clock(e.end)).into())
            .collect();
        let me2 = me.clone();
        let epochs = MenuSelect::new("range-epoch", names, at, move |i, window, cx| {
            let _ = me2.update(cx, |r, cx| r.pick(RangePreset::Epoch(i), window, cx));
        })
        .placeholder(if self.epochs.is_empty() { "No epochs" } else { "Epoch…" });
        let field = |label: &'static str, input: &Entity<InputState>| {
            v_flex()
                .flex_1()
                .gap(px(2.))
                .child(div().text_xs().text_color(color::text_muted()).child(label))
                .child(Input::new(input).small().suffix(div().text_xs().text_color(color::text_muted()).child("s")))
        };
        let swatch = match self.preset {
            Some(RangePreset::Epoch(i)) => self.epochs.get(i).map(|e| e.color),
            _ => None,
        };
        v_flex()
            .w_full()
            .gap(px(theme::SM))
            .child(
                h_flex()
                    .gap(px(theme::XS))
                    .items_center()
                    .child(whole)
                    .child(visible)
                    .children(swatch.map(|c| div().flex_none().size(px(8.)).rounded(px(2.)).bg(c)))
                    .child(div().flex_1().min_w_0().child(epochs)),
            )
            .child(
                h_flex().gap(px(theme::SM)).child(field("Start", &self.start)).child(field("Duration", &self.length)),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::{clock, trim};

    #[test]
    fn clock_reads_minutes_past_one() {
        assert_eq!(clock(12.0), "12.0 s");
        assert_eq!(clock(75.5), "1:15.5");
        assert_eq!(clock(600.0), "10:00.0");
    }

    #[test]
    fn times_are_written_short() {
        assert_eq!(trim(60.0), "60");
        assert_eq!(trim(1.25), "1.25");
    }
}
