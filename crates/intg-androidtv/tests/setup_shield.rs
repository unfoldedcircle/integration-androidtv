//! The pairing of a SHIELD's apps in the setup (tasks 6.1 to 6.4 of the change shield-apps): after
//! the Android TV pairing, in the advanced setup, after a failure, in the menu action "Pair the
//! apps of a SHIELD", on the settings page and as the mark of the device page. Run by the SDK's
//! test client against simulated TVs and a simulated SHIELD, with the registry of the device
//! tasks following the store.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

mod support;

use std::sync::OnceLock;
use std::time::Duration;

use fake_tv::shield::{SHIELD_SERVICES, ShieldConfig, SimulatedShield};
use fake_tv::{PairingMode, SimulatedTv, TvConfig};
use intg_androidtv::device::registry::Devices;
use intg_androidtv::installed::file;
use intg_androidtv::setup::{flow, texts};
use intg_androidtv::shield::keeper;
use intg_androidtv::shield::setup::PAIR_SHIELD;
use intg_androidtv::store::{StoredIdentity, Tv, TvStore};
use serde_json::{Value, json};
use support::TestDir;
use support::devices::{SOON, TestHooks, shield_pairing};
use support::setup::{Routed, pooled, tv_setup};
use tokio::sync::oneshot;
use ucr_integration::Integration;
use ucr_integration::logging::LogHandle;
use ucr_integration::setup::{DeviceSetup, SetupErrorKind, SetupScript};
use ucr_integration_testing::{SetupPage, SetupResult, SetupSession, SetupStep, TestRemote};

const A: &str = "192.0.2.1";
const B: &str = "192.0.2.2";
const C: &str = "192.0.2.3";
const LIVING: &str = "0A1B2C3D4E01";
const KITCHEN: &str = "0A1B2C3D4E02";
const BEDROOM: &str = "0A1B2C3D4E03";
const CLIENT: &str = "0123456789abcdef";

const SHIELD_CODE: &str = "SHIELD code";
const FAILED: &str = "Installed apps not available";

/// The log output of the test program, installed once.
fn log() -> LogHandle {
    static LOG: OnceLock<LogHandle> = OnceLock::new();
    LOG.get_or_init(|| {
        ucr_integration::logging::init_with_level(ucr_integration::logging::Level::Info)
    })
    .clone()
}

/// A simulated TV that pairs, made by `manufacturer`, with the MAC address of `id`.
async fn simulated_tv(name: &str, id: &str, manufacturer: &str) -> SimulatedTv {
    let mac = id
        .as_bytes()
        .chunks(2)
        .map(|pair| std::str::from_utf8(pair).expect("ASCII"))
        .collect::<Vec<_>>()
        .join(":");
    let tv = SimulatedTv::start(TvConfig {
        name: name.to_owned(),
        mac,
        manufacturer: manufacturer.to_owned(),
        model: "SHIELD Android TV".to_owned(),
        ..TvConfig::default()
    })
    .await;
    tv.set_pairing(PairingMode::Pairs);
    tv
}

/// A SHIELD as a TV that pairs, at [`A`] in the network.
async fn shield_tv(network: &Routed) -> SimulatedTv {
    let tv = simulated_tv("Living room", LIVING, "NVIDIA").await;
    network.route(A, &tv);
    network.announce("Living room", A);
    tv
}

/// A configured TV with an Android TV pairing, made by `manufacturer`.
fn configured(id: &str, name: &str, address: &str, manufacturer: &str) -> Tv {
    let identity = pooled(0);
    let mut tv = Tv::new(id);
    tv.set_name(name);
    tv.set_address(address);
    tv.set_manufacturer(manufacturer);
    tv.set_identity(Some(StoredIdentity::new(
        identity.certificate_pem,
        identity.key_pem,
    )));
    tv
}

/// The driver with its setup flow, the store, a data directory and the registry of the device
/// tasks.
struct Running {
    addr: std::net::SocketAddr,
    store: TvStore,
    data: TestDir,
    devices: Option<Devices>,
    shutdown: Option<oneshot::Sender<()>>,
    _dir: TestDir,
}

impl Running {
    async fn start(tvs: Vec<Tv>, network: &Routed) -> Self {
        Self::with_data(tvs, network, TestDir::new()).await
    }

    async fn with_data(tvs: Vec<Tv>, network: &Routed, data: TestDir) -> Self {
        let dir = TestDir::new();
        let (store, _) = TvStore::open(dir.path()).await.expect("a store");
        store.devices().replace(tvs).await.expect("stored");
        let setup = tv_setup(network, &store).with_data_dir(data.path());
        let integration = Integration::builder(intg_androidtv::metadata().expect("metadata"))
            .listen(([127, 0, 0, 1], 0))
            .mdns(false)
            .heartbeat(Duration::from_secs(3600), Duration::from_secs(7200))
            .setup(flow(setup, log()))
            .bind()
            .await
            .expect("bind");
        let addr = integration.local_addr();
        let handle = integration.handle();
        let devices = Devices::start_with_data_dir(
            handle.clone(),
            store.clone(),
            TestHooks::default(),
            network.devices(handle.discovery()),
            Some(data.path().to_path_buf()),
        );
        let (shutdown, stop) = oneshot::channel::<()>();
        tokio::spawn(integration.run_until(async {
            let _ = stop.await;
        }));
        Self {
            addr,
            store,
            data,
            devices: Some(devices),
            shutdown: Some(shutdown),
            _dir: dir,
        }
    }

    async fn remote(&self) -> TestRemote {
        TestRemote::connect(self.addr).await.expect("connect")
    }

    fn get(&self, id: &str) -> Tv {
        self.store.get(id).expect("the TV")
    }

    /// The kept list of the TV, if there is one.
    fn kept(&self, id: &str) -> Option<Vec<String>> {
        let dir = keeper::dir_of(self.data.path(), id).expect("a plain name");
        file::load(&dir).0.map(|apps| apps.source_list())
    }

    async fn stop(mut self) {
        if let Some(devices) = self.devices.take() {
            devices.stop().await;
        }
        if let Some(shutdown) = self.shutdown.take() {
            let _ = shutdown.send(());
        }
    }
}

/// The next page with this English title; the pages of the driver's waits before it are passed
/// over.
async fn page(setup: &mut SetupSession<'_>, title: &str) -> SetupPage {
    loop {
        let step = tokio::time::timeout(SOON * 4, setup.next())
            .await
            .unwrap_or_else(|_| panic!("no page `{title}` in time"))
            .expect("a step");
        match step {
            SetupStep::Page(page) if page.title() == title => return page,
            SetupStep::Page(page) if page.is_confirmation() => {}
            SetupStep::Page(page) => panic!(
                "the page `{}` instead of `{title}`: {:?}",
                page.title(),
                page.raw()
            ),
            SetupStep::Done(result) => {
                panic!("the setup ended with {result:?} instead of `{title}`")
            }
        }
    }
}

/// The result of the setup; the pages of the driver's waits before it are passed over.
async fn result(setup: &mut SetupSession<'_>) -> SetupResult {
    loop {
        let step = tokio::time::timeout(SOON * 4, setup.next())
            .await
            .expect("a result in time")
            .expect("a step");
        match step {
            SetupStep::Done(result) => return result,
            SetupStep::Page(page) if page.is_confirmation() => {}
            SetupStep::Page(page) => panic!("the page `{}` instead of the result", page.title()),
        }
    }
}

/// The intro values of the advanced setup.
fn advanced() -> Value {
    json!({ "uc.expert": "true" })
}

/// A first setup up to the page after the Android TV pairing: the TV at [`A`] chosen, its code
/// entered.
async fn paired_tv(setup: &mut SetupSession<'_>, tv: &SimulatedTv, expert: bool) {
    if expert {
        page(setup, "Advanced setup").await;
        setup
            .answer(json!({ "uc.mode": "search" }))
            .await
            .expect("mode");
    }
    page(setup, "Select your device").await;
    setup
        .answer(json!({ "uc.choice": LIVING }))
        .await
        .expect("chosen");
    page(setup, "Pairing code").await;
    let code = tv.shown_code().expect("the TV shows a code");
    setup
        .answer(json!({ "pin": code }))
        .await
        .expect("answered");
}

/// Waits for the SHIELD's code page and enters `code`, or the code the SHIELD shows.
async fn shield_code(
    setup: &mut SetupSession<'_>,
    shield: &SimulatedShield,
    code: Option<&str>,
) -> SetupPage {
    let page = page(setup, SHIELD_CODE).await;
    let shown = shield.shown_code().expect("the SHIELD shows a code");
    let code = code.map_or(shown, str::to_owned);
    setup
        .answer(json!({ "shield_code": code }))
        .await
        .expect("answered");
    page
}

/// A code of the right form that is not the one the SHIELD shows.
fn wrong(shield: &SimulatedShield) -> String {
    let shown = shield.shown_code().expect("a code");
    if shown == "000000" {
        "111111".to_owned()
    } else {
        "000000".to_owned()
    }
}

/// Waits until the SHIELD has no open connection.
async fn closed(shield: &SimulatedShield) {
    tokio::time::timeout(SOON, shield.wait_for(|record| record.open == 0))
        .await
        .expect("the SHIELD's connection is closed");
}

// --- 6.1 The SHIELD pairing after the reading ---

/// `driver-setup` "A SHIELD is paired for its installed apps in the setup", `device-pairing` "A
/// SHIELD's apps are paired with the code the SHIELD shows".
#[tokio::test]
async fn a_new_shield_is_paired_for_its_apps_and_its_list_is_kept() {
    let network = Routed::new();
    let tv = shield_tv(&network).await;
    let shield = SimulatedShield::start(ShieldConfig::default()).await;
    network.route_shield(A, &shield);
    let running = Running::start(Vec::new(), &network).await;
    let mut remote = running.remote().await;
    let mut setup = remote.start_setup(false, json!({})).await.expect("started");
    paired_tv(&mut setup, &tv, false).await;

    let code_page = page(&mut setup, SHIELD_CODE).await;
    assert_eq!(code_page.field_ids(), ["shield_info", "shield_code"]);
    let field = code_page.field("shield_code").expect("the code field");
    assert_eq!(field["field"]["text"]["regex"], "^[0-9]{6}$", "{field}");
    let note = code_page.field("shield_info").expect("the note");
    assert_eq!(
        note["field"]["label"]["value"]["en"],
        "Enter the code shown on Living room for its installed apps.",
        "{note}"
    );
    let code = shield.shown_code().expect("the SHIELD shows a code");
    setup
        .answer(json!({ "shield_code": code }))
        .await
        .expect("answered");
    assert_eq!(result(&mut setup).await, SetupResult::Completed);

    let stored = running.get(LIVING);
    assert!(stored.identity().is_some(), "the Android TV pairing");
    let pairing = stored.shield().expect("the SHIELD pairing");
    assert!(!pairing.needs_pairing());
    assert_eq!(
        pairing.fingerprint(),
        shield_remote::Fingerprint::of(shield.certificate())
    );
    assert_eq!(shield.paired_clients(), [pairing.client_id()]);
    assert!(pairing.load().is_ok(), "the identity the SHIELD issued");
    assert!(
        stored.options().store_fallback,
        "the option for the Play Store"
    );
    assert_eq!(
        running.kept(LIVING),
        Some(vec![
            "Kodi".to_owned(),
            "Netflix".to_owned(),
            "YouTube".to_owned()
        ])
    );
    // The setup closed its connection; the hello named the client name of the pairing.
    let record = shield.record();
    assert_eq!(record.pairings, 1);
    assert_eq!(record.hellos[0].0, support::setup::CLIENT_NAME);
    running.stop().await;
}

/// `driver-setup` "The advanced setup can leave a SHIELD's apps out".
#[tokio::test]
async fn the_advanced_setup_leaves_the_apps_out_when_the_checkbox_is_cleared() {
    let network = Routed::new();
    let tv = shield_tv(&network).await;
    let shield = SimulatedShield::start(ShieldConfig::default()).await;
    network.route_shield(A, &shield);
    let running = Running::start(Vec::new(), &network).await;
    let mut remote = running.remote().await;
    let mut setup = remote
        .start_setup(false, advanced())
        .await
        .expect("started");
    paired_tv(&mut setup, &tv, true).await;

    let offer = page(&mut setup, "Installed apps of the SHIELD").await;
    assert_eq!(offer.field_ids(), ["shield_note", "shield_apps"]);
    let checkbox = offer.field("shield_apps").expect("the checkbox");
    assert_eq!(checkbox["field"]["checkbox"]["value"], true, "{checkbox}");
    setup
        .answer(json!({ "shield_apps": "false" }))
        .await
        .expect("answered");
    let settings = page(&mut setup, "TV options").await;
    assert!(!settings.field_ids().contains(&"shield_apps"));
    assert!(!settings.field_ids().contains(&"store_fallback"));
    setup
        .answer(json!({ "volume_step": "10" }))
        .await
        .expect("answered");
    assert_eq!(result(&mut setup).await, SetupResult::Completed);

    assert!(running.get(LIVING).shield().is_none());
    assert_eq!(shield.record().connections, 0, "no second code");
    assert!(network.shield_attempts().is_empty());
    running.stop().await;
}

/// `driver-setup` "A SHIELD with apps has the option for the Play Store": shown with the apps on
/// the settings page of the same setup, and stored.
#[tokio::test]
async fn the_advanced_setup_pairs_the_apps_and_shows_their_options() {
    let network = Routed::new();
    let tv = shield_tv(&network).await;
    let shield = SimulatedShield::start(ShieldConfig::default()).await;
    network.route_shield(A, &shield);
    let running = Running::start(Vec::new(), &network).await;
    let mut remote = running.remote().await;
    let mut setup = remote
        .start_setup(false, advanced())
        .await
        .expect("started");
    paired_tv(&mut setup, &tv, true).await;
    page(&mut setup, "Installed apps of the SHIELD").await;
    setup
        .answer(json!({ "shield_apps": "true" }))
        .await
        .expect("answered");
    shield_code(&mut setup, &shield, None).await;

    let settings = page(&mut setup, "TV options").await;
    let fields = settings.field_ids();
    assert_eq!(
        fields[fields.len() - 2..],
        ["shield_apps", "store_fallback"]
    );
    for id in ["shield_apps", "store_fallback"] {
        let field = settings.field(id).expect("the field");
        assert_eq!(field["field"]["checkbox"]["value"], true, "{field}");
    }
    let label = &settings.field("store_fallback").expect("the field")["label"];
    assert_eq!(
        label["en"],
        "Open an app through the Play Store when the SHIELD's app service is not connected (the \
         Play Store may show the app's page first)"
    );
    setup
        .answer(json!({
            "volume_step": "10",
            "shield_apps": "true",
            "store_fallback": "false"
        }))
        .await
        .expect("answered");
    assert_eq!(result(&mut setup).await, SetupResult::Completed);

    let stored = running.get(LIVING);
    assert!(stored.shield().is_some());
    assert!(!stored.options().store_fallback);
    running.stop().await;
}

/// `device-pairing` "A wrong or expired SHIELD code is followed by a new one": a wrong code.
#[tokio::test]
async fn a_wrong_code_is_followed_by_a_new_code_and_a_message() {
    let network = Routed::new();
    let tv = shield_tv(&network).await;
    let shield = SimulatedShield::start(ShieldConfig::default()).await;
    network.route_shield(A, &shield);
    let running = Running::start(Vec::new(), &network).await;
    let mut remote = running.remote().await;
    let mut setup = remote.start_setup(false, json!({})).await.expect("started");
    paired_tv(&mut setup, &tv, false).await;

    page(&mut setup, SHIELD_CODE).await;
    let first = shield.shown_code().expect("a code");
    setup
        .answer(json!({ "shield_code": wrong(&shield) }))
        .await
        .expect("answered");
    let again = shield_code(&mut setup, &shield, None).await;
    assert_eq!(
        again.error_message(),
        Some("This was not the code: Living room shows a new one.")
    );
    assert_eq!(result(&mut setup).await, SetupResult::Completed);
    assert!(running.get(LIVING).shield().is_some());
    assert_eq!(shield.record().pairings, 1);
    assert_ne!(shield.shown_code(), Some(first));
    running.stop().await;
}

/// `device-pairing` "A wrong or expired SHIELD code is followed by a new one": a code that
/// expires while the page waits.
#[tokio::test]
async fn an_expired_code_is_followed_by_a_new_code_and_a_message() {
    let network = Routed::new();
    let tv = shield_tv(&network).await;
    let shield = SimulatedShield::start(ShieldConfig {
        code_lifetime: Duration::from_secs(1),
        ..ShieldConfig::default()
    })
    .await;
    network.route_shield(A, &shield);
    let running = Running::start(Vec::new(), &network).await;
    let mut remote = running.remote().await;
    let mut setup = remote.start_setup(false, json!({})).await.expect("started");
    paired_tv(&mut setup, &tv, false).await;

    page(&mut setup, SHIELD_CODE).await;
    // Not answered: the code expires, and the SHIELD shows a new one.
    let again = shield_code(&mut setup, &shield, None).await;
    assert_eq!(
        again.error_message(),
        Some("The code expired: Living room shows a new one.")
    );
    assert_eq!(result(&mut setup).await, SetupResult::Completed);
    assert!(running.get(LIVING).shield().is_some());
    running.stop().await;
}

/// `device-pairing` "A wrong or expired SHIELD code is followed by a new one": a code replaced by
/// another client's request.
#[tokio::test]
async fn a_code_replaced_by_another_device_is_followed_by_a_new_code() {
    let network = Routed::new();
    let tv = shield_tv(&network).await;
    let shield = SimulatedShield::start(ShieldConfig::default()).await;
    network.route_shield(A, &shield);
    let running = Running::start(Vec::new(), &network).await;
    let mut remote = running.remote().await;
    let mut setup = remote.start_setup(false, json!({})).await.expect("started");
    paired_tv(&mut setup, &tv, false).await;

    page(&mut setup, SHIELD_CODE).await;
    let options = shield_remote::Options::new("another device");
    let other = shield_remote::Client::connect(shield.address(), shield.port(), options)
        .await
        .expect("connected");
    other.request_code().await.expect("a code for the other");
    let again = shield_code(&mut setup, &shield, None).await;
    assert_eq!(
        again.error_message(),
        Some("Another device asked for a code: Living room shows a new one.")
    );
    assert_eq!(result(&mut setup).await, SetupResult::Completed);
    assert!(running.get(LIVING).shield().is_some());
    drop(other);
    running.stop().await;
}

/// `driver-setup` "A failed SHIELD pairing does not lose the TV": five codes, then continue.
#[tokio::test]
async fn five_wrong_codes_end_on_the_page_to_continue_without_the_apps() {
    let network = Routed::new();
    let tv = shield_tv(&network).await;
    let shield = SimulatedShield::start(ShieldConfig::default()).await;
    network.route_shield(A, &shield);
    let running = Running::start(Vec::new(), &network).await;
    let mut remote = running.remote().await;
    let mut setup = remote.start_setup(false, json!({})).await.expect("started");
    paired_tv(&mut setup, &tv, false).await;

    for _ in 0..5 {
        page(&mut setup, SHIELD_CODE).await;
        setup
            .answer(json!({ "shield_code": wrong(&shield) }))
            .await
            .expect("answered");
    }
    let failed = page(&mut setup, FAILED).await;
    let message = failed.raw()["require_user_action"]["confirmation"]["message1"]["en"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    assert_eq!(
        message,
        "The installed apps of Living room could not be set up: Too many wrong codes. Continue \
         to use the TV with the built-in app list. You can pair the apps later with \"Pair the \
         apps of a SHIELD\".",
        "{:?}",
        failed.raw()
    );
    setup.confirm().await.expect("continued");
    assert_eq!(result(&mut setup).await, SetupResult::Completed);

    let stored = running.get(LIVING);
    assert!(stored.identity().is_some(), "the TV is kept");
    assert!(stored.shield().is_none());
    assert!(shield.paired_clients().is_empty());
    assert_eq!(running.kept(LIVING), None);
    closed(&shield).await;
    running.stop().await;
}

/// `driver-setup` "A failed SHIELD pairing does not lose the TV": a SHIELD whose service does not
/// answer, continued.
#[tokio::test]
async fn a_shield_that_does_not_answer_is_stored_with_the_built_in_apps() {
    let network = Routed::new();
    let tv = shield_tv(&network).await;
    let running = Running::start(Vec::new(), &network).await;
    let mut remote = running.remote().await;
    let mut setup = remote.start_setup(false, json!({})).await.expect("started");
    paired_tv(&mut setup, &tv, false).await;

    let failed = page(&mut setup, FAILED).await;
    let message = failed.raw()["require_user_action"]["confirmation"]["message1"]["de_DE"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    assert!(
        message.contains(": Der SHIELD hat nicht geantwortet. "),
        "{message}"
    );
    setup.confirm().await.expect("continued");
    assert_eq!(result(&mut setup).await, SetupResult::Completed);
    assert!(running.get(LIVING).shield().is_none());
    assert_eq!(network.shield_attempts(), [A]);
    running.stop().await;
}

/// A declined page after a failure ends the setup, and nothing is stored.
#[tokio::test]
async fn declining_after_a_failure_ends_the_setup_without_the_tv() {
    let network = Routed::new();
    let tv = shield_tv(&network).await;
    let running = Running::start(Vec::new(), &network).await;
    let mut remote = running.remote().await;
    let mut setup = remote.start_setup(false, json!({})).await.expect("started");
    paired_tv(&mut setup, &tv, false).await;

    page(&mut setup, FAILED).await;
    setup.decline().await.expect("declined");
    assert!(matches!(result(&mut setup).await, SetupResult::Failed(_)));
    assert!(running.store.get(LIVING).is_none());
    running.stop().await;
}

/// A SHIELD whose service does not offer the apps: the page after a failure says so.
#[tokio::test]
async fn a_shield_without_its_apps_service_ends_on_the_page_to_continue() {
    let network = Routed::new();
    let tv = shield_tv(&network).await;
    let shield = SimulatedShield::start(ShieldConfig {
        services: SHIELD_SERVICES & !8192,
        ..ShieldConfig::default()
    })
    .await;
    network.route_shield(A, &shield);
    let running = Running::start(Vec::new(), &network).await;
    let mut remote = running.remote().await;
    let mut setup = remote.start_setup(false, json!({})).await.expect("started");
    paired_tv(&mut setup, &tv, false).await;

    let failed = page(&mut setup, FAILED).await;
    let message = failed.raw()["require_user_action"]["confirmation"]["message1"]["en"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    assert!(
        message.contains(": The SHIELD does not offer its apps. "),
        "{message}"
    );
    assert!(shield.shown_code().is_none(), "no code was asked for");
    setup.confirm().await.expect("continued");
    assert_eq!(result(&mut setup).await, SetupResult::Completed);
    assert!(running.get(LIVING).shield().is_none());
    running.stop().await;
}

/// `driver-setup` "A SHIELD is paired for its installed apps in the setup", another TV.
#[tokio::test]
async fn a_tv_of_another_manufacturer_is_never_connected_on_the_shield_port() {
    let network = Routed::new();
    let tv = simulated_tv("Living room", LIVING, "Philips").await;
    network.route(A, &tv);
    network.announce("Living room", A);
    let shield = SimulatedShield::start(ShieldConfig::default()).await;
    network.route_shield(A, &shield);
    let running = Running::start(Vec::new(), &network).await;
    let mut remote = running.remote().await;
    let mut setup = remote
        .start_setup(false, advanced())
        .await
        .expect("started");
    paired_tv(&mut setup, &tv, true).await;
    // No offer, no code: the settings page follows the pairing.
    page(&mut setup, "TV options").await;
    setup
        .answer(json!({ "volume_step": "10" }))
        .await
        .expect("answered");
    assert_eq!(result(&mut setup).await, SetupResult::Completed);

    assert!(running.get(LIVING).shield().is_none());
    assert!(network.shield_attempts().is_empty());
    assert_eq!(shield.record().connections, 0);
    running.stop().await;
}

/// The page of the SHIELD pairing on which a setup is aborted.
#[derive(Debug, Clone, Copy)]
enum Abort {
    Offer,
    Connecting,
    Code,
    Reading,
    Failed,
}

/// An abort on the page stores nothing, keeps no list, and closes the SHIELD's connection.
async fn abort_on(at: Abort) {
    let network = Routed::new();
    let tv = shield_tv(&network).await;
    // Without apps the SHIELD does not answer the list: the reading page waits.
    let apps = if matches!(at, Abort::Reading) {
        Vec::new()
    } else {
        ShieldConfig::default().apps
    };
    let shield = SimulatedShield::start(ShieldConfig {
        apps,
        ..ShieldConfig::default()
    })
    .await;
    match at {
        Abort::Connecting => network.hang_shield(A),
        Abort::Failed => {}
        _ => network.route_shield(A, &shield),
    }
    let running = Running::start(Vec::new(), &network).await;
    let mut remote = running.remote().await;
    let expert = matches!(at, Abort::Offer);
    let intro = if expert { advanced() } else { json!({}) };
    let mut setup = remote.start_setup(false, intro).await.expect("started");
    paired_tv(&mut setup, &tv, expert).await;
    let title = match at {
        Abort::Offer => "Installed apps of the SHIELD",
        Abort::Connecting => "Connecting to the SHIELD",
        Abort::Code => SHIELD_CODE,
        Abort::Reading => {
            shield_code(&mut setup, &shield, None).await;
            "Reading the apps"
        }
        Abort::Failed => FAILED,
    };
    page(&mut setup, title).await;
    setup.abort().await.expect("aborted");
    // The conversation is dropped with the setup, and with it the SHIELD's connection.
    closed(&shield).await;
    assert!(running.store.get(LIVING).is_none(), "{at:?}");
    assert_eq!(running.kept(LIVING), None, "{at:?}");
    running.stop().await;
}

#[tokio::test]
async fn an_abort_on_the_offer_stores_nothing() {
    abort_on(Abort::Offer).await;
}

#[tokio::test]
async fn an_abort_while_connecting_stores_nothing() {
    abort_on(Abort::Connecting).await;
}

#[tokio::test]
async fn an_abort_on_the_code_page_stores_nothing() {
    abort_on(Abort::Code).await;
}

#[tokio::test]
async fn an_abort_while_reading_the_apps_stores_nothing() {
    abort_on(Abort::Reading).await;
}

#[tokio::test]
async fn an_abort_on_the_page_after_a_failure_stores_nothing() {
    abort_on(Abort::Failed).await;
}

// --- 6.2 The menu action, 6.4 the mark ---

/// The ids of the actions of the menu of a reconfiguration.
async fn menu(running: &Running) -> Vec<String> {
    let mut remote = running.remote().await;
    let mut setup = remote.start_setup(true, json!({})).await.expect("started");
    let menu = page(&mut setup, "Configuration mode").await;
    let items = menu
        .items("uc.action")
        .into_iter()
        .map(str::to_owned)
        .collect();
    setup.abort().await.expect("aborted");
    items
}

/// `driver-setup` "A configured SHIELD can be paired for its apps": offered only while a SHIELD
/// is configured, also outside the advanced setup. The driver offers it always; the SDK leaves it
/// out while it applies to no configured TV (`DeviceSetup::action_applies`).
#[tokio::test]
async fn the_action_is_offered_only_while_a_shield_is_configured() {
    let network = Routed::new();
    let other = configured(KITCHEN, "Kitchen", B, "Philips");
    let running = Running::start(vec![other.clone()], &network).await;
    assert_eq!(
        menu(&running).await,
        ["configure", "add", "remove", "reset", "pair_again"]
    );

    let shield = configured(LIVING, "Living room", A, "NVIDIA");
    running
        .store
        .devices()
        .replace(vec![other, shield])
        .await
        .expect("stored");
    assert_eq!(
        menu(&running).await,
        [
            "configure",
            "add",
            "remove",
            "reset",
            "pair_again",
            PAIR_SHIELD
        ]
    );
    running.stop().await;
}

/// Chooses the action.
async fn action(setup: &mut SetupSession<'_>) {
    page(setup, "Configuration mode").await;
    setup
        .answer(json!({ "uc.action": PAIR_SHIELD }))
        .await
        .expect("the action");
}

/// Chooses the action and the TV on its device page, which is returned. Several SHIELDs are
/// configured: with one, the SDK shows no device page.
async fn choose(setup: &mut SetupSession<'_>, id: &str) -> SetupPage {
    action(setup).await;
    let devices = page(setup, "Pair the apps of a SHIELD").await;
    setup
        .answer(json!({ "uc.device": id }))
        .await
        .expect("chosen");
    devices
}

/// `driver-setup` "A configured SHIELD can be paired for its apps": a SHIELD set up before this
/// version keeps its pairing, entities and options.
#[tokio::test]
async fn a_shield_set_up_before_pairs_its_apps_from_the_menu() {
    let network = Routed::new();
    let shield = SimulatedShield::start(ShieldConfig::default()).await;
    network.route_shield(A, &shield);
    let mut tv = configured(LIVING, "Living room", A, "NVIDIA");
    tv.options_mut().cast_media_info = true;
    let before = tv.clone();
    let running = Running::start(vec![tv], &network).await;
    let mut remote = running.remote().await;
    let mut setup = remote.start_setup(true, json!({})).await.expect("started");
    action(&mut setup).await;
    shield_code(&mut setup, &shield, None).await;
    assert_eq!(result(&mut setup).await, SetupResult::Completed);

    let stored = running.get(LIVING);
    assert_eq!(
        stored.identity(),
        before.identity(),
        "the Android TV pairing"
    );
    assert_eq!(stored.name(), "Living room");
    assert!(stored.options().cast_media_info);
    let pairing = stored.shield().expect("the SHIELD pairing");
    assert_eq!(shield.paired_clients(), [pairing.client_id()]);
    assert_eq!(
        running.kept(LIVING),
        Some(vec![
            "Kodi".to_owned(),
            "Netflix".to_owned(),
            "YouTube".to_owned()
        ])
    );
    running.stop().await;
}

/// `driver-setup` "A SHIELD that forgot the apps pairing is marked" and `device-pairing` "Each
/// SHIELD pairing has its own client identifier": the marked SHIELD is preselected, paired again
/// under its client identifier, and the mark goes.
#[tokio::test]
async fn a_marked_shield_is_preselected_and_paired_again_under_its_client_identifier() {
    let network = Routed::new();
    let shield = SimulatedShield::start(ShieldConfig::default()).await;
    network.route_shield(A, &shield);
    let mut tv = configured(LIVING, "Living room", A, "NVIDIA");
    let mut pairing = shield_pairing(&shield, CLIENT);
    pairing.set_needs_pairing(true);
    tv.set_shield(Some(pairing.clone()));
    let other = configured(KITCHEN, "Kitchen", B, "Philips");
    let bedroom = configured(BEDROOM, "Bedroom", C, "NVIDIA");
    let running = Running::start(vec![other, bedroom, tv], &network).await;
    // A pairing of another tool under its own identifier stays.
    let _ = shield.issue_for("fedcba9876543210");

    let mut remote = running.remote().await;
    let mut setup = remote.start_setup(true, json!({})).await.expect("started");
    let devices = choose(&mut setup, LIVING).await;
    let dropdown = &devices.field("uc.device").expect("the devices")["field"]["dropdown"];
    let labels: Vec<&str> = dropdown["items"]
        .as_array()
        .expect("items")
        .iter()
        .map(|item| item["label"]["en"].as_str().unwrap_or_default())
        .collect();
    assert_eq!(
        labels,
        [
            format!("Bedroom ({BEDROOM})"),
            format!(
                "! Living room ({LIVING}): pair the apps of the SHIELD again: the SHIELD no \
                 longer knows the pairing"
            )
        ]
    );
    assert_eq!(dropdown["value"], LIVING, "preselected");
    shield_code(&mut setup, &shield, None).await;
    assert_eq!(result(&mut setup).await, SetupResult::Completed);

    let stored = running.get(LIVING);
    let paired = stored.shield().expect("the SHIELD pairing");
    assert_eq!(paired.client_id(), CLIENT);
    assert!(!paired.needs_pairing(), "the mark is gone");
    assert!(!paired.same_pairing(&pairing), "a new identity");
    assert_eq!(shield.paired_clients(), [CLIENT, "fedcba9876543210"]);
    running.stop().await;
}

/// `driver-setup` "A configured SHIELD can be paired for its apps": another TV next to a SHIELD
/// is not offered for the action. With two SHIELDs the device page lists only them; with one the
/// SDK shows no device page and the SHIELD's pairing begins at once.
#[tokio::test]
async fn another_tv_next_to_a_shield_is_not_offered() {
    let network = Routed::new();
    let shield = SimulatedShield::start(ShieldConfig::default()).await;
    network.route_shield(A, &shield);
    let other = configured(KITCHEN, "Kitchen", B, "Philips");
    let tvs = vec![
        configured(LIVING, "Living room", A, "NVIDIA"),
        other.clone(),
        configured(BEDROOM, "Bedroom", C, "NVIDIA"),
    ];
    let running = Running::start(tvs, &network).await;
    let mut remote = running.remote().await;
    let mut setup = remote.start_setup(true, json!({})).await.expect("started");
    let devices = choose(&mut setup, LIVING).await;
    assert_eq!(devices.items("uc.device"), [LIVING, BEDROOM]);
    setup.abort().await.expect("aborted");
    drop(remote);

    running
        .store
        .devices()
        .replace(vec![
            configured(LIVING, "Living room", A, "NVIDIA"),
            other.clone(),
        ])
        .await
        .expect("stored");
    let mut remote = running.remote().await;
    let mut setup = remote.start_setup(true, json!({})).await.expect("started");
    action(&mut setup).await;
    shield_code(&mut setup, &shield, None).await;
    assert_eq!(result(&mut setup).await, SetupResult::Completed);
    assert!(running.get(LIVING).shield().is_some());
    assert_eq!(running.get(KITCHEN), other);
    running.stop().await;
}

/// The answer for a choice that should not happen: the driver's part of the setup, given another
/// TV for the action, ends with a message and connects to nothing.
#[tokio::test]
async fn the_action_for_another_tv_ends_with_a_message() {
    let network = Routed::new();
    let other = configured(KITCHEN, "Kitchen", B, "Philips");
    let running = Running::start(vec![other.clone()], &network).await;
    let setup = tv_setup(&network, &running.store);
    let error = setup
        .action(&mut SetupScript::new().ui(), PAIR_SHIELD, Some(other))
        .await
        .expect_err("not a SHIELD");
    assert_eq!(error.kind(), SetupErrorKind::Other);
    let message = error
        .message()
        .and_then(|m| m.get("en"))
        .unwrap_or_default();
    assert_eq!(
        message,
        "Kitchen is not an NVIDIA SHIELD that offers its installed apps."
    );
    assert!(network.shield_attempts().is_empty());
    running.stop().await;
}

/// `action_applies`: "Pair the apps of a SHIELD" applies to the SHIELDs only, "Pair again" to every
/// TV.
#[tokio::test]
async fn the_shield_action_applies_to_shields_only() {
    let network = Routed::new();
    let running = Running::start(Vec::new(), &network).await;
    let setup = tv_setup(&network, &running.store);
    let shield = configured(LIVING, "Living room", A, "NVIDIA");
    let other = configured(KITCHEN, "Kitchen", B, "Philips");
    assert!(setup.action_applies(PAIR_SHIELD, &shield));
    assert!(!setup.action_applies(PAIR_SHIELD, &other));
    assert!(setup.action_applies("pair_again", &shield));
    assert!(setup.action_applies("pair_again", &other));
    running.stop().await;
}

/// The action for a SHIELD whose service does not offer the apps ends with the same message, and
/// a failure of another kind changes nothing after the user continues.
#[tokio::test]
async fn the_action_ends_without_a_change_after_a_failure() {
    let network = Routed::new();
    let without_apps = SimulatedShield::start(ShieldConfig {
        services: SHIELD_SERVICES & !8192,
        ..ShieldConfig::default()
    })
    .await;
    network.route_shield(A, &without_apps);
    let tv = configured(LIVING, "Living room", A, "NVIDIA");
    let running = Running::start(vec![tv.clone()], &network).await;
    let setup = tv_setup(&network, &running.store);
    let script = SetupScript::new().wait("shield.connecting");
    let error = setup
        .action(&mut script.ui(), PAIR_SHIELD, Some(tv.clone()))
        .await
        .expect_err("no apps");
    let message = error
        .message()
        .and_then(|m| m.get("en"))
        .unwrap_or_default();
    assert_eq!(
        message,
        "Living room is not an NVIDIA SHIELD that offers its installed apps."
    );

    // Nothing answers at the address: the page after a failure, then nothing changes.
    let mut gone = tv.clone();
    gone.set_address(B);
    // Refused at once: the page of the wait is not shown.
    let script = SetupScript::new().confirm("shield.failed");
    let changed = setup
        .action(&mut script.ui(), PAIR_SHIELD, Some(gone))
        .await
        .expect("continued");
    assert!(changed.is_none());
    assert!(script.is_done());
    running.stop().await;
}

// --- 6.3 The settings page ---

/// Configures the TV on the settings page of the advanced setup with `values`, and returns the
/// page.
async fn configure(running: &Running, values: Value) -> SetupPage {
    let mut remote = running.remote().await;
    let mut setup = remote.start_setup(true, advanced()).await.expect("started");
    page(&mut setup, "Configuration mode").await;
    setup
        .answer(json!({ "uc.action": "configure" }))
        .await
        .expect("configure");
    // The page about the TV first (design D7 of the change voice-by-support).
    page(&mut setup, "About this TV").await;
    setup.answer(json!({})).await.expect("answered");
    let settings = page(&mut setup, "TV options").await;
    setup.answer(values).await.expect("answered");
    assert_eq!(result(&mut setup).await, SetupResult::Completed);
    settings
}

/// `driver-setup` "A SHIELD with apps has the option for the Play Store": off, then on again.
#[tokio::test]
async fn the_option_for_the_play_store_is_stored_off_and_on() {
    let network = Routed::new();
    let shield = SimulatedShield::start(ShieldConfig::default()).await;
    let mut tv = configured(LIVING, "Living room", A, "NVIDIA");
    tv.set_shield(Some(shield_pairing(&shield, CLIENT)));
    let running = Running::start(vec![tv], &network).await;

    let values = json!({ "volume_step": "10", "shield_apps": "true", "store_fallback": "false" });
    let settings = configure(&running, values).await;
    let field = settings.field("store_fallback").expect("the option");
    assert_eq!(field["field"]["checkbox"]["value"], true, "{field}");
    assert!(!running.get(LIVING).options().store_fallback);
    assert!(running.get(LIVING).shield().is_some());

    let values = json!({ "volume_step": "10", "shield_apps": "true", "store_fallback": "true" });
    let settings = configure(&running, values).await;
    let field = settings.field("store_fallback").expect("the option");
    assert_eq!(field["field"]["checkbox"]["value"], false, "{field}");
    assert!(running.get(LIVING).options().store_fallback);
    running.stop().await;
}

/// `driver-setup` "A SHIELD's apps can be turned off" and `device-configuration` "Removing a
/// SHIELD's apps removes the pairing on the SHIELD".
#[tokio::test]
async fn clearing_the_apps_removes_the_pairing_on_the_shield_and_the_kept_list() {
    let network = Routed::new();
    let shield = SimulatedShield::start(ShieldConfig::default()).await;
    network.route_shield(A, &shield);
    let mut tv = configured(LIVING, "Living room", A, "NVIDIA");
    tv.set_shield(Some(shield_pairing(&shield, CLIENT)));
    let data = TestDir::new();
    let dir = keeper::dir_of(data.path(), LIVING).expect("a plain name");
    let apps = intg_androidtv::installed::list::InstalledApps::of_names([(
        "org.xbmc.kodi".to_owned(),
        "Kodi".to_owned(),
    )]);
    file::store(&dir, &apps, std::time::SystemTime::now()).expect("kept");
    let running = Running::with_data(vec![tv], &network, data).await;
    assert_eq!(running.kept(LIVING), Some(vec!["Kodi".to_owned()]));

    let values = json!({ "volume_step": "10", "shield_apps": "false", "store_fallback": "true" });
    configure(&running, values).await;
    assert!(running.get(LIVING).shield().is_none());
    tokio::time::timeout(SOON, shield.wait_for(|record| record.unpairs == 1))
        .await
        .expect("the SHIELD forgot the pairing");
    support::eventually("the kept list is deleted", || !dir.exists()).await;
    assert!(shield.paired_clients().is_empty());

    // Without a SHIELD pairing the page has neither field.
    let settings = configure(&running, json!({ "volume_step": "10" })).await;
    assert!(!settings.field_ids().contains(&"shield_apps"));
    assert!(!settings.field_ids().contains(&"store_fallback"));
    running.stop().await;
}

/// The texts of the setup are in the catalog (task 6.5): the menu entry in German and French.
#[test]
fn the_menu_entry_is_in_german_and_french() {
    let texts = texts::catalog().expect("a catalog");
    let entry = texts.text("menu.pair_shield");
    assert_eq!(entry.get("en"), Some("Pair the apps of a SHIELD"));
    assert_eq!(entry.get("de_DE"), Some("Die Apps eines SHIELD koppeln"));
    assert_eq!(
        entry.get("fr_FR"),
        Some("Appairer les applications d'un SHIELD")
    );
}
