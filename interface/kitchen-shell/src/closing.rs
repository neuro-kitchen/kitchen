//! Closing the app with work not saved yet: every way out (the window's close button, the
//! system's close request, Quit) asks first.
//!
//! An app or a plugin says what is unsaved with [`register`]; the frame does the asking. With
//! nothing unsaved, the app closes at once.

use std::rc::Rc;

use gpui_kit::component::WindowExt as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dialog::DialogId;
use gpui_kit::component::h_flex;
use gpui_kit::{App, Global, ParentElement as _, SharedString, Styled as _, Window, px};
use kitchen_ui::theme;

/// Runs with the window (saving, closing).
pub type Act = Rc<dyn Fn(&mut Window, &mut App)>;

/// Work that closing the app would lose.
#[derive(Clone)]
pub struct Unsaved {
    /// What it is, for people ("Curation of day1.sorting.zarr: 5 edits").
    pub what: SharedString,
    /// Saves it. One that saves in the background is still unsaved when this returns: the app
    /// then stays open, and closes the next time it is asked to.
    pub save: Act,
}

type Ask = Rc<dyn Fn(&App) -> Vec<Unsaved>>;

#[derive(Default)]
struct Asks {
    asks: Vec<Ask>,
    /// The question on screen (it may be gone since).
    asking: Option<DialogId>,
}

impl Global for Asks {}

/// Adds `ask`: what is unsaved at this moment (nothing: an empty list).
pub fn register(cx: &mut App, ask: impl Fn(&App) -> Vec<Unsaved> + 'static) {
    cx.default_global::<Asks>().asks.push(Rc::new(ask));
}

/// Everything unsaved now, of every [`register`]ed part.
pub fn unsaved(cx: &App) -> Vec<Unsaved> {
    cx.try_global::<Asks>().map(|a| a.asks.iter().flat_map(|ask| ask(cx)).collect()).unwrap_or_default()
}

/// Closes the window, asking first when something is unsaved.
pub fn close_window(window: &mut Window, cx: &mut App) {
    ask_then(Rc::new(|window, _| window.remove_window()), window, cx);
}

/// Quits the app, asking first when something is unsaved.
pub fn quit(window: &mut Window, cx: &mut App) {
    ask_then(Rc::new(|_, cx| cx.quit()), window, cx);
}

/// Asks on the system's close request too (the window manager, Alt+F4, macOS's button).
pub(crate) fn guard(window: &mut Window, cx: &mut App) {
    window.on_window_should_close(cx, |window, cx| {
        if unsaved(cx).is_empty() {
            return true;
        }
        close_window(window, cx);
        false
    });
}

/// Runs `close`, at once with nothing unsaved, else on the user's answer.
fn ask_then(close: Act, window: &mut Window, cx: &mut App) {
    let work = unsaved(cx);
    if work.is_empty() {
        close(window, cx);
        return;
    }
    // Asked already (the button pressed twice)
    if let Some(open) = window.active_dialog(cx)
        && cx.try_global::<Asks>().and_then(|a| a.asking) == Some(open)
    {
        return;
    }
    let what = work.iter().map(|u| u.what.as_ref()).collect::<Vec<_>>().join("; ");
    let id = window.open_alert_dialog(cx, move |alert, _, _| {
        let (discard, save) = (close.clone(), close.clone());
        alert.title("Save before closing?").description(format!("Not saved yet: {what}.")).footer(
            h_flex()
                .w_full()
                .justify_end()
                .gap(px(theme::SM))
                .child(
                    Button::new("closing-cancel")
                        .ghost()
                        .label("Cancel")
                        .on_click(|_, window, cx| window.close_dialog(cx)),
                )
                .child(Button::new("closing-discard").danger().label("Close without saving").on_click(
                    move |_, window, cx| {
                        window.close_dialog(cx);
                        discard(window, cx);
                    },
                ))
                .child(Button::new("closing-save").primary().label("Save and close").on_click(move |_, window, cx| {
                    window.close_dialog(cx);
                    for u in unsaved(cx) {
                        (u.save)(window, cx);
                    }
                    // A save that failed or is still under way: the app stays, its status says why
                    if unsaved(cx).is_empty() {
                        save(window, cx);
                    }
                })),
        )
    });
    cx.default_global::<Asks>().asking = Some(id);
}
