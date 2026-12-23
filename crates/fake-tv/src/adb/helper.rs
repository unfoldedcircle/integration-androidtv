//! The simulated helper program (design D18 of the change adb-helper): what the ADB helper of
//! `tools/adb-helper` does on a TV, as far as its client can tell. It is written from the design
//! and from the examples of `tools/adb-helper/testdata/lines.txt`, and uses nothing of the
//! client's core but the helper's path, its dex and the command lines of its installation: the
//! two sides of the protocol are written twice.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.
//!
//! A test gives the device a helper with [`SimulatedAdb::set_helper`](super::SimulatedAdb::set_helper):
//!
//! ```
//! use std::time::Duration;
//!
//! use fake_tv::adb::helper::{HelperApp, HelperConfig, HelperSession, HelperStep};
//! use fake_tv::adb::{AdbConfig, SimulatedAdb};
//!
//! # async fn example() {
//! let adb = SimulatedAdb::start(AdbConfig::default()).await;
//! let mut song = HelperSession::playing("player", "com.example.music");
//! song.title = Some("A Title".to_owned());
//! adb.set_helper(HelperConfig {
//!     apps: vec![HelperApp::new("com.example.tv", "com.example.tv.Main", "Example TV")],
//!     // The song starts 200 ms after a client asked to watch.
//!     steps: vec![HelperStep::new(Duration::from_millis(200), song)],
//!     ..HelperConfig::default()
//! });
//! // From here on the client's `Helper::start` finds it.
//! # }
//! ```
//!
//! # What it does
//!
//! - **Its file.** The device answers the check, the removal of other versions and the removal of
//!   every version from its file store. The command that starts the helper runs it only when the
//!   file holds the dex the client embeds; with another file, or none, the process ends with exit
//!   code [`NOT_THE_DEX`] before its greeting.
//! - **Requests** are answered one at a time in their order: `ping`, `apps`, `image`, `inputs`,
//!   `foreground`, `watch`, `artwork` and `bye`, from what [`HelperConfig`] says the TV has. An
//!   image takes `data` lines of 6144 bytes; one over 128 KiB is `too-large`, and one without
//!   bytes is `failed`. Texts are cut to 200 characters and written as the TV has them, control
//!   characters included.
//! - **What its client would not take is not written**, as the helper filters it with the
//!   client's rule: an app whose package or activity is no name (empty, over 255 bytes, with a
//!   control character, white space or a `/`), an input or a session whose identifier or
//!   package is empty, over 255 bytes or holds a control character, artwork without a byte, and
//!   an address with a control character are left out; such an app in front is told as none,
//!   with both names empty.
//! - **Events** after a `watch`: the current state behind its answer, then changes. The media
//!   sessions are the first 8 of the TV, each read at most once in 250 ms and told only when it
//!   says something new; the app in front is checked once a second. The helper writes an event
//!   only when the client has taken what it wrote before: a client that does not read gets the
//!   newest state when it reads again. That is sooner than on a TV, where the helper is
//!   expected to wait in its write only when the pipe to the TV's ADB service (64 KiB) and that
//!   service's buffer are full, so a client that reads again first gets what filled them. It is
//!   inferred from how Android works and was not seen on a device.
//! - **Its end**: exit code 0 after `bye`, at the end of standard input and after 90 s without a
//!   line; 70 for a line it cannot answer. When the client or the connection closes the command,
//!   the process is killed. The helper's exit when Android's system process is gone (69) is not
//!   played by itself: [`HelperFault::ExitBeforeGreeting`] and [`HelperFault::ExitAfterLines`]
//!   take any code.
//! - **Faults**: [`HelperFault`].
//!
//! What the client wrote is in [`AdbRecord::helper_lines`](super::AdbRecord::helper_lines), and
//! a line the protocol does not allow in [`AdbRecord::violations`](super::AdbRecord::violations).
//!
//! The simulated TV draws nothing: an image is the bytes the test gives, and their size in pixels
//! is what the test says.

use std::collections::{HashSet, VecDeque};
use std::fmt::Write as _;
use std::time::Duration;

use sha2::{Digest, Sha256};
use tokio::time::Instant;

#[cfg(test)]
mod tests;

/// The exit code of the helper's command when its file does not hold the dex. What a TV's
/// `app_process` ends with for a file that is not one is not known from a TV.
pub const NOT_THE_DEX: u8 = 1;

/// The exit code for a line of the client the helper cannot answer.
const GARBLED: u8 = 70;
/// The most bytes of a line, with its end.
const LINE_MAX: usize = 16 * 1024;
/// The most characters of a text.
const TEXT_MAX: usize = 200;
/// The most bytes of an identifier.
const IDENTIFIER_MAX: usize = 255;
/// The most bytes of an address once it is encoded.
const ADDRESS_MAX: usize = 2048;
/// The most apps and inputs in one answer.
const APPS_MAX: usize = 512;
const INPUTS_MAX: usize = 64;
/// The most sessions the helper reports.
const SESSIONS_MAX: usize = 8;
/// The most bytes of an image.
const IMAGE_MAX: usize = 128 * 1024;
/// The bytes of an image in one `data` line.
const DATA_BYTES: usize = 6144;
/// The time between two reads of one session.
const MEDIA_INTERVAL: Duration = Duration::from_millis(250);
/// The time between two checks of the app in front.
const FRONT_INTERVAL: Duration = Duration::from_secs(1);
/// The longest time without a line of the client.
const HEARD_LIMIT: Duration = Duration::from_secs(90);
/// The first API level that tells which session gets the media keys.
const BUTTON_SDK: u32 = 33;

/// What a helper can do, in the order of its greeting.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HelperCapability {
    /// The launcher's apps with their names.
    Apps,
    /// Banners and icons.
    Images,
    /// The TV's inputs with their labels.
    Inputs,
    /// The app in front.
    Foreground,
    /// The media sessions.
    Media,
    /// The artwork of the media sessions.
    Artwork,
}

impl HelperCapability {
    const ALL: [Self; 6] = [
        Self::Apps,
        Self::Images,
        Self::Inputs,
        Self::Foreground,
        Self::Media,
        Self::Artwork,
    ];

    fn word(self) -> &'static str {
        match self {
            Self::Apps => "apps",
            Self::Images => "images",
            Self::Inputs => "inputs",
            Self::Foreground => "foreground",
            Self::Media => "media",
            Self::Artwork => "artwork",
        }
    }
}

/// Why a helper lacks a capability.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HelperMissing {
    /// The TV refuses it to the shell user.
    NoPermission,
    /// The TV does not have the service.
    NoService,
    /// The TV's Android does not have the call.
    NoApi,
    /// Anything else.
    Error,
}

impl HelperMissing {
    fn word(self) -> &'static str {
        match self {
            Self::NoPermission => "no-permission",
            Self::NoService => "no-service",
            Self::NoApi => "no-api",
            Self::Error => "error",
        }
    }
}

/// The helper of a simulated TV, and what it finds there.
#[derive(Debug, Clone, PartialEq)]
pub struct HelperConfig {
    /// The protocol version of its greeting. Another one than 1 is a helper the client does not
    /// speak with.
    pub protocol: u32,
    /// The version of the helper in its greeting. The client takes at most 32 letters, digits,
    /// `.`, `-`, `+` and `_`, and ends the helper for another text.
    pub version: String,
    /// The TV's API level.
    pub sdk: u32,
    /// What it cannot do on this TV, with the reason; everything else it can.
    pub missing: Vec<(HelperCapability, HelperMissing)>,
    /// The launcher's activities, in its order.
    pub apps: Vec<HelperApp>,
    /// The TV's inputs.
    pub inputs: Vec<HelperInput>,
    /// The app in front at the start.
    pub foreground: HelperForeground,
    /// The active media sessions at the start, in the TV's order.
    pub sessions: Vec<HelperSession>,
    /// What changes on the TV by itself. The time of every step counts from the first `watch`
    /// that asks for something. The steps are taken once, whatever helper runs then, and only
    /// while the connection that asked is open.
    pub steps: Vec<HelperStep>,
    /// The TV's clock (its time since its start) when the helper is set.
    pub uptime: Duration,
    /// The most bytes of the helper's output, packet headers included, in one message of the TV:
    /// a line is then cut across messages. `None` for the connection's largest body.
    pub message_size: Option<usize>,
    /// What it does wrong from the start.
    pub fault: Option<HelperFault>,
}

impl Default for HelperConfig {
    /// A helper of version 0.1.0 on Android 14 that can do everything, on a TV that shows its
    /// launcher, has no apps and no inputs, plays nothing and was started a day ago.
    fn default() -> Self {
        Self {
            protocol: 1,
            version: "0.1.0".to_owned(),
            sdk: 34,
            missing: Vec::new(),
            apps: Vec::new(),
            inputs: Vec::new(),
            foreground: HelperForeground::app(
                "com.example.launcher",
                "com.example.launcher.MainActivity",
            ),
            sessions: Vec::new(),
            steps: Vec::new(),
            uptime: Duration::from_secs(24 * 3600),
            message_size: None,
            fault: None,
        }
    }
}

/// An image as the helper encoded it.
#[derive(Clone, PartialEq, Eq)]
pub struct HelperImage {
    /// Whether it is a JPEG, else a PNG. The helper writes artwork as JPEG and the images of apps
    /// as PNG.
    pub jpeg: bool,
    /// Its width in pixels, after the helper scaled it.
    pub width: u32,
    /// Its height in pixels.
    pub height: u32,
    /// Its bytes. Over 128 KiB it is an image that stays too large also at half its size.
    pub bytes: Vec<u8>,
}

impl HelperImage {
    /// A PNG: a banner or an icon.
    #[must_use]
    pub fn png(width: u32, height: u32, bytes: impl Into<Vec<u8>>) -> Self {
        Self {
            jpeg: false,
            width,
            height,
            bytes: bytes.into(),
        }
    }

    /// A JPEG: artwork.
    #[must_use]
    pub fn jpeg(width: u32, height: u32, bytes: impl Into<Vec<u8>>) -> Self {
        Self {
            jpeg: true,
            ..Self::png(width, height, bytes)
        }
    }

    /// The hash the helper names it by: the first 16 hexadecimal digits of its SHA-256.
    #[must_use]
    pub fn hash(&self) -> String {
        hash(&self.bytes)
    }
}

impl std::fmt::Debug for HelperImage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let format = if self.jpeg { "jpeg" } else { "png" };
        let (width, height, len) = (self.width, self.height, self.bytes.len());
        write!(
            f,
            "HelperImage({format}, {width} x {height}, {len} bytes, {})",
            self.hash()
        )
    }
}

/// An activity of the TV's launcher.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HelperApp {
    /// Its package.
    pub package: String,
    /// The full name of the activity.
    pub activity: String,
    /// Its name as the TV shows it.
    pub label: String,
    /// Its banner, if it has one.
    pub banner: Option<HelperImage>,
    /// Its icon, if it has one.
    pub icon: Option<HelperImage>,
}

impl HelperApp {
    /// An app without a banner and an icon.
    #[must_use]
    pub fn new(package: &str, activity: &str, label: &str) -> Self {
        Self {
            package: package.to_owned(),
            activity: activity.to_owned(),
            label: label.to_owned(),
            banner: None,
            icon: None,
        }
    }
}

/// An input of the TV.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HelperInput {
    /// Its identifier.
    pub id: String,
    /// Android's number of its type: 1007 for HDMI, 0 for a tuner or an app's input.
    pub type_number: i32,
    /// Android's number of its state: 0 connected, 1 in standby, 2 disconnected.
    pub state: i32,
    /// The TV's label.
    pub label: String,
    /// The label the user gave it, where the helper can read it.
    pub custom_label: Option<String>,
    /// The input it belongs to, of the input of a connected device.
    pub parent: Option<String>,
    /// Whether it is a connector and not a tuner or an app.
    pub passthrough: bool,
    /// Whether the user hid it; `None` where the helper cannot read it, as on most TVs.
    pub hidden: Option<bool>,
}

impl HelperInput {
    /// An HDMI input with something connected, on a TV that does not let the helper read what
    /// the user set.
    #[must_use]
    pub fn hdmi(id: &str, label: &str) -> Self {
        Self {
            id: id.to_owned(),
            type_number: 1007,
            state: 0,
            label: label.to_owned(),
            custom_label: None,
            parent: None,
            passthrough: true,
            hidden: None,
        }
    }
}

/// The app in front and whether the TV is in use.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HelperForeground {
    /// The package in front; empty for none.
    pub package: String,
    /// The activity in front; empty for none.
    pub activity: String,
    /// Whether the TV is awake or shows its screensaver.
    pub interactive: bool,
}

impl HelperForeground {
    /// An activity in front of a TV in use.
    #[must_use]
    pub fn app(package: &str, activity: &str) -> Self {
        Self {
            package: package.to_owned(),
            activity: activity.to_owned(),
            interactive: true,
        }
    }

    /// The same activity on a TV in standby.
    #[must_use]
    pub fn in_standby(mut self) -> Self {
        self.interactive = false;
        self
    }
}

/// The playback state an app set.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HelperPlayback {
    /// Android's number of the state: 2 paused, 3 playing.
    pub state: i32,
    /// The position in milliseconds; Android's -1 is "unknown".
    pub position: i64,
    /// The TV's clock when the app set the position, in milliseconds.
    pub updated: i64,
    /// The playback speed.
    pub speed: f32,
}

/// An active media session.
#[derive(Debug, Clone, PartialEq)]
pub struct HelperSession {
    /// The test's name for the session, which finds it again for a change. It is not sent: the
    /// helper numbers the sessions itself.
    pub name: String,
    /// The package of its app.
    pub package: String,
    /// Whether the TV sends the media keys to it. Told on API 33 and later only.
    pub button: bool,
    /// Its playback state; `None` if the app set none.
    pub playback: Option<HelperPlayback>,
    /// The duration in milliseconds.
    pub duration: Option<i64>,
    /// The title.
    pub title: Option<String>,
    /// The artist.
    pub artist: Option<String>,
    /// The album.
    pub album: Option<String>,
    /// The subtitle.
    pub subtitle: Option<String>,
    /// Its artwork. Over 128 KiB it is left out of the line.
    pub artwork: Option<HelperImage>,
    /// The address of its artwork. The helper passes on an internet address only.
    pub artwork_address: Option<String>,
}

impl HelperSession {
    /// A session without a playback state and without metadata.
    #[must_use]
    pub fn new(name: &str, package: &str) -> Self {
        Self {
            name: name.to_owned(),
            package: package.to_owned(),
            button: false,
            playback: None,
            duration: None,
            title: None,
            artist: None,
            album: None,
            subtitle: None,
            artwork: None,
            artwork_address: None,
        }
    }

    /// A session that plays since the TV's clock was a day, the default of
    /// [`HelperConfig::uptime`], from position 0.
    #[must_use]
    pub fn playing(name: &str, package: &str) -> Self {
        Self {
            playback: Some(HelperPlayback {
                state: 3,
                position: 0,
                updated: 24 * 3600 * 1000,
                speed: 1.0,
            }),
            ..Self::new(name, package)
        }
    }
}

/// Something that changes on the TV.
#[derive(Debug, Clone, PartialEq)]
pub enum HelperChange {
    /// A session starts, or the one with this name changes. A session that starts comes first in
    /// the TV's order, as one that begins to play does on a TV. With
    /// [`button`](HelperSession::button) the mark goes from the others to it.
    Session(Box<HelperSession>),
    /// The session with this name is no longer active.
    SessionEnded(String),
    /// Another app is in front, or the use of the TV changed. The helper sees it at its next
    /// check, within a second.
    Foreground(HelperForeground),
}

impl From<HelperSession> for HelperChange {
    fn from(session: HelperSession) -> Self {
        Self::Session(Box::new(session))
    }
}

impl From<HelperForeground> for HelperChange {
    fn from(foreground: HelperForeground) -> Self {
        Self::Foreground(foreground)
    }
}

/// A change at a set time.
#[derive(Debug, Clone, PartialEq)]
pub struct HelperStep {
    /// When, from the first `watch` that asks for something.
    pub after: Duration,
    /// What changes.
    pub change: HelperChange,
}

impl HelperStep {
    /// The change `change` after `after`.
    #[must_use]
    pub fn new(after: Duration, change: impl Into<HelperChange>) -> Self {
        Self {
            after,
            change: change.into(),
        }
    }
}

/// What the helper does wrong. A fault holds for every run until it is taken back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HelperFault {
    /// It writes this error text and exits before its greeting: 71 is the helper's code when it
    /// gets no context as the shell user.
    ExitBeforeGreeting {
        /// The exit code.
        exit_code: u8,
        /// What it writes to standard error.
        error_text: String,
    },
    /// It starts and never greets.
    NoGreeting,
    /// It answers a request with more than 16 KiB without a line end.
    LineTooLong,
    /// It answers a request with a line that holds a byte that is not printable ASCII.
    NotPrintable,
    /// It answers a request with the end of one nobody made.
    UnknownAnswer,
    /// It sends one byte more of an image than it announced.
    ImageLargerThanAnnounced,
    /// It announces and sends an image of one byte over 128 KiB.
    ImageOverLimit,
    /// It announces an image with the hash of other bytes.
    ImageWrongHash,
    /// It answers nothing, as while a call to Android does not return; its events go on. Taken
    /// back, it answers what waits, in its order: a slow answer.
    NoAnswers,
    /// It answers every request of this kind, as `watch` or `artwork`, with the error `failed`, as
    /// when Android fails the call. It does nothing of what was asked.
    RequestFails(String),
    /// It exits with 137 when it reads a line with this text, as `image package=com.example`,
    /// instead of answering it: a process the TV kills because of what it was asked.
    ExitAtRequest(String),
    /// It does not read its standard input any more, and the TV acknowledges nothing that is
    /// written to it, as with a full pipe. What was written then stays unread also when the
    /// fault is taken back.
    NotReading,
    /// It exits when it has read this many lines, instead of answering the last of them; with
    /// fewer lines than it has read already, at once.
    ExitAfterLines {
        /// The number of lines of one run.
        lines: usize,
        /// The exit code: 128 and the number of the signal for a process the TV killed.
        exit_code: u8,
        /// What it writes to standard error.
        error_text: String,
    },
}

/// The TV the helper reads: shared by every helper that runs on it.
#[derive(Debug)]
pub(super) struct World {
    config: HelperConfig,
    /// The active sessions, in the TV's order.
    sessions: Vec<Active>,
    /// Counts sessions and their changes; no value is used twice.
    counter: u64,
    /// The steps to come, in their order.
    steps: VecDeque<HelperStep>,
    /// The first `watch`, from which the steps count.
    watched: Option<Instant>,
    /// Whether a timer waits for the next step.
    armed: bool,
    /// When the TV's clock was [`HelperConfig::uptime`].
    set: Instant,
}

/// An active session on the TV.
#[derive(Debug)]
struct Active {
    /// Its number: a session that ended and starts again is another one.
    serial: u64,
    /// The count of its last change.
    version: u64,
    session: HelperSession,
}

impl World {
    /// The TV of `config`, in place of `before`.
    pub(super) fn new(mut config: HelperConfig, before: Option<&Self>, now: Instant) -> Self {
        let mut steps = std::mem::take(&mut config.steps);
        steps.sort_by_key(|step| step.after);
        let sessions = std::mem::take(&mut config.sessions);
        let mut world = Self {
            config,
            sessions: Vec::new(),
            counter: before.map_or(0, |before| before.counter),
            steps: steps.into(),
            watched: None,
            armed: false,
            set: now,
        };
        for session in sessions {
            let count = world.count();
            world.sessions.push(Active {
                serial: count,
                version: count,
                session,
            });
        }
        world
    }

    pub(super) fn set_fault(&mut self, fault: Option<HelperFault>) {
        self.config.fault = fault;
    }

    pub(super) fn message_size(&self) -> Option<usize> {
        self.config.message_size
    }

    /// Whether what the client writes stays unread and unacknowledged.
    pub(super) fn reads_nothing(&self) -> bool {
        self.config.fault == Some(HelperFault::NotReading)
    }

    fn count(&mut self) -> u64 {
        self.counter += 1;
        self.counter
    }

    /// The TV changes.
    pub(super) fn change(&mut self, change: HelperChange) {
        match change {
            HelperChange::Foreground(foreground) => self.config.foreground = foreground,
            HelperChange::SessionEnded(name) => {
                self.sessions.retain(|active| active.session.name != name);
            }
            HelperChange::Session(session) => {
                if session.button {
                    for active in &mut self.sessions {
                        active.session.button = false;
                    }
                }
                let count = self.count();
                let known = self
                    .sessions
                    .iter_mut()
                    .find(|active| active.session.name == session.name);
                match known {
                    Some(active) => {
                        active.version = count;
                        active.session = *session;
                    }
                    None => self.sessions.insert(
                        0,
                        Active {
                            serial: count,
                            version: count,
                            session: *session,
                        },
                    ),
                }
            }
        }
    }

    /// The time of the next step, if no timer waits for it yet: the caller sets one.
    pub(super) fn arm(&mut self) -> Option<Instant> {
        if self.armed {
            return None;
        }
        let at = self.watched? + self.steps.front()?.after;
        self.armed = true;
        Some(at)
    }

    /// The timer of a step has passed: every step that is due happens.
    pub(super) fn run_steps(&mut self, now: Instant) {
        self.armed = false;
        while let Some(watched) = self.watched
            && self
                .steps
                .front()
                .is_some_and(|step| watched + step.after <= now)
            && let Some(step) = self.steps.pop_front()
        {
            self.change(step.change);
        }
    }

    /// The TV's clock in milliseconds.
    fn clock(&self, now: Instant) -> u128 {
        (self.config.uptime + (now - self.set)).as_millis()
    }

    fn has(&self, capability: HelperCapability) -> bool {
        !self
            .config
            .missing
            .iter()
            .any(|(missing, _)| *missing == capability)
    }

    fn hello(&self) -> String {
        let words = |has: bool| {
            HelperCapability::ALL
                .into_iter()
                .filter(move |capability| self.has(*capability) == has)
        };
        let caps: Vec<&str> = words(true).map(HelperCapability::word).collect();
        let nocaps: Vec<String> = words(false)
            .filter_map(|capability| {
                let mut missing = self.config.missing.iter();
                let (_, reason) = missing.find(|(missing, _)| *missing == capability)?;
                Some(format!("{}:{}", capability.word(), reason.word()))
            })
            .collect();
        let mut line = format!("- hello v={}", self.config.protocol);
        text(&mut line, "helper", &self.config.version);
        let _ = write!(line, " sdk={}", self.config.sdk);
        text(&mut line, "caps", &caps.join(","));
        text(&mut line, "nocaps", &nocaps.join(","));
        line
    }
}

/// What a run of the helper does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Act {
    /// It read this line of the client.
    Read(String),
    /// The client did what the protocol does not allow.
    Violation(String),
    /// It writes this to standard output.
    Write(Vec<u8>),
    /// It writes this error text and exits; the last act.
    Exit { exit_code: u8, error_text: String },
}

/// One run of the helper program: a process.
#[derive(Debug)]
pub(super) struct Run {
    greeted: bool,
    ended: bool,
    /// The line being read.
    line: Vec<u8>,
    /// The lines read, of this run.
    lines: usize,
    /// The lines read that are not answered yet.
    waiting: VecDeque<String>,
    /// The numbers of the requests, to see one used twice.
    numbers: HashSet<u32>,
    /// When a line was last taken for an answer.
    heard: Instant,
    watch_media: bool,
    followed: Vec<Followed>,
    /// The number of the next session.
    next_id: u32,
    watch_front: bool,
    /// The app in front is told at the next check also when it is what the client knows.
    front_again: bool,
    /// The next check of the app in front.
    front_due: Instant,
    front: Option<HelperForeground>,
}

/// A session the helper follows.
#[derive(Debug)]
struct Followed {
    id: u32,
    serial: u64,
    /// The version, the place and the mark that were read last.
    read: Option<(u64, usize, bool)>,
    /// When it was read last.
    read_at: Option<Instant>,
    /// Whether it is written again also when it is what the client knows.
    again: bool,
    /// Whether the client was told of it.
    known: bool,
    /// The last line, without the clock.
    told: String,
    /// The artwork of the last read, kept for the client to ask for.
    artwork: Option<HelperImage>,
}

impl Followed {
    /// Whether the TV has something the helper did not read yet.
    fn changed(&self, version: u64, rank: usize, button: bool) -> bool {
        self.again || self.read != Some((version, rank, button))
    }

    /// When it may be read again.
    fn due(&self) -> Option<Instant> {
        self.read_at.map(|at| at + MEDIA_INTERVAL)
    }
}

impl Run {
    pub(super) fn new(now: Instant) -> Self {
        Self {
            greeted: false,
            ended: false,
            line: Vec::new(),
            lines: 0,
            waiting: VecDeque::new(),
            numbers: HashSet::new(),
            heard: now,
            watch_media: false,
            followed: Vec::new(),
            next_id: 1,
            watch_front: false,
            front_again: false,
            front_due: now,
            front: None,
        }
    }

    /// Takes standard input.
    pub(super) fn input(&mut self, data: &[u8], world: &mut World, now: Instant) -> Vec<Act> {
        let mut acts = Vec::new();
        for &byte in data {
            if self.ended {
                break;
            }
            match byte {
                b'\n' => {
                    let line = String::from_utf8_lossy(&std::mem::take(&mut self.line)).into();
                    self.on_line(line, world, now, &mut acts);
                }
                0x20..=0x7e if self.line.len() < LINE_MAX - 1 => self.line.push(byte),
                0x20..=0x7e => self.garbled("a line over 16384 bytes", &mut acts),
                _ => self.garbled("a byte that is not printable ASCII", &mut acts),
            }
        }
        acts
    }

    /// Standard input ended.
    pub(super) fn input_closed(&mut self) -> Vec<Act> {
        let mut acts = Vec::new();
        self.exit(0, String::new(), &mut acts);
        acts
    }

    /// Does what is due: the greeting, answers that waited, events, the exit. While `blocked`,
    /// the client has not taken what the helper wrote before, and no event is written.
    pub(super) fn look(&mut self, world: &mut World, now: Instant, blocked: bool) -> Vec<Act> {
        let mut acts = Vec::new();
        if !self.greeted {
            match &world.config.fault {
                Some(HelperFault::ExitBeforeGreeting {
                    exit_code,
                    error_text,
                }) => self.exit(*exit_code, error_text.clone(), &mut acts),
                Some(HelperFault::NoGreeting) => {}
                _ => {
                    self.greeted = true;
                    write_line(world.hello(), &mut acts);
                }
            }
        }
        self.exit_after_lines(world, &mut acts);
        self.answer_waiting(world, now, &mut acts);
        if now >= self.heard + HEARD_LIMIT {
            self.exit(0, String::new(), &mut acts);
        }
        let wrote = acts.iter().any(|act| matches!(act, Act::Write(_)));
        if self.greeted && !self.ended && !blocked && !wrote {
            self.events(world, now, &mut acts);
        }
        acts
    }

    /// When it has something to do by itself. While `blocked` that is its exit alone.
    pub(super) fn deadline(&self, world: &World, blocked: bool) -> Option<Instant> {
        if self.ended {
            return None;
        }
        let mut at = self.heard + HEARD_LIMIT;
        if blocked {
            return Some(at);
        }
        if self.watch_front {
            at = at.min(self.front_due);
        }
        for (rank, active) in reported(world).enumerate() {
            let followed = self.followed.iter().find(|f| f.serial == active.serial);
            if let Some(followed) = followed
                && followed.changed(active.version, rank, button(world, active))
                && let Some(due) = followed.due()
            {
                at = at.min(due);
            }
        }
        Some(at)
    }

    fn exit(&mut self, exit_code: u8, error_text: String, acts: &mut Vec<Act>) {
        if !self.ended {
            self.ended = true;
            acts.push(Act::Exit {
                exit_code,
                error_text,
            });
        }
    }

    /// A line that cannot be answered ends the helper.
    fn garbled(&mut self, what: &str, acts: &mut Vec<Act>) {
        acts.push(Act::Violation(format!("the helper read {what}")));
        self.exit(GARBLED, format!("uc-adb-helper: {what}\n"), acts);
    }

    fn exit_after_lines(&mut self, world: &World, acts: &mut Vec<Act>) {
        if let Some(HelperFault::ExitAfterLines {
            lines,
            exit_code,
            error_text,
        }) = &world.config.fault
            && self.greeted
            && self.lines >= *lines
        {
            self.exit(*exit_code, error_text.clone(), acts);
        }
    }

    fn on_line(&mut self, line: String, world: &mut World, now: Instant, acts: &mut Vec<Act>) {
        acts.push(Act::Read(line.clone()));
        self.lines += 1;
        self.exit_after_lines(world, acts);
        if let Some(HelperFault::ExitAtRequest(text)) = &world.config.fault
            && line.contains(text.as_str())
        {
            self.exit(137, String::new(), acts);
        }
        self.waiting.push_back(line);
        self.answer_waiting(world, now, acts);
    }

    /// Answers the lines that wait, unless a call to Android does not return.
    fn answer_waiting(&mut self, world: &mut World, now: Instant, acts: &mut Vec<Act>) {
        while self.greeted
            && !self.ended
            && world.config.fault != Some(HelperFault::NoAnswers)
            && let Some(line) = self.waiting.pop_front()
        {
            self.heard = now;
            self.answer(&line, world, now, acts);
        }
    }

    fn answer(&mut self, line: &str, world: &mut World, now: Instant, acts: &mut Vec<Act>) {
        let request = match Request::parse(line) {
            Ok(request) => request,
            Err(NoNumber) => return self.garbled("a line without a request number", acts),
        };
        let number = request.number;
        if !self.numbers.insert(number) {
            acts.push(Act::Violation(format!("request number {number} again")));
        }
        if request.kind == Some("bye") {
            write_line(format!("{number} ok"), acts);
            return self.exit(0, String::new(), acts);
        }
        match &world.config.fault {
            Some(HelperFault::LineTooLong) => {
                let line = format!("{number} ok later={}", "x".repeat(LINE_MAX));
                return acts.push(Act::Write(line.into_bytes()));
            }
            Some(HelperFault::NotPrintable) => {
                return write_line(format!("{number} ok later=\u{e9}"), acts);
            }
            Some(HelperFault::UnknownAnswer) => {
                return write_line(format!("{} ok", u32::MAX), acts);
            }
            Some(HelperFault::RequestFails(kind)) if request.kind == Some(kind.as_str()) => {
                return write_line(format!("{number} error code=failed"), acts);
            }
            _ => {}
        }
        let answer = match request.kind {
            None => Err(BAD_REQUEST),
            Some("ping") => Ok(format!("{number} ok\n")),
            Some("apps") => apps(number, world),
            Some("image") => image(&request, world),
            Some("inputs") => inputs(number, world),
            Some("foreground") => foreground(number, world),
            Some("watch") => self.watch(&request, world, now),
            Some("artwork") => self.artwork(&request, world),
            Some(_) => Err("unknown"),
        };
        let answer = answer.unwrap_or_else(|code| {
            if [BAD_REQUEST, "unknown"].contains(&code) {
                acts.push(Act::Violation(format!("{code}: {line:?}")));
            }
            format!("{number} error code={code}\n")
        });
        acts.push(Act::Write(answer.into_bytes()));
    }

    fn watch(&mut self, request: &Request<'_>, world: &mut World, now: Instant) -> Answer {
        let media = request.flag("media")?;
        let front = request.flag("foreground")?;
        if media {
            need(world, HelperCapability::Media)?;
        }
        if front {
            need(world, HelperCapability::Foreground)?;
        }
        self.watch_media = media;
        if !media {
            // A session gets another number when it is watched again.
            self.followed.clear();
        }
        for followed in &mut self.followed {
            followed.again = true;
        }
        self.watch_front = front;
        self.front_again = front;
        self.front_due = now;
        if (media || front) && world.watched.is_none() {
            world.watched = Some(now);
        }
        Ok(format!("{} ok\n", request.number))
    }

    fn artwork(&self, request: &Request<'_>, world: &World) -> Answer {
        need(world, HelperCapability::Artwork)?;
        let id = decimal(&request.text("id")?).ok_or(BAD_REQUEST)?;
        let hash = request.text("hash")?.to_ascii_lowercase();
        if hash.len() != 16 || !hash.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err(BAD_REQUEST);
        }
        let followed = self.followed.iter().find(|followed| followed.id == id);
        let artwork = followed
            .and_then(|followed| followed.artwork.as_ref())
            .filter(|artwork| artwork.hash() == hash)
            .ok_or("gone")?;
        picture(request.number, "artwork", artwork, world)
    }

    /// What the helper says by itself, in one piece: sessions that are gone, sessions that are
    /// new or changed, the app in front.
    fn events(&mut self, world: &World, now: Instant, acts: &mut Vec<Act>) {
        let mut out = String::new();
        if self.watch_media {
            self.media_events(world, now, &mut out);
        }
        if self.watch_front && now >= self.front_due {
            self.front_due = now + FRONT_INTERVAL;
            let front = &world.config.foreground;
            if self.front_again || self.front.as_ref() != Some(front) {
                self.front_again = false;
                self.front = Some(front.clone());
                out.push_str(&front_line("- foreground".to_owned(), front));
            }
        }
        if !out.is_empty() {
            acts.push(Act::Write(out.into_bytes()));
        }
    }

    fn media_events(&mut self, world: &World, now: Instant, out: &mut String) {
        self.followed.retain(|followed| {
            let stays = reported(world).any(|active| active.serial == followed.serial);
            if !stays && followed.known {
                let _ = writeln!(out, "- media-gone id={}", followed.id);
            }
            stays
        });
        for active in reported(world) {
            let serial = active.serial;
            if !self.followed.iter().any(|f| f.serial == serial) {
                self.followed.push(Followed {
                    id: self.next_id,
                    serial,
                    read: None,
                    read_at: None,
                    again: false,
                    known: false,
                    told: String::new(),
                    artwork: None,
                });
                self.next_id += 1;
            }
        }
        // In the order of their numbers, which is the order they were added in.
        for followed in &mut self.followed {
            let mut sessions = reported(world).enumerate();
            let Some((rank, active)) = sessions.find(|(_, a)| a.serial == followed.serial) else {
                continue;
            };
            let button = button(world, active);
            if !followed.changed(active.version, rank, button)
                || followed.due().is_some_and(|due| now < due)
            {
                continue;
            }
            followed.read = Some((active.version, rank, button));
            followed.read_at = Some(now);
            followed.artwork = active
                .session
                .artwork
                .clone()
                .filter(|_| world.has(HelperCapability::Artwork))
                .filter(|artwork| (1..=IMAGE_MAX).contains(&artwork.bytes.len()));
            let line = |clock| media_line(followed, rank, button, &active.session, clock);
            let told = line(None);
            if followed.again || told != followed.told {
                out.push_str(&line(Some(world.clock(now))));
                followed.told = told;
                followed.known = true;
            }
            followed.again = false;
        }
    }
}

/// The sessions the helper reports, in the TV's order.
fn reported(world: &World) -> impl Iterator<Item = &Active> {
    let sessions = world.sessions.iter().take(SESSIONS_MAX);
    sessions.filter(|active| is_identifier(&active.session.package))
}

/// Whether the helper marks a session as the one that gets the media keys.
fn button(world: &World, active: &Active) -> bool {
    active.session.button && world.config.sdk >= BUTTON_SDK
}

/// The lines of an answer with their ends, or the code of the error.
type Answer = Result<String, &'static str>;

const BAD_REQUEST: &str = "bad-request";

fn write_line(mut line: String, acts: &mut Vec<Act>) {
    line.push('\n');
    acts.push(Act::Write(line.into_bytes()));
}

fn need(world: &World, capability: HelperCapability) -> Result<(), &'static str> {
    if world.has(capability) {
        Ok(())
    } else {
        Err("unsupported")
    }
}

fn apps(number: u32, world: &World) -> Answer {
    need(world, HelperCapability::Apps)?;
    let apps = world.config.apps.iter();
    let lines = apps
        .filter(|app| is_name(&app.package) && is_name(&app.activity))
        .take(APPS_MAX)
        .map(|app| {
            let mut line = format!("{number} app");
            text(&mut line, "package", &app.package);
            text(&mut line, "activity", &app.activity);
            text(&mut line, "label", cut(&app.label));
            flag(&mut line, "banner", app.banner.is_some());
            line
        });
    Ok(list(number, lines))
}

fn inputs(number: u32, world: &World) -> Answer {
    need(world, HelperCapability::Inputs)?;
    let inputs = world.config.inputs.iter();
    let lines = inputs
        .filter(|input| is_identifier(&input.id))
        .take(INPUTS_MAX)
        .map(|input| {
            let mut line = format!("{number} input");
            text(&mut line, "id", &input.id);
            let _ = write!(line, " type={} state={}", input.type_number, input.state);
            text(&mut line, "label", cut(&input.label));
            optional(&mut line, "custom", input.custom_label.as_deref());
            if let Some(parent) = input.parent.as_deref().filter(|id| is_identifier(id)) {
                text(&mut line, "parent", parent);
            }
            flag(&mut line, "passthrough", input.passthrough);
            if let Some(hidden) = input.hidden {
                flag(&mut line, "hidden", hidden);
            }
            line
        });
    Ok(list(number, lines))
}

/// The lines of a list and its end with their number.
fn list(number: u32, lines: impl Iterator<Item = String>) -> String {
    let mut out = String::new();
    let mut count = 0;
    for line in lines {
        out.push_str(&line);
        out.push('\n');
        count += 1;
    }
    let _ = writeln!(out, "{number} ok count={count}");
    out
}

fn image(request: &Request<'_>, world: &World) -> Answer {
    need(world, HelperCapability::Images)?;
    let package = request.name("package")?;
    let activity = match request.optional("activity")? {
        Some(_) => Some(request.name("activity")?),
        None => None,
    };
    let kind = request.text("kind")?;
    if !["banner", "icon"].contains(&kind.as_str()) {
        return Err(BAD_REQUEST);
    }
    // Without an activity it is the image of the application: here of its first activity.
    let app = world.config.apps.iter().find(|app| {
        app.package == package
            && activity
                .as_ref()
                .is_none_or(|activity| *activity == app.activity)
    });
    let image = app.and_then(|app| match kind.as_str() {
        "banner" => app.banner.as_ref(),
        _ => app.icon.as_ref(),
    });
    picture(request.number, &kind, image.ok_or("not-found")?, world)
}

/// The announcement of an image, its bytes, and the end.
fn picture(number: u32, kind: &str, image: &HelperImage, world: &World) -> Answer {
    if image.bytes.is_empty() {
        return Err("failed");
    }
    if image.bytes.len() > IMAGE_MAX {
        return Err("too-large");
    }
    let mut bytes = image.bytes.clone();
    let mut announced = image.hash();
    match &world.config.fault {
        Some(HelperFault::ImageOverLimit) => {
            bytes.resize(IMAGE_MAX + 1, 0);
            announced = hash(&bytes);
        }
        Some(HelperFault::ImageWrongHash) => announced = hash(b"other bytes"),
        _ => {}
    }
    let format = if image.jpeg { "jpeg" } else { "png" };
    let mut out = format!(
        "{number} image kind={kind} format={format} width={} height={} size={} hash={announced}\n",
        image.width,
        image.height,
        bytes.len(),
    );
    if world.config.fault == Some(HelperFault::ImageLargerThanAnnounced) {
        bytes.push(0);
    }
    for part in bytes.chunks(DATA_BYTES) {
        let _ = writeln!(out, "{number} data {}", base64(part));
    }
    let _ = writeln!(out, "{number} ok");
    Ok(out)
}

fn foreground(number: u32, world: &World) -> Answer {
    need(world, HelperCapability::Foreground)?;
    let line = format!("{number} ok");
    Ok(front_line(line, &world.config.foreground))
}

/// The app in front. A package and an activity that are not both names are none: the helper
/// never writes the one without the other.
fn front_line(mut line: String, front: &HelperForeground) -> String {
    let named = is_name(&front.package) && is_name(&front.activity);
    let name = |name| if named { name } else { "" };
    text(&mut line, "package", name(&front.package));
    text(&mut line, "activity", name(&front.activity));
    flag(&mut line, "interactive", front.interactive);
    line.push('\n');
    line
}

/// The line of a session, with the TV's clock or without it, to compare what two lines tell.
fn media_line(
    followed: &Followed,
    rank: usize,
    button: bool,
    session: &HelperSession,
    clock: Option<u128>,
) -> String {
    let mut line = format!("- media id={} rank={rank}", followed.id);
    if button {
        flag(&mut line, "button", true);
    }
    text(&mut line, "package", &session.package);
    let playback = session.playback.unwrap_or(HelperPlayback {
        state: 0,
        position: -1,
        updated: 0,
        speed: 0.0,
    });
    let _ = write!(
        line,
        " state={} position={} updated={}",
        playback.state, playback.position, playback.updated
    );
    if let Some(clock) = clock {
        let _ = write!(line, " now={clock}");
    }
    let _ = write!(line, " speed={}", speed(playback.speed));
    if let Some(duration) = session.duration.filter(|duration| *duration > 0) {
        let _ = write!(line, " duration={duration}");
    }
    optional(&mut line, "title", session.title.as_deref());
    optional(&mut line, "artist", session.artist.as_deref());
    optional(&mut line, "album", session.album.as_deref());
    optional(&mut line, "subtitle", session.subtitle.as_deref());
    if let Some(artwork) = &followed.artwork {
        let size = artwork.bytes.len();
        let _ = write!(line, " art={} art_size={size}", artwork.hash());
    }
    if let Some(address) = &session.artwork_address {
        let lower = address.to_ascii_lowercase();
        let web = lower.starts_with("http://") || lower.starts_with("https://");
        if web && encode(address).len() <= ADDRESS_MAX && !address.contains(char::is_control) {
            text(&mut line, "art_uri", address);
        }
    }
    line.push('\n');
    line
}

/// A speed as a decimal number of at most three digits after its point, within -1000 to 1000.
fn speed(speed: f32) -> String {
    if !speed.is_finite() {
        return "0".to_owned();
    }
    let rounded = (f64::from(speed).clamp(-1000.0, 1000.0) * 1000.0).round() / 1000.0;
    // Zero without a sign.
    format!("{}", if rounded == 0.0 { 0.0 } else { rounded })
}

/// Adds a key with a text.
fn text(line: &mut String, key: &str, value: &str) {
    let _ = write!(line, " {key}={}", encode(value));
}

/// Adds a key with a text of the TV, unless there is none.
fn optional(line: &mut String, key: &str, value: Option<&str>) {
    if let Some(value) = value.filter(|value| !value.is_empty()) {
        text(line, key, cut(value));
    }
}

fn flag(line: &mut String, key: &str, value: bool) {
    let _ = write!(line, " {key}={}", u8::from(value));
}

/// The first 200 characters of a text.
fn cut(text: &str) -> &str {
    match text.char_indices().nth(TEXT_MAX) {
        Some((end, _)) => &text[..end],
        None => text,
    }
}

/// An identifier the helper writes: of an input, or the package of a session.
fn is_identifier(text: &str) -> bool {
    (1..=IDENTIFIER_MAX).contains(&text.len()) && !text.contains(char::is_control)
}

/// A package or the class of an activity the helper writes: the client's rule for them.
fn is_name(text: &str) -> bool {
    is_identifier(text) && !text.contains(|c: char| c.is_whitespace() || c == '/')
}

fn is_plain(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || b"-._~/:,".contains(&byte)
}

/// A value as a line holds it: `%XX` for every byte that is not written as it is.
fn encode(value: &str) -> String {
    let mut out = String::new();
    for byte in value.bytes() {
        if is_plain(byte) {
            out.push(char::from(byte));
        } else {
            let _ = write!(out, "%{byte:02X}");
        }
    }
    out
}

/// The text of a value; `None` for one that is not encoded as a value is.
fn decode(raw: &str) -> Option<String> {
    let mut out = Vec::new();
    let mut bytes = raw.bytes();
    while let Some(byte) = bytes.next() {
        if byte == b'%' {
            let mut digit = || char::from(bytes.next()?).to_digit(16);
            let (high, low) = (digit()?, digit()?);
            out.push(u8::try_from(high * 16 + low).ok()?);
        } else if is_plain(byte) {
            out.push(byte);
        } else {
            return None;
        }
    }
    Some(String::from_utf8_lossy(&out).into_owned())
}

/// The first 16 hexadecimal digits of the SHA-256 of `bytes`.
fn hash(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    digest.iter().take(8).fold(String::new(), |mut out, byte| {
        let _ = write!(out, "{byte:02x}");
        out
    })
}

/// Standard Base64 with padding.
fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for group in bytes.chunks(3) {
        let byte = |at: usize| u32::from(group.get(at).copied().unwrap_or(0));
        let word = byte(0) << 16 | byte(1) << 8 | byte(2);
        for at in 0..4 {
            if at <= group.len() {
                let index = (word >> (18 - 6 * at)) & 63;
                out.push(char::from(ALPHABET[index as usize]));
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// A decimal number of 0 to `u32::MAX` without a sign or a leading zero.
fn decimal(word: &str) -> Option<u32> {
    let digits = !word.is_empty() && word.bytes().all(|byte| byte.is_ascii_digit());
    let leading_zero = word.len() > 1 && word.starts_with('0');
    (digits && !leading_zero).then(|| word.parse().ok())?
}

/// A line of the client.
struct Request<'a> {
    number: u32,
    /// `None` for a line with something after its number that is not as the protocol says.
    kind: Option<&'a str>,
    fields: Vec<(&'a str, &'a str)>,
}

/// A line without a request number: there is no request to answer.
struct NoNumber;

impl<'a> Request<'a> {
    fn parse(line: &'a str) -> Result<Self, NoNumber> {
        let mut words = line.split(' ');
        let number = words
            .next()
            .and_then(decimal)
            .filter(|number| *number > 0)
            .ok_or(NoNumber)?;
        let mut request = Self {
            number,
            kind: None,
            fields: Vec::new(),
        };
        let name = |word: &str, other: &[u8]| {
            word.starts_with(|c: char| c.is_ascii_lowercase())
                && word
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || other.contains(&b))
        };
        let Some(kind) = words.next().filter(|word| name(word, b"-")) else {
            return Ok(request);
        };
        for word in words {
            match word.split_once('=') {
                Some((key, value)) if name(key, b"_") && request.field(key).is_none() => {
                    request.fields.push((key, value));
                }
                _ => return Ok(request),
            }
        }
        request.kind = Some(kind);
        Ok(request)
    }

    fn field(&self, key: &str) -> Option<&'a str> {
        let mut fields = self.fields.iter();
        fields.find(|(known, _)| *known == key).map(|(_, v)| *v)
    }

    fn optional(&self, key: &str) -> Result<Option<String>, &'static str> {
        match self.field(key) {
            Some(raw) => decode(raw).map(Some).ok_or(BAD_REQUEST),
            None => Ok(None),
        }
    }

    fn text(&self, key: &str) -> Result<String, &'static str> {
        self.optional(key)?.ok_or(BAD_REQUEST)
    }

    fn name(&self, key: &str) -> Result<String, &'static str> {
        let text = self.text(key)?;
        is_name(&text).then_some(text).ok_or(BAD_REQUEST)
    }

    fn flag(&self, key: &str) -> Result<bool, &'static str> {
        match self.text(key)?.as_str() {
            "0" => Ok(false),
            "1" => Ok(true),
            _ => Err(BAD_REQUEST),
        }
    }
}
