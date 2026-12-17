//! The connection machine and its retry policy do no I/O and read no clock (ADR 0003, design D1
//! and D2 of the change device-connection): a line of `src/device/machine.rs` or
//! `src/device/retry.rs` that uses Tokio or the SDK, or asks for the current time, fails this
//! test. The one exception is the import of the SDK's retry policy, a pure type without I/O that
//! the machine applies (design D2 of the change sdk-update); only that exact line is allowed.
//!
//! The check covers the code of each file up to its `#[cfg(test)]` line: the tests at the end of a
//! file may read the clock to get a starting time. Keep the tests after that line, and never
//! disguise a clock call to get past the check.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use std::fs;
use std::path::Path;

/// The files of the machine. The time is passed in; I/O belongs to the device task.
const FILES: [&str; 2] = ["src/device/machine.rs", "src/device/retry.rs"];

/// The lines that may name a forbidden word: the SDK's pure retry policy.
const ALLOWED: [&str; 1] = ["use ucr_integration::supervisor::RetryPolicy;"];

/// What they must not use.
const FORBIDDEN: [&str; 7] = [
    "tokio",
    "ucr_integration",
    "Instant::now",
    "SystemTime::now",
    "std::net",
    "std::fs",
    "std::thread",
];

fn offences(path: &Path) -> Vec<String> {
    let text = fs::read_to_string(path).expect("the file of the machine exists");
    let mut found = Vec::new();
    for (number, line) in text.lines().enumerate() {
        // The tests of a file start here; they may read the clock.
        if line.trim_start().starts_with("#[cfg(test)]") {
            break;
        }
        // Documentation may name what the machine does not do.
        if line.trim_start().starts_with("//") || ALLOWED.contains(&line.trim()) {
            continue;
        }
        for word in FORBIDDEN {
            if line.contains(word) {
                found.push(format!("{}:{}: {word}", path.display(), number + 1));
            }
        }
    }
    found
}

#[test]
fn the_machine_uses_no_tokio_no_sdk_and_no_clock() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let found: Vec<String> = FILES
        .iter()
        .flat_map(|file| offences(&root.join(file)))
        .collect();
    assert!(
        found.is_empty(),
        "I/O, the SDK or a clock in the machine:\n{}",
        found.join("\n")
    );
}
