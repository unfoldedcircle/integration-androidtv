//! Google Cast media information, seek and volume with the SDK's test client `TestRemote` and a simulated
//! TV that offers the remote service and Google Cast over TLS (task 7.2 of the change
//! cast-media-info). Each case is checked against the attributes and results the Remote gets.
//!
//! The media image is shown through the SDK's artwork (design D11 of the change cast-media-info,
//! D8 of the change app-metadata): a local HTTP test server stands for the image servers that
//! Google Cast names (tasks 6.5, 7.2 and 7.3 of the change cast-media-info).
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

mod support;

use std::path::Path;
use std::time::Duration;

use androidtv_remote::keycode::Direction;
use fake_tv::{CastApp, CastMedia, CastMetadata, CastVolume, SimulatedCast, SimulatedTv, TvConfig};
use google_cast::MEDIA_INTERVAL;
use intg_androidtv::apps::Apps;
use intg_androidtv::device::network::TvNetwork;
use intg_androidtv::device::registry::Devices;
use intg_androidtv::entities::MediaPlayers;
use intg_androidtv::entities::present::ANDROID_TV;
use intg_androidtv::profiles::Profiles;
use intg_androidtv::store::{Options, Tv, TvStore};
use serde_json::{Value, json};
use support::devices::{Driver, SILENCE, identity, pass};
use support::http::{Answer, FakeHttp, PNG};
use support::{CapturedLog, TestDir};
use ucr_integration_testing::TestRemote;

/// How long a test waits for something that happens soon.
const SOON: Duration = Duration::from_secs(5);

const YOUTUBE: &str = "com.google.android.youtube.tv";

/// A driver with the shipped profiles and app tables, following a store with one TV.
struct Running {
    driver: Driver,
    devices: Devices,
    id: String,
    _store: TvStore,
    _dir: TestDir,
}

impl Running {
    /// The driver for `record`, with the ports of the simulated TV and of Google Cast.
    async fn with(record: Tv, tv: &SimulatedTv, cast_port: u16) -> Self {
        let dir = TestDir::new();
        let (store, _) = TvStore::open(dir.path()).await.expect("a store");
        let id = record.id().to_owned();
        store.devices().replace(vec![record]).await.expect("stored");
        let config = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../config");
        let driver = Driver::start().await;
        let hooks = MediaPlayers::new(Profiles::load(&config), Apps::load(&config))
            .with_artwork(driver.handle.artwork());
        let network = TvNetwork::new(driver.handle.discovery())
            .with_ports(tv.remote_port(), tv.pairing_port())
            .with_cast_port(cast_port);
        let devices = Devices::start(driver.handle.clone(), store.clone(), hooks, network);
        Self {
            driver,
            devices,
            id,
            _store: store,
            _dir: dir,
        }
    }

    async fn stop(self) {
        self.devices.stop().await;
        self.driver.stop().await;
    }
}

/// The record of the simulated TV with the options `options` makes.
fn record(tv: &SimulatedTv, options: impl FnOnce(&mut Options)) -> Tv {
    let mut record = Tv::new(tv.device_id());
    record.set_name("Living room");
    record.set_address(tv.address());
    record.set_identity(Some(identity()));
    record.options_mut().cast_media_info = true;
    options(record.options_mut());
    record
}

/// A video with a title, an artist, an album and the image at `image`, at 42 s of 600.5 s.
fn video(state: &str, image: &str) -> CastMedia {
    CastMedia {
        player_state: state.to_owned(),
        current_time: Some(42.0),
        playback_rate: Some(1.0),
        duration: Some(600.5),
        media_session_id: 1,
        metadata: Some(CastMetadata {
            metadata_type: Some(1),
            title: Some("Clip".to_owned()),
            artist: Some("Channel".to_owned()),
            album_name: Some("Series".to_owned()),
            images: vec![image.to_owned()],
        }),
    }
}

/// A TV that plays a YouTube video through Google Cast, its driver and a subscribed Remote, once
/// the Remote sees the video, and the server of the video's image.
struct Casting {
    tv: SimulatedTv,
    running: Running,
    remote: TestRemote,
    images: FakeHttp,
}

impl Casting {
    async fn start(options: impl FnOnce(&mut Options), volume: CastVolume) -> Self {
        let images = FakeHttp::start().await;
        images.answer("/thumb.png", Answer::png(PNG));
        let image = format!("{}/thumb.png?token=secret", images.url());
        Self::showing(options, volume, images, &image).await
    }

    /// The video with its image at `image`, served by `images`.
    async fn showing(
        options: impl FnOnce(&mut Options),
        volume: CastVolume,
        images: FakeHttp,
        image: &str,
    ) -> Self {
        // The artwork's downloads need the provider the driver installs in `main` (ADR 0006).
        let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
        let tv = SimulatedTv::start(TvConfig {
            cast: true,
            ..TvConfig::default()
        })
        .await;
        tv.set_app(YOUTUBE);
        let cast = tv.cast().expect("Google Cast");
        cast.set_volume(volume);
        cast.set_app(Some(CastApp::new("233637DE", "YouTube", "s1")));
        cast.set_media(Some(video("PLAYING", image)));
        let port = tv.cast_port().expect("a Cast port");
        let running = Running::with(record(&tv, options), &tv, port).await;
        let mut remote = TestRemote::connect(running.driver.addr)
            .await
            .expect("connect");
        let id = running.id.clone();
        subscribe(&mut remote, &id).await;
        wait_attributes(&mut remote, &id, |a| a["media_title"] == "Clip").await;
        changes(&mut remote).await;
        Self {
            tv,
            running,
            remote,
            images,
        }
    }

    /// Waits until the Remote gets `expected` from the driver for `media_image_url`.
    async fn shows(&mut self, expected: &[u8]) {
        let mut served = Vec::new();
        for _ in 0..250 {
            let id = self.running.id.clone();
            let attributes = attributes(&mut self.remote, &id).await;
            if let Some(url) = attributes["media_image_url"].as_str() {
                assert!(
                    url.contains("/artwork/"),
                    "an artwork URL of the driver: {url}"
                );
                let response = reqwest::get(url).await.expect("served");
                served = response.bytes().await.expect("the image").to_vec();
                if served == expected {
                    return;
                }
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!("another image: {} bytes", served.len());
    }

    fn cast(&self) -> &SimulatedCast {
        self.tv.cast().expect("Google Cast")
    }

    async fn attributes_where(&mut self, condition: impl Fn(&Value) -> bool) -> Value {
        let id = self.running.id.clone();
        wait_attributes(&mut self.remote, &id, condition).await
    }

    async fn command(&mut self, cmd: &str, params: Option<Value>) -> i64 {
        let id = self.running.id.clone();
        command(&mut self.remote, &id, cmd, params).await
    }

    async fn stop(self) {
        self.running.stop().await;
    }
}

/// Subscribes to the media player: the TV is used and connected.
async fn subscribe(remote: &mut TestRemote, id: &str) {
    for _ in 0..100 {
        let response = remote
            .request("subscribe_events", Some(json!({ "entity_ids": [id] })))
            .await
            .expect("subscribed");
        if response["code"] == 200 {
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("the media player {id} is not there");
}

/// The attributes of the media player now.
async fn attributes(remote: &mut TestRemote, id: &str) -> Value {
    let response = remote
        .request("get_entity_states", None)
        .await
        .expect("states");
    response["msg_data"]
        .as_array()
        .expect("a list")
        .iter()
        .find(|entity| entity["entity_id"] == id)
        .map(|entity| entity["attributes"].clone())
        .unwrap_or_default()
}

/// Waits until the attributes of the media player satisfy `condition`.
async fn wait_attributes(
    remote: &mut TestRemote,
    id: &str,
    condition: impl Fn(&Value) -> bool,
) -> Value {
    for _ in 0..250 {
        let now = attributes(remote, id).await;
        if condition(&now) {
            return now;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("attributes: {:?}", attributes(remote, id).await);
}

/// The attributes of the `entity_change` events until the driver is silent.
async fn changes(remote: &mut TestRemote) -> Vec<Value> {
    let mut changes = Vec::new();
    while let Ok(message) = tokio::time::timeout(SILENCE, remote.next_message()).await {
        let message = message.expect("a message");
        if message["msg"] == "entity_change" {
            changes.push(message["msg_data"]["attributes"].clone());
        }
    }
    changes
}

/// Sends a command to the media player; the status of the response.
async fn command(remote: &mut TestRemote, id: &str, cmd: &str, params: Option<Value>) -> i64 {
    let mut data = json!({ "entity_type": "media_player", "entity_id": id, "cmd_id": cmd });
    if let Some(params) = params {
        data["params"] = params;
    }
    let response = remote
        .request("entity_command", Some(data))
        .await
        .expect("a response");
    response["code"].as_i64().unwrap_or_default()
}

#[tokio::test]
async fn the_remote_gets_the_media_information_of_google_cast() {
    let mut casting = Casting::start(|_| {}, CastVolume::default()).await;
    let shown = casting.attributes_where(|a| a["state"] == "PLAYING").await;
    assert_eq!(shown["media_title"], "Clip");
    assert_eq!(shown["media_artist"], "Channel");
    assert_eq!(shown["media_album"], "Series");
    assert_eq!(shown["media_type"], "movie");
    assert_eq!(shown["media_duration"], 600);
    assert_eq!(shown["media_position"], 42);
    assert!(
        shown["media_position_updated_at"].is_string(),
        "the time of the position: {shown}"
    );
    // The image comes from the server Google Cast names, served by the driver; its address is
    // not passed on.
    casting.shows(PNG).await;
    let requests = casting.images.requests_to("/thumb.png");
    assert_eq!(requests[0].query.as_deref(), Some("token=secret"));
    assert_eq!(requests[0].header("authorization"), None, "no header");
    casting.stop().await;
}

#[tokio::test]
async fn an_image_server_that_does_not_answer_shows_the_android_tv_image() {
    // A port nobody listens on.
    let closed = std::net::TcpListener::bind("127.0.0.1:0").expect("a port");
    let image = format!(
        "http://{}/thumb.png",
        closed.local_addr().expect("an address")
    );
    drop(closed);
    let images = FakeHttp::start().await;
    let mut casting = Casting::showing(|_| {}, CastVolume::default(), images, &image).await;
    casting.shows(ANDROID_TV).await;
    casting.stop().await;
}

/// Tasks 7.2 and 7.3 of the change cast-media-info: a Plex image is asked at the size of the
/// SDK's built-in rule, with its token, and at its original address when the server refuses that
/// size; the token is in no log line.
#[tokio::test]
async fn a_plex_image_is_asked_at_the_size_of_the_sdk_and_its_token_stays_out_of_the_log() {
    let log = CapturedLog::start();
    let images = FakeHttp::start().await;
    images.answer("/photo/:/transcode", Answer::png(PNG));
    let query = |size: &str| format!("{size}&url=%2Flibrary%2Fthumb&X-Plex-Token=plex-secret-1");
    let image = format!(
        "{}/photo/:/transcode?{}",
        images.url(),
        query("width=1920&height=1080")
    );
    let mut casting = Casting::showing(|_| {}, CastVolume::default(), images, &image).await;
    casting.shows(PNG).await;
    let asked: Vec<String> = casting
        .images
        .requests()
        .iter()
        .map(|r| r.target())
        .collect();
    assert_eq!(
        asked,
        [format!(
            "/photo/:/transcode?{}",
            query("width=480&height=270")
        )]
    );
    // A server that refuses the size: the original address.
    let refused = format!("/photo/:/transcode?{}", query("width=480&height=480"));
    casting.images.answer(&refused, Answer::Status(500));
    let original = format!(
        "{}/photo/:/transcode?{}",
        casting.images.url(),
        query("width=1000&height=1000")
    );
    casting
        .cast()
        .change_media(|media| media.metadata.as_mut().expect("metadata").images = vec![original]);
    let id = casting.running.id.clone();
    let before = attributes(&mut casting.remote, &id).await["media_image_url"].clone();
    casting
        .attributes_where(|a| a["media_image_url"].is_string() && a["media_image_url"] != before)
        .await;
    casting.shows(PNG).await;
    let asked: Vec<String> = casting
        .images
        .requests()
        .iter()
        .map(|r| r.target())
        .collect();
    assert_eq!(
        asked[1..],
        [
            refused,
            format!("/photo/:/transcode?{}", query("width=1000&height=1000"))
        ]
    );
    casting.stop().await;
    let text = log.text();
    assert!(
        text.contains("TRACE") || text.contains("DEBUG"),
        "the log is captured"
    );
    assert!(
        !text.contains("plex-secret-1"),
        "the token in the log:\n{text}"
    );
}

#[tokio::test]
async fn a_pause_is_reported_with_its_position_at_once() {
    let mut casting = Casting::start(|_| {}, CastVolume::default()).await;
    casting.cast().change_media(|media| {
        media.player_state = "PAUSED".to_owned();
        media.current_time = Some(44.5);
    });
    let paused = casting.attributes_where(|a| a["state"] == "PAUSED").await;
    assert_eq!(paused["media_position"], 44);
    casting.stop().await;
}

/// #324: after a seek YouTube plays at speed 0 until the video has loaded. The Remote counts on only
/// while the state is `PLAYING`, so it waits as the TV does.
#[tokio::test]
async fn a_video_that_loads_after_a_seek_is_buffering() {
    let mut casting = Casting::start(|_| {}, CastVolume::default()).await;
    casting.cast().change_media(|media| {
        media.current_time = Some(308.1);
        media.playback_rate = Some(0.0);
    });
    let loads = casting
        .attributes_where(|a| a["state"] == "BUFFERING")
        .await;
    assert_eq!(loads["media_position"], 308);
    let since = loads["media_position_updated_at"].clone();
    tokio::time::sleep(Duration::from_millis(20)).await;
    casting
        .cast()
        .change_media(|media| media.playback_rate = Some(1.0));
    let plays = casting.attributes_where(|a| a["state"] == "PLAYING").await;
    assert_eq!(plays["media_position"], 308);
    assert_ne!(
        plays["media_position_updated_at"], since,
        "counted from now on"
    );
    casting.stop().await;
}

/// #149: YouTube does not tell that the user left a video with the back button.
#[tokio::test]
async fn a_video_the_user_left_is_gone_without_a_report() {
    let mut casting = Casting::start(|_| {}, CastVolume::default()).await;
    casting
        .cast()
        .change_media_silently(|media| media.player_state = "IDLE".to_owned());
    tokio::time::sleep(Duration::from_millis(100)).await;
    let before = casting.attributes_where(|_| true).await;
    assert_eq!(before["media_title"], "Clip", "not told");
    pass(MEDIA_INTERVAL).await;
    let after = casting.attributes_where(|a| a["state"] == "ON").await;
    assert_eq!(after["media_title"], "YouTube");
    for cleared in ["media_artist", "media_album"] {
        assert_eq!(after[cleared].as_str().unwrap_or_default(), "", "{cleared}");
    }
    casting.stop().await;
}

#[tokio::test]
async fn another_app_shows_itself_and_a_late_status_of_the_session_changes_nothing() {
    let mut casting = Casting::start(|_| {}, CastVolume::default()).await;
    // Later than the 3 s in which an app that comes to the foreground takes the session over.
    pass(Duration::from_secs(4)).await;
    casting.tv.set_app("com.netflix.ninja");
    let netflix = casting
        .attributes_where(|a| a["media_title"] == "Netflix")
        .await;
    assert_eq!(netflix["state"], "PLAYING");
    for media in [
        "media_artist",
        "media_album",
        "media_position",
        "media_duration",
    ] {
        assert!(netflix[media].is_null(), "{media}: {netflix}");
    }
    changes(&mut casting.remote).await;
    // The session of the app before still reports.
    casting
        .cast()
        .change_media(|media| media.current_time = Some(300.0));
    assert!(changes(&mut casting.remote).await.is_empty());
    // Back to the app: its session shows again.
    casting.tv.set_app(YOUTUBE);
    let back = casting
        .attributes_where(|a| a["media_title"] == "Clip")
        .await;
    assert_eq!(back["media_position"], 300);
    casting.stop().await;
}

#[tokio::test]
async fn a_seek_while_paused_keeps_the_pause_and_reports_the_position_at_once() {
    let mut casting = Casting::start(|_| {}, CastVolume::default()).await;
    casting
        .cast()
        .change_media(|media| media.player_state = "PAUSED".to_owned());
    casting.attributes_where(|a| a["state"] == "PAUSED").await;
    let status = casting
        .command("seek", Some(json!({ "media_position": 600 })))
        .await;
    assert_eq!(status, 200);
    assert_eq!(casting.cast().record().seeks, [600.0]);
    let sought = casting
        .attributes_where(|a| a["media_position"] == 600)
        .await;
    assert_eq!(sought["state"], "PAUSED");
    // A refused seek.
    casting.cast().refuse_next("INVALID_REQUEST");
    let refused = casting
        .command("seek", Some(json!({ "media_position": 30 })))
        .await;
    assert_eq!(refused, 500);
    casting.stop().await;
}

#[tokio::test]
async fn volume_steps_through_google_cast_add_up() {
    let options = |options: &mut Options| {
        options.cast_volume = true;
        options.set_volume_step(5);
    };
    let volume = CastVolume {
        level: Some(0.4),
        ..CastVolume::default()
    };
    let mut casting = Casting::start(options, volume).await;
    casting.attributes_where(|a| a["volume"] == 40).await;
    assert_eq!(casting.command("volume_up", None).await, 200);
    assert_eq!(casting.command("volume_up", None).await, 200);
    assert_eq!(casting.cast().record().levels, [0.45, 0.5]);
    casting.attributes_where(|a| a["volume"] == 50).await;
    // `volume` sets the level.
    assert_eq!(
        casting
            .command("volume", Some(json!({ "volume": 30 })))
            .await,
        200
    );
    casting.attributes_where(|a| a["volume"] == 30).await;
    // Mute toggle follows what Google Cast reports.
    assert_eq!(casting.command("mute_toggle", None).await, 200);
    assert_eq!(casting.cast().record().mutes, [true]);
    casting.attributes_where(|a| a["muted"] == true).await;
    assert!(casting.tv.record().keys.is_empty(), "no key");
    casting.stop().await;
}

#[tokio::test]
async fn a_fixed_volume_is_changed_with_the_keys() {
    let volume = CastVolume {
        control_type: Some("fixed".to_owned()),
        ..CastVolume::default()
    };
    let mut casting = Casting::start(|options| options.cast_volume = true, volume).await;
    assert_eq!(casting.command("volume_up", None).await, 200);
    tokio::time::timeout(SOON, casting.tv.wait_for(|r| r.keys.len() == 1))
        .await
        .expect("the key");
    let key = casting.tv.record().keys[0];
    assert_eq!((key.key_code, key.direction), (24, Direction::Short as i32));
    assert_eq!(
        casting
            .command("volume", Some(json!({ "volume": 30 })))
            .await,
        503
    );
    assert!(casting.cast().record().levels.is_empty());
    casting.stop().await;
}

#[tokio::test]
async fn a_closed_receiver_that_refuses_new_connections_is_cleared() {
    let mut casting = Casting::start(|_| {}, CastVolume::default()).await;
    casting.cast().refuse_connections(true);
    casting.cast().close_connections();
    let cleared = casting
        .attributes_where(|a| a["media_title"] == "YouTube")
        .await;
    assert!(cleared["media_artist"].is_null(), "{cleared}");
    assert_eq!(cleared["state"], "PLAYING");
    casting.stop().await;
}

#[tokio::test]
async fn a_tv_with_the_option_but_without_google_cast_works_with_keys() {
    let tv = SimulatedTv::start(TvConfig::default()).await;
    // A port nobody listens on.
    let closed = std::net::TcpListener::bind("127.0.0.1:0").expect("a port");
    let port = closed.local_addr().expect("an address").port();
    drop(closed);
    let running = Running::with(record(&tv, |_| {}), &tv, port).await;
    let id = running.id.clone();
    let mut remote = TestRemote::connect(running.driver.addr)
        .await
        .expect("connect");
    subscribe(&mut remote, &id).await;
    wait_attributes(&mut remote, &id, |a| a["state"] == "ON").await;
    assert_eq!(command(&mut remote, &id, "home", None).await, 200);
    tokio::time::timeout(SOON, tv.wait_for(|r| r.keys.len() == 1))
        .await
        .expect("the key");
    assert_eq!(attributes(&mut remote, &id).await["state"], "ON");
    running.stop().await;
}
