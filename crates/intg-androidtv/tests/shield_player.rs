//! The media player of an NVIDIA SHIELD paired for its apps (tasks 5.1 to 5.4 of the change
//! shield-apps), with the SDK's test client `RemoteSimulator`, a simulated TV and the simulated
//! SHIELD over TLS: the source list from the SHIELD's apps, `select_source` through the SHIELD
//! with its results and the fallbacks, the name of the app in front, and its picture.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

mod support;

use std::fs;
use std::path::Path;
use std::time::Duration;

use androidtv_remote::keycode::Direction;
use fake_tv::shield::{LaunchAnswer, ShieldConfig, ShieldRecord, SimulatedShield, app};
use fake_tv::{CastApp, CastMedia, CastMetadata, SimulatedCast, SimulatedTv, TvConfig};
use intg_androidtv::apps::Apps;
use intg_androidtv::device::network::TvNetwork;
use intg_androidtv::device::registry::Devices;
use intg_androidtv::device::task::SHIELD_COMMAND_LIMIT;
use intg_androidtv::entities::MediaPlayers;
use intg_androidtv::entities::present::ANDROID_TV;
use intg_androidtv::metadata::{Service, Settings};
use intg_androidtv::profiles::Profiles;
use intg_androidtv::shield::keeper;
use intg_androidtv::store::{Options, Tv, TvStore};
use serde_json::{Value, json};
use support::TestDir;
use support::devices::{Driver, SILENCE, identity, shield_pairing};
use support::http::{Answer, FakeHttp, PNG};
use tokio::time::Instant;
use ucr_integration_testing::RemoteSimulator;

/// How long a test waits for something that happens soon.
const SOON: Duration = Duration::from_secs(5);

const CLIENT: &str = "0123456789abcdef";
const YOUTUBE: &str = "com.google.android.youtube.tv";
const NETFLIX: &str = "com.netflix.ninja";
const KODI: &str = "org.xbmc.kodi";
const EXAMPLE: &str = "com.example.app";

/// A PNG of 1 × 1 pixel that differs from [`PNG`] and from the Android TV image: the icon.
const ICON_PNG: &[u8] = &[
    0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x02, 0x00, 0x00, 0x00, 0x90, 0x77, 0x53,
    0xde, 0x00, 0x00, 0x00, 0x0c, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9c, 0x63, 0x60, 0x68, 0xf8, 0x0f,
    0x00, 0x02, 0x03, 0x01, 0x80, 0x24, 0x61, 0xf5, 0x97, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4e,
    0x44, 0xae, 0x42, 0x60, 0x82,
];

/// What a test starts with.
struct Start {
    /// The simulated TV.
    tv: TvConfig,
    /// The simulated SHIELD.
    shield: ShieldConfig,
    /// Whether the SHIELD's app service can be reached; if not, its port is closed.
    reachable: bool,
    /// The kept list in the data directory, as `apps.json` holds it.
    kept: Option<&'static str>,
    /// The options of the TV.
    options: fn(&mut Options),
    /// The fake store of the lookup service, for app names and icons.
    store: Option<String>,
}

impl Default for Start {
    fn default() -> Self {
        Self {
            tv: TvConfig::default(),
            shield: ShieldConfig::default(),
            reachable: true,
            kept: None,
            options: |_| {},
            store: None,
        }
    }
}

/// A driver with the shipped profiles and app tables and a data directory, following a store
/// with one simulated TV paired for the apps of the simulated SHIELD, and a Remote.
struct Running {
    tv: SimulatedTv,
    shield: SimulatedShield,
    driver: Driver,
    devices: Devices,
    service: Option<Service>,
    store: TvStore,
    remote: RemoteSimulator,
    id: String,
    _data: TestDir,
    _dir: TestDir,
}

impl Running {
    async fn start(start: Start) -> Self {
        // The artwork's downloads need the provider the driver installs in `main` (ADR 0006).
        let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
        let tv = SimulatedTv::start(start.tv).await;
        let shield = SimulatedShield::start(start.shield).await;
        let mut record = Tv::new(tv.device_id());
        record.set_name("Living room");
        record.set_address(tv.address());
        record.set_identity(Some(identity()));
        record.set_shield(Some(shield_pairing(&shield, CLIENT)));
        (start.options)(record.options_mut());
        let id = record.id().to_owned();
        let data = TestDir::new();
        if let Some(kept) = start.kept {
            let dir = keeper::dir_of(data.path(), &id).expect("a plain name");
            fs::create_dir_all(&dir).expect("a directory");
            fs::write(dir.join(keeper::FILE_NAME), kept).expect("kept");
        }
        let dir = TestDir::new();
        let (store, _) = TvStore::open(dir.path()).await.expect("a store");
        store.devices().replace(vec![record]).await.expect("stored");
        let driver = Driver::start().await;
        let config = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../config");
        let mut hooks = MediaPlayers::new(Profiles::load(&config), Apps::load(&config))
            .with_artwork(driver.handle.artwork());
        let service = start.store.map(|url| {
            let settings = Settings {
                store: url.clone(),
                icons: format!("{url}/icons/"),
                ..Settings::google(dir.path().to_owned())
            };
            Service::start(settings, driver.handle.artwork())
        });
        if let Some(service) = &service {
            hooks = hooks.with_lookups(service.lookups());
        }
        let shield_port = if start.reachable {
            shield.port()
        } else {
            closed_port()
        };
        let mut network = TvNetwork::new(driver.handle.discovery())
            .with_ports(tv.remote_port(), tv.pairing_port())
            .with_shield_port(shield_port);
        if let Some(port) = tv.cast_port() {
            network = network.with_cast_port(port);
        }
        let devices = Devices::start_with_data_dir(
            driver.handle.clone(),
            store.clone(),
            hooks,
            network,
            Some(data.path().to_path_buf()),
        );
        // Longer than the SHIELD's limit of a launch, so that a "timeout" arrives.
        let remote = RemoteSimulator::builder(driver.addr)
            .timeout(SHIELD_COMMAND_LIMIT * 2)
            .connect()
            .await
            .expect("connect");
        Self {
            tv,
            shield,
            driver,
            devices,
            service,
            store,
            remote,
            id,
            _data: data,
            _dir: dir,
        }
    }

    /// Subscribes to the media player: the TV is used and connected.
    async fn subscribe(&mut self) {
        for _ in 0..100 {
            let response = self
                .remote
                .request(
                    "subscribe_events",
                    Some(json!({ "entity_ids": [self.id.as_str()] })),
                )
                .await
                .expect("subscribed");
            if response["code"] == 200 {
                return;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!("the media player {} is not there", self.id);
    }

    /// The attributes of the media player now; `null` before it is there.
    async fn attributes(&mut self) -> Value {
        let response = self
            .remote
            .request("get_entity_states", None)
            .await
            .expect("states");
        response["msg_data"]
            .as_array()
            .expect("a list")
            .iter()
            .find(|entity| entity["entity_id"] == self.id.as_str())
            .map(|entity| entity["attributes"].clone())
            .unwrap_or_default()
    }

    /// Waits until the attributes of the media player satisfy `condition`.
    async fn attributes_where(&mut self, condition: impl Fn(&Value) -> bool) -> Value {
        for _ in 0..500 {
            let now = self.attributes().await;
            if condition(&now) {
                return now;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!("attributes: {:?}", self.attributes().await);
    }

    /// Waits until the source list is `list`.
    async fn source_list(&mut self, list: &[&str]) -> Value {
        let expected = json!(list);
        self.attributes_where(|a| a["source_list"] == expected)
            .await
    }

    /// Selects `source`; the status of the response.
    async fn select(&mut self, source: &str) -> i64 {
        let data = json!({
            "entity_type": "media_player",
            "entity_id": self.id,
            "cmd_id": "select_source",
            "params": { "source": source },
        });
        let response = self
            .remote
            .request("entity_command", Some(data))
            .await
            .expect("a response");
        response["code"].as_i64().unwrap_or_default()
    }

    /// Waits until the Remote gets `expected` from the driver for `media_image_url`.
    async fn shows(&mut self, expected: &[u8]) {
        let mut served = Vec::new();
        for _ in 0..250 {
            let attributes = self.attributes().await;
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

    /// Google Cast of the simulated TV.
    fn cast(&self) -> &SimulatedCast {
        self.tv.cast().expect("Google Cast")
    }

    /// Changes the stored options of the TV.
    async fn set_options(&self, change: fn(&mut Options)) {
        self.store
            .devices()
            .update(&self.id, |tv| change(tv.options_mut()))
            .await
            .expect("stored");
    }

    async fn stop(self) {
        self.devices.stop().await;
        if let Some(service) = self.service {
            service.stop().await;
        }
        self.driver.stop().await;
    }
}

/// A port nobody listens on.
fn closed_port() -> u16 {
    let closed = std::net::TcpListener::bind("127.0.0.1:0").expect("a port");
    closed.local_addr().expect("an address").port()
}

/// Waits until the SHIELD's record satisfies `condition`.
async fn shield_record(
    shield: &SimulatedShield,
    condition: impl FnMut(&ShieldRecord) -> bool,
) -> ShieldRecord {
    tokio::time::timeout(SOON, shield.wait_for(condition))
        .await
        .unwrap_or_else(|_| panic!("the SHIELD: {:?}", shield.record().launches))
}

/// The links the TV was asked to open, a little after the last one.
async fn links(tv: &SimulatedTv, count: usize) -> Vec<String> {
    tokio::time::timeout(SOON, tv.wait_for(|r| r.app_links.len() >= count))
        .await
        .unwrap_or_else(|_| panic!("{count} links: {:?}", tv.record().app_links));
    tokio::time::sleep(SILENCE).await;
    tv.record().app_links
}

// --- 5.1: the source list ------------------------------------------------------------------------

/// Spec "Installed apps", "An app is installed"; `app-launching` "An app of a SHIELD's list":
/// the source list is the SHIELD's apps, follows its reports, and names the app in front.
#[tokio::test]
async fn the_source_list_is_the_shields_apps_and_follows_its_reports() {
    let mut running = Running::start(Start::default()).await;
    running.tv.set_app(KODI);
    running.subscribe().await;
    let shown = running.source_list(&["Kodi", "Netflix", "YouTube"]).await;
    assert_eq!(shown["source"], "Kodi", "{shown}");
    // An app installed while the Remote uses the TV, with a name of its own.
    let start = Instant::now();
    running.shield.report_app_added(app(EXAMPLE, "Example"));
    running
        .source_list(&["Example", "Kodi", "Netflix", "YouTube"])
        .await;
    assert!(start.elapsed() >= Duration::from_secs(2), "the quiet time");
    running.tv.set_app(EXAMPLE);
    let shown = running.attributes_where(|a| a["source"] == "Example").await;
    assert_eq!(shown["media_title"], "Example", "{shown}");
    // A removed app leaves the list.
    running.shield.report_app_removed(NETFLIX);
    running.source_list(&["Example", "Kodi", "YouTube"]).await;
    running.stop().await;
}

/// Spec "Start without the SHIELD": the kept list is the source list from the start, before the
/// Remote uses the TV and while the SHIELD cannot be reached.
#[tokio::test]
async fn the_kept_list_is_the_source_list_from_the_start() {
    let mut running = Running::start(Start {
        reachable: false,
        kept: Some(
            r#"{"version":1,"read":"2026-12-19T10:00:00Z","apps":[{"package":"com.plexapp.android","name":"Plex"},{"package":"org.xbmc.kodi","name":"Kodi"}]}"#,
        ),
        ..Start::default()
    })
    .await;
    running.tv.set_app(KODI);
    running.subscribe().await;
    running.source_list(&["Kodi", "Plex"]).await;
    let shown = running.attributes_where(|a| a["source"] == "Kodi").await;
    assert_eq!(shown["source_list"], json!(["Kodi", "Plex"]), "{shown}");
    assert_eq!(running.shield.record().connections, 0);
    running.stop().await;
}

/// Spec "Never read": without a kept list and without the SHIELD, the built-in apps.
#[tokio::test]
async fn a_shield_whose_list_was_never_read_offers_the_built_in_apps() {
    let mut running = Running::start(Start {
        reachable: false,
        ..Start::default()
    })
    .await;
    running.subscribe().await;
    let shown = running
        .attributes_where(|a| a["source_list"].as_array().is_some_and(|l| l.len() > 3))
        .await;
    let list = shown["source_list"].as_array().expect("a list");
    assert_eq!(
        list[..4],
        [
            json!("YouTube"),
            json!("Prime Video"),
            json!("Plex"),
            json!("Netflix")
        ]
    );
    running.stop().await;
}

// --- 5.2: select_source --------------------------------------------------------------------------

/// Spec "Started", "By package", "Removed meanwhile", "No answer", "Not in the list";
/// `app-launching` "A built-in app the SHIELD does not have": through the SHIELD with its
/// result and never also by a link; any other source as on any TV.
#[tokio::test]
async fn a_selected_app_is_started_by_the_shield_with_its_result() {
    let mut running = Running::start(Start::default()).await;
    running.subscribe().await;
    running.source_list(&["Kodi", "Netflix", "YouTube"]).await;
    shield_record(&running.shield, |record| record.connections == 1).await;

    assert_eq!(running.select("netflix").await, 200);
    assert_eq!(running.select(KODI).await, 200);
    let record = shield_record(&running.shield, |record| record.launches.len() == 2).await;
    assert_eq!(record.launches, [NETFLIX, KODI]);

    // An app the SHIELD no longer has: "not found", and the list is read again.
    running
        .shield
        .set_apps(vec![app(NETFLIX, "Netflix"), app(KODI, "Kodi")]);
    assert_eq!(running.select("YouTube").await, 404);
    running.source_list(&["Kodi", "Netflix"]).await;

    // No answer: "timeout" within the limit.
    running
        .shield
        .set_launch_answer(KODI, LaunchAnswer::NoAnswer);
    let start = Instant::now();
    assert_eq!(running.select("Kodi").await, 408);
    let took = start.elapsed();
    assert!(
        took >= SHIELD_COMMAND_LIMIT && took < SHIELD_COMMAND_LIMIT + Duration::from_secs(2),
        "{took:?}"
    );

    // Not in the list: an input and a built-in app, as on any TV.
    assert_eq!(running.select("HDMI 1").await, 200);
    assert_eq!(running.select("HBO Max").await, 200);
    tokio::time::timeout(SOON, running.tv.wait_for(|r| !r.keys.is_empty()))
        .await
        .expect("the key");
    let key = &running.tv.record().keys[0];
    // KEYCODE_TV_INPUT_HDMI_1, one short press.
    assert_eq!(
        (key.key_code, key.direction),
        (243, Direction::Short as i32)
    );
    // No link for the apps the SHIELD was asked to start.
    assert_eq!(links(&running.tv, 1).await, ["https://play.hbomax.com"]);
    assert_eq!(
        running.shield.record().launches,
        [NETFLIX, KODI, YOUTUBE, KODI]
    );
    running.stop().await;
}

/// Spec "A built-in app", "An app without a link", "Play Store turned off": while the SHIELD's
/// service is not connected, the link of the built-in app, else the Play Store while the option
/// is on, else "service unavailable".
#[tokio::test]
async fn without_the_shields_service_an_app_opens_by_its_link_or_the_play_store() {
    let mut running = Running::start(Start {
        reachable: false,
        kept: Some(
            r#"{"version":1,"read":"2026-12-19T10:00:00Z","apps":[{"package":"com.netflix.ninja","name":"Netflix"},{"package":"org.xbmc.kodi","name":"Kodi"},{"package":"com.example.app","name":"Example"}]}"#,
        ),
        ..Start::default()
    })
    .await;
    running.tv.set_app(KODI);
    running.subscribe().await;
    running.attributes_where(|a| a["source"] == "Kodi").await;

    assert_eq!(running.select("Netflix").await, 200);
    assert_eq!(running.select("kodi").await, 200);
    assert_eq!(running.select(EXAMPLE).await, 200);
    assert_eq!(
        links(&running.tv, 3).await,
        [
            "netflix://",
            "market://launch?id=org.xbmc.kodi",
            "market://launch?id=com.example.app"
        ]
    );

    // The option for the Play Store off: only the link of a built-in app is left.
    running
        .set_options(|options| options.store_fallback = false)
        .await;
    let mut refused = 0;
    for _ in 0..250 {
        refused = running.select("Kodi").await;
        if refused == 503 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(refused, 503);
    let sent = running.tv.record().app_links.len();
    assert_eq!(running.select("Example").await, 503);
    assert_eq!(running.select("Netflix").await, 200);
    let links = links(&running.tv, sent + 1).await;
    assert_eq!(links[sent..], ["netflix://"]);
    assert!(running.shield.record().launches.is_empty());
    running.stop().await;
}

// --- 5.4: the picture ----------------------------------------------------------------------------

/// The path and query of the store's page of `package`.
fn details(package: &str) -> String {
    format!("/store/apps/details?id={package}&hl=en&gl=US")
}

/// A page with the structured data of an app, as the store's.
fn store_page(name: &str, icon: &str) -> String {
    let data = json!({
        "@context": "https://schema.org",
        "@type": "SoftwareApplication",
        "name": name,
        "image": icon,
    });
    format!(
        "<!doctype html><html><head>\
         <script type=\"application/ld+json\">{data}</script></head><body></body></html>"
    )
}

/// Design D6 of the change shield-apps: until the banners come, an app of the SHIELD's list
/// shows the pictures of any app: the media image, then the icon with the option, then the
/// Android TV image; named by the SHIELD's list all the time.
#[tokio::test]
async fn a_shield_app_shows_the_media_image_then_the_icon_then_the_android_tv_image() {
    let http = FakeHttp::start().await;
    http.answer("/thumb.png", Answer::png(PNG));
    let icon = format!("{}/icons/{YOUTUBE}", http.url());
    http.answer(
        &details(YOUTUBE),
        Answer::page(store_page("YouTube", &icon)),
    );
    http.answer(&format!("/icons/{YOUTUBE}"), Answer::png(ICON_PNG));
    let mut running = Running::start(Start {
        tv: TvConfig {
            cast: true,
            ..TvConfig::default()
        },
        shield: ShieldConfig {
            apps: vec![app(YOUTUBE, "YouTube for TV"), app(KODI, "Kodi")],
            ..ShieldConfig::default()
        },
        options: |options| {
            options.cast_media_info = true;
            options.internet_metadata = true;
        },
        store: Some(http.url()),
        ..Start::default()
    })
    .await;
    running.tv.set_app(YOUTUBE);
    running
        .cast()
        .set_app(Some(CastApp::new("233637DE", "YouTube", "s1")));
    running.cast().set_media(Some(CastMedia {
        player_state: "PLAYING".to_owned(),
        current_time: Some(42.0),
        duration: Some(600.0),
        media_session_id: 1,
        metadata: Some(CastMetadata {
            metadata_type: Some(1),
            title: Some("Clip".to_owned()),
            images: vec![format!("{}/thumb.png", http.url())],
            ..CastMetadata::default()
        }),
    }));
    running.subscribe().await;
    let shown = running
        .attributes_where(|a| a["media_title"] == "Clip" && a["source"] == "YouTube for TV")
        .await;
    assert_eq!(shown["source_list"], json!(["Kodi", "YouTube for TV"]));
    running.shows(PNG).await;

    // The media ends: the icon the store gave.
    running
        .cast()
        .change_media(|media| media.player_state = "IDLE".to_owned());
    running
        .attributes_where(|a| a["media_title"] == "YouTube for TV")
        .await;
    running.shows(ICON_PNG).await;

    // Without the option: the Android TV image.
    running
        .set_options(|options| options.internet_metadata = false)
        .await;
    running.shows(ANDROID_TV).await;
    let shown = running.attributes().await;
    assert_eq!(shown["source"], "YouTube for TV");
    running.stop().await;
}
