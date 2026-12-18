//! Tests of the simulated TV against the protocol crate's client.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use std::time::Duration;

use androidtv_remote::keycode::{Direction, KeyCode};
use androidtv_remote::pairing::Pairing;
use androidtv_remote::proto::remote::RemoteKeyCode;
use androidtv_remote::session::{
    AppLaunch, Event, Features, FieldText, Options, Session, TextField, TextInput, VoiceConfig,
    VoiceEvent, VoiceStart, VoiceTrigger, Volume, VolumeAdjustment, VolumeControl,
};
use androidtv_remote::{DeviceCertificate, Error, ErrorKind, Identity, tls};
use bytes::Bytes;
use fake_tv::{
    ASSISTANT_PACKAGE, AppLaunchRequest, BatchEdit, FakeTv, KeyPress, PairingMode,
    RECORDER_PACKAGE, Rejection, SimulatedTv, TextEdit, TvConfig, VoiceBegin, VolumeRequest,
};
use tokio::sync::broadcast;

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
async fn the_full_app_link_request_is_recorded_with_every_field() {
    let tv = SimulatedTv::start(TvConfig::default()).await;
    let session = connect(&tv, &identity()).await.expect("connects");
    session.launch_app("netflix://").await.expect("sent");
    session
        .launch_app_with(AppLaunch {
            link: "com.example.app".into(),
            package: Some("com.example.app".into()),
            redirect_to_play_store: true,
            start_playback: true,
        })
        .await
        .expect("sent");
    let record = tokio::time::timeout(TIMEOUT, tv.wait_for(|r| r.app_launches.len() == 2))
        .await
        .expect("recorded");
    assert_eq!(
        record.app_launches,
        [
            AppLaunchRequest {
                app_link: Some("netflix://".into()),
                ..AppLaunchRequest::default()
            },
            AppLaunchRequest {
                app_link: Some("market://launch?id=com.example.app".into()),
                package_name: Some("com.example.app".into()),
                redirect_to_play_store: Some(true),
                start_playback: Some(true),
            },
        ]
    );
    assert_eq!(
        record.app_links,
        ["netflix://", "market://launch?id=com.example.app"]
    );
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
        level: Some(7),
        max: Some(100),
        muted: Some(true),
        ..speakers()
    };
    tv.set_volume(volume.clone());
    tokio::time::timeout(
        TIMEOUT,
        state.wait_for(|s| s.volume.as_ref() == Some(&volume)),
    )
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

// --- Voice, as remote service 7.1 handles it -------------------------------------------------

async fn connect_for_voice(tv: &SimulatedTv, ptt: bool) -> Session {
    Session::connect(
        tv.address(),
        tv.remote_port(),
        &identity(),
        Options {
            timeout: TIMEOUT,
            voice: true,
            ptt,
            ..Options::default()
        },
    )
    .await
    .expect("connects")
}

/// The next voice event, skipping errors of the TV.
async fn next_voice_event(events: &mut broadcast::Receiver<Event>) -> VoiceEvent {
    loop {
        let event = tokio::time::timeout(TIMEOUT, events.recv())
            .await
            .expect("in time")
            .expect("open");
        if let Event::Voice(event) = event {
            return event;
        }
    }
}

#[tokio::test]
async fn a_voice_search_is_recorded_with_its_configuration_and_its_raw_audio() {
    let tv = SimulatedTv::start(TvConfig {
        voice_codecs: vec![1],
        software_version: "7.1.1035172387".to_owned(),
        ..TvConfig::default()
    })
    .await;
    let session = connect_for_voice(&tv, false).await;
    assert_eq!(session.info().voice_codecs, [1]);
    assert_eq!(session.info().device.software_version, "7.1.1035172387");
    assert!(session.info().supported.contains(Features::PTT_ASSISTANT));
    let mut events = session.events();
    let id = session.start_voice(TIMEOUT).await.expect("begins");
    assert_eq!(id, 1);
    assert_eq!(
        next_voice_event(&mut events).await,
        VoiceEvent::Began {
            session: 1,
            apps: vec![ASSISTANT_PACKAGE.to_owned()]
        }
    );
    let audio: Vec<u8> = (0..1_000u32).map(|i| (i % 7) as u8).collect();
    session
        .send_voice(id, Bytes::from(audio.clone()))
        .await
        .expect("sent");
    session.end_voice(id).await.expect("ended");
    let record = tokio::time::timeout(TIMEOUT, tv.wait_for(|r| r.voice_ends == [1]))
        .await
        .expect("recorded");
    assert_eq!(record.voice_requests, [1]);
    assert_eq!(
        record.voice_begins,
        [VoiceBegin {
            session_id: 1,
            sample_rate: 16_000,
            channel_config: 16,
            audio_format: 2
        }]
    );
    assert_eq!(record.voice_chunks, [200; 5]);
    assert_eq!(record.voice_audio, audio);
    assert!(record.errors.is_empty());
}

#[tokio::test]
async fn the_assist_key_starts_voice_too_and_legacy_audio_arrives_wrapped() {
    let tv = SimulatedTv::start(TvConfig::default()).await;
    let session = connect_for_voice(&tv, false).await;
    let start = VoiceStart {
        trigger: VoiceTrigger::Key("ASSIST".parse().expect("a key")),
        config: VoiceConfig::Legacy,
        timeout: TIMEOUT,
    };
    let id = session.start_voice_with(start).await.expect("begins");
    session
        .send_voice(id, Bytes::from(vec![1; 100]))
        .await
        .expect("sent");
    session.end_voice(id).await.expect("ended");
    let record = tokio::time::timeout(TIMEOUT, tv.wait_for(|r| !r.voice_ends.is_empty()))
        .await
        .expect("recorded");
    assert_eq!(record.keys[0].key_code, 219);
    assert_eq!(record.voice_begins[0].sample_rate, 0, "no configuration");
    // The TV takes the wrapper's header as audio: 8192 samples and 5 bytes of header.
    assert_eq!(record.voice_chunks, [8_197]);
}

#[tokio::test]
async fn the_tv_ends_a_voice_session_and_the_client_stops_sending() {
    let tv = SimulatedTv::start(TvConfig::default()).await;
    let session = connect_for_voice(&tv, false).await;
    let mut events = session.events();
    let id = session.start_voice(TIMEOUT).await.expect("begins");
    next_voice_event(&mut events).await;
    // The TV ends only a session it has seen begin.
    tokio::time::timeout(TIMEOUT, tv.wait_for(|r| r.voice_begins.len() == 1))
        .await
        .expect("the TV has the begin");
    tv.end_voice();
    assert_eq!(
        next_voice_event(&mut events).await,
        VoiceEvent::EndedByTv { session: id }
    );
    let refused = session.send_voice(id, Bytes::from(vec![0; 200])).await;
    assert!(
        matches!(refused, Err(Error::NoVoiceSession(1))),
        "{refused:?}"
    );
    session.end_voice(id).await.expect("does nothing");
    // A second search works on the same connection; the TV ends it after a time of its own.
    tv.end_voice_after(Some(Duration::from_millis(100)));
    let second = session.start_voice(TIMEOUT).await.expect("begins");
    assert_eq!(second, 2);
    assert!(matches!(
        next_voice_event(&mut events).await,
        VoiceEvent::Began { session: 2, .. }
    ));
    assert_eq!(
        next_voice_event(&mut events).await,
        VoiceEvent::EndedByTv { session: 2 }
    );
    let record = tv.record();
    assert_eq!(record.voice_ended_by_tv, [1, 2]);
    assert!(record.voice_ends.is_empty(), "the client sent no voice end");
}

#[tokio::test]
async fn a_voice_session_nobody_started_is_declined() {
    let tv = SimulatedTv::start(TvConfig::default()).await;
    let session = connect_for_voice(&tv, false).await;
    let mut events = session.events();
    tv.request_voice();
    assert_eq!(
        next_voice_event(&mut events).await,
        VoiceEvent::Declined {
            session: 1,
            apps: vec![RECORDER_PACKAGE.to_owned()]
        }
    );
    let record = tokio::time::timeout(TIMEOUT, tv.wait_for(|r| r.voice_ends == [1]))
        .await
        .expect("declined");
    assert!(record.voice_begins.is_empty());
}

#[tokio::test]
async fn push_to_talk_begins_without_a_key_when_the_tv_offers_it() {
    let tv = SimulatedTv::start(TvConfig::default()).await;
    let session = connect_for_voice(&tv, true).await;
    assert!(session.info().active.contains(Features::PTT_ASSISTANT));
    let start = VoiceStart {
        trigger: VoiceTrigger::PushToTalk,
        ..VoiceStart::default()
    };
    let id = session.start_voice_with(start).await.expect("begins");
    assert_eq!(id, -1);
    session
        .send_voice(id, Bytes::from(vec![3; 400]))
        .await
        .expect("sent");
    session.end_voice(id).await.expect("ended");
    let record = tokio::time::timeout(TIMEOUT, tv.wait_for(|r| r.voice_ends == [-1]))
        .await
        .expect("recorded");
    assert!(record.keys.is_empty(), "no key press");
    assert_eq!(record.voice_begins[0].session_id, -1);
    assert_eq!(record.voice_audio, vec![3; 400]);
}

#[tokio::test]
async fn a_push_to_talk_the_tv_cannot_start_is_rejected_and_the_connection_stays() {
    let tv = SimulatedTv::start(TvConfig {
        push_to_talk_starts: false,
        ..TvConfig::default()
    })
    .await;
    let session = connect_for_voice(&tv, true).await;
    let mut events = session.events();
    let start = VoiceStart {
        trigger: VoiceTrigger::PushToTalk,
        ..VoiceStart::default()
    };
    let id = session.start_voice_with(start).await.expect("sent");
    assert_eq!(
        next_voice_event(&mut events).await,
        VoiceEvent::Rejected { session: id }
    );
    let home = "HOME".parse::<KeyCode>().expect("key");
    session
        .key(home, Direction::Short)
        .await
        .expect("still open");
    tokio::time::timeout(TIMEOUT, tv.wait_for(|r| r.keys.len() == 1))
        .await
        .expect("the key arrives");
    assert_eq!(tv.record().errors, [8]);
    // A key start still works.
    session.start_voice(TIMEOUT).await.expect("begins");
}

#[tokio::test]
async fn push_to_talk_is_not_granted_by_a_tv_without_it() {
    let tv = SimulatedTv::start(TvConfig {
        features: fake_tv::TV_FEATURES & !(1 << 4),
        ..TvConfig::default()
    })
    .await;
    let session = connect_for_voice(&tv, true).await;
    assert!(!session.info().active.contains(Features::PTT_ASSISTANT));
    let start = VoiceStart {
        trigger: VoiceTrigger::PushToTalk,
        ..VoiceStart::default()
    };
    let refused = session.start_voice_with(start).await;
    assert!(
        matches!(refused, Err(Error::PushToTalkNotGranted)),
        "{refused:?}"
    );
    assert!(tv.record().voice_begins.is_empty());
}

// --- Volume -------------------------------------------------------------------------------

/// The TV's own speakers at 10 of 0 to 15, variable.
fn speakers() -> Volume {
    Volume {
        level: Some(10),
        max: Some(15),
        muted: Some(false),
        min: Some(0),
        control: VolumeControl::Variable,
        device_id: Some(4),
        device_type: 2,
        device_name: "Speaker".to_owned(),
    }
}

/// Waits until the session's volume satisfies `wanted` and returns it.
async fn volume_where(session: &Session, wanted: impl Fn(&Volume) -> bool) -> Volume {
    let mut state = session.state();
    let state = tokio::time::timeout(
        TIMEOUT,
        state.wait_for(|s| s.volume.as_ref().is_some_and(&wanted)),
    )
    .await
    .expect("in time")
    .expect("open");
    state.volume.clone().expect("a volume")
}

#[tokio::test]
async fn the_full_volume_state_is_reported_when_the_session_starts() {
    let tv = SimulatedTv::start(TvConfig::default()).await;
    tv.set_volume(speakers());
    let session = connect(&tv, &identity()).await.expect("connects");
    let volume = volume_where(&session, |_| true).await;
    assert_eq!(volume, speakers());
}

#[tokio::test]
async fn a_volume_level_and_mute_set_by_the_client_are_applied_and_reported() {
    let tv = SimulatedTv::start(TvConfig::default()).await;
    tv.set_volume(speakers());
    let session = connect(&tv, &identity()).await.expect("connects");
    volume_where(&session, |_| true).await;

    session.set_volume(Some(3), None).await.expect("sent");
    let volume = volume_where(&session, |v| v.level == Some(3)).await;
    assert_eq!(volume.muted, Some(false));
    session.set_volume(None, Some(true)).await.expect("sent");
    let volume = volume_where(&session, |v| v.muted == Some(true)).await;
    assert_eq!(volume.level, Some(3));
    session
        .set_volume(Some(12), Some(false))
        .await
        .expect("sent");
    volume_where(&session, |v| v.level == Some(12) && v.muted == Some(false)).await;

    assert_eq!(
        tv.record().volume_requests,
        [
            VolumeRequest::Set {
                device_id: Some(4),
                level: Some(3),
                muted: None
            },
            VolumeRequest::Set {
                device_id: Some(4),
                level: None,
                muted: Some(true)
            },
            VolumeRequest::Set {
                device_id: Some(4),
                level: Some(12),
                muted: Some(false)
            },
        ]
    );
}

#[tokio::test]
async fn volume_steps_and_mute_toggles_are_applied_and_reported() {
    let tv = SimulatedTv::start(TvConfig::default()).await;
    tv.set_volume(speakers());
    let session = connect(&tv, &identity()).await.expect("connects");
    volume_where(&session, |_| true).await;
    // Through a handle, as the driver's device task sends.
    let requests = session.requests();

    requests
        .adjust_volume(VolumeAdjustment::Raise)
        .await
        .expect("sent");
    volume_where(&session, |v| v.level == Some(11)).await;
    for _ in 0..2 {
        requests
            .adjust_volume(VolumeAdjustment::Lower)
            .await
            .expect("sent");
    }
    volume_where(&session, |v| v.level == Some(9)).await;
    requests
        .adjust_volume(VolumeAdjustment::ToggleMute)
        .await
        .expect("sent");
    let volume = volume_where(&session, |v| v.muted == Some(true)).await;
    assert_eq!(volume.level, Some(9));
    let adjustments: Vec<i32> = tv
        .record()
        .volume_requests
        .iter()
        .map(|r| match r {
            VolumeRequest::Adjust {
                device_id: Some(4),
                adjustment,
            } => *adjustment,
            other => panic!("not an adjustment of device 4: {other:?}"),
        })
        .collect();
    assert_eq!(adjustments, [0, 1, 1, 2]);
}

#[tokio::test]
async fn after_the_output_device_changed_requests_name_the_new_one() {
    let tv = SimulatedTv::start(TvConfig::default()).await;
    tv.set_volume(speakers());
    let session = connect(&tv, &identity()).await.expect("connects");
    volume_where(&session, |_| true).await;
    let receiver = Volume {
        level: Some(20),
        max: Some(100),
        device_id: Some(9),
        device_type: 10,
        device_name: "AV receiver".to_owned(),
        ..speakers()
    };
    tv.set_volume(receiver);
    volume_where(&session, |v| v.device_id == Some(9)).await;

    session.set_volume(Some(30), None).await.expect("sent");
    volume_where(&session, |v| v.level == Some(30)).await;
    assert_eq!(
        tv.record().volume_requests,
        [VolumeRequest::Set {
            device_id: Some(9),
            level: Some(30),
            muted: None
        }]
    );
}

#[tokio::test]
async fn volume_requests_before_the_tv_reported_its_volume_are_refused() {
    let tv = SimulatedTv::start(TvConfig::default()).await;
    let session = connect(&tv, &identity()).await.expect("connects");
    let refused = session.adjust_volume(VolumeAdjustment::Raise).await;
    assert!(matches!(refused, Err(Error::NoVolumeState)), "{refused:?}");
    assert_eq!(
        refused.expect_err("refused").kind(),
        ErrorKind::InvalidRequest
    );
    // The session stays usable.
    tv.set_volume(speakers());
    volume_where(&session, |_| true).await;
    session.set_volume(Some(1), None).await.expect("sent");
    volume_where(&session, |v| v.level == Some(1)).await;
}

#[tokio::test]
async fn a_tv_without_the_volume_feature_gets_no_volume_request() {
    let tv = SimulatedTv::start(TvConfig {
        features: fake_tv::TV_FEATURES & !(1 << 6),
        ..TvConfig::default()
    })
    .await;
    tv.set_volume(speakers());
    let session = connect(&tv, &identity()).await.expect("connects");
    assert!(!session.info().active.contains(Features::VOLUME));
    let refused = session.set_volume(Some(3), None).await;
    assert!(
        matches!(refused, Err(Error::VolumeNotGranted)),
        "{refused:?}"
    );
    assert!(tv.record().volume_requests.is_empty());
}

// --- Text input ---------------------------------------------------------------------------

/// A search field with the action search (3) and the text `text` with id 5.
fn search_field(text: &str) -> TextField {
    TextField {
        editor_id: 7,
        input_type: 0x1,
        ime_options: 3,
        hint: "Search".to_owned(),
        text: Some(FieldText {
            id: 5,
            text: text.to_owned(),
            ..FieldText::default()
        }),
        ..TextField::default()
    }
}

/// Waits until what the session knows about text input satisfies `wanted` and returns it.
async fn text_where(session: &Session, wanted: impl Fn(&TextInput) -> bool) -> TextInput {
    let mut text = session.text_input();
    let text = tokio::time::timeout(TIMEOUT, text.wait_for(wanted))
        .await
        .expect("in time")
        .expect("open");
    text.clone()
}

/// The text of the focused field the session knows.
fn field_text(input: &TextInput) -> Option<&FieldText> {
    input.field.as_ref().and_then(|field| field.text.as_ref())
}

#[tokio::test]
async fn a_focused_field_is_reported_with_its_text_and_the_keyboard() {
    let tv = SimulatedTv::start(TvConfig::default()).await;
    tv.set_app("com.example.app");
    let session = connect(&tv, &identity()).await.expect("connects");
    tv.focus_field(search_field("ab"));
    let input = text_where(&session, |t| t.field.is_some() && t.keyboard).await;
    let field = input.field.expect("a field");
    assert_eq!(
        (field.editor_id, field.hint.as_str(), field.action()),
        (7, "Search", Some(3))
    );
    // The field belongs to the app in the foreground, which stays reported.
    assert_eq!(field.package, "com.example.app");
    let text = field.text.expect("a text");
    assert_eq!(
        (text.id, text.text.as_str(), text.selection_end),
        (5, "ab", 2)
    );
    assert_eq!(session.state().borrow().current_app, "com.example.app");

    tv.clear_focus();
    text_where(&session, |t| t.field.is_none() && !t.keyboard).await;
    assert_eq!(session.state().borrow().current_app, "com.example.app");
}

#[tokio::test]
async fn set_text_is_applied_and_reported_as_the_client_s_edit_in_utf16_positions() {
    let tv = SimulatedTv::start(TvConfig::default()).await;
    let session = connect(&tv, &identity()).await.expect("connects");
    let other = connect(&tv, &identity()).await.expect("connects");
    tv.focus_field(search_field(""));
    text_where(&session, |t| t.field.is_some()).await;

    session.set_text("héllo 😀").await.expect("sent");
    let input = text_where(&session, |t| {
        field_text(t).is_some_and(|text| text.text == "héllo 😀")
    })
    .await;
    let text = field_text(&input).expect("a text");
    // The cursor after the emoji, which counts 2.
    assert_eq!((text.id, text.predicted, text.selection_end), (6, true, 8));
    // Another client sees the change as not its own.
    let seen = text_where(&other, |t| field_text(t).is_some_and(|t| t.id == 6)).await;
    assert!(!field_text(&seen).expect("a text").predicted);

    session.set_text("x").await.expect("sent");
    text_where(&session, |t| field_text(t).is_some_and(|t| t.text == "x")).await;
    assert_eq!(tv.field_text().as_deref(), Some("x"));
    let edits: Vec<BatchEdit> = tv.record().batch_edits;
    assert_eq!(
        edits,
        [
            BatchEdit {
                editor_id: 7,
                text_id: 5,
                edits: vec![TextEdit::Replace {
                    start: 0,
                    end: 0,
                    text: "héllo 😀".to_owned()
                }],
                applied: true
            },
            BatchEdit {
                editor_id: 7,
                text_id: 6,
                edits: vec![TextEdit::Replace {
                    start: 0,
                    end: 8,
                    text: "x".to_owned()
                }],
                applied: true
            },
        ]
    );
}

#[tokio::test]
async fn a_text_typed_on_the_tv_is_the_text_the_next_edit_replaces() {
    let tv = SimulatedTv::start(TvConfig::default()).await;
    let session = connect(&tv, &identity()).await.expect("connects");
    tv.focus_field(search_field("ab"));
    text_where(&session, |t| t.field.is_some()).await;
    tv.set_field_text("abcd");
    let input = text_where(&session, |t| {
        field_text(t).is_some_and(|t| t.text == "abcd")
    })
    .await;
    assert!(!field_text(&input).expect("a text").predicted);
    session.set_text("z").await.expect("sent");
    text_where(&session, |t| field_text(t).is_some_and(|t| t.text == "z")).await;
    let record = tv.record();
    assert_eq!(
        record
            .batch_edits
            .last()
            .map(|b| (b.text_id, b.edits.clone())),
        Some((
            6,
            vec![TextEdit::Replace {
                start: 0,
                end: 4,
                text: "z".to_owned()
            }]
        ))
    );
}

#[tokio::test]
async fn the_editor_action_input_method_keys_and_the_keyboard_reach_the_tv() {
    let tv = SimulatedTv::start(TvConfig::default()).await;
    let session = connect(&tv, &identity()).await.expect("connects");
    tv.focus_field(search_field(""));
    text_where(&session, |t| t.field.is_some() && t.keyboard).await;

    for key in [RemoteKeyCode::KeycodeH, RemoteKeyCode::KeycodeI] {
        session.ime_key(KeyCode::from(key)).await.expect("sent");
    }
    let input = text_where(&session, |t| field_text(t).is_some_and(|t| t.text == "hi")).await;
    assert!(!field_text(&input).expect("a text").predicted);
    session.editor_action().await.expect("sent");
    session.show_keyboard(false).await.expect("sent");
    text_where(&session, |t| !t.keyboard).await;
    let record = tokio::time::timeout(TIMEOUT, tv.wait_for(|r| !r.editor_actions.is_empty()))
        .await
        .expect("in time");
    assert_eq!(record.editor_actions, [3]);
    assert_eq!(
        record.ime_keys,
        [
            RemoteKeyCode::KeycodeH as i32,
            RemoteKeyCode::KeycodeI as i32
        ]
    );
    assert_eq!(record.keyboard_requests, [false]);
    assert!(!tv.keyboard_shown());
}

#[tokio::test]
async fn text_requests_without_a_field_or_without_text_input_are_refused() {
    let tv = SimulatedTv::start(TvConfig::default()).await;
    let session = connect(&tv, &identity()).await.expect("connects");
    let refused = session.set_text("abc").await;
    assert!(matches!(refused, Err(Error::NoTextField)), "{refused:?}");
    let refused = session.editor_action().await;
    assert!(matches!(refused, Err(Error::NoTextField)), "{refused:?}");

    let without_ime = Session::connect(
        tv.address(),
        tv.remote_port(),
        &identity(),
        Options {
            ime: false,
            timeout: TIMEOUT,
            ..Options::default()
        },
    )
    .await
    .expect("connects");
    tv.focus_field(search_field(""));
    text_where(&session, |t| t.field.is_some()).await;
    let refused = without_ime.set_text("abc").await;
    assert!(matches!(refused, Err(Error::ImeNotGranted)), "{refused:?}");
    assert_eq!(
        refused.expect_err("refused").kind(),
        ErrorKind::InvalidRequest
    );
    assert!(tv.record().batch_edits.is_empty());
}

#[tokio::test]
async fn text_typed_blind_is_typed_and_a_key_from_elsewhere_is_told() {
    let tv = SimulatedTv::start(TvConfig::default()).await;
    let session = connect(&tv, &identity()).await.expect("connects");
    let other = connect(&tv, &identity()).await.expect("connects");
    let mut events = session.events();
    let mut other_events = other.events();
    // No field is known: the TV types the text as key events.
    session.type_text("ab").await.expect("sent");
    session.type_text("c").await.expect("sent");
    session
        .ime_key(KeyCode::from(RemoteKeyCode::KeycodeDel))
        .await
        .expect("sent");
    let record = tokio::time::timeout(TIMEOUT, tv.wait_for(|r| r.ime_keys.len() == 1))
        .await
        .expect("in time");
    assert_eq!(record.typed_blind, "ab");
    assert!(
        record
            .batch_edits
            .iter()
            .all(|b| b.editor_id == 0 && b.applied)
    );

    tv.key_from_elsewhere();
    let event = tokio::time::timeout(TIMEOUT, events.recv())
        .await
        .expect("in time")
        .expect("an event");
    assert_eq!(event, Event::ExternalKey);
    // Only a client that typed blind is told.
    other
        .key(KeyCode::from(RemoteKeyCode::KeycodeHome), Direction::Short)
        .await
        .expect("sent");
    tokio::time::timeout(TIMEOUT, tv.wait_for(|r| r.keys.len() == 1))
        .await
        .expect("in time");
    assert!(other_events.try_recv().is_err());
}
