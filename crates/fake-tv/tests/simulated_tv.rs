//! Tests of the simulated TV against the protocol crate's client.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use std::time::Duration;

use androidtv_remote::keycode::{Direction, KeyCode};
use androidtv_remote::pairing::Pairing;
use androidtv_remote::session::{Options, Session, Volume};
use androidtv_remote::{DeviceCertificate, Error, ErrorKind, Identity, tls};
use fake_tv::{FakeTv, KeyPress, PairingMode, Rejection, SimulatedTv, TvConfig};

const TIMEOUT: Duration = Duration::from_secs(5);

fn identity() -> Identity {
    Identity::generate("test-remote")
        .expect("identity")
        .identity
}

async fn connect(tv: &SimulatedTv, identity: &Identity) -> Result<Session, Error> {
    Session::connect(
        tv.address(),
        tv.remote_port(),
        identity,
        Options {
            timeout: TIMEOUT,
            ..Options::default()
        },
    )
    .await
}

#[tokio::test]
async fn a_session_starts_with_the_device_information_and_the_power_state() {
    let tv = SimulatedTv::start(TvConfig {
        manufacturer: "NVIDIA".to_owned(),
        model: "SHIELD Android TV".to_owned(),
        is_on: false,
        ..TvConfig::default()
    })
    .await;
    let session = connect(&tv, &identity()).await.expect("connects");
    assert_eq!(session.info().device.manufacturer, "NVIDIA");
    assert_eq!(session.info().device.model, "SHIELD Android TV");
    assert!(!session.state().borrow().is_on);
    let record = tv.record();
    assert_eq!((record.sessions, record.open), (1, 1), "{record:?}");
}

#[tokio::test]
async fn keys_and_app_links_are_recorded_in_order() {
    let tv = SimulatedTv::start(TvConfig::default()).await;
    let session = connect(&tv, &identity()).await.expect("connects");
    let home = "HOME".parse::<KeyCode>().expect("key");
    session.key(home, Direction::Short).await.expect("sent");
    session.key(home, Direction::StartLong).await.expect("sent");
    session.launch_app("com.example.app").await.expect("sent");
    let record = tokio::time::timeout(
        TIMEOUT,
        tv.wait_for(|r| r.keys.len() == 2 && r.app_links.len() == 1),
    )
    .await
    .expect("recorded");
    assert_eq!(
        record.keys,
        vec![
            KeyPress {
                key_code: 3,
                direction: Direction::Short as i32
            },
            KeyPress {
                key_code: 3,
                direction: Direction::StartLong as i32
            },
        ]
    );
    assert_eq!(record.app_links, vec!["market://launch?id=com.example.app"]);
}

#[tokio::test]
async fn power_app_and_volume_are_reported_to_the_session() {
    let tv = SimulatedTv::start(TvConfig::default()).await;
    let session = connect(&tv, &identity()).await.expect("connects");
    let mut state = session.state();

    tv.set_app("com.example.app");
    tokio::time::timeout(
        TIMEOUT,
        state.wait_for(|s| s.current_app == "com.example.app"),
    )
    .await
    .expect("in time")
    .expect("open");

    let volume = Volume {
        level: 7,
        max: 100,
        muted: true,
    };
    tv.set_volume(volume);
    tokio::time::timeout(TIMEOUT, state.wait_for(|s| s.volume == Some(volume)))
        .await
        .expect("in time")
        .expect("open");

    tv.set_power(false);
    tokio::time::timeout(TIMEOUT, state.wait_for(|s| !s.is_on))
        .await
        .expect("in time")
        .expect("open");
}

#[tokio::test]
async fn a_new_session_starts_with_what_the_tv_shows() {
    let tv = SimulatedTv::start(TvConfig::default()).await;
    tv.set_app("com.example.app");
    let session = connect(&tv, &identity()).await.expect("connects");
    let mut state = session.state();
    tokio::time::timeout(
        TIMEOUT,
        state.wait_for(|s| s.current_app == "com.example.app"),
    )
    .await
    .expect("in time")
    .expect("open");
}

#[tokio::test]
async fn closed_sessions_are_lost_and_the_tv_accepts_again() {
    let tv = SimulatedTv::start(TvConfig::default()).await;
    let identity = identity();
    let session = connect(&tv, &identity).await.expect("connects");
    tv.close_sessions();
    let reason = tokio::time::timeout(TIMEOUT, session.closed())
        .await
        .expect("ends");
    assert_eq!(reason.kind(), ErrorKind::Lost, "{reason:?}");
    tokio::time::timeout(TIMEOUT, tv.wait_for(|r| r.open == 0))
        .await
        .expect("counted as closed");

    let _again = connect(&tv, &identity).await.expect("connects again");
    let record = tv.record();
    assert_eq!((record.sessions, record.open), (2, 1), "{record:?}");
}

#[tokio::test]
async fn sessions_are_closed_after_the_time_set() {
    let tv = SimulatedTv::start(TvConfig::default()).await;
    let after = Duration::from_millis(200);
    tv.close_after(Some(after));
    let started = tokio::time::Instant::now();
    let session = connect(&tv, &identity()).await.expect("connects");
    let reason = tokio::time::timeout(TIMEOUT, session.closed())
        .await
        .expect("ends");
    assert_eq!(reason.kind(), ErrorKind::Lost, "{reason:?}");
    assert!(started.elapsed() >= after, "{:?}", started.elapsed());
}

#[tokio::test]
async fn every_rejection_reaches_the_client_as_its_alert() {
    let tv = SimulatedTv::start(TvConfig::default()).await;
    let identity = identity();
    for (n, rejection) in Rejection::ALL.into_iter().enumerate() {
        tv.reject(Some(rejection));
        let error = connect(&tv, &identity).await.expect_err("rejected");
        assert_eq!(error.kind(), ErrorKind::IdentityRejected, "{error:?}");
        assert!(
            matches!(error, Error::Unauthorized(alert) if alert == rejection.alert()),
            "{rejection:?}: {error:?}"
        );
        assert_eq!(tv.record().rejected, n + 1);
    }
    tv.reject(None);
    connect(&tv, &identity).await.expect("accepted again");
    assert_eq!(tv.record().sessions, 1);
}

#[tokio::test]
async fn the_scripted_tv_rejects_with_the_chosen_alert() {
    let tv = FakeTv::start_with(
        fake_tv::TvCertificate::default(),
        Some(Rejection::AccessDenied),
    )
    .await;
    let identity = identity();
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
    assert!(refused.is_err());
    assert!(
        matches!(
            result,
            Err(Error::Unauthorized(rustls::AlertDescription::AccessDenied))
        ),
        "{result:?}"
    );
}

#[tokio::test]
async fn the_pairing_port_presents_the_chosen_name_and_mac_without_pairing() {
    let tv = SimulatedTv::start(TvConfig {
        name: "Living Room".to_owned(),
        mac: "12:34:56:78:9A:BC".to_owned(),
        ..TvConfig::default()
    })
    .await;
    assert_eq!(tv.device_id(), "123456789ABC");
    let identity = identity();

    let connection = tls::connect(tv.address(), tv.pairing_port(), &identity, TIMEOUT)
        .await
        .expect("TLS to the pairing port");
    let certificate = DeviceCertificate::parse(&connection.info.certificate).expect("parses");
    assert_eq!(certificate.name, "Living Room");
    assert_eq!(certificate.mac, "12:34:56:78:9A:BC");
    assert_eq!(certificate.device_id(), tv.device_id());
    assert_eq!(&connection.info.certificate, tv.certificate());
    drop(connection);
    let record = tokio::time::timeout(TIMEOUT, tv.wait_for(|r| r.pairing_connections == 1))
        .await
        .expect("counted");
    assert_eq!(record.pairing_requests, 0, "no pairing was started");

    // A pairing request is counted, and the TV closes the connection: it does not pair.
    let pairing = Pairing::start(
        tv.address(),
        tv.pairing_port(),
        &identity,
        "Test Remote",
        TIMEOUT,
    )
    .await;
    assert!(pairing.is_err(), "the simulated TV does not pair");
    let record = tv.record();
    assert_eq!(
        (record.pairing_connections, record.pairing_requests),
        (2, 1)
    );
    assert_eq!(record.sessions, 0, "the remote service was not used");
}

#[tokio::test]
async fn dropping_the_tv_ends_its_sessions() {
    let tv = SimulatedTv::start(TvConfig::default()).await;
    let session = connect(&tv, &identity()).await.expect("connects");
    drop(tv);
    let reason = tokio::time::timeout(TIMEOUT, session.closed())
        .await
        .expect("ends");
    assert_eq!(reason.kind(), ErrorKind::Lost, "{reason:?}");
}

/// Starts a pairing with the TV.
async fn start_pairing(tv: &SimulatedTv, identity: &Identity) -> Result<Pairing, Error> {
    Pairing::start(
        tv.address(),
        tv.pairing_port(),
        identity,
        "Test Remote",
        TIMEOUT,
    )
    .await
}

#[tokio::test]
async fn a_tv_in_pairing_mode_pairs_with_the_code_it_shows() {
    let tv = SimulatedTv::start(TvConfig::default()).await;
    tv.set_pairing(PairingMode::Pairs);
    let identity = identity();
    // The TV does not know the client: it rejects it on the remote service.
    tv.reject(Some(Rejection::CertificateUnknown));
    assert!(connect(&tv, &identity).await.is_err());

    let predicted = tv.next_code(identity.public_key());
    let mut pairing = start_pairing(&tv, &identity)
        .await
        .expect("the code is shown");
    let code = tv.shown_code().expect("a code on the screen");
    assert_eq!(code, predicted);
    assert!(pairing.check_code(&code).is_ok(), "{code}");
    let device = pairing.finish(&code).await.expect("paired");
    assert_eq!(device.device_id(), tv.device_id());
    assert_eq!(tv.record().paired, 1);

    // The paired certificate is accepted, also while the TV rejects others.
    connect(&tv, &identity)
        .await
        .expect("connects after pairing");
    assert!(connect(&tv, &self::identity()).await.is_err());
    // A TV whose paired remotes were removed rejects it again.
    tv.forget_pairings();
    assert!(connect(&tv, &identity).await.is_err());
}

#[tokio::test]
async fn a_refused_code_and_a_dismissed_dialog_end_the_pairing() {
    let tv = SimulatedTv::start(TvConfig::default()).await;
    tv.set_pairing(PairingMode::Pairs);
    let identity = identity();

    let mut pairing = start_pairing(&tv, &identity)
        .await
        .expect("the code is shown");
    tv.refuse_next_code();
    let code = tv.shown_code().expect("a code");
    let refused = pairing.finish(&code).await;
    assert!(
        matches!(refused, Err(Error::PairingRejected(_))),
        "{refused:?}"
    );

    let mut pairing = start_pairing(&tv, &identity)
        .await
        .expect("the code is shown");
    let code = tv.shown_code().expect("a code");
    tv.dismiss();
    tokio::time::timeout(TIMEOUT, tv.wait_for(|r| r.pairing_open == 0))
        .await
        .expect("the dialog is closed");
    assert_eq!(tv.shown_code(), None, "no code after the dialog closed");
    let dismissed = pairing.finish(&code).await;
    assert!(
        matches!(dismissed, Err(Error::ConnectionClosed)),
        "{dismissed:?}"
    );
    assert_eq!(tv.record().paired, 0);
}

#[tokio::test]
async fn a_silent_tv_never_answers_a_pairing_request() {
    let tv = SimulatedTv::start(TvConfig::default()).await;
    tv.silent_pairing();
    let identity = identity();
    let started = tokio::time::timeout(Duration::from_millis(300), start_pairing(&tv, &identity));
    assert!(started.await.is_err(), "no answer");
    assert_eq!(tv.record().pairing_requests, 1);
}

#[tokio::test]
async fn dropping_a_pairing_closes_its_connection() {
    let tv = SimulatedTv::start(TvConfig::default()).await;
    tv.set_pairing(PairingMode::Pairs);
    let pairing = start_pairing(&tv, &identity())
        .await
        .expect("the code is shown");
    assert_eq!(tv.record().pairing_open, 1);
    drop(pairing);
    tokio::time::timeout(TIMEOUT, tv.wait_for(|r| r.pairing_open == 0))
        .await
        .expect("closed");
}

#[tokio::test]
async fn a_code_dismissed_at_once_ends_the_pairing() {
    let tv = SimulatedTv::start(TvConfig::default()).await;
    tv.set_pairing(PairingMode::Pairs);
    tv.dismiss_next_code();
    let identity = identity();
    let code = tv.next_code(identity.public_key());
    let mut pairing = start_pairing(&tv, &identity)
        .await
        .expect("the code is shown");
    tokio::time::timeout(TIMEOUT, tv.wait_for(|r| r.pairing_open == 0))
        .await
        .expect("dismissed");
    let dismissed = pairing.finish(&code).await;
    assert!(
        matches!(dismissed, Err(Error::ConnectionClosed)),
        "{dismissed:?}"
    );
}

#[tokio::test]
async fn a_tv_with_google_cast_answers_on_both_ports_at_one_address() {
    use google_cast::api::{CastConnector, TlsConnector};

    let plain = SimulatedTv::start(TvConfig::default()).await;
    assert!(plain.cast().is_none());
    assert_eq!(plain.cast_port(), None);

    let tv = SimulatedTv::start(TvConfig {
        cast: true,
        ..TvConfig::default()
    })
    .await;
    let cast = tv.cast().expect("Google Cast");
    assert_eq!(cast.address(), tv.address());
    let port = tv.cast_port().expect("a Cast port");
    assert_ne!(port, tv.remote_port());
    assert_ne!(port, tv.pairing_port());
    cast.set_app(Some(fake_tv::CastApp::new("CC1AD845", "Video", "s1")));

    let identity = identity();
    let session = connect(&tv, &identity).await.expect("the remote service");
    let tls = tls::config_without_identity().expect("a TLS configuration");
    let connector = TlsConnector {
        port,
        ..TlsConnector::new(std::sync::Arc::new(tls))
    };
    let address = tv.address().parse().expect("an address");
    let client = connector.connect(address).await.expect("Google Cast");
    let app = client.state().borrow().receiver.clone().and_then(|r| r.app);
    assert_eq!(
        app.and_then(|app| app.display_name).as_deref(),
        Some("Video")
    );
    assert_eq!(cast.record().open, 1);
    assert_eq!(tv.record().open, 1);
    drop(session);
}
