//! The log of the user's own shell commands (design D10, D14 of the change adb-features, task 7.3).
//! Alone in its test program: the log of one thread is captured, and no other test may meet the same
//! log lines first without it.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

mod support;

use std::time::Duration;

use fake_tv::adb::Script;
use intg_androidtv::adb::shell::IN_A_ROW;
use intg_androidtv::device::task::ADB_COMMAND_LIMIT;
use serde_json::json;
use support::adb::{A, TV, adb_tv, key, secrets};
use support::adb_commands::{Commanded, held, message, send_cmd, sequence};
use support::devices::pass;
use support::{CapturedLog, eventually};

/// The lines about a shell command of the user that hold `command`, of the driver's own.
fn lines(log: &CapturedLog, command: &str) -> Vec<String> {
    let text = log.text();
    let quoted = format!("command={command:?} ");
    let of = |line: &&str| line.contains("a shell command of the user") && line.contains(&quoted);
    text.lines().filter(of).map(str::to_owned).collect()
}

/// Requirement "Shell commands are in the log": one that works at debug without its output, and every
/// other one at info with its text and the reason.
#[tokio::test]
async fn the_log_holds_the_commands_and_only_what_a_failed_one_wrote() {
    let log = CapturedLog::start();
    let mut tv = Commanded::start(adb_tv(TV, A), true).await;

    let read = "settings get global device_name";
    let secret_name = "Verysecret bedroom";
    tv.adb.set_command(read, Script::output(secret_name));
    assert_eq!(tv.code(send_cmd(&format!("ADB:{read}"))).await, 200);
    let [ran] = &lines(&log, read)[..] else {
        panic!("{}", log.text());
    };
    assert!(ran.starts_with("DEBUG "), "{ran}");
    for part in ["time=", "exit_code=Some(0)"] {
        assert!(ran.contains(part), "{ran}");
    }

    // A typing error: the exit code and the TV's error text, at most 200 characters of it.
    let wrote = format!("sh: setings: not found {}", "x".repeat(300));
    let missing = Script::answer("Alsosecret", wrote.as_str(), 127);
    let typo = "setings list global";
    tv.adb.set_command(typo, missing);
    assert_eq!(tv.code(send_cmd(&format!("ADB:{typo}"))).await, 500);
    let [failed] = &lines(&log, typo)[..] else {
        panic!("{}", log.text());
    };
    assert!(failed.starts_with("INFO "), "{failed}");
    for part in ["exit code 127", "sh: setings: not found x", "time="] {
        assert!(failed.contains(part), "{failed}");
    }
    let shown: String = wrote.chars().take(200).collect();
    assert!(failed.contains(&format!("{shown}\"")), "{failed}");

    // No answer.
    tv.adb.set_command("sleep 60", Script::Endless);
    let data = Some(send_cmd("ADB:sleep 60"));
    let id = tv.remote.send_request("entity_command", data).await;
    let id = id.expect("sent");
    tv.wait_runs("sleep 60", 1).await;
    pass(ADB_COMMAND_LIMIT).await;
    let response = tv.remote.expect_response(id).await.expect("a response");
    assert_eq!(response["code"], 408);
    let [late] = &lines(&log, "sleep 60")[..] else {
        panic!("{}", log.text());
    };
    assert!(late.starts_with("INFO "), "{late}");
    assert!(late.contains("NoAnswer"), "{late}");

    // Refused: one too many, and one of a held button.
    let two = sequence(&["ADB:first", "ADB:second"]);
    assert_eq!(tv.code(two).await, 400);
    assert_eq!(tv.code(held("ADB: ")).await, 400);
    for refused in ["first", "second", " "] {
        let [line] = &lines(&log, refused)[..] else {
            panic!("{refused:?}: {}", log.text());
        };
        assert!(line.starts_with("INFO "), "{line}");
        assert!(line.contains("is not run"), "{line}");
    }

    // A button held on the activity screen: refused again and again, and told at info once.
    let stream = json!({ "command": "ADB:stream", "repeat": 4 });
    let from = log.text().len();
    for _ in 0..5 {
        let refused = message("remote", "send_cmd", stream.clone());
        assert_eq!(tv.code(refused).await, 400);
    }
    let text = log.text();
    let told = |level: &str, what: &str| {
        let is = |line: &&str| line.starts_with(level) && line.contains(what);
        text[from..].lines().filter(is).count()
    };
    assert_eq!(told("INFO ", "command=\"stream\" "), 1, "{text}");
    assert_eq!(told("INFO ", "status=400"), 1, "{text}");
    assert_eq!(told("DEBUG ", "commands=[\"stream\"] "), 4, "{text}");
    pass(IN_A_ROW).await;
    let refused = message("remote", "send_cmd", stream);
    assert_eq!(tv.code(refused).await, 400);
    assert_eq!(lines(&log, "stream").len(), 2, "a new one");

    // A held one whose connection is closed by the driver: told although it was answered before.
    tv.adb.set_command("held", Script::Endless);
    assert_eq!(tv.code(held("ADB:held")).await, 200);
    tv.wait_runs("held", 1).await;
    let changed = tv.store.devices().update(TV, |tv| tv.set_adb(None)).await;
    changed.expect("stored");
    eventually("the end", || !lines(&log, "held").is_empty()).await;
    let [closed] = &lines(&log, "held")[..] else {
        panic!("{}", log.text());
    };
    assert!(closed.starts_with("INFO "), "{closed}");

    tokio::time::sleep(Duration::from_millis(100)).await;
    let text = log.text();
    for hidden in ["Verysecret", "Alsosecret"] {
        assert!(!text.contains(hidden), "{hidden} in {text}");
    }
    for secret in secrets(key()) {
        assert!(!text.contains(secret), "a part of the key in the log");
    }
    tv.stop().await;

    // One that is not sent, because ADB is not connected: once.
    let mut tv = Commanded::start(adb_tv(TV, A), false).await;
    assert_eq!(tv.code(send_cmd("ADB:reboot")).await, 503);
    let [line] = &lines(&log, "reboot")[..] else {
        panic!("{}", log.text());
    };
    assert!(line.starts_with("INFO "), "{line}");
    assert!(line.contains("ADB of the TV is not connected"), "{line}");
    drop(log);
    tv.stop().await;
}
