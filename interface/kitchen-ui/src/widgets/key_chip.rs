//! A key shown as a chip beside a control's name (Merge `Ctrl+G`), so the key is learnt while the
//! button is used. Chips show while the command modifier is held (Ctrl; ⌘ on macOS) and the
//! window has focus, and hide when it is let go: [`key_hint`] keeps the chip's space, so nothing
//! moves. [`ShowKeys::Always`] (a setting) keeps them shown. A window's root redraws on the
//! modifier with [`redraw_on_modifiers`] (kitchen-shell's frame does it for every app on it).

use gpui_kit::{App, Div, Global, InteractiveElement, ParentElement as _, SharedString, Styled as _, Window, div, px};

use crate::theme::{self, color, fonts};

/// The chip for `key`, as written in keybindings (`alt-g`, `secondary-s`, `shift-space`).
pub fn key_chip(key: &str) -> Div {
    div()
        .flex_none()
        .px(px(4.))
        .min_w(px(16.))
        .text_center()
        .rounded(px(theme::RADIUS_SM))
        .border_1()
        .border_color(color::border())
        .bg(color::control())
        .text_color(color::text_muted())
        .text_xs()
        .font_family(fonts::MONO)
        .child(SharedString::from(key_label(key)))
}

/// When key chips show.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ShowKeys {
    /// While Ctrl (⌘) is held and the window has focus.
    #[default]
    WhileHeld,
    /// Always shown.
    Always,
}

struct KeysSetting(ShowKeys);

impl Global for KeysSetting {}

/// Sets when key chips show (Settings → Keyboard).
pub fn set_show_keys(mode: ShowKeys, cx: &mut App) {
    cx.set_global(KeysSetting(mode));
}

/// When key chips show.
pub fn show_keys(cx: &App) -> ShowKeys {
    cx.try_global::<KeysSetting>().map_or_else(ShowKeys::default, |s| s.0)
}

/// Whether key chips show now in `window`.
pub fn keys_shown(window: &Window, cx: &App) -> bool {
    show_keys(cx) == ShowKeys::Always || (window.is_window_active() && window.modifiers().secondary(cx))
}

/// The chip for `key`, shown only while keys are ([`keys_shown`]); hidden, its space is kept.
pub fn key_hint(key: &str, window: &Window, cx: &App) -> Div {
    let chip = key_chip(key);
    if keys_shown(window, cx) { chip } else { chip.opacity(0.) }
}

/// `root` redrawn whenever a modifier is pressed or let go, so [`key_hint`]s follow Ctrl.
pub fn redraw_on_modifiers<E: InteractiveElement>(root: E) -> E {
    root.on_modifiers_changed(|_, window, _| window.refresh())
}

/// `alt-g` → `Alt+G`, `secondary-s` → `Ctrl+S` (`⌘S` on macOS), `shift-space` → `Shift+Space`.
pub fn key_label(key: &str) -> String {
    let mac = cfg!(target_os = "macos");
    key.split('-')
        .map(|part| match part {
            "secondary" | "cmd" if mac => "⌘".to_string(),
            "secondary" | "ctrl" | "control" => "Ctrl".to_string(),
            "alt" if mac => "⌥".to_string(),
            "alt" => "Alt".to_string(),
            "shift" => "Shift".to_string(),
            "" => "-".to_string(),
            p if p.chars().count() == 1 => p.to_uppercase(),
            p => {
                let mut c = p.chars();
                c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
            }
        })
        .collect::<Vec<_>>()
        .join(if mac { "" } else { "+" })
}

#[cfg(test)]
mod tests {
    use super::key_label;

    #[test]
    fn keys_read_as_people_write_them() {
        if cfg!(target_os = "macos") {
            return;
        }
        assert_eq!(key_label("g"), "G");
        assert_eq!(key_label("alt-g"), "Alt+G");
        assert_eq!(key_label("secondary-s"), "Ctrl+S");
        assert_eq!(key_label("shift-space"), "Shift+Space");
    }
}
