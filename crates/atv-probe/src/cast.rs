//! The `cast` command: a report of the Google Cast receiver of a device (design D17 of the change
//! `cast-client`).
//!
//! It connects to port 8009 with the protocol crate's TLS configuration without identity, prints
//! what TLS negotiated, then the receiver and media status on every change with the time since the
//! start, the result of each requested command and why the connection ended. Of a status it prints
//! the fields below only: never an image query, a `contentId` or `customData`.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use std::collections::VecDeque;
use std::future::Future;
use std::io::Write;
use std::net::{IpAddr, SocketAddr};
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use google_cast::api::{
    CastState, Client, ControlType, Error as CastError, MediaStatus, MetadataType, Options,
    PlayerState, ReceiverStatus,
};
use rustls::client::ResolvesClientCert;
use rustls::pki_types::ServerName;
use rustls::sign::CertifiedKey;
use rustls::{ClientConfig, SignatureScheme};
use tokio::net::TcpStream;
use tokio::time::Instant;
use tokio_rustls::client::TlsStream;

use crate::Error;

/// How long TCP and the TLS handshake may take together.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// How long a seek waits for the first media status of the followed app: as long as the client
/// waits for the answer to its own request for it.
const MEDIA_WAIT: Duration = google_cast::REQUEST_TIMEOUT;

/// What `cast` does besides connecting.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Plan {
    /// How long to watch the status after connecting.
    pub(crate) watch: Duration,
    /// The volume to set, in percent.
    pub(crate) volume: Option<u8>,
    /// Mute (`true`) or unmute.
    pub(crate) mute: Option<bool>,
    /// The position to seek to, in seconds.
    pub(crate) seek: Option<f64>,
}

impl Plan {
    /// The commands in the order they are sent: volume, mute, seek.
    fn commands(&self) -> VecDeque<Command> {
        let volume = self.volume.map(Command::Volume);
        let mute = self.mute.map(Command::Mute);
        let seek = self.seek.map(Command::Seek);
        [volume, mute, seek].into_iter().flatten().collect()
    }
}

/// One command of the plan.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Command {
    Volume(u8),
    Mute(bool),
    Seek(f64),
}

/// A command on its way: its answer.
type Running<'a> = Pin<Box<dyn Future<Output = Result<(), CastError>> + 'a>>;

impl Command {
    fn label(self) -> String {
        match self {
            Self::Volume(percent) => {
                format!("volume {percent} % (level {:.2})", level(percent))
            }
            Self::Mute(true) => "mute on".to_owned(),
            Self::Mute(false) => "mute off".to_owned(),
            Self::Seek(position) => format!("seek to {position:.1} s"),
        }
    }

    fn run(self, client: &Client) -> Running<'_> {
        match self {
            Self::Volume(percent) => Box::pin(client.set_volume(level(percent))),
            Self::Mute(muted) => Box::pin(client.set_muted(muted)),
            Self::Seek(position) => {
                let mut state = client.state();
                Box::pin(async move {
                    // The status of the followed app comes shortly after the receiver's. Without
                    // it the client has no media session and refuses the seek.
                    let _ = tokio::time::timeout(MEDIA_WAIT, state.wait_for(|s| s.media.is_some()))
                        .await;
                    client.seek(position).await
                })
            }
        }
    }
}

/// The volume level of a percentage.
fn level(percent: u8) -> f64 {
    f64::from(percent) / 100.0
}

/// Lines of the report, each with the time since the start.
pub(crate) struct Report<W> {
    out: W,
    started: Instant,
}

impl<W: Write> Report<W> {
    pub(crate) fn new(out: W) -> Self {
        Self {
            out,
            started: Instant::now(),
        }
    }

    fn line(&mut self, text: &str) {
        let elapsed = self.started.elapsed().as_secs_f64();
        // A report that cannot be written has no one to tell.
        let _ = writeln!(self.out, "[{elapsed:>6.1} s] {text}");
    }

    fn lines(&mut self, lines: &[String]) {
        for line in lines {
            self.line(line);
        }
    }
}

/// Records whether the receiver asked for a client certificate. It has none to offer, as the
/// resolver of `config_without_identity()`.
#[derive(Debug, Default)]
struct AskedForCertificate(AtomicBool);

impl ResolvesClientCert for AskedForCertificate {
    fn resolve(&self, _: &[&[u8]], _: &[SignatureScheme]) -> Option<Arc<CertifiedKey>> {
        self.0.store(true, Ordering::SeqCst);
        None
    }

    fn has_certs(&self) -> bool {
        false
    }
}

/// Runs `atv-probe cast`.
pub(crate) async fn cast(host: &str, plan: &Plan) -> Result<(), Error> {
    println!(
        "atv-probe {} — Google Cast report for {host}",
        env!("CARGO_PKG_VERSION")
    );
    let mut report = Report::new(std::io::stdout());
    let address = resolve(host).await?;
    let (stream, handshake) = open(address, google_cast::PORT).await?;
    for line in handshake.lines(google_cast::PORT) {
        println!("{line}");
    }
    let client = match Client::over(stream, Options::default()).await {
        Ok(client) => client,
        Err(reason) => {
            report.line(&ended(&reason));
            return Err(reason.into());
        }
    };
    report.line("connected: the receiver sent its status");
    if let Some(reason) = watch(&client, plan, &mut report).await {
        return Err(reason.into());
    }
    client.close().await;
    // `close` ends the connection with this reason; the client is gone and cannot be asked.
    report.line(&ended(&CastError::Closed));
    Ok(())
}

/// The address of `host`: the client connects to an address, not a name.
async fn resolve(host: &str) -> Result<IpAddr, Error> {
    if let Ok(address) = host.parse() {
        return Ok(address);
    }
    let mut addresses = tokio::net::lookup_host((host, google_cast::PORT))
        .await
        .map_err(|e| Error::Input(format!("{host}: cannot resolve the name: {e}")))?;
    let address = addresses
        .next()
        .ok_or_else(|| Error::Input(format!("{host}: the name has no address")))?;
    println!("{host} is {}", address.ip());
    Ok(address.ip())
}

/// What the TLS handshake with the receiver negotiated.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Handshake {
    protocol: String,
    cipher_suite: String,
    /// Whether the receiver asked for a client certificate. None is sent either way.
    asked_for_certificate: bool,
}

impl Handshake {
    fn lines(&self, port: u16) -> Vec<String> {
        vec![
            format!("port {port}: TLS handshake ok"),
            format!("  protocol        {}", self.protocol),
            format!("  cipher suite    {}", self.cipher_suite),
            format!(
                "  client cert     {}",
                if self.asked_for_certificate {
                    "none sent; the receiver asked for one"
                } else {
                    "none sent; the receiver did not ask for one"
                }
            ),
        ]
    }
}

/// Opens TCP and TLS to `address:port` with the protocol crate's configuration without identity.
async fn open(address: IpAddr, port: u16) -> Result<(TlsStream<TcpStream>, Handshake), Error> {
    let mut config: ClientConfig = androidtv_remote::tls::config_without_identity()?;
    let asked = Arc::new(AskedForCertificate::default());
    config.client_auth_cert_resolver = asked.clone();
    let handshake = async {
        let tcp = TcpStream::connect(SocketAddr::new(address, port))
            .await
            .map_err(|e| CastError::Io(Arc::new(e)))?;
        tcp.set_nodelay(true)
            .map_err(|e| CastError::Io(Arc::new(e)))?;
        tokio_rustls::TlsConnector::from(Arc::new(config))
            .connect(ServerName::IpAddress(address.into()), tcp)
            .await
            .map_err(CastError::from_io)
    };
    let stream = match tokio::time::timeout(CONNECT_TIMEOUT, handshake).await {
        Ok(Ok(stream)) => stream,
        Ok(Err(e)) => return Err(e.into()),
        Err(_) => {
            let timeout = std::io::Error::new(
                std::io::ErrorKind::TimedOut,
                format!("TCP and TLS took longer than {CONNECT_TIMEOUT:?}"),
            );
            return Err(CastError::Io(Arc::new(timeout)).into());
        }
    };
    let (_, session) = stream.get_ref();
    let handshake = Handshake {
        protocol: session
            .protocol_version()
            .map_or_else(|| "unknown".to_owned(), |v| format!("{v:?}")),
        cipher_suite: session
            .negotiated_cipher_suite()
            .map_or_else(|| "unknown".to_owned(), |s| format!("{:?}", s.suite())),
        asked_for_certificate: asked.0.load(Ordering::SeqCst),
    };
    Ok((stream, handshake))
}

/// What was printed last, to print changes only.
#[derive(Debug, Default)]
struct Shown {
    receiver: Option<ReceiverStatus>,
    /// The session and the status of the media printed last; `None` for "no media".
    media: Option<(String, MediaStatus)>,
    started: bool,
}

impl Shown {
    fn update<W: Write>(&mut self, state: &CastState, report: &mut Report<W>) {
        if !self.started || state.receiver != self.receiver {
            match &state.receiver {
                Some(receiver) => report.lines(&receiver_lines(receiver)),
                None => report.line("receiver: no status"),
            }
            self.receiver.clone_from(&state.receiver);
        }
        let media = state
            .media
            .as_ref()
            .map(|m| (m.session.clone(), m.status.clone()));
        if !self.started || media != self.media {
            match &media {
                Some((session, status)) => {
                    let new = self.media.as_ref().is_some_and(|(s, _)| s != session);
                    let mut lines = media_lines(status);
                    if new && let Some(first) = lines.first_mut() {
                        first.push_str(" (a new session)");
                    }
                    report.lines(&lines);
                }
                None => report.line("media: none"),
            }
            self.media = media;
        }
        self.started = true;
    }
}

/// Watches the state for `plan.watch` and runs the plan's commands one after the other.
///
/// Returns the end reason if the connection ended, `None` if it is still up.
pub(crate) async fn watch<W: Write>(
    client: &Client,
    plan: &Plan,
    report: &mut Report<W>,
) -> Option<CastError> {
    let mut state = client.state();
    let mut shown = Shown::default();
    shown.update(&state.borrow_and_update(), report);

    let mut commands = plan.commands();
    let mut running: Option<(Command, Running<'_>)> = None;
    let deadline = tokio::time::sleep(plan.watch);
    tokio::pin!(deadline);
    let mut watching = true;
    if !commands.is_empty() || plan.watch > Duration::ZERO {
        report.line(&format!(
            "watching for {} s; use the device's own remote to change app, playback or volume …",
            plan.watch.as_secs()
        ));
    }
    loop {
        if running.is_none()
            && let Some(command) = commands.pop_front()
        {
            running = Some((command, command.run(client)));
        }
        if !watching && running.is_none() {
            report.line(&format!(
                "still connected after {} s; closing",
                report.started.elapsed().as_secs()
            ));
            return None;
        }
        tokio::select! {
            () = &mut deadline, if watching => watching = false,
            result = answer(&mut running) => {
                let command = running.take().map(|(command, _)| command);
                if let Some(command) = command {
                    report.line(&outcome(command, &result));
                }
            }
            changed = state.changed() => {
                if changed.is_err() {
                    let reason = client.closed().await;
                    report.line(&ended(&reason));
                    return Some(reason);
                }
                shown.update(&state.borrow_and_update(), report);
            }
        }
    }
}

/// The answer to the running command; never, if none runs.
async fn answer(running: &mut Option<(Command, Running<'_>)>) -> Result<(), CastError> {
    match running {
        Some((_, future)) => future.await,
        None => std::future::pending().await,
    }
}

fn outcome(command: Command, result: &Result<(), CastError>) -> String {
    match result {
        Ok(()) => format!("{}: ok", command.label()),
        Err(e) => format!("{}: failed: {e} (kind {:?})", command.label(), e.kind()),
    }
}

/// The end reason with its kind.
fn ended(reason: &CastError) -> String {
    format!("ended: {reason} (kind {:?})", reason.kind())
}

/// A value the receiver did not report.
const ABSENT: &str = "not reported";

fn yes_no(value: Option<bool>) -> &'static str {
    match value {
        Some(true) => "yes",
        Some(false) => "no",
        None => ABSENT,
    }
}

/// A text of the receiver, quoted and escaped so it cannot change the terminal.
fn quoted(value: Option<&str>) -> String {
    value.map_or_else(|| ABSENT.to_owned(), |v| format!("{v:?}"))
}

fn number(value: Option<f64>, unit: &str, decimals: usize) -> String {
    value.map_or_else(|| ABSENT.to_owned(), |v| format!("{v:.decimals$}{unit}"))
}

fn receiver_lines(status: &ReceiverStatus) -> Vec<String> {
    let app = match &status.app {
        Some(app) => format!(
            "receiver: app {} {} ({})",
            quoted(app.app_id.as_deref()),
            quoted(app.display_name.as_deref()),
            if app.has_media() {
                "lists the media namespace"
            } else {
                "does not list the media namespace"
            }
        ),
        None => "receiver: no app".to_owned(),
    };
    let volume = &status.volume;
    let control = volume
        .control_type
        .as_ref()
        .map_or_else(|| ABSENT.to_owned(), control_type);
    vec![
        app,
        format!(
            "  standby {}, active input {}",
            yes_no(status.standby),
            yes_no(status.active_input)
        ),
        format!(
            "  volume level {}, muted {}, control type {control}, step {}",
            number(volume.level, "", 2),
            yes_no(volume.muted),
            number(volume.step_interval, "", 2),
        ),
    ]
}

fn control_type(control: &ControlType) -> String {
    match control {
        ControlType::Attenuation => "attenuation".to_owned(),
        ControlType::Fixed => "fixed".to_owned(),
        ControlType::Master => "master".to_owned(),
        ControlType::Other(other) => format!("{other:?}"),
    }
}

fn player_state(state: &PlayerState) -> String {
    match state {
        PlayerState::Idle => "IDLE".to_owned(),
        PlayerState::Playing => "PLAYING".to_owned(),
        PlayerState::Paused => "PAUSED".to_owned(),
        PlayerState::Buffering => "BUFFERING".to_owned(),
        PlayerState::Other(other) => format!("{other:?}"),
    }
}

fn metadata_type(kind: MetadataType) -> String {
    match kind {
        MetadataType::Generic => "generic".to_owned(),
        MetadataType::Movie => "movie".to_owned(),
        MetadataType::TvShow => "TV show".to_owned(),
        MetadataType::MusicTrack => "music track".to_owned(),
        MetadataType::Photo => "photo".to_owned(),
        MetadataType::Other(other) => format!("other ({other})"),
    }
}

fn media_lines(status: &MediaStatus) -> Vec<String> {
    let state = status
        .player_state
        .as_ref()
        .map_or_else(|| ABSENT.to_owned(), player_state);
    let mut lines = vec![format!(
        "media: {state}, position {}, duration {}",
        number(status.current_time, " s", 1),
        number(status.duration, " s", 1),
    )];
    match &status.metadata {
        Some(metadata) => {
            lines.push(format!(
                "  title {}, artist {}, album {}, type {}",
                quoted(metadata.title.as_deref()),
                quoted(metadata.artist.as_deref()),
                quoted(metadata.album_name.as_deref()),
                metadata
                    .metadata_type
                    .map_or_else(|| ABSENT.to_owned(), metadata_type),
            ));
            lines.push(match metadata.images.first() {
                Some(url) => format!(
                    "  image {} (1 of {})",
                    image_address(url),
                    metadata.images.len()
                ),
                None => "  image none".to_owned(),
            });
        }
        None => lines.push("  no metadata".to_owned()),
    }
    lines
}

/// The host and path of an image address: no scheme, user information, port… only what says
/// where the image is. The query and the fragment can hold a token (Plex' `X-Plex-Token`).
fn image_address(url: &str) -> String {
    let Some((_, rest)) = url.split_once("://") else {
        return "(not a web address)".to_owned();
    };
    let rest = &rest[..rest.find(['?', '#']).unwrap_or(rest.len())];
    let (authority, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
    let host = authority
        .rsplit_once('@')
        .map_or(authority, |(_, host)| host);
    format!("{host}{path}").escape_debug().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use google_cast::api::{App, Metadata, Volume};

    #[test]
    fn an_image_address_keeps_host_and_path_only() {
        let cases = [
            (
                "https://plex.local:32400/photo/thumb.jpg?X-Plex-Token=secret",
                "plex.local:32400/photo/thumb.jpg",
            ),
            (
                "https://user:secret@example.com/a/b.png#secret",
                "example.com/a/b.png",
            ),
            ("http://example.com?secret", "example.com"),
            ("https://example.com", "example.com"),
            ("data:image/png;base64,c2VjcmV0", "(not a web address)"),
            ("/relative/secret", "(not a web address)"),
        ];
        for (url, expected) in cases {
            assert_eq!(image_address(url), expected, "{url}");
        }
    }

    #[test]
    fn a_receiver_status_shows_app_standby_and_volume() {
        let status = ReceiverStatus {
            app: Some(App {
                app_id: Some("CC1AD845".to_owned()),
                display_name: Some("Default Media Receiver".to_owned()),
                namespaces: vec![google_cast::NS_MEDIA.to_owned()],
                session_id: Some("session".to_owned()),
                transport_id: Some("transport".to_owned()),
                status_text: Some("status text".to_owned()),
            }),
            volume: Volume {
                level: Some(0.5),
                muted: Some(false),
                control_type: Some(ControlType::Attenuation),
                step_interval: Some(0.05),
            },
            active_input: Some(true),
            standby: Some(false),
        };
        assert_eq!(
            receiver_lines(&status),
            [
                r#"receiver: app "CC1AD845" "Default Media Receiver" (lists the media namespace)"#,
                "  standby no, active input yes",
                "  volume level 0.50, muted no, control type attenuation, step 0.05",
            ]
        );
    }

    #[test]
    fn a_value_the_receiver_did_not_report_says_so() {
        assert_eq!(
            receiver_lines(&ReceiverStatus::default()),
            [
                "receiver: no app",
                "  standby not reported, active input not reported",
                "  volume level not reported, muted not reported, control type not reported, \
                 step not reported",
            ]
        );
        assert_eq!(
            media_lines(&MediaStatus::default()),
            [
                "media: not reported, position not reported, duration not reported",
                "  no metadata"
            ]
        );
    }

    #[test]
    fn a_media_status_shows_state_position_metadata_and_the_first_image() {
        let status = MediaStatus {
            player_state: Some(PlayerState::Paused),
            current_time: Some(42.25),
            duration: Some(600.0),
            metadata: Some(Metadata {
                metadata_type: Some(MetadataType::MusicTrack),
                title: Some("Title \"x\"\n".to_owned()),
                artist: Some("Artist".to_owned()),
                album_name: None,
                images: vec![
                    "https://img.example.com/a.jpg?token=secret".to_owned(),
                    "https://img.example.com/b.jpg".to_owned(),
                ],
            }),
            ..MediaStatus::default()
        };
        assert_eq!(
            media_lines(&status),
            [
                "media: PAUSED, position 42.2 s, duration 600.0 s",
                r#"  title "Title \"x\"\n", artist "Artist", album not reported, type music track"#,
                "  image img.example.com/a.jpg (1 of 2)",
            ]
        );
    }

    #[test]
    fn an_unknown_value_is_shown_quoted() {
        let status = MediaStatus {
            player_state: Some(PlayerState::Other("LOADING".to_owned())),
            metadata: Some(Metadata {
                metadata_type: Some(MetadataType::Other(7)),
                ..Metadata::default()
            }),
            ..MediaStatus::default()
        };
        let lines = media_lines(&status);
        assert!(lines[0].starts_with(r#"media: "LOADING","#), "{lines:?}");
        assert!(lines[1].ends_with("type other (7)"), "{lines:?}");
        assert_eq!(lines[2], "  image none");
        assert_eq!(
            control_type(&ControlType::Other("odd".to_owned())),
            r#""odd""#
        );
    }

    #[test]
    fn the_commands_run_in_a_fixed_order_with_their_level() {
        let plan = Plan {
            watch: Duration::ZERO,
            volume: Some(30),
            mute: Some(true),
            seek: Some(12.5),
        };
        let labels: Vec<String> = plan.commands().into_iter().map(Command::label).collect();
        assert_eq!(
            labels,
            ["volume 30 % (level 0.30)", "mute on", "seek to 12.5 s"]
        );
    }
}

/// The watch and its report against a simulated receiver over an in-memory stream, with paused
/// time (task 7.1).
#[cfg(test)]
mod receiver_tests {
    use super::*;
    use google_cast::framing::{FrameDecoder, encode};
    use google_cast::message::{Inbound, json, read};
    use google_cast::{NS_HEARTBEAT, NS_MEDIA, NS_RECEIVER, RECEIVER, SENDER};
    use serde_json::{Value, json as j};
    use tokio::io::{AsyncReadExt, AsyncWriteExt, DuplexStream};

    /// A token in every place of a payload the report must not print.
    const SECRET: &str = "secret-token";

    /// How the simulated receiver behaves.
    #[derive(Clone, Copy)]
    struct Receiver {
        /// Whether an app with media runs.
        app: bool,
        /// Close the stream after this many messages of the client (PINGs not counted).
        close_after: Option<usize>,
    }

    fn receiver_status(request_id: u32, app: bool, level: f64, muted: bool) -> Value {
        let applications = if app {
            vec![j!({
                "appId": "CC1AD845",
                "displayName": "Default Media Receiver",
                "namespaces": [{"name": NS_MEDIA}],
                "sessionId": "s1",
                "transportId": "t1",
                "statusText": SECRET,
            })]
        } else {
            Vec::new()
        };
        j!({
            "type": "RECEIVER_STATUS",
            "requestId": request_id,
            "status": {
                "applications": applications,
                "volume": {"level": level, "muted": muted, "controlType": "attenuation", "stepInterval": 0.05},
                "isActiveInput": true,
                "isStandBy": false,
            },
        })
    }

    fn media_status(request_id: u32, position: f64) -> Value {
        j!({
            "type": "MEDIA_STATUS",
            "requestId": request_id,
            "status": [{
                "mediaSessionId": 1,
                "playerState": "PAUSED",
                "currentTime": position,
                "customData": {"token": SECRET},
                "media": {
                    "contentId": format!("https://media.example.com/{SECRET}"),
                    "duration": 600.0,
                    "customData": {"token": SECRET},
                    "metadata": {
                        "metadataType": 1,
                        "title": "A Film",
                        "images": [{"url": format!("https://img.example.com/poster.jpg?X-Plex-Token={SECRET}")}],
                    },
                },
            }],
        })
    }

    /// Runs the receiver on `stream` until the client goes or `close_after` is reached.
    async fn serve(stream: DuplexStream, receiver: Receiver) {
        let (mut reader, mut writer) = tokio::io::split(stream);
        let mut decoder = FrameDecoder::new();
        let mut buf = vec![0u8; 4096];
        let (mut level, mut muted) = (0.5, false);
        let mut seen = 0;
        loop {
            let n = match reader.read(&mut buf).await {
                Ok(0) | Err(_) => return,
                Ok(n) => n,
            };
            for frame in decoder.decode(&buf[..n]).expect("client frames are valid") {
                let msg: Inbound = read(&frame).expect("the client sends readable messages");
                let id = msg.request_id;
                let (source, namespace, answer) = match (msg.namespace.as_str(), msg.kind.as_str())
                {
                    (NS_HEARTBEAT, "PING") => (RECEIVER, NS_HEARTBEAT, j!({"type": "PONG"})),
                    (NS_RECEIVER, "GET_STATUS") => (
                        RECEIVER,
                        NS_RECEIVER,
                        receiver_status(id, receiver.app, level, muted),
                    ),
                    (NS_RECEIVER, "SET_VOLUME") => {
                        let volume = &msg.payload["volume"];
                        level = volume["level"].as_f64().unwrap_or(level);
                        muted = volume["muted"].as_bool().unwrap_or(muted);
                        (
                            RECEIVER,
                            NS_RECEIVER,
                            receiver_status(id, receiver.app, level, muted),
                        )
                    }
                    (NS_MEDIA, "GET_STATUS") => ("t1", NS_MEDIA, media_status(id, 42.0)),
                    (NS_MEDIA, "SEEK") => {
                        let position = msg.payload["currentTime"].as_f64().unwrap_or(0.0);
                        ("t1", NS_MEDIA, media_status(id, position))
                    }
                    _ => {
                        seen += 1;
                        if receiver.close_after.is_some_and(|after| seen >= after) {
                            let _ = writer.shutdown().await;
                            return;
                        }
                        continue;
                    }
                };
                let mut message = json(SENDER, namespace, &answer);
                message.source_id = source.to_owned();
                let frame = encode(&message).expect("encodes");
                if writer.write_all(&frame).await.is_err() {
                    return;
                }
            }
        }
    }

    /// Connects to a simulated receiver, watches with `plan`, closes; returns the report and the
    /// end reason.
    async fn run(receiver: Receiver, plan: &Plan) -> (String, Option<CastError>) {
        let (client_end, receiver_end) = tokio::io::duplex(65_536);
        tokio::spawn(serve(receiver_end, receiver));
        let mut report = Report::new(Vec::new());
        let client = Client::over(client_end, Options::default())
            .await
            .expect("connects");
        let end = watch(&client, plan, &mut report).await;
        if end.is_none() {
            client.close().await;
        }
        let text = String::from_utf8(report.out).expect("the report is text");
        assert!(
            !text.contains(SECRET),
            "a payload value was printed:\n{text}"
        );
        (text, end)
    }

    fn plan(watch: u64) -> Plan {
        Plan {
            watch: Duration::from_secs(watch),
            volume: None,
            mute: None,
            seek: None,
        }
    }

    #[tokio::test(start_paused = true)]
    async fn the_report_shows_the_status_and_the_results_of_the_commands() {
        let plan = Plan {
            volume: Some(30),
            mute: Some(true),
            seek: Some(120.0),
            ..plan(20)
        };
        let receiver = Receiver {
            app: true,
            close_after: None,
        };
        let (text, end) = run(receiver, &plan).await;
        assert!(end.is_none(), "{text}");
        for expected in [
            r#"receiver: app "CC1AD845" "Default Media Receiver" (lists the media namespace)"#,
            "  standby no, active input yes",
            "  volume level 0.50, muted no, control type attenuation, step 0.05",
            "media: PAUSED, position 42.0 s, duration 600.0 s",
            r#"  title "A Film", artist not reported, album not reported, type movie"#,
            "  image img.example.com/poster.jpg (1 of 1)",
            "volume 30 % (level 0.30): ok",
            "  volume level 0.30, muted no, control type attenuation, step 0.05",
            "mute on: ok",
            "  volume level 0.30, muted yes, control type attenuation, step 0.05",
            "seek to 120.0 s: ok",
            "media: PAUSED, position 120.0 s, duration 600.0 s",
            "still connected after 20 s; closing",
        ] {
            assert!(
                text.lines().any(|line| line.ends_with(expected)),
                "missing {expected:?} in\n{text}"
            );
        }
        // The heartbeat kept the connection for the whole watch, and the report says when.
        assert!(text.contains("[  20.0 s] still connected"), "{text}");
    }

    #[tokio::test(start_paused = true)]
    async fn a_seek_without_media_fails_with_its_kind() {
        let plan = Plan {
            seek: Some(10.0),
            ..plan(0)
        };
        let receiver = Receiver {
            app: false,
            close_after: None,
        };
        let (text, end) = run(receiver, &plan).await;
        assert!(end.is_none(), "{text}");
        assert!(text.contains("receiver: no app"), "{text}");
        assert!(text.contains("media: none"), "{text}");
        assert!(
            text.contains("seek to 10.0 s: failed: nothing plays on the Cast receiver that could be sought (kind NoMediaSession)"),
            "{text}"
        );
    }

    #[tokio::test(start_paused = true)]
    async fn the_end_of_the_connection_is_reported_with_its_kind() {
        // The receiver goes after the client's CONNECT to the app, its first message but a
        // GET_STATUS or PING after the one to the receiver.
        let receiver = Receiver {
            app: true,
            close_after: Some(2),
        };
        let (text, end) = run(receiver, &plan(20)).await;
        let end = end.expect("the connection ended");
        assert_eq!(end.kind(), google_cast::ErrorKind::Lost, "{text}");
        assert!(
            text.lines()
                .last()
                .is_some_and(|line| line.contains("ended: ") && line.ends_with("(kind Lost)")),
            "{text}"
        );
    }
}

/// The handshake over real TLS with a local server, with the configuration of the protocol crate.
#[cfg(test)]
mod tls_tests {
    use super::*;
    use rcgen::{CertificateParams, KeyPair};
    use rustls::pki_types::{PrivateKeyDer, PrivatePkcs8KeyDer};
    use rustls::server::WebPkiClientVerifier;
    use rustls::{RootCertStore, ServerConfig};

    /// Handshakes with a local server that asks for a client certificate or not.
    async fn handshake(ask: bool) -> Handshake {
        let key = KeyPair::generate().expect("key");
        let certificate = CertificateParams::new(vec!["receiver".to_owned()])
            .expect("params")
            .self_signed(&key)
            .expect("certificate")
            .der()
            .clone();
        let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
        let builder = ServerConfig::builder_with_provider(provider.clone())
            .with_safe_default_protocol_versions()
            .expect("versions");
        let builder = if ask {
            let mut roots = RootCertStore::empty();
            roots.add(certificate.clone()).expect("a root");
            let verifier = WebPkiClientVerifier::builder_with_provider(Arc::new(roots), provider)
                .allow_unauthenticated()
                .build()
                .expect("verifier");
            builder.with_client_cert_verifier(verifier)
        } else {
            builder.with_no_client_auth()
        };
        let server = builder
            .with_single_cert(
                vec![certificate],
                PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(key.serialize_der())),
            )
            .expect("server config");
        let acceptor = tokio_rustls::TlsAcceptor::from(Arc::new(server));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        let address = listener.local_addr().expect("address");
        let serve = async {
            let (tcp, _) = listener.accept().await.expect("accept");
            let stream = acceptor.accept(tcp).await.expect("server handshake");
            let (_, session) = stream.get_ref();
            assert!(
                session.peer_certificates().is_none(),
                "a client certificate was sent"
            );
            stream
        };
        let (opened, _server) = tokio::join!(open(address.ip(), address.port()), serve);
        let (_stream, handshake) = opened.expect("the handshake succeeds");
        handshake
    }

    #[tokio::test]
    async fn the_report_says_whether_a_client_certificate_was_asked_for() {
        let plain = handshake(false).await;
        assert!(!plain.asked_for_certificate);
        assert_eq!(plain.protocol, "TLSv1_3");
        assert!(plain.cipher_suite.starts_with("TLS13_"), "{plain:?}");
        let lines = plain.lines(8009);
        assert_eq!(lines[0], "port 8009: TLS handshake ok");
        assert_eq!(
            lines[3],
            "  client cert     none sent; the receiver did not ask for one"
        );

        let asking = handshake(true).await;
        assert!(asking.asked_for_certificate, "{asking:?}");
        assert_eq!(
            asking.lines(8009)[3],
            "  client cert     none sent; the receiver asked for one"
        );
    }
}
