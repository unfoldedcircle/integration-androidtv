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

use super::voice::{self, Voice};
use crate::Error;
use crate::framing::encode;
use crate::keycode::{Direction, KeyCode};
use crate::proto::remote::{
    RemoteAppLinkLaunchRequest, RemoteConfigure, RemoteDeviceInfo, RemoteKeyCode, RemoteKeyInject,
    RemoteMessage, RemotePingResponse, RemoteSetActive, RemoteVoiceBegin, RemoteVoiceEnd,
    RemoteVoicePayload,
};

/// The connection is closed when nothing was received from or sent to the TV for this long.
///
/// The TV pings every five seconds while no command is sent, and itself closes a connection
/// after three unanswered pings.
pub const IDLE_TIMEOUT: Duration = Duration::from_secs(16);

/// Limit for connecting and for the TV to become ready (ADR 0005).
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

/// What the client says about itself, as the reference clients do (D-RP-4).
const CLIENT_PACKAGE: &str = "atvremote";
const CLIENT_VERSION: &str = "1.0.0";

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
    /// Power state.
    pub const POWER: Self = Self(1 << 5);
    /// Volume state.
    pub const VOLUME: Self = Self(1 << 6);
    /// Launching apps by link.
    pub const APP_LINK: Self = Self(1 << 9);
    /// What the client cannot do without: key presses and app links.
    pub const ESSENTIAL: Self = Self(Self::KEY.0 | Self::APP_LINK.0);

    const NAMES: [(Self, &'static str); 7] = [
        (Self::PING, "ping"),
        (Self::KEY, "key"),
        (Self::IME, "ime"),
        (Self::VOICE, "voice"),
        (Self::POWER, "power"),
        (Self::VOLUME, "volume"),
        (Self::APP_LINK, "app_link"),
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
    /// Limit for connecting and for the TV to become ready.
    pub timeout: Duration,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            ime: true,
            voice: false,
            timeout: CONNECT_TIMEOUT,
        }
    }
}

impl Options {
    /// The features to ask for: ping, key, power, volume and app link always, input method and
    /// voice as the options say.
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
        if self.voice {
            features = features | Features::VOICE;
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
    /// Version of the remote service on the TV.
    pub software_version: String,
}

/// Volume as the TV reports it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Volume {
    /// Current level, between 0 and `max`.
    pub level: u32,
    /// Highest level.
    pub max: u32,
    /// Whether the TV is muted.
    pub muted: bool,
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
    /// message carries no app.
    CurrentApp(String),
    /// Volume, from "set volume level".
    Volume(Volume),
}

/// Number of a request, chosen by the layer, to match the [`Output::Result`] to it.
pub type RequestId = u64;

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
    /// Starts a voice session; answered with the session identifier once the TV began it, or
    /// with [`Error::RequestTimedOut`] when it did not within `timeout`.
    StartVoice {
        /// The caller's limit; [`voice::DEFAULT_START_TIMEOUT`] is the usual one.
        timeout: Duration,
    },
    /// Audio for the open voice session: 16-bit PCM, mono, 8 kHz.
    VoiceAudio {
        /// The identifier returned by the start.
        session: i32,
        /// The samples, of any length; they are split and filled as the TV needs.
        audio: Bytes,
    },
    /// Ends the voice session. Ending one that is not open does nothing.
    EndVoice {
        /// The identifier returned by the start.
        session: i32,
    },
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
            Self::StartVoice { timeout } => f
                .debug_struct("StartVoice")
                .field("timeout", timeout)
                .finish(),
            Self::VoiceAudio { session, audio } => f
                .debug_struct("VoiceAudio")
                .field("session", session)
                .field("bytes", &audio.len())
                .finish(),
            Self::EndVoice { session } => f
                .debug_struct("EndVoice")
                .field("session", session)
                .finish(),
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
    phase: Phase,
    last_activity: Instant,
    voice: Voice,
}

impl SessionMachine {
    /// A machine for a connection that is about to be opened at `now`.
    #[must_use]
    pub fn new(options: Options, now: Instant) -> Self {
        Self {
            requested: options.features(),
            timeout: options.timeout,
            connect_deadline: now + options.timeout,
            configured: None,
            phase: Phase::Connecting,
            last_activity: now,
            voice: Voice::default(),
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
            Phase::Connecting => deadline = deadline.min(self.connect_deadline),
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

    fn send(
        &mut self,
        kind: &'static str,
        msg: &RemoteMessage,
        now: Instant,
        out: &mut Vec<Output>,
    ) {
        self.last_activity = now;
        out.push(Output::Send {
            kind,
            frame: encode(msg),
        });
    }

    fn on_frame(&mut self, frame: &[u8], now: Instant, out: &mut Vec<Output>) {
        self.last_activity = now;
        let msg = match RemoteMessage::decode(frame) {
            Ok(msg) => msg,
            Err(_) => {
                debug!(
                    bytes = frame.len(),
                    "a message from the TV cannot be decoded; ignored"
                );
                return;
            }
        };
        if let Some(configure) = msg.remote_configure {
            let device = configure.device_info.unwrap_or_default();
            let supported = Features(configure.code1);
            let active = self.requested & supported;
            if !supported.contains(Features::ESSENTIAL) {
                warn!(
                    ?supported,
                    "the TV does not support key presses or app links; clearing the storage of \
                     its Android TV Remote Service usually helps"
                );
            }
            debug!(?supported, ?active, "configured");
            self.configured = Some(Configured {
                device: DeviceInfo {
                    manufacturer: device.vendor,
                    model: device.model,
                    software_version: device.app_version,
                },
                supported,
                active,
            });
            let reply = RemoteMessage {
                remote_configure: Some(RemoteConfigure {
                    code1: active.bits(),
                    device_info: Some(RemoteDeviceInfo {
                        unknown1: 1,
                        unknown2: "1".to_owned(),
                        package_name: CLIENT_PACKAGE.to_owned(),
                        app_version: CLIENT_VERSION.to_owned(),
                        ..Default::default()
                    }),
                }),
                ..Default::default()
            };
            self.send("configure", &reply, now, out);
        } else if msg.remote_set_active.is_some() {
            let active = self
                .configured
                .as_ref()
                .map_or(self.requested, |c| c.active);
            let reply = RemoteMessage {
                remote_set_active: Some(RemoteSetActive {
                    active: active.bits(),
                }),
                ..Default::default()
            };
            self.send("set_active", &reply, now, out);
        } else if let Some(inject) = msg.remote_ime_key_inject {
            let app = inject
                .app_info
                .map(|info| info.app_package)
                .unwrap_or_default();
            out.push(Output::Report(Report::CurrentApp(app)));
        } else if let Some(volume) = msg.remote_set_volume_level {
            out.push(Output::Report(Report::Volume(Volume {
                level: volume.volume_level,
                max: volume.volume_max,
                muted: volume.volume_muted,
            })));
        } else if let Some(start) = msg.remote_start {
            self.on_remote_start(start.started, out);
        } else if let Some(ping) = msg.remote_ping_request {
            let reply = RemoteMessage {
                remote_ping_response: Some(RemotePingResponse { val1: ping.val1 }),
                ..Default::default()
            };
            self.send("ping_response", &reply, now, out);
        } else if msg.remote_error.is_some() {
            warn!("the TV reported an error");
        } else if let Some(begin) = msg.remote_voice_begin {
            self.on_voice_begin(begin.session_id, now, out);
        } else {
            debug!(kind = kind(&msg), "message not handled");
        }
    }

    fn on_remote_start(&mut self, started: bool, out: &mut Vec<Output>) {
        if self.phase == Phase::Connecting {
            let Some(configured) = self.configured.clone() else {
                self.end(
                    Error::Protocol("the TV became ready without sending its configuration".into()),
                    out,
                );
                return;
            };
            self.phase = Phase::Ready;
            debug!("session ready");
            out.push(Output::Report(Report::Ready(Ready {
                device: configured.device,
                supported: configured.supported,
                active: configured.active,
                missing: Features::ESSENTIAL & !configured.supported,
            })));
        }
        out.push(Output::Report(Report::Power(started)));
    }

    fn on_voice_begin(&mut self, session: i32, now: Instant, out: &mut Vec<Output>) {
        let Some(request) = self.voice.begin(session) else {
            debug!("voice begin without a start; ignored");
            return;
        };
        let reply = RemoteMessage {
            remote_voice_begin: Some(RemoteVoiceBegin {
                session_id: session,
                ..Default::default()
            }),
            ..Default::default()
        };
        self.send("voice_begin", &reply, now, out);
        out.push(Output::Result(request, Ok(Reply::VoiceStarted(session))));
    }

    fn on_request(&mut self, id: RequestId, request: Request, now: Instant, out: &mut Vec<Output>) {
        let result = match request {
            Request::Key { key, direction } => {
                self.send_key(key, direction, now, out);
                Ok(Reply::Sent)
            }
            Request::LaunchApp(link) => {
                let msg = RemoteMessage {
                    remote_app_link_launch_request: Some(RemoteAppLinkLaunchRequest {
                        app_link: app_link(&link),
                    }),
                    ..Default::default()
                };
                self.send("app_link_launch_request", &msg, now, out);
                Ok(Reply::Sent)
            }
            Request::StartVoice { timeout } => {
                let granted = self.active().contains(Features::VOICE);
                match self.voice.start(granted, id, now, timeout) {
                    Ok(()) => {
                        // Answered by "voice begin", or by the deadline.
                        self.send_key(
                            RemoteKeyCode::KeycodeSearch.into(),
                            Direction::Short,
                            now,
                            out,
                        );
                        return;
                    }
                    Err(error) => Err(error),
                }
            }
            Request::VoiceAudio { session, audio } => self.voice.check_audio(session).map(|()| {
                for samples in voice::payloads(&audio) {
                    let msg = RemoteMessage {
                        remote_voice_payload: Some(RemoteVoicePayload {
                            session_id: session,
                            samples,
                        }),
                        ..Default::default()
                    };
                    self.send("voice_payload", &msg, now, out);
                }
                Reply::Sent
            }),
            Request::EndVoice { session } => {
                if self.voice.end(session) {
                    let msg = RemoteMessage {
                        remote_voice_end: Some(RemoteVoiceEnd {
                            session_id: session,
                        }),
                        ..Default::default()
                    };
                    self.send("voice_end", &msg, now, out);
                }
                Ok(Reply::Sent)
            }
        };
        out.push(Output::Result(id, result));
    }

    fn send_key(
        &mut self,
        key: KeyCode,
        direction: Direction,
        now: Instant,
        out: &mut Vec<Output>,
    ) {
        let msg = RemoteMessage {
            remote_key_inject: Some(RemoteKeyInject {
                key_code: key.value(),
                direction: direction as i32,
            }),
            ..Default::default()
        };
        self.send("key_inject", &msg, now, out);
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

/// The kind of a message, for the log: the name of its first field that is set.
fn kind(msg: &RemoteMessage) -> &'static str {
    let kinds = [
        (msg.remote_configure.is_some(), "configure"),
        (msg.remote_set_active.is_some(), "set_active"),
        (msg.remote_error.is_some(), "error"),
        (msg.remote_ping_request.is_some(), "ping_request"),
        (msg.remote_ping_response.is_some(), "ping_response"),
        (msg.remote_key_inject.is_some(), "key_inject"),
        (msg.remote_ime_key_inject.is_some(), "ime_key_inject"),
        (msg.remote_ime_batch_edit.is_some(), "ime_batch_edit"),
        (msg.remote_ime_show_request.is_some(), "ime_show_request"),
        (msg.remote_voice_begin.is_some(), "voice_begin"),
        (msg.remote_voice_payload.is_some(), "voice_payload"),
        (msg.remote_voice_end.is_some(), "voice_end"),
        (msg.remote_start.is_some(), "start"),
        (msg.remote_set_volume_level.is_some(), "set_volume_level"),
        (
            msg.remote_adjust_volume_level.is_some(),
            "adjust_volume_level",
        ),
        (
            msg.remote_set_preferred_audio_device.is_some(),
            "set_preferred_audio_device",
        ),
        (
            msg.remote_reset_preferred_audio_device.is_some(),
            "reset_preferred_audio_device",
        ),
        (
            msg.remote_app_link_launch_request.is_some(),
            "app_link_launch_request",
        ),
    ];
    kinds
        .iter()
        .find(|(set, _)| *set)
        .map_or("unknown", |(_, name)| name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ErrorKind;
    use crate::proto::remote::{
        RemoteAppInfo, RemoteError, RemoteImeKeyInject, RemotePingRequest, RemoteSetVolumeLevel,
        RemoteStart,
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

    fn frame(msg: &RemoteMessage) -> Input {
        Input::Frame(msg.encode_to_vec().into())
    }

    fn configure_msg(code1: i32) -> RemoteMessage {
        RemoteMessage {
            remote_configure: Some(RemoteConfigure {
                code1,
                device_info: Some(RemoteDeviceInfo {
                    vendor: "NVIDIA".into(),
                    model: "SHIELD Android TV".into(),
                    app_version: "1.2.3".into(),
                    ..Default::default()
                }),
            }),
            ..Default::default()
        }
    }

    fn set_active_msg(active: i32) -> RemoteMessage {
        RemoteMessage {
            remote_set_active: Some(RemoteSetActive { active }),
            ..Default::default()
        }
    }

    fn start_msg(started: bool) -> RemoteMessage {
        RemoteMessage {
            remote_start: Some(RemoteStart { started }),
            ..Default::default()
        }
    }

    fn voice_begin_msg(session_id: i32) -> RemoteMessage {
        RemoteMessage {
            remote_voice_begin: Some(RemoteVoiceBegin {
                session_id,
                ..Default::default()
            }),
            ..Default::default()
        }
    }

    /// The messages among the outputs, decoded.
    fn sent(outputs: &[Output]) -> Vec<RemoteMessage> {
        outputs
            .iter()
            .filter_map(|o| match o {
                Output::Send { frame, .. } => {
                    Some(RemoteMessage::decode_length_delimited(frame.clone()).expect("decodes"))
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

    /// A machine that has seen the TV's configuration with `code1`, not yet ready.
    fn configured(options: Options, code1: i32, now: Instant) -> SessionMachine {
        let mut m = SessionMachine::new(options, now);
        m.handle(frame(&configure_msg(code1)), now);
        m
    }

    /// A ready machine that asked for and was granted everything, voice included.
    fn ready(now: Instant) -> SessionMachine {
        let mut m = configured(options(true, true), ALL.0, now);
        m.handle(frame(&set_active_msg(622)), now);
        m.handle(frame(&start_msg(true)), now);
        assert!(m.is_ready());
        m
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
        let start = request(m, 1, Request::StartVoice { timeout: secs(1) }, now);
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
    fn the_negotiation_becomes_ready_at_remote_start() {
        let now = t0();
        let mut m = SessionMachine::new(Options::default(), now);
        assert_eq!(m.deadline(), Some(now + CONNECT_TIMEOUT));
        let out = m.handle(frame(&configure_msg(ALL.0)), now);
        assert_eq!(sent(&out).len(), 1);
        assert!(!m.is_ready());
        let out = m.handle(frame(&start_msg(true)), now + secs(1));
        assert!(m.is_ready());
        assert_eq!(
            reports(&out),
            [
                Report::Ready(Ready {
                    device: DeviceInfo {
                        manufacturer: "NVIDIA".into(),
                        model: "SHIELD Android TV".into(),
                        software_version: "1.2.3".into(),
                    },
                    supported: ALL,
                    active: Options::default().features(),
                    missing: Features::empty(),
                }),
                Report::Power(true),
            ]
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
        let inject = msg.remote_key_inject.expect("key inject");
        assert_eq!(inject.key_code, RemoteKeyCode::KeycodeDpadCenter as i32);
        assert_eq!(inject.direction, Direction::StartLong as i32);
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

    // --- 4.2: ported from test_remote.py -------------------------------------------------

    /// Ported from androidtvremote2 0.3.3, tests/test_remote.py::test_configure_reports_device_info_and_negotiates_features
    #[test]
    fn configure_reports_device_info_and_negotiates_features() {
        let now = t0();
        let mut m = SessionMachine::new(options(true, true), now);
        let out = m.handle(frame(&configure_msg(ALL.0)), now);
        let [reply] = sent(&out).try_into().expect("one reply");
        let configure = reply.remote_configure.expect("configure");
        assert_eq!(configure.code1, ALL.0);
        let info = configure.device_info.expect("device info");
        assert_eq!(info.package_name, "atvremote");
        assert_eq!(info.app_version, "1.0.0");
        assert_eq!((info.unknown1, info.unknown2.as_str()), (1, "1"));
        let out = m.handle(frame(&start_msg(true)), now);
        let Some(Report::Ready(ready)) = reports(&out).into_iter().next() else {
            panic!("ready first");
        };
        assert_eq!(
            ready.device,
            DeviceInfo {
                manufacturer: "NVIDIA".into(),
                model: "SHIELD Android TV".into(),
                software_version: "1.2.3".into(),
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
            reply.remote_configure.expect("configure").code1 & Features::VOICE.0,
            0
        );
        // A start is then refused.
        m.handle(frame(&start_msg(true)), now);
        let out = request(&mut m, 1, Request::StartVoice { timeout: secs(2) }, now);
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
            reply.remote_configure.expect("configure").code1 & Features::IME.0,
            0
        );
    }

    /// Ported from androidtvremote2 0.3.3, tests/test_remote.py::test_missing_essential_feature_is_logged_as_an_error
    #[test]
    fn missing_essential_feature_is_logged_as_an_error() {
        for missing in [Features::KEY, Features::APP_LINK] {
            let now = t0();
            let mut m = configured(Options::default(), (ALL & !missing).0, now);
            let out = m.handle(frame(&start_msg(true)), now);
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
        assert_eq!(reply.remote_configure.expect("configure").code1, ALL.0);
    }

    /// Ported from androidtvremote2 0.3.3, tests/test_remote.py::test_set_active_is_answered
    #[test]
    fn set_active_is_answered() {
        let now = t0();
        let mut m = configured(options(true, true), ALL.0, now);
        let out = m.handle(frame(&set_active_msg(622)), now);
        let [reply] = sent(&out).try_into().expect("one reply");
        assert_eq!(reply.remote_set_active.expect("set active").active, ALL.0);
    }

    /// Ported from androidtvremote2 0.3.3, tests/test_remote.py::test_ping_is_answered_with_the_same_value
    #[test]
    fn ping_is_answered_with_the_same_value() {
        let now = t0();
        let mut m = SessionMachine::new(Options::default(), now);
        let ping = RemoteMessage {
            remote_ping_request: Some(RemotePingRequest {
                val1: 4242,
                val2: 0,
            }),
            ..Default::default()
        };
        let out = m.handle(frame(&ping), now);
        let [reply] = sent(&out).try_into().expect("one reply");
        assert_eq!(
            reply.remote_ping_response.expect("ping response").val1,
            4242
        );
    }

    /// Ported from androidtvremote2 0.3.3, tests/test_remote.py::test_remote_start_updates_is_on_and_resolves_the_future
    #[test]
    fn remote_start_updates_is_on_and_resolves_the_future() {
        let now = t0();
        let mut m = configured(Options::default(), ALL.0, now);
        let first = m.handle(frame(&start_msg(true)), now);
        assert!(m.is_ready());
        let second = m.handle(frame(&start_msg(false)), now);
        let first_reports = reports(&first);
        assert!(matches!(
            first_reports.as_slice(),
            [Report::Ready(_), Report::Power(true)]
        ));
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
        let msg = RemoteMessage {
            remote_ime_key_inject: Some(RemoteImeKeyInject {
                app_info: Some(RemoteAppInfo {
                    app_package: "com.google.android.youtube.tv".into(),
                    ..Default::default()
                }),
                text_field_status: None,
            }),
            ..Default::default()
        };
        let out = m.handle(frame(&msg), now);
        assert_eq!(
            reports(&out),
            [Report::CurrentApp("com.google.android.youtube.tv".into())]
        );
    }

    /// Ported from androidtvremote2 0.3.3, tests/test_remote.py::test_volume_level_updates_volume_info
    #[test]
    fn volume_level_updates_volume_info() {
        let now = t0();
        let mut m = SessionMachine::new(Options::default(), now);
        let msg = RemoteMessage {
            remote_set_volume_level: Some(RemoteSetVolumeLevel {
                volume_level: 12,
                volume_max: 100,
                volume_muted: true,
                ..Default::default()
            }),
            ..Default::default()
        };
        let out = m.handle(frame(&msg), now);
        assert_eq!(
            reports(&out),
            [Report::Volume(Volume {
                level: 12,
                max: 100,
                muted: true,
            })]
        );
    }

    /// Ported from androidtvremote2 0.3.3, tests/test_remote.py::test_remote_error_is_logged_as_an_error
    #[test]
    fn remote_error_is_logged_as_an_error() {
        let now = t0();
        let mut m = ready(now);
        let msg = RemoteMessage {
            remote_error: Some(Box::new(RemoteError {
                value: true,
                message: None,
            })),
            ..Default::default()
        };
        assert!(m.handle(frame(&msg), now).is_empty());
        assert!(m.is_ready());
    }

    /// Ported from androidtvremote2 0.3.3, tests/test_remote.py::test_unhandled_message_is_logged_and_ignored
    #[test]
    fn unhandled_message_is_logged_and_ignored() {
        let now = t0();
        let mut m = ready(now);
        let msg = RemoteMessage {
            remote_app_link_launch_request: Some(RemoteAppLinkLaunchRequest {
                app_link: "https://example.com".into(),
            }),
            ..Default::default()
        };
        assert_eq!(kind(&msg), "app_link_launch_request");
        assert!(m.handle(frame(&msg), now).is_empty());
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
            let inject = msg.remote_key_inject.expect("key inject");
            assert_eq!(inject.key_code, expected, "{name}");
            assert_eq!(inject.direction, Direction::Short as i32);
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
                msg.remote_app_link_launch_request
                    .expect("app link")
                    .app_link,
                "https://www.youtube.com"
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
                    msg.remote_app_link_launch_request
                        .expect("app link")
                        .app_link,
                    expected,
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
    }

    // --- 4.5: voice, ported from test_remote.py and test_voice_stream.py ------------------

    /// Ported from androidtvremote2 0.3.3, tests/test_remote.py::test_start_voice_sends_search_then_voice_begin
    #[test]
    fn start_voice_sends_search_then_voice_begin() {
        let now = t0();
        let mut m = ready(now);
        let start = request(&mut m, 1, Request::StartVoice { timeout: secs(1) }, now);
        let [search] = sent(&start).try_into().expect("one message");
        let search = search.remote_key_inject.expect("key inject");
        assert_eq!(search.key_code, RemoteKeyCode::KeycodeSearch as i32);
        assert_eq!(search.direction, Direction::Short as i32);
        assert_eq!(m.deadline(), Some(now + secs(1)));

        let begun = m.handle(frame(&voice_begin_msg(77)), now);
        let [begin] = sent(&begun).try_into().expect("one message");
        assert_eq!(
            begin.remote_voice_begin.expect("voice begin").session_id,
            77
        );
        assert!(matches!(
            results(begun).as_slice(),
            [(1, Ok(Reply::VoiceStarted(77)))]
        ));
        assert_eq!(m.voice_session(), Some(77));
    }

    /// Ported from androidtvremote2 0.3.3, tests/test_remote.py::test_start_voice_times_out_without_a_response
    #[test]
    fn start_voice_times_out_without_a_response() {
        let now = t0();
        let mut m = ready(now);
        let limit = Duration::from_millis(10);
        request(&mut m, 1, Request::StartVoice { timeout: limit }, now);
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
        let out = request(&mut m, 2, Request::StartVoice { timeout: secs(1) }, now);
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
        request(&mut m, 1, Request::StartVoice { timeout: secs(1) }, now);
        let out = request(&mut m, 2, Request::StartVoice { timeout: secs(1) }, now);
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
        let out = request(&mut m, 3, Request::StartVoice { timeout: secs(1) }, now);
        assert!(sent(&out).is_empty());
        assert!(matches!(results(out).as_slice(), [(3, Err(_))]));
    }

    #[test]
    fn losing_the_connection_fails_a_waiting_start() {
        let now = t0();
        let mut m = ready(now);
        request(&mut m, 1, Request::StartVoice { timeout: secs(1) }, now);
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
        assert_eq!(end.remote_voice_end.expect("voice end").session_id, 77);
        assert_eq!(m.voice_session(), None);
    }

    /// Ported from androidtvremote2 0.3.3, tests/test_remote.py::test_voice_chunks_are_split_and_padded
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
            open_voice(&mut m, 77, now);
            let out = audio(&mut m, 77, size, now);
            let payloads: Vec<Vec<u8>> = sent(&out)
                .into_iter()
                .map(|msg| msg.remote_voice_payload.expect("payload").samples)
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
    #[test]
    fn voice_chunk_payloads_carry_the_session_id() {
        let now = t0();
        let mut m = ready(now);
        open_voice(&mut m, 12, now);
        let out = audio(&mut m, 12, 2 * voice::MAX_PAYLOAD, now);
        let ids: Vec<i32> = sent(&out)
            .into_iter()
            .map(|msg| msg.remote_voice_payload.expect("payload").session_id)
            .collect();
        assert_eq!(ids, [12, 12]);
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

    /// Ported from androidtvremote2 0.3.3, tests/test_remote.py::test_unexpected_voice_begin_is_ignored
    #[test]
    fn unexpected_voice_begin_is_ignored() {
        let now = t0();
        let mut m = ready(now);
        assert!(m.handle(frame(&voice_begin_msg(3)), now).is_empty());
        assert_eq!(m.voice_session(), None);
        assert!(m.is_ready());
    }

    /// Ported from androidtvremote2 0.3.3, tests/test_voice_stream.py::test_send_chunk_forwards_to_the_protocol
    #[test]
    fn send_chunk_forwards_to_the_protocol() {
        let now = t0();
        let mut m = ready(now);
        open_voice(&mut m, 42, now);
        let out = audio(&mut m, 42, voice::MIN_PAYLOAD, now);
        let [msg] = sent(&out).try_into().expect("one message");
        let payload = msg.remote_voice_payload.expect("payload");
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
        assert_eq!(end.remote_voice_end.expect("voice end").session_id, 42);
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

        #[derive(Debug, Clone)]
        enum Step {
            Frame(Vec<u8>),
            Message(Box<RemoteMessage>),
            Request(Request),
            Advance(u64),
            Ended,
        }

        fn message() -> impl Strategy<Value = RemoteMessage> {
            prop_oneof![
                1 => any::<i32>().prop_map(configure_msg),
                1 => Just(configure_msg(ALL.0)),
                1 => any::<i32>().prop_map(set_active_msg),
                1 => any::<bool>().prop_map(start_msg),
                4 => (0..4i32).prop_map(voice_begin_msg),
                1 => any::<i32>().prop_map(|val1| RemoteMessage {
                    remote_ping_request: Some(RemotePingRequest { val1, val2: 0 }),
                    ..Default::default()
                }),
                1 => (any::<u32>(), any::<u32>(), any::<bool>()).prop_map(|(level, max, muted)| {
                    RemoteMessage {
                        remote_set_volume_level: Some(RemoteSetVolumeLevel {
                            volume_level: level,
                            volume_max: max,
                            volume_muted: muted,
                            ..Default::default()
                        }),
                        ..Default::default()
                    }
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
                3 => (0..5_000u64).prop_map(|ms| Request::StartVoice {
                    timeout: Duration::from_millis(ms),
                }),
                3 => (0..4i32, 0..70_000usize).prop_map(|(session, len)| Request::VoiceAudio {
                    session,
                    audio: Bytes::from(vec![1u8; len]),
                }),
                1 => (0..4i32).prop_map(|session| Request::EndVoice { session }),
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
            /// session; every payload has 8192 to 20480 bytes; no deadline is later than 16 s
            /// after the last activity.
            #[test]
            fn the_session_machine_keeps_its_bounds(
                voice in proptest::bool::weighted(0.8),
                negotiated in proptest::bool::weighted(0.7),
                steps in proptest::collection::vec(step(), 0..60),
            ) {
                // Most runs start ready, so that voice sessions are opened often.
                let prefix = [
                    Step::Message(Box::new(configure_msg(ALL.0))),
                    Step::Message(Box::new(start_msg(true))),
                ];
                let prefix = if negotiated { &prefix[..] } else { &[] };
                let steps = prefix.iter().cloned().chain(steps);
                let start = t0();
                let mut now = start;
                let mut m = SessionMachine::new(options(true, voice), now);
                let mut last_activity = now;
                let mut open: Option<i32> = None;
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
                        Step::Request(request) => Input::Request(id, request),
                        Step::Advance(ms) => {
                            now += Duration::from_millis(ms);
                            Input::Tick
                        }
                        Step::Ended => Input::ConnectionEnded(Error::ConnectionClosed),
                    };
                    let ended_before = m.has_ended();
                    let outputs = m.handle(input, now);
                    for output in &outputs {
                        match output {
                            Output::Send { kind, frame } => {
                                last_activity = now;
                                let msg = RemoteMessage::decode_length_delimited(frame.clone())
                                    .expect("our own frames decode");
                                if let Some(payload) = msg.remote_voice_payload {
                                    prop_assert_eq!(*kind, "voice_payload");
                                    prop_assert!((voice::MIN_PAYLOAD..=voice::MAX_PAYLOAD)
                                        .contains(&payload.samples.len()));
                                    prop_assert_eq!(Some(payload.session_id), open);
                                }
                                if let Some(end) = msg.remote_voice_end {
                                    prop_assert_eq!(Some(end.session_id), open);
                                    open = None;
                                }
                            }
                            Output::Result(_, Ok(Reply::VoiceStarted(session))) => {
                                prop_assert_eq!(open, None, "a second voice session");
                                open = Some(*session);
                            }
                            Output::Close(_) => {
                                prop_assert!(!ended_before, "closed twice");
                                open = None;
                            }
                            _ => {}
                        }
                    }
                    prop_assert_eq!(m.voice_session(), open);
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
