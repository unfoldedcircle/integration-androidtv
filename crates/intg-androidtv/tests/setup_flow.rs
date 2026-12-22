//! The setup of the driver end to end (tasks 6.4 and 7.1 of the change setup-flow, task 4.5 of the
//! change voice-by-support): the SDK's standard flow with the driver's part, run by the SDK's test client against simulated TVs that
//! pair, with the registry of the device tasks following the store, and the media players of the
//! TVs the setup stores.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

mod support;

use std::path::Path;
use std::sync::OnceLock;
use std::time::Duration;

use fake_tv::shield::{ShieldConfig, SimulatedShield};
use fake_tv::{PairingMode, Rejection, SimulatedTv, TvConfig};
use intg_androidtv::apps::Apps;
use intg_androidtv::device::registry::Devices;
use intg_androidtv::device::view::DeviceHooks;
use intg_androidtv::entities::MediaPlayers;
use intg_androidtv::profiles::Profiles;
use intg_androidtv::setup::flow;
use intg_androidtv::store::{StoredIdentity, Tv, TvStore};
use serde_json::{Value, json};
use support::TestDir;
use support::devices::{SOON, TestHooks, button, sensor};
use support::setup::{Routed, pooled, tv_setup};
use tokio::sync::oneshot;
use ucr_integration::Integration;
use ucr_integration::logging::LogHandle;
use ucr_integration_testing::{SetupPage, SetupResult, SetupSession, SetupStep, TestRemote};

const A: &str = "192.0.2.1";
const B: &str = "192.0.2.2";
const C: &str = "192.0.2.3";
const LIVING: &str = "0A1B2C3D4E01";
const KITCHEN: &str = "0A1B2C3D4E02";
const BEDROOM: &str = "0A1B2C3D4E03";

/// The log output of the test program, installed once.
fn log() -> LogHandle {
    static LOG: OnceLock<LogHandle> = OnceLock::new();
    LOG.get_or_init(|| {
        ucr_integration::logging::init_with_level(ucr_integration::logging::Level::Info)
    })
    .clone()
}

/// A simulated TV that pairs. Not an NVIDIA SHIELD, whose apps are paired after the pairing:
/// see [`shield_tv`].
async fn pairing_tv(name: &str, id: &str) -> SimulatedTv {
    simulated_tv(name, id, "Philips", "Android TV 4K").await
}

/// A simulated NVIDIA SHIELD that pairs.
async fn shield_tv(name: &str, id: &str) -> SimulatedTv {
    simulated_tv(name, id, "NVIDIA", "SHIELD Android TV").await
}

async fn simulated_tv(name: &str, id: &str, manufacturer: &str, model: &str) -> SimulatedTv {
    simulated_tv_with(name, id, manufacturer, model, TvConfig::default().features).await
}

/// The feature bits of the protocol for voice and push-to-talk.
const VOICE_FEATURES: i32 = 1 << 3 | 1 << 4;

/// A simulated TV that pairs, with the feature bits `features`.
async fn simulated_tv_with(
    name: &str,
    id: &str,
    manufacturer: &str,
    model: &str,
    features: i32,
) -> SimulatedTv {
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
        model: model.to_owned(),
        features,
        software_version: "7.1.1035172387".to_owned(),
        os_version: "12".to_owned(),
        ..TvConfig::default()
    })
    .await;
    tv.set_pairing(PairingMode::Pairs);
    tv
}

/// Passes the device page of "Configure a device" (design D7 of the change voice-by-support),
/// which has nothing to answer; the page as it was shown.
async fn about(setup: &mut SetupSession<'_>) -> SetupPage {
    let shown = page(setup, "About this TV").await;
    setup.answer(json!({})).await.expect("answered");
    shown
}

/// The driver with its setup flow, the store and the registry of the device tasks with their
/// hooks: the test entities, or the driver's media players.
struct Running<H = TestHooks> {
    addr: std::net::SocketAddr,
    store: TvStore,
    hooks: H,
    devices: Option<Devices>,
    shutdown: Option<oneshot::Sender<()>>,
    _dir: TestDir,
}

impl Running {
    /// The driver with the test entities.
    async fn start(tvs: Vec<Tv>, network: &Routed) -> Self {
        Self::with_hooks(tvs, network, TestHooks::default()).await
    }
}

impl Running<MediaPlayers> {
    /// The driver with its media players, the shipped profiles and app tables.
    async fn with_media_players(tvs: Vec<Tv>, network: &Routed) -> Self {
        let config = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../config");
        let hooks = MediaPlayers::new(Profiles::load(&config), Apps::load(&config));
        Self::with_hooks(tvs, network, hooks).await
    }
}

impl<H: DeviceHooks + Clone> Running<H> {
    async fn with_hooks(tvs: Vec<Tv>, network: &Routed, hooks: H) -> Self {
        let dir = TestDir::new();
        let (store, _) = TvStore::open(dir.path()).await.expect("a store");
        store.devices().replace(tvs).await.expect("stored");
        let setup = tv_setup(network, &store);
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
        let devices = Devices::start(
            handle.clone(),
            store.clone(),
            hooks.clone(),
            network.devices(handle.discovery()),
        );
        let (shutdown, stop) = oneshot::channel::<()>();
        tokio::spawn(integration.run_until(async {
            let _ = stop.await;
        }));
        Self {
            addr,
            store,
            hooks,
            devices: Some(devices),
            shutdown: Some(shutdown),
            _dir: dir,
        }
    }

    async fn remote(&self) -> TestRemote {
        TestRemote::connect(self.addr).await.expect("connect")
    }

    fn ids(&self) -> Vec<String> {
        self.store
            .all()
            .iter()
            .map(|tv| tv.id().to_owned())
            .collect()
    }

    fn get(&self, id: &str) -> Tv {
        self.store.get(id).expect("the TV")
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

/// The next page with this English title; the pages of the driver's waits before it are
/// passed over.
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

/// Enters the code the TV shows on the code page.
async fn enter_code(setup: &mut SetupSession<'_>, tv: &SimulatedTv) {
    page(setup, "Pairing code").await;
    let code = tv.shown_code().expect("the TV shows a code");
    setup
        .answer(json!({ "pin": code }))
        .await
        .expect("answered");
}

/// The intro values of the advanced setup.
fn advanced() -> Value {
    json!({ "uc.expert": "true" })
}

/// The labels of the items of a dropdown, in English, and its value.
fn dropdown(page: &SetupPage, id: &str) -> (Vec<String>, String) {
    let field = page.field(id).expect("the dropdown");
    let dropdown = &field["field"]["dropdown"];
    let labels = dropdown["items"]
        .as_array()
        .expect("items")
        .iter()
        .map(|item| item["label"]["en"].as_str().unwrap_or_default().to_owned())
        .collect();
    (
        labels,
        dropdown["value"].as_str().unwrap_or_default().to_owned(),
    )
}

/// A paired TV at an address, with an identity of the pool.
fn paired(id: &str, name: &str, address: &str, n: usize) -> Tv {
    let identity = pooled(n);
    let mut tv = Tv::new(id);
    tv.set_name(name);
    tv.set_address(address);
    tv.set_identity(Some(StoredIdentity::new(
        identity.certificate_pem,
        identity.key_pem,
    )));
    tv
}

/// A Remote that subscribes to the entities of the TV, so that its task connects.
async fn subscribe(running: &Running, id: &str) -> TestRemote {
    let mut remote = running.remote().await;
    let subscribe = json!({ "entity_ids": [sensor(id), button(id)] });
    let response = remote
        .request("subscribe_events", Some(subscribe))
        .await
        .expect("subscribed");
    assert_eq!(response["code"], 200, "{response}");
    remote
}

#[tokio::test]
async fn a_first_setup_pairs_a_tv_with_the_defaults_and_no_settings_page() {
    let tv = pairing_tv("Living room", LIVING).await;
    let network = Routed::new();
    network.route(A, &tv);
    network.announce("Living room", A);
    let running = Running::start(Vec::new(), &network).await;
    let mut remote = running.remote().await;
    let mut setup = remote.start_setup(false, json!({})).await.expect("started");

    let choice = page(&mut setup, "Select your device").await;
    assert_eq!(choice.items("uc.choice"), [LIVING]);
    setup
        .answer(json!({ "uc.choice": LIVING }))
        .await
        .expect("chosen");
    enter_code(&mut setup, &tv).await;
    assert_eq!(result(&mut setup).await, SetupResult::Completed);

    let stored = running.get(LIVING);
    assert_eq!(stored.name(), "Living room");
    assert_eq!(stored.address(), A);
    assert_eq!(stored.manufacturer(), "Philips");
    assert_eq!(*stored.options(), *Tv::new(LIVING).options());
    // The default connection wait (spec `driver-setup` "Default").
    assert_eq!(stored.options().connect_wait_ms(), 1500);
    // And the default reconnection settings (spec `driver-setup` "Default" of the change
    // reconnect-policy).
    assert_eq!(stored.options().reconnect_initial_ms(), 500);
    assert_eq!(stored.options().reconnect_max_ms(), 5000);
    assert_eq!(stored.options().reconnect_factor_tenths(), 20);
    assert!(stored.identity().is_some());
    running.stop().await;
}

#[tokio::test]
async fn an_advanced_first_setup_shows_the_settings_page_and_stores_its_values() {
    let tv = pairing_tv("Living room", LIVING).await;
    let network = Routed::new();
    network.route(A, &tv);
    network.announce("Living room", A);
    let running = Running::start(Vec::new(), &network).await;
    let mut remote = running.remote().await;
    let mut setup = remote
        .start_setup(false, advanced())
        .await
        .expect("started");

    page(&mut setup, "Advanced setup").await;
    setup
        .answer(json!({ "uc.mode": "search" }))
        .await
        .expect("mode");
    page(&mut setup, "Select your device").await;
    setup
        .answer(json!({ "uc.choice": LIVING }))
        .await
        .expect("chosen");
    enter_code(&mut setup, &tv).await;
    let settings = page(&mut setup, "TV options").await;
    assert_eq!(
        settings.field_ids(),
        [
            "preview",
            "cast_media_info",
            "cast_volume",
            "volume_step",
            "internet_metadata",
            "internet_metadata_note",
            "long_press",
            "connect_wait",
            "reconnect_initial",
            "reconnect_max",
            "reconnect_factor"
        ]
    );
    // The connection wait of a new TV, a whole number from 0 to 5000 (the change connect-wait).
    let number = &settings.field("connect_wait").expect("the field")["field"]["number"];
    assert_eq!(number["value"].as_f64(), Some(1500.0), "{number}");
    assert_eq!(number["min"].as_f64(), Some(0.0), "{number}");
    assert_eq!(number["max"].as_f64(), Some(5000.0), "{number}");
    assert_eq!(number["decimals"], 0, "{number}");
    // The reconnection settings of a new TV (design D5 of the change reconnect-policy), not
    // marked as a preview.
    for (id, value, min, max, steps, decimals) in [
        ("reconnect_initial", 500.0, 50.0, 10_000.0, 1.0, 0),
        ("reconnect_max", 5000.0, 50.0, 300_000.0, 1.0, 0),
        ("reconnect_factor", 2.0, 1.0, 4.0, 0.1, 1),
    ] {
        let field = settings.field(id).expect("the field");
        let number = &field["field"]["number"];
        assert_eq!(number["value"].as_f64(), Some(value), "{number}");
        assert_eq!(number["min"].as_f64(), Some(min), "{number}");
        assert_eq!(number["max"].as_f64(), Some(max), "{number}");
        // The Integration API carries a decimal as `f32`: 0.1 arrives as 0.10000000149011612.
        let sent = number["steps"].as_f64().expect("the steps");
        assert!((sent - steps).abs() < 1e-6, "{number}");
        assert_eq!(number["decimals"], decimals, "{number}");
        let label = field["label"]["en"].as_str().expect("a text");
        assert!(!label.contains("Preview"), "{label}");
    }
    // Voice is not an option (spec `driver-setup` "Voice is not an option of a TV"); no device
    // page after a pairing.
    assert!(settings.field("voice").is_none());
    // Out of range: the page again with the message.
    setup
        .answer(json!({ "cast_volume": "true", "volume_step": "70" }))
        .await
        .expect("answered");
    let again = page(&mut setup, "TV options").await;
    assert_eq!(
        again.error_message(),
        Some("The volume step is a whole number from 1 to 50.")
    );
    // The long-press duration too (the change remote-entity).
    setup
        .answer(json!({ "volume_step": "5", "long_press": "4000" }))
        .await
        .expect("answered");
    let again = page(&mut setup, "TV options").await;
    assert_eq!(
        again.error_message(),
        Some("The long-press duration is a whole number from 500 to 3000.")
    );
    setup
        .answer(json!({
            "cast_volume": "true",
            "volume_step": "5",
            "long_press": "1500",
            "connect_wait": "3000"
        }))
        .await
        .expect("answered");
    assert_eq!(result(&mut setup).await, SetupResult::Completed);

    let options = *running.get(LIVING).options();
    assert!(options.cast_volume && !options.cast_media_info);
    // The reading after the pairing found voice.
    assert!(running.get(LIVING).supports_voice());
    assert_eq!(options.volume_step(), 5);
    assert_eq!(options.long_press_ms(), 1500);
    assert_eq!(options.connect_wait_ms(), 3000);
    running.stop().await;
}

/// Spec `driver-setup` "A maximum below the initial delay" of the change reconnect-policy: an
/// initial delay of 3000 with a maximum of 2000 shows the page again with the message and changes
/// nothing; a maximum of 60000 is stored.
#[tokio::test]
async fn the_reconnection_settings_are_refused_out_of_range_and_stored_in_range() {
    let network = Routed::new();
    let running = Running::start(vec![paired(LIVING, "Living room", A, 0)], &network).await;
    let mut remote = running.remote().await;
    let mut setup = remote.start_setup(true, advanced()).await.expect("started");
    page(&mut setup, "Configuration mode").await;
    setup
        .answer(json!({ "uc.action": "configure" }))
        .await
        .expect("configure");
    about(&mut setup).await;
    let settings = page(&mut setup, "TV options").await;
    let number = &settings.field("reconnect_max").expect("the field")["field"]["number"];
    assert_eq!(number["value"].as_f64(), Some(5000.0), "{number}");

    let reconnect = |running: &Running| {
        let options = *running.get(LIVING).options();
        (
            options.reconnect_initial_ms(),
            options.reconnect_max_ms(),
            options.reconnect_factor_tenths(),
        )
    };
    setup
        .answer(json!({
            "volume_step": "10",
            "reconnect_initial": "3000",
            "reconnect_max": "2000"
        }))
        .await
        .expect("answered");
    let again = page(&mut setup, "TV options").await;
    assert_eq!(
        again.error_message(),
        Some(
            "The maximum delay is a whole number from 50 to 300000 and not less than the initial \
             delay."
        )
    );
    assert_eq!(reconnect(&running), (500, 5000, 20));
    // A factor with two decimals (spec "A factor with two decimals").
    setup
        .answer(json!({ "volume_step": "10", "reconnect_factor": "1.25" }))
        .await
        .expect("answered");
    let again = page(&mut setup, "TV options").await;
    assert_eq!(
        again.error_message(),
        Some("The growth factor is a number from 1.0 to 4.0 with at most one decimal.")
    );
    // Out of range (spec "Out of range").
    setup
        .answer(json!({ "volume_step": "10", "reconnect_initial": "20" }))
        .await
        .expect("answered");
    let again = page(&mut setup, "TV options").await;
    assert_eq!(
        again.error_message(),
        Some("The initial delay is a whole number from 50 to 10000.")
    );
    assert_eq!(reconnect(&running), (500, 5000, 20));
    setup
        .answer(json!({
            "volume_step": "10",
            "reconnect_initial": "500",
            "reconnect_max": "60000",
            "reconnect_factor": "2.0"
        }))
        .await
        .expect("answered");
    assert_eq!(result(&mut setup).await, SetupResult::Completed);
    assert_eq!(reconnect(&running), (500, 60_000, 20));
    running.stop().await;
}

/// Spec `driver-setup` "Out of range" and "A longer wait": a connection wait of 6000 shows the
/// page again with the message and changes nothing; 3000 is stored.
#[tokio::test]
async fn the_connection_wait_is_refused_out_of_range_and_stored_in_range() {
    let network = Routed::new();
    let running = Running::start(vec![paired(LIVING, "Living room", A, 0)], &network).await;
    let mut remote = running.remote().await;
    let mut setup = remote.start_setup(true, advanced()).await.expect("started");
    page(&mut setup, "Configuration mode").await;
    setup
        .answer(json!({ "uc.action": "configure" }))
        .await
        .expect("configure");
    about(&mut setup).await;
    let settings = page(&mut setup, "TV options").await;
    let number = &settings.field("connect_wait").expect("the field")["field"]["number"];
    assert_eq!(number["value"].as_f64(), Some(1500.0), "{number}");

    setup
        .answer(json!({ "volume_step": "10", "connect_wait": "6000" }))
        .await
        .expect("answered");
    let again = page(&mut setup, "TV options").await;
    assert_eq!(
        again.error_message(),
        Some("The wait for the TV's connection is a whole number from 0 to 5000.")
    );
    assert_eq!(running.get(LIVING).options().connect_wait_ms(), 1500);
    setup
        .answer(json!({ "volume_step": "10", "connect_wait": "3000" }))
        .await
        .expect("answered");
    assert_eq!(result(&mut setup).await, SetupResult::Completed);
    assert_eq!(running.get(LIVING).options().connect_wait_ms(), 3000);
    running.stop().await;
}

#[tokio::test]
async fn adding_hides_a_configured_tv_also_under_another_name_and_address() {
    let living = pairing_tv("Living room renamed", LIVING).await;
    let kitchen = pairing_tv("Kitchen", KITCHEN).await;
    let network = Routed::new();
    // The configured TV moved to C and was renamed; it is announced there under its new name.
    network.route(C, &living);
    network.route(B, &kitchen);
    network.announce("Living room renamed", C);
    network.announce("Kitchen", B);
    network.announce("Kitchen (2)", B);
    let running = Running::start(vec![paired(LIVING, "Living room", A, 0)], &network).await;
    let mut remote = running.remote().await;
    let mut setup = remote.start_setup(true, json!({})).await.expect("started");

    page(&mut setup, "Configuration mode").await;
    setup
        .answer(json!({ "uc.action": "add" }))
        .await
        .expect("add");
    let choice = page(&mut setup, "Select your device").await;
    // The kitchen announced twice is offered once; the configured TV not at all.
    assert_eq!(choice.items("uc.choice"), [KITCHEN]);
    setup
        .answer(json!({ "uc.choice": KITCHEN }))
        .await
        .expect("chosen");
    enter_code(&mut setup, &kitchen).await;
    assert_eq!(result(&mut setup).await, SetupResult::Completed);
    assert_eq!(running.ids(), [LIVING, KITCHEN]);
    running.stop().await;
}

#[tokio::test]
async fn configure_changes_the_options_without_a_code_and_the_task_gets_the_change() {
    let network = Routed::new();
    let running = Running::start(vec![paired(LIVING, "Living room", A, 0)], &network).await;
    let mut remote = running.remote().await;
    let mut setup = remote.start_setup(true, advanced()).await.expect("started");

    let menu = page(&mut setup, "Configuration mode").await;
    assert_eq!(dropdown(&menu, "uc.action").1, "configure", "preselected");
    setup
        .answer(json!({ "uc.action": "configure" }))
        .await
        .expect("configure");
    // One TV: no page to choose it; the page about it, then its options.
    about(&mut setup).await;
    page(&mut setup, "TV options").await;
    setup
        .answer(json!({ "internet_metadata": "true", "volume_step": "10" }))
        .await
        .expect("answered");
    assert_eq!(result(&mut setup).await, SetupResult::Completed);
    assert!(running.get(LIVING).options().internet_metadata);
    support::eventually("the task gets the change", || {
        running
            .hooks
            .updated
            .lock()
            .expect("updated")
            .contains(&LIVING.to_owned())
    })
    .await;
    running.stop().await;
}

#[tokio::test]
async fn remove_ends_the_task_and_the_device_of_the_tv() {
    let network = Routed::new();
    let tvs = vec![
        paired(LIVING, "Living room", A, 0),
        paired(KITCHEN, "Kitchen", B, 1),
    ];
    let running = Running::start(tvs, &network).await;
    let mut remote = running.remote().await;
    let mut setup = remote.start_setup(true, json!({})).await.expect("started");
    page(&mut setup, "Configuration mode").await;
    setup
        .answer(json!({ "uc.action": "remove" }))
        .await
        .expect("remove");
    page(&mut setup, "Remove a device").await;
    setup
        .answer(json!({ "uc.device": KITCHEN }))
        .await
        .expect("chosen");
    assert_eq!(result(&mut setup).await, SetupResult::Completed);
    assert_eq!(running.ids(), [LIVING]);
    support::eventually("the task of the TV ends", || {
        running
            .hooks
            .removed
            .lock()
            .expect("removed")
            .contains(&KITCHEN.to_owned())
    })
    .await;
    running.stop().await;
}

#[tokio::test]
async fn a_reset_pairs_a_third_tv_and_leaves_only_it_and_an_aborted_reset_changes_nothing() {
    let bedroom = pairing_tv("Bedroom", BEDROOM).await;
    let network = Routed::new();
    network.route(C, &bedroom);
    network.announce("Bedroom", C);
    let tvs = vec![
        paired(LIVING, "Living room", A, 0),
        paired(KITCHEN, "Kitchen", B, 1),
    ];
    let running = Running::start(tvs, &network).await;

    // Aborted on the code page: both TVs stay.
    let mut remote = running.remote().await;
    let mut setup = remote.start_setup(true, json!({})).await.expect("started");
    page(&mut setup, "Configuration mode").await;
    setup
        .answer(json!({ "uc.action": "reset" }))
        .await
        .expect("reset");
    page(&mut setup, "Select your device").await;
    setup
        .answer(json!({ "uc.choice": BEDROOM }))
        .await
        .expect("chosen");
    page(&mut setup, "Pairing code").await;
    setup.abort().await.expect("aborted");
    drop(remote);
    tokio::time::timeout(SOON, bedroom.wait_for(|record| record.pairing_open == 0))
        .await
        .expect("the pairing is closed");
    assert_eq!(running.ids(), [LIVING, KITCHEN]);

    let mut remote = running.remote().await;
    let mut setup = remote.start_setup(true, json!({})).await.expect("started");
    page(&mut setup, "Configuration mode").await;
    setup
        .answer(json!({ "uc.action": "reset" }))
        .await
        .expect("reset");
    page(&mut setup, "Select your device").await;
    setup
        .answer(json!({ "uc.choice": BEDROOM }))
        .await
        .expect("chosen");
    enter_code(&mut setup, &bedroom).await;
    assert_eq!(result(&mut setup).await, SetupResult::Completed);
    assert_eq!(running.ids(), [BEDROOM]);
    running.stop().await;
}

#[tokio::test]
async fn the_menu_offers_the_actions_of_the_normal_and_the_advanced_setup() {
    let network = Routed::new();
    let running = Running::start(vec![paired(LIVING, "Living room", A, 0)], &network).await;

    let mut remote = running.remote().await;
    let mut setup = remote.start_setup(true, json!({})).await.expect("started");
    let menu = page(&mut setup, "Configuration mode").await;
    // "Configure a device" in every setup (spec `driver-setup` "Configuring a TV is offered in
    // every setup").
    assert_eq!(
        menu.items("uc.action"),
        ["configure", "add", "remove", "reset", "pair_again"]
    );
    assert_eq!(dropdown(&menu, "uc.action").1, "configure");
    setup.abort().await.expect("aborted");
    drop(remote);

    let mut remote = running.remote().await;
    let mut setup = remote.start_setup(true, advanced()).await.expect("started");
    let menu = page(&mut setup, "Configuration mode").await;
    assert_eq!(
        menu.items("uc.action"),
        [
            "configure",
            "add",
            "remove",
            "reset",
            "backup",
            "restore",
            "pair_again",
            "setup_adb",
            "log_level"
        ]
    );
    // The log level page is offered.
    setup
        .answer(json!({ "uc.action": "log_level" }))
        .await
        .expect("log level");
    page(&mut setup, "Log level").await;
    setup.abort().await.expect("aborted");
    running.stop().await;
}

#[tokio::test]
async fn a_marked_tv_is_listed_with_its_reason_and_preselected_for_pair_again() {
    let bedroom = pairing_tv("Bedroom TV", BEDROOM).await;
    let network = Routed::new();
    network.route(C, &bedroom);
    let mut marked = paired(BEDROOM, "Bedroom", C, 1);
    marked.set_needs_pairing(true);
    marked.options_mut().cast_media_info = true;
    let running = Running::start(vec![paired(LIVING, "Living room", A, 0), marked], &network).await;

    let mut remote = running.remote().await;
    let mut setup = remote.start_setup(true, json!({})).await.expect("started");
    page(&mut setup, "Configuration mode").await;
    setup
        .answer(json!({ "uc.action": "pair_again" }))
        .await
        .expect("pair again");
    let devices = page(&mut setup, "Pair a TV again").await;
    let (labels, value) = dropdown(&devices, "uc.device");
    assert_eq!(
        labels,
        [
            format!("Living room ({LIVING})"),
            format!("! Bedroom ({BEDROOM}): pair again: the TV rejected the pairing")
        ]
    );
    assert_eq!(value, BEDROOM);
    setup
        .answer(json!({ "uc.device": BEDROOM }))
        .await
        .expect("chosen");
    enter_code(&mut setup, &bedroom).await;
    assert_eq!(result(&mut setup).await, SetupResult::Completed);
    let stored = running.get(BEDROOM);
    assert!(!stored.needs_pairing());
    assert_eq!(stored.name(), "Bedroom");
    assert!(stored.options().cast_media_info);
    running.stop().await;
}

/// The text of the backup page.
async fn backup(running: &Running) -> String {
    let mut remote = running.remote().await;
    let mut setup = remote.start_setup(true, advanced()).await.expect("started");
    page(&mut setup, "Configuration mode").await;
    setup
        .answer(json!({ "uc.action": "backup" }))
        .await
        .expect("backup");
    let backup = page(&mut setup, "Backup").await;
    let text = backup.field("uc.config").expect("the backup")["field"]["textarea"]["value"]
        .as_str()
        .expect("a text")
        .to_owned();
    setup.answer(json!({})).await.expect("continued");
    assert_eq!(result(&mut setup).await, SetupResult::Completed);
    text
}

/// Restores `text` in a reconfiguration and returns the page it was refused with, if any.
async fn restore(running: &Running, text: &str) -> Option<SetupPage> {
    let mut remote = running.remote().await;
    let mut setup = remote.start_setup(true, advanced()).await.expect("started");
    page(&mut setup, "Configuration mode").await;
    setup
        .answer(json!({ "uc.action": "restore" }))
        .await
        .expect("restore");
    page(&mut setup, "Restore a backup").await;
    setup
        .answer(json!({ "uc.config": text }))
        .await
        .expect("pasted");
    match setup.next().await.expect("a step") {
        SetupStep::Done(result) => {
            assert_eq!(result, SetupResult::Completed);
            None
        }
        SetupStep::Page(page) => {
            setup.abort().await.expect("aborted");
            Some(page)
        }
    }
}

#[tokio::test]
async fn backup_and_restore_replace_the_tvs_which_connect_without_pairing() {
    let living = pairing_tv("Living room", LIVING).await;
    let network = Routed::new();
    network.route(A, &living);
    network.announce("Living room", A);
    let running = Running::start(vec![paired(KITCHEN, "Kitchen", B, 1)], &network).await;

    // Pair the living room: from now on the TV accepts only that pairing.
    let mut remote = running.remote().await;
    let mut setup = remote.start_setup(true, json!({})).await.expect("started");
    page(&mut setup, "Configuration mode").await;
    setup
        .answer(json!({ "uc.action": "add" }))
        .await
        .expect("add");
    page(&mut setup, "Select your device").await;
    setup
        .answer(json!({ "uc.choice": LIVING }))
        .await
        .expect("chosen");
    enter_code(&mut setup, &living).await;
    assert_eq!(result(&mut setup).await, SetupResult::Completed);
    drop(remote);
    living.reject(Some(Rejection::CertificateUnknown));

    let before = running.store.all();
    let text = backup(&running).await;
    assert_eq!(running.store.all(), before, "a backup changes nothing");
    let listed: Vec<Value> = serde_json::from_str(&text).expect("a list");
    assert_eq!(listed.len(), 2);
    assert!(
        text.contains("BEGIN CERTIFICATE"),
        "the pairings are in the backup"
    );

    // Only the living room in the backup: the kitchen goes, the living room connects.
    let only_living: Vec<&Value> = listed.iter().filter(|tv| tv["id"] == LIVING).collect();
    let only_living = serde_json::to_string(&only_living).expect("JSON");
    assert!(restore(&running, &only_living).await.is_none());
    assert_eq!(running.ids(), [LIVING]);
    support::eventually("the kitchen's task ends", || {
        running
            .hooks
            .removed
            .lock()
            .expect("removed")
            .contains(&KITCHEN.to_owned())
    })
    .await;
    let _remote = subscribe(&running, LIVING).await;
    tokio::time::timeout(SOON, living.wait_for(|record| record.open == 1))
        .await
        .expect("the restored TV connects without pairing");
    running.stop().await;
}

#[tokio::test]
async fn a_backup_with_a_broken_key_is_refused_naming_the_tv() {
    let network = Routed::new();
    let running = Running::start(vec![paired(LIVING, "Living room", A, 0)], &network).await;
    let mut listed: Vec<Value> = serde_json::from_str(&backup(&running).await).expect("a list");
    let key = listed[0]["identity"]["key"]
        .as_str()
        .expect("a key")
        .to_owned();
    listed[0]["identity"]["key"] = Value::String(key[..key.len() / 2].to_owned());
    let refused = restore(&running, &serde_json::to_string(&listed).expect("JSON"))
        .await
        .expect("the page again");
    let message = refused.error_message().expect("a message");
    assert!(
        message.contains("Living room") && message.contains(LIVING),
        "{message}"
    );
    assert!(!message.contains("PRIVATE KEY"), "{message}");
    assert_eq!(running.ids(), [LIVING]);
    assert!(running.get(LIVING).identity().is_some(), "nothing changed");
    running.stop().await;
}

#[tokio::test]
async fn a_restored_tv_without_a_pairing_is_marked_not_paired() {
    let network = Routed::new();
    let running = Running::start(vec![paired(LIVING, "Living room", A, 0)], &network).await;
    let backup = json!([{ "id": KITCHEN, "name": "Kitchen", "address": B }]).to_string();
    assert!(restore(&running, &backup).await.is_none());
    assert_eq!(running.ids(), [KITCHEN]);

    let mut remote = running.remote().await;
    let mut setup = remote.start_setup(true, json!({})).await.expect("started");
    page(&mut setup, "Configuration mode").await;
    setup
        .answer(json!({ "uc.action": "remove" }))
        .await
        .expect("remove");
    let devices = page(&mut setup, "Remove a device").await;
    assert_eq!(
        dropdown(&devices, "uc.device").0,
        [format!("! Kitchen ({KITCHEN}): not paired")]
    );
    setup.abort().await.expect("aborted");
    running.stop().await;
}

/// The media player of `id` as a Remote gets it, once `condition` holds for it.
async fn media_player(
    remote: &mut TestRemote,
    id: &str,
    condition: impl Fn(&Value) -> bool,
) -> Value {
    let mut last = Value::Null;
    for _ in 0..250 {
        let response = remote
            .request("get_available_entities", None)
            .await
            .expect("entities");
        last = response["msg_data"]["available_entities"]
            .as_array()
            .expect("a list")
            .iter()
            .find(|entity| entity["entity_id"] == id)
            .cloned()
            .unwrap_or_default();
        if condition(&last) {
            return last;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("the media player of {id}: {last}");
}

/// Whether the entity has the feature.
fn has(entity: &Value, feature: &str) -> bool {
    entity["features"]
        .as_array()
        .is_some_and(|features| features.contains(&json!(feature)))
}

/// A Remote that uses the media player of the TV, so that its task connects.
async fn use_media_player<H>(running: &Running<H>, id: &str) -> TestRemote
where
    H: DeviceHooks + Clone,
{
    let mut remote = running.remote().await;
    media_player(&mut remote, id, |entity| !entity.is_null()).await;
    let subscribe = json!({ "entity_ids": [id] });
    let response = remote
        .request("subscribe_events", Some(subscribe))
        .await
        .expect("subscribed");
    assert_eq!(response["code"], 200, "{response}");
    remote
}

/// Waits until the state of the media player is `state`, as a Remote that uses it gets it.
async fn wait_state(remote: &mut TestRemote, id: &str, state: &str) {
    let mut last = Value::Null;
    for _ in 0..250 {
        let response = remote
            .request("get_entity_states", None)
            .await
            .expect("states");
        last = response["msg_data"]
            .as_array()
            .expect("a list")
            .iter()
            .find(|entity| entity["entity_id"] == id)
            .map(|entity| entity["attributes"]["state"].clone())
            .unwrap_or_default();
        if last == state {
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("the state of {id} is {last}, not {state}");
}

#[tokio::test]
async fn a_completed_setup_offers_the_media_player_of_the_tv() {
    let tv = shield_tv("Living room", LIVING).await;
    let shield = SimulatedShield::start(ShieldConfig::default()).await;
    let network = Routed::new();
    network.route(A, &tv);
    network.route_shield(A, &shield);
    network.announce("Living room", A);
    let running = Running::with_media_players(Vec::new(), &network).await;
    let mut remote = running.remote().await;
    media_player(&mut remote, LIVING, Value::is_null).await;

    let mut setup = remote.start_setup(false, json!({})).await.expect("started");
    page(&mut setup, "Select your device").await;
    setup
        .answer(json!({ "uc.choice": LIVING }))
        .await
        .expect("chosen");
    enter_code(&mut setup, &tv).await;
    // A SHIELD: its apps are paired with the second code (the change shield-apps).
    page(&mut setup, "SHIELD code").await;
    let code = shield.shown_code().expect("the SHIELD shows a code");
    setup
        .answer(json!({ "shield_code": code }))
        .await
        .expect("answered");
    assert_eq!(result(&mut setup).await, SetupResult::Completed);
    assert!(running.get(LIVING).shield().is_some());

    // The entity of the TV the setup stored, with the profile of the model read after pairing.
    let entity = media_player(&mut remote, LIVING, |entity| !entity.is_null()).await;
    assert_eq!(entity["entity_type"], "media_player");
    assert_eq!(entity["name"]["en"], "Living room");
    assert_eq!(entity["device_class"], "tv");
    assert_eq!(
        entity["options"]["simple_commands"],
        json!(["APPS", "APP_SWITCHER"]),
        "the SHIELD's profile"
    );
    assert!(!has(&entity, "volume"), "{entity}");
    drop(remote);

    // A Remote that uses it: the TV is connected with the pairing of the setup.
    let mut remote = use_media_player(&running, LIVING).await;
    tokio::time::timeout(SOON, tv.wait_for(|record| record.open == 1))
        .await
        .expect("connected");
    wait_state(&mut remote, LIVING, "ON").await;
    running.stop().await;
}

#[tokio::test]
async fn configuring_google_cast_reaches_the_media_player_without_a_restart() {
    let network = Routed::new();
    let mut tv = paired(LIVING, "Living room", A, 0);
    tv.set_manufacturer("NVIDIA");
    tv.set_model("SHIELD Android TV");
    let running = Running::with_media_players(vec![tv], &network).await;
    let mut remote = running.remote().await;
    let before = media_player(&mut remote, LIVING, |entity| !entity.is_null()).await;
    assert!(!has(&before, "volume") && !has(&before, "seek"), "{before}");

    let mut setup = remote.start_setup(true, advanced()).await.expect("started");
    page(&mut setup, "Configuration mode").await;
    setup
        .answer(json!({ "uc.action": "configure" }))
        .await
        .expect("configure");
    about(&mut setup).await;
    page(&mut setup, "TV options").await;
    setup
        .answer(json!({
            "cast_media_info": "true",
            "cast_volume": "true",
            "volume_step": "10"
        }))
        .await
        .expect("answered");
    assert_eq!(result(&mut setup).await, SetupResult::Completed);

    // The same driver redefines the entity: the features of Google Cast are there.
    let after = media_player(&mut remote, LIVING, |entity| {
        has(entity, "volume") && has(entity, "seek")
    })
    .await;
    assert_eq!(after["name"]["en"], "Living room");
    running.stop().await;
}

#[tokio::test]
async fn pairing_a_marked_tv_again_makes_its_media_player_available_again() {
    let bedroom = pairing_tv("Bedroom", BEDROOM).await;
    // The TV forgot the driver's pairing: it rejects the stored identity.
    bedroom.reject(Some(Rejection::CertificateUnknown));
    let network = Routed::new();
    network.route(C, &bedroom);
    let running =
        Running::with_media_players(vec![paired(BEDROOM, "Bedroom", C, 1)], &network).await;
    let mut user = use_media_player(&running, BEDROOM).await;
    support::eventually("the TV is marked", || running.get(BEDROOM).needs_pairing()).await;
    wait_state(&mut user, BEDROOM, "UNAVAILABLE").await;

    let mut remote = running.remote().await;
    let mut setup = remote.start_setup(true, json!({})).await.expect("started");
    page(&mut setup, "Configuration mode").await;
    setup
        .answer(json!({ "uc.action": "pair_again" }))
        .await
        .expect("pair again");
    // One TV: no device page.
    enter_code(&mut setup, &bedroom).await;
    assert_eq!(result(&mut setup).await, SetupResult::Completed);
    drop(remote);

    // The device task connects with the new pairing at once; the entity is the same.
    wait_state(&mut user, BEDROOM, "ON").await;
    assert!(!running.get(BEDROOM).needs_pairing());
    let entity = media_player(&mut user, BEDROOM, |entity| !entity.is_null()).await;
    assert_eq!(entity["name"]["en"], "Bedroom");
    running.stop().await;
}

/// Every text of the page, as on the wire: each object with an English entry.
fn texts(value: &Value, found: &mut Vec<Value>) {
    match value {
        Value::Object(object) if object.contains_key("en") => found.push(value.clone()),
        Value::Object(object) => object.values().for_each(|value| texts(value, found)),
        Value::Array(items) => items.iter().for_each(|value| texts(value, found)),
        _ => {}
    }
}

/// Checks that every text of the page is there in the language.
fn in_language(page: &SetupPage, language: &str) {
    let mut found = Vec::new();
    texts(page.raw(), &mut found);
    for text in found {
        // The label of a TV, its name and address or identifier, is the same in every
        // language; the label of a marked TV has the reason in each.
        let english = text["en"].as_str().unwrap_or_default();
        let label = english.contains("192.0.2.")
            || (english.contains("0A1B2C3D4E") && !english.starts_with('!'));
        if english.is_empty() || label {
            continue;
        }
        assert!(
            text.get(language).is_some(),
            "`{english}` of the page `{}` has no text in {language}",
            page.title()
        );
    }
}

#[tokio::test]
async fn every_page_of_the_driver_is_shown_in_polish_and_in_italian() {
    for language in ["pl_PL", "it_IT"] {
        let living = pairing_tv("Living room", LIVING).await;
        let network = Routed::new();
        network.route(A, &living);
        network.hang(B);
        let mut marked = paired(KITCHEN, "Kitchen", B, 1);
        marked.set_needs_pairing(true);
        let running = Running::start(vec![marked], &network).await;
        let mut remote = running.remote().await;

        // An advanced reconfiguration that adds a TV at an address, after a wrong one.
        let mut setup = remote.start_setup(true, advanced()).await.expect("started");
        let mut seen = Vec::new();
        seen.push(page(&mut setup, "Configuration mode").await);
        setup
            .answer(json!({ "uc.action": "add" }))
            .await
            .expect("add");
        seen.push(page(&mut setup, "Advanced setup").await);
        setup
            .answer(json!({ "uc.mode": "address" }))
            .await
            .expect("mode");
        seen.push(page(&mut setup, "Address of the device").await);
        setup
            .answer(json!({ "uc.address": "http://tv" }))
            .await
            .expect("address");
        seen.push(page(&mut setup, "Address of the device").await);
        setup
            .answer(json!({ "uc.address": A }))
            .await
            .expect("address");
        loop {
            let SetupStep::Page(next) = setup.next().await.expect("a page") else {
                panic!("the setup ended early");
            };
            let title = next.title().to_owned();
            seen.push(next);
            if title == "Pairing code" {
                break;
            }
        }
        let code = living.shown_code().expect("a code");
        let first = u8::from_str_radix(&code[..2], 16).expect("hexadecimal");
        let wrong = format!("{:02X}{}", first.wrapping_add(1), &code[2..]);
        setup.answer(json!({ "pin": wrong })).await.expect("wrong");
        seen.push(page(&mut setup, "Pairing code").await);
        setup.answer(json!({ "pin": code })).await.expect("code");
        loop {
            match setup.next().await.expect("a step") {
                SetupStep::Page(next) if next.title() == "TV options" => {
                    seen.push(next);
                    break;
                }
                SetupStep::Page(next) => seen.push(next),
                SetupStep::Done(result) => panic!("ended with {result:?}"),
            }
        }
        setup
            .answer(json!({ "volume_step": "10" }))
            .await
            .expect("settings");
        assert_eq!(result(&mut setup).await, SetupResult::Completed);
        drop(remote);

        // The device page with the mark, and a pairing again that ends with an error.
        let mut remote = running.remote().await;
        let mut setup = remote.start_setup(true, json!({})).await.expect("started");
        page(&mut setup, "Configuration mode").await;
        setup
            .answer(json!({ "uc.action": "pair_again" }))
            .await
            .expect("pair again");
        seen.push(page(&mut setup, "Pair a TV again").await);
        setup
            .answer(json!({ "uc.device": KITCHEN }))
            .await
            .expect("chosen");
        let SetupStep::Page(waiting) = setup.next().await.expect("a page") else {
            panic!("no page while the TV is searched");
        };
        seen.push(waiting);
        setup.abort().await.expect("aborted");

        for shown in &seen {
            in_language(shown, language);
        }
        drop(remote);
        running.stop().await;
    }
}

// "Configure a device" and voice support (task 4.5 of the change voice-by-support).

/// The English text of a label field of a page.
fn shown(page: &SetupPage, id: &str) -> String {
    let field = page.field(id).unwrap_or_else(|| panic!("no field {id}"));
    field["field"]["label"]["value"]["en"]
        .as_str()
        .unwrap_or_default()
        .to_owned()
}

/// A paired Chromecast stored as supporting voice and push-to-talk, with its versions.
fn chromecast(id: &str, name: &str, address: &str, n: usize) -> Tv {
    let mut tv = paired(id, name, address, n);
    tv.set_manufacturer("Google");
    tv.set_model("Chromecast HD");
    tv.set_remote_service_version("7.1.1035172387");
    tv.set_supports_voice(true);
    tv.set_supports_push_to_talk(true);
    tv
}

/// Spec `driver-setup` "Normal setup", "A Chromecast with voice", "Not reported" and "The TV is
/// switched off": the menu of the normal setup offers "configure", preselected; the page about
/// the TV shows what is stored, at once, and the setup ends without a connection to the TV and
/// without an options page.
#[tokio::test]
async fn the_normal_setup_configures_a_tv_with_the_page_about_it_only() {
    let tv = pairing_tv("Living room", LIVING).await;
    let network = Routed::new();
    network.route(A, &tv);
    let stored = chromecast(LIVING, "Living room", A, 0);
    let running = Running::start(vec![stored.clone()], &network).await;
    let mut remote = running.remote().await;
    let mut setup = remote.start_setup(true, json!({})).await.expect("started");
    let menu = page(&mut setup, "Configuration mode").await;
    assert_eq!(dropdown(&menu, "uc.action").1, "configure", "preselected");
    setup
        .answer(json!({ "uc.action": "configure" }))
        .await
        .expect("configure");
    let about = about(&mut setup).await;
    assert_eq!(
        about.field_ids(),
        [
            "name",
            "identifier",
            "address",
            "manufacturer",
            "model",
            "remote_service_version",
            "voice",
            "push_to_talk",
            "entities",
            "note"
        ],
        "no Android version: it was never reported"
    );
    assert_eq!(shown(&about, "name"), "Living room");
    assert_eq!(shown(&about, "identifier"), LIVING);
    assert_eq!(shown(&about, "address"), A);
    assert_eq!(shown(&about, "manufacturer"), "Google");
    assert_eq!(shown(&about, "model"), "Chromecast HD");
    assert_eq!(shown(&about, "remote_service_version"), "7.1.1035172387");
    assert_eq!(shown(&about, "voice"), "supported");
    assert_eq!(shown(&about, "push_to_talk"), "offered");
    assert_eq!(
        shown(&about, "entities"),
        "media player, remote, voice assistant"
    );
    let label = &about.field("remote_service_version").expect("the field")["label"];
    assert_eq!(label["en"], "Android TV Remote Service version");
    assert_eq!(label["de_DE"], "Version des Android TV Remote Service");
    assert_eq!(result(&mut setup).await, SetupResult::Completed);
    assert_eq!(running.get(LIVING), stored, "nothing changed");
    tokio::time::sleep(Duration::from_millis(200)).await;
    let record = tv.record();
    assert_eq!(
        (record.sessions, record.pairing_connections),
        (0, 0),
        "no connection to the TV"
    );
    running.stop().await;
}

/// Spec `driver-setup` "Advanced setup" and "Settings of a TV with voice": the page about the TV
/// first, then the options, without a field for voice; the TV keeps its voice support.
#[tokio::test]
async fn the_advanced_setup_shows_the_page_about_the_tv_then_the_options_without_voice() {
    let network = Routed::new();
    let mut stored = paired(LIVING, "Living room", A, 0);
    stored.set_supports_voice(true);
    stored.set_os_version("12");
    let running = Running::start(vec![stored], &network).await;
    let mut remote = running.remote().await;
    let mut setup = remote.start_setup(true, advanced()).await.expect("started");
    page(&mut setup, "Configuration mode").await;
    setup
        .answer(json!({ "uc.action": "configure" }))
        .await
        .expect("configure");
    let about = about(&mut setup).await;
    assert_eq!(shown(&about, "os_version"), "12");
    assert_eq!(shown(&about, "push_to_talk"), "not offered");
    assert!(about.field("manufacturer").is_none(), "not known: left out");
    let settings = page(&mut setup, "TV options").await;
    assert!(
        settings.field("voice").is_none(),
        "{:?}",
        settings.field_ids()
    );
    // A page of an earlier version answered with `voice`: ignored.
    setup
        .answer(json!({ "volume_step": "10", "voice": "false" }))
        .await
        .expect("answered");
    assert_eq!(result(&mut setup).await, SetupResult::Completed);
    assert!(running.get(LIVING).supports_voice());
    running.stop().await;
}

/// The voice-assistant entity of `id` as a Remote gets it; `null` when it is not there.
async fn voice_entity(remote: &mut TestRemote, id: &str) -> Value {
    let response = remote
        .request("get_available_entities", None)
        .await
        .expect("entities");
    let voice = format!("voice_assistant.{id}");
    response["msg_data"]["available_entities"]
        .as_array()
        .expect("a list")
        .iter()
        .find(|entity| entity["entity_id"] == voice)
        .cloned()
        .unwrap_or_default()
}

/// Spec `voice-assistant` "Paired again without voice": the reading after "Pair a TV again"
/// finds no voice, so the voice-assistant entity is removed and the media-player and remote
/// entities stay.
#[tokio::test]
async fn pairing_again_a_tv_that_no_longer_offers_voice_removes_its_voice_entity() {
    let tv = simulated_tv_with(
        "Bedroom",
        BEDROOM,
        "Philips",
        "Android TV 4K",
        TvConfig::default().features & !VOICE_FEATURES,
    )
    .await;
    let network = Routed::new();
    network.route(C, &tv);
    let mut stored = paired(BEDROOM, "Bedroom", C, 1);
    stored.set_supports_voice(true);
    let running = Running::with_media_players(vec![stored], &network).await;
    let mut remote = running.remote().await;
    assert_eq!(
        voice_entity(&mut remote, BEDROOM).await["entity_type"],
        "voice_assistant"
    );

    let mut setup = remote.start_setup(true, json!({})).await.expect("started");
    page(&mut setup, "Configuration mode").await;
    setup
        .answer(json!({ "uc.action": "pair_again" }))
        .await
        .expect("pair again");
    enter_code(&mut setup, &tv).await;
    assert_eq!(result(&mut setup).await, SetupResult::Completed);
    assert!(!running.get(BEDROOM).supports_voice());
    for _ in 0..250 {
        if voice_entity(&mut remote, BEDROOM).await.is_null() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(voice_entity(&mut remote, BEDROOM).await.is_null());
    let player = media_player(&mut remote, BEDROOM, |entity| !entity.is_null()).await;
    assert_eq!(player["entity_type"], "media_player");
    let remote_id = format!("remote.{BEDROOM}");
    let remote_entity = media_player(&mut remote, &remote_id, |entity| !entity.is_null()).await;
    assert_eq!(remote_entity["entity_type"], "remote");
    running.stop().await;
}

/// Spec `device-pairing` "A TV with voice is paired": stored as supporting voice, with the
/// versions it reported, and its voice-assistant entity is offered with the others when the
/// setup ends; no page about the TV after a pairing.
#[tokio::test]
async fn a_new_pairing_of_a_tv_with_voice_offers_its_voice_entity_with_the_others() {
    let tv = pairing_tv("Living room", LIVING).await;
    let network = Routed::new();
    network.route(A, &tv);
    network.announce("Living room", A);
    let running = Running::with_media_players(Vec::new(), &network).await;
    let mut remote = running.remote().await;
    let mut setup = remote.start_setup(false, json!({})).await.expect("started");
    page(&mut setup, "Select your device").await;
    setup
        .answer(json!({ "uc.choice": LIVING }))
        .await
        .expect("chosen");
    enter_code(&mut setup, &tv).await;
    // `result` fails on any page but a wait: no page about the TV.
    assert_eq!(result(&mut setup).await, SetupResult::Completed);
    let stored = running.get(LIVING);
    assert!(stored.supports_voice());
    assert!(stored.supports_push_to_talk());
    assert_eq!(stored.remote_service_version(), "7.1.1035172387");
    assert_eq!(stored.os_version(), "12");

    // At once: the SDK ends a setup once the driver added the new TV's entities.
    let response = remote
        .request("get_available_entities", None)
        .await
        .expect("entities");
    let ids: Vec<&str> = response["msg_data"]["available_entities"]
        .as_array()
        .expect("a list")
        .iter()
        .filter_map(|entity| entity["entity_id"].as_str())
        .collect();
    for id in [
        LIVING.to_owned(),
        format!("remote.{LIVING}"),
        format!("voice_assistant.{LIVING}"),
    ] {
        assert!(ids.contains(&id.as_str()), "{id} in {ids:?}");
    }
    running.stop().await;
}
