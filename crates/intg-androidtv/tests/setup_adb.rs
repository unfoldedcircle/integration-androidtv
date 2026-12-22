//! ADB in the setup (tasks 5.1 to 5.3 of the change adb-features): the action "Set up ADB for a TV"
//! with every way out of its conversation, the checkbox that turns ADB off, the row of the device
//! page and the mark. Run by the SDK's test client against the simulated ADB device, with the
//! registry of the device tasks following the store on a network scripted in memory.
//!
//! The 120 seconds of the dialog on the TV pass on a clock the tests move.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

mod support;

use std::sync::OnceLock;
use std::time::Duration;

use adb_client::ErrorKind;
use fake_tv::adb::helper::{HelperConfig, HelperFault};
use fake_tv::adb::{AdbConfig, AdbRecord, Dialog, SimulatedAdb};
use intg_androidtv::adb;
use intg_androidtv::adb::setup::{KEEP_WAIT, MAX_OFFERS, OFFER_WAIT, SETUP_ADB};
use intg_androidtv::device::registry::Devices;
use intg_androidtv::setup::search::AdbOffer;
use intg_androidtv::setup::{flow, texts};
use intg_androidtv::store::{Adb, Tv, TvStore};
use serde_json::{Value, json};
use support::adb::{
    A, ALL_ANSWERS, OTHER, PORT, TV, TestKey, WITHOUT_THE_HELPER, adb_tv, allowing, asking_for_tls,
    has_inputs, helper, key, knowing_no_key, other_key,
};
use support::devices::{
    AdbAnswer, Answer, SOON, ScriptedNetwork, TestHooks, button, pass, sensor, tv,
};
use support::setup::{Routed, tv_setup};
use support::{TestDir, eventually};
use tokio::sync::oneshot;
use ucr_integration::Integration;
use ucr_integration::logging::LogHandle;
use ucr_integration::setup::{DeviceSetup, SetupErrorKind, SetupScript};
use ucr_integration_testing::{SetupPage, SetupResult, SetupSession, SetupStep, TestRemote};

const B: &str = "192.0.2.2";
/// The port of a TV whose ADB listens elsewhere (#292).
const ELSEWHERE: u16 = 42481;

const SETUP: &str = "Set up ADB";
const CONNECTING: &str = "Connecting to the TV";
const ALLOW: &str = "Allow the connection on the TV";

const NOT_ALLOWED: &str = "The connection was not allowed on the TV. If the TV still shows the \
                           question, close it. Then select Next, and the TV asks again.";
const ONCE_ONLY: &str = "The TV allowed the connection only once. It asks again: tick \"Always \
                         allow from this computer\" this time.";
const GIVEN_UP: &str = "ADB was not set up: the connection was not allowed for good on the TV in \
                        three attempts. Nothing was changed. If the TV still shows the question, \
                        close it before you start again.";

/// The user allows the key at once and ticks "Always allow from this computer".
const ALWAYS: Dialog = Dialog::Allow {
    after: Duration::ZERO,
    always: true,
};
/// The user allows the key at once, without the tick.
const ONCE: Dialog = Dialog::Allow {
    after: Duration::ZERO,
    always: false,
};

/// The log output of the test program, installed once.
fn log() -> LogHandle {
    static LOG: OnceLock<LogHandle> = OnceLock::new();
    LOG.get_or_init(|| {
        ucr_integration::logging::init_with_level(ucr_integration::logging::Level::Info)
    })
    .clone()
}

/// The driver with its setup flow, the store and the registry of the device tasks. The TV at [`A`]
/// has the ADB device `adb` at [`PORT`], for the setup and for the device tasks.
struct Running {
    addr: std::net::SocketAddr,
    network: Routed,
    net: ScriptedNetwork,
    hooks: TestHooks,
    adb: SimulatedAdb,
    store: TvStore,
    config: TestDir,
    devices: Devices,
    shutdown: oneshot::Sender<()>,
    data: TestDir,
}

impl Running {
    async fn start(tvs: Vec<Tv>, config: AdbConfig) -> Self {
        let adb = SimulatedAdb::start(config).await;
        let network = Routed::new();
        network.route_adb(A, PORT, &adb);
        let net = ScriptedNetwork::default();
        net.answer(A, Answer::Accept);
        net.scripted_adb().answer(AdbAnswer::Device(adb.port()));
        let (config, data) = (TestDir::new(), TestDir::new());
        let (store, _) = TvStore::open(config.path()).await.expect("a store");
        store.devices().replace(tvs).await.expect("stored");
        let setup = tv_setup(&network, &store).with_data_dir(data.path());
        let integration = Integration::builder(intg_androidtv::metadata().expect("metadata"))
            .listen(([127, 0, 0, 1], 0))
            .mdns(false)
            .heartbeat(Duration::from_secs(3600), Duration::from_secs(7200))
            .setup(flow(setup, log()))
            .bind()
            .await
            .expect("bind");
        let addr = integration.local_addr();
        let hooks = TestHooks::default();
        let devices = Devices::start_with_data_dir(
            integration.handle(),
            store.clone(),
            hooks.clone(),
            net.clone(),
            Some(data.path().to_path_buf()),
        );
        let (shutdown, stop) = oneshot::channel::<()>();
        tokio::spawn(integration.run_until(async {
            let _ = stop.await;
        }));
        Self {
            addr,
            network,
            net,
            hooks,
            adb,
            store,
            config,
            devices,
            shutdown,
            data,
        }
    }

    async fn remote(&self) -> TestRemote {
        TestRemote::connect(self.addr).await.expect("connect")
    }

    /// A Remote that uses the TV, so that its device task connects.
    async fn using_the_tv(&self) -> TestRemote {
        let mut remote = self.remote().await;
        eventually("the TV is added", || {
            let commands = self.hooks.commands.lock().expect("the commands");
            commands.contains_key(TV)
        })
        .await;
        let entities = json!({ "entity_ids": [sensor(TV), button(TV)] });
        let response = remote.request("subscribe_events", Some(entities)).await;
        assert_eq!(response.expect("subscribed")["code"], 200);
        self.net.wait_for(|record| record.open == 1).await;
        remote
    }

    fn stored(&self) -> Tv {
        self.store.get(TV).expect("the TV")
    }

    /// The stored ADB member of the TV.
    fn member(&self) -> Adb {
        self.stored().adb().expect("ADB").clone()
    }

    /// Whether the last lists of ADB the view of the TV was given are `lists`.
    async fn wait_lists(&self, lists: &str) {
        let line = format!("{TV} adb lists {lists}");
        eventually(&line, || {
            let lines = self.hooks.viewed.lines();
            let last = lines.iter().rfind(|line| line.contains(" adb lists "));
            last == Some(&line)
        })
        .await;
    }

    /// Waits until what the simulated device saw satisfies `condition`; `what` names it.
    async fn wait_adb(&self, what: &str, condition: impl Fn(&AdbRecord) -> bool) {
        eventually(what, || condition(&self.adb.record())).await;
    }

    /// The offers of the key, by the setup.
    fn offers(&self) -> Vec<AdbOffer> {
        let attempts = self.network.adb_attempts().into_iter();
        attempts.filter_map(|attempt| attempt.offer).collect()
    }

    /// Nothing of a setup is left: no connection of it is open on the device, and the stored TV is
    /// `before`.
    async fn unchanged(&self, before: &Tv) {
        self.wait_adb("every connection is closed", |record| record.open == 0)
            .await;
        assert_eq!(&self.stored(), before);
    }

    async fn stop(self) {
        self.devices.stop().await;
        let _ = self.shutdown.send(());
    }
}

/// The next page with this English title; the pages of the driver's waits before it are passed over.
async fn page(setup: &mut SetupSession<'_>, title: &str) -> SetupPage {
    loop {
        let step = tokio::time::timeout(SOON * 4, setup.next()).await;
        match step.expect("a page in time").expect("a step") {
            SetupStep::Page(page) if page.title() == title => return page,
            SetupStep::Page(page) if page.is_confirmation() => {}
            step => panic!("{step:?} instead of `{title}`"),
        }
    }
}

/// The result of the setup; the pages of the driver's waits before it are passed over.
async fn result(setup: &mut SetupSession<'_>) -> SetupResult {
    loop {
        let step = tokio::time::timeout(SOON * 4, setup.next()).await;
        match step.expect("a result in time").expect("a step") {
            SetupStep::Done(result) => return result,
            SetupStep::Page(page) if page.is_confirmation() => {}
            SetupStep::Page(page) => panic!("the page `{}` instead of the result", page.title()),
        }
    }
}

/// The menu of the advanced setup.
async fn advanced(remote: &mut TestRemote) -> SetupSession<'_> {
    let intro = json!({ "uc.expert": "true" });
    let mut setup = remote.start_setup(true, intro).await.expect("started");
    page(&mut setup, "Configuration mode").await;
    setup
}

/// The action, for the one configured TV, up to its first page.
async fn action(remote: &mut TestRemote) -> (SetupSession<'_>, SetupPage) {
    let mut setup = advanced(remote).await;
    let action = json!({ "uc.action": SETUP_ADB });
    setup.answer(action).await.expect("the action");
    let first = page(&mut setup, SETUP).await;
    (setup, first)
}

/// Answers the first page with this port.
async fn enter(setup: &mut SetupSession<'_>, port: impl ToString) {
    let port = json!({ "adb_port": port.to_string() });
    setup.answer(port).await.expect("answered");
}

/// The port the first page shows.
fn shown_port(page: &SetupPage) -> &Value {
    &page.field("adb_port").expect("the port")["field"]["number"]["value"]
}

/// The user stands at the TV for as long as the driver waits, and allows nothing.
async fn nobody_allows_it(running: &Running, setup: &mut SetupSession<'_>, dialogs: usize) {
    page(setup, ALLOW).await;
    let shown = |record: &AdbRecord| record.dialogs == dialogs;
    running.wait_adb("the dialog", shown).await;
    pass(OFFER_WAIT).await;
}

// --- 5.1 The menu action ---

/// The actions of the menu that are the driver's own.
async fn own_actions(running: &Running, intro: Value) -> Vec<String> {
    let mut remote = running.remote().await;
    let mut setup = remote.start_setup(true, intro).await.expect("started");
    let menu = page(&mut setup, "Configuration mode").await;
    let items = menu.items("uc.action").into_iter();
    let own = items.filter(|id| ["pair_again", SETUP_ADB].contains(id));
    let own = own.map(str::to_owned).collect();
    setup.abort().await.expect("aborted");
    own
}

/// A configured TV with this Android version.
fn with_version(id: &str, address: &str, version: &str) -> Tv {
    let mut tv = tv(id, address);
    tv.set_os_version(version);
    tv
}

/// Spec "ADB is set up in the advanced setup": "Offered", "Normal setup", and a TV that is too old
/// alone.
#[tokio::test]
async fn the_action_is_offered_in_the_advanced_setup_only() {
    let expert = || json!({ "uc.expert": "true" });
    let running = Running::start(vec![with_version(TV, A, "14")], knowing_no_key()).await;
    let offered = own_actions(&running, expert()).await;
    assert_eq!(offered, ["pair_again", SETUP_ADB]);
    assert_eq!(own_actions(&running, json!({})).await, ["pair_again"]);

    let old = vec![with_version(TV, A, "9")];
    running.store.devices().replace(old).await.expect("stored");
    assert_eq!(own_actions(&running, expert()).await, ["pair_again"]);
    let unknown = vec![tv(TV, A)];
    let stored = running.store.devices().replace(unknown).await;
    stored.expect("stored");
    let offered = own_actions(&running, expert()).await;
    assert_eq!(offered, ["pair_again", SETUP_ADB]);
    assert!(running.network.adb_attempts().is_empty());
    running.stop().await;
}

/// Spec "Old Android version": only the TVs with Android 11 or newer can be chosen.
#[tokio::test]
async fn an_android_9_tv_cannot_be_chosen() {
    let tvs = vec![
        with_version(TV, A, "12"),
        with_version(OTHER, B, "9"),
        with_version("0A1B2C3D4E03", "192.0.2.3", "11"),
    ];
    let running = Running::start(tvs, knowing_no_key()).await;
    let mut remote = running.remote().await;
    let mut setup = advanced(&mut remote).await;
    let action = json!({ "uc.action": SETUP_ADB });
    setup.answer(action).await.expect("the action");
    let devices = page(&mut setup, "Set up ADB for a TV").await;
    assert_eq!(devices.items("uc.device"), [TV, "0A1B2C3D4E03"]);
    setup.abort().await.expect("aborted");
    drop(remote);
    running.stop().await;
}

// --- 5.2 The conversation ---

/// Specs "The setup says what ADB means before it connects" and "Allowed": the first page connects to
/// nothing, the key is offered once with the client name and 120 s, and the TV is stored with a new
/// key. The device task then connects without an offer and reads the lists.
#[tokio::test]
async fn a_key_the_user_always_allows_is_stored_and_used() {
    let running = Running::start(vec![tv(TV, A)], knowing_no_key()).await;
    has_inputs(&running.adb);
    running.adb.set_helper(helper(&["Kodi"]));
    running.adb.set_dialog(ALWAYS);
    let _user = running.using_the_tv().await;
    // The first connection completes the record.
    eventually("the model", || !running.stored().model().is_empty()).await;
    let before = running.stored();
    let mut remote = running.remote().await;
    let (mut setup, first) = action(&mut remote).await;
    assert_eq!(first.field_ids(), ["adb_note", "adb_prepare", "adb_port"]);
    let note = &first.field("adb_note").expect("the note")["field"]["label"]["value"]["en"];
    let note = note.as_str().expect("English");
    for said in [
        "Every device in the network that the TV once allowed can control the TV completely.",
        "The connection is not encrypted.",
        "Anyone who has this key, for example from a backup of the integration, can control the TV \
         completely.",
        "Buttons of the Remote can run any shell command on the TV.",
    ] {
        assert!(note.contains(said), "{note}");
    }
    assert_eq!(shown_port(&first), PORT);
    assert!(running.network.adb_attempts().is_empty());

    enter(&mut setup, PORT).await;
    assert_eq!(result(&mut setup).await, SetupResult::Completed);
    let member = running.member();
    assert_eq!(member, Adb::new(key().pem.clone(), PORT));
    let mut expected = before;
    expected.set_adb(Some(member));
    assert_eq!(running.stored(), expected, "nothing else changed");
    let offers = [AdbOffer {
        name: "test-remote-(Preview)".to_owned(),
        wait: Duration::from_secs(120),
    }];
    assert_eq!(running.offers(), offers);

    running.wait_lists(&format!("{ALL_ANSWERS}|Kodi")).await;
    let record = running.adb.record();
    // Asked, offered, checked, and the device task: one dialog, and no key but this one.
    assert_eq!((record.connections, record.dialogs), (4, 1));
    let shown = [format!("{} test-remote-(Preview)", public(key()))];
    assert_eq!(record.public_keys, shown);
    running.stop().await;
}

/// The public form of a key without its name.
fn public(key: &TestKey) -> &str {
    key.public_form.split(' ').next().expect("the key")
}

/// Spec "Always allow not ticked": the setup says so on the page of the next dialog, and stores the
/// TV once the third one is allowed for good.
#[tokio::test]
async fn a_key_allowed_without_the_tick_is_offered_again_up_to_the_third_dialog() {
    let before = tv(TV, A);
    let running = Running::start(vec![before.clone()], knowing_no_key()).await;
    let after = Duration::from_millis(300);
    let once = Dialog::Allow {
        after,
        always: false,
    };
    running.adb.set_dialog(once);
    let mut remote = running.remote().await;
    let (mut setup, _) = action(&mut remote).await;
    enter(&mut setup, PORT).await;
    assert_eq!(page(&mut setup, ALLOW).await.error_message(), None);
    let again = page(&mut setup, ALLOW).await;
    assert_eq!(again.error_message(), Some(ONCE_ONLY));
    assert_eq!(running.stored(), before, "nothing is stored yet");
    let second = |record: &AdbRecord| record.dialogs == 2;
    running.wait_adb("the second dialog", second).await;
    running.adb.set_dialog(ALWAYS);
    assert_eq!(result(&mut setup).await, SetupResult::Completed);
    assert_eq!(running.member().port(), PORT);
    assert_eq!(running.adb.record().dialogs, 3);
    running.stop().await;
}

/// Three dialogs allowed without the tick: the action ends and says why, and nothing changed.
#[tokio::test]
async fn after_three_dialogs_without_the_tick_the_action_ends() {
    let before = tv(TV, A);
    let running = Running::start(vec![before.clone()], knowing_no_key()).await;
    running.adb.set_dialog(ONCE);
    let mut script = SetupScript::new()
        .answer("adb.setup", [("adb_port", PORT.to_string())])
        .wait("adb.connecting");
    for _ in 0..MAX_OFFERS {
        script = script.wait("adb.allow").wait("adb.connecting");
    }
    let setup = tv_setup(&running.network, &running.store);
    let ended = setup
        .action(&mut script.ui(), SETUP_ADB, Some(before.clone()))
        .await
        .expect_err("not kept");
    assert!(script.is_done());
    assert_eq!(ended.kind(), SetupErrorKind::AuthorizationError);
    let reason = ended.message().and_then(|text| text.get("en"));
    assert_eq!(reason, Some(GIVEN_UP));
    assert_eq!(running.adb.record().dialogs, 3);
    running.unchanged(&before).await;
    running.stop().await;
}

/// Spec "No answer": after 120 s the page says to close the dialog, the key is offered again only
/// when the user asks for it, and after the third dialog the action ends without a change.
#[tokio::test]
async fn a_dialog_nobody_answers_is_offered_again_only_when_the_user_asks() {
    let before = tv(TV, A);
    let running = Running::start(vec![before.clone()], knowing_no_key()).await;
    let mut remote = running.remote().await;
    let (mut setup, _) = action(&mut remote).await;
    enter(&mut setup, PORT).await;
    for dialogs in 1..=2 {
        nobody_allows_it(&running, &mut setup, dialogs).await;
        let again = page(&mut setup, SETUP).await;
        assert_eq!(again.error_message(), Some(NOT_ALLOWED));
        // Asked once more without an offer, and then nothing until the user continues.
        tokio::time::sleep(Duration::from_millis(100)).await;
        let record = running.adb.record();
        assert_eq!((record.dialogs, record.open), (dialogs, 0));
        enter(&mut setup, PORT).await;
    }
    nobody_allows_it(&running, &mut setup, 3).await;
    let ended = result(&mut setup).await;
    let refused = SetupResult::Failed("AUTHORIZATION_ERROR".to_owned());
    assert_eq!(ended, refused);
    assert_eq!(running.offers().len(), 3);
    assert_eq!(running.adb.record().dialogs, 3);
    running.unchanged(&before).await;
    running.stop().await;
}

/// Design D11, step 4: the TV stored the key although the connection that offered it got no answer.
#[tokio::test]
async fn a_key_the_tv_stored_without_an_answer_is_found_after_the_wait() {
    let running = Running::start(vec![tv(TV, A)], knowing_no_key()).await;
    let mut remote = running.remote().await;
    let (mut setup, _) = action(&mut remote).await;
    enter(&mut setup, PORT).await;
    page(&mut setup, ALLOW).await;
    let shown = |record: &AdbRecord| record.dialogs == 1;
    running.wait_adb("the dialog", shown).await;
    running.adb.allow_key(&key().public_form);
    pass(OFFER_WAIT).await;
    assert_eq!(result(&mut setup).await, SetupResult::Completed);
    assert_eq!(running.member().port(), PORT);
    running.stop().await;
}

/// A TV that stores the key a moment after it opened the connection is not taken for one that does
/// not keep it.
#[tokio::test]
async fn a_tv_that_stores_the_key_a_moment_later_is_asked_twice() {
    let running = Running::start(vec![tv(TV, A)], knowing_no_key()).await;
    running.adb.set_dialog(ONCE);
    let mut remote = running.remote().await;
    let (mut setup, _) = action(&mut remote).await;
    enter(&mut setup, PORT).await;
    // The first question, the offer, and the first check.
    let checked = |record: &AdbRecord| record.signatures_rejected == 3 && record.open == 0;
    running.wait_adb("the check", checked).await;
    running.adb.allow_key(&key().public_form);
    pass(KEEP_WAIT).await;
    assert_eq!(result(&mut setup).await, SetupResult::Completed);
    let record = running.adb.record();
    assert_eq!((record.dialogs, record.signatures_accepted), (1, 1));
    running.stop().await;
}

/// A TV that ends the connection of the dialog, as one may do when the user denies the key.
#[tokio::test]
async fn a_dialog_that_ends_the_connection_is_not_allowed() {
    let running = Running::start(vec![tv(TV, A)], knowing_no_key()).await;
    let mut remote = running.remote().await;
    let (mut setup, _) = action(&mut remote).await;
    enter(&mut setup, PORT).await;
    page(&mut setup, ALLOW).await;
    let shown = |record: &AdbRecord| record.dialogs == 1;
    running.wait_adb("the dialog", shown).await;
    running.adb.close_connections();
    let again = page(&mut setup, SETUP).await;
    assert_eq!(again.error_message(), Some(NOT_ALLOWED));
    setup.abort().await.expect("aborted");
    drop(remote);
    running.stop().await;
}

/// Specs "Port changed only" and "Another port": a TV that knows the key shows no dialog, and the
/// new port is stored with the same key and used.
#[tokio::test]
async fn a_known_key_with_another_port_needs_no_dialog() {
    let running = Running::start(vec![adb_tv(TV, A)], allowing()).await;
    running.network.route_adb(A, ELSEWHERE, &running.adb);
    let _user = running.using_the_tv().await;
    running.net.scripted_adb().connected(1).await;
    let mut remote = running.remote().await;
    let (mut setup, first) = action(&mut remote).await;
    assert_eq!(shown_port(&first), PORT);
    enter(&mut setup, ELSEWHERE).await;
    assert_eq!(result(&mut setup).await, SetupResult::Completed);

    let member = running.member();
    assert_eq!(member.port(), ELSEWHERE);
    assert!(member.same_key(&Adb::new(key().pem.clone(), PORT)));
    assert_eq!(running.network.adb_keys_made(), 0);
    assert_eq!(running.offers(), []);
    assert_eq!(running.adb.record().dialogs, 0);
    let tries = running.net.scripted_adb().connected(2).await;
    assert_eq!(tries.last().map(|one| one.port), Some(ELSEWHERE));
    // The next time the page shows the stored port.
    let (mut setup, first) = action(&mut remote).await;
    assert_eq!(shown_port(&first), ELSEWHERE);
    setup.abort().await.expect("aborted");
    running.stop().await;
}

/// Spec `device-pairing` "Two TVs": each gets a key of its own.
#[tokio::test]
async fn two_tvs_get_different_keys() {
    let running = Running::start(vec![tv(TV, A), tv(OTHER, B)], knowing_no_key()).await;
    running.network.route_adb(B, PORT, &running.adb);
    running.adb.set_dialog(ALWAYS);
    let mut remote = running.remote().await;
    for id in [TV, OTHER] {
        let mut setup = advanced(&mut remote).await;
        let action = json!({ "uc.action": SETUP_ADB });
        setup.answer(action).await.expect("the action");
        page(&mut setup, "Set up ADB for a TV").await;
        let chosen = json!({ "uc.device": id });
        setup.answer(chosen).await.expect("chosen");
        page(&mut setup, SETUP).await;
        enter(&mut setup, PORT).await;
        assert_eq!(result(&mut setup).await, SetupResult::Completed);
    }
    let of = |id: &str| running.store.get(id).and_then(|tv| tv.adb().cloned());
    assert_eq!(of(TV), Some(Adb::new(key().pem.clone(), PORT)));
    assert_eq!(of(OTHER), Some(Adb::new(other_key().pem.clone(), PORT)));
    running.stop().await;
}

/// A stored key that cannot be loaded is replaced by a new one.
#[tokio::test]
async fn a_stored_key_that_does_not_load_is_replaced() {
    let mut broken = tv(TV, A);
    broken.set_adb(Some(Adb::new("no key", PORT)));
    let running = Running::start(vec![broken], knowing_no_key()).await;
    running.adb.set_dialog(ALWAYS);
    let mut remote = running.remote().await;
    let (mut setup, _) = action(&mut remote).await;
    enter(&mut setup, PORT).await;
    assert_eq!(result(&mut setup).await, SetupResult::Completed);
    assert_eq!(running.member(), Adb::new(key().pem.clone(), PORT));
    running.stop().await;
}

/// Specs "Port out of range", "Debugging off" and "Wireless debugging only": the first page shows
/// again with the reason, nothing is stored, and the same setup still succeeds after it.
#[tokio::test]
async fn each_failure_shows_the_first_page_again_with_its_reason() {
    let before = tv(TV, A);
    let running = Running::start(vec![before.clone()], knowing_no_key()).await;
    let tls = SimulatedAdb::start(asking_for_tls()).await;
    running.network.route_adb(A, 37001, &tls);
    running.network.hang_adb(A, 37002);
    running.adb.set_dialog(ALWAYS);
    let mut remote = running.remote().await;
    let (mut setup, _) = action(&mut remote).await;

    let range = "The port is a whole number from 1 to 65535.";
    let unreachable = |port: u16| {
        format!(
            "ADB does not answer at port {port} of the TV. Turn on network debugging on the TV and \
             check the port. After a restart, a TV can take several minutes."
        )
    };
    let tls_only = "The TV offers only wireless debugging with a pairing code at port 37001. This \
                    is not supported. The guide of this integration tells what else is possible.";
    for (port, reason) in [
        ("70000", range.to_owned()),
        ("0", range.to_owned()),
        ("5556", unreachable(5556)),
        ("37001", tls_only.to_owned()),
    ] {
        enter(&mut setup, port).await;
        let again = page(&mut setup, SETUP).await;
        assert_eq!(again.error_message(), Some(reason.as_str()), "{port}");
        assert_eq!(running.stored(), before, "{port}");
    }
    // A port that takes the connection and says nothing: 10 s.
    enter(&mut setup, 37002).await;
    page(&mut setup, CONNECTING).await;
    pass(Duration::from_secs(10)).await;
    let again = page(&mut setup, SETUP).await;
    assert_eq!(again.error_message(), Some(unreachable(37002).as_str()));
    assert_eq!(running.offers(), [], "no dialog for any of them");

    enter(&mut setup, PORT).await;
    assert_eq!(result(&mut setup).await, SetupResult::Completed);
    assert_eq!(running.member().port(), PORT);
    running.stop().await;
}

/// Design D11: an offer that does not reach the TV shows no dialog there, so it is none of the three.
#[tokio::test]
async fn an_offer_that_does_not_reach_the_tv_does_not_count() {
    let running = Running::start(vec![tv(TV, A)], knowing_no_key()).await;
    let offers = usize::try_from(MAX_OFFERS).expect("a few");
    running.network.lose_adb_offers(offers);
    running.adb.set_dialog(ALWAYS);
    let mut remote = running.remote().await;
    let (mut setup, _) = action(&mut remote).await;
    for _ in 0..offers {
        enter(&mut setup, PORT).await;
        let again = page(&mut setup, SETUP).await;
        let reason = again.error_message().expect("a reason");
        assert!(reason.starts_with("ADB does not answer"), "{reason}");
    }
    assert_eq!(running.adb.record().dialogs, 0);
    enter(&mut setup, PORT).await;
    assert_eq!(result(&mut setup).await, SetupResult::Completed);
    assert_eq!(running.adb.record().dialogs, 1);
    running.stop().await;
}

/// The page on which a setup is aborted.
#[derive(Debug, Clone, Copy)]
enum Abort {
    First,
    Connecting,
    Allow,
    /// The page of the second dialog.
    AllowAgain,
    /// The first page, shown again with a reason.
    Problem,
}

/// An abort on each page leaves the stored TV as it was and no connection open, for a TV without ADB
/// and for one whose stored key the TV forgot.
#[tokio::test]
async fn an_abort_on_any_page_changes_nothing() {
    for at in [
        Abort::First,
        Abort::Connecting,
        Abort::Allow,
        Abort::AllowAgain,
        Abort::Problem,
    ] {
        for before in [tv(TV, A), adb_tv(TV, A)] {
            abort_on(at, before).await;
        }
    }
}

async fn abort_on(at: Abort, before: Tv) {
    let running = Running::start(vec![before.clone()], knowing_no_key()).await;
    running.network.hang_adb(A, 37002);
    let mut remote = running.remote().await;
    let (mut setup, _) = action(&mut remote).await;
    match at {
        Abort::First => {}
        Abort::Connecting => {
            enter(&mut setup, 37002).await;
            page(&mut setup, CONNECTING).await;
        }
        Abort::Allow => {
            enter(&mut setup, PORT).await;
            page(&mut setup, ALLOW).await;
            let shown = |record: &AdbRecord| record.dialogs == 1;
            running.wait_adb("the dialog", shown).await;
        }
        Abort::AllowAgain => {
            running.adb.set_dialog(Dialog::Allow {
                after: Duration::from_millis(300),
                always: false,
            });
            enter(&mut setup, PORT).await;
            page(&mut setup, ALLOW).await;
            let again = page(&mut setup, ALLOW).await;
            assert_eq!(again.error_message(), Some(ONCE_ONLY));
        }
        Abort::Problem => {
            enter(&mut setup, 5556).await;
            page(&mut setup, SETUP).await;
        }
    }
    setup.abort().await.expect("aborted");
    running.unchanged(&before).await;
    // Nothing goes on after it.
    let attempts = running.network.adb_attempts().len();
    pass(OFFER_WAIT).await;
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(running.network.adb_attempts().len(), attempts, "{at:?}");
    running.unchanged(&before).await;
    drop(remote);
    running.stop().await;
}

// --- 5.3 The mark, the device page and the checkbox ---

/// Spec "A TV that does not know the ADB key is marked", "Key expired": the TV is marked and
/// preselected, the action offers the stored key, and the mark goes: ADB is connected again.
#[tokio::test]
async fn a_marked_tv_is_preselected_and_connected_again_after_the_action() {
    let other = with_version(OTHER, B, "14");
    let running = Running::start(vec![other, adb_tv(TV, A)], knowing_no_key()).await;
    let _user = running.using_the_tv().await;
    eventually("the mark", || running.member().needs_authorisation()).await;
    running.adb.set_dialog(ALWAYS);

    let mut remote = running.remote().await;
    let mut setup = advanced(&mut remote).await;
    let action = json!({ "uc.action": SETUP_ADB });
    setup.answer(action).await.expect("the action");
    let devices = page(&mut setup, "Set up ADB for a TV").await;
    let dropdown = &devices.field("uc.device").expect("the devices")["field"]["dropdown"];
    assert_eq!(dropdown["value"], TV, "preselected");
    let marked = dropdown["items"].as_array().expect("items").iter();
    let labels: Vec<&str> = marked
        .filter_map(|item| item["label"]["en"].as_str())
        .collect();
    let reason = "set up ADB again: the TV no longer knows the key";
    assert!(
        labels[1].starts_with("! ") && labels[1].ends_with(reason),
        "{labels:?}"
    );
    let chosen = json!({ "uc.device": TV });
    setup.answer(chosen).await.expect("chosen");
    page(&mut setup, SETUP).await;
    enter(&mut setup, PORT).await;
    assert_eq!(result(&mut setup).await, SetupResult::Completed);

    let member = running.member();
    assert!(!member.needs_authorisation(), "the mark is gone");
    assert!(member.same_key(&Adb::new(key().pem.clone(), PORT)));
    assert_eq!(running.network.adb_keys_made(), 0, "the stored key");
    running.net.scripted_adb().connected(1).await;
    assert_eq!(running.adb.record().dialogs, 1);
    running.stop().await;
}

/// Design "Phase 2" and "Phase 5": the driver marks the key while the action runs, since the TV
/// forgot it only now. The action has the key allowed after that, so the mark goes with it.
#[tokio::test]
async fn a_mark_the_driver_sets_while_the_action_runs_goes_with_its_success() {
    let running = Running::start(vec![adb_tv(TV, A)], allowing()).await;
    let _user = running.using_the_tv().await;
    running.net.scripted_adb().connected(1).await;
    let mut remote = running.remote().await;
    let (mut setup, _) = action(&mut remote).await;
    assert!(!running.member().needs_authorisation());
    running.adb.forget_keys();
    running.adb.close_connections();
    eventually("the mark", || running.member().needs_authorisation()).await;
    running.adb.set_dialog(ALWAYS);
    enter(&mut setup, PORT).await;
    assert_eq!(result(&mut setup).await, SetupResult::Completed);
    assert!(!running.member().needs_authorisation());
    running.net.scripted_adb().connected(2).await;
    running.stop().await;
}

/// Design "Phase 3": the mark could not be written, so the stored TV has none and the device task has
/// stopped. A setup with the same key and port gets ADB going again.
#[cfg(unix)]
#[tokio::test]
async fn a_setup_after_a_mark_that_could_not_be_written_connects_again() {
    use std::fs::{Permissions, set_permissions};
    use std::os::unix::fs::PermissionsExt;

    let running = Running::start(vec![adb_tv(TV, A)], knowing_no_key()).await;
    let mode = |mode| set_permissions(running.config.path(), Permissions::from_mode(mode));
    mode(0o555).expect("read only");
    if std::fs::write(running.config.file("probe"), "").is_ok() {
        // Run as root: the directory cannot be made read-only.
        running.stop().await;
        return;
    }
    let _user = running.using_the_tv().await;
    let tries = running.net.scripted_adb();
    tries.failed(ErrorKind::NotAuthorised).await;
    let count = tries.tries().len();
    pass(Duration::from_secs(60)).await;
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(tries.tries().len(), count, "stopped");
    assert!(!running.member().needs_authorisation(), "not written");
    mode(0o755).expect("writable");

    running.adb.set_dialog(ALWAYS);
    let mut remote = running.remote().await;
    let (mut setup, _) = action(&mut remote).await;
    enter(&mut setup, PORT).await;
    assert_eq!(result(&mut setup).await, SetupResult::Completed);
    running.net.scripted_adb().connected(1).await;
    running.stop().await;
}

/// Design D3: a helper that was left out, since its start ended the connection three times, is
/// started again after a setup that kept the key and the port.
#[tokio::test]
async fn a_helper_left_out_is_back_after_a_setup_with_the_same_key_and_port() {
    let running = Running::start(vec![adb_tv(TV, A)], allowing()).await;
    has_inputs(&running.adb);
    running.adb.set_helper(HelperConfig {
        fault: Some(HelperFault::NoGreeting),
        ..helper(&["Kodi"])
    });
    let _user = running.using_the_tv().await;
    for start in 1..=3 {
        let started = |record: &AdbRecord| record.helper_runs().count() == start;
        running.wait_adb("the start", started).await;
        // The keeper has read that the helper starts before the connection ends.
        tokio::time::sleep(Duration::from_millis(50)).await;
        running.adb.close_connections();
        pass(Duration::from_secs(5)).await;
    }
    running.wait_lists(&format!("{WITHOUT_THE_HELPER}|")).await;
    running.adb.set_helper_fault(None);

    let before = running.member();
    let mut remote = running.remote().await;
    let (mut setup, _) = action(&mut remote).await;
    enter(&mut setup, PORT).await;
    assert_eq!(result(&mut setup).await, SetupResult::Completed);
    let member = running.member();
    assert!(member.same_key(&before) && member.port() == before.port());
    running.wait_lists(&format!("{ALL_ANSWERS}|Kodi")).await;
    running.stop().await;
}

/// Opens the pages of "Configure a device" in the advanced setup: the device page and the options
/// page, answered with `values`.
async fn configure(running: &Running, values: Value) -> (SetupPage, SetupPage) {
    let mut remote = running.remote().await;
    let mut setup = advanced(&mut remote).await;
    let action = json!({ "uc.action": "configure" });
    setup.answer(action).await.expect("configure");
    let device = page(&mut setup, "About this TV").await;
    setup.answer(json!({})).await.expect("answered");
    let options = page(&mut setup, "TV options").await;
    setup.answer(values).await.expect("answered");
    assert_eq!(result(&mut setup).await, SetupResult::Completed);
    (device, options)
}

/// What the row "ADB" of the device page says.
fn row(page: &SetupPage) -> Option<&str> {
    page.field("adb")?["field"]["label"]["value"]["en"].as_str()
}

/// Specs "ADB can be turned off" and "Turning ADB off removes what belongs to it": both states of
/// the row, the checkbox, and what goes with the member.
#[tokio::test]
async fn adb_is_turned_off_on_the_options_page() {
    let running = Running::start(vec![adb_tv(TV, A)], allowing()).await;
    has_inputs(&running.adb);
    running.adb.set_helper(helper(&["Kodi"]));
    let _user = running.using_the_tv().await;
    running.wait_lists(&format!("{ALL_ANSWERS}|Kodi")).await;
    assert!(running.adb.has_helper_file());

    // Kept while it is checked.
    let checked = json!({ "volume_step": "10", "adb": "true" });
    let (device, options) = configure(&running, checked).await;
    assert_eq!(row(&device), Some("set up"));
    let field = options.field("adb").expect("the checkbox");
    assert_eq!(field["field"]["checkbox"]["value"], true, "{field}");
    assert_eq!(running.member(), Adb::new(key().pem.clone(), PORT));
    assert_eq!(running.adb.record().connections, 1, "not opened again");

    running
        .store
        .mark_adb_needs_authorisation(TV, &running.member())
        .await
        .expect("marked");
    let cleared = json!({ "volume_step": "10", "adb": "false" });
    let (device, _) = configure(&running, cleared).await;
    let forgotten = "set up, but the TV no longer knows the key";
    assert_eq!(row(&device), Some(forgotten));
    assert!(device.field("attention").is_some());

    assert_eq!(running.stored().adb(), None);
    running.wait_lists("|").await;
    eventually("the driver's file is deleted", || {
        !running.adb.has_helper_file()
    })
    .await;
    let kept = adb::dir_of(running.data.path(), TV).expect("a plain name");
    eventually("the kept lists are deleted", || !kept.exists()).await;

    let (device, options) = configure(&running, json!({ "volume_step": "10" })).await;
    assert_eq!(row(&device), None);
    assert!(options.field("adb").is_none());
    running.stop().await;
}

/// `action_applies`: "Set up ADB for a TV" not to a TV that is too old, the others as before.
#[tokio::test]
async fn the_action_does_not_apply_to_an_old_tv() {
    let running = Running::start(Vec::new(), knowing_no_key()).await;
    let setup = tv_setup(&running.network, &running.store);
    let old = with_version(TV, A, "10");
    assert!(!setup.action_applies(SETUP_ADB, &old));
    assert!(setup.action_applies("pair_again", &old));
    assert!(setup.action_applies(SETUP_ADB, &with_version(TV, A, "11")));
    running.stop().await;
}

/// The texts of the setup are in the catalog, in German and French as in English, with the names
/// Android gives its dialog in that language.
#[test]
fn the_texts_name_the_dialog_in_the_language_of_the_user() {
    let texts = texts::catalog().expect("a catalog");
    let args = ucr_integration::i18n::Args::new().with("name", "TV");
    let message = texts.format("adb.allow.message", &args);
    for (language, tick) in [
        ("en", "\"Always allow from this computer\""),
        ("de_DE", "„Von diesem Computer immer zulassen“"),
        ("de_CH", "«Von diesem Computer immer zulassen»"),
        ("fr_FR", "« Toujours autoriser sur cet ordinateur »"),
    ] {
        let text = message.get(language).expect("the language");
        assert!(text.contains(tick), "{text}");
    }
}
