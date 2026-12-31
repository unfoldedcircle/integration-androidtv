//! A simulated Google Cast receiver: the Cast channel of a TV on a TLS port of its own (design
//! D12 of the change cast-media-info).
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.
//!
//! The receiver is driven by status, not by messages: the test sets the running app, the media
//! status and the volume, and the receiver reports them as a Cast receiver does. It answers
//! CONNECT, PING and GET_STATUS, records SEEK and SET_VOLUME with their values and answers them
//! with a status. It is built on the public `framing` and `message` modules of `google-cast`, so it
//! speaks the frames the client reads.

use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use google_cast::framing::{FrameDecoder, encode};
use google_cast::message::{Inbound, json, read};
use google_cast::{NS_CONNECTION, NS_HEARTBEAT, NS_MEDIA, NS_RECEIVER, RECEIVER};
use serde_json::{Map, Value, json as j};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::watch;
use tokio::task::{JoinHandle, JoinSet};
use tokio_rustls::TlsAcceptor;
use tokio_rustls::server::TlsStream;

use crate::TvCertificate;

/// The destination of a status that is sent to every sender.
const EVERY_SENDER: &str = "*";

/// How long closing waits for the client to take the TLS close message.
const CLOSE_TIMEOUT: Duration = Duration::from_secs(1);

/// How long the port waits after a failed accept before it accepts again.
const ACCEPT_RETRY: Duration = Duration::from_millis(10);

/// How many bytes one read takes at most.
const READ_SIZE: usize = 8 * 1024;

/// The commands every simulated player supports, as the bit mask of the protocol: pause, seek,
/// volume and mute.
const SUPPORTED_MEDIA_COMMANDS: u64 = 15;

/// An app that runs on the receiver.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CastApp {
    /// The app's id, for example `CC1AD845`.
    pub app_id: String,
    /// The app's name.
    pub display_name: String,
    /// The session of the app.
    pub session_id: String,
    /// Where messages to the app go.
    pub transport_id: String,
    /// Whether the app talks on the media namespace, so that a client follows it.
    pub media: bool,
}

impl CastApp {
    /// An app with the media namespace, its transport named after its session.
    #[must_use]
    pub fn new(app_id: &str, display_name: &str, session_id: &str) -> Self {
        Self {
            app_id: app_id.to_owned(),
            display_name: display_name.to_owned(),
            session_id: session_id.to_owned(),
            transport_id: format!("transport-{session_id}"),
            media: true,
        }
    }

    /// The same app without the media namespace, as an app started from the launcher.
    #[must_use]
    pub fn without_media(mut self) -> Self {
        self.media = false;
        self
    }
}

/// What the player of the running app reports.
#[derive(Debug, Clone, PartialEq)]
pub struct CastMedia {
    /// The state of the player: `PLAYING`, `PAUSED`, `BUFFERING`, `IDLE` or any other text.
    pub player_state: String,
    /// The position in seconds; `None` leaves it out of the status.
    pub current_time: Option<f64>,
    /// How fast it plays; `None` leaves it out. 0 is an app that loads after a seek.
    pub playback_rate: Option<f64>,
    /// The length of the media in seconds; `None` leaves it out.
    pub duration: Option<f64>,
    /// The media session a seek names.
    pub media_session_id: i64,
    /// What plays; `None` leaves it out of the status.
    pub metadata: Option<CastMetadata>,
}

impl Default for CastMedia {
    /// A player that plays at 0 s, in media session 1, without duration and metadata.
    fn default() -> Self {
        Self {
            player_state: "PLAYING".to_owned(),
            current_time: Some(0.0),
            playback_rate: None,
            duration: None,
            media_session_id: 1,
            metadata: None,
        }
    }
}

/// What plays.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CastMetadata {
    /// The kind of media as the number of the protocol: 0 generic, 1 movie, 2 TV show, 3 music
    /// track, 4 photo.
    pub metadata_type: Option<i64>,
    /// The title.
    pub title: Option<String>,
    /// The artist.
    pub artist: Option<String>,
    /// The album.
    pub album_name: Option<String>,
    /// The addresses of the images, in order.
    pub images: Vec<String>,
}

/// The volume of the receiver.
#[derive(Debug, Clone, PartialEq)]
pub struct CastVolume {
    /// The level from 0 to 1; `None` leaves it out, as when an audio system controls the volume.
    pub level: Option<f64>,
    /// Whether the sound is muted; `None` leaves it out.
    pub muted: Option<bool>,
    /// `attenuation`, `fixed` or `master`; `None` leaves it out.
    pub control_type: Option<String>,
    /// The step of the receiver's own keys; `None` leaves it out.
    pub step_interval: Option<f64>,
}

impl Default for CastVolume {
    /// Half the range, not muted, `attenuation`, a step of 0.05.
    fn default() -> Self {
        Self {
            level: Some(0.5),
            muted: Some(false),
            control_type: Some("attenuation".to_owned()),
            step_interval: Some(0.05),
        }
    }
}

/// What happened at the receiver since it started.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CastRecord {
    /// TLS connections the receiver served.
    pub connections: usize,
    /// Connections open now.
    pub open: usize,
    /// The positions of the SEEK requests taken, in order.
    pub seeks: Vec<f64>,
    /// The levels of the SET_VOLUME requests taken, in order.
    pub levels: Vec<f64>,
    /// The mute states of the SET_VOLUME requests taken, in order.
    pub mutes: Vec<bool>,
    /// The requests answered with an error type.
    pub refused: usize,
}

/// What the receiver reports.
#[derive(Debug, Clone, Default, PartialEq)]
struct Status {
    app: Option<CastApp>,
    media: Option<CastMedia>,
    volume: CastVolume,
}

/// What the port and its connections share with the [`SimulatedCast`].
struct Shared {
    status: watch::Sender<Status>,
    record: watch::Sender<CastRecord>,
    /// The error type the next SEEK or SET_VOLUME is answered with.
    refuse_next: Mutex<Option<String>>,
    /// While set, PING is not answered.
    silent: AtomicBool,
    /// While set, new connections are closed before the handshake.
    refusing: AtomicBool,
    /// Every change closes the connections that are open.
    close: watch::Sender<u64>,
}

/// A Google Cast receiver on the loopback interface that serves by itself, presenting a TV's
/// certificate and asking for no client certificate. Dropping it closes the port and every
/// connection.
pub struct SimulatedCast {
    port: u16,
    shared: Arc<Shared>,
    task: JoinHandle<()>,
}

impl std::fmt::Debug for SimulatedCast {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SimulatedCast")
            .field("port", &self.port)
            .finish_non_exhaustive()
    }
}

impl SimulatedCast {
    /// Starts the receiver on a free port of `127.0.0.1`, presenting `certificate`. It runs no
    /// app and has the [default volume](CastVolume::default).
    ///
    /// # Panics
    ///
    /// If no loopback port can be bound.
    pub async fn start(certificate: &TvCertificate) -> Self {
        let acceptor = TlsAcceptor::from(Arc::new(certificate.cast_server_config()));
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let port = listener.local_addr().expect("address").port();
        let shared = Arc::new(Shared {
            status: watch::channel(Status::default()).0,
            record: watch::channel(CastRecord::default()).0,
            refuse_next: Mutex::new(None),
            silent: AtomicBool::new(false),
            refusing: AtomicBool::new(false),
            close: watch::channel(0).0,
        });
        let task = tokio::spawn(accept_loop(listener, acceptor, Arc::clone(&shared)));
        Self { port, shared, task }
    }

    /// The address the receiver listens on.
    #[must_use]
    pub fn address(&self) -> &'static str {
        "127.0.0.1"
    }

    /// The port of the receiver.
    #[must_use]
    pub fn port(&self) -> u16 {
        self.port
    }

    /// Runs `app`, or none, and reports it to the open connections.
    pub fn set_app(&self, app: Option<CastApp>) {
        self.shared.status.send_modify(|s| s.app = app);
    }

    /// Sets what the player of the running app reports, or that it reports nothing, and reports
    /// it to the connections that joined the app.
    pub fn set_media(&self, media: Option<CastMedia>) {
        self.shared.status.send_modify(|s| s.media = media);
    }

    /// Changes what the player of the running app reports, as `change` says.
    ///
    /// # Panics
    ///
    /// If no media is set.
    pub fn change_media(&self, change: impl FnOnce(&mut CastMedia)) {
        self.shared
            .status
            .send_modify(|s| change(s.media.as_mut().expect("media is set")));
    }

    /// The same without reporting it: a client learns it when it asks, as when the user leaves a
    /// video in YouTube.
    ///
    /// # Panics
    ///
    /// If no media is set.
    pub fn change_media_silently(&self, change: impl FnOnce(&mut CastMedia)) {
        self.shared.status.send_if_modified(|s| {
            change(s.media.as_mut().expect("media is set"));
            false
        });
    }

    /// Sets the volume and reports it to the open connections.
    pub fn set_volume(&self, volume: CastVolume) {
        self.shared.status.send_modify(|s| s.volume = volume);
    }

    /// Answers the next SEEK or SET_VOLUME with the error type `kind`, for example
    /// `INVALID_REQUEST`, and changes nothing.
    pub fn refuse_next(&self, kind: &str) {
        *self
            .shared
            .refuse_next
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(kind.to_owned());
    }

    /// While `silent`, PING is not answered, as a receiver that stopped working.
    pub fn silence(&self, silent: bool) {
        self.shared.silent.store(silent, Ordering::SeqCst);
    }

    /// While `refusing`, new connections are closed before the TLS handshake, as a TV whose Cast
    /// port is closed. Open connections stay.
    pub fn refuse_connections(&self, refusing: bool) {
        self.shared.refusing.store(refusing, Ordering::SeqCst);
    }

    /// Closes the connections open now, with a TLS close.
    pub fn close_connections(&self) {
        self.shared.close.send_modify(|n| *n += 1);
    }

    /// What happened so far.
    #[must_use]
    pub fn record(&self) -> CastRecord {
        self.shared.record.borrow().clone()
    }

    /// Waits until what happened satisfies `condition`, and returns it. Wrap it in a timeout.
    ///
    /// # Panics
    ///
    /// Never: the receiver holds the record while it lives.
    pub async fn wait_for(&self, condition: impl FnMut(&CastRecord) -> bool) -> CastRecord {
        let mut record = self.shared.record.subscribe();
        let seen = record
            .wait_for(condition)
            .await
            .expect("the receiver is alive");
        seen.clone()
    }
}

impl Drop for SimulatedCast {
    /// Closes the port and every connection.
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// Accepts connections and serves each in its own task, the handshake included. The tasks end
/// with the loop.
async fn accept_loop(listener: TcpListener, acceptor: TlsAcceptor, shared: Arc<Shared>) {
    let mut connections = JoinSet::new();
    loop {
        let tcp = match listener.accept().await {
            Ok((tcp, _)) => tcp,
            Err(_) => {
                tokio::time::sleep(ACCEPT_RETRY).await;
                continue;
            }
        };
        while connections.try_join_next().is_some() {}
        if shared.refusing.load(Ordering::SeqCst) {
            drop(tcp);
            continue;
        }
        let close = shared.close.subscribe();
        let acceptor = acceptor.clone();
        let shared = Arc::clone(&shared);
        connections.spawn(async move {
            if let Ok(stream) = acceptor.accept(tcp).await {
                serve(shared, stream, close).await;
            }
        });
    }
}

/// Counts an open connection in the record while it lives.
struct Open(Arc<Shared>);

impl Open {
    fn new(shared: &Arc<Shared>) -> Self {
        shared.record.send_modify(|r| {
            r.connections += 1;
            r.open += 1;
        });
        Self(Arc::clone(shared))
    }
}

impl Drop for Open {
    fn drop(&mut self) {
        self.0.record.send_modify(|r| r.open -= 1);
    }
}

/// A message to send: its source, destination, namespace and payload.
type Outgoing = (String, String, &'static str, Value);

/// Serves one connection until the client closes it, the test closes it, or a write fails.
async fn serve(shared: Arc<Shared>, stream: TlsStream<TcpStream>, mut close: watch::Receiver<u64>) {
    let _open = Open::new(&shared);
    let (mut reader, mut writer) = tokio::io::split(stream);
    let mut status = shared.status.subscribe();
    let mut last = status.borrow_and_update().clone();
    let mut connected: HashSet<String> = HashSet::new();
    let mut decoder = FrameDecoder::new();
    let mut buf = vec![0u8; READ_SIZE];
    'serve: loop {
        let mut out: Vec<Outgoing> = Vec::new();
        tokio::select! {
            received = reader.read(&mut buf) => {
                let n = match received {
                    Ok(0) | Err(_) => break,
                    Ok(n) => n,
                };
                let Ok(frames) = decoder.decode(&buf[..n]) else {
                    break;
                };
                for frame in frames {
                    if let Ok(message) = read(&frame) {
                        answer(&shared, &message, &mut connected, &mut out);
                    }
                }
            },
            changed = status.changed() => {
                if changed.is_err() {
                    break;
                }
                let now = status.borrow_and_update().clone();
                broadcast(&last, &now, &connected, &mut out);
                last = now;
            },
            _ = close.changed() => break,
        }
        for (source, destination, namespace, payload) in out {
            let mut message = json(&destination, namespace, &payload);
            message.source_id = source;
            let Ok(frame) = encode(&message) else {
                continue;
            };
            if writer.write_all(&frame).await.is_err() {
                break 'serve;
            }
        }
    }
    let _ = tokio::time::timeout(CLOSE_TIMEOUT, writer.shutdown()).await;
}

/// What the receiver answers to a message of the client.
fn answer(
    shared: &Shared,
    message: &Inbound,
    connected: &mut HashSet<String>,
    out: &mut Vec<Outgoing>,
) {
    let reply = |namespace: &'static str, payload: Value| {
        (
            message.destination.clone(),
            message.source.clone(),
            namespace,
            payload,
        )
    };
    let id = message.request_id;
    match (message.namespace.as_str(), message.kind.as_str()) {
        (NS_CONNECTION, "CONNECT") => {
            connected.insert(message.destination.clone());
        }
        (NS_CONNECTION, "CLOSE") => {
            connected.remove(&message.destination);
        }
        (NS_HEARTBEAT, "PING") => {
            if !shared.silent.load(Ordering::SeqCst) {
                out.push(reply(NS_HEARTBEAT, j!({"type": "PONG"})));
            }
        }
        (NS_RECEIVER, "GET_STATUS") => {
            out.push(reply(
                NS_RECEIVER,
                receiver_status(&shared.status.borrow(), id),
            ));
        }
        (NS_RECEIVER, "SET_VOLUME") => {
            if let Some(refusal) = refusal(shared, id) {
                out.push(reply(NS_RECEIVER, refusal));
                return;
            }
            let volume = message.payload.get("volume");
            let level = volume.and_then(|v| v.get("level")).and_then(Value::as_f64);
            let muted = volume.and_then(|v| v.get("muted")).and_then(Value::as_bool);
            shared.record.send_modify(|r| {
                r.levels.extend(level);
                r.mutes.extend(muted);
            });
            shared.status.send_modify(|s| {
                if let Some(level) = level {
                    s.volume.level = Some(level.clamp(0.0, 1.0));
                }
                if let Some(muted) = muted {
                    s.volume.muted = Some(muted);
                }
            });
            out.push(reply(
                NS_RECEIVER,
                receiver_status(&shared.status.borrow(), id),
            ));
        }
        (NS_MEDIA, "GET_STATUS") => {
            let status = shared.status.borrow();
            out.push(reply(
                NS_MEDIA,
                media_status(&status, &message.destination, id),
            ));
        }
        (NS_MEDIA, "SEEK") => {
            if let Some(refusal) = refusal(shared, id) {
                out.push(reply(NS_MEDIA, refusal));
                return;
            }
            let position = message.payload.get("currentTime").and_then(Value::as_f64);
            shared.record.send_modify(|r| r.seeks.extend(position));
            shared.status.send_modify(|s| {
                if let (Some(media), Some(position)) = (s.media.as_mut(), position) {
                    // The player keeps its state: SEEK carries no `resumeState`.
                    media.current_time = Some(position);
                }
            });
            let status = shared.status.borrow();
            out.push(reply(
                NS_MEDIA,
                media_status(&status, &message.destination, id),
            ));
        }
        _ => {}
    }
}

/// The error answer of request `id` when the test asked for one.
fn refusal(shared: &Shared, id: u32) -> Option<Value> {
    let kind = shared
        .refuse_next
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .take()?;
    shared.record.send_modify(|r| r.refused += 1);
    Some(j!({"type": kind, "requestId": id, "reason": "REFUSED_BY_TEST"}))
}

/// The status the connection is told after a change of the test.
fn broadcast(last: &Status, now: &Status, connected: &HashSet<String>, out: &mut Vec<Outgoing>) {
    let to_all = |source: &str, namespace: &'static str, payload: Value| {
        (
            source.to_owned(),
            EVERY_SENDER.to_owned(),
            namespace,
            payload,
        )
    };
    if connected.contains(RECEIVER) && (last.app != now.app || last.volume != now.volume) {
        out.push(to_all(RECEIVER, NS_RECEIVER, receiver_status(now, 0)));
    }
    if let Some(app) = now.app.as_ref().filter(|app| app.media)
        && connected.contains(&app.transport_id)
        && (last.media != now.media || last.app != now.app)
    {
        let status = media_status(now, &app.transport_id, 0);
        out.push(to_all(&app.transport_id, NS_MEDIA, status));
    }
}

/// A `RECEIVER_STATUS` that answers request `id`, or is sent to all with 0.
fn receiver_status(status: &Status, id: u32) -> Value {
    let applications: Vec<Value> = status
        .app
        .iter()
        .map(|app| {
            let namespaces: Vec<Value> = if app.media {
                vec![j!({"name": NS_MEDIA})]
            } else {
                vec![j!({"name": "urn:x-cast:com.google.cast.debugoverlay"})]
            };
            j!({
                "appId": app.app_id,
                "displayName": app.display_name,
                "namespaces": namespaces,
                "sessionId": app.session_id,
                "transportId": app.transport_id,
                "statusText": app.display_name,
            })
        })
        .collect();
    let mut volume = Map::new();
    let v = &status.volume;
    insert(&mut volume, "level", v.level);
    insert(&mut volume, "muted", v.muted);
    insert(&mut volume, "controlType", v.control_type.clone());
    insert(&mut volume, "stepInterval", v.step_interval);
    j!({
        "type": "RECEIVER_STATUS",
        "requestId": id,
        "status": {
            "applications": applications,
            "volume": volume,
            "isActiveInput": true,
            "isStandBy": false,
        },
    })
}

/// A `MEDIA_STATUS` of `transport` that answers request `id`, or is sent to all with 0. Without
/// media, or for another transport than the running app's, its status is empty.
fn media_status(status: &Status, transport: &str, id: u32) -> Value {
    let current = status
        .app
        .as_ref()
        .is_some_and(|app| app.media && app.transport_id == transport);
    let entries: Vec<Value> = status
        .media
        .iter()
        .filter(|_| current)
        .map(|media| {
            let mut entry = Map::new();
            entry.insert("mediaSessionId".to_owned(), j!(media.media_session_id));
            entry.insert("playerState".to_owned(), j!(media.player_state));
            insert(&mut entry, "currentTime", media.current_time);
            insert(&mut entry, "playbackRate", media.playback_rate);
            entry.insert(
                "supportedMediaCommands".to_owned(),
                j!(SUPPORTED_MEDIA_COMMANDS),
            );
            let mut described = Map::new();
            insert(&mut described, "duration", media.duration);
            if let Some(metadata) = &media.metadata {
                let mut m = Map::new();
                insert(&mut m, "metadataType", metadata.metadata_type);
                insert(&mut m, "title", metadata.title.clone());
                insert(&mut m, "artist", metadata.artist.clone());
                insert(&mut m, "albumName", metadata.album_name.clone());
                if !metadata.images.is_empty() {
                    let images: Vec<Value> =
                        metadata.images.iter().map(|url| j!({"url": url})).collect();
                    m.insert("images".to_owned(), Value::Array(images));
                }
                described.insert("metadata".to_owned(), Value::Object(m));
            }
            entry.insert("media".to_owned(), Value::Object(described));
            Value::Object(entry)
        })
        .collect();
    j!({"type": "MEDIA_STATUS", "requestId": id, "status": entries})
}

/// Inserts `value` under `key` when it is set.
fn insert(map: &mut Map<String, Value>, key: &str, value: Option<impl Into<Value>>) {
    if let Some(value) = value {
        map.insert(key.to_owned(), value.into());
    }
}

#[cfg(test)]
mod tests {
    use std::net::IpAddr;
    use std::sync::Arc;

    use google_cast::api::{
        CastConnector, CastSession, CastState, ControlType, ErrorKind, MetadataType, PlayerState,
        TlsConnector,
    };

    use super::*;

    const WAIT: Duration = Duration::from_secs(5);

    fn connector(cast: &SimulatedCast) -> TlsConnector {
        let tls = androidtv_remote::tls::config_without_identity().expect("a TLS configuration");
        TlsConnector {
            port: cast.port(),
            ..TlsConnector::new(Arc::new(tls))
        }
    }

    fn address(cast: &SimulatedCast) -> IpAddr {
        cast.address().parse().expect("an address")
    }

    async fn state_where(
        session: &impl CastSession,
        condition: impl FnMut(&CastState) -> bool,
    ) -> CastState {
        let mut state = session.state();
        let seen = tokio::time::timeout(WAIT, state.wait_for(condition))
            .await
            .expect("in time")
            .expect("the session runs");
        seen.clone()
    }

    fn song() -> CastMedia {
        CastMedia {
            player_state: "PLAYING".to_owned(),
            current_time: Some(12.5),
            playback_rate: Some(1.0),
            duration: Some(215.4),
            media_session_id: 7,
            metadata: Some(CastMetadata {
                metadata_type: Some(3),
                title: Some("Song".to_owned()),
                artist: Some("Artist".to_owned()),
                album_name: Some("Album".to_owned()),
                images: vec![
                    "http://192.0.2.5/a.jpg".to_owned(),
                    "http://192.0.2.5/b.jpg".to_owned(),
                ],
            }),
        }
    }

    /// A receiver with a music app that plays [`song`], and a client that sees it.
    async fn playing() -> (SimulatedCast, google_cast::api::Client) {
        let cast = SimulatedCast::start(&TvCertificate::default()).await;
        cast.set_app(Some(CastApp::new("2872939A", "Music", "s1")));
        cast.set_media(Some(song()));
        let session = connector(&cast)
            .connect(address(&cast))
            .await
            .expect("connects");
        state_where(&session, |s| s.media.is_some()).await;
        (cast, session)
    }

    #[tokio::test]
    async fn a_client_sees_the_app_the_media_and_the_volume() {
        let (cast, session) = playing().await;
        let state = session.state().borrow().clone();
        let receiver = state.receiver.expect("a receiver status");
        let app = receiver.app.expect("an app");
        assert_eq!(app.display_name.as_deref(), Some("Music"));
        assert_eq!(app.session_id.as_deref(), Some("s1"));
        assert!(app.has_media());
        assert_eq!(receiver.volume.level, Some(0.5));
        assert_eq!(receiver.volume.control_type, Some(ControlType::Attenuation));
        let media = state.media.expect("media");
        assert_eq!(media.session, "s1");
        assert_eq!(media.status.player_state, Some(PlayerState::Playing));
        assert_eq!(media.status.current_time, Some(12.5));
        assert_eq!(media.status.duration, Some(215.4));
        let metadata = media.status.metadata.expect("metadata");
        assert_eq!(metadata.metadata_type, Some(MetadataType::MusicTrack));
        assert_eq!(metadata.title.as_deref(), Some("Song"));
        assert_eq!(metadata.images.len(), 2);

        // A change is reported.
        cast.change_media(|m| m.player_state = "PAUSED".to_owned());
        state_where(&session, |s| {
            s.media
                .as_ref()
                .is_some_and(|m| m.status.player_state == Some(PlayerState::Paused))
        })
        .await;
        cast.set_volume(CastVolume {
            control_type: Some("fixed".to_owned()),
            ..CastVolume::default()
        });
        state_where(&session, |s| {
            s.receiver
                .as_ref()
                .is_some_and(|r| r.volume.control_type == Some(ControlType::Fixed))
        })
        .await;
        assert_eq!(cast.record().connections, 1);
        assert_eq!(cast.record().open, 1);
    }

    #[tokio::test]
    async fn a_seek_and_a_volume_are_recorded_with_their_values() {
        let (cast, session) = playing().await;
        session.seek(600.0).await.expect("sought");
        session.set_volume(0.45).await.expect("set");
        session.set_muted(true).await.expect("muted");
        let record = cast.record();
        assert_eq!(record.seeks, [600.0]);
        assert_eq!(record.levels, [0.45]);
        assert_eq!(record.mutes, [true]);
        // The answers are the new status, the playback state kept.
        let state = session.state().borrow().clone();
        let media = state.media.expect("media");
        assert_eq!(media.status.current_time, Some(600.0));
        assert_eq!(media.status.player_state, Some(PlayerState::Playing));
        let volume = state.receiver.expect("a receiver status").volume;
        assert_eq!(volume.level, Some(0.45));
        assert_eq!(volume.muted, Some(true));
    }

    #[tokio::test]
    async fn a_refused_request_fails_with_refused() {
        let (cast, session) = playing().await;
        cast.refuse_next("INVALID_REQUEST");
        let refused = session.seek(30.0).await.expect_err("refused");
        assert_eq!(refused.kind(), ErrorKind::Refused);
        assert!(cast.record().seeks.is_empty());
        assert_eq!(cast.record().refused, 1);
        // Only the next one.
        session.seek(30.0).await.expect("sought");
    }

    #[tokio::test]
    async fn a_silenced_receiver_ends_the_client_as_lost_after_20_seconds() {
        let (cast, session) = playing().await;
        cast.silence(true);
        tokio::time::pause();
        let started = tokio::time::Instant::now();
        let ended = tokio::time::timeout(Duration::from_secs(30), session.closed())
            .await
            .expect("ended");
        assert_eq!(ended.kind(), ErrorKind::Lost, "{ended}");
        assert!(started.elapsed() >= google_cast::PONG_TIMEOUT - google_cast::PING_INTERVAL);
        assert!(started.elapsed() <= google_cast::PONG_TIMEOUT + Duration::from_secs(1));
    }

    #[tokio::test]
    async fn a_closed_or_refusing_receiver() {
        let (cast, session) = playing().await;
        cast.refuse_connections(true);
        cast.close_connections();
        let ended = tokio::time::timeout(WAIT, session.closed())
            .await
            .expect("ended");
        assert_eq!(ended.kind(), ErrorKind::Lost, "{ended}");
        let refused = connector(&cast).connect(address(&cast)).await;
        assert_eq!(refused.expect_err("refused").kind(), ErrorKind::Unreachable);
        cast.refuse_connections(false);
        connector(&cast)
            .connect(address(&cast))
            .await
            .expect("connects again");
    }

    #[tokio::test]
    async fn another_app_is_followed_and_an_app_without_media_has_none() {
        let (cast, session) = playing().await;
        cast.set_app(Some(CastApp::new("CC1AD845", "Video", "s2")));
        state_where(&session, |s| {
            s.media.as_ref().is_some_and(|m| m.session == "s2")
        })
        .await;
        cast.set_app(Some(CastApp::new("ABCD", "Launcher", "s3").without_media()));
        let state = state_where(&session, |s| s.media.is_none()).await;
        let app = state.receiver.and_then(|r| r.app).expect("an app");
        assert!(!app.has_media());
    }
}
