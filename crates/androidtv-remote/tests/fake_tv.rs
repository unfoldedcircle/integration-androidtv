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
    RemotePingRequest, RemoteSetActive, RemoteSetVolumeLevel, RemoteStart, RemoteVoiceBegin,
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

    /// Writes bytes as they are: a frame that is not a valid message, for example.
    async fn send_raw(&mut self, bytes: &[u8]) -> Result<(), std::io::Error> {
        use tokio::io::AsyncWriteExt;
        self.stream.write_all(bytes).await
    }

    /// Ends the connection cleanly, with `close_notify`.
    async fn close(mut self) {
        use tokio::io::AsyncWriteExt;
        let _ = self.stream.shutdown().await;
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
struct AnyClient {
    algorithms: WebPkiSupportedAlgorithms,
    /// Refuse every client certificate, as a TV that does not know the identity.
    reject: bool,
}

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
        if self.reject {
            return Err(rustls::Error::InvalidCertificate(
                rustls::CertificateError::UnknownIssuer,
            ));
        }
        Ok(ClientCertVerified::assertion())
    }
    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        verify_tls12_signature(message, cert, dss, &self.algorithms)
    }
    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        verify_tls13_signature(message, cert, dss, &self.algorithms)
    }
    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.algorithms.supported_schemes()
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
        Self::start_with(false).await
    }

    /// A TV whose connections take only a few kilobytes before the client's writes stall.
    async fn start_with_small_buffers() -> Self {
        let mut tv = Self::start_with(false).await;
        let socket = tokio::net::TcpSocket::new_v4().expect("socket");
        socket.set_recv_buffer_size(4096).expect("buffer size");
        socket
            .bind("127.0.0.1:0".parse().expect("address"))
            .expect("bind");
        tv.listener = socket.listen(1).expect("listen");
        tv
    }

    /// A TV that refuses every client certificate with a TLS alert.
    async fn start_rejecting() -> Self {
        Self::start_with(true).await
    }

    async fn start_with(reject: bool) -> Self {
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
        let verifier = AnyClient {
            algorithms: provider.signature_verification_algorithms,
            reject,
        };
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

    /// Accepts one connection and runs the handshake; its result, for a TV that may refuse it.
    async fn accept_any(&self) -> Result<TlsStream<TcpStream>, std::io::Error> {
        let (tcp, _) = self.listener.accept().await.expect("accept");
        self.acceptor.accept(tcp).await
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

// --- Pairing over the Tokio layer (M2 task 5.1) ---

/// Runs the pairing exchange up to the code the TV shows and returns the connection.
async fn serve_pairing_until_code(tv: &FakeTv) -> Wire<OuterMessage> {
    let mut wire = Wire::<OuterMessage>::new(tv.accept().await);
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
        wire.next().await.expect("message").expect("valid");
        wire.send(ok(answer)).await.expect("send");
    }
    wire
}

fn tv_key(tv: &FakeTv) -> RsaPublicKey {
    DeviceCertificate::parse(&tv.certificate)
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
async fn voice_session(tv: &FakeTv, identity: &Identity) -> (Wire<RemoteMessage>, Session) {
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
    let (wire, mut session) = voice_session(&tv, &identity).await;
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
    wire.send(RemoteMessage {
        remote_set_volume_level: Some(RemoteSetVolumeLevel {
            volume_max: 100,
            volume_level: 42,
            ..Default::default()
        }),
        ..Default::default()
    })
    .await
    .expect("send");
    tokio::time::timeout(TIMEOUT, state.changed())
        .await
        .expect("in time")
        .expect("open");
    assert_eq!(state.borrow().volume.map(|v| v.level), Some(42));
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
    let serve = async { Wire::<RemoteMessage>::new(tv.accept().await).close().await };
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
    let (mut wire, mut session) = voice_session(&tv, &identity).await;
    // Open a voice session, then stop reading.
    let start = session.start_voice(Duration::from_secs(2));
    let serve = async {
        wire.next().await.expect("search key").expect("valid");
        wire.send(RemoteMessage {
            remote_voice_begin: Some(RemoteVoiceBegin {
                session_id: 7,
                ..Default::default()
            }),
            ..Default::default()
        })
        .await
        .expect("send");
        wire.next().await.expect("voice begin").expect("valid");
    };
    let (id, ()) = tokio::join!(start, serve);
    let id = id.expect("voice starts");
    // Audio far beyond what the socket buffers take: the writes stall.
    tokio::time::pause();
    let sent = session
        .send_voice(id, bytes::Bytes::from(vec![0x55; 16 * 1024 * 1024]))
        .await;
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
                search.remote_key_inject.is_some(),
                "the search key opens a voice session"
            );
            wire.send(RemoteMessage {
                remote_voice_begin: Some(RemoteVoiceBegin {
                    session_id,
                    ..Default::default()
                }),
                ..Default::default()
            })
            .await
            .expect("send");
            let answer = wire.next().await.expect("voice begin").expect("valid");
            assert_eq!(
                answer.remote_voice_begin.map(|b| b.session_id),
                Some(session_id)
            );
        };
        let (id, ()) = tokio::join!(start, serve);
        assert_eq!(id.expect("starts"), session_id);
        if session_id == 1 {
            session
                .send_voice(1, bytes::Bytes::from(vec![b'a'; 8192]))
                .await
                .expect("audio");
            let payload = wire.next().await.expect("payload").expect("valid");
            assert_eq!(
                payload.remote_voice_payload.map(|p| p.samples.len()),
                Some(8192)
            );
            session.end_voice(1).await.expect("ends");
            let end = wire.next().await.expect("voice end").expect("valid");
            assert_eq!(end.remote_voice_end.map(|e| e.session_id), Some(1));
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
    let (mut wire, mut session) = voice_session(&tv, &identity).await;
    let start = session.start_voice(Duration::from_secs(1));
    let serve = async {
        wire.next().await.expect("search key").expect("valid");
        wire.send(RemoteMessage {
            remote_voice_begin: Some(RemoteVoiceBegin {
                session_id: 3,
                ..Default::default()
            }),
            ..Default::default()
        })
        .await
        .expect("send");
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
        let mut wire = Wire::<RemoteMessage>::new(tv.accept().await);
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
async fn plain_session(tv: &FakeTv, identity: &Identity) -> (Wire<RemoteMessage>, Session) {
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
    let (mut wire, mut session) = plain_session(&tv, &identity).await;
    let requests = session.requests().clone();

    // `closed()` holds the session mutably for as long as it waits; the clone sends meanwhile.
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
            .remote_key_inject
            .expect("key press");
        assert_eq!((key.key_code, key.direction), (3, Direction::Short as i32));
        let launch = wire
            .next()
            .await
            .expect("message")
            .expect("valid")
            .remote_app_link_launch_request
            .expect("app link");
        assert_eq!(launch.app_link, "market://launch?id=com.example.app");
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
async fn a_request_through_a_clone_after_the_tv_closed_the_connection_is_lost() {
    let tv = FakeTv::start().await;
    let identity = test_identity();
    let (wire, mut session) = plain_session(&tv, &identity).await;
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
        wire.send(RemoteMessage {
            remote_voice_begin: Some(RemoteVoiceBegin {
                session_id: 9,
                ..Default::default()
            }),
            ..Default::default()
        })
        .await
        .expect("send");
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

/// The voice transport as `atv-probe voice` uses it: the search key, "voice begin", the payloads
/// in the sizes of the spec scenario "50000 bytes", and "voice end", in that order.
#[tokio::test]
async fn a_voice_search_reaches_the_tv_in_order_and_in_pieces() {
    let tv = FakeTv::start().await;
    let identity = test_identity();
    let (mut wire, session) = voice_session(&tv, &identity).await;
    let start = session.start_voice(Duration::from_secs(1));
    let serve = async {
        let search = wire.next().await.expect("search key").expect("valid");
        assert_eq!(
            search.remote_key_inject.map(|k| k.key_code),
            Some(
                KeyCode::from(androidtv_remote::proto::remote::RemoteKeyCode::KeycodeSearch)
                    .value()
            )
        );
        wire.send(RemoteMessage {
            remote_voice_begin: Some(RemoteVoiceBegin {
                session_id: 5,
                ..Default::default()
            }),
            ..Default::default()
        })
        .await
        .expect("send");
        let answer = wire.next().await.expect("voice begin").expect("valid");
        assert_eq!(answer.remote_voice_begin.map(|b| b.session_id), Some(5));
    };
    let (id, ()) = tokio::join!(start, serve);
    let id = id.expect("starts");
    session
        .send_voice(id, bytes::Bytes::from(vec![0x11; 50_000]))
        .await
        .expect("audio");
    session.end_voice(id).await.expect("ends");
    let mut sizes = Vec::new();
    loop {
        let msg = wire.next().await.expect("message").expect("valid");
        if let Some(payload) = msg.remote_voice_payload {
            assert_eq!(payload.session_id, 5);
            sizes.push(payload.samples.len());
        } else {
            assert_eq!(
                msg.remote_voice_end.map(|e| e.session_id),
                Some(5),
                "voice end follows the audio"
            );
            break;
        }
    }
    assert_eq!(sizes, vec![20_480, 20_480, 9_040]);
}
