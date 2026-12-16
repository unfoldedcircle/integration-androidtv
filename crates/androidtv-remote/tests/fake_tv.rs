//! End-to-end tests of pairing and of a session against a TV simulated in the test.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use std::sync::Arc;
use std::time::Duration;

use androidtv_remote::device_cert::RsaPublicKey;
use androidtv_remote::framing::{FrameDecoder, encode};
use androidtv_remote::keycode::{Direction, KeyCode};
use androidtv_remote::pairing::Pairing;
use androidtv_remote::proto::polo::outer_message::Status;
use androidtv_remote::proto::polo::{
    ConfigurationAck, Options as PoloOptions, OuterMessage, PairingRequestAck, SecretAck,
};
use androidtv_remote::proto::remote::{
    RemoteAppInfo, RemoteConfigure, RemoteDeviceInfo, RemoteImeKeyInject, RemoteMessage,
    RemotePingRequest, RemoteSetActive, RemoteSetVolumeLevel, RemoteStart,
};
use androidtv_remote::session::{Features, Options, Session, Volume};
use androidtv_remote::{DeviceCertificate, Error, ErrorKind, Identity};
use rcgen::{CertificateParams, DistinguishedName, DnType, KeyPair, PKCS_RSA_SHA256, RsaKeySize};
use rustls::crypto::{
    CryptoProvider, WebPkiSupportedAlgorithms, verify_tls12_signature, verify_tls13_signature,
};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer, UnixTime};
use rustls::server::danger::{ClientCertVerified, ClientCertVerifier};
use rustls::{DigitallySignedStruct, DistinguishedName as TlsName, ServerConfig, SignatureScheme};
use sha2::{Digest, Sha256};
use tokio::net::{TcpListener, TcpStream};
use tokio_rustls::TlsAcceptor;
use tokio_rustls::server::TlsStream;

/// An identity in the form the Python driver stores it: the key is PKCS#1. It was generated for
/// this test with OpenSSL and is used nowhere else.
const LEGACY_CERT: &str = include_str!("data/python_driver_cert.pem");
const LEGACY_KEY: &str = include_str!("data/python_driver_key.pem");

const TIMEOUT: Duration = Duration::from_secs(5);

/// The TV's side of a connection: whole messages over the length-prefixed framing, with the
/// crate's own decoder and encoder.
struct Wire<M> {
    stream: TlsStream<TcpStream>,
    decoder: FrameDecoder,
    frames: std::collections::VecDeque<bytes::Bytes>,
    _message: std::marker::PhantomData<M>,
}

impl<M: prost::Message + Default> Wire<M> {
    fn new(stream: TlsStream<TcpStream>) -> Self {
        Self {
            stream,
            decoder: FrameDecoder::new(),
            frames: std::collections::VecDeque::new(),
            _message: std::marker::PhantomData,
        }
    }

    async fn send(&mut self, msg: M) -> Result<(), std::io::Error> {
        use tokio::io::AsyncWriteExt;
        self.stream.write_all(&encode(&msg)).await
    }

    /// The next message, `None` when the client closed the connection, an error when the bytes
    /// are not a message.
    async fn next(&mut self) -> Option<Result<M, Error>> {
        use tokio::io::AsyncReadExt;
        let mut buf = vec![0u8; 8192];
        while self.frames.is_empty() {
            match self.stream.read(&mut buf).await {
                Ok(0) | Err(_) => return None,
                Ok(n) => match self.decoder.decode(&buf[..n]) {
                    Ok(frames) => self.frames.extend(frames),
                    Err(error) => return Some(Err(error)),
                },
            }
        }
        let frame = self.frames.pop_front()?;
        Some(M::decode(frame).map_err(|e| Error::Protocol(e.to_string())))
    }
}

/// Accepts every client certificate, as a TV does on its pairing port.
#[derive(Debug)]
struct AnyClient(WebPkiSupportedAlgorithms);

impl ClientCertVerifier for AnyClient {
    fn root_hint_subjects(&self) -> &[TlsName] {
        &[]
    }
    fn verify_client_cert(
        &self,
        _end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _now: UnixTime,
    ) -> Result<ClientCertVerified, rustls::Error> {
        Ok(ClientCertVerified::assertion())
    }
    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        verify_tls12_signature(message, cert, dss, &self.0)
    }
    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        verify_tls13_signature(message, cert, dss, &self.0)
    }
    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.0.supported_schemes()
    }
}

/// A simulated TV: a TLS listener with a certificate as a SHIELD presents it.
struct FakeTv {
    listener: TcpListener,
    acceptor: TlsAcceptor,
    certificate: CertificateDer<'static>,
}

impl FakeTv {
    async fn start() -> Self {
        let key = KeyPair::generate_rsa_for(&PKCS_RSA_SHA256, RsaKeySize::_2048).expect("key");
        let mut params = CertificateParams::default();
        let mut name = DistinguishedName::new();
        name.push(
            DnType::CommonName,
            "atvremote/darcy/darcy/Fake TV/AA:BB:CC:DD:EE:FF",
        );
        params.distinguished_name = name;
        let certificate = params.self_signed(&key).expect("certificate").der().clone();

        let provider: Arc<CryptoProvider> = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
        let verifier = AnyClient(provider.signature_verification_algorithms);
        let config = ServerConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .expect("versions")
            .with_client_cert_verifier(Arc::new(verifier))
            .with_single_cert(
                vec![certificate.clone()],
                PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(key.serialize_der())),
            )
            .expect("server config");

        Self {
            listener: TcpListener::bind("127.0.0.1:0").await.expect("bind"),
            acceptor: TlsAcceptor::from(Arc::new(config)),
            certificate,
        }
    }

    fn port(&self) -> u16 {
        self.listener.local_addr().expect("address").port()
    }

    async fn accept(&self) -> TlsStream<TcpStream> {
        let (tcp, _) = self.listener.accept().await.expect("accept");
        self.acceptor.accept(tcp).await.expect("TLS handshake")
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
    let request = request.pairing_request.expect("pairing request");
    assert_eq!(request.service_name, "atvremote");
    assert_eq!(request.client_name.as_deref(), Some("Test Remote"));
    framed
        .send(ok(OuterMessage {
            pairing_request_ack: Some(PairingRequestAck::default()),
            ..Default::default()
        }))
        .await
        .expect("send");

    let options = framed
        .next()
        .await
        .expect("message")
        .expect("valid")
        .options
        .expect("options");
    assert_eq!(options.input_encodings.len(), 1);
    assert_eq!(options.input_encodings[0].symbol_length, 6);
    framed
        .send(ok(OuterMessage {
            options: Some(PoloOptions::default()),
            ..Default::default()
        }))
        .await
        .expect("send");

    let configuration = framed
        .next()
        .await
        .expect("message")
        .expect("valid")
        .configuration
        .expect("configuration");
    assert_eq!(configuration.encoding.symbol_length, 6);
    framed
        .send(ok(OuterMessage {
            configuration_ack: Some(ConfigurationAck::default()),
            ..Default::default()
        }))
        .await
        .expect("send");

    let secret = framed
        .next()
        .await
        .expect("message")
        .expect("valid")
        .secret
        .expect("secret")
        .secret;
    framed
        .send(ok(OuterMessage {
            secret_ack: Some(SecretAck { secret: Vec::new() }),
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

fn configure(features: i32) -> RemoteMessage {
    RemoteMessage {
        remote_configure: Some(RemoteConfigure {
            code1: features,
            device_info: Some(RemoteDeviceInfo {
                model: "Fake TV".to_owned(),
                vendor: "Acme".to_owned(),
                app_version: "9.9".to_owned(),
                ..Default::default()
            }),
        }),
        ..Default::default()
    }
}

/// Runs the start of a session as a TV does and returns the connection, ready for commands.
async fn serve_session_start(tv: &FakeTv, features: i32) -> (Wire<RemoteMessage>, i32) {
    let mut framed = Wire::<RemoteMessage>::new(tv.accept().await);

    framed.send(configure(features)).await.expect("send");
    let answer = framed
        .next()
        .await
        .expect("message")
        .expect("valid")
        .remote_configure
        .expect("configure");
    assert_eq!(
        answer.device_info.expect("client info").package_name,
        "atvremote"
    );

    framed
        .send(RemoteMessage {
            remote_set_active: Some(RemoteSetActive { active: features }),
            ..Default::default()
        })
        .await
        .expect("send");
    let active = framed
        .next()
        .await
        .expect("message")
        .expect("valid")
        .remote_set_active
        .expect("set active")
        .active;
    assert_eq!(
        active, answer.code1,
        "the client activates the features it configured"
    );

    framed
        .send(RemoteMessage {
            remote_start: Some(RemoteStart { started: true }),
            ..Default::default()
        })
        .await
        .expect("send");
    (framed, active)
}

fn test_identity() -> Identity {
    Identity::generate("test-remote")
        .expect("identity")
        .identity
}

/// Every feature a current TV reports, including one the client does not know (bit 4).
const TV_FEATURES: i32 = 0b10_0111_1111;

#[tokio::test]
async fn pairing_sends_the_secret_for_the_code_the_tv_shows() {
    let tv = FakeTv::start().await;
    let identity = test_identity();
    let tv_key = DeviceCertificate::parse(&tv.certificate)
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
    let tv_key = DeviceCertificate::parse(&tv.certificate)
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
                pairing_request_ack: Some(PairingRequestAck::default()),
                ..Default::default()
            },
            OuterMessage {
                options: Some(PoloOptions::default()),
                ..Default::default()
            },
            OuterMessage {
                configuration_ack: Some(ConfigurationAck::default()),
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
        .remote_key_inject
        .expect("key press");
    assert_eq!((key.key_code, key.direction), (3, Direction::Short as i32));

    session.launch_app("com.example.app").await.expect("sent");
    let launch = tv_side
        .next()
        .await
        .expect("message")
        .expect("valid")
        .remote_app_link_launch_request
        .expect("app link");
    assert_eq!(launch.app_link, "market://launch?id=com.example.app");

    let mut state = session.state();
    tv_side
        .send(RemoteMessage {
            remote_ime_key_inject: Some(RemoteImeKeyInject {
                app_info: Some(RemoteAppInfo {
                    app_package: "com.example.app".to_owned(),
                    ..Default::default()
                }),
                ..Default::default()
            }),
            ..Default::default()
        })
        .await
        .expect("send");
    state.changed().await.expect("session is alive");
    assert_eq!(state.borrow_and_update().current_app, "com.example.app");

    tv_side
        .send(RemoteMessage {
            remote_set_volume_level: Some(RemoteSetVolumeLevel {
                volume_max: 100,
                volume_level: 30,
                volume_muted: true,
                ..Default::default()
            }),
            ..Default::default()
        })
        .await
        .expect("send");
    state.changed().await.expect("session is alive");
    assert_eq!(
        state.borrow_and_update().volume,
        Some(Volume {
            level: 30,
            max: 100,
            muted: true
        })
    );

    tv_side
        .send(RemoteMessage {
            remote_start: Some(RemoteStart { started: false }),
            ..Default::default()
        })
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
        .send(RemoteMessage {
            remote_ping_request: Some(RemotePingRequest { val1: 42, val2: 0 }),
            ..Default::default()
        })
        .await
        .expect("send");
    let pong = tv_side
        .next()
        .await
        .expect("message")
        .expect("valid")
        .remote_ping_response
        .expect("ping response");
    assert_eq!(pong.val1, 42);
}

#[tokio::test]
async fn the_session_ends_when_the_tv_closes_and_commands_then_fail() {
    let tv = FakeTv::start().await;
    let identity = test_identity();
    let ((tv_side, _), mut session) = tokio::join!(serve_session_start(&tv, TV_FEATURES), async {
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
    let ((_tv_side, _), mut session) = tokio::join!(serve_session_start(&tv, TV_FEATURES), async {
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
        let mut framed = Wire::<RemoteMessage>::new(tv.accept().await);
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
