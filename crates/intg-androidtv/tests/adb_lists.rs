//! The lists of ADB in the device task and the registry (tasks 4.2 to 4.4 of the change
//! adb-features): what the view is given and when, a TV that is slow or silent, ADB that is turned
//! off, and a SHIELD paired for its apps that has ADB as well. The keeper itself is in
//! `adb_keeper.rs`. The connections are real I/O; long times are skipped.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

mod support;

use std::time::Duration;

use adb_client::core::launch::{Category, app_command};
use adb_client::core::query::{input_labels, inputs};
use fake_tv::adb::helper::{HelperConfig, HelperFault};
use fake_tv::adb::{AdbRecord, Script};
use fake_tv::shield::{ShieldConfig, SimulatedShield, app};
use intg_androidtv::adb::sources::Sources;
use intg_androidtv::apps::Apps;
use intg_androidtv::device::commands::{AdbCommand, Command, CommandError};
use intg_androidtv::installed::list::{InstalledApp, InstalledApps};
use intg_androidtv::store::Adb;
use support::adb::{
    A, ALL_ANSWERS, OTHER, PORT, Running, TV, WITHOUT_THE_HELPER, adb_tv, allowing, asked,
    has_inputs, helper, keep, kept, key, readings, use_tv_set, user_set,
};
use support::adb_keeper::{LIST, SECOND, exiting, settle};
use support::devices::{Driver, ScriptedNetwork, pass, push, remote, shield_pairing, states};
use support::{TestDir, eventually};
use tokio::time::Instant;
use ucr_integration_testing::TestRemote;

/// One TV set with ADB and the helper `config`, on the data directory `data`.
async fn tv_set(data: TestDir, config: HelperConfig) -> Running {
    let tvs = vec![adb_tv(TV, A)];
    let net = ScriptedNetwork::default();
    let running = Running::start(Driver::start().await, data, net, allowing(), true, tvs).await;
    has_inputs(&running.adb);
    running.adb.set_helper(config);
    running
}

/// "Open <name>", as the source list asks for it.
fn open(name: &str) -> Command {
    let package = format!("com.example.{}", name.to_lowercase());
    Command::Adb(AdbCommand::OpenApp {
        activity: Some(format!("{package}.Main")),
        fallback: package.clone(),
        package,
    })
}

/// The text of that command.
fn command_of(name: &str) -> String {
    let package = format!("com.example.{}", name.to_lowercase());
    let activity = format!("{package}.Main");
    app_command(&package, &activity, Category::LeanbackLauncher).expect("a command")
}

/// Specs "Driver restart", "The lists are read at every ADB connection and kept": the view has the
/// kept lists before anybody uses the TV, and those of the TV with each connection.
#[tokio::test]
async fn the_view_has_the_kept_lists_first_and_then_those_of_the_tv() {
    let data = TestDir::new();
    keep(&data, TV, LIST);
    let running = tv_set(data, helper(&["Kodi", "Plex"])).await;
    running.wait_lists("Kept|Kodi").await;
    assert_eq!(running.tries().tries().len(), 0, "nobody uses the TV");

    let mut remote = running.connected().await;
    let read = format!("{ALL_ANSWERS}|Kodi,Plex");
    running.wait_lists(&read).await;
    let file = || std::fs::read_to_string(kept(&running.data, TV)).unwrap_or_default();
    eventually("kept", || file().contains("com.example.plex")).await;

    // The Remote sleeps: ADB is closed, and the lists stay. Then the next connection.
    remote
        .send_event("enter_standby", None)
        .await
        .expect("sent");
    running.wait_adb("closed", |record| record.open == 0).await;
    settle().await;
    assert_eq!(running.lists_of(TV).last(), Some(&read));
    running.adb.set_helper(helper(&["Kodi", "Plex", "Arte"]));
    remote.send_event("exit_standby", None).await.expect("sent");
    running
        .wait_lists(&format!("{ALL_ANSWERS}|Arte,Kodi,Plex"))
        .await;
    let record = running.adb.record();
    assert_eq!((record.connections, readings(&record)), (2, 2));
    assert_eq!(record.violations, Vec::<String>::new());
    assert_eq!(states(&mut remote).await, [], "nothing of it is a state");
    running.stop().await;
}

/// The connection the TV ends by itself: the keeper reads on the next one, and what it asked on the
/// old one changes nothing.
#[tokio::test]
async fn a_connection_lost_while_a_list_is_read_leads_to_a_new_reading() {
    let data = TestDir::new();
    keep(&data, TV, LIST);
    let config = HelperConfig {
        fault: Some(HelperFault::NoAnswers),
        ..helper(&["Plex"])
    };
    let running = tv_set(data, config).await;
    let _remote = running.connected().await;
    let times = |times: usize| move |record: &AdbRecord| asked(record, "apps") == times;
    running.wait_adb("the question", times(1)).await;
    running.adb.close_connections();
    running.tries().connected(2).await;
    running.wait_adb("the question again", times(2)).await;
    assert_eq!(running.lists_of(TV), ["Kept|Kodi"], "it stays meanwhile");
    running.adb.set_helper_fault(None);
    let read = format!("{ALL_ANSWERS}|Plex");
    running.wait_lists(&read).await;
    assert_eq!(running.lists_of(TV), ["Kept|Kodi", &read]);
    running.stop().await;
}

/// Spec "A new app on a connection that stays": the TV's standby as both sides tell it.
#[tokio::test]
async fn an_app_installed_during_a_standby_is_listed_on_the_same_connection() {
    let running = tv_set(TestDir::new(), helper(&["Kodi"])).await;
    let _remote = running.connected().await;
    running.wait_lists(&format!("{ALL_ANSWERS}|Kodi")).await;
    pass(SECOND).await;
    settle().await;
    running.report_power(0, false).await;
    use_tv_set(&running.adb, false);
    pass(SECOND).await;
    settle().await;
    running.adb.set_helper(helper(&["Kodi", "Plex"]));
    running.report_power(0, true).await;
    pass(SECOND).await;
    running
        .wait_lists(&format!("{ALL_ANSWERS}|Kodi,Plex"))
        .await;
    settle().await;
    let record = running.adb.record();
    assert_eq!((record.connections, readings(&record)), (1, 2), "once");
    running.stop().await;
}

/// Spec "A standby of a TV without the helper": the remote connection tells its end, and the lists are
/// read again on the ADB connection that stayed.
#[tokio::test]
async fn without_the_helper_the_lists_are_read_again_after_a_standby() {
    let running = Running::with(allowing()).await;
    has_inputs(&running.adb);
    let _remote = running.connected().await;
    running.wait_lists(&format!("{WITHOUT_THE_HELPER}|")).await;
    settle().await;
    for (standby, name) in [(1, "Box"), (2, "Player")] {
        running.report_power(0, false).await;
        user_set(&running.adb, &[(2, "Console"), (3, name)], &[4]);
        settle().await;
        assert_eq!(readings(&running.adb.record()), standby, "none in standby");
        running.report_power(0, true).await;
        running
            .wait_lists(&format!("Console,{name},HDMI 4,Composite|"))
            .await;
        settle().await;
        let record = running.adb.record();
        assert_eq!((record.connections, readings(&record)), (1, standby + 1));
    }
    running.stop().await;
}

/// Spec "The start of the helper ends the connection": after the third time the inputs are read
/// without it, until ADB is turned off and on again.
#[tokio::test]
async fn a_helper_whose_start_ends_the_connection_is_left_out() {
    let (running, _remote) = with_a_helper_left_out().await;
    running.set_adb(None).await;
    running.wait_lists("|").await;
    let again = Adb::new(key().pem.clone(), PORT);
    running.set_adb(Some(again)).await;
    running.wait_lists(&format!("{ALL_ANSWERS}|Kodi")).await;
    running.stop().await;
}

/// The same, until ADB is set up with another port while it is on, which keeps the keeper.
#[tokio::test]
async fn a_helper_left_out_is_started_again_when_adb_is_set_up_again() {
    let (running, _remote) = with_a_helper_left_out().await;
    let again = Adb::new(key().pem.clone(), PORT + 1);
    running.set_adb(Some(again)).await;
    running.wait_lists(&format!("{ALL_ANSWERS}|Kodi")).await;
    running.stop().await;
}

/// A TV whose helper is left out, since its start ended three connections. From now on it would run.
async fn with_a_helper_left_out() -> (Running, TestRemote) {
    let config = HelperConfig {
        fault: Some(HelperFault::NoGreeting),
        ..helper(&["Kodi"])
    };
    let running = tv_set(TestDir::new(), config).await;
    let remote = running.connected().await;
    let runs = |runs: usize| move |record: &AdbRecord| record.helper_runs().count() == runs;
    for start in 1..=3 {
        running.wait_adb("the start", runs(start)).await;
        settle().await;
        assert_eq!(running.lists_of(TV), Vec::<String>::new());
        running.adb.close_connections();
        pass(5 * SECOND).await;
    }
    running.wait_lists(&format!("{WITHOUT_THE_HELPER}|")).await;
    let record = running.adb.record();
    assert_eq!((record.connections, record.helper_runs().count()), (4, 3));
    running.adb.set_helper_fault(None);
    (running, remote)
}

/// Spec "Removed on the TV": "not found", and the list is read again. An app that is started asks for
/// nothing.
#[tokio::test]
async fn an_app_that_is_not_found_has_the_lists_read_again() {
    let running = tv_set(TestDir::new(), helper(&["Kodi", "Plex"])).await;
    let _remote = running.connected().await;
    running
        .wait_lists(&format!("{ALL_ANSWERS}|Kodi,Plex"))
        .await;
    let started = Script::output("Starting: Intent { act=android.intent.action.MAIN }\n");
    running.adb.set_command(&command_of("Kodi"), started);
    assert_eq!(running.send(open("Kodi")).await, Ok(()));
    settle().await;
    assert_eq!(readings(&running.adb.record()), 1);

    running.adb.set_helper(helper(&["Kodi"]));
    let missing = "Error: Activity class {com.example.plex/x} does not exist.\n";
    let missing = Script::answer("", missing, 1);
    running.adb.set_command(&command_of("Plex"), missing);
    let result = running.send(open("Plex")).await;
    assert_eq!(result, Err(CommandError::AdbNotStarted));
    running.wait_lists(&format!("{ALL_ANSWERS}|Kodi")).await;
    assert_eq!(readings(&running.adb.record()), 2);
    running.stop().await;
}

/// A TV that takes everything and answers nothing: a key press, the turning off of ADB and the end of
/// the driver wait for nothing the keeper asked.
#[tokio::test]
async fn a_tv_that_answers_nothing_holds_no_key_and_no_end_up() {
    for turned_off in [true, false] {
        let config = HelperConfig {
            fault: Some(HelperFault::NoAnswers),
            ..helper(&["Kodi"])
        };
        let running = tv_set(TestDir::new(), config).await;
        for command in [inputs::QUERY.command, input_labels::QUERY.command] {
            running.adb.set_command(command, Script::Endless);
        }
        let mut remote = running.connected().await;
        let is_asked = |record: &AdbRecord| asked(record, "apps") == 1;
        running.wait_adb("the question", is_asked).await;
        running.adb.set_silent(true);
        let start = Instant::now();
        assert_eq!(push(&mut remote, TV).await, 200);
        if turned_off {
            running.set_adb(None).await;
            running.wait_lists("|").await;
        }
        // Without the server of the test, which waits for its Remote.
        running.devices.stop().await;
        assert!(start.elapsed() < Duration::from_secs(1), "{turned_off}");
        running.driver.stop().await;
    }
}

/// Spec "Turning ADB off removes what belongs to it", with a keeper that reads: the view has no
/// lists, the helper ends, and what is kept is deleted and does not come back.
#[tokio::test]
async fn turning_adb_off_ends_the_lists_and_nothing_comes_back() {
    for reading in [false, true] {
        let running = tv_set(TestDir::new(), helper(&["Kodi"])).await;
        let _remote = running.connected().await;
        running.wait_lists(&format!("{ALL_ANSWERS}|Kodi")).await;
        eventually("kept", || kept(&running.data, TV).exists()).await;
        if reading {
            running.adb.set_helper(HelperConfig {
                fault: Some(HelperFault::NoAnswers),
                ..helper(&["Kodi", "Plex"])
            });
            // Not found: the lists are read again.
            let missing = Script::answer("", "Error: no such activity\n", 1);
            running.adb.set_command(&command_of("Arte"), missing);
            let result = running.send(open("Arte")).await;
            assert_eq!(result, Err(CommandError::AdbNotStarted));
            let is_asked = |record: &AdbRecord| asked(record, "apps") == 2;
            running.wait_adb("the question", is_asked).await;
            running.set_adb(None).await;
            running.adb.set_helper_fault(None);
        } else {
            running.set_adb(None).await;
        }
        running.wait_lists("|").await;
        let dir = running.data.file("adb").join(TV);
        eventually("deleted", || !dir.exists()).await;
        eventually("the file on the TV", || !running.adb.has_helper_file()).await;
        let closed = |record: &AdbRecord| record.open == 0 && record.helpers_running() == 0;
        running.wait_adb("closed", closed).await;
        settle().await;
        assert!(!dir.exists());

        // ADB again: the lists are read anew.
        let again = Adb::new(key().pem.clone(), PORT);
        running.set_adb(Some(again)).await;
        let last = if reading { "Kodi,Plex" } else { "Kodi" };
        running.wait_lists(&format!("{ALL_ANSWERS}|{last}")).await;
        running.stop().await;
    }
}

/// Each TV has a keeper of its own, and a TV without ADB has none.
#[tokio::test]
async fn a_tv_without_adb_is_given_no_lists() {
    let tvs = vec![adb_tv(TV, A), support::devices::tv(OTHER, A)];
    let running = Running::with_tvs(allowing(), tvs).await;
    has_inputs(&running.adb);
    running.adb.set_helper(helper(&["Kodi"]));
    let _remote = remote(&running.driver, &[TV, OTHER]).await;
    running.wait_lists(&format!("{ALL_ANSWERS}|Kodi")).await;
    assert_eq!(running.lists_of(OTHER), Vec::<String>::new());
    running.stop().await;
}

/// Task 4.3, spec "A TV without the helper": the inputs of the shell in front of the built-in apps.
#[tokio::test]
async fn a_tv_without_the_helper_has_its_inputs_and_the_built_in_apps() {
    let running = Running::with(allowing()).await;
    has_inputs(&running.adb);
    let _remote = running.connected().await;
    running.wait_lists(&format!("{WITHOUT_THE_HELPER}|")).await;
    // The source list the media player makes of it.
    let lists = intg_androidtv::installed::file::load_lists;
    let dir = intg_androidtv::adb::dir_of(running.data.path(), TV).expect("a plain name");
    eventually("kept", || dir.join("apps.json").exists()).await;
    let lists = lists(&dir).0.expect("kept");
    let built_in = Apps::built_in();
    let sources = Sources::new(&lists, None, &built_in).source_list();
    assert_eq!(sources[..4], ["Console", "HDMI 2", "HDMI 4", "Composite"]);
    assert_eq!(sources[4..], built_in.source_list());
    running.stop().await;
}

// --- 4.4: a SHIELD paired for its apps ---------------------------------------------------------------

/// The specs of "A SHIELD paired for its apps keeps the SHIELD's list": the list and the start of an
/// app are the SHIELD's, and ADB tells the inputs only. The SHIELD's apps turned off: ADB reads its
/// own at once, on the same connection. Paired again: they go.
#[tokio::test]
async fn a_shield_with_adb_keeps_the_list_of_its_own_until_it_is_turned_off() {
    let shield = SimulatedShield::start(ShieldConfig::default()).await;
    shield.set_apps(vec![app("org.xbmc.kodi", "Kodi")]);
    let net = ScriptedNetwork::default();
    net.shield_at(shield.port());
    let mut both = adb_tv(TV, A);
    let pairing = shield_pairing(&shield, "0123456789abcdef");
    both.set_shield(Some(pairing.clone()));
    let driver = Driver::start().await;
    let running = Running::start(driver, TestDir::new(), net, allowing(), true, vec![both]).await;
    has_inputs(&running.adb);
    running.adb.set_helper(helper(&["Arte"]));
    let _remote = running.connected().await;
    let of_the_shield = || {
        let lines = running.hooks.viewed.lines();
        let mut lines = lines.iter().rev();
        lines.find_map(|line| {
            line.strip_prefix(&format!("{TV} shield apps "))
                .map(str::to_owned)
        })
    };
    eventually("the SHIELD's", || {
        of_the_shield().as_deref() == Some("Kodi")
    })
    .await;
    running.wait_lists(&format!("{ALL_ANSWERS}|")).await;
    let record = running.adb.record();
    assert_eq!((asked(&record, "apps"), asked(&record, "inputs")), (0, 1));

    // The start of an app is the SHIELD's: ADB does not know it.
    let kodi = InstalledApp {
        package: "org.xbmc.kodi".to_owned(),
        name: "Kodi".to_owned(),
        activity: None,
    };
    let list = InstalledApps::new([kodi]);
    let dir = intg_androidtv::adb::dir_of(running.data.path(), TV).expect("a plain name");
    eventually("kept", || dir.join("apps.json").exists()).await;
    let lists = intg_androidtv::installed::file::load_lists(&dir)
        .0
        .expect("kept");
    let sources = Sources::new(&lists, Some(&list), &Apps::built_in());
    assert_eq!(
        sources.source_list().last().map(String::as_str),
        Some("Kodi")
    );
    assert_eq!(sources.select("Kodi", &Apps::built_in()), None);
    let launch = Command::LaunchShield {
        package: "org.xbmc.kodi".to_owned(),
        fallback: None,
    };
    assert_eq!(running.send(launch).await, Ok(()));
    assert_eq!(shield.record().launches, ["org.xbmc.kodi"]);
    let of_adb = running.adb.record().streams;
    assert!(
        !of_adb
            .iter()
            .any(|stream| stream.command.starts_with("am "))
    );

    // Turned off while ADB stays.
    let devices = running.store.devices();
    let changed = devices.update(TV, |tv| tv.set_shield(None)).await;
    changed.expect("stored");
    running.wait_lists(&format!("{ALL_ANSWERS}|Arte")).await;
    let record = running.adb.record();
    assert_eq!((record.connections, readings(&record)), (1, 1));
    assert_eq!((asked(&record, "apps"), asked(&record, "inputs")), (1, 1));

    // Paired again.
    let changed = devices.update(TV, |tv| tv.set_shield(Some(pairing))).await;
    changed.expect("stored");
    running.wait_lists(&format!("{ALL_ANSWERS}|")).await;
    running.stop().await;
}

/// A helper that waits to be started again is not started any more when ADB is turned off.
#[tokio::test]
async fn turning_adb_off_ends_a_restart_that_waits() {
    let running = tv_set(TestDir::new(), helper(&["Kodi"])).await;
    let _remote = running.connected().await;
    running.wait_lists(&format!("{ALL_ANSWERS}|Kodi")).await;
    running.adb.set_helper_fault(Some(exiting(137)));
    let ended = |record: &AdbRecord| record.helpers_running() == 0;
    running.wait_adb("the end", ended).await;
    running.adb.set_helper_fault(None);
    settle().await;
    running.set_adb(None).await;
    running.wait_lists("|").await;
    pass(60 * SECOND).await;
    settle().await;
    assert_eq!(running.adb.record().helper_runs().count(), 1);
    running.stop().await;
}
