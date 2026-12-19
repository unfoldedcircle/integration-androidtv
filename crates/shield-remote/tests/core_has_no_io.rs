//! The protocol core does no I/O and reads no clock (ADR 0005, ADR 0010, design D1 of the change
//! shield-protocol): a file under `src/core/` that uses Tokio or asks for the current time fails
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
const FORBIDDEN: [&str; 5] = [
    "tokio",
    "Instant::now",
    "SystemTime::now",
    "std::net",
    "std::fs",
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
fn the_core_uses_no_tokio_and_no_clock() {
    let core = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/core");
    let found = offences(&core);
    assert!(
        found.is_empty(),
        "I/O or a clock in the core:\n{}",
        found.join("\n")
    );
}
