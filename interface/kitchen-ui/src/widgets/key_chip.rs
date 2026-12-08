//! A key shown as a chip beside a control's name (Merge `G`), so the key is learnt while the
//! button is used.

use gpui_kit::{Div, ParentElement as _, SharedString, Styled as _, div, px};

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
