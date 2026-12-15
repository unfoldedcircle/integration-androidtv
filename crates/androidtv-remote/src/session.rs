//! A session with the remote service of an Android TV.
//!
//! [`Session::connect`] establishes the connection and returns once the TV is ready for
//! commands. A task then owns the connection: it answers the TV's pings, keeps the
//! [`State`] up to date and sends the commands given to the [`Session`]. The session ends when
//! the `Session` is dropped, when the TV closes the connection, or when nothing was exchanged
//! for [`IDLE_TIMEOUT`]; [`Session::closed`] tells why.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use std::fmt;
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use tokio::net::TcpStream;
use tokio::sync::{mpsc, oneshot, watch};
use tokio::task::JoinHandle;
use tokio::time::Instant;
use tokio_rustls::client::TlsStream;
use tokio_util::codec::Framed;
use tracing::{debug, warn};

use crate::framing::ProtobufCodec;
use crate::keycode::{Direction, KeyCode};
use crate::proto::remote::{
    RemoteAppLinkLaunchRequest, RemoteConfigure, RemoteDeviceInfo, RemoteKeyInject, RemoteMessage,
    RemotePingResponse, RemoteSetActive,
};
use crate::tls::TlsInfo;
use crate::{Error, Identity, tls};

/// The connection is closed when no message was received or sent for this long.
///
/// The TV pings every five seconds while no command is sent, and itself closes a connection
/// after three unanswered pings.
pub const IDLE_TIMEOUT: Duration = Duration::from_secs(16);

/// Commands waiting to be written. A command is a few bytes; the bound only limits how far a
/// caller can run ahead of a stalled connection.
const COMMAND_QUEUE: usize = 16;

/// What the client says about itself, as the reference clients do.
const CLIENT_PACKAGE: &str = "atvremote";
const CLIENT_VERSION: &str = "1.0.0";

/// Prefix that turns an app identifier into a link the TV can launch.
const MARKET_LINK: &str = "market://launch?id=";

/// A set of protocol features, as negotiated with the TV.
#[derive(Clone, Copy, PartialEq, Eq, Default)]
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

    const NAMES: [(Self, &'static str); 7] = [
        (Self::PING, "ping"),
        (Self::KEY, "key"),
        (Self::IME, "ime"),
        (Self::VOICE, "voice"),
        (Self::POWER, "power"),
        (Self::VOLUME, "volume"),
        (Self::APP_LINK, "app_link"),
    ];

    /// Whether every feature of `other` is in this set.
    #[must_use]
    pub fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    /// The raw bits as exchanged with the TV.
    #[must_use]
    pub fn bits(self) -> i32 {
        self.0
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
#[derive(Debug, Clone, Copy)]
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
            timeout: Duration::from_secs(10),
        }
    }
}

impl Options {
    fn features(self) -> Features {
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

/// The state of the TV, kept up to date while the session lasts.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct State {
    /// Whether the TV is on.
    pub is_on: bool,
    /// Package name of the app in the foreground; empty until the TV reported one.
    pub current_app: String,
    /// Volume; `None` until the TV reported it.
    pub volume: Option<Volume>,
}

/// What is known once a session is established.
#[derive(Debug, Clone)]
pub struct SessionInfo {
    /// What the TV reports about itself.
    pub device: DeviceInfo,
    /// Features the TV supports.
    pub supported: Features,
    /// Features in use: the supported ones that were asked for.
    pub active: Features,
    /// What the TLS handshake negotiated.
    pub tls: TlsInfo,
}

enum Command {
    Send(Box<RemoteMessage>, oneshot::Sender<Result<(), Error>>),
}

/// An established session. Dropping it closes the connection.
#[derive(Debug)]
pub struct Session {
    commands: mpsc::Sender<Command>,
    state: watch::Receiver<State>,
    info: SessionInfo,
    task: JoinHandle<Error>,
}

impl fmt::Debug for Command {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Command::Send")
    }
}

impl Session {
    /// Connects to the remote service of the TV at `host` and waits until it is ready.
    ///
    /// `port` is [`REMOTE_PORT`](crate::REMOTE_PORT) on a real TV.
    ///
    /// # Errors
    ///
    /// The errors of [`tls::connect`]; [`Error::Unauthorized`] if the TV does not know the
    /// identity; [`Error::Timeout`] if the TV does not become ready within `options.timeout`.
    pub async fn connect(
        host: &str,
        port: u16,
        identity: &Identity,
        options: Options,
    ) -> Result<Self, Error> {
        let deadline = Instant::now() + options.timeout;
        let tls::Connection { stream, info: tls } =
            tls::connect(host, port, identity, options.timeout).await?;
        let (state_tx, mut state) = watch::channel(State::default());
        let mut connection = Connection {
            framed: Framed::new(stream, ProtobufCodec::default()),
            state: state_tx,
            requested: options.features(),
            configured: None,
            started: false,
        };

        // The TV opens with its configuration and reports its power state once it accepts
        // commands. A TV that does not know the identity closes the connection here instead.
        while !connection.started {
            let msg = tokio::time::timeout_at(deadline, connection.framed.next())
                .await
                .map_err(|_| Error::Timeout(options.timeout, "waiting for the TV to become ready"))?
                .ok_or(Error::ConnectionClosed)??;
            connection.handle(msg).await?;
        }
        let Configured {
            device,
            supported,
            active,
        } = connection.configured.clone().ok_or_else(|| {
            Error::Protocol("the TV became ready without sending its configuration".into())
        })?;

        // What the TV reported while connecting is the initial state, not a change.
        state.mark_unchanged();

        let (commands, command_rx) = mpsc::channel(COMMAND_QUEUE);
        let task = tokio::spawn(connection.run(command_rx));
        Ok(Self {
            commands,
            state,
            info: SessionInfo {
                device,
                supported,
                active,
                tls,
            },
            task,
        })
    }

    /// What was learned while connecting.
    #[must_use]
    pub fn info(&self) -> &SessionInfo {
        &self.info
    }

    /// The state of the TV. The receiver sees every later change; when the session has ended,
    /// waiting for a change returns an error.
    #[must_use]
    pub fn state(&self) -> watch::Receiver<State> {
        self.state.clone()
    }

    /// Sends a key press.
    ///
    /// Returns once the key press was written to the connection. The protocol has no
    /// acknowledgement: `Ok` does not mean the TV acted on it.
    ///
    /// # Errors
    ///
    /// The reason the session ended, if it has.
    pub async fn key(&self, key: KeyCode, direction: Direction) -> Result<(), Error> {
        self.send(RemoteMessage {
            remote_key_inject: Some(RemoteKeyInject {
                key_code: key.value(),
                direction: direction as i32,
            }),
            ..Default::default()
        })
        .await
    }

    /// Launches an app. `app` is a link the TV understands (`https://…`, `market://…`, an app's
    /// own scheme) or an app identifier such as `com.netflix.ninja`.
    ///
    /// # Errors
    ///
    /// The reason the session ended, if it has.
    pub async fn launch_app(&self, app: &str) -> Result<(), Error> {
        self.send(RemoteMessage {
            remote_app_link_launch_request: Some(RemoteAppLinkLaunchRequest {
                app_link: app_link(app),
            }),
            ..Default::default()
        })
        .await
    }

    /// Waits for the session to end and returns the reason.
    pub async fn closed(&mut self) -> Error {
        match (&mut self.task).await {
            Ok(reason) => reason,
            Err(join) => Error::Protocol(format!("the session task failed: {join}")),
        }
    }

    async fn send(&self, msg: RemoteMessage) -> Result<(), Error> {
        let (done, written) = oneshot::channel();
        // Both channels close only when the task has ended.
        if self
            .commands
            .send(Command::Send(Box::new(msg), done))
            .await
            .is_err()
        {
            return Err(Error::ConnectionClosed);
        }
        written.await.unwrap_or(Err(Error::ConnectionClosed))
    }
}

impl Drop for Session {
    /// Ends the session task. It would end by itself once the command channel is closed; aborting
    /// makes the connection close without waiting for the task to be scheduled.
    fn drop(&mut self) {
        self.task.abort();
    }
}

#[derive(Debug, Clone)]
struct Configured {
    device: DeviceInfo,
    supported: Features,
    active: Features,
}

/// The connection and what the task that owns it keeps track of.
struct Connection {
    framed: Framed<TlsStream<TcpStream>, ProtobufCodec<RemoteMessage>>,
    state: watch::Sender<State>,
    requested: Features,
    configured: Option<Configured>,
    started: bool,
}

impl Connection {
    /// Serves the connection until it ends, and returns why.
    async fn run(mut self, mut commands: mpsc::Receiver<Command>) -> Error {
        let idle = tokio::time::sleep(IDLE_TIMEOUT);
        tokio::pin!(idle);
        loop {
            tokio::select! {
                received = self.framed.next() => {
                    let result = match received {
                        Some(Ok(msg)) => self.handle(msg).await,
                        Some(Err(e)) => Err(e),
                        None => Err(Error::ConnectionClosed),
                    };
                    if let Err(e) = result {
                        return e;
                    }
                }
                command = commands.recv() => {
                    let Some(Command::Send(msg, done)) = command else {
                        // The session was dropped.
                        return Error::ConnectionClosed;
                    };
                    match self.framed.send(*msg).await {
                        Ok(()) => {
                            // The caller may have given up waiting; that is not an error here.
                            let _ = done.send(Ok(()));
                        }
                        Err(e) => {
                            let _ = done.send(Err(Error::ConnectionClosed));
                            return e;
                        }
                    }
                }
                () = &mut idle => return Error::Idle(IDLE_TIMEOUT),
            }
            idle.as_mut().reset(Instant::now() + IDLE_TIMEOUT);
        }
    }

    /// Acts on a message from the TV: updates the state and sends the answer, if it needs one.
    async fn handle(&mut self, msg: RemoteMessage) -> Result<(), Error> {
        if let Some(configure) = msg.remote_configure {
            let device = configure.device_info.unwrap_or_default();
            let supported = Features(configure.code1);
            let active = self.requested & supported;
            if !supported.contains(Features::KEY) || !supported.contains(Features::APP_LINK) {
                warn!(
                    ?supported,
                    "the TV does not support key presses or app links"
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
            return self
                .reply(RemoteMessage {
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
                })
                .await;
        }
        if msg.remote_set_active.is_some() {
            let active = self
                .configured
                .as_ref()
                .map_or(self.requested, |c| c.active);
            return self
                .reply(RemoteMessage {
                    remote_set_active: Some(RemoteSetActive {
                        active: active.bits(),
                    }),
                    ..Default::default()
                })
                .await;
        }
        if let Some(ping) = msg.remote_ping_request {
            return self
                .reply(RemoteMessage {
                    remote_ping_response: Some(RemotePingResponse { val1: ping.val1 }),
                    ..Default::default()
                })
                .await;
        }
        if let Some(start) = msg.remote_start {
            self.started = true;
            self.state
                .send_if_modified(|state| replace(&mut state.is_on, start.started));
        } else if let Some(inject) = msg.remote_ime_key_inject {
            let app = inject
                .app_info
                .map(|info| info.app_package)
                .unwrap_or_default();
            self.state
                .send_if_modified(|state| replace(&mut state.current_app, app));
        } else if let Some(volume) = msg.remote_set_volume_level {
            let volume = Some(Volume {
                level: volume.volume_level,
                max: volume.volume_max,
                muted: volume.volume_muted,
            });
            self.state
                .send_if_modified(|state| replace(&mut state.volume, volume));
        } else if let Some(error) = msg.remote_error {
            warn!(?error, "the TV reported an error");
        } else {
            debug!(?msg, "message not handled");
        }
        Ok(())
    }

    async fn reply(&mut self, msg: RemoteMessage) -> Result<(), Error> {
        self.framed.send(msg).await
    }
}

/// Stores `new` in `slot` and tells whether that changed the value.
fn replace<T: PartialEq>(slot: &mut T, new: T) -> bool {
    if *slot == new {
        false
    } else {
        *slot = new;
        true
    }
}

/// Turns an app identifier into a link; a link is passed on unchanged.
fn app_link(app: &str) -> String {
    if has_scheme(app) {
        app.to_owned()
    } else {
        format!("{MARKET_LINK}{app}")
    }
}

/// Whether `text` starts with a URI scheme (RFC 3986): a letter, then letters, digits, `+`, `-`
/// or `.`, then a colon.
fn has_scheme(text: &str) -> bool {
    let Some((scheme, _)) = text.split_once(':') else {
        return false;
    };
    let mut chars = scheme.chars();
    chars.next().is_some_and(|c| c.is_ascii_alphabetic())
        && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_app_identifier_becomes_a_market_link() {
        assert_eq!(
            app_link("com.netflix.ninja"),
            "market://launch?id=com.netflix.ninja"
        );
    }

    #[test]
    fn a_link_is_passed_on_unchanged() {
        for link in [
            "https://www.netflix.com/title",
            "market://launch?id=x",
            "vnd.youtube:abc",
        ] {
            assert_eq!(app_link(link), link);
        }
    }

    #[test]
    fn a_colon_alone_does_not_make_a_scheme() {
        assert_eq!(app_link("1app:x"), "market://launch?id=1app:x");
        assert_eq!(app_link(":x"), "market://launch?id=:x");
    }

    #[test]
    fn requested_features_follow_the_options() {
        let base = Options {
            ime: false,
            voice: false,
            ..Options::default()
        }
        .features();
        assert!(base.contains(
            Features::KEY
                | Features::PING
                | Features::POWER
                | Features::VOLUME
                | Features::APP_LINK
        ));
        assert!(!base.contains(Features::IME) && !base.contains(Features::VOICE));
        assert!(
            Options {
                voice: true,
                ..Options::default()
            }
            .features()
            .contains(Features::VOICE | Features::IME)
        );
    }

    #[test]
    fn features_print_their_names_and_unknown_bits() {
        assert_eq!(
            format!("{:?}", Features::KEY | Features::VOICE),
            "key voice"
        );
        assert_eq!(format!("{:?}", Features(0b1_0010)), "key +0x10");
    }

    #[test]
    fn replace_reports_changes_only() {
        let mut value = 1;
        assert!(!replace(&mut value, 1));
        assert!(replace(&mut value, 2));
        assert_eq!(value, 2);
    }
}
