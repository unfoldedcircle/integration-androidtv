//! The media player of an NVIDIA SHIELD paired for its apps (tasks 5.1 to 5.4 of the change
//! shield-apps), with the SDK's test client `TestRemote`, a simulated TV and the simulated
//! SHIELD over TLS: the source list from the SHIELD's apps, `select_source` through the SHIELD
//! with its results and the fallbacks, the name of the app in front, and its picture; the banners
//! of the SHIELD's apps from its banner server (phase 7).
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

mod support;

use std::fs;
use std::path::Path;
use std::time::Duration;

use androidtv_remote::keycode::Direction;
use fake_tv::banners::Banner;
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
use ucr_integration_testing::TestRemote;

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

/// A driver with the shipped profiles and app tables, a data directory and a directory of kept
/// artwork, following a store with one simulated TV paired for the apps of the simulated SHIELD,
/// and a Remote.
struct Running {
    tv: SimulatedTv,
    shield: SimulatedShield,
    driver: Driver,
    devices: Devices,
    service: Option<Service>,
    store: TvStore,
    remote: TestRemote,
    id: String,
    /// What the driver was started with, for a restart.
    store_url: Option<String>,
    data: TestDir,
    artwork: TestDir,
    dir: TestDir,
}

/// A [`Running`] whose driver was stopped.
struct Halted {
    tv: SimulatedTv,
    shield: SimulatedShield,
    store: TvStore,
    id: String,
    store_url: Option<String>,
    data: TestDir,
    artwork: TestDir,
    dir: TestDir,
}

impl Halted {
    /// The driver started again; the SHIELD's app service is reachable as `reachable` says.
    async fn started(self, reachable: bool) -> Running {
        let launched = launch(
            &self.tv,
            &self.shield,
            &self.store,
            reachable,
            self.store_url.as_deref(),
            [&self.data, &self.artwork, &self.dir],
        )
        .await;
        Running {
            tv: self.tv,
            shield: self.shield,
            driver: launched.driver,
            devices: launched.devices,
            service: launched.service,
            store: self.store,
            remote: launched.remote,
            id: self.id,
            store_url: self.store_url,
            data: self.data,
            artwork: self.artwork,
            dir: self.dir,
        }
    }
}

/// What one start of the driver runs.
struct Launched {
    driver: Driver,
    devices: Devices,
    service: Option<Service>,
    remote: TestRemote,
}

impl Running {
    async fn start(start: Start) -> Self {
        // The artwork's downloads need the provider the driver installs in `main` (ADR 0006).
        let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
        let tv = SimulatedTv::start(start.tv).await;
        // It serves the banners of its apps (phase 7).
        let shield = SimulatedShield::start(ShieldConfig {
            banners: true,
            ..start.shield
        })
        .await;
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
        let artwork = TestDir::new();
        let launched = launch(
            &tv,
            &shield,
            &store,
            start.reachable,
            start.store.as_deref(),
            [&data, &artwork, &dir],
        )
        .await;
        Self {
            tv,
            shield,
            driver: launched.driver,
            devices: launched.devices,
            service: launched.service,
            store,
            remote: launched.remote,
            id,
            store_url: start.store,
            data,
            artwork,
            dir,
        }
    }

    /// Stops the driver and starts it again with the same directories, TV and SHIELD; the
    /// SHIELD's app service is reachable as `reachable` says.
    async fn restart(self, reachable: bool) -> Self {
        self.stopped().await.started(reachable).await
    }

    /// The driver stopped; the directories, TV, SHIELD and store stay.
    async fn stopped(self) -> Halted {
        let Self {
            tv,
            shield,
            driver,
            devices,
            service,
            store,
            id,
            store_url,
            data,
            artwork,
            dir,
            ..
        } = self;
        devices.stop().await;
        if let Some(service) = service {
            service.stop().await;
        }
        driver.stop().await;
        Halted {
            tv,
            shield,
            store,
            id,
            store_url,
            data,
            artwork,
            dir,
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

/// Starts the driver for the TV of `store`: the data directory, the directory of kept artwork
/// and the directory of the lookup service in `dirs`, in that order.
async fn launch(
    tv: &SimulatedTv,
    shield: &SimulatedShield,
    store: &TvStore,
    reachable: bool,
    store_url: Option<&str>,
    dirs: [&TestDir; 3],
) -> Launched {
    let [data, artwork, dir] = dirs;
    let driver = Driver::keeping(artwork.path()).await;
    let config = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../config");
    let mut hooks = MediaPlayers::new(Profiles::load(&config), Apps::load(&config))
        .with_artwork(driver.handle.artwork());
    let service = store_url.map(|url| {
        let settings = Settings {
            store: url.to_owned(),
            icons: format!("{url}/icons/"),
            ..Settings::google(dir.path().to_owned())
        };
        Service::start(settings, driver.handle.artwork())
    });
    if let Some(service) = &service {
        hooks = hooks.with_lookups(service.lookups());
    }
    let shield_port = if reachable {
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
    let remote = TestRemote::builder(driver.addr)
        .timeout(SHIELD_COMMAND_LIMIT * 2)
        .connect()
        .await
        .expect("connect");
    Launched {
        driver,
        devices,
        service,
        remote,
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

/// Design D6 of the change shield-apps: without a kept banner, an app of the SHIELD's list shows
/// the pictures of any app: the media image, then the icon with the option, then the Android TV
/// image; named by the SHIELD's list all the time. `app-metadata` "A SHIELD's banner first":
/// once its banner is kept, it comes before the icon.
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
    running.shield.set_banner(YOUTUBE, Banner::Missing);
    running.tv.set_app(YOUTUBE);
    running
        .cast()
        .set_app(Some(CastApp::new("233637DE", "YouTube", "s1")));
    running.cast().set_media(Some(CastMedia {
        player_state: "PLAYING".to_owned(),
        current_time: Some(42.0),
        playback_rate: Some(1.0),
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

    // With the option and a banner the SHIELD serves after an update: the banner first.
    running
        .set_options(|options| options.internet_metadata = true)
        .await;
    running.shows(ICON_PNG).await;
    running.shield.set_banner(YOUTUBE, Banner::Image(5));
    running
        .shield
        .report_app_updated(app(YOUTUBE, "YouTube for TV"));
    running.shows(&banner(Banner::Image(5))).await;
    running.stop().await;
}

// --- 7: the banners ------------------------------------------------------------------------------

/// The bytes the SHIELD serves for `banner`.
fn banner(banner: Banner) -> Vec<u8> {
    banner.body().expect("an image")
}

impl Running {
    /// Whether the banner of `package` is kept in the TV's artwork scope.
    async fn kept_banner(&self, package: &str) -> bool {
        let scope = self.driver.handle.artwork().scoped(self.id.as_str());
        scope.cached(package).await.is_some()
    }

    /// Waits until the banner of `package` is kept, or no longer kept.
    async fn wait_kept(&self, package: &str, kept: bool) {
        for _ in 0..250 {
            if self.kept_banner(package).await == kept {
                return;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!("the banner of {package} kept: not {kept}");
    }

    /// The path of the artwork address the Remote gets for `media_image_url`, without the
    /// driver's address, which changes with each start.
    async fn image_path(&mut self) -> String {
        let shown = self
            .attributes_where(|a| a["media_image_url"].as_str().is_some())
            .await;
        let url = shown["media_image_url"].as_str().unwrap_or_default();
        let at = url.find("/artwork/").expect("an artwork address");
        url[at..].to_owned()
    }
}

/// Spec "A SHIELD's banners are the image of its apps", "Banners are loaded only from the SHIELD,
/// once", "Banner at another host"; tasks 7.3 and 7.4: after the list, the banners of the SHIELD
/// are kept in the TV's scope and the app in front shows its own; a banner at another host is
/// not loaded, one over 5 MiB not kept, and an app without a kept banner shows the next picture.
#[tokio::test]
async fn the_banners_of_a_list_are_kept_and_shown_for_the_app_in_front() {
    let mut running = Running::start(Start::default()).await;
    running.shield.set_banner(NETFLIX, Banner::Image(1));
    running.shield.set_banner(KODI, Banner::TooLarge);
    running.shield.set_banner(YOUTUBE, Banner::OtherHost);
    running.tv.set_app(NETFLIX);
    running.subscribe().await;
    running.shows(&banner(Banner::Image(1))).await;
    let shown = running.attributes().await;
    assert_eq!(shown["source"], "Netflix");
    running.wait_kept(NETFLIX, true).await;
    // The oversized banner is loaded and not kept; the one at another host is not loaded.
    let record = shield_record(&running.shield, |r| r.banner_requests.len() == 2).await;
    let mut requested = record.banner_requests.clone();
    requested.sort();
    assert_eq!(requested, [NETFLIX, KODI]);
    assert!(!running.kept_banner(KODI).await);
    assert!(!running.kept_banner(YOUTUBE).await);
    running.tv.set_app(KODI);
    running.shows(ANDROID_TV).await;
    running.tv.set_app(YOUTUBE);
    running.shows(ANDROID_TV).await;
    // A kept banner is never loaded again for a list.
    running.tv.set_app(NETFLIX);
    running.shows(&banner(Banner::Image(1))).await;
    assert_eq!(running.shield.record().banner_requests.len(), 2);
    running.stop().await;
}

/// Spec "Updated app"; task 7.3: an app reported updated has its banner loaded again, which
/// replaces the kept one; a removed app's banner is removed, and an installed app gets its own.
#[tokio::test]
async fn an_update_replaces_a_banner_and_a_removal_removes_it() {
    let mut running = Running::start(Start::default()).await;
    running.shield.set_banner(NETFLIX, Banner::Image(1));
    running.tv.set_app(NETFLIX);
    running.subscribe().await;
    running.shows(&banner(Banner::Image(1))).await;

    running.shield.set_banner(NETFLIX, Banner::Image(2));
    running.shield.report_app_updated(app(NETFLIX, "Netflix"));
    running.shows(&banner(Banner::Image(2))).await;

    running.shield.report_app_removed(NETFLIX);
    running.wait_kept(NETFLIX, false).await;
    running.shows(ANDROID_TV).await;

    running.shield.set_banner(EXAMPLE, Banner::Image(3));
    running.shield.report_app_added(app(EXAMPLE, "Example"));
    running.wait_kept(EXAMPLE, true).await;
    running.tv.set_app(EXAMPLE);
    running.shows(&banner(Banner::Image(3))).await;
    running.stop().await;
}

/// Spec "A SHIELD's list is kept across restarts" with its banners; task 7.4: after a restart
/// the banner is shown at the same address before the SHIELD's service connects, and is not
/// loaded again once it does.
#[tokio::test]
async fn a_kept_banner_has_the_same_address_after_a_restart() {
    let mut running = Running::start(Start::default()).await;
    running.shield.set_banner(NETFLIX, Banner::Image(1));
    running.tv.set_app(NETFLIX);
    running.subscribe().await;
    running.shows(&banner(Banner::Image(1))).await;
    let before = running.image_path().await;
    let requests = running.shield.record().banner_requests.len();

    let mut running = running.restart(false).await;
    running.subscribe().await;
    running.shows(&banner(Banner::Image(1))).await;
    assert_eq!(running.image_path().await, before);

    let mut running = running.restart(true).await;
    running.subscribe().await;
    let lists = running.shield.record().banner_ports.len();
    shield_record(&running.shield, |r| r.banner_ports.len() > lists).await;
    running.shows(&banner(Banner::Image(1))).await;
    tokio::time::sleep(SILENCE).await;
    assert_eq!(running.shield.record().banner_requests.len(), requests);
    assert_eq!(running.image_path().await, before);
    running.stop().await;
}

/// `device-configuration` "Removing a SHIELD's apps removes the pairing on the SHIELD"; task
/// 7.5: the banners go when the SHIELD's apps are turned off, and the TV's artwork scope is
/// cleared when the TV is removed.
#[tokio::test]
async fn the_banners_go_with_the_apps_and_with_the_tv() {
    let mut running = Running::start(Start::default()).await;
    running.tv.set_app(NETFLIX);
    running.subscribe().await;
    running.shows(&banner(Banner::default())).await;
    running.wait_kept(KODI, true).await;
    running
        .store
        .devices()
        .update(&running.id, |tv| tv.set_shield(None))
        .await
        .expect("stored");
    running.wait_kept(NETFLIX, false).await;
    running.wait_kept(KODI, false).await;
    running.shows(ANDROID_TV).await;

    // Paired again: the banners come back with the list; then the TV is removed.
    let pairing = shield_pairing(&running.shield, CLIENT);
    running
        .store
        .devices()
        .update(&running.id, |tv| tv.set_shield(Some(pairing)))
        .await
        .expect("stored");
    running.wait_kept(NETFLIX, true).await;
    running
        .store
        .devices()
        .remove(&running.id)
        .await
        .expect("removed");
    running.wait_kept(NETFLIX, false).await;
    running.wait_kept(YOUTUBE, false).await;
    running.stop().await;
}

/// Design D10 of the change shield-apps; task 7.5: at the start, a TV whose SHIELD pairing went
/// while the driver did not run has its kept list deleted and its artwork scope cleared.
#[tokio::test]
async fn at_the_start_the_banners_of_a_tv_without_the_pairing_are_removed() {
    let mut running = Running::start(Start::default()).await;
    running.tv.set_app(NETFLIX);
    running.subscribe().await;
    running.wait_kept(NETFLIX, true).await;
    let running = running.stopped().await;
    running
        .store
        .devices()
        .update(&running.id, |tv| tv.set_shield(None))
        .await
        .expect("stored");
    let mut running = running.started(true).await;
    running.subscribe().await;
    running.wait_kept(NETFLIX, false).await;
    running.shows(ANDROID_TV).await;
    running.stop().await;
}
