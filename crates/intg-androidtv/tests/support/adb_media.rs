//! The media player of a TV with ADB for the tests of what plays: the driver with its media players
//! and kept images, a scripted TV with a fake Google Cast, the simulated ADB device with its helper
//! program, and the SDK's test client.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use std::time::Duration;

use fake_tv::adb::SimulatedAdb;
use fake_tv::adb::helper::{HelperApp, HelperConfig, HelperImage, HelperPlayback, HelperSession};
use google_cast::api::{App, CastState, Media, MediaStatus, Metadata, PlayerState, ReceiverStatus};
use intg_androidtv::apps::Apps;
use intg_androidtv::device::registry::Devices;
use intg_androidtv::entities::MediaPlayers;
use intg_androidtv::profiles::Profiles;
use intg_androidtv::store::{Tv, TvStore};
use serde_json::{Value, json};
use tokio::time::Instant;
use ucr_integration_testing::TestRemote;

use super::adb::{A, TV, adb_tv, allowing, front_of, has_inputs, helper, shows_input};
use super::devices::{AdbAnswer, Answer, Driver, SILENCE, ScriptedNetwork};
use super::{TestDir, png};

pub const SECOND: Duration = Duration::from_secs(1);

pub const MUSIC: &str = "com.example.music";
pub const VIDEO: &str = "com.example.video";
pub const PLAIN: &str = "com.example.plain";
pub const LARGE: &str = "com.example.large";
/// The app of the TV set that shows its inputs.
pub const TV_APP: &str = "com.example.tvinput";

pub const RED: [u8; 3] = [200, 0, 0];
pub const BANNER: [u8; 3] = [0, 200, 0];
pub const ICON: [u8; 3] = [200, 200, 0];

/// The apps of the TV set: `Music` with a banner, `Video` with an icon only, `Plain` with neither,
/// `Large` with a banner that is too large, and the TV's own app for its inputs.
pub fn apps() -> Vec<HelperApp> {
    let app = |package: &str, name: &str| HelperApp::new(package, &format!("{package}.Main"), name);
    vec![
        HelperApp {
            banner: Some(HelperImage::png(1, 1, png(BANNER))),
            icon: Some(HelperImage::png(1, 1, png(ICON))),
            ..app(MUSIC, "Music")
        },
        HelperApp {
            icon: Some(HelperImage::png(1, 1, png(ICON))),
            ..app(VIDEO, "Video")
        },
        app(PLAIN, "Plain"),
        HelperApp {
            banner: Some(HelperImage::png(1, 1, vec![0; 129 * 1024])),
            ..app(LARGE, "Large")
        },
        app(TV_APP, "Inputs"),
    ]
}

/// The helper of the TV set with the app `front` in front and these media sessions.
pub fn playing(front: &str, sessions: Vec<HelperSession>) -> HelperConfig {
    HelperConfig {
        apps: apps(),
        foreground: front_of(front),
        sessions,
        ..helper(&[])
    }
}

/// A song the music app plays, with this cover.
pub fn song(title: &str, cover: Option<[u8; 3]>) -> HelperSession {
    HelperSession {
        title: Some(title.to_owned()),
        artist: Some("An artist".to_owned()),
        album: Some("An album".to_owned()),
        duration: Some(180_000),
        artwork: cover.map(|colour| HelperImage::jpeg(1, 1, png(colour))),
        ..HelperSession::playing("song", MUSIC)
    }
}

/// The same session in Android's state `state` at `position` seconds.
pub fn in_state(session: HelperSession, state: i32, position: i64, speed: f32) -> HelperSession {
    HelperSession {
        playback: Some(HelperPlayback {
            state,
            position: position * 1000,
            updated: 0,
            speed,
        }),
        ..session
    }
}

/// What the fake receiver of Google Cast reports: a session of the app that is in front when it
/// is seen first, with this title if any.
pub fn cast(title: Option<&str>) -> CastState {
    CastState {
        receiver: Some(ReceiverStatus {
            app: Some(App {
                display_name: Some("Cast app".to_owned()),
                session_id: Some("s1".to_owned()),
                transport_id: Some("t1".to_owned()),
                ..App::default()
            }),
            ..ReceiverStatus::default()
        }),
        media: Some(Media {
            transport: "t1".to_owned(),
            session: "s1".to_owned(),
            taken: Instant::now().into_std(),
            status: MediaStatus {
                player_state: Some(PlayerState::Paused),
                current_time: Some(600.0),
                duration: Some(3600.0),
                media_session_id: Some(1),
                metadata: title.map(|title| Metadata {
                    title: Some(title.to_owned()),
                    ..Metadata::default()
                }),
                ..MediaStatus::default()
            },
        }),
    }
}

/// A TV with ADB and the option "Google Cast media information".
pub fn cast_tv() -> Tv {
    let mut record = adb_tv(TV, A);
    record.options_mut().cast_media_info = true;
    record
}

/// The driver with its media players and kept images, one TV at [`A`], its simulated ADB device,
/// and a Remote.
pub struct Player {
    pub driver: Driver,
    pub devices: Devices,
    pub store: TvStore,
    pub net: ScriptedNetwork,
    pub adb: SimulatedAdb,
    pub remote: TestRemote,
    _dirs: [TestDir; 3],
}

impl Player {
    /// The driver with the stored TV `tv`, used by the Remote. Its ADB is a TV set with `helper`
    /// that shows the input `shown`, or none; the Android TV Remote connection reports the app
    /// `app` in front.
    pub async fn start(tv: Tv, helper: HelperConfig, shown: Option<&str>, app: &str) -> Self {
        let net = ScriptedNetwork::default();
        Self::start_with(tv, helper, shown, app, net).await
    }

    pub async fn start_with(
        tv: Tv,
        helper: HelperConfig,
        shown: Option<&str>,
        app: &str,
        net: ScriptedNetwork,
    ) -> Self {
        // The test reads the images with a client that needs the provider the driver installs in
        // `main` (ADR 0006).
        let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
        let adb = SimulatedAdb::start(allowing()).await;
        has_inputs(&adb);
        shows_input(&adb, shown);
        adb.set_helper(helper);
        net.answer(A, Answer::Accept);
        net.scripted_adb().answer(AdbAnswer::Device(adb.port()));
        let dirs = [TestDir::new(), TestDir::new(), TestDir::new()];
        let (store, _) = TvStore::open(dirs[0].path()).await.expect("a store");
        store.devices().replace(vec![tv]).await.expect("stored");
        let driver = Driver::keeping(dirs[1].path()).await;
        let hooks = MediaPlayers::new(Profiles::built_in(), Apps::built_in())
            .with_artwork(driver.handle.artwork());
        let devices = Devices::start_with_data_dir(
            driver.handle.clone(),
            store.clone(),
            hooks,
            net.clone(),
            Some(dirs[2].path().to_path_buf()),
        );
        let remote = TestRemote::connect(driver.addr).await.expect("connect");
        let mut player = Self {
            driver,
            devices,
            store,
            net,
            adb,
            remote,
            _dirs: dirs,
        };
        player.subscribe().await;
        player.report_app(app);
        player
    }

    /// Subscribes to the media player: the TV is used and connected.
    pub async fn subscribe(&mut self) {
        for _ in 0..100 {
            let entities = json!({ "entity_ids": [TV] });
            let response = self.remote.request("subscribe_events", Some(entities));
            if response.await.expect("a response")["code"] == 200 {
                self.net.wait_for(|record| record.open == 1).await;
                return;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!("the media player is not there");
    }

    /// The Android TV Remote connection reports the app in front.
    pub fn report_app(&self, package: &str) {
        let app = package.to_owned();
        self.net.session(0).report(|state| state.current_app = app);
    }

    /// The app `package` comes to the front, as both the Android TV Remote connection and the
    /// helper program tell.
    pub fn show_app(&self, package: &str) {
        self.report_app(package);
        self.adb.change_helper(front_of(package));
    }

    /// The attributes of the media player now; `null` before it is there.
    pub async fn attributes(&mut self) -> Value {
        let response = self.remote.request("get_entity_states", None).await;
        let response = response.expect("states");
        let entities = response["msg_data"].as_array().expect("a list");
        entities
            .iter()
            .find(|entity| entity["entity_id"] == TV)
            .map(|entity| entity["attributes"].clone())
            .unwrap_or_default()
    }

    /// Waits until the attributes of the media player satisfy `condition`.
    pub async fn attributes_where(&mut self, condition: impl Fn(&Value) -> bool) -> Value {
        for _ in 0..500 {
            let now = self.attributes().await;
            if condition(&now) {
                return now;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("attributes: {:?}", self.attributes().await);
    }

    /// Waits until the media player shows the title `title`.
    pub async fn titled(&mut self, title: &str) -> Value {
        self.attributes_where(|a| a["media_title"] == title).await
    }

    /// Waits until the Remote gets `expected` from the driver for `media_image_url`.
    pub async fn shows(&mut self, expected: &[u8]) {
        let mut served = Vec::new();
        for _ in 0..250 {
            let attributes = self.attributes().await;
            if let Some(url) = attributes["media_image_url"].as_str() {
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

    /// Asks the media player to seek to `position` seconds; the status of the response.
    pub async fn seek(&mut self, position: u32) -> i64 {
        let data = json!({
            "entity_type": "media_player",
            "entity_id": TV,
            "cmd_id": "seek",
            "params": { "media_position": position },
        });
        let response = self.remote.request("entity_command", Some(data)).await;
        response.expect("a response")["code"]
            .as_i64()
            .unwrap_or_default()
    }

    /// The changes of the media player the Remote got until the driver was silent.
    pub async fn changes(&mut self) -> Vec<Value> {
        let mut changes = Vec::new();
        while let Ok(message) = tokio::time::timeout(SILENCE, self.remote.next_message()).await {
            let message = message.expect("a message");
            if message["msg"] == "entity_change" && message["msg_data"]["entity_id"] == TV {
                changes.push(message["msg_data"]["attributes"].clone());
            }
        }
        changes
    }

    /// The features of the media player, as the Remote reads them.
    pub async fn features(&mut self) -> Vec<String> {
        let response = self.remote.request("get_available_entities", None).await;
        let response = response.expect("entities");
        let entities = response["msg_data"]["available_entities"].as_array();
        let entity = entities
            .expect("a list")
            .iter()
            .find(|entity| entity["entity_id"] == TV)
            .expect("the media player");
        let features = entity["features"].as_array().expect("features");
        features
            .iter()
            .map(|feature| feature.as_str().unwrap_or_default().to_owned())
            .collect()
    }

    /// Waits until the media player has, or has not, the features ADB adds; all its features then.
    pub async fn features_with_adbs(&mut self, has: bool) -> Vec<String> {
        const ADDED: [&str; 4] = [
            "media_artist",
            "media_album",
            "media_position",
            "media_duration",
        ];
        for _ in 0..250 {
            let features = self.features().await;
            let found = ADDED
                .iter()
                .filter(|added| features.iter().any(|feature| feature == *added));
            if found.count() == if has { ADDED.len() } else { 0 } {
                return features;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!("features: {:?}", self.features().await);
    }

    /// Whether the image of the app `package` is kept in the TV's artwork scope.
    pub async fn kept(&self, package: &str) -> bool {
        let scope = self.driver.handle.artwork().scoped(TV);
        scope.cached(package).await.is_some()
    }

    /// Waits until the images of these apps are kept, or none of them is.
    pub async fn wait_kept(&self, packages: &[&str], kept: bool) {
        for _ in 0..250 {
            let mut all = true;
            for package in packages {
                all &= self.kept(package).await == kept;
            }
            if all {
                return;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!("the images of {packages:?} kept: not {kept}");
    }

    pub async fn change(&self, change: impl FnOnce(&mut Tv)) {
        let changed = self.store.devices().update(TV, change).await;
        changed.expect("stored");
    }

    pub async fn stop(self) {
        self.devices.stop().await;
        self.driver.stop().await;
    }
}
