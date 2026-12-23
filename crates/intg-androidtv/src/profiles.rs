//! Device profiles (`command-mapping`; design D3 of the change media-player): which features and
//! simple commands the media player of a TV offers, and which key a command of the profile sends or
//! which shell command it runs over ADB (design D10 of the change adb-features).
//!
//! A profile is a JSON file in `profiles/` of the configuration directory, read once at start
//! ([`Profiles::load`]). Parsing ([`parse`]) and selection ([`Profiles::select`]) are pure: the
//! bytes of a file in, a profile and the list of what it skipped out. The program holds a
//! built-in default profile, so that a TV can be controlled when no file can be read; a file whose
//! manufacturer is `default` replaces it.
//!
//! Every profile has an [`Origin`]. Only shipped profiles exist so far; profiles a user uploads
//! (a later change) get an origin of their own and are ranked by it before specificity and name.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

mod load;

use std::collections::HashMap;
use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use androidtv_remote::keycode::KeyCode;
use androidtv_remote::session::START_SETTLE;
use serde_json::{Map, Value};
use ucr_integration::entity::MediaPlayerFeature;

use crate::adb::shell;

/// The largest profile file that is read.
pub const MAX_FILE_SIZE: usize = 64 * 1024;

/// The most profile files that are read from one directory, in the order of their names.
pub const MAX_FILES: usize = 64;

/// The most entries of `command_map` taken from one profile; the rest is skipped.
pub const MAX_ENTRIES: usize = 256;

/// The most simple commands taken from one profile; the rest is skipped.
pub const MAX_SIMPLE_COMMANDS: usize = 256;

/// The longest simple command name the SDK takes.
const MAX_COMMAND_NAME: usize = 60;

/// The largest settle time a profile can set, in milliseconds (design D11 of the change
/// voice-assistant): ten times the largest value tested, well inside the 10 s limit of a
/// connection, which includes it.
pub const MAX_SETTLE_MS: u64 = 2000;

/// The manufacturer of the profile that replaces the built-in default.
pub const DEFAULT_MANUFACTURER: &str = "default";

/// The name of the built-in default profile.
pub const BUILT_IN: &str = "built-in";

/// How a mapped key is pressed (`command-mapping` "Key press actions").
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Action {
    /// One press.
    Short,
    /// A press held for the long-press duration, then released.
    Long,
    /// Two presses in direct succession.
    DoubleClick,
    /// The start of a held press, without its end.
    Begin,
    /// The end of a held press.
    End,
}

impl Action {
    /// The action of a profile's `action` member; case-sensitive, as the Python driver read it.
    fn from_name(name: &str) -> Option<Self> {
        Some(match name {
            "SHORT" => Self::Short,
            "LONG" => Self::Long,
            "DOUBLE_CLICK" => Self::DoubleClick,
            "BEGIN" => Self::Begin,
            "END" => Self::End,
            _ => return None,
        })
    }
}

/// A key and how it is pressed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Mapping {
    /// The key.
    pub key: KeyCode,
    /// How it is pressed.
    pub action: Action,
}

/// Where a profile comes from. Ranked in this order when several profiles match a TV.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub enum Origin {
    /// Shipped with the driver, in `profiles/` of the configuration directory, or built in.
    Shipped,
}

/// One device profile.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Profile {
    name: String,
    origin: Origin,
    manufacturer: String,
    model: String,
    features: Vec<MediaPlayerFeature>,
    simple_commands: Vec<String>,
    command_map: HashMap<String, Mapping>,
    /// The shell commands of the command map, by the same names; none is in both.
    adb_commands: HashMap<String, String>,
    /// The settle time of `settle_ms`; `None` without one.
    settle: Option<Duration>,
}

impl Profile {
    /// The built-in default profile, the one of the Python driver (`src/profiles.py:162-195` on
    /// `main`): no simple commands and no command map.
    #[must_use]
    pub fn built_in_default() -> Self {
        use MediaPlayerFeature as F;
        Self {
            name: BUILT_IN.to_owned(),
            origin: Origin::Shipped,
            manufacturer: DEFAULT_MANUFACTURER.to_owned(),
            model: String::new(),
            features: vec![
                F::OnOff,
                F::Toggle,
                F::Volume,
                F::VolumeUpDown,
                F::MuteToggle,
                F::PlayPause,
                F::Next,
                F::Previous,
                F::Home,
                F::Menu,
                F::ChannelSwitcher,
                F::DPad,
                F::SelectSource,
                F::MediaTitle,
                F::ColorButtons,
                F::FastForward,
                F::Rewind,
                F::Numpad,
                F::Guide,
                F::Info,
                F::Eject,
                F::OpenClose,
                F::AudioTrack,
                F::Subtitle,
                F::Record,
                F::Stop,
            ],
            simple_commands: Vec::new(),
            command_map: HashMap::new(),
            adb_commands: HashMap::new(),
            settle: None,
        }
    }

    /// The name: the file name, or [`BUILT_IN`].
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Where it comes from.
    #[must_use]
    pub fn origin(&self) -> Origin {
        self.origin
    }

    /// The manufacturer it matches, as a prefix ignoring case.
    #[must_use]
    pub fn manufacturer(&self) -> &str {
        &self.manufacturer
    }

    /// The model it matches, as a prefix ignoring case; empty: every model.
    #[must_use]
    pub fn model(&self) -> &str {
        &self.model
    }

    /// The features, in the order of the profile, without duplicates.
    #[must_use]
    pub fn features(&self) -> &[MediaPlayerFeature] {
        &self.features
    }

    /// The simple commands with a name the Remote accepts, in the order of the profile.
    #[must_use]
    pub fn simple_commands(&self) -> &[String] {
        &self.simple_commands
    }

    /// The simple commands a TV is offered: a command that is run over ADB only if the TV has ADB,
    /// as `adb` says.
    pub fn offered_commands(&self, adb: bool) -> impl Iterator<Item = &String> {
        let offered = move |name: &&String| adb || self.adb_command(name).is_none();
        self.simple_commands.iter().filter(offered)
    }

    /// The shell command of the command of exactly this name, run over ADB.
    #[must_use]
    pub fn adb_command(&self, name: &str) -> Option<&str> {
        self.adb_commands.get(name).map(String::as_str)
    }

    /// The key mapping of the command of exactly this name.
    #[must_use]
    pub fn mapping(&self, name: &str) -> Option<Mapping> {
        self.command_map.get(name).copied()
    }

    /// How long the driver waits after the TV's "remote start" before it sends the first key on
    /// a connection (`command-mapping` "A profile can set how long the driver waits after
    /// connecting"): the profile's `settle_ms`, or [`START_SETTLE`] (100 ms) without one.
    #[must_use]
    pub fn settle(&self) -> Duration {
        self.settle.unwrap_or(START_SETTLE)
    }

    /// The names of the command map, in no particular order.
    pub fn mapped_names(&self) -> impl Iterator<Item = &str> {
        let names = self.command_map.keys().chain(self.adb_commands.keys());
        names.map(String::as_str)
    }

    /// Whether it is the default profile.
    fn is_default(&self) -> bool {
        self.manufacturer == DEFAULT_MANUFACTURER
    }

    /// Whether it matches the manufacturer and model of a TV.
    fn matches(&self, manufacturer: &str, model: &str) -> bool {
        let prefix = |of: &str, prefix: &str| of.to_lowercase().starts_with(&prefix.to_lowercase());
        prefix(manufacturer, &self.manufacturer)
            && (self.model.is_empty() || prefix(model, &self.model))
    }
}

/// What parsing a profile left out; the rest of the profile is used.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Skipped {
    /// A feature the media player does not have, such as `search`.
    Feature(String),
    /// A simple command whose name the Remote does not accept, or that is a shell command itself.
    SimpleCommand(String),
    /// Simple commands over [`MAX_SIMPLE_COMMANDS`]: how many.
    SimpleCommands(usize),
    /// An entry of `command_map` that is not valid.
    Entry {
        /// The command name of the entry.
        name: String,
        /// Why.
        reason: String,
    },
    /// Entries of `command_map` over [`MAX_ENTRIES`]: how many.
    Entries(usize),
    /// A `settle_ms` that is not a whole number from 0 to [`MAX_SETTLE_MS`], as written.
    Settle(String),
}

impl fmt::Display for Skipped {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Skipped::Feature(name) => write!(f, "the unknown feature {name:?}"),
            Skipped::SimpleCommand(name) => {
                write!(f, "the simple command {name:?}: not a valid command name")
            }
            Skipped::SimpleCommands(count) => write!(
                f,
                "{count} simple commands over the bound of {MAX_SIMPLE_COMMANDS}"
            ),
            Skipped::Entry { name, reason } => {
                write!(f, "the command map entry {name:?}: {reason}")
            }
            Skipped::Entries(count) => {
                write!(
                    f,
                    "{count} command map entries over the bound of {MAX_ENTRIES}"
                )
            }
            Skipped::Settle(value) => write!(
                f,
                "the settle time {value}: not a whole number of milliseconds from 0 to \
                 {MAX_SETTLE_MS} (100 ms is used)"
            ),
        }
    }
}

/// A profile and what was left out of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Parsed {
    /// The profile.
    pub profile: Profile,
    /// What was left out, in the order found.
    pub skipped: Vec<Skipped>,
}

/// Why a file is not a profile.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum ParseError {
    /// Larger than [`MAX_FILE_SIZE`]: how large.
    TooLarge(usize),
    /// Not valid JSON.
    Json(String),
    /// Not a JSON object.
    NotAnObject,
    /// A member that must be there is missing.
    Missing(&'static str),
    /// A member has the wrong type.
    Invalid(&'static str),
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ParseError::TooLarge(size) => {
                write!(f, "{size} bytes, larger than {MAX_FILE_SIZE}")
            }
            ParseError::Json(error) => write!(f, "not valid JSON: {error}"),
            ParseError::NotAnObject => f.write_str("not a JSON object"),
            ParseError::Missing(member) => write!(f, "the member `{member}` is missing"),
            ParseError::Invalid(member) => write!(f, "the member `{member}` has the wrong type"),
        }
    }
}

impl std::error::Error for ParseError {}

/// Parses the bytes of the profile file `name` (`command-mapping` "Profile file format"). Lenient
/// where the spec says so: unknown features, invalid simple command names and invalid entries of
/// the command map are left out and listed in [`Parsed::skipped`].
///
/// `manufacturer` is required; `model`, `features`, `simple_commands` and `command_map` are empty
/// when missing; `settle_ms` is optional, and left out with a [`Skipped::Settle`] when it is not
/// a whole number from 0 to [`MAX_SETTLE_MS`]. `description` and unknown members are ignored.
///
/// # Errors
///
/// When the file is too large, not a JSON object, has no `manufacturer`, or a member has the
/// wrong type.
pub fn parse(name: &str, bytes: &[u8]) -> Result<Parsed, ParseError> {
    if bytes.len() > MAX_FILE_SIZE {
        return Err(ParseError::TooLarge(bytes.len()));
    }
    let value: Value =
        serde_json::from_slice(bytes).map_err(|error| ParseError::Json(error.to_string()))?;
    let Value::Object(object) = value else {
        return Err(ParseError::NotAnObject);
    };
    let manufacturer = match object.get("manufacturer") {
        Some(Value::String(manufacturer)) => manufacturer.clone(),
        Some(_) => return Err(ParseError::Invalid("manufacturer")),
        None => return Err(ParseError::Missing("manufacturer")),
    };
    let model = match object.get("model") {
        Some(Value::String(model)) => model.clone(),
        None | Some(Value::Null) => String::new(),
        Some(_) => return Err(ParseError::Invalid("model")),
    };
    let mut skipped = Vec::new();
    let features = features(strings(&object, "features")?, &mut skipped);
    let simple_commands = simple_commands(strings(&object, "simple_commands")?, &mut skipped);
    let (command_map, adb_commands) = match object.get("command_map") {
        Some(Value::Object(map)) => command_map(map, &mut skipped),
        None | Some(Value::Null) => Default::default(),
        Some(_) => return Err(ParseError::Invalid("command_map")),
    };
    let settle = object
        .get("settle_ms")
        .and_then(|value| settle(value, &mut skipped));
    Ok(Parsed {
        profile: Profile {
            name: name.to_owned(),
            origin: Origin::Shipped,
            manufacturer,
            model,
            features,
            simple_commands,
            command_map,
            adb_commands,
            settle,
        },
        skipped,
    })
}

/// The settle time of a `settle_ms` member: a whole number from 0 to [`MAX_SETTLE_MS`], also
/// written as a decimal number such as `400.0`; anything else, `null` included, is skipped.
fn settle(value: &Value, skipped: &mut Vec<Skipped>) -> Option<Duration> {
    let millis = value.as_u64().or_else(|| {
        let decimal = value.as_f64()?;
        if decimal.fract() != 0.0 || !(0.0..=2000.0).contains(&decimal) {
            return None;
        }
        // A whole number from 0 to 2000, checked above.
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let whole = decimal as u64;
        Some(whole)
    });
    match millis.filter(|millis| *millis <= MAX_SETTLE_MS) {
        Some(millis) => Some(Duration::from_millis(millis)),
        None => {
            skipped.push(Skipped::Settle(value.to_string()));
            None
        }
    }
}

/// The member as a list of texts; empty when missing.
fn strings<'a>(
    object: &'a Map<String, Value>,
    member: &'static str,
) -> Result<Vec<&'a str>, ParseError> {
    match object.get(member) {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(Value::Array(values)) => values
            .iter()
            .map(|value| value.as_str().ok_or(ParseError::Invalid(member)))
            .collect(),
        Some(_) => Err(ParseError::Invalid(member)),
    }
}

fn features(names: Vec<&str>, skipped: &mut Vec<Skipped>) -> Vec<MediaPlayerFeature> {
    let mut features = Vec::new();
    for name in names {
        match feature(name) {
            Some(feature) if !features.contains(&feature) => features.push(feature),
            Some(_) => {}
            None => skipped.push(Skipped::Feature(name.to_owned())),
        }
    }
    features
}

fn simple_commands(names: Vec<&str>, skipped: &mut Vec<Skipped>) -> Vec<String> {
    let mut commands: Vec<String> = Vec::new();
    let mut over = 0;
    for name in names {
        if !is_command_name(name) || shell::in_name(name).is_some() {
            skipped.push(Skipped::SimpleCommand(name.to_owned()));
        } else if commands.iter().any(|command| command == name) {
            // A duplicate adds nothing.
        } else if commands.len() >= MAX_SIMPLE_COMMANDS {
            over += 1;
        } else {
            commands.push(name.to_owned());
        }
    }
    if over > 0 {
        skipped.push(Skipped::SimpleCommands(over));
    }
    commands
}

/// The entries of `command_map`: those that press a key, and those that run a shell command.
fn command_map(
    map: &Map<String, Value>,
    skipped: &mut Vec<Skipped>,
) -> (HashMap<String, Mapping>, HashMap<String, String>) {
    let mut mappings = HashMap::new();
    let mut commands = HashMap::new();
    let mut over = 0;
    for (name, value) in map {
        if mappings.len() + commands.len() >= MAX_ENTRIES {
            over += 1;
            continue;
        }
        match entry(name, value) {
            Ok(Entry::Key(mapping)) => {
                mappings.insert(name.clone(), mapping);
            }
            Ok(Entry::Adb(command)) => {
                commands.insert(name.clone(), command);
            }
            Err(reason) => skipped.push(Skipped::Entry {
                name: name.clone(),
                reason,
            }),
        }
    }
    if over > 0 {
        skipped.push(Skipped::Entries(over));
    }
    (mappings, commands)
}

/// What an entry of `command_map` does.
enum Entry {
    /// It presses a key.
    Key(Mapping),
    /// It runs a shell command over ADB.
    Adb(String),
}

/// One entry of `command_map`.
fn entry(name: &str, value: &Value) -> Result<Entry, String> {
    let Value::Object(entry) = value else {
        return Err("not a JSON object".to_owned());
    };
    if shell::in_name(name).is_some() {
        // The remote entity runs the rest of the name: the entry would never be looked up.
        return Err(format!(
            "a name with {} is a shell command itself",
            shell::PREFIX
        ));
    }
    if let Some(command) = entry.get("adb") {
        return adb_entry(name, command, entry).map(Entry::Adb);
    }
    let key = match entry.get("keycode") {
        Some(Value::String(name)) => key_name(name),
        Some(Value::Number(number)) => key_number(number),
        Some(_) => Err("the key code is neither a text nor a number".to_owned()),
        None => Err("no key code".to_owned()),
    }?;
    let action = match entry.get("action") {
        None | Some(Value::Null) => Action::Short,
        Some(Value::String(action)) => {
            Action::from_name(action).ok_or_else(|| format!("the unknown action {action:?}"))?
        }
        Some(_) => return Err("the action is not a text".to_owned()),
    };
    Ok(Entry::Key(Mapping { key, action }))
}

/// The shell command of an entry with `adb` (`command-mapping` "Profile file format"). Its name has
/// to be one the Remote accepts: a media-player command, whose name has lower-case letters, stays a
/// key.
fn adb_entry(name: &str, command: &Value, entry: &Map<String, Value>) -> Result<String, String> {
    if entry.contains_key("keycode") || entry.contains_key("action") {
        return Err("both a key and an ADB command".to_owned());
    }
    if !is_command_name(name) {
        return Err("the name of an ADB command is not a valid command name".to_owned());
    }
    let Value::String(command) = command else {
        return Err("the ADB command is not a text".to_owned());
    };
    shell::check(command).map_err(|refused| refused.to_string())?;
    Ok(command.clone())
}

/// A key code given as a text: always a name, with `KEYCODE_` prefixed when it is missing, so
/// that `"3"` is `KEYCODE_3` and not the key code number 3.
///
/// # Errors
///
/// When the protocol does not know the key code; the text names it.
pub fn key_name(name: &str) -> Result<KeyCode, String> {
    let full = if name.to_ascii_uppercase().starts_with("KEYCODE_") {
        name.to_owned()
    } else {
        format!("KEYCODE_{name}")
    };
    full.parse()
        .map_err(|_| format!("the unknown key code {name:?}"))
}

/// A key code given as a JSON number.
fn key_number(number: &serde_json::Number) -> Result<KeyCode, String> {
    number
        .as_i64()
        .and_then(|number| i32::try_from(number).ok())
        .and_then(|number| number.to_string().parse().ok())
        .ok_or_else(|| format!("the unknown key code {number}"))
}

/// Whether the Remote accepts `name` as a simple command: upper-case letters, digits and
/// `/_.:+#*°@%()?-`, 1 to 60 characters (the SDK's rule).
#[must_use]
pub fn is_command_name(name: &str) -> bool {
    let allowed =
        |c: char| c.is_ascii_uppercase() || c.is_ascii_digit() || "/_.:+#*°@%()?-".contains(c);
    let length = name.chars().count();
    (1..=MAX_COMMAND_NAME).contains(&length) && name.chars().all(allowed)
}

/// The media-player features by their names in the Integration API.
const FEATURES: [(&str, MediaPlayerFeature); 46] = {
    use MediaPlayerFeature as F;
    [
        ("on_off", F::OnOff),
        ("toggle", F::Toggle),
        ("volume", F::Volume),
        ("volume_up_down", F::VolumeUpDown),
        ("mute_toggle", F::MuteToggle),
        ("mute", F::Mute),
        ("unmute", F::Unmute),
        ("play_pause", F::PlayPause),
        ("stop", F::Stop),
        ("next", F::Next),
        ("previous", F::Previous),
        ("fast_forward", F::FastForward),
        ("rewind", F::Rewind),
        ("repeat", F::Repeat),
        ("shuffle", F::Shuffle),
        ("seek", F::Seek),
        ("media_duration", F::MediaDuration),
        ("media_position", F::MediaPosition),
        ("media_title", F::MediaTitle),
        ("media_artist", F::MediaArtist),
        ("media_album", F::MediaAlbum),
        ("media_image_url", F::MediaImageUrl),
        ("media_type", F::MediaType),
        ("dpad", F::DPad),
        ("numpad", F::Numpad),
        ("home", F::Home),
        ("menu", F::Menu),
        ("context_menu", F::ContextMenu),
        ("guide", F::Guide),
        ("info", F::Info),
        ("color_buttons", F::ColorButtons),
        ("channel_switcher", F::ChannelSwitcher),
        ("select_source", F::SelectSource),
        ("select_sound_mode", F::SelectSoundMode),
        ("eject", F::Eject),
        ("open_close", F::OpenClose),
        ("audio_track", F::AudioTrack),
        ("subtitle", F::Subtitle),
        ("record", F::Record),
        ("settings", F::Settings),
        ("play_media", F::PlayMedia),
        ("play_media_action", F::PlayMediaAction),
        ("clear_playlist", F::ClearPlaylist),
        ("browse_media", F::BrowseMedia),
        ("search_media", F::SearchMedia),
        ("search_media_classes", F::SearchMediaClasses),
    ]
};

/// The feature of this name, ignoring case.
#[must_use]
pub fn feature(name: &str) -> Option<MediaPlayerFeature> {
    FEATURES
        .iter()
        .find(|(known, _)| known.eq_ignore_ascii_case(name))
        .map(|(_, feature)| *feature)
}

/// The loaded profiles and the default profile.
#[derive(Debug, Clone)]
pub struct Profiles {
    default: Arc<Profile>,
    /// The profiles that are matched, in ranking order.
    matched: Vec<Arc<Profile>>,
    /// How many profiles were given, the default file included.
    count: usize,
}

impl Profiles {
    /// The built-in default profile only.
    #[must_use]
    pub fn built_in() -> Self {
        Self::new(Vec::new())
    }

    /// These profiles. A profile whose manufacturer is `default` replaces the built-in default
    /// and is not matched; of several, the first in the ranking.
    #[must_use]
    pub fn new(profiles: Vec<Profile>) -> Self {
        let count = profiles.len();
        let mut profiles = profiles;
        profiles.sort_by(|a, b| rank(a).cmp(&rank(b)));
        let (defaults, matched): (Vec<Profile>, Vec<Profile>) =
            profiles.into_iter().partition(Profile::is_default);
        let default = defaults
            .into_iter()
            .next()
            .unwrap_or_else(Profile::built_in_default);
        Self {
            default: Arc::new(default),
            matched: matched.into_iter().map(Arc::new).collect(),
            count,
        }
    }

    /// The profile of a TV (`command-mapping` "A device profile is selected by manufacturer and
    /// model"): the first matching profile in the ranking (origin, a model before none, file
    /// name in byte order); the default when none matches or the manufacturer is not known.
    #[must_use]
    pub fn select(&self, manufacturer: &str, model: &str) -> Arc<Profile> {
        if manufacturer.is_empty() {
            return self.default.clone();
        }
        self.matched
            .iter()
            .find(|profile| profile.matches(manufacturer, model))
            .unwrap_or(&self.default)
            .clone()
    }

    /// The default profile.
    #[must_use]
    pub fn default_profile(&self) -> Arc<Profile> {
        self.default.clone()
    }

    /// How many profiles were loaded, a default file included.
    #[must_use]
    pub fn len(&self) -> usize {
        self.count
    }

    /// Whether no profile was loaded: only the built-in default is there.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.count == 0
    }
}

/// The ranking key of a profile among those that match.
fn rank(profile: &Profile) -> (Origin, bool, &[u8]) {
    (
        profile.origin,
        profile.model.is_empty(),
        profile.name.as_bytes(),
    )
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use ucr_integration::entity::MediaPlayer;

    use super::*;

    fn shipped(file: &str) -> Parsed {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../config/profiles")
            .join(file);
        parse(file, &std::fs::read(path).expect("the shipped file")).expect("a profile")
    }

    fn key(name: &str) -> KeyCode {
        name.parse().expect("a key")
    }

    fn mapping(name: &str, action: Action) -> Mapping {
        Mapping {
            key: key(name),
            action,
        }
    }

    #[test]
    fn every_feature_name_is_the_sdk_name() {
        for (name, feature) in FEATURES {
            let definition = MediaPlayer::entity("x", "x")
                .with_features([feature])
                .definition();
            assert_eq!(definition["features"], serde_json::json!([name]));
        }
    }

    /// `settle_ms` (design D11 of the change voice-assistant): absent gives 100 ms; a whole number
    /// from 0 to 2000 is kept; anything else gives 100 ms with one skip, and the rest of the
    /// profile is used.
    #[test]
    fn the_settle_time_of_a_profile() {
        let with = |settle: &str| {
            let member = if settle.is_empty() {
                String::new()
            } else {
                format!(r#", "settle_ms": {settle}"#)
            };
            let text = format!(
                r#"{{"manufacturer": "Acme", "simple_commands": ["APPS"],
                    "command_map": {{"APPS": {{"keycode": "HOME"}}}}{member}}}"#
            );
            parse("acme.json", text.as_bytes()).expect("a profile")
        };
        let ms = Duration::from_millis;
        for (settle, expected) in [
            ("", ms(100)),
            ("0", ms(0)),
            ("400", ms(400)),
            ("400.0", ms(400)),
            ("2000", ms(2000)),
        ] {
            let parsed = with(settle);
            assert_eq!(parsed.profile.settle(), expected, "{settle}");
            assert!(parsed.skipped.is_empty(), "{settle}: {:?}", parsed.skipped);
        }
        for settle in ["2001", "-1", "2.5", r#""fast""#, "null", "5000"] {
            let parsed = with(settle);
            assert_eq!(parsed.profile.settle(), ms(100), "{settle}");
            assert_eq!(
                parsed.skipped,
                [Skipped::Settle(settle.to_owned())],
                "{settle}"
            );
            assert_eq!(parsed.profile.simple_commands(), ["APPS"], "{settle}");
            assert_eq!(
                parsed.profile.mapping("APPS"),
                Some(mapping("HOME", Action::Short)),
                "{settle}"
            );
        }
        assert_eq!(Profile::built_in_default().settle(), ms(100));
    }

    /// The example of `docs/command_mapping.md` is a profile the loader takes.
    #[test]
    fn the_documented_settle_time_example_loads() {
        let docs = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/command_mapping.md");
        let text = std::fs::read_to_string(docs).expect("the documentation");
        let example = text
            .split("```json")
            .skip(1)
            .filter_map(|block| block.split("```").next())
            .find(|block| block.contains("\"settle_ms\""))
            .expect("an example with settle_ms");
        let parsed = parse("example.json", example.as_bytes()).expect("a profile");
        assert!(parsed.skipped.is_empty(), "{:?}", parsed.skipped);
        assert_eq!(parsed.profile.settle(), Duration::from_millis(300));
    }

    #[test]
    fn every_shipped_profile_loads_with_what_it_holds() {
        use MediaPlayerFeature as F;
        let default = shipped("default.json");
        assert!(default.profile.adb_commands.is_empty());
        assert_eq!(default.profile.manufacturer(), "default");
        assert_eq!(default.profile.simple_commands().len(), 59);
        assert_eq!(default.profile.features().len(), 27);
        assert!(default.profile.features().contains(&F::ColorButtons));
        assert_eq!(default.skipped, [Skipped::Feature("search".to_owned())]);
        assert_eq!(
            default.profile.mapping("HOME_LONG"),
            Some(mapping("HOME", Action::Long))
        );
        assert_eq!(default.profile.mapped_names().count(), 3);

        let shield = shipped("NVIDIA_SHIELD.json");
        assert!(shield.skipped.is_empty(), "{:?}", shield.skipped);
        assert_eq!(shield.profile.features().len(), 26);
        assert_eq!(shield.profile.simple_commands(), ["APPS", "APP_SWITCHER"]);
        assert_eq!(
            shield.profile.mapping("settings"),
            Some(mapping("BACK", Action::Long))
        );
        assert_eq!(
            shield.profile.mapping("APP_SWITCHER"),
            Some(mapping("HOME", Action::DoubleClick))
        );

        let chromecast = shipped("Google_Chromecast.json");
        assert_eq!(chromecast.profile.simple_commands(), ["SCREENSAVER"]);
        assert_eq!(
            chromecast.profile.mapping("context_menu"),
            Some(mapping("DPAD_CENTER", Action::Long))
        );
        assert_eq!(chromecast.profile.features().len(), 19);

        // No shipped profile sets a settle time (design D11 of the change voice-assistant).
        for profile in [&default, &shield, &chromecast] {
            assert_eq!(
                profile.profile.settle(),
                START_SETTLE,
                "{}",
                profile.profile.name()
            );
        }

        let onn = shipped("onn_Streaming_Device.json");
        assert!(onn.profile.simple_commands().is_empty());
        assert_eq!(onn.profile.mapped_names().count(), 1);

        let tpv = shipped("TPV.json");
        assert_eq!(
            tpv.profile.mapping("ENTER"),
            Some(mapping("66", Action::Short))
        );
        assert_eq!(
            tpv.profile.mapping("TELETEXT"),
            Some(mapping("233", Action::Short))
        );

        let dune = shipped("DUNE HD HOMATICS.json");
        assert_eq!(dune.profile.manufacturer(), "SEI Robotics");
        assert_eq!(dune.profile.simple_commands().len(), 10);
        assert_eq!(dune.profile.mapped_names().count(), 10);
        assert_eq!(
            dune.profile.mapping("DISNEY"),
            Some(mapping("142", Action::Short))
        );
    }

    #[test]
    fn a_key_code_text_is_a_name_and_a_number_is_a_number() {
        let profile = parse(
            "keys.json",
            br#"{"manufacturer": "Acme", "command_map": {
                "A": {"keycode": "3"}, "B": {"keycode": 3}, "C": {"keycode": "HOME"},
                "D": {"keycode": "KEYCODE_HOME"}, "E": {"keycode": "keycode_home"}}}"#,
        )
        .expect("a profile")
        .profile;
        assert_eq!(profile.mapping("A").map(|m| m.key), Some(key("KEYCODE_3")));
        assert_eq!(key("KEYCODE_3").value(), 10);
        for name in ["B", "C", "D", "E"] {
            assert_eq!(
                profile.mapping(name).map(|m| m.key.value()),
                Some(3),
                "{name}"
            );
        }
        assert_eq!(key_name("0").map(KeyCode::value), Ok(7));
    }

    #[test]
    fn feature_names_ignore_case() {
        for name in ["ON_OFF", "on_off", "On_Off"] {
            assert_eq!(feature(name), Some(MediaPlayerFeature::OnOff));
        }
        assert_eq!(feature("search"), None);
    }

    #[test]
    fn the_complete_profile_of_the_spec() {
        let parsed = parse(
            "acme.json",
            br#"{"manufacturer": "Acme", "model": "", "features": ["on_off", "dpad"], "simple_commands": ["APPS"], "command_map": {"APPS": {"keycode": "HOME", "action": "LONG"}}}"#,
        )
        .expect("a profile");
        assert!(parsed.skipped.is_empty());
        let profile = parsed.profile;
        assert_eq!(
            profile.features(),
            [MediaPlayerFeature::OnOff, MediaPlayerFeature::DPad]
        );
        assert_eq!(profile.simple_commands(), ["APPS"]);
        assert_eq!(profile.mapping("APPS"), Some(mapping("HOME", Action::Long)));
        assert_eq!(profile.mapped_names().count(), 1);
        assert_eq!(profile.origin(), Origin::Shipped);
        assert_eq!(profile.name(), "acme.json");
    }

    #[test]
    fn faulty_parts_are_skipped_and_the_rest_is_kept() {
        let parsed = parse(
            "faulty.json",
            r#"{"manufacturer": "Acme", "description": "x", "unknown": 1,
                "features": ["on_off", "make_coffee", "ON_OFF"],
                "simple_commands": ["APPS", "apps", "my command", "APPS", "°C"],
                "command_map": {
                    "GOOD": {"keycode": "HOME", "action": "DOUBLE_CLICK"},
                    "BAD_ACTION": {"keycode": "HOME", "action": "TRIPLE"},
                    "lower_action": {"keycode": "HOME", "action": "long"},
                    "BAD_KEY": {"keycode": "DOES_NOT_EXIST"},
                    "BAD_NUMBER": {"keycode": 99999},
                    "NO_KEY": {"action": "SHORT"},
                    "BEGIN": {"keycode": "MEDIA_FAST_FORWARD", "action": "BEGIN"},
                    "END": {"keycode": "MEDIA_FAST_FORWARD", "action": "END"}}}"#
                .as_bytes(),
        )
        .expect("a profile");
        let profile = &parsed.profile;
        assert_eq!(profile.features(), [MediaPlayerFeature::OnOff]);
        assert_eq!(profile.simple_commands(), ["APPS", "°C"]);
        assert_eq!(
            profile.mapping("GOOD"),
            Some(mapping("HOME", Action::DoubleClick))
        );
        assert_eq!(
            profile.mapping("BEGIN"),
            Some(mapping("MEDIA_FAST_FORWARD", Action::Begin))
        );
        assert_eq!(
            profile.mapping("END"),
            Some(mapping("MEDIA_FAST_FORWARD", Action::End))
        );
        assert_eq!(profile.mapped_names().count(), 3);
        assert!(
            parsed
                .skipped
                .contains(&Skipped::Feature("make_coffee".to_owned()))
        );
        assert!(
            parsed
                .skipped
                .contains(&Skipped::SimpleCommand("apps".to_owned()))
        );
        assert!(
            parsed
                .skipped
                .contains(&Skipped::SimpleCommand("my command".to_owned()))
        );
        let entries: Vec<&str> = parsed
            .skipped
            .iter()
            .filter_map(|skipped| match skipped {
                Skipped::Entry { name, .. } => Some(name.as_str()),
                _ => None,
            })
            .collect();
        for name in [
            "BAD_ACTION",
            "lower_action",
            "BAD_KEY",
            "BAD_NUMBER",
            "NO_KEY",
        ] {
            assert!(entries.contains(&name), "{name}: {entries:?}");
        }
    }

    /// Requirement "Profile file format", the scenarios "An ADB command" and "Both kinds in one
    /// mapping": a faulty entry is reported, and the rest of the profile is used.
    #[test]
    fn an_adb_entry_is_a_shell_command_with_a_command_name() {
        let long = "x".repeat(shell::MAX_CHARS + 1);
        let json = format!(
            r#"{{"manufacturer": "Acme", "simple_commands": ["AUDIO_TV", "ADB:REBOOT", "APPS"],
                "command_map": {{
                "AUDIO_TV": {{"adb": "settings put global example 0"}},
                "APPS": {{"keycode": "HOME", "action": "LONG"}},
                "BOTH": {{"keycode": "HOME", "adb": "input"}},
                "WITH_ACTION": {{"action": "LONG", "adb": "input"}},
                "NO_TEXT": {{"adb": 3}},
                "NULL": {{"adb": null}},
                "EMPTY": {{"adb": " "}},
                "NUL": {{"adb": "a\u0000b"}},
                "LONG": {{"adb": "{long}"}},
                "settings": {{"adb": "input"}},
                "MY COMMAND": {{"adb": "input"}},
                "ADB:X": {{"adb": "input"}},
                "adb:KEY": {{"keycode": "HOME"}}}}}}"#
        );
        let parsed = parse("acme.json", json.as_bytes()).expect("a profile");
        let profile = &parsed.profile;
        assert_eq!(
            profile.adb_command("AUDIO_TV"),
            Some("settings put global example 0")
        );
        assert_eq!(profile.adb_command("audio_tv"), None);
        assert_eq!(profile.mapping("AUDIO_TV"), None);
        assert_eq!(profile.mapping("APPS"), Some(mapping("HOME", Action::Long)));
        assert_eq!(profile.adb_command("APPS"), None);
        assert_eq!(profile.mapped_names().count(), 2);
        let mut faulty: Vec<&str> = parsed
            .skipped
            .iter()
            .filter_map(|skipped| match skipped {
                Skipped::Entry { name, .. } => Some(name.as_str()),
                _ => None,
            })
            .collect();
        faulty.sort_unstable();
        assert_eq!(
            faulty,
            [
                "ADB:X",
                "BOTH",
                "EMPTY",
                "LONG",
                "MY COMMAND",
                "NO_TEXT",
                "NUL",
                "NULL",
                "WITH_ACTION",
                "adb:KEY",
                "settings"
            ]
        );
        let simple = Skipped::SimpleCommand("ADB:REBOOT".to_owned());
        assert!(parsed.skipped.contains(&simple), "{:?}", parsed.skipped);
        let offered = |adb| profile.offered_commands(adb).collect::<Vec<_>>();
        assert_eq!(offered(true), ["AUDIO_TV", "APPS"]);
        assert_eq!(offered(false), ["APPS"]);
    }

    /// The example of `docs/command_mapping.md` is a profile the loader takes.
    #[test]
    fn the_documented_adb_example_loads() {
        let docs = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/command_mapping.md");
        let text = std::fs::read_to_string(docs).expect("the documentation");
        let example = text
            .split("```json")
            .skip(1)
            .filter_map(|block| block.split("```").next())
            .find(|block| block.contains("\"adb\""))
            .expect("an example with adb");
        let parsed = parse("example.json", example.as_bytes()).expect("a profile");
        assert!(parsed.skipped.is_empty(), "{:?}", parsed.skipped);
        let commands = parsed.profile.simple_commands();
        assert!(!commands.is_empty());
        for name in commands {
            assert!(parsed.profile.adb_command(name).is_some(), "{name}");
        }
    }

    #[test]
    fn a_file_that_is_no_profile_is_an_error() {
        assert!(matches!(parse("x", b"{"), Err(ParseError::Json(_))));
        assert_eq!(parse("x", b"[]"), Err(ParseError::NotAnObject));
        assert_eq!(
            parse("x", br#"{"model": "Box"}"#),
            Err(ParseError::Missing("manufacturer"))
        );
        assert_eq!(
            parse("x", br#"{"manufacturer": 3}"#),
            Err(ParseError::Invalid("manufacturer"))
        );
        assert_eq!(
            parse("x", br#"{"manufacturer": "A", "features": "dpad"}"#),
            Err(ParseError::Invalid("features"))
        );
        let large = vec![b' '; MAX_FILE_SIZE + 1];
        assert_eq!(
            parse("x", &large),
            Err(ParseError::TooLarge(MAX_FILE_SIZE + 1))
        );
        // Only the manufacturer is required.
        let minimal = parse("x", br#"{"manufacturer": "A"}"#).expect("a profile");
        assert!(minimal.profile.features().is_empty());
    }

    #[test]
    fn the_bounds_of_a_profile() {
        let commands: Vec<String> = (0..300).map(|n| format!("\"C{n}\"")).collect();
        let entries: Vec<String> = (0..300)
            .map(|n| format!("\"E{n:03}\": {{\"keycode\": \"HOME\"}}"))
            .collect();
        let json = format!(
            r#"{{"manufacturer": "A", "simple_commands": [{}], "command_map": {{{}}}}}"#,
            commands.join(","),
            entries.join(",")
        );
        let parsed = parse("big.json", json.as_bytes()).expect("a profile");
        assert_eq!(parsed.profile.simple_commands().len(), MAX_SIMPLE_COMMANDS);
        assert_eq!(parsed.profile.simple_commands()[255], "C255");
        assert_eq!(parsed.profile.mapped_names().count(), MAX_ENTRIES);
        assert!(parsed.skipped.contains(&Skipped::SimpleCommands(44)));
        assert!(parsed.skipped.contains(&Skipped::Entries(44)));
    }

    #[test]
    fn the_command_name_rule_of_the_sdk() {
        for valid in [
            "APPS",
            "KEYCODE_RIGHT_BRACKET",
            "A/B_C.D:E+F#G*H°I@J%K(L)M?N-O",
            "9",
        ] {
            assert!(is_command_name(valid), "{valid}");
        }
        for invalid in ["", "apps", "MY COMMAND", "Ä", &"A".repeat(61)] {
            assert!(!is_command_name(invalid), "{invalid}");
        }
        assert!(is_command_name(&"A".repeat(60)));
    }

    #[test]
    fn the_built_in_default() {
        let default = Profile::built_in_default();
        assert_eq!(default.name(), BUILT_IN);
        assert_eq!(default.features().len(), 26);
        assert!(default.features().contains(&MediaPlayerFeature::Volume));
        assert!(default.simple_commands().is_empty());
        assert_eq!(default.mapped_names().count(), 0);
    }

    fn profile(name: &str, manufacturer: &str, model: &str) -> Profile {
        let json = format!(r#"{{"manufacturer": "{manufacturer}", "model": "{model}"}}"#);
        parse(name, json.as_bytes()).expect("a profile").profile
    }

    fn selected(profiles: &Profiles, manufacturer: &str, model: &str) -> String {
        profiles.select(manufacturer, model).name().to_owned()
    }

    #[test]
    fn selection_by_manufacturer_and_model() {
        let profiles = Profiles::new(vec![
            profile("shield", "NVIDIA", "SHIELD"),
            profile("chromecast", "Google", "Chromecast"),
            profile("acme", "Acme", ""),
            profile("zz-acme-box", "Acme", "Box"),
        ]);
        // Manufacturer and model are prefixes.
        assert_eq!(selected(&profiles, "NVIDIA", "SHIELD Android TV"), "shield");
        // Case is ignored.
        assert_eq!(selected(&profiles, "google", "CHROMECAST HD"), "chromecast");
        // A profile without a model matches every model.
        assert_eq!(selected(&profiles, "Acme", "Anything"), "acme");
        assert_eq!(selected(&profiles, "Acme Corp", ""), "acme");
        // The more specific profile wins, also when its name comes later.
        assert_eq!(selected(&profiles, "Acme", "Box 2"), "zz-acme-box");
        // The model does not match.
        assert_eq!(selected(&profiles, "Google", "Pixel Tablet"), BUILT_IN);
        // Unknown manufacturer, empty manufacturer.
        assert_eq!(selected(&profiles, "Sony", "Bravia"), BUILT_IN);
        assert_eq!(selected(&profiles, "", "SHIELD"), BUILT_IN);
        assert_eq!(profiles.len(), 4);
    }

    #[test]
    fn among_equals_the_first_name_in_byte_order_wins() {
        let profiles = Profiles::new(vec![
            profile("b.json", "Acme", ""),
            profile("B.json", "Acme", ""),
            profile("a.json", "Acme", ""),
        ]);
        assert_eq!(selected(&profiles, "Acme", "X"), "B.json");
    }

    #[test]
    fn a_default_file_replaces_the_built_in_default_and_is_not_matched() {
        let profiles = Profiles::new(vec![profile("default.json", "default", "")]);
        assert_eq!(selected(&profiles, "Sony", ""), "default.json");
        assert_eq!(selected(&profiles, "default", ""), "default.json");
        assert_eq!(profiles.len(), 1);
        let none = Profiles::built_in();
        assert!(none.is_empty());
        assert_eq!(none.default_profile().name(), BUILT_IN);
    }

    #[test]
    fn the_shipped_profiles_are_selected_for_their_devices() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../config/profiles");
        let mut files: Vec<String> = std::fs::read_dir(dir)
            .expect("the shipped profiles")
            .map(|entry| {
                entry
                    .expect("an entry")
                    .file_name()
                    .to_string_lossy()
                    .into_owned()
            })
            .collect();
        files.sort();
        let profiles = Profiles::new(files.iter().map(|file| shipped(file).profile).collect());
        assert_eq!(profiles.len(), 6);
        for (manufacturer, model, expected) in [
            ("NVIDIA", "SHIELD Android TV", "NVIDIA_SHIELD.json"),
            ("Google", "Chromecast HD", "Google_Chromecast.json"),
            (
                "onn",
                "onn. Streaming Device 4K pro",
                "onn_Streaming_Device.json",
            ),
            ("TPV", "2023 Philips", "TPV.json"),
            ("SEI Robotics", "Box R 4K Plus", "DUNE HD HOMATICS.json"),
            ("Sony", "BRAVIA", "default.json"),
            ("", "", "default.json"),
        ] {
            assert_eq!(
                selected(&profiles, manufacturer, model),
                expected,
                "{manufacturer}"
            );
        }
    }
}
