//! The command lines that show an input and open an app (design D7 of the change adb-helper),
//! read by the shell of the build host: every identifier, package and activity that is allowed
//! reaches the program as one argument, as it is.
//!
//! This is `sh` of the build host with a function in the place of `am`. The shell of a TV is
//! mksh: that a TV shows the input and opens the app is for the device checks 8.5 and 8.6 of the
//! change.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

#![cfg(unix)]

use std::process::Command;

use adb_client::core::input_method::{InputKey, InputMethod, TvApp};
use adb_client::core::launch::{Category, app_command, input_command};

/// The arguments each of the command lines gives to `am` or `input`.
fn arguments(commands: &[String]) -> Vec<Vec<String>> {
    // Every argument is printed on a line of its own, and a line `.` ends a call.
    let mut script = String::from("am() { printf '%s\\n' \"$@\" .; }\ninput() { am \"$@\"; }\n");
    for command in commands {
        script += command;
        script.push('\n');
    }
    let output = Command::new("sh")
        .arg("-c")
        .arg(script)
        .output()
        .expect("the shell of the build host");
    assert!(output.status.success(), "{output:?}");
    assert!(output.stderr.is_empty(), "{output:?}");
    let text = String::from_utf8(output.stdout).expect("text");
    let mut calls = vec![Vec::new()];
    for line in text.lines() {
        if line == "." {
            calls.push(Vec::new());
        } else {
            calls.last_mut().expect("a call").push(line.to_owned());
        }
    }
    assert_eq!(calls.pop(), Some(Vec::new()), "every call ended");
    calls
}

/// Reads an address back: `%XX` as its byte.
fn decoded(address: &str) -> String {
    let mut bytes = Vec::new();
    let mut rest = address.as_bytes();
    while let [first, more @ ..] = rest {
        if *first == b'%' {
            let digits = std::str::from_utf8(&more[..2]).expect("digits");
            bytes.push(u8::from_str_radix(digits, 16).expect("hexadecimal"));
            rest = &more[2..];
        } else {
            bytes.push(*first);
            rest = more;
        }
    }
    String::from_utf8(bytes).expect("text")
}

#[test]
fn every_byte_an_identifier_may_hold_is_read_as_one_address() {
    let mut ids: Vec<String> = (b' '..=b'~')
        .map(|byte| format!("com.example.tv/.Input{}/HW1", char::from(byte)))
        .collect();
    // All of them in one.
    ids.push((b' '..=b'~').map(char::from).collect());
    let commands: Vec<String> = ids
        .iter()
        .map(|id| input_command(id, InputMethod::Passthrough).expect("allowed"))
        .collect();
    let calls = arguments(&commands);
    assert_eq!(calls.len(), ids.len());
    for (call, id) in calls.iter().zip(&ids) {
        let [start, a, action, d, address] = &call[..] else {
            panic!("{call:?}");
        };
        assert_eq!(
            [start, a, action, d],
            ["start", "-a", "android.intent.action.VIEW", "-d"]
        );
        let encoded = address
            .strip_prefix("content://android.media.tv/passthrough/")
            .expect("an address of an input");
        // One part of the address, with nothing that ends or begins another.
        assert!(!encoded.contains(['/', '?', '#', ' ']), "{encoded}");
        assert_eq!(&decoded(encoded), id);
    }
}

/// The TV app is named after the same address, whatever the identifier holds.
#[test]
fn a_tv_app_and_a_key_are_read_as_their_arguments() {
    let id: String = (b' '..=b'~').map(char::from).collect();
    let method = |app| input_command(&id, InputMethod::TvApp(app)).expect("allowed");
    let key = InputMethod::Key(InputKey::hdmi(3).expect("a key"));
    let calls = arguments(&[
        input_command(&id, InputMethod::Passthrough).expect("allowed"),
        method(TvApp::Philips),
        method(TvApp::Sony),
        input_command(&id, key).expect("allowed"),
    ]);
    let with_app = |component: &str| {
        let mut call = calls[0].clone();
        call.extend(["-n", component, "-f", "0x10000000"].map(str::to_owned));
        call
    };
    assert_eq!(calls[1], with_app("org.droidtv.playtv/.PlayTvActivity"));
    assert_eq!(calls[2], with_app("com.sony.dtv.tvx/.MainActivity"));
    assert_eq!(calls[3], ["keyevent", "KEYCODE_TV_INPUT_HDMI_3"]);
}

#[test]
fn every_character_of_a_name_is_read_as_it_is() {
    let package: String = (b'!'..=b'~')
        .map(char::from)
        .filter(|c| c.is_ascii_alphanumeric() || "._".contains(*c))
        .collect();
    let activity = format!("{package}$HOME$1$");
    let calls = arguments(&[
        app_command(&package, &activity, Category::LeanbackLauncher).expect("allowed"),
        app_command(&package, &activity, Category::Launcher).expect("allowed"),
    ]);
    let component = format!("{package}/{activity}");
    assert_eq!(
        calls,
        [
            vec![
                "start",
                "-n",
                &component,
                "-a",
                "android.intent.action.MAIN",
                "-c",
                "android.intent.category.LEANBACK_LAUNCHER"
            ],
            vec![
                "start",
                "-n",
                &component,
                "-a",
                "android.intent.action.MAIN",
                "-c",
                "android.intent.category.LAUNCHER"
            ],
        ]
    );
}
