//! End-to-end tests of pairing and of a session against a simulated TV (crate `fake-tv`), whose
//! side each test plays step by step.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use std::sync::Arc;
use std::time::Duration;

use androidtv_remote::device_cert::RsaPublicKey;
use androidtv_remote::keycode::{Direction, KeyCode};
use androidtv_remote::pairing::Pairing;
use androidtv_remote::proto::polo::outer_message::{Payload, Status};
use androidtv_remote::proto::polo::{
    Configuration, ConfigurationAck, Options as PoloOptions, OuterMessage, PairingRequest,
    PairingRequestAck, Secret, SecretAck,
};
use androidtv_remote::proto::remote::client_message::MessageType as FromClient;
use androidtv_remote::proto::remote::server_message::MessageType as ToClient;
use androidtv_remote::proto::remote::{
    ClientMessage, RemoteAppLinkLaunchRequest, RemoteConfigure, RemoteConfigureDone,
    RemoteDeviceInfo, RemoteEditorInfo, RemoteImeStartInput, RemoteKeyInject, RemotePingRequest,
    RemotePingResponse, RemoteServerConfigure, RemoteSetActive, RemoteStart, RemoteVoiceBegin,
    RemoteVoiceEnd, RemoteVoiceSessionRequest, RemoteVolumeState, ServerMessage,
};
use androidtv_remote::session::{Features, Options, Session, VoiceConfig, VoiceStart, Volume};
use androidtv_remote::{DeviceCertificate, Error, ErrorKind, Identity};
use fake_tv::{FakeTv, TV_FEATURES, Wire};
use prost::Message;
use sha2::{Digest, Sha256};
use tokio::net::TcpListener;

/// An identity in the form the Python driver stores it: the key is PKCS#1. It was generated for
/// this test with OpenSSL and is used nowhere else.
const LEGACY_CERT: &str = include_str!("data/python_driver_cert.pem");
const LEGACY_KEY: &str = include_str!("data/python_driver_key.pem");

const TIMEOUT: Duration = Duration::from_secs(5);

/// The client's messages of the pairing, by the payload the test expects.
trait Sent {
    fn pairing_request(self) -> PairingRequest;
    fn options(self) -> PoloOptions;
    fn configuration(self) -> Configuration;
    fn secret(self) -> Secret;
}

impl Sent for OuterMessage {
    fn pairing_request(self) -> PairingRequest {
        match self.payload {
            Some(Payload::PairingRequest(request)) => request,
            other => panic!("a pairing request, not {other:?}"),
        }
    }

    fn options(self) -> PoloOptions {
        match self.payload {
            Some(Payload::Options(options)) => options,
            other => panic!("options, not {other:?}"),
        }
    }

    fn configuration(self) -> Configuration {
        match self.payload {
            Some(Payload::Configuration(configuration)) => configuration,
            other => panic!("a configuration, not {other:?}"),
        }
    }

    fn secret(self) -> Secret {
        match self.payload {
            Some(Payload::Secret(secret)) => secret,
            other => panic!("a secret, not {other:?}"),
        }
    }
}

fn ok(msg: OuterMessage) -> OuterMessage {
    OuterMessage {
        protocol_version: 2,
        status: Status::Ok as i32,
        ..msg
    }
}

/// Serves the pairing protocol once and returns the secret the client sent.
async fn serve_pairing(tv: &FakeTv) -> Vec<u8> {
    let mut framed = Wire::<OuterMessage>::new(tv.accept().await);

    let request = framed.next().await.expect("message").expect("valid");
    let request = request.pairing_request();
    assert_eq!(request.service_name, "atvremote");
    assert_eq!(request.client_name.as_deref(), Some("Test Remote"));
    framed
        .send(ok(OuterMessage {
            payload: Some(Payload::PairingRequestAck(PairingRequestAck::default())),
            ..Default::default()
        }))
        .await
        .expect("send");

    let options = framed
        .next()
        .await
        .expect("message")
        .expect("valid")
        .options();
    assert_eq!(options.input_encodings.len(), 1);
    assert_eq!(options.input_encodings[0].symbol_length, 6);
    framed
        .send(ok(OuterMessage {
            payload: Some(Payload::Options(PoloOptions::default())),
            ..Default::default()
        }))
        .await
        .expect("send");

    let configuration = framed
        .next()
        .await
        .expect("message")
        .expect("valid")
        .configuration();
    assert_eq!(configuration.encoding.symbol_length, 6);
    framed
        .send(ok(OuterMessage {
            payload: Some(Payload::ConfigurationAck(ConfigurationAck::default())),
            ..Default::default()
        }))
        .await
        .expect("send");

    let secret = framed
        .next()
        .await
        .expect("message")
        .expect("valid")
        .secret()
        .secret;
    framed
        .send(ok(OuterMessage {
            payload: Some(Payload::SecretAck(SecretAck { secret: Vec::new() })),
            ..Default::default()
        }))
        .await
        .expect("send");
    secret
}

/// The code a TV would show for these two keys and the random part `nonce`, with the secret.
fn code_for(client: &RsaPublicKey, tv: &RsaPublicKey, nonce: [u8; 2]) -> (String, Vec<u8>) {
    let secret = Sha256::new()
        .chain_update(&client.modulus)
        .chain_update(&client.exponent)
        .chain_update(&tv.modulus)
        .chain_update(&tv.exponent)
        .chain_update(nonce)
        .finalize();
    (
        format!("{:02X}{:02X}{:02X}", secret[0], nonce[0], nonce[1]),
        secret.to_vec(),
    )
}

/// The TV's side of the remote service: the client's messages in, the TV's out.
type RemoteWire = Wire<ClientMessage, ServerMessage>;

/// A message of the TV.
fn tv_msg(msg: ToClient) -> ServerMessage {
    ServerMessage {
        message_type: Some(msg),
    }
}

/// The TV's "voice begin": it asks for session `id`.
fn voice_request(id: i32) -> ServerMessage {
    tv_msg(ToClient::RemoteVoiceBegin(RemoteVoiceSessionRequest {
        session_id: Some(id),
        ..Default::default()
    }))
}

/// The TV's volume report.
fn volume(level: i32, max: i32) -> ServerMessage {
    tv_msg(ToClient::RemoteSetVolumeLevel(RemoteVolumeState {
        volume_max: Some(max),
        volume_level: Some(level),
        ..Default::default()
    }))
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
                    Some(FromClient::$variant(m)) => Some(m.clone()),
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
}

/// androidtvremote2's `RemoteVoicePayload`, the wrapper of the legacy voice mode. Not a message
/// of the protocol.
#[derive(Clone, PartialEq, prost::Message)]
struct LegacyVoicePayload {
    #[prost(int32, tag = "1")]
    session_id: i32,
    #[prost(bytes = "vec", tag = "2")]
    samples: Vec<u8>,
}

fn configure(features: i32) -> ServerMessage {
    tv_msg(ToClient::RemoteConfigure(RemoteServerConfigure {
        features: Some(features),
        device_info: Some(RemoteDeviceInfo {
            model: Some("Fake TV".to_owned()),
            vendor: Some("Acme".to_owned()),
            app_version: Some("9.9".to_owned()),
            ..Default::default()
        }),
        ..Default::default()
    }))
}

/// Runs the start of a session as a TV does and returns the connection, ready for commands.
async fn serve_session_start(tv: &FakeTv, features: i32) -> (RemoteWire, i32) {
    let mut framed = RemoteWire::new(tv.accept().await);

    framed.send(configure(features)).await.expect("send");
    let answer = framed
        .next()
        .await
        .expect("message")
        .expect("valid")
        .remote_configure()
        .expect("configure");
    assert_eq!(
        answer
            .device_info
            .as_ref()
            .expect("client info")
            .package_name
            .as_deref(),
        Some("atvremote")
    );

    framed
        .send(tv_msg(ToClient::RemoteSetActive(RemoteConfigureDone {})))
        .await
        .expect("send");
    let active = framed
        .next()
        .await
        .expect("message")
        .expect("valid")
        .remote_set_active()
        .expect("set active")
        .active_features();
    assert_eq!(
        active,
        answer.features(),
        "the client activates the features it configured"
    );

    framed
        .send(tv_msg(ToClient::RemoteStart(RemoteStart {
            started: Some(true),
        })))
        .await
        .expect("send");
    (framed, active)
}

fn test_identity() -> Identity {
    Identity::generate("test-remote")
        .expect("identity")
        .identity
}

#[tokio::test]
async fn pairing_sends_the_secret_for_the_code_the_tv_shows() {
    let tv = FakeTv::start().await;
    let identity = test_identity();
    let tv_key = DeviceCertificate::parse(tv.certificate())
        .expect("TV certificate")
        .public_key;
    let (code, secret) = code_for(identity.public_key(), &tv_key, [0x12, 0xAB]);

    let (received, device) = tokio::join!(serve_pairing(&tv), async {
        let mut pairing = Pairing::start("127.0.0.1", tv.port(), &identity, "Test Remote", TIMEOUT)
            .await
            .expect("starts");
        assert_eq!(pairing.device().name, "Fake TV");
        pairing
            .check_code(&code)
            .expect("the code the TV shows passes the check");
        pairing.finish(&code).await.expect("finishes")
    });

    assert_eq!(received, secret);
    assert_eq!(device.mac, "AA:BB:CC:DD:EE:FF");
    assert_eq!(device.device_id(), "AABBCCDDEEFF");
}

#[tokio::test]
async fn a_mistyped_code_is_refused_without_telling_the_tv() {
    let tv = FakeTv::start().await;
    let identity = test_identity();
    let tv_key = DeviceCertificate::parse(tv.certificate())
        .expect("TV certificate")
        .public_key;
    let (code, _) = code_for(identity.public_key(), &tv_key, [0x12, 0xAB]);
    let mistyped = format!(
        "{}{}",
        &code[..5],
        if code.ends_with('0') { '1' } else { '0' }
    );

    let serve = async {
        let mut framed = Wire::<OuterMessage>::new(tv.accept().await);
        for answer in [
            OuterMessage {
                payload: Some(Payload::PairingRequestAck(PairingRequestAck::default())),
                ..Default::default()
            },
            OuterMessage {
                payload: Some(Payload::Options(PoloOptions::default())),
                ..Default::default()
            },
            OuterMessage {
                payload: Some(Payload::ConfigurationAck(ConfigurationAck::default())),
                ..Default::default()
            },
        ] {
            framed.next().await.expect("message").expect("valid");
            framed.send(ok(answer)).await.expect("send");
        }
        // Nothing more may arrive: the client closes without sending a secret.
        assert!(
            framed.next().await.is_none_or(|m| m.is_err()),
            "no secret is sent"
        );
    };
    let pair = async {
        let mut pairing = Pairing::start("127.0.0.1", tv.port(), &identity, "Test Remote", TIMEOUT)
            .await
            .expect("starts");
        assert!(matches!(
            pairing.finish(&mistyped).await,
            Err(Error::InvalidCode(_))
        ));
    };
    tokio::join!(serve, pair);
}

#[tokio::test]
async fn a_tv_that_rejects_pairing_is_reported() {
    let tv = FakeTv::start().await;
    let identity = test_identity();
    let serve = async {
        let mut framed = Wire::<OuterMessage>::new(tv.accept().await);
        framed.next().await.expect("message").expect("valid");
        let error = OuterMessage {
            protocol_version: 2,
            status: Status::Error as i32,
            ..Default::default()
        };
        framed.send(error).await.expect("send");
    };
    let pair = Pairing::start("127.0.0.1", tv.port(), &identity, "Test Remote", TIMEOUT);
    let ((), result) = tokio::join!(serve, pair);
    assert!(
        matches!(result, Err(Error::PairingRejected(400))),
        "{result:?}"
    );
}

#[tokio::test]
async fn a_session_negotiates_features_and_reports_the_device() {
    let tv = FakeTv::start().await;
    let identity = test_identity();

    let ((_tv_side, active), session) =
        tokio::join!(serve_session_start(&tv, TV_FEATURES), async {
            Session::connect(
                "127.0.0.1",
                tv.port(),
                &identity,
                Options {
                    timeout: TIMEOUT,
                    ..Options::default()
                },
            )
            .await
            .expect("connects")
        });

    let info = session.info();
    assert_eq!(info.device.manufacturer, "Acme");
    assert_eq!(info.device.model, "Fake TV");
    assert_eq!(info.device.software_version, "9.9");
    assert!(info.supported.contains(Features::VOICE));
    // Voice was not asked for, and the unknown feature is not activated.
    assert_eq!(
        info.active,
        Features::PING
            | Features::KEY
            | Features::IME
            | Features::POWER
            | Features::VOLUME
            | Features::APP_LINK
    );
    assert_eq!(active, info.active.bits());
    assert!(session.state().borrow().is_on);
}

#[tokio::test]
async fn keys_and_app_links_reach_the_tv_and_state_comes_back() {
    let tv = FakeTv::start().await;
    let identity = test_identity();
    let ((mut tv_side, _), session) = tokio::join!(serve_session_start(&tv, TV_FEATURES), async {
        Session::connect(
            "127.0.0.1",
            tv.port(),
            &identity,
            Options {
                timeout: TIMEOUT,
                ..Options::default()
            },
        )
        .await
        .expect("connects")
    });

    session
        .key("HOME".parse::<KeyCode>().expect("key"), Direction::Short)
        .await
        .expect("sent");
    let key = tv_side
        .next()
        .await
        .expect("message")
        .expect("valid")
        .remote_key_inject()
        .expect("key press");
    assert_eq!(
        (key.key_code, key.direction),
        (Some(3), Some(Direction::Short as i32))
    );

    session.launch_app("com.example.app").await.expect("sent");
    let launch = tv_side
        .next()
        .await
        .expect("message")
        .expect("valid")
        .remote_app_link_launch_request()
        .expect("app link");
    assert_eq!(
        launch.app_link.as_deref(),
        Some("market://launch?id=com.example.app")
    );

    let mut state = session.state();
    tv_side
        .send(tv_msg(ToClient::RemoteImeStartInput(RemoteImeStartInput {
            editor_info: Some(RemoteEditorInfo {
                package_name: Some("com.example.app".to_owned()),
                ..Default::default()
            }),
            extracted_text: None,
        })))
        .await
        .expect("send");
    state.changed().await.expect("session is alive");
    assert_eq!(state.borrow_and_update().current_app, "com.example.app");

    tv_side
        .send(tv_msg(ToClient::RemoteSetVolumeLevel(RemoteVolumeState {
            volume_max: Some(100),
            volume_level: Some(30),
            volume_muted: Some(true),
            ..Default::default()
        })))
        .await
        .expect("send");
    state.changed().await.expect("session is alive");
    assert_eq!(
        state.borrow_and_update().volume,
        Some(Volume {
            level: Some(30),
            max: Some(100),
            muted: Some(true),
            ..Volume::default()
        })
    );

    tv_side
        .send(tv_msg(ToClient::RemoteStart(RemoteStart {
            started: Some(false),
        })))
        .await
        .expect("send");
    state.changed().await.expect("session is alive");
    assert!(!state.borrow_and_update().is_on);
}

#[tokio::test]
async fn pings_are_answered_with_their_value() {
    let tv = FakeTv::start().await;
    let identity = test_identity();
    let ((mut tv_side, _), _session) = tokio::join!(serve_session_start(&tv, TV_FEATURES), async {
        Session::connect(
            "127.0.0.1",
            tv.port(),
            &identity,
            Options {
                timeout: TIMEOUT,
                ..Options::default()
            },
        )
        .await
        .expect("connects")
    });

    tv_side
        .send(tv_msg(ToClient::RemotePingRequest(RemotePingRequest {
            id: Some(42),
            uptime_millis: None,
        })))
        .await
        .expect("send");
    let pong = tv_side
        .next()
        .await
        .expect("message")
        .expect("valid")
        .remote_ping_response()
        .expect("ping response");
    assert_eq!(pong.id, Some(42));
}

#[tokio::test]
async fn the_session_ends_when_the_tv_closes_and_commands_then_fail() {
    let tv = FakeTv::start().await;
    let identity = test_identity();
    let ((tv_side, _), session) = tokio::join!(serve_session_start(&tv, TV_FEATURES), async {
        Session::connect(
            "127.0.0.1",
            tv.port(),
            &identity,
            Options {
                timeout: TIMEOUT,
                ..Options::default()
            },
        )
        .await
        .expect("connects")
    });

    drop(tv_side);
    let reason = tokio::time::timeout(TIMEOUT, session.closed())
        .await
        .expect("ends");
    // A session that was ready and ends is lost: its owner tries again at once (design D7).
    assert_eq!(reason.kind(), ErrorKind::Lost, "{reason:?}");
    let result = session
        .key("HOME".parse::<KeyCode>().expect("key"), Direction::Short)
        .await;
    assert!(
        matches!(&result, Err(error) if error.kind() == ErrorKind::Lost),
        "{result:?}"
    );
}

#[tokio::test]
async fn a_silent_connection_is_closed_after_the_idle_timeout() {
    let tv = FakeTv::start().await;
    let identity = test_identity();
    let ((_tv_side, _), session) = tokio::join!(serve_session_start(&tv, TV_FEATURES), async {
        Session::connect(
            "127.0.0.1",
            tv.port(),
            &identity,
            Options {
                timeout: TIMEOUT,
                ..Options::default()
            },
        )
        .await
        .expect("connects")
    });

    // The TV side stays open but sends nothing. With the clock paused, time advances to the
    // idle timeout as soon as nothing else can run.
    tokio::time::pause();
    let reason = session.closed().await;
    assert!(matches!(reason, Error::Idle(_)), "{reason:?}");
}

#[tokio::test]
async fn a_tv_that_never_becomes_ready_times_out() {
    let tv = FakeTv::start().await;
    let identity = test_identity();
    let serve = async {
        let mut framed = RemoteWire::new(tv.accept().await);
        framed.send(configure(TV_FEATURES)).await.expect("send");
        // Keep the connection open without ever sending `remote_start`.
        while framed.next().await.is_some() {}
    };
    let connect = Session::connect(
        "127.0.0.1",
        tv.port(),
        &identity,
        Options {
            timeout: Duration::from_millis(300),
            ..Options::default()
        },
    );
    // The client gives up with a timeout and closes the connection: the TV's side ends too.
    let ((), result) = tokio::time::timeout(TIMEOUT, async { tokio::join!(serve, connect) })
        .await
        .expect("the client closes the connection after giving up");
    assert!(matches!(result, Err(Error::Timeout(..))), "{result:?}");
}

#[tokio::test]
async fn an_identity_stored_by_the_python_driver_connects() {
    let tv = FakeTv::start().await;
    assert!(
        LEGACY_KEY.starts_with("-----BEGIN RSA PRIVATE KEY-----"),
        "the test key is PKCS#1"
    );
    let identity =
        Identity::from_pem(LEGACY_CERT.as_bytes(), LEGACY_KEY.as_bytes()).expect("loads");

    let ((_tv_side, _), session) = tokio::join!(serve_session_start(&tv, TV_FEATURES), async {
        Session::connect(
            "127.0.0.1",
            tv.port(),
            &identity,
            Options {
                timeout: TIMEOUT,
                ..Options::default()
            },
        )
        .await
    });
    assert!(session.is_ok(), "{:?}", session.err());
}

// --- Pairing over the Tokio layer (M2 task 5.1) ---

/// Runs the pairing exchange up to the code the TV shows and returns the connection.
async fn serve_pairing_until_code(tv: &FakeTv) -> Wire<OuterMessage> {
    let mut wire = Wire::<OuterMessage>::new(tv.accept().await);
    for answer in [
        OuterMessage {
            payload: Some(Payload::PairingRequestAck(PairingRequestAck::default())),
            ..Default::default()
        },
        OuterMessage {
            payload: Some(Payload::Options(PoloOptions::default())),
            ..Default::default()
        },
        OuterMessage {
            payload: Some(Payload::ConfigurationAck(ConfigurationAck::default())),
            ..Default::default()
        },
    ] {
        wire.next().await.expect("message").expect("valid");
        wire.send(ok(answer)).await.expect("send");
    }
    wire
}

fn tv_key(tv: &FakeTv) -> RsaPublicKey {
    DeviceCertificate::parse(tv.certificate())
        .expect("TV certificate")
        .public_key
}

#[tokio::test]
async fn a_mistyped_code_and_then_the_right_one_pair_over_one_connection() {
    let tv = FakeTv::start().await;
    let identity = test_identity();
    let (code, secret) = code_for(identity.public_key(), &tv_key(&tv), [0x12, 0xAB]);
    let mistyped = format!(
        "{:02X}{}",
        u8::from_str_radix(&code[..2], 16).expect("hex") ^ 1,
        &code[2..]
    );

    let (received, result) = tokio::join!(serve_pairing(&tv), async {
        let mut pairing = Pairing::start("127.0.0.1", tv.port(), &identity, "Test Remote", TIMEOUT)
            .await
            .expect("starts");
        let first = pairing.finish(&mistyped).await;
        assert_eq!(first.expect_err("refused").kind(), ErrorKind::InvalidCode);
        pairing.finish(&code).await
    });
    assert_eq!(
        received, secret,
        "the TV got the secret of the right code only"
    );
    result.expect("pairs");
}

#[tokio::test]
async fn the_tv_closing_while_the_code_is_shown_ends_the_pairing() {
    let tv = FakeTv::start().await;
    let identity = test_identity();
    let (code, _) = code_for(identity.public_key(), &tv_key(&tv), [0x12, 0xAB]);
    let (wire, pairing) = tokio::join!(serve_pairing_until_code(&tv), async {
        Pairing::start("127.0.0.1", tv.port(), &identity, "Test Remote", TIMEOUT)
            .await
            .expect("starts")
    });
    let mut pairing = pairing;
    // The user dismissed the dialog on the TV.
    wire.close().await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    let result = pairing.finish(&code).await;
    assert!(matches!(result, Err(Error::ConnectionClosed)), "{result:?}");
}

/// Ported from androidtvremote2 0.3.3, tests/test_pairing.py::test_pairing_requires_a_connection
#[tokio::test]
async fn pairing_requires_a_connection() {
    // Nothing listens on the port any more.
    let port = {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        listener.local_addr().expect("address").port()
    };
    let identity = test_identity();
    let result = Pairing::start("127.0.0.1", port, &identity, "Test Remote", TIMEOUT).await;
    assert_eq!(
        result.expect_err("no connection").kind(),
        ErrorKind::Unreachable
    );
}

/// Ported from androidtvremote2 0.3.3, tests/test_pairing.py::test_connection_lost_while_pairing
#[tokio::test]
async fn connection_lost_while_pairing() {
    let tv = FakeTv::start().await;
    let identity = test_identity();
    let serve = async {
        let mut wire = Wire::<OuterMessage>::new(tv.accept().await);
        wire.next().await.expect("pairing request").expect("valid");
        wire.close().await;
    };
    let ((), result) = tokio::join!(
        serve,
        Pairing::start("127.0.0.1", tv.port(), &identity, "Test Remote", TIMEOUT)
    );
    assert!(matches!(result, Err(Error::ConnectionClosed)), "{result:?}");
}

/// Ported from androidtvremote2 0.3.3, tests/test_androidtv_remote.py::test_finish_pairing_after_disconnect_raises
#[tokio::test]
async fn finish_pairing_after_disconnect_raises() {
    let tv = FakeTv::start().await;
    let identity = test_identity();
    let (code, _) = code_for(identity.public_key(), &tv_key(&tv), [0x12, 0xAB]);
    let (wire, pairing) = tokio::join!(serve_pairing_until_code(&tv), async {
        Pairing::start("127.0.0.1", tv.port(), &identity, "Test Remote", TIMEOUT)
            .await
            .expect("starts")
    });
    let mut pairing = pairing;
    drop(wire);
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(matches!(
        pairing.finish(&code).await,
        Err(Error::ConnectionClosed)
    ));
    // And again: the pairing stays over.
    assert!(matches!(
        pairing.finish(&code).await,
        Err(Error::ConnectionClosed)
    ));
}

// --- The session over the Tokio layer (M2 task 5.2) ---

/// A session with voice asked for, connected to a TV that grants it.
async fn voice_session(tv: &FakeTv, identity: &Identity) -> (RemoteWire, Session) {
    let ((wire, _), session) = tokio::join!(serve_session_start(tv, TV_FEATURES), async {
        Session::connect(
            "127.0.0.1",
            tv.port(),
            identity,
            Options {
                timeout: TIMEOUT,
                voice: true,
                ..Options::default()
            },
        )
        .await
        .expect("connects")
    });
    (wire, session)
}

/// A session whose TV closed the connection, after the session saw it end.
async fn ended_session() -> Session {
    let tv = FakeTv::start().await;
    let identity = test_identity();
    let (wire, session) = voice_session(&tv, &identity).await;
    drop(wire);
    let reason = tokio::time::timeout(TIMEOUT, session.closed())
        .await
        .expect("ends");
    assert_eq!(reason.kind(), ErrorKind::Lost);
    session
}

fn is_lost<T: std::fmt::Debug>(result: &Result<T, Error>) -> bool {
    matches!(result, Err(error) if error.kind() == ErrorKind::Lost)
}

#[tokio::test]
async fn an_undecodable_message_keeps_the_session() {
    let tv = FakeTv::start().await;
    let identity = test_identity();
    let (mut wire, session) = voice_session(&tv, &identity).await;
    let mut state = session.state();
    // A frame of three bytes that are not a message, then a volume report.
    wire.send_raw(&[0x03, 0xff, 0xff, 0xff])
        .await
        .expect("send");
    wire.send(volume(42, 100)).await.expect("send");
    tokio::time::timeout(TIMEOUT, state.changed())
        .await
        .expect("in time")
        .expect("open");
    assert_eq!(
        state.borrow().volume.as_ref().and_then(|v| v.level),
        Some(42)
    );
}

#[tokio::test]
async fn an_error_alert_before_ready_rejects_the_identity_and_carries_the_alert() {
    let tv = FakeTv::start_rejecting().await;
    let identity = test_identity();
    let (refused, result) = tokio::join!(
        tv.accept_any(),
        Session::connect(
            "127.0.0.1",
            tv.port(),
            &identity,
            Options {
                timeout: TIMEOUT,
                ..Options::default()
            }
        )
    );
    assert!(refused.is_err(), "the TV refused the identity");
    let error = result.expect_err("rejected");
    assert_eq!(error.kind(), ErrorKind::IdentityRejected, "{error:?}");
    assert!(matches!(error, Error::Unauthorized(_)), "{error:?}");
}

#[tokio::test]
async fn a_clean_close_before_ready_is_a_connection_failure() {
    let tv = FakeTv::start().await;
    let identity = test_identity();
    let serve = async { RemoteWire::new(tv.accept().await).close().await };
    let ((), result) = tokio::join!(
        serve,
        Session::connect(
            "127.0.0.1",
            tv.port(),
            &identity,
            Options {
                timeout: TIMEOUT,
                ..Options::default()
            }
        )
    );
    let error = result.expect_err("no session");
    assert_eq!(error.kind(), ErrorKind::Unreachable, "{error:?}");
}

#[tokio::test]
async fn a_tv_that_stops_reading_ends_the_session_after_the_write_limit() {
    let tv = FakeTv::start_with_small_buffers().await;
    let identity = test_identity();
    let (mut wire, session) = voice_session(&tv, &identity).await;
    // Open a voice session, then stop reading. In the legacy mode, whose messages of 20 KB fill
    // the socket buffers within moments; 200-byte messages take longer than the pause below.
    let start = session.start_voice_with(VoiceStart {
        config: VoiceConfig::Legacy,
        ..VoiceStart::default()
    });
    let serve = async {
        wire.next().await.expect("search key").expect("valid");
        wire.send(voice_request(7)).await.expect("send");
        wire.next().await.expect("voice begin").expect("valid");
    };
    let (id, ()) = tokio::join!(start, serve);
    let id = id.expect("voice starts");
    // Audio far beyond what the socket buffers take: the writes stall. The clock is paused only
    // once they are stuck: a paused clock jumps to the next timer while the kernel still moves
    // bytes in real time, so a write that started late could let the idle limit (16 s from the
    // TV's last message) end the session before the write limit (10 s from the stuck write).
    let send = session.send_voice(id, bytes::Bytes::from(vec![0x55; 16 * 1024 * 1024]));
    let pause_when_stuck = async {
        tokio::time::sleep(Duration::from_millis(500)).await;
        tokio::time::pause();
    };
    let (sent, ()) = tokio::join!(send, pause_when_stuck);
    assert!(is_lost(&sent), "{sent:?}");
    let reason = session.closed().await;
    assert!(
        matches!(&reason, Error::Lost(cause) if matches!(**cause, Error::WriteStalled(_))),
        "{reason:?}"
    );
    drop(wire);
}

/// Ported from androidtvremote2 0.3.3, tests/test_androidtv_remote.py::test_voice_round_trip_through_the_facade
#[tokio::test]
async fn voice_round_trip_through_the_facade() {
    let tv = FakeTv::start().await;
    let identity = test_identity();
    let (mut wire, session) = voice_session(&tv, &identity).await;
    for session_id in [1, 2] {
        let start = session.start_voice(Duration::from_secs(1));
        let serve = async {
            let search = wire.next().await.expect("search key").expect("valid");
            assert!(
                search.remote_key_inject().is_some(),
                "the search key opens a voice session"
            );
            wire.send(voice_request(session_id)).await.expect("send");
            let answer = wire.next().await.expect("voice begin").expect("valid");
            assert_eq!(
                answer.remote_voice_begin().and_then(|b| b.session_id),
                Some(session_id)
            );
        };
        let (id, ()) = tokio::join!(start, serve);
        assert_eq!(id.expect("starts"), session_id);
        if session_id == 1 {
            session
                .send_voice(1, bytes::Bytes::from(vec![b'a'; 400]))
                .await
                .expect("audio");
            for _ in 0..2 {
                let payload = wire.next().await.expect("payload").expect("valid");
                assert_eq!(payload.remote_voice_payload(), Some(vec![b'a'; 200]));
            }
            session.end_voice(1).await.expect("ends");
            let end = wire.next().await.expect("voice end").expect("valid");
            assert_eq!(end.remote_voice_end().and_then(|e| e.session_id), Some(1));
        }
    }
}

/// Ported from androidtvremote2 0.3.3, tests/test_remote.py::test_start_voice_requires_a_connection
#[tokio::test]
async fn start_voice_requires_a_connection() {
    let session = ended_session().await;
    assert!(is_lost(&session.start_voice(Duration::from_secs(1)).await));
}

/// Ported from androidtvremote2 0.3.3, tests/test_remote.py::test_send_voice_chunk_requires_a_connection
#[tokio::test]
async fn send_voice_chunk_requires_a_connection() {
    let session = ended_session().await;
    assert!(is_lost(
        &session
            .send_voice(77, bytes::Bytes::from(vec![b'a'; 8192]))
            .await
    ));
}

/// Ported from androidtvremote2 0.3.3, tests/test_voice_stream.py::test_send_chunk_raises_when_the_connection_is_gone
#[tokio::test]
async fn send_chunk_raises_when_the_connection_is_gone() {
    let tv = FakeTv::start().await;
    let identity = test_identity();
    let (mut wire, session) = voice_session(&tv, &identity).await;
    let start = session.start_voice(Duration::from_secs(1));
    let serve = async {
        wire.next().await.expect("search key").expect("valid");
        wire.send(voice_request(3)).await.expect("send");
        wire.next().await.expect("voice begin").expect("valid");
    };
    let (id, ()) = tokio::join!(start, serve);
    let id = id.expect("starts");
    drop(wire);
    tokio::time::timeout(TIMEOUT, session.closed())
        .await
        .expect("ends");
    assert!(is_lost(
        &session
            .send_voice(id, bytes::Bytes::from(vec![b'a'; 8192]))
            .await
    ));
}

/// Ported from androidtvremote2 0.3.3, tests/test_androidtv_remote.py::test_commands_after_disconnect_raise
#[tokio::test]
async fn commands_after_disconnect_raise() {
    let session = ended_session().await;
    let key = "HOME".parse::<KeyCode>().expect("key");
    assert!(is_lost(&session.key(key, Direction::Short).await));
    assert!(is_lost(
        &session.launch_app("https://www.youtube.com").await
    ));
    assert!(is_lost(&session.end_voice(1).await));
}

/// Ported from androidtvremote2 0.3.3, tests/test_androidtv_remote.py::test_start_voice_after_disconnect_raises
#[tokio::test]
async fn start_voice_after_disconnect_raises() {
    let session = ended_session().await;
    let result = session.start_voice(Duration::from_secs(1)).await;
    assert!(is_lost(&result), "{result:?}");
}

/// Ported from androidtvremote2 0.3.3, tests/test_androidtv_remote.py::test_cancelling_async_connect_closes_protocol_and_idle_task
#[tokio::test]
async fn cancelling_async_connect_closes_protocol_and_idle_task() {
    let tv = FakeTv::start().await;
    let identity = test_identity();
    let serve = async {
        let mut wire = RemoteWire::new(tv.accept().await);
        wire.send(configure(TV_FEATURES)).await.expect("send");
        // The client gives up before "remote start": its side of the connection closes.
        tokio::time::timeout(TIMEOUT, async { while wire.next().await.is_some() {} })
            .await
            .expect("the connection is closed when connect is dropped");
    };
    let connect = async {
        let connect = Session::connect(
            "127.0.0.1",
            tv.port(),
            &identity,
            Options {
                timeout: TIMEOUT,
                ..Options::default()
            },
        );
        // Dropped while waiting for the TV to become ready.
        let _ = tokio::time::timeout(Duration::from_millis(300), connect).await;
    };
    tokio::join!(serve, connect);
}

// --- The request handle (M3a task 1.1, design D10 of the change device-connection) ---

/// A session to a TV that granted every feature, without voice.
async fn plain_session(tv: &FakeTv, identity: &Identity) -> (RemoteWire, Session) {
    let ((wire, _), session) = tokio::join!(serve_session_start(tv, TV_FEATURES), async {
        Session::connect(
            "127.0.0.1",
            tv.port(),
            identity,
            Options {
                timeout: TIMEOUT,
                ..Options::default()
            },
        )
        .await
        .expect("connects")
    });
    (wire, session)
}

#[tokio::test]
async fn a_key_sent_through_a_clone_arrives_while_the_owner_waits_for_the_end() {
    let tv = FakeTv::start().await;
    let identity = test_identity();
    let (mut wire, session) = plain_session(&tv, &identity).await;
    let requests = session.requests().clone();

    // `closed()` waits on the session; the clone sends meanwhile.
    let send = async {
        requests
            .key("HOME".parse::<KeyCode>().expect("key"), Direction::Short)
            .await
            .expect("sent");
        requests.launch_app("com.example.app").await.expect("sent");
        let key = wire
            .next()
            .await
            .expect("message")
            .expect("valid")
            .remote_key_inject()
            .expect("key press");
        assert_eq!(
            (key.key_code, key.direction),
            (Some(3), Some(Direction::Short as i32))
        );
        let launch = wire
            .next()
            .await
            .expect("message")
            .expect("valid")
            .remote_app_link_launch_request()
            .expect("app link");
        assert_eq!(
            launch.app_link.as_deref(),
            Some("market://launch?id=com.example.app")
        );
        // Then the TV closes the connection, which ends the wait.
        drop(wire);
    };
    let (reason, ()) =
        tokio::time::timeout(TIMEOUT, async { tokio::join!(session.closed(), send) })
            .await
            .expect("the session ends after the TV closed it");
    assert_eq!(reason.kind(), ErrorKind::Lost, "{reason:?}");
}

#[tokio::test]
async fn close_lets_the_tv_read_the_last_key_and_ends_the_connection_cleanly() {
    let tv = FakeTv::start().await;
    let identity = test_identity();
    let (mut wire, session) = plain_session(&tv, &identity).await;
    session
        .key("HOME".parse::<KeyCode>().expect("key"), Direction::Short)
        .await
        .expect("sent");
    let tv_side = async {
        // Something the client has not read when it closes.
        wire.send(volume(3, 10)).await.expect("send");
        let key = wire
            .next()
            .await
            .expect("message")
            .expect("valid")
            .remote_key_inject()
            .expect("key press");
        assert_eq!(key.key_code, Some(3));
        // The TLS close message: the end of the stream, not an error.
        assert!(wire.next().await.is_none(), "a clean end");
        drop(wire);
    };
    tokio::time::timeout(TIMEOUT, async { tokio::join!(session.close(), tv_side) })
        .await
        .expect("the session closes");
}

#[tokio::test]
async fn a_request_through_a_clone_after_the_tv_closed_the_connection_is_lost() {
    let tv = FakeTv::start().await;
    let identity = test_identity();
    let (wire, session) = plain_session(&tv, &identity).await;
    let requests = session.requests();
    drop(wire);
    let reason = tokio::time::timeout(TIMEOUT, session.closed())
        .await
        .expect("ends");
    assert_eq!(reason.kind(), ErrorKind::Lost, "{reason:?}");

    let key = "HOME".parse::<KeyCode>().expect("key");
    assert!(is_lost(&requests.key(key, Direction::Short).await));
    assert!(is_lost(
        &requests.clone().launch_app("com.example.app").await
    ));
}

#[tokio::test]
async fn a_handle_does_not_keep_a_dropped_session_open() {
    let tv = FakeTv::start().await;
    let identity = test_identity();
    let (mut wire, session) = plain_session(&tv, &identity).await;
    let requests = session.requests();
    drop(session);

    let key = "HOME".parse::<KeyCode>().expect("key");
    assert!(is_lost(&requests.key(key, Direction::Short).await));
    // The TV sees the connection end although a handle is left.
    tokio::time::timeout(TIMEOUT, async { while wire.next().await.is_some() {} })
        .await
        .expect("the connection is closed");
}

#[tokio::test]
async fn a_wait_for_the_end_dropped_in_a_select_loses_nothing() {
    let tv = FakeTv::start().await;
    let identity = test_identity();
    let (wire, session) = plain_session(&tv, &identity).await;

    // The wait loses to the timer and is dropped after it was polled.
    tokio::select! {
        reason = session.closed() => panic!("the session ended early: {reason:?}"),
        () = tokio::time::sleep(Duration::from_millis(50)) => {}
    }
    drop(wire);
    let reason = tokio::time::timeout(TIMEOUT, session.closed())
        .await
        .expect("the next wait gets the end");
    assert_eq!(reason.kind(), ErrorKind::Lost, "{reason:?}");
}

#[tokio::test]
async fn every_wait_for_the_end_gets_the_reason() {
    let tv = FakeTv::start().await;
    let identity = test_identity();
    let (wire, session) = plain_session(&tv, &identity).await;
    drop(wire);

    let first = tokio::time::timeout(TIMEOUT, session.closed())
        .await
        .expect("ends");
    let second = tokio::time::timeout(TIMEOUT, session.closed())
        .await
        .expect("the reason is kept");
    assert_eq!(first.kind(), ErrorKind::Lost, "{first:?}");
    assert_eq!(second.kind(), first.kind());
    assert_eq!(second.to_string(), first.to_string());
}

// --- Nothing secret and no audio in the log (M2 task 5.3, design D11) ---

/// Collects what the log subscriber writes.
#[derive(Clone, Default)]
struct Captured(Arc<std::sync::Mutex<Vec<u8>>>);

impl std::io::Write for Captured {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        self.0.lock().expect("log buffer").extend_from_slice(data);
        Ok(data.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// Ported from androidtvremote2 0.3.3, tests/test_base.py::test_send_message_can_suppress_debug_logging
///
/// The parent keeps voice payloads out of its debug log on request; here nothing secret and no
/// audio reaches the log at any level, while the messages are logged by their kind.
#[tokio::test(flavor = "current_thread")]
async fn the_log_holds_no_code_no_secret_no_key_and_no_audio() {
    let captured = Captured::default();
    let writer = captured.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_max_level(tracing::Level::TRACE)
        .with_ansi(false)
        .with_writer(move || writer.clone())
        .finish();
    // Process-wide: a subscriber for this thread only can miss events whose call sites other
    // tests of this binary registered first. Only this test installs one; the log of the other
    // tests running meanwhile is checked as well.
    tracing::subscriber::set_global_default(subscriber).expect("the only log subscriber");

    // Pairing: the code and the secret.
    let tv = FakeTv::start().await;
    let generated = Identity::generate("Test Remote").expect("identity");
    let identity = generated.identity;
    let key_pem = generated.key_pem.clone();
    let (code, secret) = code_for(identity.public_key(), &tv_key(&tv), [0x5A, 0xC3]);
    let (_, paired) = tokio::join!(serve_pairing(&tv), async {
        let mut pairing = Pairing::start("127.0.0.1", tv.port(), &identity, "Test Remote", TIMEOUT)
            .await
            .expect("starts");
        pairing.finish(&code).await
    });
    paired.expect("pairs");

    // Audio: a pattern that cannot come from anywhere else.
    let pattern = b"AUDIO-PATTERN-7Q";
    let audio: Vec<u8> = pattern.iter().copied().cycle().take(20_000).collect();
    let tv = FakeTv::start().await;
    let (mut wire, session) = voice_session(&tv, &identity).await;
    let start = session.start_voice(Duration::from_secs(1));
    let serve = async {
        wire.next().await.expect("search key").expect("valid");
        wire.send(voice_request(9)).await.expect("send");
        wire.next().await.expect("voice begin").expect("valid");
    };
    let (id, ()) = tokio::join!(start, serve);
    let id = id.expect("voice starts");
    session
        .send_voice(id, bytes::Bytes::from(audio))
        .await
        .expect("audio");
    wire.next().await.expect("payload").expect("valid");
    drop(session);

    let log = String::from_utf8(captured.0.lock().expect("log buffer").clone()).expect("text");
    let secret_hex: String = secret.iter().map(|b| format!("{b:02x}")).collect();
    let secret_debug = format!("{:?}", &secret[..4])
        .trim_end_matches(']')
        .to_owned();
    let pattern_debug = format!("{:?}", &pattern[..4])
        .trim_end_matches(']')
        .to_owned();
    let key_line = key_pem
        .lines()
        .find(|line| line.len() > 40 && !line.starts_with("-----"))
        .expect("a line of the key");
    for (what, needle) in [
        ("the code", code.as_str()),
        ("the code in lower case", code.to_lowercase().as_str()),
        ("the secret in hex", secret_hex.as_str()),
        ("the secret as bytes", secret_debug.as_str()),
        ("the private key", key_line),
        ("the audio", "AUDIO-PATTERN"),
        ("the audio as bytes", pattern_debug.as_str()),
    ] {
        assert!(!log.contains(needle), "{what} is in the log");
    }
    // The messages themselves are logged, by kind.
    assert!(
        log.contains("secret"),
        "the pairing messages are logged by kind:\n{log}"
    );
    assert!(
        log.contains("voice"),
        "the voice messages are logged by kind:\n{log}"
    );
}

/// Plays the TV's side of a voice start: takes the search key, asks for session `id` and returns
/// the client's "voice begin".
async fn serve_voice_start(wire: &mut RemoteWire, id: i32) -> RemoteVoiceBegin {
    let search = wire.next().await.expect("search key").expect("valid");
    assert_eq!(
        search.remote_key_inject().and_then(|k| k.key_code),
        Some(KeyCode::from(androidtv_remote::proto::remote::RemoteKeyCode::KeycodeSearch).value())
    );
    wire.send(tv_msg(ToClient::RemoteVoiceBegin(
        RemoteVoiceSessionRequest {
            session_id: Some(id),
            package_name: vec!["com.google.android.katniss".to_owned()],
        },
    )))
    .await
    .expect("send");
    let answer = wire.next().await.expect("voice begin").expect("valid");
    answer.remote_voice_begin().expect("voice begin")
}

/// Reads "voice payload" messages up to "voice end" for `id`; returns their bodies.
async fn payloads_until_the_end(wire: &mut RemoteWire, id: i32) -> Vec<Vec<u8>> {
    let mut bodies = Vec::new();
    loop {
        let msg = wire.next().await.expect("message").expect("valid");
        if let Some(body) = msg.remote_voice_payload() {
            bodies.push(body);
        } else {
            assert_eq!(
                msg.remote_voice_end().and_then(|e| e.session_id),
                Some(id),
                "voice end follows the audio"
            );
            return bodies;
        }
    }
}

/// The voice transport as `atv-probe voice` uses it by default: the search key, "voice begin"
/// with 16 kHz, mono and 16-bit, the raw audio in chunks of 200 bytes, and "voice end", in that
/// order.
#[tokio::test]
async fn a_voice_search_reaches_the_tv_in_order_and_in_pieces() {
    let tv = FakeTv::start().await;
    let identity = test_identity();
    let (mut wire, session) = voice_session(&tv, &identity).await;
    let start = session.start_voice(Duration::from_secs(1));
    let (id, begin) = tokio::join!(start, serve_voice_start(&mut wire, 5));
    let id = id.expect("starts");
    assert_eq!(
        (
            begin.session_id,
            begin.sample_rate,
            begin.channel_config,
            begin.audio_format
        ),
        (Some(5), Some(16_000), Some(16), Some(2))
    );
    let audio: Vec<u8> = (0..50_001u32).map(|i| (i % 251) as u8).collect();
    session
        .send_voice(id, bytes::Bytes::from(audio.clone()))
        .await
        .expect("audio");
    session.end_voice(id).await.expect("ends");
    let bodies = payloads_until_the_end(&mut wire, 5).await;
    assert_eq!(bodies.len(), 250);
    assert!(bodies.iter().all(|b| b.len() == 200));
    // The last byte would be half a sample: it is not sent.
    assert_eq!(bodies.concat(), audio[..50_000]);
}

/// The voice requests of a [`Requests`](androidtv_remote::session::Requests) clone take their
/// place in the session's queue (design D4 of the change voice-assistant): a key, the voice
/// session started, fed and ended, and a key again reach the TV in that order; after the session
/// ended, every request of the clone fails as lost.
#[tokio::test]
async fn a_voice_session_through_a_clone_keeps_its_place_between_two_keys() {
    let tv = FakeTv::start().await;
    let identity = test_identity();
    let (mut wire, session) = voice_session(&tv, &identity).await;
    let requests = session.requests().clone();
    let home = "HOME".parse::<KeyCode>().expect("key");
    let back = "BACK".parse::<KeyCode>().expect("key");

    let client = async {
        requests.key(home, Direction::Short).await.expect("sent");
        let id = requests
            .start_voice_with(VoiceStart::default())
            .await
            .expect("starts");
        requests
            .send_voice(id, bytes::Bytes::from(vec![7u8; 400]))
            .await
            .expect("audio");
        requests.end_voice(id).await.expect("ends");
        requests.key(back, Direction::Short).await.expect("sent");
        id
    };
    let tv_side = async {
        let first = wire.next().await.expect("message").expect("valid");
        assert_eq!(first.remote_key_inject().and_then(|k| k.key_code), Some(3));
        let begin = serve_voice_start(&mut wire, 4).await;
        assert_eq!(begin.sample_rate, Some(16_000));
        let bodies = payloads_until_the_end(&mut wire, 4).await;
        assert_eq!(bodies, [vec![7u8; 200], vec![7u8; 200]]);
        let last = wire.next().await.expect("message").expect("valid");
        assert_eq!(last.remote_key_inject().and_then(|k| k.key_code), Some(4));
        wire
    };
    let (id, wire) = tokio::time::timeout(TIMEOUT, async { tokio::join!(client, tv_side) })
        .await
        .expect("in time");
    assert_eq!(id, 4);

    drop(wire);
    let reason = tokio::time::timeout(TIMEOUT, session.closed())
        .await
        .expect("ends");
    assert_eq!(reason.kind(), ErrorKind::Lost, "{reason:?}");
    assert!(is_lost(
        &requests.start_voice_with(VoiceStart::default()).await
    ));
    assert!(is_lost(
        &requests
            .send_voice(id, bytes::Bytes::from_static(&[0, 0]))
            .await
    ));
    assert!(is_lost(&requests.end_voice(id).await));
}

/// The same in the legacy mode: no audio configuration, and the payloads in the sizes of the
/// former spec scenario "50000 bytes", wrapped with the session identifier.
#[tokio::test]
async fn a_legacy_voice_search_is_sent_as_androidtvremote2_sends_it() {
    let tv = FakeTv::start().await;
    let identity = test_identity();
    let (mut wire, session) = voice_session(&tv, &identity).await;
    let start = session.start_voice_with(VoiceStart {
        config: VoiceConfig::Legacy,
        ..VoiceStart::default()
    });
    let (id, begin) = tokio::join!(start, serve_voice_start(&mut wire, 5));
    let id = id.expect("starts");
    assert_eq!(
        begin,
        RemoteVoiceBegin {
            session_id: Some(5),
            ..Default::default()
        }
    );
    session
        .send_voice(id, bytes::Bytes::from(vec![0x11; 50_000]))
        .await
        .expect("audio");
    session.end_voice(id).await.expect("ends");
    let sizes: Vec<usize> = payloads_until_the_end(&mut wire, 5)
        .await
        .iter()
        .map(|body| {
            let payload = LegacyVoicePayload::decode(body.as_slice()).expect("a wrapper");
            assert_eq!(payload.session_id, 5);
            payload.samples.len()
        })
        .collect();
    assert_eq!(sizes, vec![20_480, 20_480, 9_040]);
}
