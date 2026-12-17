//! The resolution of a command name into what it does and the key that does it (`command-mapping`
//! "A command is resolved in a fixed order"; design D5 of the change media-player). One pure
//! resolution for the media-player entity and the remote entity of M3d.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use androidtv_remote::keycode::KeyCode;

use crate::profiles::{Action, Mapping, Profile, key_name};

/// What a power command asks for (`power-and-volume`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Power {
    /// `on`: the power key only when the TV is not on.
    On,
    /// `off`: the power key only when the TV is on.
    Off,
    /// `toggle`: the power key always.
    Toggle,
}

/// What a volume command asks for (`power-and-volume`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Volume {
    /// `volume_up`.
    Up,
    /// `volume_down`.
    Down,
    /// `mute_toggle`.
    MuteToggle,
}

/// What a command is, and the key that does it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Resolved {
    /// A key press.
    Key(Mapping),
    /// A power command, with the key of the profile or the built-in mapping.
    Power(Power, Mapping),
    /// A volume command, with the key of the profile or the built-in mapping.
    Volume(Volume, Mapping),
}

impl Resolved {
    /// The key and how it is pressed.
    #[must_use]
    pub fn mapping(&self) -> Mapping {
        match self {
            Resolved::Key(mapping) | Resolved::Power(_, mapping) | Resolved::Volume(_, mapping) => {
                *mapping
            }
        }
    }
}

/// The built-in mapping of the media-player commands to key code names (`command-mapping`
/// "Built-in mapping of …"), each a short press. A name is a key name: `KEYCODE_` is prefixed when
/// missing, so `KEYCODE_0` is the digit key and not the key code number 0.
const BUILT_IN: [(&str, &str); 48] = [
    // Power and volume.
    ("on", "POWER"),
    ("off", "POWER"),
    ("toggle", "POWER"),
    ("volume_up", "VOLUME_UP"),
    ("volume_down", "VOLUME_DOWN"),
    ("mute_toggle", "VOLUME_MUTE"),
    // Playback.
    ("play_pause", "MEDIA_PLAY_PAUSE"),
    ("stop", "MEDIA_STOP"),
    ("previous", "MEDIA_PREVIOUS"),
    ("next", "MEDIA_NEXT"),
    ("fast_forward", "MEDIA_FAST_FORWARD"),
    ("rewind", "MEDIA_REWIND"),
    ("record", "MEDIA_RECORD"),
    ("eject", "MEDIA_EJECT"),
    ("open_close", "MEDIA_CLOSE"),
    ("audio_track", "MEDIA_AUDIO_TRACK"),
    ("subtitle", "CAPTIONS"),
    // Navigation and menus.
    ("cursor_up", "DPAD_UP"),
    ("cursor_down", "DPAD_DOWN"),
    ("cursor_left", "DPAD_LEFT"),
    ("cursor_right", "DPAD_RIGHT"),
    ("cursor_enter", "DPAD_CENTER"),
    ("back", "BACK"),
    ("home", "HOME"),
    ("menu", "MENU"),
    ("context_menu", "TV_MEDIA_CONTEXT_MENU"),
    ("settings", "SETTINGS"),
    ("search", "SEARCH"),
    ("info", "INFO"),
    ("guide", "GUIDE"),
    // Channels, digits, colours, recordings.
    ("channel_up", "CHANNEL_UP"),
    ("channel_down", "CHANNEL_DOWN"),
    ("live", "TV"),
    ("my_recordings", "DVR"),
    ("function_red", "PROG_RED"),
    ("function_green", "PROG_GREEN"),
    ("function_yellow", "PROG_YELLOW"),
    ("function_blue", "PROG_BLUE"),
    ("digit_0", "KEYCODE_0"),
    ("digit_1", "KEYCODE_1"),
    ("digit_2", "KEYCODE_2"),
    ("digit_3", "KEYCODE_3"),
    ("digit_4", "KEYCODE_4"),
    ("digit_5", "KEYCODE_5"),
    ("digit_6", "KEYCODE_6"),
    ("digit_7", "KEYCODE_7"),
    ("digit_8", "KEYCODE_8"),
    ("digit_9", "KEYCODE_9"),
];

/// The command names of the built-in mapping, in its order: for the simple commands of the
/// remote entity (M3d, its design D5).
pub const BUILT_IN_NAMES: [&str; BUILT_IN.len()] = {
    let mut names = [""; BUILT_IN.len()];
    let mut i = 0;
    while i < BUILT_IN.len() {
        names[i] = BUILT_IN[i].0;
        i += 1;
    }
    names
};

/// Resolves a command name for the TV's profile, in the order of `command-mapping`: the profile's
/// entry of exactly `name`; the built-in mapping by `name` ignoring case; a name that starts with
/// `KEYCODE_` as that key; a name of digits only as the key code number. `None` when nothing
/// resolves it, or the protocol does not know the key.
///
/// A power or volume command (`on`, `off`, `toggle`, `volume_up`, `volume_down`, `mute_toggle`,
/// ignoring case) is resolved as such, with the key the steps give it.
#[must_use]
pub fn resolve(profile: &Profile, name: &str) -> Option<Resolved> {
    let mapping = profile
        .mapping(name)
        .or_else(|| built_in(name))
        .or_else(|| key_code(name))?;
    let lower = name.to_ascii_lowercase();
    Some(match lower.as_str() {
        "on" => Resolved::Power(Power::On, mapping),
        "off" => Resolved::Power(Power::Off, mapping),
        "toggle" => Resolved::Power(Power::Toggle, mapping),
        "volume_up" => Resolved::Volume(Volume::Up, mapping),
        "volume_down" => Resolved::Volume(Volume::Down, mapping),
        "mute_toggle" => Resolved::Volume(Volume::MuteToggle, mapping),
        _ => Resolved::Key(mapping),
    })
}

/// The built-in mapping of `name`, ignoring case.
fn built_in(name: &str) -> Option<Mapping> {
    let (_, key) = BUILT_IN
        .iter()
        .find(|(command, _)| command.eq_ignore_ascii_case(name))?;
    short(key_name(key).ok()?)
}

/// A key code name with its `KEYCODE_` prefix as given, or a key code number.
fn key_code(name: &str) -> Option<Mapping> {
    let is_number = !name.is_empty() && name.bytes().all(|b| b.is_ascii_digit());
    if !name.starts_with("KEYCODE_") && !is_number {
        return None;
    }
    short(name.parse().ok()?)
}

fn short(key: KeyCode) -> Option<Mapping> {
    Some(Mapping {
        key,
        action: Action::Short,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profiles::{Profiles, parse};

    fn key(name: &str) -> KeyCode {
        key_name(name).expect("a key")
    }

    fn mapping(name: &str, action: Action) -> Mapping {
        Mapping {
            key: key(name),
            action,
        }
    }

    fn shipped(file: &str) -> Profile {
        let path = format!(
            "{}/../../config/profiles/{file}",
            env!("CARGO_MANIFEST_DIR")
        );
        let bytes = std::fs::read(&path).expect("a shipped profile");
        parse(file, &bytes).expect("a profile").profile
    }

    fn default() -> Profile {
        Profile::built_in_default()
    }

    fn key_of(profile: &Profile, name: &str) -> Option<Mapping> {
        resolve(profile, name).map(|resolved| resolved.mapping())
    }

    #[test]
    fn every_row_of_the_built_in_tables() {
        let rows = [
            ("play_pause", "MEDIA_PLAY_PAUSE"),
            ("stop", "MEDIA_STOP"),
            ("previous", "MEDIA_PREVIOUS"),
            ("next", "MEDIA_NEXT"),
            ("fast_forward", "MEDIA_FAST_FORWARD"),
            ("rewind", "MEDIA_REWIND"),
            ("record", "MEDIA_RECORD"),
            ("eject", "MEDIA_EJECT"),
            ("open_close", "MEDIA_CLOSE"),
            ("audio_track", "MEDIA_AUDIO_TRACK"),
            ("subtitle", "CAPTIONS"),
            ("cursor_up", "DPAD_UP"),
            ("cursor_down", "DPAD_DOWN"),
            ("cursor_left", "DPAD_LEFT"),
            ("cursor_right", "DPAD_RIGHT"),
            ("cursor_enter", "DPAD_CENTER"),
            ("back", "BACK"),
            ("home", "HOME"),
            ("menu", "MENU"),
            ("context_menu", "TV_MEDIA_CONTEXT_MENU"),
            ("settings", "SETTINGS"),
            ("search", "SEARCH"),
            ("info", "INFO"),
            ("guide", "GUIDE"),
            ("channel_up", "CHANNEL_UP"),
            ("channel_down", "CHANNEL_DOWN"),
            ("live", "TV"),
            ("my_recordings", "DVR"),
            ("function_red", "PROG_RED"),
            ("function_green", "PROG_GREEN"),
            ("function_yellow", "PROG_YELLOW"),
            ("function_blue", "PROG_BLUE"),
            ("toggle", "POWER"),
            ("on", "POWER"),
            ("off", "POWER"),
            ("volume_up", "VOLUME_UP"),
            ("volume_down", "VOLUME_DOWN"),
            ("mute_toggle", "VOLUME_MUTE"),
        ];
        for (command, code) in rows {
            assert_eq!(
                key_of(&default(), command),
                Some(mapping(code, Action::Short)),
                "{command}"
            );
        }
        for digit in 0..=9 {
            let resolved = key_of(&default(), &format!("digit_{digit}")).expect("a digit");
            assert_eq!(resolved.key, key(&format!("KEYCODE_{digit}")));
            assert_eq!(
                resolved.key.name(),
                Some(format!("KEYCODE_{digit}").as_str())
            );
        }
        // Every name of the table resolves.
        for name in BUILT_IN_NAMES {
            assert!(key_of(&default(), name).is_some(), "{name}");
        }
    }

    #[test]
    fn digit_0_is_the_digit_key_not_the_key_code_number_0() {
        let digit = key_of(&default(), "digit_0").expect("a key");
        assert_eq!(digit.key.value(), 7);
    }

    #[test]
    fn the_profile_comes_first() {
        let shield = shipped("NVIDIA_SHIELD.json");
        assert_eq!(
            resolve(&shield, "settings"),
            Some(Resolved::Key(mapping("BACK", Action::Long)))
        );
        let chromecast = shipped("Google_Chromecast.json");
        assert_eq!(
            resolve(&chromecast, "context_menu"),
            Some(Resolved::Key(mapping("DPAD_CENTER", Action::Long)))
        );
        assert_eq!(
            resolve(&chromecast, "SCREENSAVER"),
            Some(Resolved::Key(mapping("BACK", Action::DoubleClick)))
        );
    }

    #[test]
    fn the_built_in_mapping_ignores_case() {
        assert_eq!(
            key_of(&default(), "PLAY_PAUSE"),
            Some(mapping("MEDIA_PLAY_PAUSE", Action::Short))
        );
        assert_eq!(
            key_of(&default(), "search"),
            Some(mapping("SEARCH", Action::Short))
        );
    }

    #[test]
    fn profile_names_are_case_sensitive() {
        let profile = parse(
            "acme.json",
            br#"{"manufacturer": "Acme", "command_map": {"APPS": {"keycode": "HOME", "action": "LONG"}}}"#,
        )
        .expect("a profile")
        .profile;
        assert_eq!(
            key_of(&profile, "APPS"),
            Some(mapping("HOME", Action::Long))
        );
        assert_eq!(resolve(&profile, "apps"), None);
    }

    #[test]
    fn key_codes_by_name_and_number() {
        assert_eq!(
            resolve(&default(), "KEYCODE_F12"),
            Some(Resolved::Key(mapping("F12", Action::Short)))
        );
        let number = key_of(&default(), "142").expect("a key");
        assert_eq!(number.key.value(), 142);
        assert_eq!(number.action, Action::Short);
        // The prefix is taken as given.
        assert_eq!(resolve(&default(), "keycode_f12"), None);
    }

    #[test]
    fn unknown_commands_are_not_resolved() {
        assert_eq!(resolve(&default(), "KEYCODE_DOES_NOT_EXIST"), None);
        assert_eq!(resolve(&default(), "make_coffee"), None);
        assert_eq!(resolve(&default(), "99999"), None);
        assert_eq!(resolve(&default(), ""), None);
    }

    #[test]
    fn power_and_volume_are_resolved_as_such_with_the_profile_key() {
        let profile = parse(
            "acme.json",
            br#"{"manufacturer": "Acme", "command_map": {"on": {"keycode": "TV_POWER"}}}"#,
        )
        .expect("a profile")
        .profile;
        assert_eq!(
            resolve(&profile, "on"),
            Some(Resolved::Power(
                Power::On,
                mapping("TV_POWER", Action::Short)
            ))
        );
        let power = mapping("POWER", Action::Short);
        assert_eq!(
            resolve(&default(), "OFF"),
            Some(Resolved::Power(Power::Off, power))
        );
        assert_eq!(
            resolve(&default(), "toggle"),
            Some(Resolved::Power(Power::Toggle, power))
        );
        assert_eq!(
            resolve(&default(), "volume_up"),
            Some(Resolved::Volume(
                Volume::Up,
                mapping("VOLUME_UP", Action::Short)
            ))
        );
        assert_eq!(
            resolve(&default(), "volume_down"),
            Some(Resolved::Volume(
                Volume::Down,
                mapping("VOLUME_DOWN", Action::Short)
            ))
        );
        assert_eq!(
            resolve(&default(), "mute_toggle"),
            Some(Resolved::Volume(
                Volume::MuteToggle,
                mapping("VOLUME_MUTE", Action::Short)
            ))
        );
    }

    #[test]
    fn the_shipped_default_profile_has_its_long_presses() {
        let profiles = Profiles::new(vec![shipped("default.json")]);
        let default = profiles.default_profile();
        assert_eq!(
            key_of(&default, "HOME_LONG"),
            Some(mapping("HOME", Action::Long))
        );
    }
}
