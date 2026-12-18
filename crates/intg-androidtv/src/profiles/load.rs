//! Reads the profile files of the configuration directory, once at start (design D3, D13 of the
//! change media-player). Everything else of the profiles is pure and lives in the parent module.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use std::fs;
use std::path::Path;

use tracing::{debug, error, info, warn};

use super::{MAX_FILE_SIZE, MAX_FILES, ParseError, Profile, Profiles, Skipped, parse};

/// The directory of the shipped profiles in the configuration directory.
pub const DIRECTORY: &str = "profiles";

impl Profiles {
    /// Reads the profiles in `profiles/` of `config_dir`: the `.json` files in the order of their
    /// names, at most [`MAX_FILES`]. A file that cannot be read as a profile is skipped and
    /// logged; a missing or empty directory leaves the built-in default only.
    #[must_use]
    pub fn load(config_dir: &Path) -> Profiles {
        let dir = config_dir.join(DIRECTORY);
        let entries = match fs::read_dir(&dir) {
            Ok(entries) => entries,
            Err(failed) => {
                info!(
                    directory = %dir.display(),
                    error = %failed,
                    "no profile directory: every TV uses the built-in default profile"
                );
                return Profiles::built_in();
            }
        };
        let mut names: Vec<String> = entries
            .filter_map(Result::ok)
            .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_file()))
            .filter_map(|entry| entry.file_name().into_string().ok())
            .filter(|name| name.ends_with(".json"))
            .collect();
        names.sort();
        let mut skipped: Vec<String> = Vec::new();
        if names.len() > MAX_FILES {
            let over = names.split_off(MAX_FILES);
            warn!(
                count = over.len(),
                files = ?over,
                "more than {MAX_FILES} profile files: the last ones are skipped"
            );
            skipped.extend(over);
        }
        let mut profiles = Vec::new();
        for name in names {
            match read(&dir.join(&name), &name) {
                Some(profile) => profiles.push(profile),
                None => skipped.push(name),
            }
        }
        let profiles = Profiles::new(profiles);
        info!(
            count = profiles.len(),
            skipped = ?skipped,
            default = profiles.default_profile().name(),
            "the device profiles are loaded"
        );
        profiles
    }
}

/// One profile file; `None` if it cannot be used, with the reason logged.
fn read(path: &Path, name: &str) -> Option<Profile> {
    let too_large = fs::metadata(path)
        .ok()
        .and_then(|metadata| usize::try_from(metadata.len()).ok())
        .filter(|size| *size > MAX_FILE_SIZE);
    let result = match too_large {
        Some(size) => Err(ParseError::TooLarge(size).to_string()),
        None => fs::read(path)
            .map_err(|failed| failed.to_string())
            .and_then(|bytes| parse(name, &bytes).map_err(|failed| failed.to_string())),
    };
    let parsed = match result {
        Ok(parsed) => parsed,
        Err(failed) => {
            error!(file = name, error = failed, "the profile file is skipped");
            return None;
        }
    };
    for skipped in &parsed.skipped {
        match skipped {
            // Profiles list features the API does not have, such as `search`: not worth a warning.
            Skipped::Feature(_) => debug!(file = name, "the profile skips {skipped}"),
            Skipped::Entry { .. } => error!(file = name, "the profile skips {skipped}"),
            _ => warn!(file = name, "the profile skips {skipped}"),
        }
    }
    debug!(
        file = name,
        manufacturer = parsed.profile.manufacturer(),
        model = parsed.profile.model(),
        "a device profile is loaded"
    );
    Some(parsed.profile)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profiles::BUILT_IN;
    use crate::store::testing::{TestDir, capture_log};

    const ACME: &str = r#"{"manufacturer": "Acme", "model": ""}"#;

    fn dir_with(files: &[(&str, &str)]) -> TestDir {
        let dir = TestDir::new();
        fs::create_dir(dir.path().join(DIRECTORY)).expect("the directory");
        for (name, content) in files {
            dir.write(&format!("{DIRECTORY}/{name}"), content);
        }
        dir
    }

    #[test]
    fn a_file_that_is_not_json_is_skipped_and_named() {
        let dir = dir_with(&[("acme.json", ACME), ("broken.json", "{ not json")]);
        let (profiles, log) = capture_log(|| Profiles::load(dir.path()));
        assert_eq!(profiles.len(), 1);
        assert_eq!(profiles.select("Acme", "X").name(), "acme.json");
        assert!(log.contains("broken.json"), "{log}");
        assert!(log.contains("ERROR"), "{log}");
        assert!(log.contains("count=1"), "{log}");
    }

    #[test]
    fn a_file_without_manufacturer_is_skipped() {
        let dir = dir_with(&[("nomaker.json", r#"{"model": "Box"}"#)]);
        let (profiles, log) = capture_log(|| Profiles::load(dir.path()));
        assert!(profiles.is_empty());
        assert!(log.contains("nomaker.json"), "{log}");
        assert!(log.contains("manufacturer"), "{log}");
    }

    #[test]
    fn a_missing_or_empty_directory_gives_the_built_in_default() {
        let missing = TestDir::new();
        let profiles = Profiles::load(missing.path());
        assert!(profiles.is_empty());
        assert_eq!(profiles.select("Acme", "").name(), BUILT_IN);
        let empty = dir_with(&[]);
        let profiles = Profiles::load(empty.path());
        assert!(profiles.is_empty());
        assert_eq!(profiles.select("Acme", "").name(), BUILT_IN);
    }

    #[test]
    fn only_json_files_and_at_most_64() {
        let names: Vec<String> = (0..=MAX_FILES).map(|n| format!("p{n:02}.json")).collect();
        let mut files: Vec<(&str, &str)> = names.iter().map(|name| (name.as_str(), ACME)).collect();
        files.push(("readme.txt", "not a profile"));
        let dir = dir_with(&files);
        let (profiles, log) = capture_log(|| Profiles::load(dir.path()));
        assert_eq!(profiles.len(), MAX_FILES);
        // The 65th file in name order is the one skipped.
        assert!(log.contains("p64.json"), "{log}");
        assert!(!log.contains("readme.txt"), "{log}");
    }

    #[test]
    fn a_file_over_64_kib_is_skipped() {
        let large = format!(
            r#"{{"manufacturer": "Big", "description": "{}"}}"#,
            "x".repeat(MAX_FILE_SIZE)
        );
        let dir = dir_with(&[("acme.json", ACME), ("big.json", &large)]);
        let (profiles, log) = capture_log(|| Profiles::load(dir.path()));
        assert_eq!(profiles.len(), 1);
        assert_eq!(profiles.select("Big", "").name(), BUILT_IN);
        assert!(log.contains("big.json"), "{log}");
    }

    #[test]
    fn a_default_file_replaces_the_built_in_default() {
        let dir = dir_with(&[
            ("acme.json", ACME),
            (
                "default.json",
                r#"{"manufacturer": "default", "simple_commands": ["HOME_LONG"]}"#,
            ),
        ]);
        let profiles = Profiles::load(dir.path());
        let default = profiles.select("Sony", "");
        assert_eq!(default.name(), "default.json");
        assert_eq!(default.simple_commands(), ["HOME_LONG"]);
    }

    #[test]
    fn a_skipped_simple_command_is_logged_with_its_file() {
        let dir = dir_with(&[(
            "acme.json",
            r#"{"manufacturer": "Acme", "simple_commands": ["APPS", "apps"]}"#,
        )]);
        let (profiles, log) = capture_log(|| Profiles::load(dir.path()));
        assert_eq!(profiles.select("Acme", "").simple_commands(), ["APPS"]);
        let line = log
            .lines()
            .find(|line| line.contains("\"apps\""))
            .unwrap_or_else(|| panic!("{log}"));
        assert!(line.starts_with("WARN"), "{line}");
        assert!(line.contains("acme.json"), "{line}");
    }

    #[test]
    fn a_settle_time_out_of_range_is_a_warning_with_its_file() {
        let dir = dir_with(&[(
            "acme.json",
            r#"{"manufacturer": "Acme", "simple_commands": ["APPS"], "settle_ms": 5000}"#,
        )]);
        let (profiles, log) = capture_log(|| Profiles::load(dir.path()));
        let profile = profiles.select("Acme", "");
        assert_eq!(profile.settle(), std::time::Duration::from_millis(100));
        assert_eq!(profile.simple_commands(), ["APPS"]);
        let line = log
            .lines()
            .find(|line| line.contains("settle time"))
            .unwrap_or_else(|| panic!("{log}"));
        assert!(line.starts_with("WARN"), "{line}");
        assert!(line.contains("acme.json"), "{line}");
        assert!(line.contains("5000"), "{line}");
    }

    #[test]
    fn the_shipped_directory_loads_six_profiles() {
        let config = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../config");
        let (profiles, log) = capture_log(|| Profiles::load(&config));
        assert_eq!(profiles.len(), 6, "{log}");
        assert_eq!(profiles.default_profile().name(), "default.json");
        assert!(!log.contains("ERROR"), "{log}");
        assert!(!log.contains("WARN"), "{log}");
    }
}
