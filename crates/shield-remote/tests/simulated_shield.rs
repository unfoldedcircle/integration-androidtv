//! End-to-end tests of the client against the simulated SHIELD (task 5.2 of the change
//! shield-protocol). The simulator reads each TLS record as one message, as the SHIELD does, so
//! these tests also check that the client writes each message on its own.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use std::time::Duration;

use fake_tv::shield::{ShieldConfig, ShieldRecord, SimulatedShield, WriteMode, app};
use prost::Message;
use shield_remote::proto::shield::Envelope;
use shield_remote::{
    AccessLevel, Client, Error, ErrorKind, Event, Fingerprint, Identity, LaunchResult, Options,
    PairingFailure, Services,
};

/// Limit for each step of a test.
const TIMEOUT: Duration = Duration::from_secs(10);
const NAME: &str = "Test remote";
const CLIENT_ID: &str = "0123456789abcdef";

async fn within<T>(future: impl Future<Output = T>) -> T {
    tokio::time::timeout(TIMEOUT, future)
        .await
        .expect("in time")
}

async fn connect(shield: &SimulatedShield, identity: Option<Identity>) -> Result<Client, Error> {
    let mut options = Options::new(NAME);
    options.identity = identity;
    within(Client::connect(shield.address(), shield.port(), options)).await
}

/// Pairs a new client and returns the identity, with the connection that paired.
async fn pair(shield: &SimulatedShield) -> (Client, Identity) {
    let client = connect(shield, None).await.expect("connects");
    within(client.request_code()).await.expect("code shown");
    let code = shield.shown_code().expect("a code on the TV");
    let identity = within(client.send_code(&code, CLIENT_ID))
        .await
        .expect("paired");
    (client, identity)
}

/// Every chunk the simulator read is one whole message of the client: decoding and encoding it
/// gives the same bytes, so no write held two messages.
fn one_message_per_write(record: &ShieldRecord) {
    assert_eq!(record.unparsed, 0);
    assert_eq!(record.dropped, 0);
    for chunk in &record.chunks {
        let envelope = Envelope::decode(chunk.as_slice()).expect("a message");
        assert_eq!(&envelope.encode_to_vec(), chunk, "one message per write");
    }
}

#[tokio::test]
async fn pairing_authorises_the_connection_and_the_identity_the_next_one() {
    let shield = SimulatedShield::start(ShieldConfig::default()).await;
    let client = connect(&shield, None).await.expect("connects");
    let info = client.info();
    assert_eq!(info.access.level, AccessLevel::None);
    assert_eq!(info.access.device_name, "SHIELD");
    assert_eq!(info.access.services.bits(), 81_623);
    assert_eq!(info.tls.fingerprint, Fingerprint::of(shield.certificate()));
    assert!(!info.tls.client_certificate);

    // Host information before pairing.
    let host = within(client.host_info()).await.expect("host information");
    assert_eq!(host.device_id, "0123456789abcdef");
    assert_eq!(host.port, 8987);

    within(client.request_code()).await.expect("code shown");
    let code = shield.shown_code().expect("a code on the TV");
    assert_eq!(code.len(), 6);
    let identity = within(client.send_code(&code, CLIENT_ID))
        .await
        .expect("paired");
    assert_eq!(shield.paired_clients(), [CLIENT_ID]);
    assert!(client.access().borrow().is_authorised());
    // Authorised on the same connection.
    let list = within(client.apps()).await.expect("apps");
    assert_eq!(list.apps.len(), 3);
    client.close().await;

    let client = connect(&shield, Some(identity)).await.expect("connects");
    assert_eq!(client.info().access.level, AccessLevel::Full);
    assert!(client.info().tls.client_certificate);
    let record = shield.record();
    assert_eq!(
        record.hellos,
        [
            (NAME.to_owned(), Services::CLIENT.bits()),
            (NAME.to_owned(), 9920)
        ]
    );
    one_message_per_write(&record);
}

#[tokio::test]
async fn an_identity_the_shield_forgot_is_not_paired() {
    let shield = SimulatedShield::start(ShieldConfig::default()).await;
    let (client, identity) = pair(&shield).await;
    drop(client);
    shield.forget_identities();
    let error = connect(&shield, Some(identity))
        .await
        .expect_err("forgotten");
    assert!(matches!(error, Error::NotPaired), "{error:?}");
    assert_eq!(error.kind(), ErrorKind::NotPaired);
}

#[tokio::test]
async fn an_announced_list_of_60_apps_with_duplicates() {
    let mut apps: Vec<_> = (0..55)
        .map(|i| app(&format!("com.example.app{i:02}"), &format!("App {i}")))
        .collect();
    for i in 0..5 {
        let mut duplicate = app(&format!("com.example.app{i:02}"), &format!("Again {i}"));
        duplicate.tv_app = false;
        apps.push(duplicate);
    }
    let shield = SimulatedShield::start(ShieldConfig {
        apps,
        ..ShieldConfig::default()
    })
    .await;
    let (client, _) = pair(&shield).await;
    let list = within(client.apps()).await.expect("apps");
    assert!(list.announced);
    assert_eq!(list.received, 60);
    assert_eq!(list.apps.len(), 55);
    assert_eq!(list.apps[0].name, "App 0");
    assert!(list.apps.iter().all(|a| a.tv_app));
}

#[tokio::test]
async fn a_launch_reports_started_or_no_such_app() {
    let shield = SimulatedShield::start(ShieldConfig::default()).await;
    let (client, _) = pair(&shield).await;
    let started = within(client.launch("com.netflix.ninja"))
        .await
        .expect("answer");
    assert_eq!(started, LaunchResult::Started);
    let missing = within(client.launch("com.example.missing"))
        .await
        .expect("answer");
    assert_eq!(missing, LaunchResult::NoSuchApp);
    assert_eq!(
        shield.record().launches,
        ["com.netflix.ninja", "com.example.missing"]
    );
}

#[tokio::test]
async fn a_second_launch_while_one_waits_is_busy_and_the_first_gets_no_answer() {
    let shield = SimulatedShield::start(ShieldConfig::default()).await;
    let (client, _) = pair(&shield).await;
    shield.set_launches_unanswered(true);
    let requests = client.requests();
    let first = tokio::spawn(async move { requests.launch("com.netflix.ninja").await });
    within(shield.wait_for(|r| !r.launches.is_empty())).await;
    let error = within(client.launch("org.xbmc.kodi"))
        .await
        .expect_err("busy");
    assert!(matches!(error, Error::Busy(_)), "{error:?}");
    // The first waits 10 seconds; with the clock paused they pass at once.
    tokio::time::pause();
    let error = first.await.expect("joins").expect_err("no answer");
    assert_eq!(error.kind(), ErrorKind::NoAnswer, "{error:?}");
    tokio::time::resume();
    shield.set_launches_unanswered(false);
    let result = within(client.launch("org.xbmc.kodi"))
        .await
        .expect("answer");
    assert_eq!(result, LaunchResult::Started);
}

#[tokio::test]
async fn a_long_launch_is_announced_and_taken_by_the_shield() {
    let shield = SimulatedShield::start(ShieldConfig::default()).await;
    let (client, _) = pair(&shield).await;
    let package = format!("com.example.{}", "x".repeat(3000));
    let result = within(client.launch(&package)).await.expect("answer");
    assert_eq!(result, LaunchResult::NoSuchApp);
    let record = shield.record();
    assert_eq!(record.launches, [package]);
    let last = record.messages.last().expect("a message");
    assert_eq!(last.service, 1009);
    assert!(last.announced);
    assert_eq!(record.dropped, 0);
}

#[tokio::test]
async fn installed_updated_and_removed_apps_are_reported() {
    let shield = SimulatedShield::start(ShieldConfig::default()).await;
    let (client, _) = pair(&shield).await;
    let mut events = client.events();
    shield.report_app_added(app("com.example.new", "New"));
    shield.report_app_updated(app("com.example.new", "New 2"));
    shield.report_app_removed("com.example.new");
    let mut seen = Vec::new();
    while seen.len() < 3 {
        match within(events.recv()).await.expect("an event") {
            Event::RoundTrip(_) | Event::AccessLevel(_) => {}
            event => seen.push(event),
        }
    }
    assert!(
        matches!(&seen[0], Event::AppAdded(a) if a.name == "New"),
        "{seen:?}"
    );
    assert!(
        matches!(&seen[1], Event::AppUpdated(a) if a.name == "New 2"),
        "{seen:?}"
    );
    assert_eq!(seen[2], Event::AppRemoved("com.example.new".into()));
}

#[tokio::test]
async fn a_silent_shield_makes_the_connection_lost() {
    let shield = SimulatedShield::start(ShieldConfig::default()).await;
    let (client, _) = pair(&shield).await;
    shield.set_silent(true);
    // With the clock paused, time advances to the idle limit as soon as nothing else can run.
    tokio::time::pause();
    let reason = client.closed().await;
    assert!(matches!(reason, Error::Idle(_)), "{reason:?}");
    assert_eq!(reason.kind(), ErrorKind::Lost);
    // The round-trip messages went out meanwhile. The paused clock can reach the idle limit
    // before the simulated SHIELD read the last one from its socket: it reads it before the end
    // of the connection, on the running clock.
    tokio::time::resume();
    within(async {
        while shield.record().round_trips < 3 {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await;
}

#[tokio::test]
async fn round_trip_messages_are_echoed_and_timed() {
    let shield = SimulatedShield::start(ShieldConfig::default()).await;
    let client = connect(&shield, None).await.expect("connects");
    let mut events = client.events();
    tokio::time::pause();
    let event = events.recv().await.expect("an event");
    assert!(matches!(event, Event::RoundTrip(_)), "{event:?}");
}

#[tokio::test]
async fn a_service_the_shield_does_not_offer_is_refused_and_the_connection_stays() {
    let shield = SimulatedShield::start(ShieldConfig {
        services: 81_623 & !8192,
        ..ShieldConfig::default()
    })
    .await;
    let (client, _) = pair(&shield).await;
    let error = within(client.apps()).await.expect_err("not offered");
    assert!(matches!(error, Error::ServiceNotOffered(_)), "{error:?}");
    let error = within(client.launch("com.netflix.ninja"))
        .await
        .expect_err("not offered");
    assert!(matches!(error, Error::ServiceNotOffered(_)), "{error:?}");
    within(client.host_info()).await.expect("still connected");
    assert!(shield.record().closed.is_empty());
}

#[tokio::test]
async fn apps_before_pairing_are_refused_without_a_message() {
    let shield = SimulatedShield::start(ShieldConfig::default()).await;
    let client = connect(&shield, None).await.expect("connects");
    let error = within(client.apps()).await.expect_err("not authorised");
    assert!(matches!(error, Error::NotAuthorized), "{error:?}");
    within(client.host_info()).await.expect("still connected");
    let record = shield.record();
    assert!(record.closed.is_empty());
    assert!(record.messages.iter().all(|m| m.service != 1009));
}

#[tokio::test]
async fn writes_split_and_joined_by_the_shield_are_read() {
    for mode in [WriteMode::Split(7), WriteMode::Split(50), WriteMode::Joined] {
        let shield = SimulatedShield::start(ShieldConfig {
            volume_report: true,
            ..ShieldConfig::default()
        })
        .await;
        shield.set_write_mode(mode);
        let (client, identity) = pair(&shield).await;
        let list = within(client.apps()).await.expect("apps");
        assert_eq!(list.apps.len(), 3, "{mode:?}");
        drop(client);
        // Authorised: the access level is followed by a volume report, joined in one write.
        let client = connect(&shield, Some(identity)).await.expect("connects");
        assert_eq!(client.info().access.level, AccessLevel::Full, "{mode:?}");
        let host = within(client.host_info()).await.expect("host information");
        assert_eq!(host.abis.len(), 3, "{mode:?}");
        one_message_per_write(&shield.record());
    }
}

#[tokio::test]
async fn a_long_list_joined_with_its_announcement_is_read() {
    let apps = (0..60)
        .map(|i| app(&format!("com.example.app{i:02}"), &format!("App {i}")))
        .collect();
    let shield = SimulatedShield::start(ShieldConfig {
        apps,
        ..ShieldConfig::default()
    })
    .await;
    let (client, _) = pair(&shield).await;
    shield.set_write_mode(WriteMode::Joined);
    let list = within(client.apps()).await.expect("apps");
    assert!(list.announced);
    assert_eq!(list.apps.len(), 60);
}

#[tokio::test]
async fn a_wrong_code_can_be_retried_on_the_same_connection() {
    let shield = SimulatedShield::start(ShieldConfig::default()).await;
    let client = connect(&shield, None).await.expect("connects");
    within(client.request_code()).await.expect("code shown");
    let code = shield.shown_code().expect("a code");
    let wrong = if code == "000000" { "111111" } else { "000000" };
    let error = within(client.send_code(wrong, CLIENT_ID))
        .await
        .expect_err("wrong");
    assert!(
        matches!(&error, Error::Pairing(failure) if *failure == PairingFailure::WrongCode),
        "{error:?}"
    );
    assert_eq!(shield.shown_code(), None);
    within(client.request_code()).await.expect("a new code");
    let code = shield.shown_code().expect("a code");
    within(client.send_code(&code, CLIENT_ID))
        .await
        .expect("paired");
}

#[tokio::test]
async fn an_expired_and_a_replaced_code_are_reported() {
    let shield = SimulatedShield::start(ShieldConfig {
        code_lifetime: Duration::from_millis(200),
        ..ShieldConfig::default()
    })
    .await;
    let first = connect(&shield, None).await.expect("connects");
    let mut events = first.events();
    within(first.request_code()).await.expect("code shown");
    let event = within(events.recv()).await.expect("an event");
    assert_eq!(event, Event::PairingEnded(PairingFailure::Expired));

    within(first.request_code()).await.expect("code shown");
    let second = connect(&shield, None).await.expect("connects");
    within(second.request_code()).await.expect("code shown");
    let event = within(events.recv()).await.expect("an event");
    assert_eq!(event, Event::PairingEnded(PairingFailure::Replaced));
}

#[tokio::test]
async fn a_shield_that_cannot_create_the_identity_ends_the_pairing() {
    let shield = SimulatedShield::start(ShieldConfig::default()).await;
    shield.fail_next_identity();
    let client = connect(&shield, None).await.expect("connects");
    within(client.request_code()).await.expect("code shown");
    let code = shield.shown_code().expect("a code");
    let error = within(client.send_code(&code, CLIENT_ID))
        .await
        .expect_err("failed");
    match &error {
        Error::Pairing(failure @ PairingFailure::IdentityNotCreated(_)) => {
            assert!(!failure.can_retry());
        }
        other => panic!("{other:?}"),
    }
}

#[tokio::test]
async fn unpair_makes_the_identity_unknown() {
    let shield = SimulatedShield::start(ShieldConfig::default()).await;
    let (client, identity) = pair(&shield).await;
    // Refused on the connection that paired: it has no identity of its own.
    let error = within(client.unpair()).await.expect_err("no identity");
    assert!(matches!(error, Error::NoIdentity), "{error:?}");
    drop(client);

    let client = connect(&shield, Some(identity.clone()))
        .await
        .expect("connects");
    within(client.unpair()).await.expect("sent");
    within(shield.wait_for(|r| r.unpairs == 1)).await;
    assert!(shield.paired_clients().is_empty());
    // The connection keeps its level until it closes.
    within(client.apps()).await.expect("still authorised");
    drop(client);
    let error = connect(&shield, Some(identity))
        .await
        .expect_err("unpaired");
    assert!(matches!(error, Error::NotPaired), "{error:?}");
    assert_eq!(shield.record().unpairs_without_certificate, 0);
}

#[tokio::test]
async fn a_closed_client_ends_its_connection_at_the_shield() {
    let shield = SimulatedShield::start(ShieldConfig::default()).await;
    let client = connect(&shield, None).await.expect("connects");
    within(shield.wait_for(|r| r.open == 1)).await;
    client.close().await;
    within(shield.wait_for(|r| r.open == 0)).await;
}
