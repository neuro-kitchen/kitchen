//! The controls of a live source, for any app that shows one: a pill with its state, Preview
//! (run without storing), Record, Stop, Mark (a note at this moment), and Live (follow the newest
//! data, or return to it after scrolling back). Plain data in: the app says what state the source
//! is in and whether this client may control it, and gets each click back.

use std::rc::Rc;

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{Disableable as _, Sizable as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, ElementId, Hsla, IntoElement, ParentElement as _, RenderOnce, SharedString, Styled as _, Window, div, px,
};

use crate::theme::color;

/// What a live source is doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LiveState {
    /// Not reported yet, or starting up.
    #[default]
    Unknown,
    /// Ready, not running.
    Idle,
    /// Running, nothing stored.
    Preview,
    /// Running and storing.
    Recording,
    /// Failed; it needs attention (the app says why).
    Faulted,
    /// Stopped, its files still being finished (nothing starts until they are).
    Finishing,
}

impl LiveState {
    /// Its name on the pill.
    pub fn label(self) -> &'static str {
        match self {
            LiveState::Unknown => "Connecting",
            LiveState::Idle => "Idle",
            LiveState::Preview => "Preview",
            LiveState::Recording => "Recording",
            LiveState::Faulted => "Faulted",
            LiveState::Finishing => "Finishing",
        }
    }

    /// Running (previewing or recording).
    pub fn running(self) -> bool {
        matches!(self, LiveState::Preview | LiveState::Recording)
    }

    fn dot(self) -> Hsla {
        match self {
            LiveState::Recording => color::danger(),
            LiveState::Preview => color::success(),
            LiveState::Faulted | LiveState::Finishing => color::warning(),
            LiveState::Idle | LiveState::Unknown => color::text_muted(),
        }
    }
}

/// What the user asked of the live source.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LiveAction {
    /// Run without storing.
    Preview,
    /// Run and store.
    Record,
    /// Stop the run.
    Stop,
    /// A note at this moment.
    Mark,
    /// Follow the newest data (again).
    Follow,
}

type OnAction = Rc<dyn Fn(LiveAction, &mut Window, &mut App)>;

/// A live source's controls ([`live_bar`]).
#[derive(IntoElement)]
pub struct LiveBar {
    id: ElementId,
    state: LiveState,
    following: bool,
    may_control: bool,
    name: SharedString,
    on_action: OnAction,
}

/// The controls of the live source `name` in `state`; `following`: the view shows its newest
/// data; `may_control`: this client may start, stop and mark it (otherwise those are greyed, with
/// why in their tooltip).
pub fn live_bar(
    id: impl Into<ElementId>,
    name: impl Into<SharedString>,
    state: LiveState,
    following: bool,
    may_control: bool,
    on_action: impl Fn(LiveAction, &mut Window, &mut App) + 'static,
) -> LiveBar {
    LiveBar { id: id.into(), state, following, may_control, name: name.into(), on_action: Rc::new(on_action) }
}

impl RenderOnce for LiveBar {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let Self { id, state, following, may_control, name, on_action } = self;
        let control_tip = |tip: &str| -> SharedString {
            if may_control { tip.to_string().into() } else { format!("{tip} (another client controls {name})").into() }
        };
        let button = |key: &str, label: &str, action: LiveAction, enabled: bool, tip: SharedString| {
            let f = on_action.clone();
            Button::new(SharedString::from(format!("{id}-{key}")))
                .small()
                .ghost()
                .label(label.to_string())
                .tooltip(tip)
                .disabled(!enabled)
                .on_click(move |_, window, cx| f(action, window, cx))
        };
        let pill = h_flex()
            .flex_none()
            .gap_1p5()
            .px_2()
            .h(px(22.))
            .items_center()
            .rounded_full()
            .border_1()
            .border_color(color::border())
            .child(div().w(px(8.)).h(px(8.)).rounded_full().bg(state.dot()))
            .child(div().text_xs().child(state.label()));
        let idle = state == LiveState::Idle;
        let follow = {
            let f = on_action.clone();
            Button::new(SharedString::from(format!("{id}-follow")))
                .small()
                .map(|b| if following { b.primary() } else { b.outline() })
                .label(if following { "● Live" } else { "● Return to live" })
                .tooltip(if following {
                    format!("Following {name}: scroll back any time, the run goes on")
                } else {
                    format!("Back to the newest data of {name} and follow it")
                })
                .on_click(move |_, window, cx| f(LiveAction::Follow, window, cx))
        };
        h_flex()
            .gap_1()
            .items_center()
            .child(pill)
            .child(button(
                "preview",
                "Preview",
                LiveAction::Preview,
                may_control && idle,
                control_tip("Run without storing"),
            ))
            .child(button(
                "record",
                "Record",
                LiveAction::Record,
                may_control && idle,
                control_tip("Run and store a recording"),
            ))
            .child(button(
                "stop",
                "Stop",
                LiveAction::Stop,
                may_control && state.running(),
                control_tip("Stop the run"),
            ))
            .child(button(
                "mark",
                "Mark",
                LiveAction::Mark,
                may_control && state.running(),
                control_tip("A note at this moment"),
            ))
            .child(follow)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn states_name_themselves_and_say_when_they_run() {
        let all = [
            LiveState::Unknown,
            LiveState::Idle,
            LiveState::Preview,
            LiveState::Recording,
            LiveState::Faulted,
            LiveState::Finishing,
        ];
        let running: Vec<_> = all.iter().filter(|s| s.running()).collect();
        assert_eq!(running, [&LiveState::Preview, &LiveState::Recording]);
        let labels: std::collections::BTreeSet<_> = all.iter().map(|s| s.label()).collect();
        assert_eq!(labels.len(), all.len(), "each state its own name");
    }
}
