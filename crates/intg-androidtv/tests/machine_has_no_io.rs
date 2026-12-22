//! The pure parts of the driver do no I/O and read no clock (ADR 0003, design D1 and D2 of the
//! change device-connection, design D1 of the changes media-player, app-metadata, shield-apps and
//! adb-features): a line of one of their files that uses Tokio or the SDK, or asks for the current
//! time, fails this test.
//! The exceptions are imports of pure types of the SDK, each listed with its file as the exact
//! line: the retry policy the machine applies (design D2 of the change sdk-update), and the names
//! of the media player's features, commands and updates that the tables of the entities need
//! (design D1 of the change media-player), and the audio format a voice session is checked
//! against (design D1 of the change voice-assistant).
//!
//! The check covers the code of each file up to its `#[cfg(test)]` line: the tests at the end of a
//! file may read the clock to get a starting time. Keep the tests after that line, and never
//! disguise a clock call to get past the check.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use std::fs;
use std::path::Path;

/// The pure files, each with the lines that may name a forbidden word: imports of pure types of
/// the SDK. The time is passed in; I/O belongs to the device task.
const FILES: &[(&str, &[&str])] = &[
    ("src/adb/front.rs", &[]),
    ("src/adb/media.rs", &[]),
    ("src/adb/sources.rs", &[]),
    (
        "src/device/machine.rs",
        &["use ucr_integration::supervisor::RetryPolicy;"],
    ),
    ("src/device/retry.rs", &[]),
    ("src/device/sequencer.rs", &[]),
    ("src/entities/cast.rs", &[]),
    ("src/entities/plan.rs", &[]),
    ("src/entities/present.rs", &[]),
    ("src/entities/remote/plan.rs", &[]),
    ("src/entities/resolve.rs", &[]),
    (
        "src/entities/state.rs",
        &["use ucr_integration::entity::{MediaPlayerState, MediaPlayerUpdate};"],
    ),
    (
        "src/entities/voice/plan.rs",
        &["use ucr_integration::voice::{AudioConfig, SampleFormat};"],
    ),
    ("src/installed/list.rs", &[]),
    ("src/metadata/page.rs", &[]),
    ("src/metadata/policy.rs", &[]),
    ("src/shield/reports.rs", &[]),
    (
        "src/profiles.rs",
        &["use ucr_integration::entity::MediaPlayerFeature;"],
    ),
];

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

fn offences(path: &Path, allowed: &[&str]) -> Vec<String> {
    let text = fs::read_to_string(path).expect("the pure file exists");
    let mut found = Vec::new();
    for (number, line) in text.lines().enumerate() {
        // The tests of a file start here; they may read the clock.
        if line.trim_start().starts_with("#[cfg(test)]") {
            break;
        }
        // Documentation may name what a pure part does not do.
        if line.trim_start().starts_with("//") || allowed.contains(&line.trim()) {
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
fn the_pure_parts_use_no_tokio_no_sdk_and_no_clock() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let found: Vec<String> = FILES
        .iter()
        .flat_map(|(file, allowed)| offences(&root.join(file), allowed))
        .collect();
    assert!(
        found.is_empty(),
        "I/O, the SDK or a clock in a pure part:\n{}",
        found.join("\n")
    );
}
