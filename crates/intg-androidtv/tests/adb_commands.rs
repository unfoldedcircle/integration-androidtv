//! The user's own shell commands over ADB (phase 7 of the change adb-features; `remote-entity`,
//! `command-mapping`), with the SDK's test client `TestRemote`, a scripted TV and the simulated ADB
//! device: each row of the table of design D10. The log is in `adb_commands_log.rs`.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

mod support;

use std::time::Duration;

use fake_tv::adb::{ClosedBy, Script};
use intg_androidtv::device::task::ADB_COMMAND_LIMIT;
use intg_androidtv::store::Adb;
use serde_json::json;
use support::adb::{A, PORT, TV, adb_tv, key};
use support::adb_commands::{
    AUDIO_TV, Commanded, after, held, message, remote_id, send_cmd, sequence,
};
use support::devices::{AdbAnswer, pass, tv};
use support::eventually;

const SECOND: Duration = Duration::from_secs(1);
const NOTHING: [&str; 0] = [];

/// The name that runs [`READ`], and the command.
const READ_NAME: &str = "ADB:settings get global device_name";
const READ: &str = "settings get global device_name";

/// The key of `HOME` at the TV.
const PRESS_HOME: &str = "key 3 SHORT";

/// Specs "A command from a button", "The command fails", "An ADB command of a profile needs ADB": the
/// text as it was written, once, and the result of the command.
#[tokio::test]
async fn a_command_is_run_as_written_and_answered_with_its_result() {
    let mut tv = Commanded::start(adb_tv(TV, A), true).await;
    let odd = " echo  'A:B' \"$HOME\"; true ";
    for command in [READ, AUDIO_TV, odd] {
        tv.adb.set_command(command, Script::output("Bedroom\n"));
    }
    assert_eq!(tv.code(send_cmd(READ_NAME)).await, 200);
    assert_eq!(tv.runs(READ), 1);
    let name = READ_NAME.replace("ADB", "adb");
    assert_eq!(tv.code(send_cmd(&name)).await, 200);
    assert_eq!(tv.runs(READ), 2, "a second tap runs it again");
    assert_eq!(tv.code(send_cmd(&format!("ADB:{odd}"))).await, 200);
    assert_eq!(tv.runs(odd), 1);
    // The command of the profile, by both entities.
    assert_eq!(tv.code(send_cmd("AUDIO_TV")).await, 200);
    let player = message("media_player", "AUDIO_TV", json!({}));
    assert_eq!(tv.code(player).await, 200);
    assert_eq!(tv.runs(AUDIO_TV), 2);

    let missing = Script::answer("", "sh: setings: not found\n", 127);
    tv.adb.set_command("setings", missing);
    let (code, text) = tv.answer(send_cmd("ADB:setings")).await;
    assert_eq!(code, 500);
    assert!(text.contains("127"), "{text}");
    assert_eq!(tv.runs("setings"), 1, "not again");

    // 256 KiB are taken, a byte more ends the command.
    tv.adb
        .set_command("much", Script::output(vec![b'x'; 262_144]));
    assert_eq!(tv.code(send_cmd("ADB:much")).await, 200);
    let more = Script::output(vec![b'x'; 262_145]);
    tv.adb.set_command("more", more);
    let (code, text) = tv.answer(send_cmd("ADB:more")).await;
    assert_eq!(code, 500);
    assert!(text.contains("256 KiB"), "{text}");
    assert_eq!(tv.net.record().lines(), NOTHING, "nothing but ADB");
    tv.stop().await;
}

/// Requirement "Shell commands are bounded": "bad request", and nothing is sent.
#[tokio::test]
async fn a_command_out_of_bounds_sends_nothing() {
    let mut tv = Commanded::start(adb_tv(TV, A), true).await;
    let longest = "x".repeat(1000);
    tv.adb.set_command(&longest, Script::output(""));
    let streams = || tv.adb.record().streams.len();
    eventually("the lists are read", || streams() >= 3).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    let before = tv.adb.record().streams.len();
    let repeated = json!({ "command": READ_NAME, "repeat": 4 });
    for refused in [
        send_cmd("ADB:"),
        send_cmd("ADB: \n"),
        send_cmd(&format!("ADB:{longest}x")),
        send_cmd("ADB:reboot\0"),
        held("ADB:"),
        sequence(&[READ_NAME, "ADB:reboot"]),
        sequence(&["HOME", READ_NAME, "AUDIO_TV"]),
        sequence(&["HOME", READ_NAME, "MAKE_COFFEE"]),
        sequence(&["HOME", "ADB:"]),
        message("remote", "send_cmd", repeated),
    ] {
        assert_eq!(tv.code(refused.clone()).await, 400, "{refused}");
    }
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(tv.adb.record().streams.len(), before);
    assert_eq!(tv.net.record().lines(), NOTHING);
    let longest_name = format!("ADB:{longest}");
    assert_eq!(tv.code(send_cmd(&longest_name)).await, 200);
    assert_eq!(tv.runs(&longest), 1);
    tv.stop().await;
}

/// Scenario "One with key presses": the key first, and what follows waits for the end of the command.
#[tokio::test]
async fn a_command_has_its_place_in_a_sequence() {
    let mut tv = Commanded::start(adb_tv(TV, A), true).await;
    tv.adb.set_command(READ, after(SECOND / 2));
    let (net, adb) = (tv.net.clone(), &tv.adb);
    let watch = async {
        adb.wait_for(|record| record.stream_of(READ).is_some())
            .await;
        let first = net.record().lines();
        net.wait_for(|record| record.lines().len() == 2).await;
        let ended = adb.record().stream_of(READ).and_then(|run| run.exit_code);
        (first, ended)
    };
    let data = Some(sequence(&["HOME", READ_NAME, "HOME"]));
    let sent = tv.remote.request("entity_command", data);
    let (response, (first, ended)) = tokio::join!(sent, watch);
    assert_eq!(response.expect("a response")["code"], 200);
    assert_eq!(first, [PRESS_HOME]);
    assert_eq!(ended, Some(0), "the second key after the command");
    assert_eq!(tv.runs(READ), 1);
    tv.stop().await;
}

/// Scenarios "Without ADB", "Not offered without ADB", "Offered with ADB": the entities follow what is
/// stored, and nothing else of a TV without ADB changes.
#[tokio::test]
async fn a_tv_without_adb_refuses_and_offers_no_command_over_adb() {
    key();
    let mut without = Commanded::start(tv(TV, A), true).await;
    for id in [TV.to_owned(), remote_id()] {
        let offered = without.simple_commands(&id).await;
        assert!(offered.contains(&"APPS".to_owned()), "{offered:?}");
        assert!(!offered.contains(&"AUDIO_TV".to_owned()), "{offered:?}");
    }
    let player = message("media_player", "AUDIO_TV", json!({}));
    for refused in [
        send_cmd("ADB:reboot"),
        send_cmd("AUDIO_TV"),
        held("ADB:reboot"),
        sequence(&["HOME", "ADB:reboot"]),
        player,
    ] {
        let (code, text) = without.answer(refused.clone()).await;
        assert_eq!(code, 400, "{refused}");
        assert!(text.contains("ADB"), "{text}");
    }
    assert_eq!(without.net.record().lines(), NOTHING);
    assert_eq!(without.code(send_cmd("APPS")).await, 200);
    assert_eq!(without.net.record().lines(), [PRESS_HOME]);
    assert_eq!(without.adb.record().connections, 0);

    for on in [true, false] {
        let adb = on.then(|| Adb::new(key().pem.clone(), PORT));
        let devices = without.store.devices();
        let changed = devices.update(TV, |tv| tv.set_adb(adb)).await;
        changed.expect("stored");
        for id in [TV.to_owned(), remote_id()] {
            let mut follows = false;
            for _ in 0..250 {
                let offered = without.simple_commands(&id).await;
                follows = offered.contains(&"AUDIO_TV".to_owned()) == on;
                if follows {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            assert!(follows, "{id} with ADB: {on}");
        }
    }
    without.stop().await;
}

/// Scenario "ADB not connected": "service unavailable" for a tap and for a held button, no other way,
/// and the command is not sent once ADB is there.
#[tokio::test]
async fn a_command_without_a_connection_is_not_sent_later_either() {
    let mut tv = Commanded::start(adb_tv(TV, A), false).await;
    tv.adb.set_command(READ, Script::output(""));
    for refused in [send_cmd(READ_NAME), held(READ_NAME), send_cmd("AUDIO_TV")] {
        assert_eq!(tv.code(refused.clone()).await, 503, "{refused}");
    }
    let stop = message("remote", "stop_send", json!({}));
    assert_eq!(tv.code(stop).await, 200);
    let device = AdbAnswer::Device(tv.adb.port());
    tv.net.scripted_adb().answer(device);
    tv.net.scripted_adb().connected(1).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!((tv.runs(READ), tv.runs(AUDIO_TV)), (0, 0));
    assert_eq!(tv.net.record().lines(), NOTHING);
    // Nothing was sent, so the next press is no repetition.
    assert_eq!(tv.code(held(READ_NAME)).await, 200);
    tv.wait_runs(READ, 1).await;
    tv.stop().await;
}

/// Scenario "The command does not end": "timeout" after 5 s, the command is closed and not run again,
/// and a key behind it waits no longer.
#[tokio::test]
async fn a_command_that_does_not_end_is_closed_after_five_seconds() {
    let mut tv = Commanded::start(adb_tv(TV, A), true).await;
    tv.adb.set_command("sleep 60", Script::Endless);
    let data = || Some(send_cmd("ADB:sleep 60"));
    let id = tv.remote.send_request("entity_command", data()).await;
    let id = id.expect("sent");
    tv.wait_runs("sleep 60", 1).await;
    let home = Some(send_cmd("HOME"));
    let behind = tv.remote.send_request("entity_command", home).await;
    let behind = behind.expect("sent");
    pass(ADB_COMMAND_LIMIT - SECOND).await;
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(tv.net.record().lines(), NOTHING, "it waits");
    assert_eq!(tv.streams("sleep 60")[0].closed_by, None);
    pass(SECOND).await;
    let response = tv.remote.expect_response(id).await.expect("a response");
    assert_eq!(response["code"], 408);
    let response = tv.remote.expect_response(behind).await.expect("a response");
    assert_eq!(response["code"], 200);
    eventually("closed", || {
        tv.streams("sleep 60")[0].closed_by == Some(ClosedBy::Client)
    })
    .await;
    assert_eq!(tv.net.record().lines(), [PRESS_HOME]);
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(tv.runs("sleep 60"), 1, "once");
    assert_eq!(tv.adb.record().connections, 1, "the connection stays");
    tv.stop().await;
}

/// A connection that ends while the command runs: "service unavailable", and the command is not run
/// again on the next connection.
#[tokio::test]
async fn a_command_whose_connection_ends_is_not_run_again() {
    let mut tv = Commanded::start(adb_tv(TV, A), true).await;
    tv.adb.set_command("reboot", Script::Endless);
    let device = &tv.adb;
    let end = async {
        device
            .wait_for(|record| record.stream_of("reboot").is_some())
            .await;
        device.close_connections();
    };
    let data = Some(send_cmd("ADB:reboot"));
    let sent = tv.remote.request("entity_command", data);
    let (response, ()) = tokio::join!(sent, end);
    assert_eq!(response.expect("a response")["code"], 503);
    tv.net.scripted_adb().connected(2).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(tv.runs("reboot"), 1);
    assert_eq!(tv.net.record().lines(), NOTHING);
    tv.stop().await;
}

/// Scenario "Held": once, however long the command takes, also for a Remote that sends its next
/// message only after the answer to the one before.
#[tokio::test]
async fn a_held_button_runs_its_command_once() {
    for (command, takes) in [("short", Duration::ZERO), ("long", 2 * SECOND)] {
        let mut tv = Commanded::start(adb_tv(TV, A), true).await;
        tv.adb.set_command(command, after(takes));
        let name = format!("ADB:{command}");
        for _ in 0..20 {
            assert_eq!(tv.code(held(&name)).await, 200);
            tokio::time::sleep(Duration::from_millis(150)).await;
        }
        let stop = message("remote", "stop_send", json!({}));
        assert_eq!(tv.code(stop).await, 200);
        // The release does not end the command.
        let ended = || tv.streams(command)[0].exit_code == Some(0);
        eventually("the command ends", ended).await;
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert_eq!(tv.runs(command), 1, "{command}");
        tv.stop().await;
    }
}

/// A physical button: the Remote sends a tap when it is pressed, and the hold 600 ms later. Both are
/// one press; the next press runs the command again.
#[tokio::test]
async fn the_tap_before_a_hold_does_not_run_the_command_twice() {
    for (command, takes) in [("short", Duration::ZERO), ("long", 2 * SECOND)] {
        let mut tv = Commanded::start(adb_tv(TV, A), true).await;
        tv.adb.set_command(command, after(takes));
        let name = format!("ADB:{command}");
        assert_eq!(tv.code(send_cmd(&name)).await, 200);
        tokio::time::sleep(Duration::from_millis(300)).await;
        for _ in 0..5 {
            assert_eq!(tv.code(held(&name)).await, 200);
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        let stop = message("remote", "stop_send", json!({}));
        assert_eq!(tv.code(stop).await, 200);
        assert_eq!(tv.runs(command), 1, "{command}");
        tokio::time::sleep(SECOND).await;
        assert_eq!(tv.code(held(&name)).await, 200);
        tv.wait_runs(command, 2).await;
        tv.stop().await;
    }
}

impl Commanded {
    /// The button `name` is held for `time`: a sign of it every 100 ms.
    async fn hold(&mut self, name: &str, time: Duration) {
        for _ in 0..time.as_millis() / 100 {
            assert_eq!(self.code(held(name)).await, 200);
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }

    /// The Remote reports the release of a button.
    async fn release(&mut self) {
        let stop = message("remote", "stop_send", json!({}));
        assert_eq!(self.code(stop).await, 200);
    }
}

/// Longer than the 300 ms after which the SDK takes a held button without a sign for released.
const GAP: Duration = Duration::from_millis(400);
/// How long a button is held until its command ended more than a second ago.
const LONG: Duration = Duration::from_millis(1500);

/// Scenario "Held, with a gap": signs of a held button that come late do not run its command again,
/// with and without a tap before.
#[tokio::test]
async fn a_gap_in_a_held_button_does_not_run_its_command_again() {
    for tap in [false, true] {
        let mut tv = Commanded::start(adb_tv(TV, A), true).await;
        tv.adb.set_command(READ, Script::output(""));
        if tap {
            assert_eq!(tv.code(send_cmd(READ_NAME)).await, 200);
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
        tv.hold(READ_NAME, LONG).await;
        for _ in 0..2 {
            tokio::time::sleep(GAP).await;
            tv.hold(READ_NAME, LONG).await;
        }
        assert_eq!(tv.runs(READ), 1, "with a tap: {tap}");
        // Released in a gap: the next press is another one.
        tokio::time::sleep(GAP).await;
        tv.release().await;
        tv.hold(READ_NAME, SECOND / 2).await;
        tv.wait_runs(READ, 2).await;
        tv.stop().await;
    }
}

/// Scenario "Held, with another command": a command of the TV ends the hold for the SDK, and the button
/// is still held after it, also after one that takes long.
#[tokio::test]
async fn another_command_during_a_held_button_does_not_run_its_command_again() {
    for other in ["HOME", "ADB:slow"] {
        let mut tv = Commanded::start(adb_tv(TV, A), true).await;
        tv.adb.set_command(READ, Script::output(""));
        tv.adb.set_command("slow", after(LONG));
        tv.hold(READ_NAME, LONG).await;
        assert_eq!(tv.code(send_cmd(other)).await, 200);
        tv.hold(READ_NAME, LONG).await;
        assert_eq!(tv.runs(READ), 1, "{other}");
        tv.stop().await;
    }
}

/// A real release: a new press runs the command again, however soon it comes.
#[tokio::test]
async fn a_new_press_after_a_release_runs_the_command_again() {
    let mut tv = Commanded::start(adb_tv(TV, A), true).await;
    tv.adb.set_command(READ, Script::output(""));
    for presses in 1..=2 {
        tv.hold(READ_NAME, LONG).await;
        tv.release().await;
        assert_eq!(tv.runs(READ), presses);
    }
    tv.stop().await;
}
