//! A nudge: a short card that asks before an action the person may regret skipping (Record with
//! the NWB form half empty). It never blocks: one button does what was asked anyway, one goes to
//! fix it, and "don't ask again" silences it for that reason ([`NudgeMemo`]).

use std::collections::BTreeSet;
use std::rc::Rc;

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::{Sizable as _, h_flex, v_flex};
use gpui_kit::{
    App, ElementId, FontWeight, IntoElement, ParentElement as _, RenderOnce, SharedString, Styled as _, Window, div, px,
};

use crate::theme::{self, color};

/// What the person chose on a nudge.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NudgeChoice {
    /// Go and fix it.
    Fix,
    /// Do what was asked anyway.
    Proceed,
}

/// The reasons the person silenced ("don't ask again"), kept by the app with its settings.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct NudgeMemo {
    silenced: BTreeSet<String>,
}

impl NudgeMemo {
    /// Whether to nudge for `reason`: only when it applies and was not silenced.
    pub fn should(&self, reason: &str, applies: bool) -> bool {
        applies && !self.silenced.contains(reason)
    }

    /// Never nudge for `reason` again.
    pub fn silence(&mut self, reason: impl Into<String>) {
        self.silenced.insert(reason.into());
    }

    /// Nudge for `reason` again.
    pub fn unsilence(&mut self, reason: &str) {
        self.silenced.remove(reason);
    }
}

type OnChoice = Rc<dyn Fn(NudgeChoice, bool, &mut Window, &mut App)>;

/// The card ([`nudge`]); the app places it (under the button that asked, as an overlay).
#[derive(IntoElement)]
pub struct Nudge {
    id: ElementId,
    title: SharedString,
    message: SharedString,
    fix: SharedString,
    proceed: SharedString,
    on_choice: OnChoice,
}

/// A nudge titled `title` saying `message`; `fix` and `proceed` label its buttons; `on_choice`
/// gets the choice and whether "don't ask again" was ticked.
pub fn nudge(
    id: impl Into<ElementId>,
    title: impl Into<SharedString>,
    message: impl Into<SharedString>,
    fix: impl Into<SharedString>,
    proceed: impl Into<SharedString>,
    on_choice: impl Fn(NudgeChoice, bool, &mut Window, &mut App) + 'static,
) -> Nudge {
    Nudge {
        id: id.into(),
        title: title.into(),
        message: message.into(),
        fix: fix.into(),
        proceed: proceed.into(),
        on_choice: Rc::new(on_choice),
    }
}

impl RenderOnce for Nudge {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let Self { id, title, message, fix, proceed, on_choice } = self;
        // "Don't ask again" lives as long as the card shows
        let silence = window.use_keyed_state(SharedString::from(format!("{id}-silence")), cx, |_, _| false);
        let ticked = *silence.read(cx);
        let choose = |choice: NudgeChoice| {
            let f = on_choice.clone();
            move |_: &gpui_kit::ClickEvent, window: &mut Window, cx: &mut App| f(choice, ticked, window, cx)
        };
        let tick = silence.clone();
        v_flex()
            .w(px(340.))
            .gap(px(theme::SM))
            .p(px(theme::MD))
            .rounded(px(theme::RADIUS_LG))
            .border_1()
            .border_color(color::border())
            .bg(color::raised())
            .shadow_lg()
            .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).child(title))
            .child(div().text_sm().text_color(color::text_muted()).child(message))
            .child(
                h_flex()
                    .gap(px(theme::SM))
                    .child(
                        Button::new(SharedString::from(format!("{id}-fix")))
                            .small()
                            .primary()
                            .label(fix)
                            .on_click(choose(NudgeChoice::Fix)),
                    )
                    .child(
                        Button::new(SharedString::from(format!("{id}-proceed")))
                            .small()
                            .ghost()
                            .label(proceed)
                            .on_click(choose(NudgeChoice::Proceed)),
                    ),
            )
            .child(
                Checkbox::new(SharedString::from(format!("{id}-again")))
                    .small()
                    .label("Don't ask again")
                    .checked(ticked)
                    .on_click(move |v, _, cx| {
                        tick.update(cx, |s, cx| {
                            *s = *v;
                            cx.notify();
                        })
                    }),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_silenced_reason_is_never_asked_and_an_inapplicable_one_neither() {
        let mut memo = NudgeMemo::default();
        assert!(memo.should("nwb", true));
        assert!(!memo.should("nwb", false));
        memo.silence("nwb");
        assert!(!memo.should("nwb", true));
        assert!(memo.should("other", true));
        memo.unsilence("nwb");
        assert!(memo.should("nwb", true));
    }
}
