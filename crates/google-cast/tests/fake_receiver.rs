//! The Tokio layer and the trait against a simulated Cast receiver (design D11, D13; tasks 5.1 to
//! 5.4). The receiver runs as its own task over an in-memory stream: it answers PING with PONG
//! unless told not to, and hands every other message to the test. Time is paused, so the limits
//! of 10 and 20 seconds pass at once.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use bytes::Bytes;
use google_cast::api::{CastSession, Client, Error, ErrorKind, Options, PlayerState};
use google_cast::framing::{FrameDecoder, encode};
use google_cast::message::{Inbound, json, read};
use google_cast::{NS_CONNECTION, NS_HEARTBEAT, NS_MEDIA, NS_RECEIVER, RECEIVER, SENDER};
use serde_json::{Value, json as j};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::sync::mpsc;

/// What the test tells the receiver to do.
enum Do {
    /// Send a message from `source`.
    Send(&'static str, &'static str, Value),
    /// Write these bytes as they are.
    Raw(Vec<u8>),
    /// End the stream.
    Close,
}

/// The test's side of the simulated receiver.
struct Receiver {
    tell: mpsc::UnboundedSender<Do>,
    seen: mpsc::UnboundedReceiver<Inbound>,
    /// While set, PING is not answered.
    silent: Arc<AtomicBool>,
    /// While set, the receiver reads nothing.
    deaf: Arc<AtomicBool>,
}

impl Receiver {
    /// Starts the receiver on `stream`.
    fn start<S>(stream: S) -> Self
    where
        S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
    {
        let (tell, mut orders) = mpsc::unbounded_channel::<Do>();
        let (saw, seen) = mpsc::unbounded_channel();
        let silent = Arc::new(AtomicBool::new(false));
        let deaf = Arc::new(AtomicBool::new(false));
        let (quiet, stopped) = (silent.clone(), deaf.clone());
        tokio::spawn(async move {
            let (mut reader, mut writer) = tokio::io::split(stream);
            let mut decoder = FrameDecoder::new();
            let mut buf = vec![0u8; 4096];
            loop {
                let listening = !stopped.load(Ordering::SeqCst);
                tokio::select! {
                    order = orders.recv() => match order {
                        Some(Do::Send(source, namespace, payload)) => {
                            let mut msg = json(SENDER, namespace, &payload);
                            msg.source_id = source.to_owned();
                            let frame = encode(&msg).expect("encodes");
                            if writer.write_all(&frame).await.is_err() { return; }
                        }
                        Some(Do::Raw(bytes)) => {
                            if writer.write_all(&bytes).await.is_err() { return; }
                        }
                        Some(Do::Close) | None => {
                            let _ = writer.shutdown().await;
                            return;
                        }
                    },
                    read_result = reader.read(&mut buf), if listening => {
                        let n = match read_result { Ok(0) | Err(_) => return, Ok(n) => n };
                        for frame in decoder.decode(&buf[..n]).expect("client frames are valid") {
                            let msg = read(&frame).expect("the client sends readable messages");
                            if msg.namespace == NS_HEARTBEAT && msg.kind == "PING" {
                                if !quiet.load(Ordering::SeqCst) {
                                    let mut pong = json(SENDER, NS_HEARTBEAT, &j!({"type": "PONG"}));
                                    pong.source_id = RECEIVER.to_owned();
                                    let frame = encode(&pong).expect("encodes");
                                    if writer.write_all(&frame).await.is_err() { return; }
                                }
                                continue;
                            }
                            let _ = saw.send(msg);
                        }
                    }
                }
            }
        });
        Self {
            tell,
            seen,
            silent,
            deaf,
        }
    }

    fn send(&self, source: &'static str, namespace: &'static str, payload: Value) {
        self.tell
            .send(Do::Send(source, namespace, payload))
            .expect("receiver runs");
    }

    /// The next message the client sent, PINGs left out.
    async fn next(&mut self) -> Inbound {
        tokio::time::timeout(Duration::from_secs(5), self.seen.recv())
            .await
            .expect("a message within 5 s")
            .expect("receiver runs")
    }

    /// The next message on `namespace` of type `kind`, with the ones before it.
    async fn expect(&mut self, namespace: &str, kind: &str) -> Inbound {
        loop {
            let msg = self.next().await;
            if msg.namespace == namespace && msg.kind == kind {
                return msg;
            }
        }
    }

    /// Whether the client sent nothing (but PINGs) for a while.
    async fn quiet_for(&mut self, time: Duration) -> bool {
        tokio::time::timeout(time, self.seen.recv()).await.is_err()
    }
}

fn app(transport: &str, session: &str) -> Value {
    j!({
        "appId": "CC1AD845",
        "displayName": "Default Media Receiver",
        "namespaces": [{"name": NS_MEDIA}],
        "sessionId": session,
        "transportId": transport,
        "statusText": "Casting",
    })
}

fn receiver_status(request_id: u32, application: Option<Value>) -> Value {
    j!({
        "type": "RECEIVER_STATUS",
        "requestId": request_id,
        "status": {
            "applications": application.map(|a| vec![a]).unwrap_or_default(),
            "volume": {"level": 0.5, "muted": false, "controlType": "attenuation", "stepInterval": 0.05},
            "isActiveInput": true,
            "isStandBy": false,
        },
    })
}

fn media_status(request_id: u32, state: &str, title: &str) -> Value {
    j!({
        "type": "MEDIA_STATUS",
        "requestId": request_id,
        "status": [{
            "mediaSessionId": 1,
            "playerState": state,
            "currentTime": 42.0,
            "supportedMediaCommands": 15,
            "media": {"duration": 600.0, "metadata": {"metadataType": 0, "title": title}},
        }],
    })
}

/// A client connected to a fresh receiver, which has answered the first GET_STATUS with
/// `application`.
async fn connected(application: Option<Value>) -> (Client, Receiver) {
    connected_with(65_536, application).await
}

async fn connected_with(buffer: usize, application: Option<Value>) -> (Client, Receiver) {
    let (client_end, receiver_end) = tokio::io::duplex(buffer);
    let mut receiver = Receiver::start(receiver_end);
    let connect = Client::over(client_end, Options::default());
    let serve = async {
        let connect = receiver.expect(NS_CONNECTION, "CONNECT").await;
        assert_eq!(connect.destination, RECEIVER);
        let get = receiver.expect(NS_RECEIVER, "GET_STATUS").await;
        receiver.send(
            RECEIVER,
            NS_RECEIVER,
            receiver_status(get.request_id, application),
        );
    };
    let (client, ()) = tokio::join!(connect, serve);
    (client.expect("connects"), receiver)
}

/// A client that follows the app on transport `t1`, session `s1`, which plays.
async fn following() -> (Client, Receiver) {
    let (client, mut receiver) = connected(Some(app("t1", "s1"))).await;
    let connect = receiver.expect(NS_CONNECTION, "CONNECT").await;
    assert_eq!(connect.destination, "t1");
    let get = receiver.expect(NS_MEDIA, "GET_STATUS").await;
    assert_eq!(get.destination, "t1");
    receiver.send(
        "t1",
        NS_MEDIA,
        media_status(get.request_id, "PLAYING", "First"),
    );
    wait_for_media(&client, "t1").await;
    (client, receiver)
}

async fn wait_for_media(client: &Client, transport: &str) {
    let mut state = client.state();
    tokio::time::timeout(
        Duration::from_secs(5),
        state.wait_for(|s| s.media.as_ref().is_some_and(|m| m.transport == transport)),
    )
    .await
    .expect("media status within 5 s")
    .expect("client runs");
}

fn title(client: &Client) -> Option<String> {
    client
        .state()
        .borrow()
        .media
        .as_ref()
        .and_then(|m| m.status.metadata.as_ref())
        .and_then(|m| m.title.clone())
}

#[tokio::test(start_paused = true)]
async fn connect_and_follow_the_running_app() {
    let (client, _receiver) = following().await;
    let state = client.state().borrow().clone();
    let app = state.receiver.expect("receiver status").app.expect("app");
    assert_eq!(app.transport_id.as_deref(), Some("t1"));
    let media = state.media.expect("media");
    assert_eq!(
        (media.transport.as_str(), media.session.as_str()),
        ("t1", "s1")
    );
    assert_eq!(media.status.player_state, Some(PlayerState::Playing));
    assert_eq!(title(&client).as_deref(), Some("First"));
}

/// D-CI-3: after a switch, a late status of the app before is not taken.
#[tokio::test(start_paused = true)]
async fn a_switch_follows_the_new_app_and_drops_a_late_status_of_the_old_one() {
    let (client, mut receiver) = following().await;
    receiver.send(
        RECEIVER,
        NS_RECEIVER,
        receiver_status(0, Some(app("t2", "s2"))),
    );
    let close = receiver.expect(NS_CONNECTION, "CLOSE").await;
    assert_eq!(close.destination, "t1");
    let connect = receiver.expect(NS_CONNECTION, "CONNECT").await;
    assert_eq!(connect.destination, "t2");
    let get = receiver.expect(NS_MEDIA, "GET_STATUS").await;
    assert_eq!(get.destination, "t2");
    // The old app reports late; nothing of it may show.
    receiver.send("t1", NS_MEDIA, media_status(0, "PLAYING", "Old"));
    receiver.send(
        "t2",
        NS_MEDIA,
        media_status(get.request_id, "PAUSED", "New"),
    );
    wait_for_media(&client, "t2").await;
    assert_eq!(title(&client).as_deref(), Some("New"));
    let media = client.state().borrow().media.clone().expect("media");
    assert_eq!(media.status.player_state, Some(PlayerState::Paused));
}

#[tokio::test(start_paused = true)]
async fn a_close_of_the_receiver_is_answered_and_asks_for_the_status() {
    let (client, mut receiver) = following().await;
    receiver.send("t1", NS_CONNECTION, j!({"type": "CLOSE"}));
    let close = receiver.expect(NS_CONNECTION, "CLOSE").await;
    assert_eq!(close.destination, "t1");
    let get = receiver.expect(NS_RECEIVER, "GET_STATUS").await;
    assert_eq!(get.destination, RECEIVER);
    let mut state = client.state();
    state
        .wait_for(|s| s.media.is_none())
        .await
        .expect("client runs");
}

/// D-CI-8: SEEK never carries `resumeState`, so a paused video stays paused.
#[tokio::test(start_paused = true)]
async fn seek_keeps_the_playback_state_while_playing_and_while_paused() {
    let (client, mut receiver) = following().await;
    for state in ["PLAYING", "PAUSED"] {
        receiver.send("t1", NS_MEDIA, media_status(0, state, "First"));
        let seek = client.seek(120.0);
        let serve = async {
            let msg = receiver.expect(NS_MEDIA, "SEEK").await;
            assert_eq!(msg.destination, "t1");
            assert_eq!(msg.payload.get("currentTime"), Some(&j!(120.0)));
            assert_eq!(msg.payload.get("mediaSessionId"), Some(&j!(1)));
            assert!(
                !msg.payload.contains_key("resumeState"),
                "SEEK with resumeState while {state}"
            );
            receiver.send("t1", NS_MEDIA, media_status(msg.request_id, state, "First"));
        };
        let (result, ()) = tokio::join!(seek, serve);
        result.expect("seek answered");
    }
}

#[tokio::test(start_paused = true)]
async fn volume_and_mute_go_to_the_receiver() {
    let (client, mut receiver) = following().await;
    let set = client.set_volume(0.3);
    let serve = async {
        let msg = receiver.expect(NS_RECEIVER, "SET_VOLUME").await;
        assert_eq!(msg.destination, RECEIVER);
        assert_eq!(msg.payload.get("volume"), Some(&j!({"level": 0.3})));
        receiver.send(
            RECEIVER,
            NS_RECEIVER,
            receiver_status(msg.request_id, Some(app("t1", "s1"))),
        );
    };
    let (result, ()) = tokio::join!(set, serve);
    result.expect("volume answered");

    let mute = client.set_muted(true);
    let serve = async {
        let msg = receiver.expect(NS_RECEIVER, "SET_VOLUME").await;
        assert_eq!(msg.payload.get("volume"), Some(&j!({"muted": true})));
        receiver.send(
            RECEIVER,
            NS_RECEIVER,
            receiver_status(msg.request_id, Some(app("t1", "s1"))),
        );
    };
    let (result, ()) = tokio::join!(mute, serve);
    result.expect("mute answered");
}

#[tokio::test(start_paused = true)]
async fn a_refusal_fails_the_request_and_the_connection_stays() {
    let (client, mut receiver) = following().await;
    let seek = client.seek(10.0);
    let serve = async {
        let msg = receiver.expect(NS_MEDIA, "SEEK").await;
        receiver.send(
            "t1",
            NS_MEDIA,
            j!({"type": "INVALID_REQUEST", "requestId": msg.request_id, "reason": "INVALID_COMMAND"}),
        );
    };
    let (result, ()) = tokio::join!(seek, serve);
    let error = result.expect_err("refused");
    assert_eq!(error.kind(), ErrorKind::Refused);
    assert!(
        error
            .to_string()
            .contains("INVALID_REQUEST (INVALID_COMMAND)"),
        "{error}"
    );
    assert_still_up(&client, &mut receiver).await;
}

#[tokio::test(start_paused = true)]
async fn a_request_without_an_answer_times_out_and_the_connection_stays() {
    let (client, mut receiver) = following().await;
    let started = tokio::time::Instant::now();
    let seek = client.seek(10.0);
    let serve = receiver.expect(NS_MEDIA, "SEEK");
    let (result, _) = tokio::join!(seek, serve);
    assert_eq!(result.expect_err("no answer").kind(), ErrorKind::Timeout);
    assert_eq!(started.elapsed(), Duration::from_secs(10));
    assert_still_up(&client, &mut receiver).await;
}

#[tokio::test(start_paused = true)]
async fn seek_without_a_media_session_sends_nothing() {
    let (client, mut receiver) = connected(None).await;
    let error = client.seek(10.0).await.expect_err("nothing plays");
    assert_eq!(error.kind(), ErrorKind::NoMediaSession);
    assert!(receiver.quiet_for(Duration::from_secs(1)).await);
}

async fn assert_still_up(client: &Client, receiver: &mut Receiver) {
    let refresh = client.refresh();
    let serve = async {
        let msg = receiver.expect(NS_RECEIVER, "GET_STATUS").await;
        receiver.send(
            RECEIVER,
            NS_RECEIVER,
            receiver_status(msg.request_id, Some(app("t1", "s1"))),
        );
    };
    let (result, ()) = tokio::join!(refresh, serve);
    result.expect("the connection is still up");
}

#[tokio::test(start_paused = true)]
async fn a_silent_receiver_is_lost_after_twenty_seconds() {
    let (client, receiver) = following().await;
    receiver.silent.store(true, Ordering::SeqCst);
    let started = tokio::time::Instant::now();
    let error = client.closed().await;
    assert_eq!(error.kind(), ErrorKind::Lost);
    assert!(matches!(error, Error::NoHeartbeat(_)), "{error:?}");
    assert!(
        started.elapsed() <= Duration::from_secs(20),
        "{:?}",
        started.elapsed()
    );
}

#[tokio::test(start_paused = true)]
async fn a_receiver_that_stops_reading_is_lost_after_the_write_limit() {
    let (client, receiver) = connected_with(256, Some(app("t1", "s1"))).await;
    receiver.deaf.store(true, Ordering::SeqCst);
    let started = tokio::time::Instant::now();
    // Enough to fill the small buffer; the requests fail with the end.
    let volumes = async {
        for _ in 0..8 {
            let _ = tokio::time::timeout(Duration::from_millis(1), client.set_volume(0.1)).await;
        }
    };
    let ((), error) = tokio::join!(volumes, client.closed());
    assert_eq!(error.kind(), ErrorKind::Lost);
    assert!(
        matches!(&error, Error::Lost(inner) if matches!(**inner, Error::WriteStalled(_)))
            || matches!(&error, Error::WriteStalled(_)),
        "{error:?}"
    );
    // The write limit, from the first write that did not go through (the test's own waits of
    // 1 ms come before it).
    let elapsed = started.elapsed();
    assert!(
        elapsed >= Duration::from_secs(10) && elapsed < Duration::from_secs(11),
        "{elapsed:?}"
    );
}

#[tokio::test(start_paused = true)]
async fn a_frame_over_the_limit_ends_the_connection_as_a_protocol_error() {
    let (client, receiver) = following().await;
    let mut header = 70_000u32.to_be_bytes().to_vec();
    header.extend_from_slice(&[0; 16]);
    receiver.tell.send(Do::Raw(header)).expect("receiver runs");
    let error = client.closed().await;
    assert_eq!(error.kind(), ErrorKind::Protocol);
}

#[tokio::test(start_paused = true)]
async fn closing_sends_close_to_every_virtual_connection_in_order() {
    let (client, mut receiver) = following().await;
    client.close().await;
    let first = receiver.expect(NS_CONNECTION, "CLOSE").await;
    let second = receiver.expect(NS_CONNECTION, "CLOSE").await;
    assert_eq!(
        (first.destination.as_str(), second.destination.as_str()),
        (RECEIVER, "t1")
    );
}

#[tokio::test(start_paused = true)]
async fn requests_after_the_end_fail_with_the_end_reason() {
    let (client, receiver) = following().await;
    receiver.tell.send(Do::Close).expect("receiver runs");
    let reason = client.closed().await;
    assert_eq!(reason.kind(), ErrorKind::Lost);
    let error = client.set_volume(0.2).await.expect_err("ended");
    assert_eq!(error.kind(), ErrorKind::Lost);
}

#[tokio::test(start_paused = true)]
async fn a_receiver_without_a_status_is_unreachable_after_the_connect_limit() {
    let (client_end, receiver_end) = tokio::io::duplex(65_536);
    let _receiver = Receiver::start(receiver_end);
    let started = tokio::time::Instant::now();
    let error = Client::over(client_end, Options::default())
        .await
        .expect_err("no status");
    assert_eq!(error.kind(), ErrorKind::Unreachable);
    assert_eq!(started.elapsed(), Duration::from_secs(10));
}

/// Ported from PyChromecast 14.1.1, tests/test_socket_client.py::test_read_message_before_connection_closed
#[tokio::test(start_paused = true)]
async fn a_message_just_before_the_end_is_taken() {
    let (client, receiver) = following().await;
    receiver.send("t1", NS_MEDIA, media_status(0, "PAUSED", "Last"));
    receiver.tell.send(Do::Close).expect("receiver runs");
    let reason = client.closed().await;
    assert_eq!(reason.kind(), ErrorKind::Lost);
    assert_eq!(title(&client).as_deref(), Some("Last"));
}

/// Ported from PyChromecast 14.1.1, tests/test_socket_client.py::test_read_connection_closed
#[tokio::test(start_paused = true)]
async fn a_closed_connection_is_detected() {
    let (client, receiver) = connected(None).await;
    receiver.tell.send(Do::Close).expect("receiver runs");
    let reason = client.closed().await;
    assert_eq!(reason.kind(), ErrorKind::Lost);
    assert!(
        matches!(&reason, Error::Lost(inner) if matches!(**inner, Error::ConnectionClosed)),
        "{reason:?}"
    );
}

/// Ported from PyChromecast 14.1.1, tests/test_receiver.py::test_response_without_type_is_routed
#[tokio::test(start_paused = true)]
async fn a_reply_without_a_type_is_ignored_and_the_connection_stays() {
    let (client, mut receiver) = following().await;
    receiver.send(
        RECEIVER,
        NS_RECEIVER,
        j!({"responseType": "GET_APP_AVAILABILITY", "requestId": 7, "availability": {}}),
    );
    assert_still_up(&client, &mut receiver).await;
}

/// The device task of the driver is generic over the trait; this drives a session through it
/// only (task 5.2).
async fn seek_through_the_trait<S: CastSession>(session: &S) -> Result<(), Error> {
    let state = session.state();
    let playing = state
        .borrow()
        .media
        .as_ref()
        .is_some_and(|m| m.status.player_state == Some(PlayerState::Playing));
    assert!(playing);
    session.seek(5.0).await
}

#[tokio::test(start_paused = true)]
async fn the_session_trait_drives_the_client() {
    let (client, mut receiver) = following().await;
    let seek = seek_through_the_trait(&client);
    let serve = async {
        let msg = receiver.expect(NS_MEDIA, "SEEK").await;
        receiver.send(
            "t1",
            NS_MEDIA,
            media_status(msg.request_id, "PLAYING", "First"),
        );
    };
    let (result, ()) = tokio::join!(seek, serve);
    result.expect("seek answered");
    CastSession::close(client).await;
}

/// A fake connector of a test of the driver compiles against the trait (task 5.2).
#[allow(dead_code)]
struct FakeConnector;

impl google_cast::api::CastConnector for FakeConnector {
    type Session = Client;
    async fn connect(&self, _address: std::net::IpAddr) -> Result<Client, Error> {
        Err(Error::ConnectionClosed)
    }
}

/// Frames as the receiver would write them, for the decoder of the layer.
#[allow(dead_code)]
fn frame(source: &str, namespace: &str, payload: &Value) -> Bytes {
    let mut msg = json(SENDER, namespace, payload);
    msg.source_id = source.to_owned();
    encode(&msg).expect("encodes")
}

/// Task 5.3: one connection over real TLS, with the configuration of the protocol crate and a
/// receiver with a self-signed certificate.
#[tokio::test]
async fn a_connection_over_tls_with_a_self_signed_receiver() {
    use rcgen::{CertificateParams, KeyPair};
    use rustls::pki_types::{PrivateKeyDer, PrivatePkcs8KeyDer};

    let key = KeyPair::generate().expect("key");
    let certificate = CertificateParams::new(vec!["receiver".to_owned()])
        .expect("params")
        .self_signed(&key)
        .expect("certificate")
        .der()
        .clone();
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let server = rustls::ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .expect("versions")
        .with_no_client_auth()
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
        let stream = acceptor.accept(tcp).await.expect("handshake");
        let mut receiver = Receiver::start(stream);
        let get = receiver.expect(NS_RECEIVER, "GET_STATUS").await;
        receiver.send(RECEIVER, NS_RECEIVER, receiver_status(get.request_id, None));
        receiver
    };
    let tls = Arc::new(androidtv_remote::tls::config_without_identity().expect("config"));
    let connect = Client::connect(address.ip(), address.port(), tls, Options::default());
    let (client, mut receiver) = tokio::join!(connect, serve);
    let client = client.expect("connects over TLS");
    assert!(client.state().borrow().receiver.is_some());
    client.close().await;
    let close = receiver.expect(NS_CONNECTION, "CLOSE").await;
    assert_eq!(close.destination, RECEIVER);
}

/// A writer into a shared buffer, for the log test.
#[derive(Clone, Default)]
struct Captured(Arc<std::sync::Mutex<Vec<u8>>>);

impl std::io::Write for Captured {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.lock().expect("lock").extend_from_slice(buf);
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// Task 5.4, design D14: nothing of a payload in the log, at any level, and no token in the
/// `Debug` of the state. The subscriber is process-wide: one for a thread misses events whose
/// call sites other tests registered first.
#[tokio::test(start_paused = true)]
async fn the_log_holds_no_payload() {
    let captured = Captured::default();
    let writer = captured.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_max_level(tracing::Level::TRACE)
        .with_ansi(false)
        .with_writer(move || writer.clone())
        .finish();
    tracing::subscriber::set_global_default(subscriber).expect("the only global subscriber");

    let (client, receiver) = following().await;
    receiver.send(
        "t1",
        NS_MEDIA,
        j!({
            "type": "MEDIA_STATUS",
            "requestId": 0,
            "status": [{
                "mediaSessionId": 1,
                "playerState": "PLAYING",
                "customData": {"token": "SECRET-CUSTOM"},
                "media": {
                    "contentId": "https://media.example/v.mp4?token=SECRET-CONTENT",
                    "metadata": {
                        "metadataType": 0,
                        "title": "Visible title",
                        "images": [{"url": "https://plex.example/photo/1?X-Plex-Token=SECRET-IMAGE#SECRET-FRAGMENT"}],
                    },
                },
            }],
        }),
    );
    let mut state = client.state();
    state
        .wait_for(|s| {
            s.media
                .as_ref()
                .and_then(|m| m.status.metadata.as_ref())
                .is_some_and(|m| m.title.as_deref() == Some("Visible title"))
        })
        .await
        .expect("client runs");
    let debug = format!("{:?}", client.state().borrow());
    client.close().await;

    let log = String::from_utf8(captured.0.lock().expect("lock").clone()).expect("text");
    assert!(log.contains("MEDIA_STATUS"), "the log was captured: {log}");
    for secret in [
        "SECRET-CUSTOM",
        "SECRET-CONTENT",
        "SECRET-IMAGE",
        "SECRET-FRAGMENT",
        "Visible title",
    ] {
        assert!(!log.contains(secret), "{secret} in the log:\n{log}");
    }
    for secret in [
        "SECRET-CUSTOM",
        "SECRET-CONTENT",
        "SECRET-IMAGE",
        "SECRET-FRAGMENT",
    ] {
        assert!(
            !debug.contains(secret),
            "{secret} in the Debug of the state:\n{debug}"
        );
    }
    assert!(debug.contains("plex.example/photo/1"), "{debug}");
}
