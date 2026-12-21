//! The protocol core does no I/O and reads no clock (ADR 0005, ADR 0011, design D1 of the change
//! adb-protocol): a file under `src/core/` that uses Tokio or asks for the current time fails
//! this test.
//!
//! The check covers the code of the core up to its `#[cfg(test)]` line: the tests at the end of a
//! file may read the clock to get a starting time. Keep the tests after that line, and never
//! disguise a clock call to get past the check.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use std::fs;
use std::path::Path;

/// What the core must not use. The time is passed in; I/O belongs to the Tokio layer.
///
/// The clock is read by `Instant::now`, by `elapsed(` of an `Instant` or a `SystemTime` (the
/// time since then, up to now), and by anything of `SystemTime` and `UNIX_EPOCH`. Threads (a
/// sleep), processes and the environment are no part of a function of its inputs either.
const FORBIDDEN: [&str; 11] = [
    "tokio",
    "Instant::now",
    "elapsed(",
    "SystemTime",
    "UNIX_EPOCH",
    "std::net",
    "std::fs",
    "std::io",
    "std::thread",
    "std::process",
    "std::env",
];

fn offences(dir: &Path) -> Vec<String> {
    let mut found = Vec::new();
    for entry in fs::read_dir(dir).expect("src/core exists") {
        let path = entry.expect("entry").path();
        if path.is_dir() {
            found.extend(offences(&path));
            continue;
        }
        let text = fs::read_to_string(&path).expect("readable");
        for (number, line) in text.lines().enumerate() {
            // The tests of a file start here; they may read the clock.
            if line.trim_start().starts_with("#[cfg(test)]") {
                break;
            }
            // Documentation may name what the core does not do.
            if line.trim_start().starts_with("//") {
                continue;
            }
            for word in FORBIDDEN {
                if line.contains(word) {
                    found.push(format!("{}:{}: {word}", path.display(), number + 1));
                }
            }
        }
    }
    found
}

#[test]
fn the_check_finds_every_way_to_read_the_clock() {
    let lines = [
        "let now = Instant::now();",
        "let waited = started.elapsed();",
        "let since = std::time::SystemTime::now();",
        "let age = SystemTime::UNIX_EPOCH.elapsed();",
        "let epoch = std::time::UNIX_EPOCH;",
        "tokio::time::sleep(limit).await;",
        "std::thread::sleep(limit);",
    ];
    for line in lines {
        assert!(
            FORBIDDEN.iter().any(|word| line.contains(word)),
            "not found: {line}"
        );
    }
    // What the core does with time: it compares and adds what it was given.
    for line in [
        "let time = now.saturating_duration_since(started);",
        "deadline: now + limits.time,",
        "if now >= deadline {",
    ] {
        assert!(
            !FORBIDDEN.iter().any(|word| line.contains(word)),
            "found: {line}"
        );
    }
}

#[test]
fn the_core_uses_no_tokio_and_no_clock() {
    let core = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/core");
    let found = offences(&core);
    assert!(
        found.is_empty(),
        "I/O or a clock in the core:\n{}",
        found.join("\n")
    );
}
