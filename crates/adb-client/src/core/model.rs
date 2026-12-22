//! What the queries of the TV's shell and the helper on the TV both report (design D1, D3 to D5
//! of the change adb-helper): an activity, the wakefulness, a playback state with its position,
//! the kind and the state of an input. Values only; the bounds of what comes from a TV are here.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use std::fmt;
use std::time::Duration;

/// The most characters of a text from the TV that are kept (a title, a subtitle, a label, the
/// name of a device). A longer one is cut.
pub const TEXT_MAX: usize = 200;

/// The most bytes of an identifier from the TV (a package, an activity, an input, the tag of a
/// media session). An entry with a longer one is dropped.
pub const IDENTIFIER_MAX: usize = 255;

/// The longest position in what plays: 24 h. A longer one is unknown: a live TV app was seen to
/// report the time of day in milliseconds since 1970 (design D4).
pub const POSITION_MAX: Duration = Duration::from_secs(24 * 60 * 60);

/// An activity of an app: its package and the full name of its class.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Component {
    package: String,
    activity: String,
}

impl Component {
    /// The activity `activity` of `package`. An activity that starts with `.` is completed with
    /// the package.
    ///
    /// `None` if one of them is empty, longer than [`IDENTIFIER_MAX`] or holds white space, a
    /// control character or a `/`.
    ///
    /// ```
    /// use adb_client::Component;
    ///
    /// let component = Component::new("com.example.tv", ".MainActivity").expect("an activity");
    /// assert_eq!(component.activity(), "com.example.tv.MainActivity");
    /// ```
    #[must_use]
    pub fn new(package: &str, activity: &str) -> Option<Self> {
        let activity = if activity.starts_with('.') {
            format!("{package}{activity}")
        } else {
            activity.to_owned()
        };
        (is_name(package) && is_name(&activity)).then(|| Self {
            package: package.to_owned(),
            activity,
        })
    }

    /// Reads `<package>/<activity>`, as Android prints an activity. `None` as for
    /// [`Component::new`], and without a `/`.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        let (package, activity) = text.split_once('/')?;
        Self::new(package, activity)
    }

    /// The package of the app.
    #[must_use]
    pub fn package(&self) -> &str {
        &self.package
    }

    /// The full name of the activity's class.
    #[must_use]
    pub fn activity(&self) -> &str {
        &self.activity
    }
}

/// `<package>/<activity>`, with the full name of the activity.
impl fmt::Display for Component {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{}", self.package, self.activity)
    }
}

/// Whether `text` can be the name of a package or a class, within the bound.
fn is_name(text: &str) -> bool {
    !text.is_empty()
        && text.len() <= IDENTIFIER_MAX
        && !text
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || c == '/')
}

/// Whether the TV is awake, as its power service names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Wakefulness {
    /// In use.
    Awake,
    /// The screensaver is shown.
    Dreaming,
    /// Going to sleep, or asleep with something still shown.
    Dozing,
    /// In standby.
    Asleep,
    /// The TV did not say, or in a word the crate does not know.
    Unknown,
}

impl Wakefulness {
    /// Reads the word Android prints; another one is [`Wakefulness::Unknown`].
    #[must_use]
    pub fn from_word(word: &str) -> Self {
        match word {
            "Awake" => Self::Awake,
            "Dreaming" => Self::Dreaming,
            "Dozing" => Self::Dozing,
            "Asleep" => Self::Asleep,
            _ => Self::Unknown,
        }
    }

    /// Whether the TV is in use: awake or showing its screensaver. A TV in standby still names
    /// the last app as the one in front, so show an app only while this is true (design D3).
    #[must_use]
    pub fn in_use(self) -> bool {
        matches!(self, Self::Awake | Self::Dreaming)
    }
}

/// The playback state of a media session, as Android's `PlaybackState` numbers it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum PlaybackState {
    /// 0: nothing was loaded yet, or nothing is loaded any more (Android's `NONE`).
    Idle,
    /// 1.
    Stopped,
    /// 2.
    Paused,
    /// 3.
    Playing,
    /// 4.
    FastForwarding,
    /// 5.
    Rewinding,
    /// 6.
    Buffering,
    /// 7.
    Error,
    /// 8.
    Connecting,
    /// 9.
    SkippingToPrevious,
    /// 10.
    SkippingToNext,
    /// 11.
    SkippingToQueueItem,
    /// A number the crate does not know.
    Other(u32),
}

impl PlaybackState {
    /// The state with Android's number `number`.
    #[must_use]
    pub fn from_number(number: u32) -> Self {
        match number {
            0 => Self::Idle,
            1 => Self::Stopped,
            2 => Self::Paused,
            3 => Self::Playing,
            4 => Self::FastForwarding,
            5 => Self::Rewinding,
            6 => Self::Buffering,
            7 => Self::Error,
            8 => Self::Connecting,
            9 => Self::SkippingToPrevious,
            10 => Self::SkippingToNext,
            11 => Self::SkippingToQueueItem,
            other => Self::Other(other),
        }
    }

    /// Android's number of the state.
    #[must_use]
    pub fn number(self) -> u32 {
        match self {
            Self::Idle => 0,
            Self::Stopped => 1,
            Self::Paused => 2,
            Self::Playing => 3,
            Self::FastForwarding => 4,
            Self::Rewinding => 5,
            Self::Buffering => 6,
            Self::Error => 7,
            Self::Connecting => 8,
            Self::SkippingToPrevious => 9,
            Self::SkippingToNext => 10,
            Self::SkippingToQueueItem => 11,
            Self::Other(number) => number,
        }
    }

    /// Whether the position moves on in this state: playing, fast forwarding and rewinding.
    #[must_use]
    pub fn advances(self) -> bool {
        matches!(self, Self::Playing | Self::FastForwarding | Self::Rewinding)
    }
}

/// The position in what plays: where the app set it, when, and how fast it moves on (design D4).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Position {
    set: Duration,
    updated: Option<Duration>,
    speed: f32,
}

impl Position {
    /// A position of `position` ms, set at the TV's time `updated` ms, that moves on with
    /// `speed`. A time that is not positive means that the app did not tell it.
    ///
    /// `None`, an unknown position, if `position` is negative (`-1` is Android's "unknown"),
    /// over [`POSITION_MAX`] or beyond the `duration` of what plays, where that is known, or if
    /// `speed` is not a number.
    #[must_use]
    pub fn from_millis(
        position: i64,
        updated: i64,
        speed: f32,
        duration: Option<Duration>,
    ) -> Option<Self> {
        let set = Duration::from_millis(u64::try_from(position).ok()?);
        let limit = duration.map_or(POSITION_MAX, |duration| duration.min(POSITION_MAX));
        (set <= limit && speed.is_finite()).then(|| Self {
            set,
            updated: u64::try_from(updated)
                .ok()
                .filter(|&updated| updated > 0)
                .map(Duration::from_millis),
            speed,
        })
    }

    /// The position as the app set it.
    #[must_use]
    pub fn as_set(&self) -> Duration {
        self.set
    }

    /// The TV's time since its start when the app set the position, if it told it.
    #[must_use]
    pub fn updated(&self) -> Option<Duration> {
        self.updated
    }

    /// How fast the position moves on while it plays: 1.0 is normal speed, a negative one goes
    /// back.
    #[must_use]
    pub fn speed(&self) -> f32 {
        self.speed
    }

    /// The position at the TV's time `clock`, in the playback state `state`: as it was set in a
    /// state that does not [advance](PlaybackState::advances) or when the app did not tell the
    /// time it set it; else `set + (clock − updated) × speed`, not before the beginning.
    ///
    /// `None` if it would be over [`POSITION_MAX`]: the app did not keep its state up to date.
    ///
    /// ```
    /// use std::time::Duration;
    ///
    /// use adb_client::{PlaybackState, Position};
    ///
    /// let position = Position::from_millis(60_000, 1_000_000, 1.0, None).expect("a position");
    /// let clock = Duration::from_millis(1_030_000);
    /// assert_eq!(position.at(PlaybackState::Playing, clock), Some(Duration::from_secs(90)));
    /// assert_eq!(position.at(PlaybackState::Paused, clock), Some(Duration::from_secs(60)));
    /// ```
    #[must_use]
    pub fn at(&self, state: PlaybackState, clock: Duration) -> Option<Duration> {
        let Some(updated) = self.updated.filter(|_| state.advances()) else {
            return Some(self.set);
        };
        // The app may set its state between the clock and the state being read.
        let since = clock.saturating_sub(updated);
        let now = self.set.as_secs_f64() + since.as_secs_f64() * f64::from(self.speed);
        if now > POSITION_MAX.as_secs_f64() {
            return None;
        }
        // Whole milliseconds, the unit of every value it is worked out from.
        let millis = (now.max(0.0) * 1000.0).round();
        Some(Duration::from_millis(millis as u64))
    }
}

/// What an input of the TV is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum InputKind {
    /// A tuner.
    Tuner,
    /// Composite video.
    Composite,
    /// S-Video.
    SVideo,
    /// SCART.
    Scart,
    /// Component video.
    Component,
    /// VGA.
    Vga,
    /// DVI.
    Dvi,
    /// An HDMI port.
    Hdmi,
    /// DisplayPort.
    DisplayPort,
    /// Another hardware input.
    OtherHardware,
    /// A device connected by HDMI-CEC, which has an input of its own next to that of its port.
    HdmiDevice,
    /// An input of an app: a preview or channel service, not a connector of the TV.
    App,
}

impl InputKind {
    /// The kind of a hardware device of the TV, by the number Android's `TvInputHardwareInfo`
    /// gives its type. A number the crate does not know is [`InputKind::OtherHardware`].
    #[must_use]
    pub fn from_hardware_type(number: u32) -> Self {
        match number {
            2 => Self::Tuner,
            3 => Self::Composite,
            4 => Self::SVideo,
            5 => Self::Scart,
            6 => Self::Component,
            7 => Self::Vga,
            8 => Self::Dvi,
            9 => Self::Hdmi,
            10 => Self::DisplayPort,
            _ => Self::OtherHardware,
        }
    }
}

/// The connection state of an input, as Android's `TvInputManager` numbers it.
///
/// TVs use it differently for a port with nothing plugged in: seen as disconnected on a Sony TV,
/// as standby on Hisense and Philips TVs. Only [`InputState::Connected`] says that something is
/// there (design D5).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum InputState {
    /// 0: connected.
    Connected,
    /// 1: connected and in standby, or nothing plugged in.
    Standby,
    /// 2: disconnected.
    Disconnected,
}

impl InputState {
    /// The state with Android's number `number`; `None` for another number.
    #[must_use]
    pub fn from_number(number: u32) -> Option<Self> {
        match number {
            0 => Some(Self::Connected),
            1 => Some(Self::Standby),
            2 => Some(Self::Disconnected),
            _ => None,
        }
    }
}

/// A text of the TV in a debug print: only its length, since titles, labels and the names of
/// devices are not logged (design D17).
pub(crate) struct Hidden<'a>(pub(crate) &'a Option<String>);

impl fmt::Debug for Hidden<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 {
            Some(text) => write!(f, "Some({} characters)", text.chars().count()),
            None => f.write_str("None"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn secs(secs: u64) -> Duration {
        Duration::from_secs(secs)
    }

    fn position(position: i64, updated: i64, speed: f32) -> Position {
        Position::from_millis(position, updated, speed, None).expect("a position")
    }

    #[test]
    fn the_tv_is_in_use_while_awake_or_dreaming() {
        for (word, wakefulness, in_use) in [
            ("Awake", Wakefulness::Awake, true),
            ("Dreaming", Wakefulness::Dreaming, true),
            ("Dozing", Wakefulness::Dozing, false),
            ("Asleep", Wakefulness::Asleep, false),
            ("Resting", Wakefulness::Unknown, false),
            ("", Wakefulness::Unknown, false),
        ] {
            assert_eq!(Wakefulness::from_word(word), wakefulness, "{word}");
            assert_eq!(wakefulness.in_use(), in_use, "{word}");
        }
    }

    #[test]
    fn a_position_is_advanced_by_the_clock_of_the_tv() {
        let at = |position: Position, clock| position.at(PlaybackState::Playing, clock);
        assert_eq!(
            at(position(60_000, 1_000_000, 1.0), secs(1030)),
            Some(secs(90))
        );
        assert_eq!(
            at(position(60_000, 1_000_000, 1.5), secs(1010)),
            Some(secs(75))
        );
        assert_eq!(
            position(60_000, 1_000_000, -2.0).at(PlaybackState::Rewinding, secs(1010)),
            Some(secs(40))
        );
        // Not before the beginning.
        assert_eq!(
            position(60_000, 1_000_000, -8.0).at(PlaybackState::Rewinding, secs(1010)),
            Some(secs(0))
        );
        // Set after the clock was read.
        assert_eq!(
            at(position(60_000, 1_000_000, 1.0), secs(999)),
            Some(secs(60))
        );
    }

    #[test]
    fn a_position_that_does_not_move_on_stays_as_it_was_set() {
        // Some apps keep the speed at 1.0 while paused.
        let set = position(60_000, 1_000_000, 1.0);
        for state in [
            PlaybackState::Idle,
            PlaybackState::Stopped,
            PlaybackState::Paused,
            PlaybackState::Buffering,
            PlaybackState::Error,
        ] {
            assert_eq!(set.at(state, secs(2000)), Some(secs(60)), "{state:?}");
        }
        // Without the time it was set, its age is not known.
        for updated in [0, -1] {
            let set = position(60_000, updated, 1.0);
            assert_eq!(set.updated(), None);
            assert_eq!(set.at(PlaybackState::Playing, secs(2000)), Some(secs(60)));
        }
    }

    #[test]
    fn a_position_out_of_its_bounds_is_unknown() {
        let day = 24 * 60 * 60 * 1000;
        let read = |position, duration| Position::from_millis(position, 1, 1.0, duration);
        assert_eq!(read(-1, None), None);
        assert_eq!(read(i64::MIN, None), None);
        assert_eq!(read(0, None).map(|p| p.as_set()), Some(secs(0)));
        assert_eq!(read(day, None).map(|p| p.as_set()), Some(POSITION_MAX));
        assert_eq!(read(day + 1, None), None);
        // The time of day in milliseconds since 1970, and the largest number.
        assert_eq!(read(1_800_000_000_000, None), None);
        assert_eq!(read(i64::MAX, None), None);
        // Not beyond a known duration, whose own length does not lift the limit.
        assert!(read(60_000, Some(secs(60))).is_some());
        assert_eq!(read(60_001, Some(secs(60))), None);
        assert_eq!(read(day + 1, Some(secs(1_000_000))), None);
        for speed in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            assert_eq!(Position::from_millis(1, 1, speed, None), None);
        }
    }

    #[test]
    fn a_position_that_advanced_beyond_24_hours_is_unknown() {
        let set = position(0, 1000, 1.0);
        let day = POSITION_MAX + secs(1);
        assert_eq!(set.at(PlaybackState::Playing, day), Some(POSITION_MAX));
        assert_eq!(set.at(PlaybackState::Playing, day + secs(1)), None);
        let fast = position(0, 1, f32::MAX);
        assert_eq!(fast.at(PlaybackState::Playing, Duration::MAX), None);
        let back = position(0, 1, f32::MIN);
        assert_eq!(
            back.at(PlaybackState::Playing, Duration::MAX),
            Some(secs(0))
        );
    }

    #[test]
    fn a_playback_state_keeps_its_number() {
        for number in 0..20 {
            assert_eq!(PlaybackState::from_number(number).number(), number);
        }
        assert_eq!(PlaybackState::from_number(3), PlaybackState::Playing);
        assert_eq!(PlaybackState::from_number(12), PlaybackState::Other(12));
    }

    #[test]
    fn a_component_has_the_full_name_of_its_activity() {
        let read = |text| Component::parse(text).map(|component| component.to_string());
        assert_eq!(
            read("com.example.tv/.ui.Main").as_deref(),
            Some("com.example.tv/com.example.tv.ui.Main")
        );
        assert_eq!(
            read("com.example.tv/org.example.Main$Inner").as_deref(),
            Some("com.example.tv/org.example.Main$Inner")
        );
        for text in [
            "",
            "com.example.tv",
            "/.Main",
            "com.example.tv/",
            "a/b/c",
            "a/b c",
        ] {
            assert_eq!(read(text), None, "{text:?}");
        }
    }

    #[test]
    fn a_component_is_within_the_bound_of_an_identifier() {
        let longest = "a".repeat(IDENTIFIER_MAX);
        assert!(Component::new(&longest, &longest).is_some());
        let longer = "a".repeat(IDENTIFIER_MAX + 1);
        assert_eq!(Component::new(&longer, "Main"), None);
        assert_eq!(Component::new("com.example.tv", &longer), None);
        // The completed name counts.
        assert_eq!(
            Component::new(&"a".repeat(200), &format!(".{}", "b".repeat(100))),
            None
        );
    }

    #[test]
    fn the_numbers_of_an_input_are_those_of_android() {
        for (number, kind) in [
            (1, InputKind::OtherHardware),
            (2, InputKind::Tuner),
            (3, InputKind::Composite),
            (4, InputKind::SVideo),
            (5, InputKind::Scart),
            (6, InputKind::Component),
            (7, InputKind::Vga),
            (8, InputKind::Dvi),
            (9, InputKind::Hdmi),
            (10, InputKind::DisplayPort),
            (11, InputKind::OtherHardware),
        ] {
            assert_eq!(InputKind::from_hardware_type(number), kind, "{number}");
        }
        assert_eq!(InputState::from_number(0), Some(InputState::Connected));
        assert_eq!(InputState::from_number(1), Some(InputState::Standby));
        assert_eq!(InputState::from_number(2), Some(InputState::Disconnected));
        assert_eq!(InputState::from_number(3), None);
    }

    #[test]
    fn a_hidden_text_shows_its_length_only() {
        assert_eq!(
            format!("{:?}", Hidden(&Some("Größe".to_owned()))),
            "Some(5 characters)"
        );
        assert_eq!(format!("{:?}", Hidden(&None)), "None");
    }
}
