//! The simulated SHIELD's own rules (task 5.1 of the change shield-protocol), checked with a raw
//! TLS client that writes the bytes it is told to; and what the driver's tests need of it (task
//! 3.1 of the change shield-apps), checked with the crate's client.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use fake_tv::banners::Banner;
use fake_tv::shield::{Closed, LaunchAnswer, OTHER_HOST, ShieldConfig, SimulatedShield, app};
use prost::Message;
use shield_remote::LaunchResult;
use shield_remote::core::framing::{Decoder, Frame, announcement};
use shield_remote::core::message;
use shield_remote::proto::shield::{AuthMessage, Envelope, PairingResult};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio_rustls::client::TlsStream;

const TIMEOUT: Duration = Duration::from_secs(5);

/// A client that writes exactly what it is told, each call one write.
struct Raw {
    stream: TlsStream<TcpStream>,
    decoder: Decoder,
    frames: VecDeque<Frame>,
}

impl Raw {
    async fn connect(shield: &SimulatedShield) -> Self {
        let connection =
            shield_remote::tls::connect(shield.address(), shield.port(), None, TIMEOUT)
                .await
                .expect("connects");
        Self {
            stream: connection.stream,
            decoder: Decoder::new(),
            frames: VecDeque::new(),
        }
    }

    async fn write(&mut self, bytes: &[u8]) {
        self.stream.write_all(bytes).await.expect("write");
        self.stream.flush().await.expect("flush");
    }

    async fn hello(&mut self, capabilities: i32) -> Envelope {
        self.write(&message::hello("raw", capabilities).encode_to_vec())
            .await;
        self.next().await.expect("the access level")
    }

    /// The next message from the SHIELD, with whether it was announced; `None` when the
    /// connection ends or nothing comes within [`TIMEOUT`]. Long enough for a key the SHIELD
    /// generates in a debug build while the other tests run.
    async fn next_frame(&mut self) -> Option<Frame> {
        self.next_frame_within(TIMEOUT).await
    }

    /// The next message, or `None` when the connection ends or nothing comes within `wait`.
    async fn next_frame_within(&mut self, wait: Duration) -> Option<Frame> {
        let mut buf = vec![0u8; 64 * 1024];
        loop {
            if let Some(frame) = self.frames.pop_front() {
                return Some(frame);
            }
            let read = tokio::time::timeout(wait, self.stream.read(&mut buf));
            match read.await {
                Ok(Ok(n)) if n > 0 => {
                    let frames = self.decoder.push(&buf[..n], Instant::now()).expect("valid");
                    self.frames.extend(frames);
                }
                _ => return None,
            }
        }
    }

    async fn next(&mut self) -> Option<Envelope> {
        self.next_within(TIMEOUT).await
    }

    /// The next message, or `None` when nothing comes within `wait`: for a message that must
    /// not come.
    async fn next_within(&mut self, wait: Duration) -> Option<Envelope> {
        let frame = self.next_frame_within(wait).await?;
        Some(Envelope::decode(frame.bytes.as_slice()).expect("an envelope"))
    }

    /// Whether the SHIELD closed the connection.
    async fn is_closed(&mut self) -> bool {
        let mut buf = [0u8; 256];
        matches!(
            tokio::time::timeout(TIMEOUT, self.stream.read(&mut buf)).await,
            Ok(Ok(0) | Err(_))
        )
    }
}

fn auth_command(envelope: &Envelope) -> i32 {
    AuthMessage::decode(envelope.payload.as_slice())
        .expect("an access message")
        .command
}

#[tokio::test]
async fn a_message_before_the_greeting_closes_the_connection() {
    let shield = SimulatedShield::start(ShieldConfig::default()).await;
    let mut raw = Raw::connect(&shield).await;
    raw.write(&message::host_info_request().encode_to_vec())
        .await;
    assert!(raw.is_closed().await);
    assert_eq!(shield.record().closed, [Closed::BeforeHello(11)]);
}

#[tokio::test]
async fn a_round_trip_message_is_echoed_byte_for_byte_also_before_the_greeting() {
    let shield = SimulatedShield::start(ShieldConfig::default()).await;
    let mut raw = Raw::connect(&shield).await;
    // The openHAB binding's ShieldTVRequest.keepAlive, with field 1 = 0 written explicitly.
    let keep_alive = [0x08, 0x00, 0x28, 0xfa, 0xe0, 0xa6, 0xc0, 0xd1, 0x30];
    raw.write(&keep_alive).await;
    let echo = raw.next_frame().await.expect("the echo");
    assert_eq!(echo.bytes, keep_alive);
    // With a payload, the answer holds only the timestamp, and the payload is taken.
    raw.hello(9920).await;
    let mut with_payload = message::host_info_request();
    with_payload.timestamp = 77;
    raw.write(&with_payload.encode_to_vec()).await;
    let answer = raw.next().await.expect("the answer");
    assert_eq!(answer, message::round_trip(77));
    let host_info = raw.next().await.expect("host information");
    assert_eq!(message::service_of(&host_info), 11);
}

#[tokio::test]
async fn a_protected_service_without_authorisation_closes_the_connection() {
    let shield = SimulatedShield::start(ShieldConfig::default()).await;
    let mut raw = Raw::connect(&shield).await;
    raw.hello(9920).await;
    raw.write(&message::app_list_request().encode_to_vec())
        .await;
    assert!(raw.is_closed().await);
    assert_eq!(shield.record().closed, [Closed::NotAuthorised(1009)]);
}

#[tokio::test]
async fn a_service_it_does_not_run_closes_the_connection() {
    let shield = SimulatedShield::start(ShieldConfig {
        services: 81_623 & !64,
        ..ShieldConfig::default()
    })
    .await;
    let mut raw = Raw::connect(&shield).await;
    raw.hello(9920).await;
    raw.write(&message::host_info_request().encode_to_vec())
        .await;
    assert!(raw.is_closed().await);
    assert_eq!(shield.record().closed, [Closed::NotRunning(11)]);
}

#[tokio::test]
async fn two_messages_in_one_write_are_read_as_one() {
    let shield = SimulatedShield::start(ShieldConfig::default()).await;
    let mut raw = Raw::connect(&shield).await;
    let mut joined = message::hello("raw", 9920).encode_to_vec();
    joined.extend(message::host_info_request().encode_to_vec());
    raw.write(&joined).await;
    // Parsed as one message whose later fields win: a host information request before the
    // greeting.
    assert!(raw.is_closed().await);
    let record = shield.record();
    assert_eq!(record.messages.len(), 1);
    assert_eq!(record.closed, [Closed::BeforeHello(11)]);
}

#[tokio::test]
async fn an_announced_message_is_collected_and_too_many_bytes_drop_it() {
    let shield = SimulatedShield::start(ShieldConfig::default()).await;
    let mut raw = Raw::connect(&shield).await;
    raw.hello(9920).await;
    let request = message::host_info_request().encode_to_vec();
    raw.write(&announcement(request.len())).await;
    raw.write(&request[..4]).await;
    raw.write(&request[4..]).await;
    let answer = raw.next().await.expect("host information");
    assert_eq!(message::service_of(&answer), 11);
    assert!(shield.record().messages.last().expect("taken").announced);

    raw.write(&announcement(5)).await;
    raw.write(&[0u8; 10]).await;
    shield_wait(&shield, |r| r.dropped == 1).await;
    // The connection stays.
    raw.write(&message::host_info_request().encode_to_vec())
        .await;
    assert!(raw.next().await.is_some());
}

#[tokio::test]
async fn a_chunk_that_does_not_parse_is_only_counted() {
    let shield = SimulatedShield::start(ShieldConfig::default()).await;
    let mut raw = Raw::connect(&shield).await;
    raw.hello(9920).await;
    raw.write(&[0xff, 0xff, 0xff]).await;
    shield_wait(&shield, |r| r.unparsed == 1).await;
    raw.write(&message::host_info_request().encode_to_vec())
        .await;
    assert!(raw.next().await.is_some());
}

#[tokio::test]
async fn capabilities_0_count_as_1_and_long_messages_are_announced_only_with_bit_128() {
    for (capabilities, announced) in [(0, false), (1024, false), (128, true)] {
        // Host information of more than 2048 bytes.
        let shield = SimulatedShield::start(ShieldConfig {
            abis: vec!["arm64-v8a".to_owned(); 250],
            ..ShieldConfig::default()
        })
        .await;
        let mut raw = Raw::connect(&shield).await;
        raw.hello(capabilities).await;
        raw.write(&message::host_info_request().encode_to_vec())
            .await;
        let frame = raw.next_frame().await.expect("host information");
        assert_eq!(frame.announced, announced, "{capabilities}");
        assert!(frame.bytes.len() > 2048);
        let expected = if capabilities == 0 { 1 } else { capabilities };
        assert_eq!(shield.record().hellos, [("raw".to_owned(), expected)]);
    }
}

#[tokio::test]
async fn a_correct_code_pairs_and_issues_an_identity() {
    let shield = SimulatedShield::start(ShieldConfig::default()).await;
    let mut raw = Raw::connect(&shield).await;
    raw.hello(9920).await;
    raw.write(&message::code_request().encode_to_vec()).await;
    assert_eq!(auth_command(&raw.next().await.expect("code shown")), 1103);
    let code = shield.shown_code().expect("a code");
    assert!(
        code.len() == 6 && code.bytes().all(|b| b.is_ascii_digit()),
        "{code}"
    );
    raw.write(&message::code(&code, "raw-client").encode_to_vec())
        .await;
    let envelope = raw.next().await.expect("the pairing result");
    let auth = AuthMessage::decode(envelope.payload.as_slice()).expect("an access message");
    assert_eq!(auth.command, 2101);
    let result = PairingResult::decode(auth.body.as_slice()).expect("a result");
    assert_eq!(result.result, 1);
    assert_eq!(result.message, "Success");
    shield_remote::Identity::from_der(result.private_key, result.certificate)
        .expect("a usable identity");
    assert_eq!(shield.paired_clients(), ["raw-client"]);
    assert_eq!(shield.record().pairings, 1);
    // Authorised at once: the apps service answers.
    raw.write(&message::app_list_request().encode_to_vec())
        .await;
    let list = raw.next().await.expect("the list");
    assert_eq!(message::service_of(&list), 1009);
}

#[tokio::test]
async fn an_expired_code_is_reported_only_with_bit_512() {
    for (capabilities, reported) in [(9920, true), (9920 & !512, false)] {
        let shield = SimulatedShield::start(ShieldConfig {
            code_lifetime: Duration::from_millis(100),
            ..ShieldConfig::default()
        })
        .await;
        let mut raw = Raw::connect(&shield).await;
        raw.hello(capabilities).await;
        raw.write(&message::code_request().encode_to_vec()).await;
        raw.next().await.expect("code shown");
        // The code expires after 100 ms; a second is ample for the report.
        let next = raw.next_within(Duration::from_secs(1)).await;
        assert_eq!(next.is_some(), reported, "{capabilities}");
        if let Some(envelope) = next {
            assert_eq!(auth_command(&envelope), 2101);
        }
        assert_eq!(shield.shown_code(), None);
    }
}

#[tokio::test]
async fn a_new_code_request_voids_the_code_of_another_client() {
    let shield = SimulatedShield::start(ShieldConfig::default()).await;
    let mut first = Raw::connect(&shield).await;
    first.hello(9920).await;
    first.write(&message::code_request().encode_to_vec()).await;
    first.next().await.expect("code shown");
    let first_code = shield.shown_code().expect("a code");

    let mut second = Raw::connect(&shield).await;
    second.hello(9920).await;
    second.write(&message::code_request().encode_to_vec()).await;
    second.next().await.expect("code shown");
    assert_ne!(shield.shown_code(), Some(first_code.clone()));

    let replaced = first.next().await.expect("replaced");
    let auth = AuthMessage::decode(replaced.payload.as_slice()).expect("an access message");
    assert_eq!(auth.command, 2101);
    assert_eq!(
        PairingResult::decode(auth.body.as_slice())
            .expect("a result")
            .result,
        5
    );
    // The first code no longer pairs.
    first
        .write(&message::code(&first_code, "first").encode_to_vec())
        .await;
    let answer = first.next().await.expect("a result");
    let auth = AuthMessage::decode(answer.payload.as_slice()).expect("an access message");
    assert_eq!(
        PairingResult::decode(auth.body.as_slice())
            .expect("a result")
            .result,
        2
    );
}

async fn shield_wait(
    shield: &SimulatedShield,
    condition: impl FnMut(&fake_tv::shield::ShieldRecord) -> bool,
) {
    tokio::time::timeout(TIMEOUT, shield.wait_for(condition))
        .await
        .expect("in time");
}

// What the driver's tests need (task 3.1 of the change shield-apps).

/// A client of the crate, authorised with an identity the simulator issued without a code.
async fn authorised(shield: &SimulatedShield, client_id: &str) -> shield_remote::Client {
    let issued = shield.issue_for(client_id);
    let identity = shield_remote::Identity::from_der(issued.private_key, issued.certificate)
        .expect("an identity");
    let options = shield_remote::Options::new("test").with_identity(identity);
    tokio::time::timeout(
        TIMEOUT,
        shield_remote::Client::connect(shield.address(), shield.port(), options),
    )
    .await
    .expect("in time")
    .expect("connects with the identity")
}

#[tokio::test]
async fn a_launch_is_answered_as_chosen_per_package() {
    let shield = SimulatedShield::start(ShieldConfig::default()).await;
    let client = authorised(&shield, "0123456789abcdef").await;
    assert_eq!(shield.paired_clients(), ["0123456789abcdef"]);
    shield.set_launch_answer("org.xbmc.kodi", LaunchAnswer::NoSuchApp);
    shield.set_launch_answer("com.example.sideloaded", LaunchAnswer::Started);
    shield.set_launch_answer("com.google.android.youtube.tv", LaunchAnswer::NoAnswer);
    let launch = |package: &'static str| {
        let requests = client.requests();
        async move { tokio::time::timeout(Duration::from_millis(800), requests.launch(package)).await }
    };
    // The default: an app of the list is started, any other one is no such app.
    assert_eq!(
        launch("com.netflix.ninja")
            .await
            .expect("answered")
            .expect("ok"),
        LaunchResult::Started
    );
    assert_eq!(
        launch("com.example.unknown")
            .await
            .expect("answered")
            .expect("ok"),
        LaunchResult::NoSuchApp
    );
    // The chosen answers.
    assert_eq!(
        launch("org.xbmc.kodi")
            .await
            .expect("answered")
            .expect("ok"),
        LaunchResult::NoSuchApp
    );
    assert_eq!(
        launch("com.example.sideloaded")
            .await
            .expect("answered")
            .expect("ok"),
        LaunchResult::Started
    );
    assert!(
        launch("com.google.android.youtube.tv").await.is_err(),
        "no answer"
    );
    let record = shield.record();
    assert_eq!(
        record.launches,
        [
            "com.netflix.ninja",
            "com.example.unknown",
            "org.xbmc.kodi",
            "com.example.sideloaded",
            "com.google.android.youtube.tv"
        ]
    );
}

#[tokio::test]
async fn the_apps_can_change_and_an_update_is_reported_as_removed_then_added() {
    let shield = SimulatedShield::start(ShieldConfig::default()).await;
    let client = authorised(&shield, "0123456789abcdef").await;
    let mut events = client.events();
    let plex = app("com.plexapp.android", "Plex");
    shield.set_apps(vec![plex.clone()]);
    assert_eq!(shield.apps(), std::slice::from_ref(&plex));
    let list = client.apps().await.expect("the list");
    assert_eq!(list.apps.len(), 1);
    assert_eq!(list.apps[0].package, "com.plexapp.android");
    // The list's apps are the ones started now.
    assert_eq!(
        client.launch("com.plexapp.android").await.expect("ok"),
        LaunchResult::Started
    );
    assert_eq!(
        client.launch("com.netflix.ninja").await.expect("ok"),
        LaunchResult::NoSuchApp
    );

    shield.report_app_replaced(plex.clone());
    let mut seen = Vec::new();
    while seen.len() < 2 {
        let event = tokio::time::timeout(TIMEOUT, events.recv())
            .await
            .expect("in time")
            .expect("an event");
        match event {
            shield_remote::Event::AppRemoved(_) | shield_remote::Event::AppAdded(_) => {
                seen.push(event);
            }
            _ => {}
        }
    }
    assert_eq!(
        seen,
        [
            shield_remote::Event::AppRemoved("com.plexapp.android".to_owned()),
            shield_remote::Event::AppAdded(shield_remote::App::from(plex)),
        ]
    );
    assert!(shield.record().banner_ports.is_empty(), "no banners served");
}

/// An HTTP GET of `url` (`http://127.0.0.1:<port>/<path>`): the status line and the body.
async fn get(url: &str) -> (String, Vec<u8>) {
    let rest = url.strip_prefix("http://").expect("an HTTP address");
    let (authority, path) = rest.split_once('/').expect("a path");
    let mut tcp = TcpStream::connect(authority)
        .await
        .expect("the banner server");
    let request = format!("GET /{path} HTTP/1.1\r\nHost: {authority}\r\n\r\n");
    tcp.write_all(request.as_bytes()).await.expect("sent");
    let mut response = Vec::new();
    tcp.read_to_end(&mut response).await.expect("read");
    let end = response
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .expect("a head");
    let head = String::from_utf8_lossy(&response[..end]).into_owned();
    let status = head.lines().next().unwrap_or_default().to_owned();
    (status, response[end + 4..].to_vec())
}

/// Task 7.2 of the change shield-apps: each list names the banners on a server of its own, which
/// serves the banner each app has: an image, one over 5 MiB, none, or one at another host.
#[tokio::test]
async fn each_list_and_report_names_its_banners_on_a_port_of_its_own() {
    let shield = SimulatedShield::start(ShieldConfig {
        banners: true,
        ..ShieldConfig::default()
    })
    .await;
    let client = authorised(&shield, "0123456789abcdef").await;
    let mut events = client.events();
    shield.set_banner("com.netflix.ninja", Banner::Image(7));
    shield.set_banner("org.xbmc.kodi", Banner::TooLarge);
    shield.set_banner("com.google.android.youtube.tv", Banner::Missing);
    let first = client.apps().await.expect("the list");
    let second = client.apps().await.expect("the list");
    let ports = shield.record().banner_ports;
    assert_eq!(ports.len(), 2);
    assert_ne!(ports[0], ports[1], "a port per list");
    let url = |list: &shield_remote::AppList, package: &str| {
        let app = list.apps.iter().find(|app| app.package == package);
        app.expect("listed").banner_url.clone()
    };
    assert_eq!(
        url(&second, "com.netflix.ninja"),
        format!("http://127.0.0.1:{}/com.netflix.ninja", ports[1])
    );
    let (status, body) = get(&url(&second, "com.netflix.ninja")).await;
    assert_eq!(status, "HTTP/1.1 200 OK");
    assert_eq!(Some(body), Banner::Image(7).body());
    // The server of the first list still runs.
    let (status, body) = get(&url(&first, "org.xbmc.kodi")).await;
    assert_eq!(status, "HTTP/1.1 200 OK");
    assert!(body.len() > 5 * 1024 * 1024, "{}", body.len());
    let (status, _) = get(&url(&first, "com.google.android.youtube.tv")).await;
    assert!(status.starts_with("HTTP/1.1 404"), "{status}");
    assert_eq!(
        shield.record().banner_requests,
        [
            "com.netflix.ninja",
            "org.xbmc.kodi",
            "com.google.android.youtube.tv"
        ]
    );

    shield.set_banner("com.netflix.ninja", Banner::OtherHost);
    let third = client.apps().await.expect("the list");
    let port = shield.record().banner_ports[2];
    assert_eq!(
        url(&third, "com.netflix.ninja"),
        format!("http://{OTHER_HOST}:{port}/com.netflix.ninja")
    );

    // A report names the banner on a server of its own as well.
    shield.report_app_updated(app("org.xbmc.kodi", "Kodi"));
    let reported = loop {
        let event = tokio::time::timeout(TIMEOUT, events.recv())
            .await
            .expect("in time")
            .expect("an event");
        if let shield_remote::Event::AppUpdated(app) = event {
            break app;
        }
    };
    let port = shield.record().banner_ports[3];
    assert_eq!(
        reported.banner_url,
        format!("http://127.0.0.1:{port}/org.xbmc.kodi")
    );
}
