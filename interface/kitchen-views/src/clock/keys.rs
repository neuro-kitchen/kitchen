//! The playback keys: their actions, the `[playback]` section's defaults, and their bindings.

use gpui_kit::{Action, App, KeyBinding, KeyBindingContextPredicate, actions};

actions!(
    kitchen_views,
    [
        /// Play or pause.
        TogglePlay,
        /// One frame forward.
        StepForward,
        /// One frame back.
        StepBack,
        /// Ten frames forward.
        JumpForward,
        /// Ten frames back.
        JumpBack,
        /// Play faster.
        Faster,
        /// Play slower.
        Slower,
    ]
);

/// The `[playback]` section of `keybindings.toml`: commands and their default keys.
pub const PLAYBACK_KEYS: &[(&str, &[&str])] = &[
    ("toggle_play", &["space"]),
    ("step_forward", &["right", "."]),
    ("step_back", &["left", ","]),
    ("jump_forward", &["shift-right"]),
    ("jump_back", &["shift-left"]),
    ("faster", &["]"]),
    ("slower", &["["]),
];

/// The playback section's name.
pub const SECTION: &str = "playback";

fn action(name: &str) -> Option<Box<dyn Action>> {
    Some(match name {
        "toggle_play" => Box::new(TogglePlay),
        "step_forward" => Box::new(StepForward),
        "step_back" => Box::new(StepBack),
        "jump_forward" => Box::new(JumpForward),
        "jump_back" => Box::new(JumpBack),
        "faster" => Box::new(Faster),
        "slower" => Box::new(Slower),
        _ => return None,
    })
}

/// The binding of `command` to `key` in the key context `context` (a workspace's, so the space
/// bar plays the video there and does something else elsewhere). An app resolves `[playback]`
/// with kitchen-shell's `keys::resolve` and binds what this gives.
pub fn binding(command: &str, key: &str, context: &str, cx: &App) -> Option<KeyBinding> {
    let context = KeyBindingContextPredicate::parse(context).ok().map(std::rc::Rc::new);
    KeyBinding::load(key, action(command)?, context, false, None, cx).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clock::RATES;

    #[test]
    fn every_playback_key_names_an_action() {
        assert!(PLAYBACK_KEYS.iter().all(|(name, _)| action(name).is_some()));
        assert_eq!(RATES[3], 1.0, "the default rate is in the list");
    }
}
