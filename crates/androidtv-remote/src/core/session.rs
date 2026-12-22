//! The session part of the protocol core (design D5, D6 and D7 of the change protocol-crate): a
//! state machine for one connection to the remote service of a TV, without I/O and without a
//! clock. See [`SessionMachine`] for how the layer drives it.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use std::fmt;
use std::time::{Duration, Instant};

use bytes::Bytes;
use prost::Message;
use tracing::{debug, warn};

use super::voice::{Answer, Voice, VoiceEvent, VoiceStart, VoiceTrigger};
use crate::Error;
use crate::framing::encode;
use crate::keycode::{Direction, KeyCode};
use crate::proto::remote::client_message::MessageType as ToTv;
use crate::proto::remote::remote_adjust_volume_level::Adjustment;
use crate::proto::remote::remote_device_info::Os;
use crate::proto::remote::remote_ime_edit::Edit;
use crate::proto::remote::remote_volume_state::VolumeControl as RemoteVolumeControl;
use crate::proto::remote::server_message::MessageType as FromTv;
use crate::proto::remote::{
    ClientMessage, RemoteAdjustVolumeLevel, RemoteAppLinkLaunchRequest, RemoteConfigure,
    RemoteDeviceInfo, RemoteEditorInfo, RemoteErrorCode, RemoteExtractedText, RemoteImeBatchEdit,
    RemoteImeEdit, RemoteImeEditorAction, RemoteImeKeyInject, RemoteImeReplaceText,
    RemoteImeShowRequest, RemoteKeyCode, RemoteKeyInject, RemotePingResponse, RemoteSetActive,
    RemoteSetVolumeLevel, RemoteVoiceCodec, RemoteVoiceEnd, RemoteVolumeState, ServerMessage,
};

/// The connection is closed when nothing was received from or sent to the TV for this long.
///
/// The TV pings every five seconds while no command is sent, and itself closes a connection
/// after three unanswered pings.
pub const IDLE_TIMEOUT: Duration = Duration::from_secs(16);

/// Limit for connecting and for the TV to become ready (ADR 0005).
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

/// The default of [`Options::settle`]: how long after "remote start" the session becomes ready.
/// A Chromecast HD (remote service 7.1) ignored a key sent at once or 7 ms after "remote start",
/// and took every key sent 50 ms or more after it (2026-12-18); this is twice that, short enough
/// for a fast reconnect after a wake (ADR 0005 item 6). A device that needs more gets it from its
/// caller, such as the driver's device profile.
pub const START_SETTLE: Duration = Duration::from_millis(100);

/// What the client says about itself, as the reference clients do (D-RP-4).
const CLIENT_PACKAGE: &str = "atvremote";
const CLIENT_VERSION: &str = "1.0.0";
/// The package the TV names in "start input" when its own keyboard app reports instead of the
/// remote service: a placeholder, not an app the user opened (design D19).
pub const PLACEHOLDER_PACKAGE: &str = "com.google.android.tv.remote.service";
/// Android's `EditorInfo.IME_FLAG_NO_ENTER_ACTION`: the enter key of the field has no action.
const IME_FLAG_NO_ENTER_ACTION: i32 = 0x4000_0000;

/// Prefix that turns an app identifier into a link the TV can launch (design D9).
const MARKET_LINK: &str = "market://launch?id=";

/// A set of protocol features, as negotiated with the TV.
#[derive(Clone, Copy, PartialEq, Eq, Default, Hash)]
pub struct Features(i32);

impl Features {
    /// Keep-alive pings.
    pub const PING: Self = Self(1 << 0);
    /// Key presses.
    pub const KEY: Self = Self(1 << 1);
    /// Text input state, which is also how the foreground app is reported.
    pub const IME: Self = Self(1 << 2);
    /// Voice sessions.
    pub const VOICE: Self = Self(1 << 3);
    /// Push-to-talk: voice sessions the client begins without a key press. Offered only while
    /// Google's assistant is the TV's default; androidtvremote2 calls it `UNKNOWN_1`.
    pub const PTT_ASSISTANT: Self = Self(1 << 4);
    /// Power state.
    pub const POWER: Self = Self(1 << 5);
    /// Volume state.
    pub const VOLUME: Self = Self(1 << 6);
    /// Media session; not offered by remote service 7.1. Named for reports only.
    pub const MEDIA_SESSION: Self = Self(1 << 7);
    /// Gamepad; named for reports only.
    pub const GAMEPAD: Self = Self(1 << 8);
    /// Launching apps by link.
    pub const APP_LINK: Self = Self(1 << 9);
    /// Choosing the audio output; not offered by remote service 7.1. Named for reports only.
    pub const AUDIO_DEVICES: Self = Self(1 << 10);
    /// Making the TV's own remote ring; named for reports only.
    pub const FIND_MY_REMOTE: Self = Self(1 << 11);
    /// What the client cannot do without: key presses and app links.
    pub const ESSENTIAL: Self = Self(Self::KEY.0 | Self::APP_LINK.0);

    const NAMES: [(Self, &'static str); 12] = [
        (Self::PING, "ping"),
        (Self::KEY, "key"),
        (Self::IME, "ime"),
        (Self::VOICE, "voice"),
        (Self::PTT_ASSISTANT, "ptt_assistant"),
        (Self::POWER, "power"),
        (Self::VOLUME, "volume"),
        (Self::MEDIA_SESSION, "media_session"),
        (Self::GAMEPAD, "gamepad"),
        (Self::APP_LINK, "app_link"),
        (Self::AUDIO_DEVICES, "audio_devices"),
        (Self::FIND_MY_REMOTE, "find_my_remote"),
    ];

    /// No feature.
    #[must_use]
    pub const fn empty() -> Self {
        Self(0)
    }

    /// The set the raw bits stand for, unknown bits included.
    #[must_use]
    pub const fn from_bits(bits: i32) -> Self {
        Self(bits)
    }

    /// The raw bits as exchanged with the TV.
    #[must_use]
    pub const fn bits(self) -> i32 {
        self.0
    }

    /// Whether every feature of `other` is in this set.
    #[must_use]
    pub const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    /// Whether the set holds no feature.
    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }
}

impl std::ops::BitOr for Features {
    type Output = Self;
    fn bitor(self, rhs: Self) -> Self {
        Self(self.0 | rhs.0)
    }
}

impl std::ops::BitAnd for Features {
    type Output = Self;
    fn bitand(self, rhs: Self) -> Self {
        Self(self.0 & rhs.0)
    }
}

impl std::ops::Not for Features {
    type Output = Self;
    fn not(self) -> Self {
        Self(!self.0)
    }
}

impl fmt::Debug for Features {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let names: Vec<&str> = Self::NAMES
            .iter()
            .filter(|(flag, _)| self.contains(*flag))
            .map(|(_, n)| *n)
            .collect();
        let known = Self::NAMES.iter().fold(0, |bits, (flag, _)| bits | flag.0);
        write!(f, "{}", names.join(" "))?;
        if self.0 & !known != 0 {
            write!(f, " +{:#x}", self.0 & !known)?;
        }
        Ok(())
    }
}

/// What to ask the TV for when connecting.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Options {
    /// Ask for text input state. Needed to learn the foreground app. Some devices then show a
    /// hint to use the keyboard of the mobile device.
    pub ime: bool,
    /// Ask for voice sessions.
    pub voice: bool,
    /// Ask for push-to-talk, and for voice with it. Only granted when the TV offers it.
    pub ptt: bool,
    /// Limit for connecting and for the TV to become ready, the settle time included.
    pub timeout: Duration,
    /// How long after "remote start" the session becomes ready, so that the TV takes the first
    /// key ([`START_SETTLE`] by default). A device that loses the first key after connecting may
    /// need more; zero makes the session ready at "remote start", as the parent is.
    pub settle: Duration,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            ime: true,
            voice: false,
            ptt: false,
            timeout: CONNECT_TIMEOUT,
            settle: START_SETTLE,
        }
    }
}

impl Options {
    /// The features to ask for: ping, key, power, volume and app link always, input method,
    /// voice and push-to-talk as the options say. The TV is asked only for those it offers.
    #[must_use]
    pub fn features(self) -> Features {
        let mut features = Features::PING
            | Features::KEY
            | Features::POWER
            | Features::VOLUME
            | Features::APP_LINK;
        if self.ime {
            features = features | Features::IME;
        }
        if self.voice || self.ptt {
            features = features | Features::VOICE;
        }
        if self.ptt {
            features = features | Features::PTT_ASSISTANT;
        }
        features
    }
}

/// What the TV reports about itself when a session starts.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DeviceInfo {
    /// Manufacturer, for example `NVIDIA`.
    pub manufacturer: String,
    /// Model, for example `SHIELD Android TV`.
    pub model: String,
    /// Version of the Android TV Remote Service on the TV, for example `7.1.1035172387`
    /// (`device_info.app_version` of its configuration).
    pub software_version: String,
    /// Android version of the TV (`device_info.os_version` of its configuration), empty when the
    /// TV leaves it out or names another operating system than Android. The parent does not read
    /// it (design D9 of `voice-by-support`).
    pub os_version: String,
}

/// The Android version of the TV's device information: kept only when the TV names Android as its
/// operating system or names none.
fn android_version(os: Option<i32>, os_version: Option<String>) -> String {
    match os {
        None => os_version.unwrap_or_default(),
        Some(os) if os == Os::Android as i32 => os_version.unwrap_or_default(),
        Some(_) => String::new(),
    }
}

/// Volume as the TV reports it: the state of the audio output device the TV plays on.
///
/// The TV sends the level, the range and the mute state only with [`VolumeControl::Variable`];
/// otherwise they are `None`, not zero or "not muted". Another field the TV leaves out has the
/// default of the definition (0, empty, [`VolumeControl::None`]).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Volume {
    /// Current level, between `min` and `max`; `None` when the TV did not send it (a negative
    /// level counts as not sent).
    pub level: Option<u32>,
    /// Highest level; `None` when the TV did not send it.
    pub max: Option<u32>,
    /// Whether the TV is muted; `None` when the TV did not send it.
    pub muted: Option<bool>,
    /// Lowest level; `None` when the TV did not send it.
    pub min: Option<u32>,
    /// How the volume of the output device can be changed.
    pub control: VolumeControl,
    /// The output device, Android's `AudioDeviceInfo.getId()`. The TV ignores a volume request
    /// that names another device; [`Request::SetVolume`] and [`Request::AdjustVolume`] name this
    /// one. `None` when the TV did not report it.
    pub device_id: Option<i32>,
    /// The kind of output device, Android's `AudioDeviceInfo.getType()`: for example 2 the
    /// built-in speaker, 9 HDMI, 10 HDMI ARC; 0 is unknown.
    pub device_type: i32,
    /// The name of the output device.
    pub device_name: String,
}

/// How the volume of the TV's output device can be changed (`RemoteVolumeState.volume_control`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum VolumeControl {
    /// It cannot be changed. Also when the TV does not report the control.
    #[default]
    None,
    /// Up and down only: the TV sends no level, range or mute state.
    Incremental,
    /// Up and down, or set to a level between the minimum and the maximum.
    Variable,
    /// A value the definition does not know, as the TV sent it.
    Other(i32),
}

impl From<i32> for VolumeControl {
    fn from(value: i32) -> Self {
        match RemoteVolumeControl::try_from(value) {
            Ok(RemoteVolumeControl::None) => Self::None,
            Ok(RemoteVolumeControl::Incremental) => Self::Incremental,
            Ok(RemoteVolumeControl::Variable) => Self::Variable,
            Err(_) => Self::Other(value),
        }
    }
}

impl fmt::Display for VolumeControl {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::None => f.write_str("none"),
            Self::Incremental => f.write_str("incremental"),
            Self::Variable => f.write_str("variable"),
            Self::Other(value) => write!(f, "unknown ({value})"),
        }
    }
}

/// A step of the volume (`RemoteAdjustVolumeLevel.adjustment`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VolumeAdjustment {
    /// One step up.
    Raise,
    /// One step down.
    Lower,
    /// Mutes, or unmutes when muted.
    ToggleMute,
}

impl From<VolumeAdjustment> for Adjustment {
    fn from(adjustment: VolumeAdjustment) -> Self {
        match adjustment {
            VolumeAdjustment::Raise => Self::Raise,
            VolumeAdjustment::Lower => Self::Lower,
            VolumeAdjustment::ToggleMute => Self::ToggleMute,
        }
    }
}

/// Android's `EditorInfo.IME_MASK_ACTION`: the bits of [`TextField::ime_options`] that hold the
/// field's standard action.
pub const IME_MASK_ACTION: i32 = 0xff;

/// The text field of the TV that has the focus (design D19), from "start input": the TV's
/// `RemoteEditorInfo`, Android's `EditorInfo`. A field the TV leaves out has the default of the
/// definition (0 or empty). The text of a password field ([`TextField::is_password`]) is not
/// reliable.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TextField {
    /// The editor's id, never 0, new for every focused field. Text requests name it; the TV drops
    /// an edit for another one.
    pub editor_id: i32,
    /// Android's `InputType` of the field, never 0: for example `0x1` plain text, `0x81` a
    /// password, `0x2` a number.
    pub input_type: i32,
    /// Android's `EditorInfo.imeOptions`; its low byte ([`IME_MASK_ACTION`]) is the standard
    /// action of the enter key.
    pub ime_options: i32,
    /// The label of a custom action of the enter key; empty without one.
    pub action_label: String,
    /// The id of a custom action of the enter key; 0 without one.
    pub action_id: i32,
    /// The hint the field shows while it is empty, for example `Search`.
    pub hint: String,
    /// The field's label.
    pub label: String,
    /// The package of the app the field belongs to.
    pub package: String,
    /// The id of the field's view in its app.
    pub field_id: i32,
    /// The name of the field in its app.
    pub field_name: String,
    /// The field's text, once the TV reported it.
    pub text: Option<FieldText>,
}

impl TextField {
    /// The action of the field's enter key (design D19): [`TextField::action_id`] when it is not
    /// 0, otherwise the standard action of [`TextField::ime_options`] (`& IME_MASK_ACTION`),
    /// Android's `EditorInfo.IME_ACTION_*`: 2 go, 3 search, 4 send, 5 next, 6 done, 7 previous.
    /// `None` when the field has no action: that is 0 (unspecified) or 1 (none), or the options
    /// have `IME_FLAG_NO_ENTER_ACTION` (`0x40000000`). [`Request::EditorAction`] then sends the
    /// enter key.
    #[must_use]
    pub fn action(&self) -> Option<i32> {
        let action = if self.action_id == 0 {
            self.ime_options & IME_MASK_ACTION
        } else {
            self.action_id
        };
        let none = matches!(action, 0 | 1) || self.ime_options & IME_FLAG_NO_ENTER_ACTION != 0;
        (!none).then_some(action)
    }

    /// Whether the field takes a password (Android's `InputType`: a text password, visible
    /// password or web password, or a number password). Its reported text is not reliable.
    #[must_use]
    pub fn is_password(&self) -> bool {
        let variation = self.input_type & 0xff0;
        match self.input_type & 0x0f {
            1 => matches!(variation, 0x80 | 0x90 | 0xe0),
            2 => variation == 0x10,
            _ => false,
        }
    }
}

/// The text of a field as the TV reports it (`RemoteExtractedText`, Android's `ExtractedText`):
/// always the whole text. Positions count UTF-16 code units, as Android's `String` does
/// ([`text_len`]).
#[derive(Clone, Default, PartialEq, Eq)]
pub struct FieldText {
    /// The id of this version of the text: new for every version, a counter without meaning.
    /// An edit names the latest one; the TV does not check it while this client made the last
    /// change.
    pub id: i32,
    /// The text.
    pub text: String,
    /// Start of the selection; the cursor when it equals the end.
    pub selection_start: i32,
    /// End of the selection.
    pub selection_end: i32,
    /// Whether the TV marked the text as the result of this client's own edit (`is_predicted`
    /// of "text changed"); `false` for the text of "start input".
    pub predicted: bool,
}

/// Never prints the text, which may be a password (design D11): only its length.
impl fmt::Debug for FieldText {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FieldText")
            .field("id", &self.id)
            .field("len", &text_len(&self.text))
            .field("selection_start", &self.selection_start)
            .field("selection_end", &self.selection_end)
            .field("predicted", &self.predicted)
            .finish()
    }
}

/// The length of `text` as the protocol counts positions and lengths: UTF-16 code units, as
/// Android's `String.length()` (design D19). `é` is 1, an emoji such as `😀` is 2.
#[must_use]
pub fn text_len(text: &str) -> usize {
    text.encode_utf16().count()
}

/// What is known when the TV sent "remote start" for the first time: the session is ready.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ready {
    /// What the TV reports about itself.
    pub device: DeviceInfo,
    /// Features the TV supports, unknown bits included.
    pub supported: Features,
    /// Features in use: the supported ones that were asked for.
    pub active: Features,
    /// Essential features ([`Features::ESSENTIAL`]) the TV does not support. Not empty means
    /// key presses or app links will not work; clearing the storage of the TV's remote service
    /// usually helps.
    pub missing: Features,
    /// The voice codecs the TV takes besides PCM, as the numbers of `RemoteVoiceCodec`
    /// (1 is LC3); see [`codec_name`]. Empty when it lists none.
    pub voice_codecs: Vec<i32>,
}

/// An error the TV reported. It closes the connection after every error except
/// `VOICE_SESSION_REJECTED` (8).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TvError {
    /// The number of `RemoteErrorCode`.
    pub code: i32,
    /// The kind of the client's message the TV names as the cause, `"unknown"` without one.
    pub about: &'static str,
}

impl TvError {
    /// The name of the code, for example `INVALID_ARGUMENT`, or `code <n>` for an unknown one.
    #[must_use]
    pub fn name(&self) -> String {
        RemoteErrorCode::try_from(self.code).map_or_else(
            |_| format!("code {}", self.code),
            |code| code.as_str_name().to_owned(),
        )
    }
}

impl fmt::Display for TvError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} ({}) about {}", self.name(), self.code, self.about)
    }
}

/// The name of a voice codec number of the TV's configuration, for example `LC3`.
#[must_use]
pub fn codec_name(codec: i32) -> String {
    RemoteVoiceCodec::try_from(codec).map_or_else(
        |_| format!("codec {codec}"),
        |codec| codec.as_str_name().to_owned(),
    )
}

/// Something the TV did that is not state: told once, to whoever listens.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// About voice sessions.
    Voice(VoiceEvent),
    /// The TV reported an error.
    TvError(TvError),
    /// A key came from elsewhere after this client typed blind ([`Request::TypeText`]): the text
    /// on the TV may have changed (the TV's "external key event").
    ExternalKey,
}

/// A change the TV reported. Every message is reported, also one that repeats the value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Report {
    /// The session is ready for requests. Comes once, before the [`Report::Power`] of the same
    /// "remote start".
    Ready(Ready),
    /// Whether the TV is on, from "remote start".
    Power(bool),
    /// Package name of the app in the foreground, from the input-method message; empty when the
    /// message carries no app. Not reported for the TV's placeholder ([`PLACEHOLDER_PACKAGE`]).
    CurrentApp(String),
    /// Volume and the output device, from the TV's "set volume level" (`RemoteVolumeState`).
    Volume(Volume),
    /// A text field got the focus (with its text, when the TV sent it), or no field has it
    /// (`None`), from "start input"; after the [`Report::CurrentApp`] of the same message. A
    /// field has the focus when the TV names an editor id and an input type, both not 0.
    TextField(Option<TextField>),
    /// The TV's keyboard was shown (`true`) or hidden, from "visibility".
    Keyboard(bool),
    /// The text of the focused field changed, from "text changed": its new id, text and
    /// selection, and whether this client's edit made it ([`FieldText::predicted`]).
    Text(FieldText),
    /// The selection of the focused field changed, in UTF-16 positions.
    Selection {
        /// Start of the selection.
        start: i32,
        /// End of the selection; the cursor when it equals the start.
        end: i32,
    },
    /// Something the TV did that is not state.
    Event(Event),
}

/// Number of a request, chosen by the layer, to match the [`Output::Result`] to it.
pub type RequestId = u64;

/// An app link with the other fields of the TV's "app link launch request" (design D21). What is
/// not asked for (`None`, `false`) is left out of the message, not sent as empty or false.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AppLaunch {
    /// The link, or a package identifier, sent as [`app_link`] makes it (design D9).
    pub link: String,
    /// The app to open the link in (`package_name`). The TV ignores it when that app is not
    /// installed, unless [`AppLaunch::redirect_to_play_store`] is set.
    pub package: Option<String>,
    /// When [`AppLaunch::package`] is not installed, the TV opens its Play Store page instead
    /// (`redirect_to_play_store`); without it nothing happens then. Means nothing without a
    /// package.
    pub redirect_to_play_store: bool,
    /// Passed to the app as `android.intent.extra.START_PLAYBACK` (`start_playback`): the app
    /// may start playing what the link names.
    pub start_playback: bool,
}

impl AppLaunch {
    /// A launch of `link` (a link or a package identifier) without the other fields: what
    /// [`Request::LaunchApp`] sends.
    #[must_use]
    pub fn new(link: impl Into<String>) -> Self {
        Self {
            link: link.into(),
            ..Self::default()
        }
    }

    /// The message: the link as [`app_link`] makes it, and only the fields asked for.
    fn message(&self) -> RemoteAppLinkLaunchRequest {
        RemoteAppLinkLaunchRequest {
            app_link: Some(app_link(&self.link)),
            package_name: self.package.clone(),
            redirect_to_play_store: self.redirect_to_play_store.then_some(true),
            start_playback: self.start_playback.then_some(true),
        }
    }
}

/// A request of the caller.
#[derive(Clone, PartialEq, Eq)]
pub enum Request {
    /// A key press with its direction.
    Key {
        /// The key.
        key: KeyCode,
        /// Short press, or the start or end of a long press.
        direction: Direction,
    },
    /// Opens an app by a link, or by a package identifier (design D9, see [`app_link`]).
    LaunchApp(String),
    /// Opens an app by a link with the request's other fields (design D21): the app to open it
    /// in, the Play Store page when that app is missing, and the start of playback.
    LaunchAppWith(AppLaunch),
    /// Starts a voice session. With a key it is answered with the session identifier once the
    /// TV asked for the session, or with [`Error::RequestTimedOut`] when it did not in time;
    /// push-to-talk is answered with its negative identifier at once.
    StartVoice(VoiceStart),
    /// Audio for the open voice session: 16-bit PCM, mono, at the rate of its configuration.
    VoiceAudio {
        /// The identifier returned by the start.
        session: i32,
        /// The samples, of any length; they are cut (and in the legacy mode filled) as the TV
        /// needs. Raw audio that does not fill a chunk waits for more, or for the end.
        audio: Bytes,
    },
    /// Ends the voice session. Ending one that is not open does nothing.
    EndVoice {
        /// The identifier returned by the start.
        session: i32,
    },
    /// Sets the volume level, the mute state or both, in the TV's units (its
    /// [`Volume::min`] to [`Volume::max`]); what is `None` stays. Sent for the output device of the
    /// last [`Volume`] the TV reported, so it needs one, and the volume feature granted. The level
    /// is not checked against the range: the TV decides.
    SetVolume {
        /// The level.
        level: Option<u32>,
        /// Whether muted.
        muted: Option<bool>,
    },
    /// One step of the volume, or mute toggled, for the output device of the last [`Volume`] the
    /// TV reported; needs one, and the volume feature granted.
    AdjustVolume(VolumeAdjustment),
    /// Replaces the whole text of the focused field (design D19): a "batch edit" for its editor
    /// and the latest text id, with one "replace text" from 0 to the length of the current text.
    /// Needs the input-method feature granted, a focused field and its text.
    SetText(String),
    /// Runs the action of the focused field's enter key ([`TextField::action`]): a "batch edit"
    /// with an "editor action"; for a field without an action, a short press of `KEYCODE_ENTER`.
    /// Needs the input-method feature granted and a focused field.
    EditorAction,
    /// Types text blind, for no known field (design D19): a "batch edit" for the editor 0 with
    /// one "replace text" that carries only the text, which the TV types as key events. For the
    /// TV's keyboard when no field is reported. Needs the input-method feature granted.
    TypeText(String),
    /// A key press through the input method instead of the input device ("input-method key"),
    /// for example `KEYCODE_DEL` after [`Request::TypeText`]. Needs the input-method feature
    /// granted.
    ImeKey(KeyCode),
    /// Asks the TV to show (`true`) or hide its keyboard. Needs the input-method feature granted.
    ShowKeyboard(bool),
}

/// Never prints audio (design D11).
impl fmt::Debug for Request {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Key { key, direction } => f
                .debug_struct("Key")
                .field("key", key)
                .field("direction", direction)
                .finish(),
            Self::LaunchApp(link) => f.debug_tuple("LaunchApp").field(link).finish(),
            Self::LaunchAppWith(launch) => f.debug_tuple("LaunchAppWith").field(launch).finish(),
            Self::StartVoice(start) => f.debug_tuple("StartVoice").field(start).finish(),
            Self::VoiceAudio { session, audio } => f
                .debug_struct("VoiceAudio")
                .field("session", session)
                .field("bytes", &audio.len())
                .finish(),
            Self::EndVoice { session } => f
                .debug_struct("EndVoice")
                .field("session", session)
                .finish(),
            Self::SetVolume { level, muted } => f
                .debug_struct("SetVolume")
                .field("level", level)
                .field("muted", muted)
                .finish(),
            Self::AdjustVolume(adjustment) => {
                f.debug_tuple("AdjustVolume").field(adjustment).finish()
            }
            // The text may be a password (design D11).
            Self::SetText(text) => f
                .debug_struct("SetText")
                .field("len", &text_len(text))
                .finish(),
            Self::EditorAction => f.write_str("EditorAction"),
            Self::TypeText(text) => f
                .debug_struct("TypeText")
                .field("len", &text_len(text))
                .finish(),
            Self::ImeKey(key) => f.debug_tuple("ImeKey").field(key).finish(),
            Self::ShowKeyboard(show) => f.debug_tuple("ShowKeyboard").field(show).finish(),
        }
    }
}

/// The answer to a request that succeeded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reply {
    /// The messages of the request were handed to the layer. The protocol has no
    /// acknowledgement: the TV may still ignore them.
    Sent,
    /// The TV began a voice session with this identifier.
    VoiceStarted(i32),
}

/// What happened, as the layer tells the machine.
pub enum Input {
    /// The body of one message from the TV, without its length prefix.
    Frame(Bytes),
    /// A request of the caller.
    Request(RequestId, Request),
    /// The [`SessionMachine::deadline`] has passed, or the layer just wants the timers checked.
    Tick,
    /// The connection ended, with the error the layer saw (see the module documentation).
    ConnectionEnded(Error),
}

/// Never prints a message's content (design D11).
impl fmt::Debug for Input {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Frame(frame) => write!(f, "Frame({} bytes)", frame.len()),
            Self::Request(id, request) => {
                f.debug_tuple("Request").field(id).field(request).finish()
            }
            Self::Tick => f.write_str("Tick"),
            Self::ConnectionEnded(error) => f.debug_tuple("ConnectionEnded").field(error).finish(),
        }
    }
}

/// What the layer has to do, in the order returned.
pub enum Output {
    /// Writes a message to the TV.
    Send {
        /// The kind of message, for the log, for example `"voice_payload"`. Log this and the
        /// length, never the frame (design D11).
        kind: &'static str,
        /// The encoded message with its length prefix, ready to be written.
        frame: Bytes,
    },
    /// A change of the TV's state, or that the session is ready.
    Report(Report),
    /// The answer to a request.
    Result(RequestId, Result<Reply, Error>),
    /// Closes the connection; the session has ended for this reason. Nothing follows it.
    Close(Error),
}

/// Never prints a message's content (design D11).
impl fmt::Debug for Output {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Send { kind, frame } => write!(f, "Send({kind}, {} bytes)", frame.len()),
            Self::Report(report) => f.debug_tuple("Report").field(report).finish(),
            Self::Result(id, result) => f.debug_tuple("Result").field(id).field(result).finish(),
            Self::Close(reason) => f.debug_tuple("Close").field(reason).finish(),
        }
    }
}

/// Where the session is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    /// Waiting for "remote start".
    Connecting,
    /// "Remote start" came; requests are served.
    Ready,
    /// The session ended; `was_ready` tells whether it had been ready.
    Ended { was_ready: bool },
}

/// What the TV's configuration told.
#[derive(Debug, Clone)]
struct Configured {
    device: DeviceInfo,
    supported: Features,
    active: Features,
    voice_codecs: Vec<i32>,
}

/// The state machine of one session with the remote service.
///
/// # How the layer drives it
///
/// - Create a [`SessionMachine`] with the [`Options`] and the time **before** opening the TCP
///   connection: its connect deadline ([`Options::timeout`], 10 s by default) covers TCP, TLS and
///   the negotiation up to "remote start". [`SessionMachine::deadline`] already returns it, so the
///   layer can use one sleep for the whole connect.
/// - Hand every input to [`SessionMachine::handle`] with the current time: each received frame
///   (the body of one message, without its length prefix), each request of the caller with a
///   request number, a [`Input::Tick`] when the deadline has passed, and
///   [`Input::ConnectionEnded`] with the error the layer saw.
/// - Execute the returned [`Output`]s in order: write [`Output::Send`] frames, store
///   [`Output::Report`]s, deliver [`Output::Result`]s, and on [`Output::Close`] close the
///   connection and keep the reason. A result follows the messages it depends on, so it is
///   delivered after they were handed to the connection.
///
/// # Activity
///
/// The idle limit ([`IDLE_TIMEOUT`], 16 s) counts from the last frame received **or sent**. A
/// message counts as sent when the machine emits it as [`Output::Send`], at the `now` of that
/// call, as the parent counts a message when it hands it to its transport. The layer does not
/// report writes; a write that the TV does not take is the layer's own limit (design D10), which
/// ends the connection with [`Error::WriteStalled`].
///
/// # End reasons
///
/// The layer converts what it sees into an [`Error`] (`Error::from_io` for an I/O error of the
/// TLS stream, `Error::from_tls` for a TLS error), which already tells an error alert
/// ([`Error::Unauthorized`]) from a clean close. The machine decides by the phase
/// (design D7, D8):
///
/// - Before "remote start" the error is kept as it is, so an error alert stays
///   [`ErrorKind::IdentityRejected`](crate::ErrorKind) and a clean close or any other failure is
///   [`ErrorKind::Unreachable`](crate::ErrorKind). A raw [`Error::Tls`] is classified here too.
/// - After "remote start" every end is wrapped as [`Error::Lost`], an alert included.
/// - The machine's own ends: no "remote start" in time is [`Error::Timeout`], silence after
///   "remote start" is [`Error::Idle`], both without a wrapper.
#[derive(Debug)]
pub struct SessionMachine {
    requested: Features,
    timeout: Duration,
    connect_deadline: Instant,
    configured: Option<Configured>,
    /// The settle time of the options.
    settle: Duration,
    /// When the session becomes ready: the settle time after the first "remote start".
    settle_until: Option<Instant>,
    phase: Phase,
    last_activity: Instant,
    voice: Voice,
    /// The identifier of the next push-to-talk session: -1, -2, …
    next_push_to_talk: i32,
    /// The last volume the TV reported; volume requests name its output device.
    volume: Option<Volume>,
    /// The focused text field with the text this client knows: the TV's, or its own edit since
    /// (design D19). Text requests name its editor and text id.
    text_field: Option<TextField>,
}

impl SessionMachine {
    /// A machine for a connection that is about to be opened at `now`.
    #[must_use]
    pub fn new(options: Options, now: Instant) -> Self {
        Self {
            requested: options.features(),
            timeout: options.timeout,
            connect_deadline: now + options.timeout,
            settle: options.settle,
            settle_until: None,
            configured: None,
            phase: Phase::Connecting,
            last_activity: now,
            voice: Voice::default(),
            next_push_to_talk: -1,
            volume: None,
            text_field: None,
        }
    }

    /// Handles one input at `now` and returns what to do, in order.
    ///
    /// Timers are checked first, with every input: a deadline that has passed acts before the
    /// input. After [`Output::Close`] every request is answered with an error and everything
    /// else is ignored.
    pub fn handle(&mut self, input: Input, now: Instant) -> Vec<Output> {
        let mut out = Vec::new();
        if !self.has_ended() {
            self.expire(now, &mut out);
        }
        if self.has_ended() {
            if let Input::Request(id, _) = input {
                out.push(Output::Result(id, Err(self.ended_error())));
            }
            return out;
        }
        match input {
            Input::Frame(frame) => self.on_frame(&frame, now, &mut out),
            Input::Request(id, request) => self.on_request(id, request, now, &mut out),
            Input::Tick => {}
            Input::ConnectionEnded(error) => {
                let reason = self.end_reason(error);
                self.end(reason, &mut out);
            }
        }
        out
    }

    /// When the machine wants the next [`Input::Tick`]: the earliest of the connect deadline
    /// (before "remote start"), the idle limit and the deadline of a voice start. `None` once
    /// the session has ended.
    #[must_use]
    pub fn deadline(&self) -> Option<Instant> {
        let mut deadline = self.last_activity + IDLE_TIMEOUT;
        match self.phase {
            Phase::Ended { .. } => return None,
            Phase::Connecting => {
                deadline = deadline.min(self.connect_deadline);
                if let Some(settle) = self.settle_until {
                    deadline = deadline.min(settle);
                }
            }
            Phase::Ready => {}
        }
        if let Some(voice) = self.voice.deadline() {
            deadline = deadline.min(voice);
        }
        Some(deadline)
    }

    /// Whether the TV sent "remote start" and the session has not ended.
    #[must_use]
    pub fn is_ready(&self) -> bool {
        self.phase == Phase::Ready
    }

    /// Whether the session has ended ([`Output::Close`] was returned).
    #[must_use]
    pub fn has_ended(&self) -> bool {
        matches!(self.phase, Phase::Ended { .. })
    }

    /// The features in use; empty until the TV sent its configuration.
    #[must_use]
    pub fn active(&self) -> Features {
        self.configured
            .as_ref()
            .map_or(Features::empty(), |c| c.active)
    }

    /// The open voice session, if there is one.
    #[must_use]
    pub fn voice_session(&self) -> Option<i32> {
        self.voice.open()
    }

    /// The last volume the TV reported, if it reported one.
    #[must_use]
    pub fn volume(&self) -> Option<&Volume> {
        self.volume.as_ref()
    }

    /// The focused text field, if one has the focus, with the text this client knows: the
    /// TV's, or the text of its own edit sent since (design D19).
    #[must_use]
    pub fn text_field(&self) -> Option<&TextField> {
        self.text_field.as_ref()
    }

    fn expire(&mut self, now: Instant, out: &mut Vec<Output>) {
        if let Some((request, timeout)) = self.voice.expire(now) {
            debug!(?timeout, "the TV did not begin voice in time");
            out.push(Output::Result(
                request,
                Err(Error::RequestTimedOut(
                    timeout,
                    "waiting for the TV to begin voice",
                )),
            ));
        }
        if self.phase == Phase::Connecting
            && let Some(settle) = self.settle_until
            && now >= settle
        {
            self.become_ready(out);
        }
        if self.phase == Phase::Connecting && now >= self.connect_deadline {
            self.end(
                Error::Timeout(self.timeout, "waiting for the TV to become ready"),
                out,
            );
        } else if now >= self.last_activity + IDLE_TIMEOUT {
            let reason = if self.phase == Phase::Ready {
                Error::Idle(IDLE_TIMEOUT)
            } else {
                // Only with a connect limit above the idle limit: still a failed connect.
                Error::Timeout(IDLE_TIMEOUT, "waiting for a message from the TV")
            };
            self.end(reason, out);
        }
    }

    /// The reason of an end the layer reported, by the phase (design D7, D8).
    fn end_reason(&self, error: Error) -> Error {
        if self.phase == Phase::Ready {
            match error {
                lost @ Error::Lost(_) => lost,
                other => Error::Lost(Box::new(other)),
            }
        } else {
            match error {
                Error::Tls(tls) => Error::from_tls(tls),
                other => other,
            }
        }
    }

    /// Ends the session: a waiting voice start fails, the voice session ends, and the layer is
    /// told to close.
    fn end(&mut self, reason: Error, out: &mut Vec<Output>) {
        let was_ready = self.phase == Phase::Ready;
        self.phase = Phase::Ended { was_ready };
        if let Some(request) = self.voice.connection_ended() {
            out.push(Output::Result(request, Err(self.ended_error())));
        }
        debug!(kind = ?reason.kind(), "session ended");
        out.push(Output::Close(reason));
    }

    /// The error of a request that cannot be served because the session ended. The reason
    /// itself went with [`Output::Close`].
    fn ended_error(&self) -> Error {
        match self.phase {
            Phase::Ended { was_ready: true } | Phase::Ready => {
                Error::Lost(Box::new(Error::ConnectionClosed))
            }
            Phase::Ended { was_ready: false } | Phase::Connecting => Error::ConnectionClosed,
        }
    }

    fn send(&mut self, kind: &'static str, msg: ToTv, now: Instant, out: &mut Vec<Output>) {
        self.last_activity = now;
        out.push(Output::Send {
            kind,
            frame: encode(&ClientMessage {
                message_type: Some(msg),
            }),
        });
    }

    fn on_frame(&mut self, frame: &[u8], now: Instant, out: &mut Vec<Output>) {
        self.last_activity = now;
        let msg = match ServerMessage::decode(frame) {
            Ok(ServerMessage {
                message_type: Some(msg),
            }) => msg,
            Ok(ServerMessage { message_type: None }) => {
                debug!("message not handled");
                return;
            }
            Err(_) => {
                debug!(
                    bytes = frame.len(),
                    "a message from the TV cannot be decoded; ignored"
                );
                return;
            }
        };
        match msg {
            FromTv::RemoteConfigure(configure) => {
                let device = configure.device_info.unwrap_or_default();
                let supported = Features(configure.features.unwrap_or_default());
                let active = self.requested & supported;
                if !supported.contains(Features::ESSENTIAL) {
                    warn!(
                        ?supported,
                        "the TV does not support key presses or app links; clearing the storage \
                         of its Android TV Remote Service usually helps"
                    );
                }
                debug!(?supported, ?active, "configured");
                self.configured = Some(Configured {
                    device: DeviceInfo {
                        manufacturer: device.vendor.unwrap_or_default(),
                        model: device.model.unwrap_or_default(),
                        software_version: device.app_version.unwrap_or_default(),
                        os_version: android_version(device.os, device.os_version),
                    },
                    supported,
                    active,
                    voice_codecs: configure.supported_voice_codecs,
                });
                let reply = ToTv::RemoteConfigure(RemoteConfigure {
                    features: Some(active.bits()),
                    device_info: Some(RemoteDeviceInfo {
                        os: Some(Os::Android.into()),
                        os_version: Some("1".to_owned()),
                        package_name: Some(CLIENT_PACKAGE.to_owned()),
                        app_version: Some(CLIENT_VERSION.to_owned()),
                        ..Default::default()
                    }),
                });
                self.send("configure", reply, now, out);
            }
            FromTv::RemoteSetActive(_) => {
                let active = self
                    .configured
                    .as_ref()
                    .map_or(self.requested, |c| c.active);
                let reply = ToTv::RemoteSetActive(RemoteSetActive {
                    active_features: Some(active.bits()),
                });
                self.send("set_active", reply, now, out);
            }
            FromTv::RemoteImeStartInput(input) => {
                let info = input.editor_info.unwrap_or_default();
                // Without an input field in focus, only the package is set.
                let app = info.package_name.clone().unwrap_or_default();
                if app == PLACEHOLDER_PACKAGE {
                    debug!("the TV's placeholder package; not an app");
                } else {
                    out.push(Output::Report(Report::CurrentApp(app)));
                }
                let field = text_field(info, input.extracted_text);
                self.text_field.clone_from(&field);
                out.push(Output::Report(Report::TextField(field)));
            }
            FromTv::RemoteImeVisibility(visibility) => {
                out.push(Output::Report(Report::Keyboard(visibility.show())));
            }
            FromTv::RemoteImeTextChanged(changed) => {
                let predicted = changed.is_predicted();
                let Some(text) = changed.extracted_text else {
                    debug!("a text change without the text; ignored");
                    return;
                };
                let text = field_text(text, predicted);
                if let Some(field) = &mut self.text_field {
                    field.text = Some(known_text(field.text.take(), &text));
                }
                out.push(Output::Report(Report::Text(text)));
            }
            FromTv::RemoteImeSelectionChanged(selection) => {
                let (start, end) = (selection.start(), selection.end());
                if let Some(text) = self.text_field.as_mut().and_then(|f| f.text.as_mut()) {
                    text.selection_start = start;
                    text.selection_end = end;
                }
                out.push(Output::Report(Report::Selection { start, end }));
            }
            FromTv::RemoteImeExternalKeyEvent(_) => {
                out.push(Output::Report(Report::Event(Event::ExternalKey)));
            }
            FromTv::RemoteImeCompletions(completions) => {
                // Not reported (design D19): nothing uses them, and they repeat what was typed.
                debug!(
                    completions = completions.completions.len(),
                    "completions of the input method; not used"
                );
            }
            FromTv::RemoteSetVolumeLevel(state) => {
                let volume = volume(state);
                self.volume = Some(volume.clone());
                out.push(Output::Report(Report::Volume(volume)));
            }
            FromTv::RemoteStart(start) => self.on_remote_start(start.started(), now, out),
            FromTv::RemotePingRequest(ping) => {
                let reply = ToTv::RemotePingResponse(RemotePingResponse { id: ping.id });
                self.send("ping_response", reply, now, out);
            }
            FromTv::RemoteError(error) => {
                let about = error
                    .message
                    .as_ref()
                    .and_then(|cause| cause.message_type.as_ref())
                    .map_or("unknown", kind);
                self.on_tv_error(
                    TvError {
                        code: error.code.unwrap_or_default(),
                        about,
                    },
                    out,
                );
            }
            FromTv::RemoteVoiceBegin(request) => {
                self.on_voice_request(request.session_id(), request.package_name, now, out);
            }
            FromTv::RemoteVoiceEnd(end) => self.on_voice_ended_by_tv(end.session_id(), out),
            other => debug!(kind = server_kind(&other), "message not handled"),
        }
    }

    /// "Remote start": the power state, and the start of the settle time after which the
    /// session becomes ready ([`Options::settle`]).
    fn on_remote_start(&mut self, started: bool, now: Instant, out: &mut Vec<Output>) {
        if self.phase == Phase::Connecting && self.settle_until.is_none() {
            if self.configured.is_none() {
                self.end(
                    Error::Protocol("the TV became ready without sending its configuration".into()),
                    out,
                );
                return;
            }
            self.settle_until = Some(now + self.settle);
        }
        out.push(Output::Report(Report::Power(started)));
        // Without a settle time the session is ready at once.
        if self.phase == Phase::Connecting && self.settle_until.is_some_and(|settle| now >= settle)
        {
            self.become_ready(out);
        }
    }

    /// The settle time after "remote start" has passed: requests are served from now on.
    fn become_ready(&mut self, out: &mut Vec<Output>) {
        let Some(configured) = self.configured.clone() else {
            return;
        };
        self.phase = Phase::Ready;
        debug!("session ready");
        out.push(Output::Report(Report::Ready(Ready {
            device: configured.device,
            supported: configured.supported,
            active: configured.active,
            missing: Features::ESSENTIAL & !configured.supported,
            voice_codecs: configured.voice_codecs,
        })));
    }

    /// The TV asked for voice session `session`: begun when a start waits for it, declined when
    /// nobody asked, otherwise left unanswered.
    fn on_voice_request(
        &mut self,
        session: i32,
        apps: Vec<String>,
        now: Instant,
        out: &mut Vec<Output>,
    ) {
        let event = match self.voice.on_request(session) {
            Answer::Accept(request, config) => {
                let reply = ToTv::RemoteVoiceBegin(config.begin(session));
                self.send("voice_begin", reply, now, out);
                out.push(Output::Result(request, Ok(Reply::VoiceStarted(session))));
                VoiceEvent::Began { session, apps }
            }
            Answer::Decline => {
                debug!(session, "a voice session nobody started; declined");
                self.send_voice_end(session, now, out);
                VoiceEvent::Declined { session, apps }
            }
            Answer::Ignore => {
                debug!(
                    session,
                    "a voice session request while one is open; ignored"
                );
                VoiceEvent::Ignored { session, apps }
            }
        };
        out.push(Output::Report(Report::Event(Event::Voice(event))));
    }

    fn on_voice_ended_by_tv(&mut self, session: i32, out: &mut Vec<Output>) {
        if self.voice.ended_by_tv(session) {
            debug!(session, "the TV ended the voice session");
            out.push(Output::Report(Report::Event(Event::Voice(
                VoiceEvent::EndedByTv { session },
            ))));
        } else {
            debug!(
                session,
                "the TV ended a voice session that is not open; ignored"
            );
        }
    }

    /// An error of the TV. Code 8 ends a push-to-talk session that is open; the TV closes the
    /// connection after any other code, which the layer then reports.
    fn on_tv_error(&mut self, error: TvError, out: &mut Vec<Output>) {
        warn!(code = %error.name(), about = error.about, "the TV reported an error");
        let rejected = if error.code == RemoteErrorCode::VoiceSessionRejected as i32 {
            self.voice.rejected()
        } else {
            None
        };
        let event = match rejected {
            Some(session) => Event::Voice(VoiceEvent::Rejected { session }),
            None => Event::TvError(error),
        };
        out.push(Output::Report(Report::Event(event)));
    }

    fn send_voice_end(&mut self, session: i32, now: Instant, out: &mut Vec<Output>) {
        let msg = ToTv::RemoteVoiceEnd(RemoteVoiceEnd {
            session_id: Some(session),
        });
        self.send("voice_end", msg, now, out);
    }

    fn send_voice_payloads(&mut self, bodies: Vec<Vec<u8>>, now: Instant, out: &mut Vec<Output>) {
        for body in bodies {
            self.send("voice_payload", ToTv::RemoteVoicePayload(body), now, out);
        }
    }

    /// Starts a voice session as `start` says. Returns the result, or `None` when the TV's
    /// request answers it later.
    fn start_voice(
        &mut self,
        id: RequestId,
        start: VoiceStart,
        now: Instant,
        out: &mut Vec<Output>,
    ) -> Option<Result<Reply, Error>> {
        let granted = self.active().contains(Features::VOICE);
        match start.trigger {
            VoiceTrigger::Key(key) => {
                if let Err(error) = self
                    .voice
                    .start(granted, id, now, start.timeout, start.config)
                {
                    return Some(Err(error));
                }
                // Answered by the TV's request, or by the deadline.
                self.send_key(key, Direction::Short, now, out);
                None
            }
            VoiceTrigger::PushToTalk => {
                if granted && !self.active().contains(Features::PTT_ASSISTANT) {
                    return Some(Err(Error::PushToTalkNotGranted));
                }
                let session = self.next_push_to_talk;
                if let Err(error) = self
                    .voice
                    .start_push_to_talk(granted, session, start.config)
                {
                    return Some(Err(error));
                }
                self.next_push_to_talk = session.checked_sub(1).unwrap_or(-1);
                let begin = ToTv::RemoteVoiceBegin(start.config.begin(session));
                self.send("voice_begin", begin, now, out);
                Some(Ok(Reply::VoiceStarted(session)))
            }
        }
    }

    fn on_request(&mut self, id: RequestId, request: Request, now: Instant, out: &mut Vec<Output>) {
        let result = match request {
            Request::Key { key, direction } => {
                self.send_key(key, direction, now, out);
                Ok(Reply::Sent)
            }
            Request::LaunchApp(link) => {
                let msg = ToTv::RemoteAppLinkLaunchRequest(RemoteAppLinkLaunchRequest {
                    app_link: Some(app_link(&link)),
                    ..Default::default()
                });
                self.send("app_link_launch_request", msg, now, out);
                Ok(Reply::Sent)
            }
            Request::LaunchAppWith(launch) => {
                let msg = ToTv::RemoteAppLinkLaunchRequest(launch.message());
                self.send("app_link_launch_request", msg, now, out);
                Ok(Reply::Sent)
            }
            Request::StartVoice(start) => match self.start_voice(id, start, now, out) {
                Some(result) => result,
                None => return,
            },
            Request::VoiceAudio { session, audio } => {
                self.voice.audio(session, &audio).map(|bodies| {
                    self.send_voice_payloads(bodies, now, out);
                    Reply::Sent
                })
            }
            Request::EndVoice { session } => {
                if let Some(rest) = self.voice.end(session) {
                    self.send_voice_payloads(rest, now, out);
                    self.send_voice_end(session, now, out);
                }
                Ok(Reply::Sent)
            }
            Request::SetVolume { level, muted } => self.set_volume(level, muted, now, out),
            Request::AdjustVolume(adjustment) => self.volume_device().map(|device_id| {
                let msg = ToTv::RemoteAdjustVolumeLevel(RemoteAdjustVolumeLevel {
                    device_id,
                    adjustment: Some(Adjustment::from(adjustment).into()),
                });
                self.send("adjust_volume_level", msg, now, out);
                Reply::Sent
            }),
            Request::SetText(text) => self.set_text(text, now, out),
            Request::EditorAction => self.focused().map(|field| {
                if let Some(action) = field.action() {
                    let edit = Edit::EditorAction(RemoteImeEditorAction {
                        action: Some(action),
                    });
                    let text_id = field.text.as_ref().map(|text| text.id);
                    let msg = batch_edit(Some(field.editor_id), text_id, edit);
                    self.send("ime_batch_edit", msg, now, out);
                } else {
                    self.send_key(
                        KeyCode::from(RemoteKeyCode::KeycodeEnter),
                        Direction::Short,
                        now,
                        out,
                    );
                }
                Reply::Sent
            }),
            Request::TypeText(text) => self.ime_granted().map(|()| {
                // Without a field the TV takes no ids, and deletes `end - start` characters
                // before it types the text: none here.
                let edit = Edit::ReplaceText(RemoteImeReplaceText {
                    start: None,
                    end: None,
                    text: Some(text),
                });
                self.send("ime_batch_edit", batch_edit(None, None, edit), now, out);
                Reply::Sent
            }),
            Request::ImeKey(key) => self.ime_granted().map(|()| {
                let msg = ToTv::RemoteImeKeyInject(RemoteImeKeyInject {
                    key_code: Some(key.value()),
                });
                self.send("ime_key_inject", msg, now, out);
                Reply::Sent
            }),
            Request::ShowKeyboard(show) => self.ime_granted().map(|()| {
                let msg = ToTv::RemoteImeShowRequest(RemoteImeShowRequest {
                    show: Some(show),
                    flags: None,
                });
                self.send("ime_show_request", msg, now, out);
                Reply::Sent
            }),
        };
        out.push(Output::Result(id, result));
    }

    /// Whether the input-method feature was granted, as text requests need it.
    fn ime_granted(&self) -> Result<(), Error> {
        if self.active().contains(Features::IME) {
            Ok(())
        } else {
            Err(Error::ImeNotGranted)
        }
    }

    /// The focused text field, which an edit or an input-method key needs.
    fn focused(&self) -> Result<TextField, Error> {
        self.ime_granted()?;
        self.text_field.clone().ok_or(Error::NoTextField)
    }

    /// Replaces the whole text of the focused field with `text` (design D19). From now on the
    /// client knows `text` as the field's text, with the cursor after it.
    fn set_text(
        &mut self,
        text: String,
        now: Instant,
        out: &mut Vec<Output>,
    ) -> Result<Reply, Error> {
        let field = self.focused()?;
        let current = field.text.ok_or(Error::InvalidTextRequest(
            "the TV has not reported the text of the field",
        ))?;
        let end = protocol_len(&current.text)?;
        let cursor = protocol_len(&text)?;
        let edit = Edit::ReplaceText(RemoteImeReplaceText {
            start: Some(0),
            end: Some(end),
            text: Some(text.clone()),
        });
        let msg = batch_edit(Some(field.editor_id), Some(current.id), edit);
        self.send("ime_batch_edit", msg, now, out);
        if let Some(field) = &mut self.text_field {
            field.text = Some(FieldText {
                text,
                selection_start: cursor,
                selection_end: cursor,
                ..current
            });
        }
        Ok(Reply::Sent)
    }

    /// The output device a volume request names: the one of the last volume the TV reported,
    /// unchanged, also when the TV left it out (design D18).
    fn volume_device(&self) -> Result<Option<i32>, Error> {
        if !self.active().contains(Features::VOLUME) {
            return Err(Error::VolumeNotGranted);
        }
        self.volume
            .as_ref()
            .map(|volume| volume.device_id)
            .ok_or(Error::NoVolumeState)
    }

    fn set_volume(
        &mut self,
        level: Option<u32>,
        muted: Option<bool>,
        now: Instant,
        out: &mut Vec<Output>,
    ) -> Result<Reply, Error> {
        if level.is_none() && muted.is_none() {
            return Err(Error::InvalidVolumeRequest(
                "neither a level nor mute is given",
            ));
        }
        let volume_level = level
            .map(|level| {
                i32::try_from(level)
                    .map_err(|_| Error::InvalidVolumeRequest("the level is beyond the protocol"))
            })
            .transpose()?;
        let device_id = self.volume_device()?;
        let msg = ToTv::RemoteSetVolumeLevel(RemoteSetVolumeLevel {
            device_id,
            volume_level,
            volume_muted: muted,
        });
        self.send("set_volume_level", msg, now, out);
        Ok(Reply::Sent)
    }

    fn send_key(
        &mut self,
        key: KeyCode,
        direction: Direction,
        now: Instant,
        out: &mut Vec<Output>,
    ) {
        let msg = ToTv::RemoteKeyInject(RemoteKeyInject {
            key_code: Some(key.value()),
            direction: Some(direction.into()),
        });
        self.send("key_inject", msg, now, out);
    }
}

/// The focused field of "start input" (design D19): the user can type when the TV names an
/// editor id and an input type, both not 0. Without the focus only the package is set; to the TV
/// the editor id 0 means "no known field", for which it types an edit as key events.
fn text_field(info: RemoteEditorInfo, text: Option<RemoteExtractedText>) -> Option<TextField> {
    let editor_id = info.id.filter(|&id| id != 0)?;
    if info.input_type() == 0 {
        return None;
    }
    Some(TextField {
        editor_id,
        input_type: info.input_type(),
        ime_options: info.ime_options(),
        action_id: info.action_id(),
        field_id: info.field_id(),
        action_label: info.action_label.unwrap_or_default(),
        hint: info.hint_text.unwrap_or_default(),
        label: info.label.unwrap_or_default(),
        package: info.package_name.unwrap_or_default(),
        field_name: info.field_name.unwrap_or_default(),
        text: text.map(|text| field_text(text, false)),
    })
}

fn field_text(text: RemoteExtractedText, predicted: bool) -> FieldText {
    FieldText {
        id: text.id(),
        selection_start: text.selection_start(),
        selection_end: text.selection_end(),
        text: text.text.unwrap_or_default(),
        predicted,
    }
}

/// The text the client knows after the TV reported `reported` (design D19). A change the TV
/// marks as this client's own (`is_predicted`) may confirm an earlier edit while a later one is
/// on its way: the client keeps its own text and selection and takes the new id. Any other
/// change is the TV's text.
fn known_text(known: Option<FieldText>, reported: &FieldText) -> FieldText {
    match known {
        Some(known) if reported.predicted => FieldText {
            id: reported.id,
            ..known
        },
        _ => reported.clone(),
    }
}

/// A position or length in the protocol's units (UTF-16 code units) as the protocol's number.
fn protocol_len(text: &str) -> Result<i32, Error> {
    i32::try_from(text_len(text))
        .map_err(|_| Error::InvalidTextRequest("the text is beyond the protocol"))
}

/// A "batch edit" with one edit, for the editor `editor_id` and the text `text_id`; without an
/// editor, for no known field.
fn batch_edit(editor_id: Option<i32>, text_id: Option<i32>, edit: Edit) -> ToTv {
    ToTv::RemoteImeBatchEdit(RemoteImeBatchEdit {
        editor_info_id: editor_id,
        extracted_text_id: text_id,
        edits: vec![RemoteImeEdit { edit: Some(edit) }],
    })
}

/// The volume of the TV's report: what it left out stays `None`. A negative level counts as not
/// sent.
fn volume(state: RemoteVolumeState) -> Volume {
    let level = |value: Option<i32>| value.and_then(|value| u32::try_from(value).ok());
    Volume {
        level: level(state.volume_level),
        max: level(state.volume_max),
        muted: state.volume_muted,
        min: level(state.volume_min),
        control: state
            .volume_control
            .map_or(VolumeControl::None, VolumeControl::from),
        device_id: state.device_id,
        device_type: state.device_type(),
        device_name: state.device_name.unwrap_or_default(),
    }
}

/// The link sent for `app` (design D9): a link with a URI scheme unchanged, anything else as
/// `market://launch?id=<app>`.
#[must_use]
pub fn app_link(app: &str) -> String {
    if has_scheme(app) {
        app.to_owned()
    } else {
        format!("{MARKET_LINK}{app}")
    }
}

/// Whether `text` starts with a URI scheme as Python's `urlparse` reads it: a letter, then
/// letters, digits, `+`, `-` or `.`, then a colon.
fn has_scheme(text: &str) -> bool {
    let Some((scheme, _)) = text.split_once(':') else {
        return false;
    };
    let mut chars = scheme.chars();
    chars.next().is_some_and(|c| c.is_ascii_alphabetic())
        && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
}

/// The kind of a client's message, for the log: the name of its field.
fn kind(msg: &ToTv) -> &'static str {
    match msg {
        ToTv::RemoteConfigure(_) => "configure",
        ToTv::RemoteSetActive(_) => "set_active",
        ToTv::RemotePingRequest(_) => "ping_request",
        ToTv::RemotePingResponse(_) => "ping_response",
        ToTv::RemoteKeyInject(_) => "key_inject",
        ToTv::RemoteMotionInject(_) => "motion_inject",
        ToTv::RemoteImeKeyInject(_) => "ime_key_inject",
        ToTv::RemoteImeBatchEdit(_) => "ime_batch_edit",
        ToTv::RemoteImeShowRequest(_) => "ime_show_request",
        ToTv::RemoteVoiceBegin(_) => "voice_begin",
        ToTv::RemoteVoicePayload(_) => "voice_payload",
        ToTv::RemoteVoiceEnd(_) => "voice_end",
        ToTv::RemoteSetVolumeLevel(_) => "set_volume_level",
        ToTv::RemoteAdjustVolumeLevel(_) => "adjust_volume_level",
        ToTv::RemoteSetPreferredAudioDevice(_) => "set_preferred_audio_device",
        ToTv::RemoteResetPreferredAudioDevice(_) => "reset_preferred_audio_device",
        ToTv::RemoteFmrTrigger(_) => "fmr_trigger",
        ToTv::RemoteAppLinkLaunchRequest(_) => "app_link_launch_request",
    }
}

/// The kind of a message of the TV, for the log: the name of its field.
fn server_kind(msg: &FromTv) -> &'static str {
    match msg {
        FromTv::RemoteConfigure(_) => "configure",
        FromTv::RemoteSetActive(_) => "set_active",
        FromTv::RemoteError(_) => "error",
        FromTv::RemotePingRequest(_) => "ping_request",
        FromTv::RemotePingResponse(_) => "ping_response",
        FromTv::RemoteImeStartInput(_) => "ime_start_input",
        FromTv::RemoteImeVisibility(_) => "ime_visibility",
        FromTv::RemoteImeTextChanged(_) => "ime_text_changed",
        FromTv::RemoteImeSelectionChanged(_) => "ime_selection_changed",
        FromTv::RemoteImeExternalKeyEvent(_) => "ime_external_key_event",
        FromTv::RemoteImeCompletions(_) => "ime_completions",
        FromTv::RemoteVoiceBegin(_) => "voice_begin",
        FromTv::RemoteVoiceEnd(_) => "voice_end",
        FromTv::RemoteStart(_) => "start",
        FromTv::RemoteSetVolumeLevel(_) => "set_volume_level",
        FromTv::RemoteAudioDevices(_) => "audio_devices",
        FromTv::RemoteFmrStatus(_) => "fmr_status",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ErrorKind;
    use crate::core::voice::LegacyVoicePayload;
    use crate::core::voice::{self, RawConfig, VoiceConfig};
    use crate::proto::remote::{
        RemoteAudioDevices, RemoteCompletionInfo, RemoteConfigureDone, RemoteEmpty, RemoteError,
        RemoteImeCompletions, RemoteImeSelection, RemoteImeStartInput, RemoteImeTextChanged,
        RemoteKeyCode, RemotePingRequest, RemoteServerConfigure, RemoteStart, RemoteVoiceBegin,
        RemoteVoiceSessionRequest, RemoteVolumeState,
    };
    use rustls::AlertDescription;

    /// Every feature the parent's tests advertise.
    const ALL: Features = Features(
        Features::PING.0
            | Features::KEY.0
            | Features::IME.0
            | Features::VOICE.0
            | Features::POWER.0
            | Features::VOLUME.0
            | Features::APP_LINK.0,
    );

    fn t0() -> Instant {
        // Tests may read the clock; the machine itself never does.
        Instant::now()
    }

    fn secs(s: u64) -> Duration {
        Duration::from_secs(s)
    }

    fn options(ime: bool, voice: bool) -> Options {
        Options {
            ime,
            voice,
            ..Options::default()
        }
    }

    /// A start with the search key, the default configuration and `timeout`.
    fn start(timeout: Duration) -> Request {
        Request::StartVoice(VoiceStart {
            timeout,
            ..VoiceStart::default()
        })
    }

    /// A start with the search key in the legacy mode.
    fn start_legacy(timeout: Duration) -> Request {
        Request::StartVoice(VoiceStart {
            timeout,
            config: VoiceConfig::Legacy,
            ..VoiceStart::default()
        })
    }

    /// A push-to-talk start with `config`.
    fn push_to_talk(config: VoiceConfig) -> Request {
        Request::StartVoice(VoiceStart {
            trigger: VoiceTrigger::PushToTalk,
            config,
            ..VoiceStart::default()
        })
    }

    /// The client's message as the one field that is set, named after it, for the assertions.
    macro_rules! client_fields {
        ($($name:ident: $variant:ident($ty:ty)),* $(,)?) => {
            trait ClientFields {
                $(fn $name(&self) -> Option<$ty>;)*
            }
            impl ClientFields for ClientMessage {
                $(fn $name(&self) -> Option<$ty> {
                    match &self.message_type {
                        Some(ToTv::$variant(m)) => Some(m.clone()),
                        _ => None,
                    }
                })*
            }
        };
    }

    client_fields! {
        remote_configure: RemoteConfigure(RemoteConfigure),
        remote_set_active: RemoteSetActive(RemoteSetActive),
        remote_ping_response: RemotePingResponse(RemotePingResponse),
        remote_key_inject: RemoteKeyInject(RemoteKeyInject),
        remote_voice_begin: RemoteVoiceBegin(RemoteVoiceBegin),
        remote_voice_payload: RemoteVoicePayload(Vec<u8>),
        remote_voice_end: RemoteVoiceEnd(RemoteVoiceEnd),
        remote_app_link_launch_request: RemoteAppLinkLaunchRequest(RemoteAppLinkLaunchRequest),
        remote_set_volume_level: RemoteSetVolumeLevel(RemoteSetVolumeLevel),
        remote_adjust_volume_level: RemoteAdjustVolumeLevel(RemoteAdjustVolumeLevel),
        remote_ime_batch_edit: RemoteImeBatchEdit(RemoteImeBatchEdit),
        remote_ime_key_inject: RemoteImeKeyInject(RemoteImeKeyInject),
        remote_ime_show_request: RemoteImeShowRequest(RemoteImeShowRequest),
    }

    /// A message of the TV.
    fn tv(msg: FromTv) -> ServerMessage {
        ServerMessage {
            message_type: Some(msg),
        }
    }

    /// The TV's field 31: it ended `session`.
    fn voice_end_by_tv(session_id: i32) -> ServerMessage {
        tv(FromTv::RemoteVoiceEnd(RemoteVoiceEnd {
            session_id: Some(session_id),
        }))
    }

    fn tv_error(code: RemoteErrorCode, cause: Option<ToTv>) -> ServerMessage {
        tv(FromTv::RemoteError(RemoteError {
            code: Some(code.into()),
            message: cause.map(|cause| ClientMessage {
                message_type: Some(cause),
            }),
        }))
    }

    fn events(outputs: &[Output]) -> Vec<Event> {
        reports(outputs)
            .into_iter()
            .filter_map(|r| match r {
                Report::Event(event) => Some(event),
                _ => None,
            })
            .collect()
    }

    /// The legacy payloads among the messages.
    fn legacy_payloads(outputs: &[Output]) -> Vec<LegacyVoicePayload> {
        sent(outputs)
            .into_iter()
            .filter_map(|msg| msg.remote_voice_payload())
            .map(|body| LegacyVoicePayload::decode(body.as_slice()).expect("a wrapper"))
            .collect()
    }

    /// The raw payloads among the messages.
    fn raw_payloads(outputs: &[Output]) -> Vec<Vec<u8>> {
        sent(outputs)
            .into_iter()
            .filter_map(|msg| msg.remote_voice_payload())
            .collect()
    }

    fn frame(msg: &ServerMessage) -> Input {
        Input::Frame(msg.encode_to_vec().into())
    }

    fn configure_msg(features: i32) -> ServerMessage {
        tv(FromTv::RemoteConfigure(RemoteServerConfigure {
            features: Some(features),
            device_info: Some(RemoteDeviceInfo {
                vendor: Some("NVIDIA".into()),
                model: Some("SHIELD Android TV".into()),
                app_version: Some("1.2.3".into()),
                ..Default::default()
            }),
            ..Default::default()
        }))
    }

    /// The TV accepted the configuration: its "set active", which carries nothing.
    fn set_active_msg() -> ServerMessage {
        tv(FromTv::RemoteSetActive(RemoteConfigureDone {}))
    }

    fn start_msg(started: bool) -> ServerMessage {
        tv(FromTv::RemoteStart(RemoteStart {
            started: Some(started),
        }))
    }

    fn voice_begin_msg(session_id: i32) -> ServerMessage {
        tv(FromTv::RemoteVoiceBegin(RemoteVoiceSessionRequest {
            session_id: Some(session_id),
            package_name: vec!["com.google.android.katniss".into()],
        }))
    }

    /// The messages among the outputs, decoded.
    fn sent(outputs: &[Output]) -> Vec<ClientMessage> {
        outputs
            .iter()
            .filter_map(|o| match o {
                Output::Send { frame, .. } => {
                    Some(ClientMessage::decode_length_delimited(frame.clone()).expect("decodes"))
                }
                _ => None,
            })
            .collect()
    }

    fn reports(outputs: &[Output]) -> Vec<Report> {
        outputs
            .iter()
            .filter_map(|o| match o {
                Output::Report(r) => Some(r.clone()),
                _ => None,
            })
            .collect()
    }

    fn results(outputs: Vec<Output>) -> Vec<(RequestId, Result<Reply, Error>)> {
        outputs
            .into_iter()
            .filter_map(|o| match o {
                Output::Result(id, result) => Some((id, result)),
                _ => None,
            })
            .collect()
    }

    /// The error of the only result, which answers request `id`.
    fn only_error(outputs: Vec<Output>, id: RequestId) -> Error {
        let mut all = results(outputs);
        assert_eq!(all.len(), 1, "one result");
        let (answered, result) = all.remove(0);
        assert_eq!(answered, id);
        result.expect_err("an error")
    }

    fn close_reason(outputs: Vec<Output>) -> Option<Error> {
        outputs.into_iter().find_map(|o| match o {
            Output::Close(reason) => Some(reason),
            _ => None,
        })
    }

    /// A machine that has seen the TV's configuration with `features`, not yet ready.
    fn configured(options: Options, features: i32, now: Instant) -> SessionMachine {
        let mut m = SessionMachine::new(options, now);
        m.handle(frame(&configure_msg(features)), now);
        m
    }

    /// A ready machine that asked for and was granted everything, voice included.
    fn ready(now: Instant) -> SessionMachine {
        let mut m = configured(options(true, true), ALL.0, now);
        m.handle(frame(&set_active_msg()), now);
        m.handle(frame(&start_msg(true)), now);
        settle(&mut m, now);
        m
    }

    /// Lets the settle time after a "remote start" at `start` pass; returns the outputs.
    fn settle(m: &mut SessionMachine, start: Instant) -> Vec<Output> {
        let out = m.handle(Input::Tick, start + START_SETTLE);
        assert!(m.is_ready());
        out
    }

    fn request(
        m: &mut SessionMachine,
        id: RequestId,
        request: Request,
        now: Instant,
    ) -> Vec<Output> {
        m.handle(Input::Request(id, request), now)
    }

    /// Opens voice session `session` on a ready machine with request 1.
    fn open_voice(m: &mut SessionMachine, session: i32, now: Instant) {
        open_voice_with(m, start(secs(1)), session, now);
    }

    /// Opens voice session `session` in the legacy mode.
    fn open_legacy_voice(m: &mut SessionMachine, session: i32, now: Instant) {
        open_voice_with(m, start_legacy(secs(1)), session, now);
    }

    fn open_voice_with(m: &mut SessionMachine, start: Request, session: i32, now: Instant) {
        let start = request(m, 1, start, now);
        assert!(results(start).is_empty());
        let begun = m.handle(frame(&voice_begin_msg(session)), now);
        assert!(matches!(
            results(begun).as_slice(),
            [(1, Ok(Reply::VoiceStarted(s)))] if *s == session
        ));
    }

    fn audio(m: &mut SessionMachine, session: i32, len: usize, now: Instant) -> Vec<Output> {
        request(
            m,
            2,
            Request::VoiceAudio {
                session,
                audio: Bytes::from(vec![b'a'; len]),
            },
            now,
        )
    }

    // --- 4.1: table tests of the machine ------------------------------------------------

    #[test]
    fn the_negotiation_becomes_ready_after_the_settle_time() {
        let now = t0();
        let mut m = SessionMachine::new(Options::default(), now);
        assert_eq!(m.deadline(), Some(now + CONNECT_TIMEOUT));
        let out = m.handle(frame(&configure_msg(ALL.0)), now);
        assert_eq!(sent(&out).len(), 1);
        assert!(!m.is_ready());
        // "Remote start" tells the power state; the session is not ready yet.
        let start = now + secs(1);
        let out = m.handle(frame(&start_msg(true)), start);
        assert!(!m.is_ready());
        assert_eq!(reports(&out), [Report::Power(true)]);
        assert_eq!(m.deadline(), Some(start + START_SETTLE));
        let early = m.handle(Input::Tick, start + START_SETTLE - Duration::from_millis(1));
        assert!(early.is_empty() && !m.is_ready());
        // Ready once the settle time has passed.
        let out = settle(&mut m, start);
        assert_eq!(
            reports(&out),
            [Report::Ready(Ready {
                device: DeviceInfo {
                    manufacturer: "NVIDIA".into(),
                    model: "SHIELD Android TV".into(),
                    software_version: "1.2.3".into(),
                    os_version: String::new(),
                },
                supported: ALL,
                active: Options::default().features(),
                missing: Features::empty(),
                voice_codecs: Vec::new(),
            }),]
        );
        // The connect deadline is gone; the idle limit counts from the last frame.
        assert_eq!(m.deadline(), Some(now + secs(1) + IDLE_TIMEOUT));
    }

    #[test]
    fn the_end_reasons_follow_the_phase() {
        let alert = || Error::Unauthorized(AlertDescription::HandshakeFailure);
        let cases: Vec<(&str, bool, Error, ErrorKind)> = vec![
            (
                "error alert before ready",
                false,
                alert(),
                ErrorKind::IdentityRejected,
            ),
            (
                "raw TLS error alert before ready",
                false,
                Error::Tls(rustls::Error::AlertReceived(
                    AlertDescription::BadCertificate,
                )),
                ErrorKind::IdentityRejected,
            ),
            (
                "close_notify before ready",
                false,
                Error::Tls(rustls::Error::AlertReceived(AlertDescription::CloseNotify)),
                ErrorKind::Unreachable,
            ),
            (
                "clean close before ready",
                false,
                Error::ConnectionClosed,
                ErrorKind::Unreachable,
            ),
            (
                "I/O error before ready",
                false,
                Error::Io(std::sync::Arc::new(
                    std::io::ErrorKind::ConnectionReset.into(),
                )),
                ErrorKind::Unreachable,
            ),
            ("error alert after ready", true, alert(), ErrorKind::Lost),
            (
                "clean close after ready",
                true,
                Error::ConnectionClosed,
                ErrorKind::Lost,
            ),
            (
                "stalled write after ready",
                true,
                Error::WriteStalled(secs(10)),
                ErrorKind::Lost,
            ),
        ];
        for (name, after_ready, error, kind) in cases {
            let now = t0();
            let mut m = if after_ready {
                ready(now)
            } else {
                configured(Options::default(), ALL.0, now)
            };
            let reason = close_reason(m.handle(Input::ConnectionEnded(error), now)).expect(name);
            assert_eq!(reason.kind(), kind, "{name}: {reason}");
            if after_ready {
                assert!(matches!(reason, Error::Lost(_)), "{name}: wrapped");
            }
            assert!(m.has_ended());
            assert_eq!(m.deadline(), None);
        }
    }

    #[test]
    fn an_alert_after_ready_keeps_the_alert_inside_lost() {
        let now = t0();
        let mut m = ready(now);
        let reason = close_reason(m.handle(
            Input::ConnectionEnded(Error::Unauthorized(AlertDescription::InternalError)),
            now,
        ))
        .expect("closes");
        assert!(matches!(
            reason,
            Error::Lost(inner) if matches!(*inner, Error::Unauthorized(AlertDescription::InternalError))
        ));
    }

    #[test]
    fn a_lost_end_is_not_wrapped_twice() {
        let now = t0();
        let mut m = ready(now);
        let lost = Error::Lost(Box::new(Error::ConnectionClosed));
        let reason = close_reason(m.handle(Input::ConnectionEnded(lost), now)).expect("closes");
        assert!(matches!(reason, Error::Lost(inner) if matches!(*inner, Error::ConnectionClosed)));
    }

    #[test]
    fn no_remote_start_in_time_is_a_failed_connect() {
        let now = t0();
        let mut m = configured(Options::default(), ALL.0, now);
        assert!(
            m.handle(
                Input::Tick,
                now + CONNECT_TIMEOUT - Duration::from_millis(1)
            )
            .is_empty()
        );
        let reason = close_reason(m.handle(Input::Tick, now + CONNECT_TIMEOUT)).expect("closes");
        assert!(matches!(reason, Error::Timeout(..)));
        assert_eq!(reason.kind(), ErrorKind::Unreachable);
    }

    #[test]
    fn remote_start_without_a_configuration_is_a_protocol_error() {
        let now = t0();
        let mut m = SessionMachine::new(Options::default(), now);
        let reason = close_reason(m.handle(frame(&start_msg(true)), now)).expect("closes");
        assert_eq!(reason.kind(), ErrorKind::Protocol);
    }

    #[test]
    fn a_connect_limit_above_the_idle_limit_still_fails_as_a_connect() {
        let now = t0();
        let opts = Options {
            timeout: secs(30),
            ..Options::default()
        };
        let mut m = SessionMachine::new(opts, now);
        assert_eq!(m.deadline(), Some(now + IDLE_TIMEOUT));
        let reason = close_reason(m.handle(Input::Tick, now + IDLE_TIMEOUT)).expect("closes");
        assert_eq!(reason.kind(), ErrorKind::Unreachable);
    }

    #[test]
    fn requests_after_the_end_fail_and_send_nothing() {
        let now = t0();
        let mut m = ready(now);
        m.handle(Input::ConnectionEnded(Error::ConnectionClosed), now);
        let key = Request::Key {
            key: RemoteKeyCode::KeycodeHome.into(),
            direction: Direction::Short,
        };
        let out = request(&mut m, 9, key, now);
        assert!(sent(&out).is_empty());
        let error = only_error(out, 9);
        assert_eq!(error.kind(), ErrorKind::Lost);
        // Frames, ticks and a second end are ignored.
        assert!(m.handle(frame(&start_msg(true)), now).is_empty());
        assert!(m.handle(Input::Tick, now + secs(60)).is_empty());
        assert!(
            m.handle(Input::ConnectionEnded(Error::ConnectionClosed), now)
                .is_empty()
        );
    }

    #[test]
    fn a_long_press_is_sent_with_its_direction() {
        let now = t0();
        let mut m = ready(now);
        let out = request(
            &mut m,
            3,
            Request::Key {
                key: RemoteKeyCode::KeycodeDpadCenter.into(),
                direction: Direction::StartLong,
            },
            now,
        );
        let [msg] = sent(&out).try_into().expect("one message");
        let inject = msg.remote_key_inject().expect("key inject");
        assert_eq!(
            inject.key_code,
            Some(RemoteKeyCode::KeycodeDpadCenter as i32)
        );
        assert_eq!(inject.direction, Some(Direction::StartLong as i32));
        assert!(matches!(results(out).as_slice(), [(3, Ok(Reply::Sent))]));
    }

    #[test]
    fn a_send_counts_as_activity_for_the_kind_in_the_output() {
        let now = t0();
        let mut m = ready(now);
        let out = request(&mut m, 1, Request::LaunchApp("netflix://".into()), now);
        assert!(matches!(
            out.first(),
            Some(Output::Send {
                kind: "app_link_launch_request",
                ..
            })
        ));
    }

    #[test]
    fn debug_output_shows_no_audio_or_message_content() {
        let audio = Bytes::from_static(&[0x5a; 64]);
        let printed = format!(
            "{:?}",
            Input::Request(1, Request::StartVoice(VoiceStart::default()))
        );
        assert!(printed.contains("StartVoice"), "{printed}");
        let input = Input::Request(
            1,
            Request::VoiceAudio {
                session: 3,
                audio: audio.clone(),
            },
        );
        let printed = format!("{input:?}");
        assert!(
            printed.contains("64") && !printed.contains("90"),
            "{printed}"
        );
        let printed = format!("{:?}", Input::Frame(audio.clone()));
        assert_eq!(printed, "Frame(64 bytes)");
        let output = Output::Send {
            kind: "voice_payload",
            frame: audio,
        };
        assert_eq!(format!("{output:?}"), "Send(voice_payload, 64 bytes)");
    }

    /// The default settle time is 100 ms (design D11 of the change voice-assistant): ready at
    /// 100 ms after "remote start", not at 99 ms.
    #[test]
    fn the_default_settle_time_is_100_ms() {
        assert_eq!(START_SETTLE, Duration::from_millis(100));
        assert_eq!(Options::default().settle, Duration::from_millis(100));
        let now = t0();
        let mut m = configured(Options::default(), ALL.0, now);
        m.handle(frame(&start_msg(true)), now);
        assert_eq!(m.deadline(), Some(now + Duration::from_millis(100)));
        m.handle(Input::Tick, now + Duration::from_millis(99));
        assert!(!m.is_ready());
        let out = m.handle(Input::Tick, now + Duration::from_millis(100));
        assert!(m.is_ready());
        assert!(matches!(reports(&out).as_slice(), [Report::Ready(_)]));
    }

    #[test]
    fn the_settle_time_is_the_callers() {
        let now = t0();
        // Zero: ready at "remote start", as the parent is.
        let zero = Options {
            settle: Duration::ZERO,
            ..Options::default()
        };
        let mut m = configured(zero, ALL.0, now);
        let out = m.handle(frame(&start_msg(true)), now);
        assert!(m.is_ready());
        assert!(matches!(
            reports(&out).as_slice(),
            [Report::Power(true), Report::Ready(_)]
        ));
        // Longer: not ready before it has passed.
        let long = Options {
            settle: Duration::from_millis(800),
            ..Options::default()
        };
        let mut m = configured(long, ALL.0, now);
        m.handle(frame(&start_msg(true)), now);
        assert_eq!(m.deadline(), Some(now + Duration::from_millis(800)));
        m.handle(Input::Tick, now + START_SETTLE);
        assert!(!m.is_ready());
        m.handle(Input::Tick, now + Duration::from_millis(800));
        assert!(m.is_ready());
        // A second "remote start" does not move it.
        let mut m = configured(long, ALL.0, now);
        m.handle(frame(&start_msg(false)), now);
        m.handle(frame(&start_msg(true)), now + Duration::from_millis(500));
        m.handle(Input::Tick, now + Duration::from_millis(800));
        assert!(m.is_ready());
    }

    // --- 4.2: ported from test_remote.py -------------------------------------------------

    /// Ported from androidtvremote2 0.3.3, tests/test_remote.py::test_configure_reports_device_info_and_negotiates_features
    #[test]
    fn configure_reports_device_info_and_negotiates_features() {
        let now = t0();
        let mut m = SessionMachine::new(options(true, true), now);
        let out = m.handle(frame(&configure_msg(ALL.0)), now);
        let [reply] = sent(&out).try_into().expect("one reply");
        let configure = reply.remote_configure().expect("configure");
        assert_eq!(configure.features, Some(ALL.0));
        let info = configure.device_info.expect("device info");
        assert_eq!(info.package_name.as_deref(), Some("atvremote"));
        assert_eq!(info.app_version.as_deref(), Some("1.0.0"));
        assert_eq!(
            (info.os, info.os_version.as_deref()),
            (Some(Os::Android as i32), Some("1"))
        );
        m.handle(frame(&start_msg(true)), now);
        let out = settle(&mut m, now);
        let Some(Report::Ready(ready)) = reports(&out).into_iter().next() else {
            panic!("ready first");
        };
        assert_eq!(
            ready.device,
            DeviceInfo {
                manufacturer: "NVIDIA".into(),
                model: "SHIELD Android TV".into(),
                software_version: "1.2.3".into(),
                os_version: String::new(),
            }
        );
    }

    /// Ported from androidtvremote2 0.3.3, tests/test_remote.py::test_features_are_intersected_with_the_device
    #[test]
    fn features_are_intersected_with_the_device() {
        let now = t0();
        let mut m = SessionMachine::new(options(true, true), now);
        let out = m.handle(frame(&configure_msg((ALL & !Features::VOICE).0)), now);
        assert!(!m.active().contains(Features::VOICE));
        let [reply] = sent(&out).try_into().expect("one reply");
        assert_eq!(
            reply.remote_configure().expect("configure").features() & Features::VOICE.0,
            0
        );
        // A start is then refused.
        m.handle(frame(&start_msg(true)), now);
        let out = request(&mut m, 1, start(secs(2)), now);
        assert!(sent(&out).is_empty());
        assert!(matches!(
            results(out).as_slice(),
            [(1, Err(Error::VoiceNotGranted))]
        ));
    }

    /// Ported from androidtvremote2 0.3.3, tests/test_remote.py::test_ime_can_be_disabled_by_the_client
    #[test]
    fn ime_can_be_disabled_by_the_client() {
        let now = t0();
        let mut m = SessionMachine::new(options(false, false), now);
        let out = m.handle(frame(&configure_msg(ALL.0)), now);
        let [reply] = sent(&out).try_into().expect("one reply");
        assert_eq!(
            reply.remote_configure().expect("configure").features() & Features::IME.0,
            0
        );
    }

    /// Ported from androidtvremote2 0.3.3, tests/test_remote.py::test_missing_essential_feature_is_logged_as_an_error
    #[test]
    fn missing_essential_feature_is_logged_as_an_error() {
        for missing in [Features::KEY, Features::APP_LINK] {
            let now = t0();
            let mut m = configured(Options::default(), (ALL & !missing).0, now);
            m.handle(frame(&start_msg(true)), now);
            let out = settle(&mut m, now);
            let Some(Report::Ready(ready)) = reports(&out).into_iter().next() else {
                panic!("ready first");
            };
            assert_eq!(ready.missing, missing);
        }
    }

    /// Ported from androidtvremote2 0.3.3, tests/test_remote.py::test_unknown_feature_bits_do_not_break_negotiation
    #[test]
    fn unknown_feature_bits_do_not_break_negotiation() {
        let now = t0();
        let mut m = SessionMachine::new(options(true, true), now);
        let out = m.handle(frame(&configure_msg(ALL.0 | 1 << 20)), now);
        let [reply] = sent(&out).try_into().expect("one reply");
        assert_eq!(
            reply.remote_configure().expect("configure").features(),
            ALL.0
        );
    }

    /// Ported from androidtvremote2 0.3.3, tests/test_remote.py::test_set_active_is_answered
    #[test]
    fn set_active_is_answered() {
        let now = t0();
        let mut m = configured(options(true, true), ALL.0, now);
        let out = m.handle(frame(&set_active_msg()), now);
        let [reply] = sent(&out).try_into().expect("one reply");
        assert_eq!(
            reply
                .remote_set_active()
                .expect("set active")
                .active_features,
            Some(ALL.0)
        );
    }

    /// Ported from androidtvremote2 0.3.3, tests/test_remote.py::test_ping_is_answered_with_the_same_value
    #[test]
    fn ping_is_answered_with_the_same_value() {
        let now = t0();
        let mut m = SessionMachine::new(Options::default(), now);
        let ping = tv(FromTv::RemotePingRequest(RemotePingRequest {
            id: Some(4242),
            uptime_millis: None,
        }));
        let out = m.handle(frame(&ping), now);
        let [reply] = sent(&out).try_into().expect("one reply");
        assert_eq!(
            reply.remote_ping_response().expect("ping response").id,
            Some(4242)
        );
    }

    /// Ported from androidtvremote2 0.3.3, tests/test_remote.py::test_remote_start_updates_is_on_and_resolves_the_future
    #[test]
    fn remote_start_updates_is_on_and_resolves_the_future() {
        let now = t0();
        let mut m = configured(Options::default(), ALL.0, now);
        let first = m.handle(frame(&start_msg(true)), now);
        // Unlike the parent, ready only after the settle time (design D7).
        let settled = settle(&mut m, now);
        let second = m.handle(frame(&start_msg(false)), now + START_SETTLE);
        assert_eq!(reports(&first), [Report::Power(true)]);
        assert!(matches!(reports(&settled).as_slice(), [Report::Ready(_)]));
        assert_eq!(reports(&second), [Report::Power(false)]);
        // Nothing is sent in response to remote_start, and standby keeps the session.
        assert!(sent(&first).is_empty() && sent(&second).is_empty());
        assert!(m.is_ready());
    }

    /// Ported from androidtvremote2 0.3.3, tests/test_remote.py::test_ime_key_inject_updates_current_app
    #[test]
    fn ime_key_inject_updates_current_app() {
        let now = t0();
        let mut m = SessionMachine::new(Options::default(), now);
        let msg = tv(FromTv::RemoteImeStartInput(RemoteImeStartInput {
            editor_info: Some(RemoteEditorInfo {
                package_name: Some("com.google.android.youtube.tv".into()),
                ..Default::default()
            }),
            extracted_text: None,
        }));
        let out = m.handle(frame(&msg), now);
        // Without an editor id no field has the focus.
        assert_eq!(
            reports(&out),
            [
                Report::CurrentApp("com.google.android.youtube.tv".into()),
                Report::TextField(None)
            ]
        );
    }

    /// Ported from androidtvremote2 0.3.3, tests/test_remote.py::test_volume_level_updates_volume_info
    #[test]
    fn volume_level_updates_volume_info() {
        let now = t0();
        let mut m = SessionMachine::new(Options::default(), now);
        let msg = tv(FromTv::RemoteSetVolumeLevel(RemoteVolumeState {
            volume_level: Some(12),
            volume_max: Some(100),
            volume_muted: Some(true),
            ..Default::default()
        }));
        let out = m.handle(frame(&msg), now);
        assert_eq!(
            reports(&out),
            [Report::Volume(Volume {
                level: Some(12),
                max: Some(100),
                muted: Some(true),
                ..Volume::default()
            })]
        );
    }

    // --- 12: volume ------------------------------------------------------------------------

    /// The TV's full volume state: a CEC receiver at level 12 of 0 to 100.
    fn volume_state(device_id: Option<i32>) -> RemoteVolumeState {
        RemoteVolumeState {
            device_id,
            device_type: Some(10),
            device_name: Some("AV receiver".into()),
            volume_control: Some(RemoteVolumeControl::Variable.into()),
            volume_min: Some(0),
            volume_max: Some(100),
            volume_level: Some(12),
            volume_muted: Some(false),
        }
    }

    fn volume_msg(state: RemoteVolumeState) -> ServerMessage {
        tv(FromTv::RemoteSetVolumeLevel(state))
    }

    #[test]
    fn the_volume_report_carries_the_output_device_and_the_control() {
        let now = t0();
        let mut m = SessionMachine::new(Options::default(), now);
        let out = m.handle(frame(&volume_msg(volume_state(Some(23)))), now);
        let expected = Volume {
            level: Some(12),
            max: Some(100),
            muted: Some(false),
            min: Some(0),
            control: VolumeControl::Variable,
            device_id: Some(23),
            device_type: 10,
            device_name: "AV receiver".into(),
        };
        assert_eq!(reports(&out), [Report::Volume(expected.clone())]);
        assert_eq!(m.volume(), Some(&expected));
    }

    #[test]
    fn volume_fields_the_tv_leaves_out_have_the_defaults_of_the_definition() {
        let cases = [
            (None, VolumeControl::None),
            (Some(0), VolumeControl::None),
            (Some(1), VolumeControl::Incremental),
            (Some(2), VolumeControl::Variable),
            (Some(7), VolumeControl::Other(7)),
            (Some(-1), VolumeControl::Other(-1)),
        ];
        for (control, expected) in cases {
            let now = t0();
            let mut m = SessionMachine::new(Options::default(), now);
            let state = RemoteVolumeState {
                volume_control: control,
                ..Default::default()
            };
            let out = m.handle(frame(&volume_msg(state)), now);
            assert_eq!(
                reports(&out),
                [Report::Volume(Volume {
                    control: expected,
                    ..Volume::default()
                })],
                "{control:?}"
            );
        }
        assert_eq!(VolumeControl::Incremental.to_string(), "incremental");
        assert_eq!(VolumeControl::Other(7).to_string(), "unknown (7)");
    }

    #[test]
    fn a_negative_level_counts_as_not_sent() {
        let now = t0();
        let mut m = SessionMachine::new(Options::default(), now);
        let state = RemoteVolumeState {
            volume_min: Some(-5),
            volume_level: Some(-1),
            volume_max: Some(10),
            ..Default::default()
        };
        let out = m.handle(frame(&volume_msg(state)), now);
        let [Report::Volume(volume)] = &reports(&out)[..] else {
            panic!("one volume report");
        };
        assert_eq!(
            (volume.min, volume.level, volume.max),
            (None, None, Some(10))
        );
    }

    #[test]
    fn volume_requests_name_the_output_device_of_the_last_report() {
        let set = |level, muted| Request::SetVolume { level, muted };
        let cases = [
            (
                set(Some(30), None),
                Some(RemoteSetVolumeLevel {
                    device_id: Some(23),
                    volume_level: Some(30),
                    volume_muted: None,
                }),
                None,
            ),
            (
                set(None, Some(true)),
                Some(RemoteSetVolumeLevel {
                    device_id: Some(23),
                    volume_level: None,
                    volume_muted: Some(true),
                }),
                None,
            ),
            (
                set(Some(0), Some(false)),
                Some(RemoteSetVolumeLevel {
                    device_id: Some(23),
                    volume_level: Some(0),
                    volume_muted: Some(false),
                }),
                None,
            ),
            (
                Request::AdjustVolume(VolumeAdjustment::Raise),
                None,
                Some(Adjustment::Raise),
            ),
            (
                Request::AdjustVolume(VolumeAdjustment::Lower),
                None,
                Some(Adjustment::Lower),
            ),
            (
                Request::AdjustVolume(VolumeAdjustment::ToggleMute),
                None,
                Some(Adjustment::ToggleMute),
            ),
        ];
        for (request, set, adjust) in cases {
            let now = t0();
            let mut m = ready(now);
            m.handle(frame(&volume_msg(volume_state(Some(7)))), now);
            // The device of the last report counts.
            m.handle(frame(&volume_msg(volume_state(Some(23)))), now);
            let out = self::request(&mut m, 5, request.clone(), now);
            let msgs = sent(&out);
            assert_eq!(msgs.len(), 1, "{request:?}");
            assert_eq!(msgs[0].remote_set_volume_level(), set, "{request:?}");
            let adjusted = msgs[0].remote_adjust_volume_level();
            assert_eq!(
                adjusted.as_ref().map(RemoteAdjustVolumeLevel::adjustment),
                adjust,
                "{request:?}"
            );
            if let Some(adjusted) = adjusted {
                assert_eq!(adjusted.device_id, Some(23));
                // Set explicitly, also RAISE, the default of the definition.
                assert!(adjusted.adjustment.is_some());
            }
            assert!(matches!(results(out).as_slice(), [(5, Ok(Reply::Sent))]));
        }
    }

    #[test]
    fn a_volume_state_without_a_device_is_answered_without_one() {
        let now = t0();
        let mut m = ready(now);
        m.handle(frame(&volume_msg(volume_state(None))), now);
        let out = request(
            &mut m,
            1,
            Request::AdjustVolume(VolumeAdjustment::Lower),
            now,
        );
        let adjusted = sent(&out)[0]
            .remote_adjust_volume_level()
            .expect("an adjustment");
        assert_eq!(adjusted.device_id, None);
    }

    #[test]
    fn volume_requests_that_cannot_be_sent_are_refused_and_send_nothing() {
        let without_volume = |now| {
            let mut m = configured(Options::default(), (ALL & !Features::VOLUME).0, now);
            m.handle(frame(&set_active_msg()), now);
            m.handle(frame(&start_msg(true)), now);
            settle(&mut m, now);
            m.handle(frame(&volume_msg(volume_state(Some(23)))), now);
            m
        };
        let reported = |now| {
            let mut m = ready(now);
            m.handle(frame(&volume_msg(volume_state(Some(23)))), now);
            m
        };
        let set = |level, muted| Request::SetVolume { level, muted };
        let adjust = Request::AdjustVolume(VolumeAdjustment::Raise);
        type Machine = fn(Instant) -> SessionMachine;
        type Expected = fn(&Error) -> bool;
        let cases: [(Machine, Request, Expected); 7] = [
            (ready, adjust.clone(), |e| matches!(e, Error::NoVolumeState)),
            (ready, set(Some(3), None), |e| {
                matches!(e, Error::NoVolumeState)
            }),
            (without_volume, adjust.clone(), |e| {
                matches!(e, Error::VolumeNotGranted)
            }),
            (without_volume, set(None, Some(true)), |e| {
                matches!(e, Error::VolumeNotGranted)
            }),
            (reported, set(None, None), |e| {
                matches!(e, Error::InvalidVolumeRequest(_))
            }),
            (reported, set(Some(u32::MAX), None), |e| {
                matches!(e, Error::InvalidVolumeRequest(_))
            }),
            (without_volume, set(None, None), |e| {
                matches!(e, Error::InvalidVolumeRequest(_))
            }),
        ];
        for (machine, request, expected) in cases {
            let now = t0();
            let mut m = machine(now);
            let out = self::request(&mut m, 9, request.clone(), now);
            assert!(sent(&out).is_empty(), "{request:?}");
            let error = only_error(out, 9);
            assert!(expected(&error), "{request:?}: {error:?}");
            assert_eq!(error.kind(), ErrorKind::InvalidRequest);
        }
    }

    #[test]
    fn volume_requests_are_logged_by_their_kind() {
        let now = t0();
        let mut m = ready(now);
        m.handle(frame(&volume_msg(volume_state(Some(23)))), now);
        let out = request(
            &mut m,
            1,
            Request::SetVolume {
                level: Some(30),
                muted: None,
            },
            now,
        );
        assert!(matches!(
            &out[0],
            Output::Send {
                kind: "set_volume_level",
                ..
            }
        ));
        let out = request(
            &mut m,
            2,
            Request::AdjustVolume(VolumeAdjustment::ToggleMute),
            now,
        );
        assert!(matches!(
            &out[0],
            Output::Send {
                kind: "adjust_volume_level",
                ..
            }
        ));
    }

    // --- 13: text input --------------------------------------------------------------------

    /// The search field of an app: editor 7, the action search, the hint `Search`.
    fn search_field(id: Option<i32>) -> RemoteEditorInfo {
        RemoteEditorInfo {
            id,
            input_type: Some(0x1),
            ime_options: Some(0x1000_0003),
            hint_text: Some("Search".into()),
            label: Some("Search box".into()),
            package_name: Some("com.example.app".into()),
            field_id: Some(4711),
            field_name: Some("search".into()),
            ..Default::default()
        }
    }

    fn extracted(id: i32, text: &str) -> RemoteExtractedText {
        let end = protocol_len(text).expect("short");
        RemoteExtractedText {
            id: Some(id),
            text: Some(text.into()),
            selection_start: Some(end),
            selection_end: Some(end),
            ..Default::default()
        }
    }

    fn start_input_msg(info: RemoteEditorInfo, text: Option<RemoteExtractedText>) -> ServerMessage {
        tv(FromTv::RemoteImeStartInput(RemoteImeStartInput {
            editor_info: Some(info),
            extracted_text: text,
        }))
    }

    fn text_changed_msg(predicted: bool, text: RemoteExtractedText) -> ServerMessage {
        tv(FromTv::RemoteImeTextChanged(RemoteImeTextChanged {
            is_predicted: Some(predicted),
            extracted_text: Some(text),
        }))
    }

    /// A ready machine with the search field focused, its text `text` with id `text_id`.
    fn focused(text: &str, text_id: i32, now: Instant) -> SessionMachine {
        let mut m = ready(now);
        m.handle(
            frame(&start_input_msg(
                search_field(Some(7)),
                Some(extracted(text_id, text)),
            )),
            now,
        );
        m
    }

    /// The only edit of the only batch edit among the outputs, with the batch's editor and text
    /// ids.
    fn only_edit(outputs: &[Output]) -> (Option<i32>, Option<i32>, Edit) {
        let msgs = sent(outputs);
        assert_eq!(msgs.len(), 1, "one message");
        let batch = msgs[0].remote_ime_batch_edit().expect("a batch edit");
        let [RemoteImeEdit { edit: Some(edit) }] = &batch.edits[..] else {
            panic!("one edit: {batch:?}");
        };
        (batch.editor_info_id, batch.extracted_text_id, edit.clone())
    }

    fn replace(start: i32, end: i32, text: &str) -> Edit {
        Edit::ReplaceText(RemoteImeReplaceText {
            start: Some(start),
            end: Some(end),
            text: Some(text.into()),
        })
    }

    #[test]
    fn a_focused_field_is_reported_with_its_editor_and_text() {
        let now = t0();
        let mut m = ready(now);
        let msg = start_input_msg(search_field(Some(7)), Some(extracted(3, "ab")));
        let out = m.handle(frame(&msg), now);
        let expected = TextField {
            editor_id: 7,
            input_type: 0x1,
            ime_options: 0x1000_0003,
            action_label: String::new(),
            action_id: 0,
            hint: "Search".into(),
            label: "Search box".into(),
            package: "com.example.app".into(),
            field_id: 4711,
            field_name: "search".into(),
            text: Some(FieldText {
                id: 3,
                text: "ab".into(),
                selection_start: 2,
                selection_end: 2,
                predicted: false,
            }),
        };
        // The app is reported as before, then the field.
        assert_eq!(
            reports(&out),
            [
                Report::CurrentApp("com.example.app".into()),
                Report::TextField(Some(expected.clone()))
            ]
        );
        assert_eq!(m.text_field(), Some(&expected));
    }

    #[test]
    fn without_an_editor_id_and_an_input_type_no_field_has_the_focus() {
        let cases = [
            (None, None),
            (Some(0), None),
            (Some(0), Some(1)),
            (Some(7), None),
            (Some(7), Some(0)),
        ];
        for (id, input_type) in cases {
            let now = t0();
            let mut m = focused("ab", 3, now);
            let msg = start_input_msg(
                RemoteEditorInfo {
                    package_name: Some("com.example.app".into()),
                    id,
                    input_type,
                    ..Default::default()
                },
                None,
            );
            let out = m.handle(frame(&msg), now);
            assert_eq!(
                reports(&out),
                [
                    Report::CurrentApp("com.example.app".into()),
                    Report::TextField(None)
                ],
                "{id:?} {input_type:?}"
            );
            assert_eq!(m.text_field(), None);
            // A field without its text is focused all the same.
            m.handle(frame(&start_input_msg(search_field(Some(9)), None)), now);
            assert_eq!(
                m.text_field().map(|f| (f.editor_id, f.text.clone())),
                Some((9, None))
            );
        }
    }

    #[test]
    fn the_placeholder_package_of_the_tv_is_not_an_app() {
        let now = t0();
        let mut m = ready(now);
        let app = |package: &str| {
            start_input_msg(
                RemoteEditorInfo {
                    package_name: Some(package.into()),
                    ..Default::default()
                },
                None,
            )
        };
        let out = m.handle(frame(&app("com.example.app")), now);
        assert_eq!(
            reports(&out)[0],
            Report::CurrentApp("com.example.app".into())
        );
        // The TV's keyboard app reports: the app stays, the focus is still reported.
        let out = m.handle(frame(&app(PLACEHOLDER_PACKAGE)), now);
        assert_eq!(reports(&out), [Report::TextField(None)]);
        let field = RemoteEditorInfo {
            package_name: Some(PLACEHOLDER_PACKAGE.into()),
            ..search_field(Some(7))
        };
        let out = m.handle(frame(&start_input_msg(field, None)), now);
        assert!(matches!(&reports(&out)[..], [Report::TextField(Some(f))] if f.editor_id == 7));
    }

    #[test]
    fn a_key_from_elsewhere_is_an_event() {
        let now = t0();
        let mut m = ready(now);
        let msg = tv(FromTv::RemoteImeExternalKeyEvent(RemoteEmpty {}));
        assert_eq!(events(&m.handle(frame(&msg), now)), [Event::ExternalKey]);
    }

    #[test]
    fn keyboard_visibility_and_selection_are_reported() {
        let now = t0();
        let mut m = focused("abc", 3, now);
        for show in [true, false] {
            let msg = tv(FromTv::RemoteImeVisibility(RemoteImeShowRequest {
                show: Some(show),
                flags: None,
            }));
            assert_eq!(
                reports(&m.handle(frame(&msg), now)),
                [Report::Keyboard(show)]
            );
        }
        let msg = tv(FromTv::RemoteImeSelectionChanged(RemoteImeSelection {
            start: Some(0),
            end: Some(3),
        }));
        assert_eq!(
            reports(&m.handle(frame(&msg), now)),
            [Report::Selection { start: 0, end: 3 }]
        );
        let text = m.text_field().and_then(|f| f.text.clone()).expect("a text");
        assert_eq!((text.selection_start, text.selection_end), (0, 3));
    }

    #[test]
    fn a_text_change_on_the_tv_is_reported_and_becomes_the_known_text() {
        let now = t0();
        let mut m = focused("ab", 3, now);
        let out = m.handle(frame(&text_changed_msg(false, extracted(4, "abc"))), now);
        let expected = FieldText {
            id: 4,
            text: "abc".into(),
            selection_start: 3,
            selection_end: 3,
            predicted: false,
        };
        assert_eq!(reports(&out), [Report::Text(expected.clone())]);
        assert_eq!(m.text_field().and_then(|f| f.text.clone()), Some(expected));
        // Without its text, a change is ignored.
        let msg = tv(FromTv::RemoteImeTextChanged(RemoteImeTextChanged {
            is_predicted: Some(false),
            extracted_text: None,
        }));
        assert!(reports(&m.handle(frame(&msg), now)).is_empty());
    }

    #[test]
    fn text_len_counts_utf16_code_units() {
        for (text, len) in [
            ("", 0),
            ("abc", 3),
            ("é", 1),
            // e and a combining acute accent.
            ("e\u{301}", 2),
            ("😀", 2),
            ("a😀é", 4),
            ("日本", 2),
        ] {
            assert_eq!(text_len(text), len, "{text}");
        }
    }

    #[test]
    fn set_text_replaces_the_whole_text_in_utf16_units() {
        for (current, new, end, cursor) in [
            ("", "abc", 0, 3),
            ("abc", "", 3, 0),
            ("abc", "abd", 3, 3),
            ("é", "éa", 1, 2),
            ("😀", "😀😀", 2, 4),
            ("a😀é", "x", 4, 1),
        ] {
            let now = t0();
            let mut m = focused(current, 5, now);
            let out = request(&mut m, 1, Request::SetText(new.into()), now);
            assert_eq!(
                only_edit(&out),
                (Some(7), Some(5), replace(0, end, new)),
                "{current} -> {new}"
            );
            assert!(matches!(results(out).as_slice(), [(1, Ok(Reply::Sent))]));
            // The client knows its own text from now on, with the cursor after it.
            let known = m.text_field().and_then(|f| f.text.clone()).expect("a text");
            assert_eq!(
                (
                    known.id,
                    known.text.as_str(),
                    known.selection_start,
                    known.selection_end
                ),
                (5, new, cursor, cursor),
                "{current} -> {new}"
            );
        }
    }

    #[test]
    fn an_edit_before_the_tv_confirmed_the_last_counts_from_the_client_s_text() {
        let now = t0();
        let mut m = focused("", 5, now);
        request(&mut m, 1, Request::SetText("a".into()), now);
        // Sent before the TV confirmed "a": from the client's text, with the id it knows.
        let out = request(&mut m, 2, Request::SetText("ab".into()), now);
        assert_eq!(only_edit(&out), (Some(7), Some(5), replace(0, 1, "ab")));
        // The TV confirms "a" as this client's edit: the client keeps "ab", takes the new id.
        let out = m.handle(frame(&text_changed_msg(true, extracted(6, "a"))), now);
        let [Report::Text(reported)] = &reports(&out)[..] else {
            panic!("one text report");
        };
        assert_eq!((reported.text.as_str(), reported.predicted), ("a", true));
        let out = request(&mut m, 3, Request::SetText("abc".into()), now);
        assert_eq!(only_edit(&out), (Some(7), Some(6), replace(0, 2, "abc")));
        // A change on the TV is the TV's text.
        m.handle(frame(&text_changed_msg(false, extracted(9, "xy"))), now);
        let out = request(&mut m, 4, Request::SetText("xyz".into()), now);
        assert_eq!(only_edit(&out), (Some(7), Some(9), replace(0, 2, "xyz")));
    }

    #[test]
    fn the_editor_action_is_the_action_of_the_field() {
        let field = |ime_options, label: &str, action_id| TextField {
            ime_options,
            action_label: label.into(),
            action_id,
            ..TextField::default()
        };
        for (field, action) in [
            (field(3, "", 0), Some(3)),
            (field(2, "", 0), Some(2)),
            (field(7, "", 0), Some(7)),
            // Flags above the low byte do not count, but "no enter action".
            (field(0x1000_0003, "", 0), Some(3)),
            (field(0x4000_0006, "", 0), None),
            (field(0x4000_0000, "", 9), None),
            // Unspecified and none are no action.
            (field(0, "", 0), None),
            (field(1, "", 0), None),
            // A custom action id wins, with or without a label.
            (field(3, "Go!", 42), Some(42)),
            (field(0, "", 42), Some(42)),
        ] {
            assert_eq!(field.action(), action, "{field:?}");
        }
        let now = t0();
        let mut m = focused("abc", 5, now);
        let out = request(&mut m, 1, Request::EditorAction, now);
        let action = Edit::EditorAction(RemoteImeEditorAction { action: Some(3) });
        assert_eq!(only_edit(&out), (Some(7), Some(5), action.clone()));
        assert!(matches!(
            &out[0],
            Output::Send {
                kind: "ime_batch_edit",
                ..
            }
        ));
        // Without a reported text the action is sent without a text id.
        m.handle(frame(&start_input_msg(search_field(Some(8)), None)), now);
        let out = request(&mut m, 2, Request::EditorAction, now);
        assert_eq!(only_edit(&out), (Some(8), None, action));
        // A field without an action gets the enter key.
        let no_action = RemoteEditorInfo {
            ime_options: Some(1),
            ..search_field(Some(9))
        };
        m.handle(frame(&start_input_msg(no_action, None)), now);
        let out = request(&mut m, 3, Request::EditorAction, now);
        assert_eq!(
            sent(&out)[0].remote_key_inject(),
            Some(RemoteKeyInject {
                key_code: Some(RemoteKeyCode::KeycodeEnter as i32),
                direction: Some(Direction::Short.into()),
            })
        );
        assert!(matches!(results(out).as_slice(), [(3, Ok(Reply::Sent))]));
    }

    #[test]
    fn typing_blind_names_no_field_and_no_text() {
        // Also without a focused field: the TV types the text as key events.
        let now = t0();
        let mut m = ready(now);
        let out = request(&mut m, 1, Request::TypeText("a😀".into()), now);
        let typed = Edit::ReplaceText(RemoteImeReplaceText {
            start: None,
            end: None,
            text: Some("a😀".into()),
        });
        assert_eq!(only_edit(&out), (None, None, typed));
        assert!(matches!(results(out).as_slice(), [(1, Ok(Reply::Sent))]));
        let printed = format!("{:?}", Request::TypeText("hunter2".into()));
        assert!(!printed.contains("hunter2"), "{printed}");
    }

    #[test]
    fn an_input_method_key_and_the_keyboard_request_are_sent_also_without_a_field() {
        let now = t0();
        let mut m = ready(now);
        let key = KeyCode::from(RemoteKeyCode::KeycodeA);
        let out = request(&mut m, 1, Request::ImeKey(key), now);
        assert!(matches!(
            &out[0],
            Output::Send {
                kind: "ime_key_inject",
                ..
            }
        ));
        assert_eq!(
            sent(&out)[0].remote_ime_key_inject(),
            Some(RemoteImeKeyInject {
                key_code: Some(RemoteKeyCode::KeycodeA as i32)
            })
        );
        for show in [true, false] {
            let out = request(&mut m, 2, Request::ShowKeyboard(show), now);
            assert!(matches!(
                &out[0],
                Output::Send {
                    kind: "ime_show_request",
                    ..
                }
            ));
            assert_eq!(
                sent(&out)[0].remote_ime_show_request(),
                Some(RemoteImeShowRequest {
                    show: Some(show),
                    flags: None
                })
            );
            assert!(matches!(results(out).as_slice(), [(2, Ok(Reply::Sent))]));
        }
    }

    #[test]
    fn text_requests_that_cannot_be_sent_are_refused_and_send_nothing() {
        let without_ime = |now| {
            let mut m = configured(options(false, false), ALL.0, now);
            m.handle(frame(&set_active_msg()), now);
            m.handle(frame(&start_msg(true)), now);
            settle(&mut m, now);
            m.handle(
                frame(&start_input_msg(
                    search_field(Some(7)),
                    Some(extracted(1, "a")),
                )),
                now,
            );
            m
        };
        let lost_focus = |now| {
            let mut m = focused("a", 1, now);
            m.handle(frame(&start_input_msg(search_field(Some(0)), None)), now);
            m
        };
        let without_text = |now| {
            let mut m = ready(now);
            m.handle(frame(&start_input_msg(search_field(Some(7)), None)), now);
            m
        };
        let key = Request::ImeKey(KeyCode::from(RemoteKeyCode::KeycodeA));
        let set = Request::SetText("abc".into());
        type Machine = fn(Instant) -> SessionMachine;
        type Expected = fn(&Error) -> bool;
        let not_granted: Expected = |e| matches!(e, Error::ImeNotGranted);
        let no_field: Expected = |e| matches!(e, Error::NoTextField);
        let cases: [(Machine, Request, Expected); 10] = [
            (without_ime, set.clone(), not_granted),
            (without_ime, Request::EditorAction, not_granted),
            (without_ime, key, not_granted),
            (without_ime, Request::TypeText("a".into()), not_granted),
            (without_ime, Request::ShowKeyboard(true), not_granted),
            (ready, set.clone(), no_field),
            (ready, Request::EditorAction, no_field),
            (lost_focus, set.clone(), no_field),
            (lost_focus, Request::EditorAction, no_field),
            (without_text, set, |e| {
                matches!(e, Error::InvalidTextRequest(_))
            }),
        ];
        for (machine, request, expected) in cases {
            let now = t0();
            let mut m = machine(now);
            let out = self::request(&mut m, 9, request.clone(), now);
            assert!(sent(&out).is_empty(), "{request:?}");
            let error = only_error(out, 9);
            assert!(expected(&error), "{request:?}: {error:?}");
            assert_eq!(error.kind(), ErrorKind::InvalidRequest);
        }
        // The keyboard can be shown without a focused field: the TV decides.
        let now = t0();
        let mut m = ready(now);
        let out = request(&mut m, 1, Request::ShowKeyboard(true), now);
        assert!(matches!(results(out).as_slice(), [(1, Ok(Reply::Sent))]));
    }

    #[test]
    fn completions_are_not_reported() {
        let now = t0();
        let mut m = focused("ab", 3, now);
        let msg = tv(FromTv::RemoteImeCompletions(RemoteImeCompletions {
            id: Some(1),
            completions: vec![RemoteCompletionInfo {
                text: Some("abc".into()),
                ..Default::default()
            }],
        }));
        let out = m.handle(frame(&msg), now);
        assert!(out.is_empty(), "{out:?}");
    }

    #[test]
    fn debug_output_shows_no_text() {
        let secret = "hunter2";
        let request = format!("{:?}", Request::SetText(secret.into()));
        assert!(!request.contains(secret), "{request}");
        assert!(request.contains("len: 7"), "{request}");
        let now = t0();
        let mut m = focused(secret, 3, now);
        let out = m.handle(frame(&text_changed_msg(false, extracted(4, secret))), now);
        let printed = format!("{out:?} {:?}", m.text_field());
        assert!(!printed.contains(secret), "{printed}");
    }

    /// Ported from androidtvremote2 0.3.3, tests/test_remote.py::test_remote_error_is_logged_as_an_error
    #[test]
    fn remote_error_is_logged_as_an_error() {
        let now = t0();
        let mut m = ready(now);
        let out = m.handle(frame(&tv_error(RemoteErrorCode::GenericFailure, None)), now);
        assert!(sent(&out).is_empty());
        // Besides the log, the error is reported with its code; the TV closes the connection.
        assert_eq!(
            events(&out),
            [Event::TvError(TvError {
                code: 6,
                about: "unknown"
            })]
        );
        assert!(m.is_ready());
    }

    #[test]
    fn a_tv_error_names_its_code_and_the_message_it_is_about() {
        let now = t0();
        let mut m = ready(now);
        let cause = ToTv::RemoteVoiceBegin(RemoteVoiceBegin::default());
        let out = m.handle(
            frame(&tv_error(RemoteErrorCode::InvalidArgument, Some(cause))),
            now,
        );
        let [Event::TvError(error)] = events(&out)[..] else {
            panic!("one TV error");
        };
        assert_eq!(error.name(), "INVALID_ARGUMENT");
        assert_eq!(error.about, "voice_begin");
        assert_eq!(error.to_string(), "INVALID_ARGUMENT (7) about voice_begin");
        assert_eq!(
            TvError {
                code: 99,
                about: "unknown"
            }
            .name(),
            "code 99"
        );
    }

    /// Ported from androidtvremote2 0.3.3, tests/test_remote.py::test_unhandled_message_is_logged_and_ignored
    #[test]
    fn unhandled_message_is_logged_and_ignored() {
        let now = t0();
        let mut m = ready(now);
        // The audio devices, which service 7.1 never sends: nothing the client follows.
        let devices = FromTv::RemoteAudioDevices(RemoteAudioDevices {});
        assert_eq!(server_kind(&devices), "audio_devices");
        assert!(m.handle(frame(&tv(devices)), now).is_empty());
        // An unknown message type (field 99) and an empty message are ignored too.
        let unknown = Bytes::from_static(&[0x9a, 0x06, 0x02, 0x08, 0x01]);
        assert!(m.handle(Input::Frame(unknown), now).is_empty());
        assert!(m.handle(Input::Frame(Bytes::new()), now).is_empty());
        assert!(m.is_ready());
    }

    /// Ported from androidtvremote2 0.3.3, tests/test_remote.py::test_undecodable_message_does_not_raise
    #[test]
    fn undecodable_message_does_not_raise() {
        let now = t0();
        let mut m = ready(now);
        let out = m.handle(Input::Frame(Bytes::from_static(&[0xff, 0xff, 0xff])), now);
        assert!(out.is_empty());
        assert!(m.is_ready());
        // It still counts as activity.
        assert_eq!(m.deadline(), Some(now + IDLE_TIMEOUT));
    }

    /// Ported from androidtvremote2 0.3.3, tests/test_remote.py::test_send_key_command_accepts_ints_and_names
    #[test]
    fn send_key_command_accepts_ints_and_names() {
        let power = RemoteKeyCode::KeycodePower as i32;
        let cases = [
            ("26", 26),
            ("POWER", power),
            ("KEYCODE_POWER", power),
            ("power", power),
            ("keycode_power", power),
            ("DPAD_UP", RemoteKeyCode::KeycodeDpadUp as i32),
        ];
        for (name, expected) in cases {
            let now = t0();
            let mut m = ready(now);
            let key: KeyCode = name.parse().expect(name);
            let out = request(
                &mut m,
                1,
                Request::Key {
                    key,
                    direction: Direction::Short,
                },
                now,
            );
            let [msg] = sent(&out).try_into().expect("one message");
            let inject = msg.remote_key_inject().expect("key inject");
            assert_eq!(inject.key_code, Some(expected), "{name}");
            assert_eq!(inject.direction, Some(Direction::Short as i32));
        }
    }

    /// Ported from androidtvremote2 0.3.3, tests/test_remote.py::test_send_key_command_rejects_unknown_names
    #[test]
    fn send_key_command_rejects_unknown_names() {
        // The key is parsed before a request exists, so nothing can be sent.
        let error = "NOT_A_KEY".parse::<KeyCode>().expect_err("unknown");
        assert_eq!(error.kind(), ErrorKind::InvalidRequest);
    }

    /// Ported from androidtvremote2 0.3.3, tests/test_remote.py::test_idle_disconnect_task_is_replaced_on_activity
    #[test]
    fn idle_disconnect_task_is_replaced_on_activity() {
        let now = t0();
        let mut m = ready(now);
        assert_eq!(m.deadline(), Some(now + IDLE_TIMEOUT));
        // A sent message moves the deadline.
        let key = Request::Key {
            key: RemoteKeyCode::KeycodePower.into(),
            direction: Direction::Short,
        };
        request(&mut m, 1, key, now + secs(5));
        assert_eq!(m.deadline(), Some(now + secs(5) + IDLE_TIMEOUT));
        // So does a received one.
        m.handle(frame(&start_msg(true)), now + secs(12));
        assert_eq!(m.deadline(), Some(now + secs(12) + IDLE_TIMEOUT));
        // A tick before the deadline changes nothing.
        assert!(m.handle(Input::Tick, now + secs(27)).is_empty());
        assert!(m.is_ready());
    }

    /// Ported from androidtvremote2 0.3.3, tests/test_remote.py::test_idle_disconnect_closes_the_connection
    #[test]
    fn idle_disconnect_closes_the_connection() {
        let now = t0();
        let mut m = ready(now);
        let reason = close_reason(m.handle(Input::Tick, now + IDLE_TIMEOUT)).expect("closes");
        assert!(matches!(reason, Error::Idle(d) if d == secs(16)));
        assert_eq!(reason.kind(), ErrorKind::Lost);
        assert_eq!(m.deadline(), None);
    }

    // --- 4.3: app links (design D9) --------------------------------------------------------

    mod app_link {
        use super::*;

        /// Ported from androidtvremote2 0.3.3, tests/test_remote.py::test_send_launch_app_command
        #[test]
        fn send_launch_app_command() {
            let now = t0();
            let mut m = ready(now);
            let out = request(
                &mut m,
                1,
                Request::LaunchApp("https://www.youtube.com".into()),
                now,
            );
            let [msg] = sent(&out).try_into().expect("one message");
            assert_eq!(
                msg.remote_app_link_launch_request()
                    .expect("app link")
                    .app_link
                    .as_deref(),
                Some("https://www.youtube.com")
            );
            assert!(matches!(results(out).as_slice(), [(1, Ok(Reply::Sent))]));
        }

        /// Ported from androidtvremote2 0.3.3, tests/test_androidtv_remote.py::test_send_launch_app_command_prefixes_only_app_ids
        #[test]
        fn send_launch_app_command_prefixes_only_app_ids() {
            let cases = [
                ("org.xbmc.kodi", "market://launch?id=org.xbmc.kodi"),
                (
                    "com.google.android.youtube.tv",
                    "market://launch?id=com.google.android.youtube.tv",
                ),
                ("https://www.youtube.com", "https://www.youtube.com"),
                ("https://app.primevideo.com", "https://app.primevideo.com"),
                ("netflix://", "netflix://"),
                (
                    "market://launch?id=org.xbmc.kodi",
                    "market://launch?id=org.xbmc.kodi",
                ),
                // A scheme starts with a letter; a colon alone does not make one.
                ("1app:x", "market://launch?id=1app:x"),
                (":x", "market://launch?id=:x"),
            ];
            for (source, expected) in cases {
                let now = t0();
                let mut m = ready(now);
                let out = request(&mut m, 1, Request::LaunchApp(source.into()), now);
                let [msg] = sent(&out).try_into().expect("one message");
                assert_eq!(
                    msg.remote_app_link_launch_request()
                        .expect("app link")
                        .app_link
                        .as_deref(),
                    Some(expected),
                    "{source}"
                );
            }
        }

        #[test]
        fn scheme_characters_follow_urlparse() {
            assert_eq!(app_link("vnd.youtube:abc"), "vnd.youtube:abc");
            assert_eq!(app_link("a+b-c.d:x"), "a+b-c.d:x");
            assert_eq!(app_link("a_b:x"), "market://launch?id=a_b:x");
            assert_eq!(app_link(""), "market://launch?id=");
        }

        /// The request `launch` makes, as sent.
        fn launched(launch: AppLaunch) -> (Vec<Output>, RemoteAppLinkLaunchRequest) {
            let now = t0();
            let mut m = ready(now);
            let out = request(&mut m, 1, Request::LaunchAppWith(launch), now);
            let [msg] = sent(&out).try_into().expect("one message");
            let sent = msg.remote_app_link_launch_request().expect("app link");
            (out, sent)
        }

        /// Design D21: only the fields asked for are sent, the link as D9 makes it.
        #[test]
        fn the_full_request_sends_only_the_fields_asked_for() {
            let yt = "https://www.youtube.com/watch?v=abc";
            let pkg = "com.google.android.youtube.tv";
            let cases = [
                (
                    AppLaunch::new(yt),
                    RemoteAppLinkLaunchRequest {
                        app_link: Some(yt.into()),
                        ..Default::default()
                    },
                ),
                (
                    AppLaunch {
                        package: Some(pkg.into()),
                        ..AppLaunch::new(yt)
                    },
                    RemoteAppLinkLaunchRequest {
                        app_link: Some(yt.into()),
                        package_name: Some(pkg.into()),
                        ..Default::default()
                    },
                ),
                (
                    AppLaunch {
                        start_playback: true,
                        ..AppLaunch::new(yt)
                    },
                    RemoteAppLinkLaunchRequest {
                        app_link: Some(yt.into()),
                        start_playback: Some(true),
                        ..Default::default()
                    },
                ),
                (
                    AppLaunch {
                        package: Some(pkg.into()),
                        redirect_to_play_store: true,
                        start_playback: true,
                        link: pkg.into(),
                    },
                    RemoteAppLinkLaunchRequest {
                        app_link: Some(format!("market://launch?id={pkg}")),
                        package_name: Some(pkg.into()),
                        redirect_to_play_store: Some(true),
                        start_playback: Some(true),
                    },
                ),
            ];
            for (launch, expected) in cases {
                let (out, sent) = launched(launch.clone());
                assert_eq!(sent, expected, "{launch:?}");
                assert!(
                    matches!(results(out).as_slice(), [(1, Ok(Reply::Sent))]),
                    "{launch:?}"
                );
            }
        }

        /// The frame of the full request: field 90 of the client's message with the four fields
        /// in order, the flags as varint 1; a flag not asked for has no bytes at all.
        #[test]
        fn the_full_request_has_the_bytes_of_the_definition() {
            let now = t0();
            let mut m = ready(now);
            let launch = AppLaunch {
                link: "a:b".into(),
                package: Some("p.q".into()),
                redirect_to_play_store: true,
                start_playback: true,
            };
            let out = request(&mut m, 1, Request::LaunchAppWith(launch), now);
            let Some(Output::Send { frame, kind }) = out.first() else {
                panic!("sent: {out:?}");
            };
            assert_eq!(*kind, "app_link_launch_request");
            #[rustfmt::skip]
            let inner = [
                0x0a, 3, b'a', b':', b'b',  // 1 app_link
                0x12, 3, b'p', b'.', b'q',  // 2 package_name
                0x18, 1,                    // 3 redirect_to_play_store
                0x20, 1,                    // 4 start_playback
            ];
            let mut expected = vec![17, 0xd2, 0x05, 14]; // length, field 90, its length
            expected.extend_from_slice(&inner);
            assert_eq!(frame.as_ref(), expected.as_slice());

            let mut m = ready(now);
            let out = request(
                &mut m,
                1,
                Request::LaunchAppWith(AppLaunch::new("a:b")),
                now,
            );
            let Some(Output::Send { frame, .. }) = out.first() else {
                panic!("sent: {out:?}");
            };
            assert_eq!(
                frame.as_ref(),
                [8, 0xd2, 0x05, 5, 0x0a, 3, b'a', b':', b'b']
            );
        }

        /// A launch without the other fields is byte for byte what `LaunchApp` sends.
        #[test]
        fn a_launch_without_options_is_the_plain_request() {
            for source in ["org.xbmc.kodi", "netflix://", "https://www.youtube.com", ""] {
                let now = t0();
                let mut plain = ready(now);
                let mut full = ready(now);
                let a = request(&mut plain, 1, Request::LaunchApp(source.into()), now);
                let b = request(
                    &mut full,
                    1,
                    Request::LaunchAppWith(AppLaunch::new(source)),
                    now,
                );
                let frame = |out: &[Output]| match out.first() {
                    Some(Output::Send { frame, .. }) => frame.clone(),
                    other => panic!("sent: {other:?}"),
                };
                assert_eq!(frame(&a), frame(&b), "{source}");
            }
        }
    }

    // --- 4.5: voice, ported from test_remote.py and test_voice_stream.py ------------------

    /// Ported from androidtvremote2 0.3.3, tests/test_remote.py::test_start_voice_sends_search_then_voice_begin
    #[test]
    fn start_voice_sends_search_then_voice_begin() {
        let now = t0();
        let mut m = ready(now);
        let start = request(&mut m, 1, start_legacy(secs(1)), now);
        let [search] = sent(&start).try_into().expect("one message");
        let search = search.remote_key_inject().expect("key inject");
        assert_eq!(search.key_code, Some(RemoteKeyCode::KeycodeSearch as i32));
        assert_eq!(search.direction, Some(Direction::Short as i32));
        assert_eq!(m.deadline(), Some(now + secs(1)));

        let begun = m.handle(frame(&voice_begin_msg(77)), now);
        let [begin] = sent(&begun).try_into().expect("one message");
        assert_eq!(
            begin.remote_voice_begin().expect("voice begin"),
            RemoteVoiceBegin {
                session_id: Some(77),
                ..Default::default()
            },
            "the legacy mode sends no audio configuration"
        );
        assert_eq!(
            events(&begun),
            [Event::Voice(VoiceEvent::Began {
                session: 77,
                apps: vec!["com.google.android.katniss".into()]
            })]
        );
        assert!(matches!(
            results(begun).as_slice(),
            [(1, Ok(Reply::VoiceStarted(77)))]
        ));
        assert_eq!(m.voice_session(), Some(77));
    }

    #[test]
    fn voice_begin_carries_the_audio_configuration() {
        let now = t0();
        let mut m = ready(now);
        let config = VoiceConfig::Raw(RawConfig::new(24_000, 320).expect("valid"));
        let assist: KeyCode = "ASSIST".parse().expect("a key");
        let start = VoiceStart {
            trigger: VoiceTrigger::Key(assist),
            config,
            timeout: secs(1),
        };
        let out = request(&mut m, 1, Request::StartVoice(start), now);
        let [key] = sent(&out).try_into().expect("one message");
        assert_eq!(key.remote_key_inject().expect("key").key_code, Some(219));
        let begun = m.handle(frame(&voice_begin_msg(2)), now);
        let [begin] = sent(&begun).try_into().expect("one message");
        let begin = begin.remote_voice_begin().expect("voice begin");
        assert_eq!(
            (
                begin.session_id,
                begin.sample_rate,
                begin.channel_config,
                begin.audio_format
            ),
            (Some(2), Some(24_000), Some(16), Some(2))
        );
    }

    /// Ported from androidtvremote2 0.3.3, tests/test_remote.py::test_start_voice_times_out_without_a_response
    #[test]
    fn start_voice_times_out_without_a_response() {
        let now = t0();
        let mut m = ready(now);
        let limit = Duration::from_millis(10);
        request(&mut m, 1, start(limit), now);
        let out = m.handle(Input::Tick, now + limit);
        assert!(sent(&out).is_empty());
        let error = only_error(out, 1);
        assert!(matches!(error, Error::RequestTimedOut(d, _) if d == limit));
        // The failed attempt leaves no session behind, and the session stays up.
        assert_eq!(m.voice_session(), None);
        assert!(m.is_ready());
        open_voice(&mut m, 77, now + limit);
    }

    /// Ported from androidtvremote2 0.3.3, tests/test_remote.py::test_start_voice_rejects_a_second_session
    #[test]
    fn start_voice_rejects_a_second_session() {
        let now = t0();
        let mut m = ready(now);
        open_voice(&mut m, 77, now);
        let out = request(&mut m, 2, start(secs(1)), now);
        assert!(sent(&out).is_empty());
        assert!(matches!(
            results(out).as_slice(),
            [(2, Err(Error::VoiceBusy))]
        ));
        assert_eq!(m.voice_session(), Some(77));

        request(&mut m, 3, Request::EndVoice { session: 77 }, now);
        open_voice(&mut m, 78, now);
    }

    /// Ported from androidtvremote2 0.3.3, tests/test_remote.py::test_start_voice_rejects_a_concurrent_session
    #[test]
    fn start_voice_rejects_a_concurrent_session() {
        let now = t0();
        let mut m = ready(now);
        request(&mut m, 1, start(secs(1)), now);
        let out = request(&mut m, 2, start(secs(1)), now);
        assert!(sent(&out).is_empty());
        assert!(matches!(
            results(out).as_slice(),
            [(2, Err(Error::VoiceBusy))]
        ));
        let begun = m.handle(frame(&voice_begin_msg(5)), now);
        assert!(matches!(
            results(begun).as_slice(),
            [(1, Ok(Reply::VoiceStarted(5)))]
        ));
    }

    /// Ported from androidtvremote2 0.3.3, tests/test_remote.py::test_losing_the_connection_clears_the_voice_session
    #[test]
    fn losing_the_connection_clears_the_voice_session() {
        let now = t0();
        let mut m = ready(now);
        open_voice(&mut m, 77, now);
        m.handle(Input::ConnectionEnded(Error::ConnectionClosed), now);
        assert_eq!(m.voice_session(), None);
        let out = audio(&mut m, 77, 100, now);
        assert!(sent(&out).is_empty());
        assert!(matches!(results(out).as_slice(), [(2, Err(_))]));
        let out = request(&mut m, 3, start(secs(1)), now);
        assert!(sent(&out).is_empty());
        assert!(matches!(results(out).as_slice(), [(3, Err(_))]));
    }

    #[test]
    fn losing_the_connection_fails_a_waiting_start() {
        let now = t0();
        let mut m = ready(now);
        request(&mut m, 1, start(secs(1)), now);
        let out = m.handle(Input::ConnectionEnded(Error::ConnectionClosed), now);
        assert!(matches!(
            out.as_slice(),
            [Output::Result(1, Err(_)), Output::Close(_)]
        ));
    }

    /// Ported from androidtvremote2 0.3.3, tests/test_remote.py::test_end_voice_sends_the_end_message
    #[test]
    fn end_voice_sends_the_end_message() {
        let now = t0();
        let mut m = ready(now);
        open_voice(&mut m, 77, now);
        let out = request(&mut m, 2, Request::EndVoice { session: 77 }, now);
        let [end] = sent(&out).try_into().expect("one message");
        assert_eq!(
            end.remote_voice_end().expect("voice end").session_id,
            Some(77)
        );
        assert_eq!(m.voice_session(), None);
    }

    /// Ported from androidtvremote2 0.3.3, tests/test_remote.py::test_voice_chunks_are_split_and_padded
    ///
    /// In the legacy mode.
    #[test]
    fn voice_chunks_are_split_and_padded() {
        let (min, max) = (voice::MIN_PAYLOAD, voice::MAX_PAYLOAD);
        let cases: [(usize, &[usize]); 7] = [
            (0, &[]),
            (100, &[min]),
            (min, &[min]),
            (max, &[max]),
            (max + 1, &[max, min]),
            (2 * max, &[max, max]),
            (80_000, &[max, max, max, 18_560]),
        ];
        for (size, expected) in cases {
            let now = t0();
            let mut m = ready(now);
            open_legacy_voice(&mut m, 77, now);
            let out = audio(&mut m, 77, size, now);
            let payloads: Vec<Vec<u8>> = legacy_payloads(&out)
                .into_iter()
                .map(|payload| payload.samples)
                .collect();
            let sizes: Vec<usize> = payloads.iter().map(Vec::len).collect();
            assert_eq!(sizes, expected, "{size}");
            assert!(payloads.iter().all(|p| (min..=max).contains(&p.len())));
            // The audio itself is kept; only trailing zero bytes are added.
            let joined: Vec<u8> = payloads.concat();
            let end = joined.iter().rposition(|&b| b != 0).map_or(0, |i| i + 1);
            assert_eq!(&joined[..end], vec![b'a'; size].as_slice());
            assert!(matches!(results(out).as_slice(), [(2, Ok(Reply::Sent))]));
        }
    }

    /// Ported from androidtvremote2 0.3.3, tests/test_remote.py::test_voice_chunk_payloads_carry_the_session_id
    ///
    /// In the legacy mode; raw audio carries no session identifier.
    #[test]
    fn voice_chunk_payloads_carry_the_session_id() {
        let now = t0();
        let mut m = ready(now);
        open_legacy_voice(&mut m, 12, now);
        let out = audio(&mut m, 12, 2 * voice::MAX_PAYLOAD, now);
        let ids: Vec<i32> = legacy_payloads(&out)
            .into_iter()
            .map(|payload| payload.session_id)
            .collect();
        assert_eq!(ids, [12, 12]);
    }

    #[test]
    fn raw_audio_is_sent_in_chunks_of_200_bytes_and_the_rest_before_the_end() {
        let now = t0();
        let mut m = ready(now);
        open_voice(&mut m, 12, now);
        let out = audio(&mut m, 12, 1_050, now);
        let sizes: Vec<usize> = raw_payloads(&out).iter().map(Vec::len).collect();
        assert_eq!(sizes, [200; 5]);
        assert!(
            raw_payloads(&out)
                .iter()
                .all(|p| p.iter().all(|&b| b == b'a'))
        );
        assert!(matches!(results(out).as_slice(), [(2, Ok(Reply::Sent))]));
        let out = request(&mut m, 3, Request::EndVoice { session: 12 }, now);
        let messages = sent(&out);
        assert_eq!(messages.len(), 2);
        assert_eq!(
            messages[0].remote_voice_payload().as_deref(),
            Some(&[b'a'; 50][..])
        );
        assert_eq!(
            messages[1].remote_voice_end().and_then(|e| e.session_id),
            Some(12)
        );
    }

    #[test]
    fn audio_for_another_session_is_refused() {
        let now = t0();
        let mut m = ready(now);
        open_voice(&mut m, 12, now);
        let out = audio(&mut m, 13, 100, now);
        assert!(sent(&out).is_empty());
        let error = only_error(out, 2);
        assert!(matches!(error, Error::NoVoiceSession(13)));
        assert_eq!(error.kind(), ErrorKind::InvalidRequest);
    }

    /// The parent ignores a request it did not ask for (`test_unexpected_voice_begin_is_ignored`);
    /// here it is declined with "voice end" (design D6).
    #[test]
    fn a_voice_session_nobody_started_is_declined() {
        let now = t0();
        let mut m = ready(now);
        let out = m.handle(frame(&voice_begin_msg(3)), now);
        let [end] = sent(&out).try_into().expect("one message");
        assert_eq!(end.remote_voice_end().and_then(|e| e.session_id), Some(3));
        assert_eq!(
            events(&out),
            [Event::Voice(VoiceEvent::Declined {
                session: 3,
                apps: vec!["com.google.android.katniss".into()]
            })]
        );
        assert_eq!(m.voice_session(), None);
        assert!(m.is_ready());
        // The TV rejects 0 in "voice end": a request for 0 is not answered.
        let out = m.handle(frame(&voice_begin_msg(0)), now);
        assert!(sent(&out).is_empty());
    }

    #[test]
    fn a_second_request_while_a_session_is_open_is_not_answered() {
        let now = t0();
        let mut m = ready(now);
        open_voice(&mut m, 4, now);
        let out = m.handle(frame(&voice_begin_msg(5)), now);
        assert!(sent(&out).is_empty());
        assert!(matches!(
            events(&out).as_slice(),
            [Event::Voice(VoiceEvent::Ignored { session: 5, .. })]
        ));
        assert_eq!(m.voice_session(), Some(4));
    }

    #[test]
    fn the_tv_ends_the_session_and_no_audio_or_end_follows() {
        let now = t0();
        let mut m = ready(now);
        open_voice(&mut m, 4, now);
        audio(&mut m, 4, 150, now);
        // Another session's end changes nothing.
        let out = m.handle(frame(&voice_end_by_tv(9)), now);
        assert!(out.is_empty());
        assert_eq!(m.voice_session(), Some(4));
        let out = m.handle(frame(&voice_end_by_tv(4)), now);
        assert!(sent(&out).is_empty(), "no voice end in reply");
        assert_eq!(
            events(&out),
            [Event::Voice(VoiceEvent::EndedByTv { session: 4 })]
        );
        assert_eq!(m.voice_session(), None);
        let out = audio(&mut m, 4, 200, now);
        assert!(sent(&out).is_empty());
        assert!(matches!(
            results(out).as_slice(),
            [(2, Err(Error::NoVoiceSession(4)))]
        ));
        let out = request(&mut m, 3, Request::EndVoice { session: 4 }, now);
        assert!(sent(&out).is_empty());
        assert!(matches!(results(out).as_slice(), [(3, Ok(Reply::Sent))]));
        // A new session can start.
        open_voice(&mut m, 5, now);
    }

    #[test]
    fn an_undecodable_end_of_the_tv_is_ignored() {
        let now = t0();
        let mut m = ready(now);
        open_voice(&mut m, 4, now);
        // Field 31 with two bytes that are not a "voice end": the whole message cannot be read.
        let msg = Bytes::from_static(&[0xfa, 0x01, 0x02, 0xff, 0xff]);
        assert!(m.handle(Input::Frame(msg), now).is_empty());
        assert_eq!(m.voice_session(), Some(4));
    }

    /// A ready machine that asked for push-to-talk from a TV that offers it.
    fn ready_with_push_to_talk(now: Instant) -> SessionMachine {
        let opts = Options {
            ptt: true,
            ..Options::default()
        };
        let mut m = configured(opts, (ALL | Features::PTT_ASSISTANT).0, now);
        m.handle(frame(&start_msg(true)), now);
        settle(&mut m, now);
        assert!(
            m.active()
                .contains(Features::PTT_ASSISTANT | Features::VOICE)
        );
        m
    }

    #[test]
    fn push_to_talk_begins_a_negative_session_without_a_key() {
        let now = t0();
        let mut m = ready_with_push_to_talk(now);
        let out = request(&mut m, 1, push_to_talk(VoiceConfig::default()), now);
        let [begin] = sent(&out).try_into().expect("one message");
        let begin = begin.remote_voice_begin().expect("voice begin");
        assert_eq!(
            (begin.session_id, begin.sample_rate),
            (Some(-1), Some(16_000))
        );
        assert!(matches!(
            results(out).as_slice(),
            [(1, Ok(Reply::VoiceStarted(-1)))]
        ));
        assert_eq!(m.voice_session(), Some(-1));
        request(&mut m, 2, Request::EndVoice { session: -1 }, now);
        let out = request(&mut m, 3, push_to_talk(VoiceConfig::default()), now);
        assert!(matches!(
            results(out).as_slice(),
            [(3, Ok(Reply::VoiceStarted(-2)))]
        ));
    }

    #[test]
    fn error_8_ends_push_to_talk_and_keeps_the_connection() {
        let now = t0();
        let mut m = ready_with_push_to_talk(now);
        request(&mut m, 1, push_to_talk(VoiceConfig::default()), now);
        let out = m.handle(
            frame(&tv_error(RemoteErrorCode::VoiceSessionRejected, None)),
            now,
        );
        assert_eq!(
            events(&out),
            [Event::Voice(VoiceEvent::Rejected { session: -1 })]
        );
        assert!(close_reason(out).is_none());
        assert!(m.is_ready());
        assert_eq!(m.voice_session(), None);
        // Without a push-to-talk session, the code is reported as an error.
        let out = m.handle(
            frame(&tv_error(RemoteErrorCode::VoiceSessionRejected, None)),
            now,
        );
        assert!(matches!(
            events(&out).as_slice(),
            [Event::TvError(TvError { code: 8, .. })]
        ));
    }

    #[test]
    fn push_to_talk_needs_the_feature_and_a_rate_that_divides_16000() {
        let now = t0();
        // Offered, but not asked for.
        let mut m = configured(options(true, true), (ALL | Features::PTT_ASSISTANT).0, now);
        m.handle(frame(&start_msg(true)), now);
        let out = request(&mut m, 1, push_to_talk(VoiceConfig::default()), now);
        assert!(sent(&out).is_empty());
        assert!(matches!(
            results(out).as_slice(),
            [(1, Err(Error::PushToTalkNotGranted))]
        ));
        // Asked for, but not offered: not asked for at all, nor granted.
        let opts = Options {
            ptt: true,
            ..Options::default()
        };
        let mut m = configured(opts, ALL.0, now);
        let out = m.handle(frame(&start_msg(true)), now);
        assert!(!m.active().contains(Features::PTT_ASSISTANT));
        assert!(sent(&out).is_empty());
        let out = request(&mut m, 1, push_to_talk(VoiceConfig::default()), now);
        assert!(matches!(
            results(out).as_slice(),
            [(1, Err(Error::PushToTalkNotGranted))]
        ));
        let mut m = ready_with_push_to_talk(now);
        let wide = VoiceConfig::Raw(RawConfig::new(24_000, 200).expect("valid"));
        let out = request(&mut m, 1, push_to_talk(wide), now);
        assert!(sent(&out).is_empty());
        assert!(matches!(
            results(out).as_slice(),
            [(1, Err(Error::InvalidVoiceConfig(_)))]
        ));
    }

    #[test]
    fn push_to_talk_is_asked_for_only_when_the_tv_offers_it() {
        let now = t0();
        let opts = Options {
            ptt: true,
            voice: false,
            ..Options::default()
        };
        let mut m = SessionMachine::new(opts, now);
        let out = m.handle(frame(&configure_msg(ALL.0)), now);
        let [reply] = sent(&out).try_into().expect("one reply");
        let asked = Features::from_bits(reply.remote_configure().expect("configure").features());
        assert!(
            asked.contains(Features::VOICE),
            "push-to-talk asks for voice"
        );
        assert!(!asked.contains(Features::PTT_ASSISTANT));
    }

    #[test]
    fn the_ready_report_holds_the_voice_codecs_and_the_service_version() {
        let now = t0();
        let mut m = SessionMachine::new(Options::default(), now);
        let mut configure = configure_msg(ALL.0);
        if let Some(FromTv::RemoteConfigure(c)) = configure.message_type.as_mut() {
            c.supported_voice_codecs = vec![RemoteVoiceCodec::Lc3 as i32];
            if let Some(info) = c.device_info.as_mut() {
                info.app_version = Some("7.1.1035172387".into());
            }
        }
        m.handle(frame(&configure), now);
        m.handle(frame(&start_msg(true)), now);
        let out = settle(&mut m, now);
        let Some(Report::Ready(ready)) = reports(&out).into_iter().next() else {
            panic!("ready first");
        };
        assert_eq!(ready.voice_codecs, [1]);
        assert_eq!(codec_name(1), "LC3");
        assert_eq!(codec_name(5), "codec 5");
        assert_eq!(ready.device.software_version, "7.1.1035172387");
    }

    /// The device information of a ready session, for a configuration whose device information
    /// `change` adjusted.
    fn device_with(change: impl FnOnce(&mut RemoteDeviceInfo)) -> DeviceInfo {
        let now = t0();
        let mut m = SessionMachine::new(Options::default(), now);
        let mut configure = configure_msg(ALL.0);
        if let Some(FromTv::RemoteConfigure(c)) = configure.message_type.as_mut()
            && let Some(info) = c.device_info.as_mut()
        {
            change(info);
        }
        m.handle(frame(&configure), now);
        m.handle(frame(&start_msg(true)), now);
        let out = settle(&mut m, now);
        let Some(Report::Ready(ready)) = reports(&out).into_iter().next() else {
            panic!("ready first");
        };
        ready.device
    }

    #[test]
    fn the_android_version_of_the_tv_is_kept() {
        let device = device_with(|info| info.os_version = Some("12".into()));
        assert_eq!(device.os_version, "12");
        assert_eq!(
            device.software_version, "1.2.3",
            "the service version unchanged"
        );
        let device = device_with(|info| {
            info.os = Some(Os::Android.into());
            info.os_version = Some("14".into());
        });
        assert_eq!(device.os_version, "14");
    }

    #[test]
    fn the_android_version_is_empty_when_the_tv_leaves_it_out() {
        assert_eq!(device_with(|_| {}).os_version, "");
        assert_eq!(
            device_with(|info| info.os = Some(Os::Android.into())).os_version,
            ""
        );
    }

    #[test]
    fn another_operating_system_gives_no_android_version() {
        let device = device_with(|info| {
            info.os = Some(Os::Ios.into());
            info.os_version = Some("17".into());
        });
        assert_eq!(device.os_version, "");
    }

    #[test]
    fn features_are_named_with_push_to_talk() {
        assert_eq!(
            format!("{:?}", Features::from_bits(0x27f)),
            "ping key ime voice ptt_assistant power volume app_link"
        );
        assert_eq!(
            format!("{:?}", Features::from_bits(0xf00 | 1 << 20)),
            "gamepad app_link audio_devices find_my_remote +0x100000"
        );
    }

    /// Ported from androidtvremote2 0.3.3, tests/test_voice_stream.py::test_send_chunk_forwards_to_the_protocol
    ///
    /// In the legacy mode.
    #[test]
    fn send_chunk_forwards_to_the_protocol() {
        let now = t0();
        let mut m = ready(now);
        open_legacy_voice(&mut m, 42, now);
        let out = audio(&mut m, 42, voice::MIN_PAYLOAD, now);
        let [payload] = legacy_payloads(&out).try_into().expect("one message");
        assert_eq!(payload.session_id, 42);
        assert_eq!(payload.samples, vec![b'a'; voice::MIN_PAYLOAD]);
        assert!(matches!(results(out).as_slice(), [(2, Ok(Reply::Sent))]));
    }

    /// Ported from androidtvremote2 0.3.3, tests/test_voice_stream.py::test_end_sends_voice_end_once
    #[test]
    fn end_sends_voice_end_once() {
        let now = t0();
        let mut m = ready(now);
        open_voice(&mut m, 42, now);
        let first = request(&mut m, 2, Request::EndVoice { session: 42 }, now);
        let second = request(&mut m, 3, Request::EndVoice { session: 42 }, now);
        let [end] = sent(&first).try_into().expect("one message");
        assert_eq!(
            end.remote_voice_end().expect("voice end").session_id,
            Some(42)
        );
        assert!(sent(&second).is_empty());
        assert!(matches!(results(second).as_slice(), [(3, Ok(Reply::Sent))]));
    }

    /// Ported from androidtvremote2 0.3.3, tests/test_voice_stream.py::test_send_chunk_after_end_is_refused
    #[test]
    fn send_chunk_after_end_is_refused() {
        let now = t0();
        let mut m = ready(now);
        open_voice(&mut m, 42, now);
        request(&mut m, 3, Request::EndVoice { session: 42 }, now);
        let out = audio(&mut m, 42, voice::MIN_PAYLOAD, now);
        assert!(sent(&out).is_empty());
        assert!(matches!(
            results(out).as_slice(),
            [(2, Err(Error::NoVoiceSession(42)))]
        ));
    }

    // --- 4.6: properties -------------------------------------------------------------------

    mod properties {
        use super::*;
        use proptest::prelude::*;
        use std::collections::{HashMap, HashSet};

        #[derive(Debug, Clone)]
        enum Step {
            Frame(Vec<u8>),
            Message(Box<ServerMessage>),
            Request(Request),
            Advance(u64),
            Ended,
        }

        fn message() -> impl Strategy<Value = ServerMessage> {
            prop_oneof![
                1 => any::<i32>().prop_map(configure_msg),
                1 => Just(configure_msg(ALL.0)),
                1 => Just(set_active_msg()),
                1 => any::<bool>().prop_map(start_msg),
                4 => (-2..4i32).prop_map(voice_begin_msg),
                2 => (-2..4i32).prop_map(voice_end_by_tv),
                1 => (0..10i32).prop_map(|code| tv(FromTv::RemoteError(RemoteError {
                    code: Some(code),
                    message: None,
                }))),
                1 => any::<i32>().prop_map(|id| tv(FromTv::RemotePingRequest(RemotePingRequest {
                    id: Some(id),
                    uptime_millis: None,
                }))),
                2 => (
                    any::<i32>(),
                    any::<i32>(),
                    any::<bool>(),
                    proptest::option::of(0..3i32),
                    proptest::option::of(-1..4i32),
                )
                    .prop_map(|(level, max, muted, device_id, control)| {
                        tv(FromTv::RemoteSetVolumeLevel(RemoteVolumeState {
                            device_id,
                            volume_control: control,
                            volume_level: Some(level),
                            volume_max: Some(max),
                            volume_muted: Some(muted),
                            ..Default::default()
                        }))
                    }),
                2 => (proptest::option::of(-1..3i32), proptest::option::of((0..4i32, ".{0,4}")))
                    .prop_map(|(id, text)| start_input_msg(
                        search_field(id),
                        text.map(|(text_id, text)| extracted(text_id, &text)),
                    )),
                2 => (any::<bool>(), 0..6i32, ".{0,4}")
                    .prop_map(|(predicted, id, text)| text_changed_msg(predicted, extracted(id, &text))),
                1 => any::<bool>().prop_map(|show| tv(FromTv::RemoteImeVisibility(
                    RemoteImeShowRequest { show: Some(show), flags: None }
                ))),
            ]
        }

        fn config() -> impl Strategy<Value = VoiceConfig> {
            prop_oneof![
                Just(VoiceConfig::Legacy),
                (0..voice::SAMPLE_RATES.len(), 1..600usize).prop_map(|(rate, half)| {
                    VoiceConfig::Raw(
                        RawConfig::new(voice::SAMPLE_RATES[rate], half * 2).expect("valid"),
                    )
                }),
            ]
        }

        fn request() -> impl Strategy<Value = Request> {
            prop_oneof![
                1 => (0..300i32, 0..4i32).prop_map(|(key, direction)| Request::Key {
                    key: KeyCode::from(
                        RemoteKeyCode::try_from(key).unwrap_or(RemoteKeyCode::KeycodeHome)
                    ),
                    direction: Direction::try_from(direction).unwrap_or(Direction::Short),
                }),
                1 => ".{0,20}".prop_map(Request::LaunchApp),
                1 => (
                    ".{0,20}",
                    proptest::option::of(".{0,10}"),
                    any::<bool>(),
                    any::<bool>(),
                )
                    .prop_map(|(link, package, redirect_to_play_store, start_playback)| {
                        Request::LaunchAppWith(AppLaunch {
                            link,
                            package,
                            redirect_to_play_store,
                            start_playback,
                        })
                    }),
                3 => (0..5_000u64, config(), any::<bool>()).prop_map(|(ms, config, ptt)| {
                    Request::StartVoice(VoiceStart {
                        trigger: if ptt {
                            VoiceTrigger::PushToTalk
                        } else {
                            VoiceTrigger::default()
                        },
                        config,
                        timeout: Duration::from_millis(ms),
                    })
                }),
                3 => (-2..4i32, 0..70_000usize).prop_map(|(session, len)| Request::VoiceAudio {
                    session,
                    audio: Bytes::from(vec![1u8; len]),
                }),
                1 => (-2..4i32).prop_map(|session| Request::EndVoice { session }),
                1 => (proptest::option::of(any::<u32>()), proptest::option::of(any::<bool>()))
                    .prop_map(|(level, muted)| Request::SetVolume { level, muted }),
                1 => prop_oneof![
                    Just(VolumeAdjustment::Raise),
                    Just(VolumeAdjustment::Lower),
                    Just(VolumeAdjustment::ToggleMute),
                ]
                .prop_map(Request::AdjustVolume),
                2 => ".{0,6}".prop_map(Request::SetText),
                1 => Just(Request::EditorAction),
                1 => ".{0,3}".prop_map(Request::TypeText),
                1 => Just(Request::ImeKey(KeyCode::from(RemoteKeyCode::KeycodeA))),
                1 => any::<bool>().prop_map(Request::ShowKeyboard),
            ]
        }

        fn step() -> impl Strategy<Value = Step> {
            prop_oneof![
                3 => proptest::collection::vec(any::<u8>(), 0..64).prop_map(Step::Frame),
                6 => message().prop_map(|msg| Step::Message(Box::new(msg))),
                6 => request().prop_map(Step::Request),
                3 => (0..3_000u64).prop_map(Step::Advance),
                1 => (0..20_000u64).prop_map(Step::Advance),
                1 => Just(Step::Ended),
            ]
        }

        proptest! {
            #![proptest_config(ProptestConfig::with_cases(512))]

            /// Arbitrary frames, requests and ticks never panic; there is at most one voice
            /// session; every raw payload is even and at most its chunk, every legacy payload has
            /// 8192 to 20480 bytes of samples for the open session; "voice end" is sent for the
            /// open session or to decline a request; nothing is sent for a session after the TV
            /// ended it; no deadline is later than 16 s after the last activity; a volume request is
            /// sent only after a volume report and names the output device of the last one; a
            /// text request is sent only with the input-method feature active; an edit of a field
            /// names the focused field's editor and replaces from 0; blind typing names no editor,
            /// no text id and no positions.
            #[test]
            fn the_session_machine_keeps_its_bounds(
                voice in proptest::bool::weighted(0.8),
                ime in proptest::bool::weighted(0.8),
                ptt in proptest::bool::weighted(0.5),
                negotiated in proptest::bool::weighted(0.7),
                steps in proptest::collection::vec(step(), 0..60),
            ) {
                // Most runs start ready, so that voice sessions are opened often.
                let prefix = [
                    Step::Message(Box::new(configure_msg((ALL | Features::PTT_ASSISTANT).0))),
                    Step::Message(Box::new(start_msg(true))),
                ];
                let prefix = if negotiated { &prefix[..] } else { &[] };
                let steps = prefix.iter().cloned().chain(steps);
                let start = t0();
                let mut now = start;
                let opts = Options { ptt, ..options(ime, voice) };
                let mut m = SessionMachine::new(opts, now);
                let mut last_activity = now;
                let mut open: Option<(i32, VoiceConfig)> = None;
                let mut starts: HashMap<RequestId, VoiceConfig> = HashMap::new();
                // The device of the last volume report, once there was one.
                let mut volume_device: Option<Option<i32>> = None;
                // The editor of the focused field, as reported.
                let mut editor: Option<i32> = None;
                for (id, step) in (0u64..).zip(steps) {
                    let input = match step {
                        Step::Frame(bytes) => {
                            last_activity = now;
                            Input::Frame(bytes.into())
                        }
                        Step::Message(msg) => {
                            last_activity = now;
                            frame(&msg)
                        }
                        Step::Request(request) => {
                            if let Request::StartVoice(start) = &request {
                                starts.insert(id, start.config);
                            }
                            Input::Request(id, request)
                        }
                        Step::Advance(ms) => {
                            now += Duration::from_millis(ms);
                            Input::Tick
                        }
                        Step::Ended => Input::ConnectionEnded(Error::ConnectionClosed),
                    };
                    let ended_before = m.has_ended();
                    let outputs = m.handle(input, now);
                    let mut declined = HashSet::new();
                    for output in &outputs {
                        match output {
                            Output::Report(Report::Event(Event::Voice(event))) => match event {
                                VoiceEvent::Declined { session, .. } => {
                                    declined.insert(*session);
                                }
                                VoiceEvent::EndedByTv { session }
                                | VoiceEvent::Rejected { session } => {
                                    prop_assert_eq!(open.map(|(s, _)| s), Some(*session));
                                    open = None;
                                }
                                _ => {}
                            },
                            Output::Result(request, Ok(Reply::VoiceStarted(session))) => {
                                prop_assert_eq!(open, None, "a second voice session");
                                open = Some((*session, starts[request]));
                            }
                            Output::Report(Report::Volume(volume)) => {
                                volume_device = Some(volume.device_id);
                            }
                            Output::Report(Report::TextField(field)) => {
                                editor = field.as_ref().map(|f| f.editor_id);
                            }
                            _ => {}
                        }
                    }
                    for output in &outputs {
                        match output {
                            Output::Send { kind, frame } => {
                                last_activity = now;
                                let msg = ClientMessage::decode_length_delimited(frame.clone())
                                    .expect("our own frames decode");
                                if let Some(body) = msg.remote_voice_payload() {
                                    prop_assert_eq!(*kind, "voice_payload");
                                    match open {
                                        Some((_, VoiceConfig::Raw(raw))) => {
                                            prop_assert!(body.len() % 2 == 0);
                                            prop_assert!(!body.is_empty() && body.len() <= raw.chunk());
                                        }
                                        Some((session, VoiceConfig::Legacy)) => {
                                            let payload = LegacyVoicePayload::decode(body.as_slice())
                                                .expect("a wrapper");
                                            prop_assert!((voice::MIN_PAYLOAD..=voice::MAX_PAYLOAD)
                                                .contains(&payload.samples.len()));
                                            prop_assert_eq!(payload.session_id, session);
                                        }
                                        None => prop_assert!(false, "audio without a session"),
                                    }
                                }
                                if let Some(set) = msg.remote_set_volume_level() {
                                    prop_assert_eq!(Some(set.device_id), volume_device);
                                    prop_assert!(set.volume_level.is_some() || set.volume_muted.is_some());
                                }
                                if let Some(batch) = msg.remote_ime_batch_edit() {
                                    prop_assert!(m.active().contains(Features::IME));
                                    prop_assert_eq!(batch.edits.len(), 1);
                                    let replace = match &batch.edits[0].edit {
                                        Some(Edit::ReplaceText(replace)) => Some(replace),
                                        _ => None,
                                    };
                                    if batch.editor_info_id.is_some() {
                                        // An edit of the focused field.
                                        prop_assert!(editor.is_some_and(|id| id != 0));
                                        prop_assert_eq!(batch.editor_info_id, editor);
                                        if let Some(replace) = replace {
                                            prop_assert_eq!(replace.start, Some(0));
                                            prop_assert!(replace.end.is_some_and(|end| end >= 0));
                                        }
                                    } else {
                                        // Typed blind: only the text.
                                        prop_assert!(replace.is_some_and(|r| r.start.is_none() && r.end.is_none()));
                                        prop_assert_eq!(batch.extracted_text_id, None);
                                    }
                                }
                                if msg.remote_ime_key_inject().is_some()
                                    || msg.remote_ime_show_request().is_some()
                                {
                                    prop_assert!(m.active().contains(Features::IME));
                                }
                                if let Some(adjust) = msg.remote_adjust_volume_level() {
                                    prop_assert_eq!(Some(adjust.device_id), volume_device);
                                    prop_assert!(adjust.adjustment.is_some());
                                }
                                if let Some(end) = msg.remote_voice_end()
                                    && !declined.contains(&end.session_id())
                                {
                                    prop_assert_eq!(Some(end.session_id()), open.map(|(s, _)| s));
                                    open = None;
                                }
                            }
                            Output::Close(_) => {
                                prop_assert!(!ended_before, "closed twice");
                                open = None;
                            }
                            _ => {}
                        }
                    }
                    prop_assert_eq!(m.voice_session(), open.map(|(s, _)| s));
                    if let Some(deadline) = m.deadline() {
                        prop_assert!(deadline <= last_activity + IDLE_TIMEOUT);
                    } else {
                        prop_assert!(m.has_ended());
                    }
                }
            }
        }
    }
}
