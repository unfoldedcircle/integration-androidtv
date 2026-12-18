//! App names and icons from the internet (tasks 5.1 to 5.4 of the change app-metadata): the
//! lookup service against a fake HTTP server that stands for the Google Play store and Google's
//! image server, and the driver with a simulated TV and the SDK's test client. No test reaches
//! the internet.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

mod support;

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use fake_tv::{SimulatedTv, TvConfig};
use intg_androidtv::apps::Apps;
use intg_androidtv::device::network::TvNetwork;
use intg_androidtv::device::registry::Devices;
use intg_androidtv::entities::MediaPlayers;
use intg_androidtv::entities::present::ANDROID_TV;
use intg_androidtv::metadata::kept;
use intg_androidtv::metadata::policy::{Entry, Found, Known, Pause};
use intg_androidtv::metadata::{Lookups, Service, Settings};
use intg_androidtv::profiles::Profiles;
use intg_androidtv::store::{Tv, TvStore};
use serde_json::{Value, json};
use support::devices::{Driver, SILENCE, identity, pass};
use support::http::{Answer, FakeHttp, Gate, PNG};
use support::{CapturedLog, TestDir, eventually};
use ucr_integration::artwork::ArtworkStore;
use ucr_integration_testing::RemoteSimulator;

/// How long a test waits for something that happens soon.
const SOON: Duration = Duration::from_secs(5);

const APP: &str = "com.example.app";
const OTHER: &str = "com.example.other";
const HOME: &str = "com.google.android.apps.tv.launcherx";

/// The provider the driver installs in `main` (ADR 0006); downloads need it.
fn provider() {
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
}

/// The path and query of the store's page of `package`.
fn details(package: &str) -> String {
    format!("/store/apps/details?id={package}&hl=en&gl=US")
}

/// A page with the structure of the store's: scripts, and the structured data of the app.
fn store_page(name: &str, icon: &str) -> String {
    let data = json!({
        "@context": "https://schema.org",
        "@type": "SoftwareApplication",
        "name": name,
        "image": icon,
    });
    format!(
        "<!doctype html><html><head><script>var x = 1;</script>\
         <script type=\"application/ld+json\" nonce=\"n\">{data}</script>\
         <script>AF_initDataCallback({{}});</script></head><body></body></html>"
    )
}

/// The fake store, which knows `package` as `name` with an icon at `/icons/<package>`.
fn knows(http: &FakeHttp, package: &str, name: &str) -> String {
    let icon = format!("{}/icons/{package}", http.url());
    http.answer(&details(package), Answer::page(store_page(name, &icon)));
    http.answer(&format!("/icons/{package}"), Answer::png(PNG));
    icon
}

/// The settings of the service with the fake server as the store and the image server.
fn settings(http: &FakeHttp, dir: &TestDir) -> Settings {
    Settings {
        store: http.url(),
        icons: format!("{}/icons/", http.url()),
        ..Settings::google(dir.path().to_owned())
    }
}

/// Waits until the service published an entry for `package`.
async fn entry(lookups: &Lookups, package: &str) -> Entry {
    let mut known = lookups.known();
    let known = tokio::time::timeout(SOON, known.wait_for(|k| k.get(package).is_some()))
        .await
        .expect("an entry in time")
        .expect("the service runs");
    known.get(package).cloned().expect("an entry")
}

/// What the service knows now.
fn known(lookups: &Lookups) -> Arc<Known> {
    lookups.known().borrow().clone()
}

/// A service with the fake server and the artwork of a driver in memory.
struct Looking {
    driver: Driver,
    service: Service,
    http: FakeHttp,
    dir: TestDir,
}

impl Looking {
    async fn start() -> Self {
        provider();
        let http = FakeHttp::start().await;
        let dir = TestDir::new();
        let driver = Driver::start().await;
        let service = Service::start(settings(&http, &dir), driver.handle.artwork());
        Self {
            driver,
            service,
            http,
            dir,
        }
    }

    fn lookups(&self) -> Lookups {
        self.service.lookups()
    }

    fn artwork(&self) -> ArtworkStore {
        self.driver.handle.artwork()
    }

    async fn stop(self) -> (FakeHttp, TestDir) {
        self.service.stop().await;
        self.driver.stop().await;
        (self.http, self.dir)
    }
}

// --- 5.1: the fake server ------------------------------------------------------------------------

#[tokio::test]
async fn the_fake_server_answers_by_path_and_records_the_requests() {
    provider();
    let http = FakeHttp::start().await;
    http.answer("/page", Answer::page("<html></html>"));
    http.answer("/page?id=x", Answer::Status(500));
    http.answer("/icon", Answer::png(PNG));
    http.answer(
        "/cookie",
        Answer::page("ok").with_header("Set-Cookie", "NID=1"),
    );
    http.answer("/moved", Answer::Redirect("/page".to_owned()));
    let client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .expect("a client");
    let get = |path: &str| client.get(format!("{}{path}", http.url())).send();
    assert_eq!(get("/page").await.expect("answered").status(), 200);
    assert_eq!(get("/page?id=x").await.expect("answered").status(), 500);
    let icon = get("/icon").await.expect("answered");
    assert_eq!(icon.bytes().await.expect("a body").as_ref(), PNG);
    let cookie = get("/cookie").await.expect("answered");
    assert_eq!(cookie.headers()["set-cookie"], "NID=1");
    let moved = get("/moved").await.expect("answered");
    assert_eq!(moved.headers()["location"], "/page");
    assert_eq!(get("/other").await.expect("answered").status(), 404);
    let requests = http.requests();
    assert_eq!(requests.len(), 6);
    assert_eq!(requests[1].query.as_deref(), Some("id=x"));
    assert!(requests[0].header("host").is_some());
    // Slow, endless and hanging answers.
    http.answer(
        "/slow",
        Answer::Slow(Duration::from_millis(200), Box::new(Answer::Status(204))),
    );
    assert_eq!(get("/slow").await.expect("answered").status(), 204);
    http.answer("/endless", Answer::Endless);
    let mut endless = get("/endless").await.expect("answered");
    let mut read = 0;
    while read < 1024 * 1024 {
        read += endless.chunk().await.expect("a piece").expect("more").len();
    }
    http.answer("/hang", Answer::Hang);
    let hang = tokio::time::timeout(Duration::from_millis(200), get("/hang")).await;
    assert!(hang.is_err(), "no answer");
}

// --- 5.2: the lookup service ---------------------------------------------------------------------

#[tokio::test]
async fn a_found_app_publishes_its_name_and_icon_and_the_icon_is_in_the_artwork_cache() {
    let looking = Looking::start().await;
    let icon = knows(&looking.http, APP, "Example \u{26} App");
    looking.lookups().ask(APP);
    let entry = entry(&looking.lookups(), APP).await;
    let found = Found {
        name: "Example & App".to_owned(),
        icon: Some(icon.clone()),
    };
    assert_eq!(entry, Entry::found(found));
    assert!(looking.artwork().cached(&icon).await.is_some());
    let pages = looking.http.requests_to("/store/apps/details");
    assert_eq!(pages.len(), 1);
    let page = &pages[0];
    assert_eq!(page.method, "GET");
    assert_eq!(
        page.query.as_deref(),
        Some("id=com.example.app&hl=en&gl=US")
    );
    let agent = page.header("user-agent").expect("a User-Agent");
    assert!(agent.starts_with("intg-androidtv/"), "{agent}");
    assert_eq!(page.header("cookie"), None);
    looking.stop().await;
}

#[tokio::test]
async fn an_app_the_store_does_not_know_is_not_asked_again_also_after_a_restart() {
    let looking = Looking::start().await;
    looking.lookups().ask(APP);
    let entry = entry(&looking.lookups(), APP).await;
    assert_eq!(entry.found, None);
    assert!(
        matches!(entry.pause, Some(Pause::NotInStore(_))),
        "{entry:?}"
    );
    looking.lookups().ask(APP);
    tokio::time::sleep(SILENCE).await;
    assert_eq!(looking.http.requests().len(), 1);
    let (http, dir) = looking.stop().await;
    let text = dir.read(kept::FILE_NAME);
    let file: Value = serde_json::from_str(&text).expect("JSON");
    assert!(file["unknown"][APP].is_string(), "{file}");
    // A restart reads the kept file.
    let driver = Driver::start().await;
    let service = Service::start(settings(&http, &dir), driver.handle.artwork());
    let lookups = service.lookups();
    let entry = self::entry(&lookups, APP).await;
    assert!(matches!(entry.pause, Some(Pause::NotInStore(_))));
    lookups.ask(APP);
    tokio::time::sleep(SILENCE).await;
    assert_eq!(http.requests().len(), 1, "not asked again");
    service.stop().await;
    driver.stop().await;
}

#[tokio::test]
async fn a_failed_lookup_is_asked_again_only_after_fifteen_minutes() {
    let looking = Looking::start().await;
    looking.http.answer(&details(APP), Answer::Status(500));
    looking.lookups().ask(APP);
    let entry = entry(&looking.lookups(), APP).await;
    assert!(matches!(entry.pause, Some(Pause::Failed(_))), "{entry:?}");
    pass(Duration::from_secs(14 * 60)).await;
    looking.lookups().ask(APP);
    tokio::time::sleep(SILENCE).await;
    assert_eq!(looking.http.requests().len(), 1);
    pass(Duration::from_secs(60)).await;
    looking.http.answer(&details(APP), Answer::Status(429));
    looking.lookups().ask(APP);
    eventually("asked again", || looking.http.requests().len() == 2).await;
    // Not kept: a failure is paused in memory only.
    let (_http, dir) = looking.stop().await;
    assert!(!dir.file(kept::FILE_NAME).exists());
}

#[tokio::test]
async fn a_request_beyond_the_queue_is_dropped_and_one_package_is_asked_once() {
    let looking = Looking::start().await;
    let gate = Gate::new();
    looking.http.answer(
        &details("a.running"),
        Answer::Held(gate.clone(), Box::new(Answer::Status(404))),
    );
    looking.lookups().ask("a.running");
    eventually("the first lookup runs", || {
        looking.http.requests().len() == 1
    })
    .await;
    for n in 0..17 {
        looking.lookups().ask(&format!("a.queued{n}"));
    }
    gate.open();
    eventually("the queue is worked off", || {
        looking.http.requests().len() == 17
    })
    .await;
    tokio::time::sleep(SILENCE).await;
    let asked: Vec<String> = looking.http.requests().iter().map(|r| r.target()).collect();
    assert!(asked.contains(&details("a.queued15")), "{asked:?}");
    assert!(
        !asked.contains(&details("a.queued16")),
        "dropped: {asked:?}"
    );
    // Two requests for one package make one request.
    knows(&looking.http, APP, "Example");
    looking.lookups().ask(APP);
    looking.lookups().ask(APP);
    entry(&looking.lookups(), APP).await;
    tokio::time::sleep(SILENCE).await;
    assert_eq!(looking.http.requests_to("/store/apps/details").len(), 18);
    looking.stop().await;
}

#[tokio::test]
async fn no_cookie_is_sent_after_a_page_that_sets_one() {
    let looking = Looking::start().await;
    let icon = format!("{}/icons/{APP}", looking.http.url());
    let page = Answer::page(store_page("Example", &icon)).with_header("Set-Cookie", "NID=511=x");
    looking.http.answer(&details(APP), page);
    looking.lookups().ask(APP);
    entry(&looking.lookups(), APP).await;
    looking.lookups().ask(OTHER);
    entry(&looking.lookups(), OTHER).await;
    let pages = looking.http.requests_to("/store/apps/details");
    assert_eq!(pages.len(), 2);
    assert!(pages.iter().all(|page| page.header("cookie").is_none()));
    looking.stop().await;
}

#[tokio::test]
async fn redirects_are_followed_within_the_store_only() {
    let looking = Looking::start().await;
    let elsewhere = FakeHttp::start().await;
    knows(&elsewhere, APP, "Elsewhere");
    looking.http.answer(
        &details(APP),
        Answer::Redirect(format!("{}{}", elsewhere.url(), details(APP))),
    );
    looking.lookups().ask(APP);
    let entry = entry(&looking.lookups(), APP).await;
    assert!(matches!(entry.pause, Some(Pause::Failed(_))), "{entry:?}");
    assert!(elsewhere.requests().is_empty(), "not followed");
    // Within the store.
    knows(&looking.http, "com.example.moved", "Moved");
    looking.http.answer(
        &details(OTHER),
        Answer::Redirect(details("com.example.moved")),
    );
    looking.lookups().ask(OTHER);
    let other = self::entry(&looking.lookups(), OTHER).await;
    assert_eq!(other.found.map(|f| f.name).as_deref(), Some("Moved"));
    looking.stop().await;
}

#[tokio::test]
async fn an_endless_page_and_a_broken_icon_are_failures() {
    let looking = Looking::start().await;
    looking.http.answer(&details(APP), Answer::Endless);
    looking.lookups().ask(APP);
    let entry = entry(&looking.lookups(), APP).await;
    assert!(matches!(entry.pause, Some(Pause::Failed(_))), "{entry:?}");
    // A page whose icon does not load: the name without an icon, asked again later.
    let icon = format!("{}/icons/{OTHER}", looking.http.url());
    looking
        .http
        .answer(&details(OTHER), Answer::page(store_page("Other", &icon)));
    looking.lookups().ask(OTHER);
    let other = self::entry(&looking.lookups(), OTHER).await;
    let found = Found {
        name: "Other".to_owned(),
        icon: None,
    };
    assert_eq!(other.found, Some(found));
    assert!(matches!(other.pause, Some(Pause::Failed(_))), "{other:?}");
    looking.stop().await;
}

#[tokio::test]
async fn the_stop_writes_what_was_found_since_the_last_write() {
    let looking = Looking::start().await;
    knows(&looking.http, APP, "First");
    knows(&looking.http, OTHER, "Second");
    looking.lookups().ask(APP);
    entry(&looking.lookups(), APP).await;
    eventually("written at once", || {
        looking.dir.file(kept::FILE_NAME).exists()
    })
    .await;
    // Within ten seconds of the first write: written at the stop.
    looking.lookups().ask(OTHER);
    entry(&looking.lookups(), OTHER).await;
    let (_http, dir) = looking.stop().await;
    let file: Value = serde_json::from_str(&dir.read(kept::FILE_NAME)).expect("JSON");
    assert_eq!(file["apps"][APP]["name"], "First");
    assert_eq!(file["apps"][OTHER]["name"], "Second");
    assert!(file["apps"][OTHER]["icon"].is_string(), "{file}");
}

#[tokio::test]
async fn identifiers_that_are_no_package_names_are_never_asked() {
    let looking = Looking::start().await;
    looking.lookups().ask("com.example.app/.Main");
    looking.lookups().ask("netflix");
    tokio::time::sleep(SILENCE).await;
    assert!(looking.http.requests().is_empty());
    assert!(known(&looking.lookups()).is_empty());
    looking.stop().await;
}

// --- 5.4: the log --------------------------------------------------------------------------------

#[tokio::test]
async fn the_first_page_not_understood_is_a_warning_and_no_image_data_is_logged() {
    let log = CapturedLog::start();
    let looking = Looking::start().await;
    for package in [APP, OTHER] {
        looking
            .http
            .answer(&details(package), Answer::page("<html>changed</html>"));
        looking.lookups().ask(package);
        entry(&looking.lookups(), package).await;
    }
    knows(&looking.http, "com.example.found", "Found");
    looking.lookups().ask("com.example.found");
    entry(&looking.lookups(), "com.example.found").await;
    looking.stop().await;
    let text = log.text();
    let lines: Vec<&str> = text
        .lines()
        .filter(|line| line.contains("was not understood") || line.contains("lookup failed"))
        .collect();
    assert_eq!(lines.len(), 2, "{text}");
    assert!(
        lines[0].starts_with("WARN") && lines[0].contains(APP),
        "{text}"
    );
    assert!(
        lines[1].starts_with("DEBUG") && lines[1].contains(OTHER),
        "{text}"
    );
    assert!(
        text.lines()
            .any(|line| line.starts_with("INFO") && line.contains("\"Found\"")),
        "{text}"
    );
    assert!(!text.contains("data:"), "{text}");
    assert!(!text.contains("base64"), "{text}");
    assert!(!text.contains("PNG"), "{text}");
}

// --- 5.3: the driver with the SDK's test client --------------------------------------------------

/// A driver with the lookup service and the artwork, following a store with one simulated TV,
/// and a Remote that subscribed to its media player.
struct Running {
    tv: SimulatedTv,
    driver: Driver,
    devices: Devices,
    service: Service,
    store: TvStore,
    record: Tv,
    remote: RemoteSimulator,
    id: String,
    _dir: TestDir,
}

impl Running {
    /// The driver for a TV with `app` in front and the option `option`, with `store` as the
    /// Google Play store.
    async fn start(option: bool, app: &str, store: &str) -> Self {
        provider();
        let tv = SimulatedTv::start(TvConfig::default()).await;
        tv.set_app(app);
        let dir = TestDir::new();
        let (tvs, _) = TvStore::open(dir.path()).await.expect("a store");
        let mut record = Tv::new(tv.device_id());
        record.set_name("Living room");
        record.set_address(tv.address());
        record.set_identity(Some(identity()));
        record.options_mut().internet_metadata = option;
        let id = record.id().to_owned();
        tvs.devices()
            .replace(vec![record.clone()])
            .await
            .expect("stored");
        let driver = Driver::start().await;
        let settings = Settings {
            store: store.to_owned(),
            icons: format!("{store}/icons/"),
            ..Settings::google(dir.path().to_owned())
        };
        let service = Service::start(settings, driver.handle.artwork());
        let config = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../config");
        let hooks = MediaPlayers::new(Profiles::load(&config), Apps::load(&config))
            .with_artwork(driver.handle.artwork())
            .with_lookups(service.lookups());
        let network = TvNetwork::new(driver.handle.discovery())
            .with_ports(tv.remote_port(), tv.pairing_port());
        let devices = Devices::start(driver.handle.clone(), tvs.clone(), hooks, network);
        let mut remote = RemoteSimulator::connect(driver.addr)
            .await
            .expect("connect");
        subscribe(&mut remote, &id).await;
        Self {
            tv,
            driver,
            devices,
            service,
            store: tvs,
            record,
            remote,
            id,
            _dir: dir,
        }
    }

    async fn attributes_where(&mut self, condition: impl Fn(&Value) -> bool) -> Value {
        for _ in 0..250 {
            let now = self.attributes().await;
            if condition(&now) {
                return now;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!("attributes: {:?}", self.attributes().await);
    }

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

    /// Waits until the Remote gets `expected` from the driver for `media_image_url`.
    async fn shows(&mut self, expected: &[u8]) {
        let mut served = Vec::new();
        for _ in 0..250 {
            let attributes = self.attributes().await;
            if attributes["media_image_url"].is_string() {
                served = image(&attributes).await;
                if served == expected {
                    return;
                }
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!("another image: {} bytes", served.len());
    }

    async fn stop(self) {
        self.devices.stop().await;
        self.service.stop().await;
        self.driver.stop().await;
    }
}

/// The bytes the driver serves at the `media_image_url` of `attributes`.
async fn image(attributes: &Value) -> Vec<u8> {
    let url = attributes["media_image_url"].as_str().expect("an image");
    assert!(
        url.contains("/artwork/"),
        "an artwork URL of the driver: {url}"
    );
    let response = reqwest::get(url).await.expect("served");
    assert_eq!(response.status(), 200, "{url}");
    response.bytes().await.expect("the image").to_vec()
}

/// Subscribes to the media player: the TV is used and connected.
async fn subscribe(remote: &mut RemoteSimulator, id: &str) {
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

#[tokio::test]
async fn without_the_option_the_android_tv_image_is_shown_and_nothing_is_asked() {
    let http = FakeHttp::start().await;
    knows(&http, APP, "Example");
    let mut running = Running::start(false, APP, &http.url()).await;
    let shown = running.attributes_where(|a| a["source"] == APP).await;
    assert_eq!(shown["media_title"], APP);
    running.shows(ANDROID_TV).await;
    tokio::time::sleep(SILENCE).await;
    assert!(http.requests().is_empty(), "{:?}", http.requests());
    running.stop().await;
}

#[tokio::test]
async fn with_the_option_an_unknown_app_shows_its_package_and_then_its_name_and_icon() {
    let http = FakeHttp::start().await;
    let icon = format!("{}/icons/{APP}", http.url());
    let page = Answer::page(store_page("Example App", &icon));
    let gate = Gate::new();
    http.answer(&details(APP), Answer::Held(gate.clone(), Box::new(page)));
    http.answer(&format!("/icons/{APP}"), Answer::png(PNG));
    let mut running = Running::start(true, APP, &http.url()).await;
    let first = running.attributes_where(|a| a["source"] == APP).await;
    assert_eq!(first["media_title"], APP, "at once, with the package");
    gate.open();
    let found = running
        .attributes_where(|a| a["source"] == "Example App")
        .await;
    assert_eq!(found["media_title"], "Example App");
    running.shows(PNG).await;
    running.stop().await;
}

#[tokio::test]
async fn a_name_found_after_a_switch_to_another_app_is_not_shown_for_it() {
    let http = FakeHttp::start().await;
    let icon = format!("{}/icons/{APP}", http.url());
    let page = Answer::page(store_page("First App", &icon));
    let gate = Gate::new();
    http.answer(&details(APP), Answer::Held(gate.clone(), Box::new(page)));
    http.answer(&format!("/icons/{APP}"), Answer::png(PNG));
    let mut running = Running::start(true, APP, &http.url()).await;
    running.attributes_where(|a| a["source"] == APP).await;
    eventually("the lookup runs", || !http.requests().is_empty()).await;
    running.tv.set_app(OTHER);
    running.attributes_where(|a| a["source"] == OTHER).await;
    gate.open();
    let lookups = running.service.lookups();
    entry(&lookups, APP).await;
    entry(&lookups, OTHER).await;
    tokio::time::sleep(SILENCE).await;
    let shown = running.attributes().await;
    assert_eq!(shown["source"], OTHER);
    assert_eq!(shown["media_title"], OTHER);
    running.shows(ANDROID_TV).await;
    running.stop().await;
}

#[tokio::test]
async fn the_home_screen_shows_the_android_tv_image_and_is_not_asked() {
    let http = FakeHttp::start().await;
    let mut running = Running::start(true, HOME, &http.url()).await;
    let shown = running
        .attributes_where(|a| a["source"] == "Android TV")
        .await;
    assert!(shown["media_title"].is_null(), "{shown}");
    running.shows(ANDROID_TV).await;
    tokio::time::sleep(SILENCE).await;
    assert!(http.requests().is_empty());
    running.stop().await;
}

#[tokio::test]
async fn without_the_internet_the_package_stays_and_commands_work() {
    // A port nobody listens on.
    let closed = std::net::TcpListener::bind("127.0.0.1:0").expect("a port");
    let store = format!("http://{}", closed.local_addr().expect("an address"));
    drop(closed);
    let mut running = Running::start(true, APP, &store).await;
    running.attributes_where(|a| a["source"] == APP).await;
    let entry = entry(&running.service.lookups(), APP).await;
    assert!(matches!(entry.pause, Some(Pause::Failed(_))), "{entry:?}");
    let command = json!({
        "entity_type": "media_player",
        "entity_id": running.id,
        "cmd_id": "home",
    });
    let response = running
        .remote
        .request("entity_command", Some(command))
        .await
        .expect("a response");
    assert_eq!(response["code"], 200);
    tokio::time::timeout(SOON, running.tv.wait_for(|r| r.keys.len() == 1))
        .await
        .expect("the key");
    assert_eq!(running.attributes().await["source"], APP);
    running.shows(ANDROID_TV).await;
    running.stop().await;
}

#[tokio::test]
async fn the_option_switched_off_stops_the_requests_and_hides_what_was_found() {
    let http = FakeHttp::start().await;
    knows(&http, APP, "Example App");
    knows(&http, OTHER, "Other App");
    let mut running = Running::start(true, APP, &http.url()).await;
    running
        .attributes_where(|a| a["source"] == "Example App")
        .await;
    let mut off = running.record.clone();
    off.options_mut().internet_metadata = false;
    running
        .store
        .devices()
        .replace(vec![off])
        .await
        .expect("stored");
    running.attributes_where(|a| a["source"] == APP).await;
    running.shows(ANDROID_TV).await;
    running.tv.set_app(OTHER);
    running.attributes_where(|a| a["source"] == OTHER).await;
    tokio::time::sleep(SILENCE).await;
    assert!(http.requests_to("/store/apps/details").len() == 1);
    running.stop().await;
}
