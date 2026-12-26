//! Maps keys to the few actions a TV remote has.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Up,
    Down,
    Left,
    Right,
    Select,
    Back,
    Home,
    Play,
    Pause,
    PlayPause,
    Stop,
    Rewind,
    FastForward,
}

/// The key table for everything that Slint reports. Keys are the characters Slint reports; non-printable keys are
/// control or private-use characters, as listed in `slint::platform::Key`.
pub const KEYS: &[(char, Action)] = &[
    ('\u{F700}', Action::Up),
    ('\u{F701}', Action::Down),
    ('\u{F702}', Action::Left),
    ('\u{F703}', Action::Right),
    ('\n', Action::Select),
    ('\u{1b}', Action::Back),   // Escape
    ('\u{08}', Action::Back),   // Backspace
    ('\u{F748}', Action::Back), // Back
    ('\u{F729}', Action::Home),
];

/// `repeat` is true for the events a held-down key generates. Those only move focus:
/// a long press on Select must not launch something twice.
pub fn action_for(key: &str, repeat: bool) -> Option<Action> {
    let mut chars = key.chars();
    let (Some(key), None) = (chars.next(), chars.next()) else {
        return None;
    };
    let (_, action) = KEYS.iter().find(|(k, _)| *k == key)?;
    let moves = matches!(
        action,
        Action::Up | Action::Down | Action::Left | Action::Right
    );
    (moves || !repeat).then_some(*action)
}

/// Media keys, which Slint does not report. The codes are those of Android's `KeyEvent`.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub fn media_action(key_code: i32) -> Option<Action> {
    Some(match key_code {
        126 => Action::Play,
        127 => Action::Pause,
        79 | 85 => Action::PlayPause, // The button of a headset, and the usual one.
        86 => Action::Stop,
        89 | 273 => Action::Rewind, // Rewind, and skip backward.
        90 | 272 => Action::FastForward,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use slint::platform::Key;

    #[test]
    fn table_matches_slint_key_codes() {
        for (key, action) in [
            (Key::UpArrow, Action::Up),
            (Key::DownArrow, Action::Down),
            (Key::LeftArrow, Action::Left),
            (Key::RightArrow, Action::Right),
            (Key::Return, Action::Select),
            (Key::Escape, Action::Back),
            (Key::Backspace, Action::Back),
            (Key::Back, Action::Back),
            (Key::Home, Action::Home),
        ] {
            let text = char::from(key).to_string();
            assert_eq!(action_for(&text, false), Some(action));
        }
    }

    #[test]
    fn other_keys_do_nothing() {
        assert_eq!(action_for("", false), None);
        assert_eq!(action_for("a", false), None);
        assert_eq!(action_for("\n\n", false), None);
    }

    #[test]
    fn maps_media_keys() {
        assert_eq!(media_action(85), Some(Action::PlayPause));
        assert_eq!(media_action(89), Some(Action::Rewind));
        // Volume is left to the system.
        assert_eq!(media_action(24), None);
    }

    #[test]
    fn only_movement_repeats() {
        assert_eq!(action_for("\u{F701}", true), Some(Action::Down));
        assert_eq!(action_for("\n", true), None);
        assert_eq!(action_for("\u{1b}", true), None);
    }
}
