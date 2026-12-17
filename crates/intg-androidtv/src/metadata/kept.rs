//! The kept names: what lookups found, in `app_names.json` of the data directory (design D7 of
//! the change app-metadata). The format is pure; [`load`] and [`store`] read and write the file.
//!
//! The file is not part of the configuration and not in a backup: it may be deleted at any time,
//! and the driver then looks the apps up again. The icons are not in it but in the SDK's artwork
//! cache, which loads an icon it dropped again from the address kept here. The kept data of the
//! Python driver (`external_cache/`) is neither read nor changed.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use std::collections::BTreeMap;
use std::fmt;
use std::fs;
use std::io::{self, Read, Write};
use std::path::Path;
use std::time::SystemTime;

use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

use super::policy::{Entry, Found, Known, NOT_IN_STORE_PAUSE, Pause};

/// The name of the file in the data directory.
pub const FILE_NAME: &str = "app_names.json";

/// The largest file that is read.
pub const MAX_FILE: u64 = 1024 * 1024;

/// The most packages kept, found and unknown together; the oldest are dropped first.
pub const MAX_PACKAGES: usize = 1000;

/// The version of the format.
const VERSION: u32 = 1;

/// An app that was found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeptApp {
    /// Its name in the store.
    pub name: String,
    /// The address of its icon; `None` if the page had none.
    pub icon: Option<String>,
    /// When it was found.
    pub found: SystemTime,
}

/// What is kept: the apps found and the apps the store does not know, with the time of the
/// answer.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Kept {
    /// The apps found, by package.
    pub apps: BTreeMap<String, KeptApp>,
    /// The apps the store does not know, by package, with the time it said so.
    pub unknown: BTreeMap<String, SystemTime>,
}

/// Why a kept file is not used.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ignored {
    /// It cannot be read.
    Unreadable(String),
    /// It is larger than [`MAX_FILE`].
    TooLarge,
    /// It is not a kept file of this version.
    Damaged(String),
}

impl fmt::Display for Ignored {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unreadable(error) => write!(f, "it cannot be read: {error}"),
            Self::TooLarge => write!(f, "it is larger than {MAX_FILE} bytes"),
            Self::Damaged(error) => write!(f, "it is damaged: {error}"),
        }
    }
}

/// The file as it is stored.
#[derive(Debug, Serialize, Deserialize)]
struct File {
    version: u32,
    #[serde(default)]
    apps: BTreeMap<String, FileApp>,
    #[serde(default)]
    unknown: BTreeMap<String, String>,
}

#[derive(Debug, Serialize, Deserialize)]
struct FileApp {
    name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    icon: Option<String>,
    found: String,
}

fn rfc3339(time: SystemTime) -> String {
    OffsetDateTime::from(time)
        .format(&Rfc3339)
        .unwrap_or_default()
}

fn parse_time(text: &str) -> Result<SystemTime, String> {
    OffsetDateTime::parse(text, &Rfc3339)
        .map(SystemTime::from)
        .map_err(|error| format!("{text:?}: {error}"))
}

impl Kept {
    /// Reads the content of a kept file.
    ///
    /// # Errors
    ///
    /// [`Ignored::Damaged`] for anything but a valid file of version 1.
    pub fn parse(bytes: &[u8]) -> Result<Self, Ignored> {
        let damaged = |error: String| Ignored::Damaged(error);
        let file: File = serde_json::from_slice(bytes).map_err(|e| damaged(e.to_string()))?;
        if file.version != VERSION {
            return Err(damaged(format!("version {}", file.version)));
        }
        let mut kept = Self::default();
        for (package, app) in file.apps {
            let found = parse_time(&app.found).map_err(damaged)?;
            let app = KeptApp {
                name: app.name,
                icon: app.icon,
                found,
            };
            kept.apps.insert(package, app);
        }
        for (package, at) in file.unknown {
            kept.unknown
                .insert(package, parse_time(&at).map_err(damaged)?);
        }
        kept.bound();
        Ok(kept)
    }

    /// The content of the kept file, within [`MAX_PACKAGES`].
    #[must_use]
    pub fn render(&self) -> Vec<u8> {
        let mut bounded = self.clone();
        bounded.bound();
        let file = File {
            version: VERSION,
            apps: (bounded.apps.into_iter())
                .map(|(package, app)| {
                    let app = FileApp {
                        name: app.name,
                        icon: app.icon,
                        found: rfc3339(app.found),
                    };
                    (package, app)
                })
                .collect(),
            unknown: (bounded.unknown.into_iter())
                .map(|(package, at)| (package, rfc3339(at)))
                .collect(),
        };
        serde_json::to_vec_pretty(&file).unwrap_or_default()
    }

    /// Drops the oldest packages, found or unknown, beyond [`MAX_PACKAGES`].
    pub fn bound(&mut self) {
        let total = self.apps.len() + self.unknown.len();
        if total <= MAX_PACKAGES {
            return;
        }
        let mut times: Vec<(SystemTime, bool, String)> = (self.apps.iter())
            .map(|(package, app)| (app.found, true, package.clone()))
            .chain((self.unknown.iter()).map(|(package, at)| (*at, false, package.clone())))
            .collect();
        times.sort();
        for (_, app, package) in times.into_iter().take(total - MAX_PACKAGES) {
            if app {
                self.apps.remove(&package);
            } else {
                self.unknown.remove(&package);
            }
        }
    }

    /// Notes that `package` was found at `at`: it is no longer unknown.
    pub fn found(&mut self, package: &str, found: &Found, at: SystemTime) {
        self.unknown.remove(package);
        let app = KeptApp {
            name: found.name.clone(),
            icon: found.icon.clone(),
            found: at,
        };
        self.apps.insert(package.to_owned(), app);
    }

    /// Notes that the store did not know `package` at `at`.
    pub fn not_in_store(&mut self, package: &str, at: SystemTime) {
        self.apps.remove(package);
        self.unknown.insert(package.to_owned(), at);
    }

    /// What is known from the kept data: the apps found, and the pauses of the apps the store
    /// does not know.
    #[must_use]
    pub fn known(&self) -> Known {
        let mut known = Known::new();
        for (package, app) in &self.apps {
            let found = Found {
                name: app.name.clone(),
                icon: app.icon.clone(),
            };
            known.set(package.clone(), Entry::found(found));
        }
        for (package, at) in &self.unknown {
            let entry = Entry {
                found: None,
                pause: Some(Pause::NotInStore(*at + NOT_IN_STORE_PAUSE)),
            };
            known.set(package.clone(), entry);
        }
        known
    }
}

/// Reads the kept file of `dir`: empty if there is none, and empty with the reason if it cannot
/// be used. Blocking.
#[must_use]
pub fn load(dir: &Path) -> (Kept, Option<Ignored>) {
    let path = dir.join(FILE_NAME);
    let file = match fs::File::open(&path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return (Kept::default(), None),
        Err(error) => {
            return (
                Kept::default(),
                Some(Ignored::Unreadable(error.to_string())),
            );
        }
    };
    let mut bytes = Vec::new();
    if let Err(error) = file.take(MAX_FILE + 1).read_to_end(&mut bytes) {
        return (
            Kept::default(),
            Some(Ignored::Unreadable(error.to_string())),
        );
    }
    if bytes.len() as u64 > MAX_FILE {
        return (Kept::default(), Some(Ignored::TooLarge));
    }
    match Kept::parse(&bytes) {
        Ok(kept) => (kept, None),
        Err(ignored) => (Kept::default(), Some(ignored)),
    }
}

/// Writes the kept file of `dir` atomically: a temporary file, written and synced, then renamed
/// over the old one. Blocking.
///
/// # Errors
///
/// When the directory cannot be created or written.
pub fn store(dir: &Path, kept: &Kept) -> io::Result<()> {
    fs::create_dir_all(dir)?;
    let path = dir.join(FILE_NAME);
    let temporary = dir.join(format!("{FILE_NAME}.tmp"));
    let result = (|| {
        let mut file = fs::File::create(&temporary)?;
        file.write_all(&kept.render())?;
        file.sync_all()?;
        fs::rename(&temporary, &path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::time::Duration;

    use super::*;

    struct Dir(PathBuf);

    impl Dir {
        fn new() -> Self {
            static NEXT: AtomicU32 = AtomicU32::new(0);
            let name = format!(
                "intg-androidtv-kept-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            );
            let dir = std::env::temp_dir().join(name);
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).expect("a directory");
            Self(dir)
        }
    }

    impl Drop for Dir {
        fn drop(&mut self) {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = fs::set_permissions(&self.0, fs::Permissions::from_mode(0o755));
            }
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn time(secs: u64) -> SystemTime {
        SystemTime::UNIX_EPOCH + Duration::from_secs(1_800_000_000 + secs)
    }

    fn netflix() -> Found {
        Found {
            name: "Netflix".to_owned(),
            icon: Some("https://play-lh.googleusercontent.com/x".to_owned()),
        }
    }

    #[test]
    fn what_is_kept_comes_back() {
        let dir = Dir::new();
        let mut kept = Kept::default();
        kept.found("com.netflix.ninja", &netflix(), time(0));
        let plain = Found {
            name: "Plain".to_owned(),
            icon: None,
        };
        kept.found("com.example.plain", &plain, time(1));
        kept.not_in_store("com.example.unknown", time(2));
        store(&dir.0, &kept).expect("written");
        let (read, ignored) = load(&dir.0);
        assert_eq!(ignored, None);
        assert_eq!(read, kept);
        let text = fs::read_to_string(dir.0.join(FILE_NAME)).expect("the file");
        let json: serde_json::Value = serde_json::from_str(&text).expect("JSON");
        assert_eq!(json["version"], 1);
        assert_eq!(json["apps"]["com.netflix.ninja"]["name"], "Netflix");
        assert_eq!(
            json["apps"]["com.netflix.ninja"]["found"],
            "2027-01-15T08:00:00Z"
        );
        assert_eq!(
            json["unknown"]["com.example.unknown"],
            "2027-01-15T08:00:02Z"
        );
        assert!(!dir.0.join(format!("{FILE_NAME}.tmp")).exists());
        // What is known from it.
        let known = read.known();
        assert_eq!(known.found("com.netflix.ninja"), Some(&netflix()));
        let unknown = known.get("com.example.unknown").expect("an entry");
        assert_eq!(
            unknown.pause,
            Some(Pause::NotInStore(time(2) + NOT_IN_STORE_PAUSE))
        );
    }

    #[test]
    fn a_missing_file_is_empty() {
        let dir = Dir::new();
        assert_eq!(load(&dir.0), (Kept::default(), None));
    }

    #[test]
    fn a_file_that_cannot_be_used_is_empty_and_replaced_at_the_next_write() {
        let dir = Dir::new();
        let path = dir.0.join(FILE_NAME);
        for (content, expected) in [
            (b"{not json".to_vec(), "damaged"),
            (br#"{"version": 2, "apps": {}}"#.to_vec(), "version 2"),
            (
                br#"{"version": 1, "apps": {"a.b": {"name": "x", "found": "yesterday"}}}"#.to_vec(),
                "yesterday",
            ),
            (vec![b' '; 2 * 1024 * 1024], "larger"),
        ] {
            fs::write(&path, &content).expect("written");
            let (kept, ignored) = load(&dir.0);
            assert_eq!(kept, Kept::default());
            let reason = ignored.expect("ignored").to_string();
            assert!(
                reason.contains(expected) || expected == "damaged",
                "{reason}"
            );
            let mut kept = Kept::default();
            kept.found("com.netflix.ninja", &netflix(), time(0));
            store(&dir.0, &kept).expect("replaced");
            assert_eq!(load(&dir.0), (kept, None));
        }
    }

    #[test]
    fn the_newest_thousand_packages_are_kept() {
        let mut kept = Kept::default();
        for n in 0..1001_u64 {
            let found = Found {
                name: format!("App {n}"),
                icon: None,
            };
            if n % 2 == 0 {
                kept.found(&format!("com.example.a{n}"), &found, time(n));
            } else {
                kept.not_in_store(&format!("com.example.a{n}"), time(n));
            }
        }
        let read = Kept::parse(&kept.render()).expect("valid");
        assert_eq!(read.apps.len() + read.unknown.len(), 1000);
        assert!(!read.apps.contains_key("com.example.a0"), "the oldest");
        assert!(read.unknown.contains_key("com.example.a1"));
        assert!(read.apps.contains_key("com.example.a1000"));
    }

    #[test]
    fn a_found_app_is_no_longer_unknown_and_the_other_way_round() {
        let mut kept = Kept::default();
        kept.not_in_store("a.b", time(0));
        kept.found("a.b", &netflix(), time(1));
        assert!(kept.unknown.is_empty());
        kept.not_in_store("a.b", time(2));
        assert!(kept.apps.is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn a_directory_that_cannot_be_written_fails_without_a_panic() {
        use std::os::unix::fs::PermissionsExt;
        let dir = Dir::new();
        fs::set_permissions(&dir.0, fs::Permissions::from_mode(0o555)).expect("read-only");
        // Someone who may write anyway, such as root, cannot test this.
        if fs::write(dir.0.join("probe"), b"").is_ok() {
            return;
        }
        let mut kept = Kept::default();
        kept.found("com.netflix.ninja", &netflix(), time(0));
        assert!(store(&dir.0, &kept).is_err());
        assert!(!dir.0.join(FILE_NAME).exists());
    }

    #[test]
    fn the_data_of_the_python_driver_is_neither_read_nor_changed() {
        let dir = Dir::new();
        let python = dir.0.join("external_cache");
        fs::create_dir_all(&python).expect("a directory");
        let old = br#"{"com.netflix.ninja": {"name": "Old", "icon": "icons/x.png"}}"#;
        fs::write(python.join("app_metadata.json"), old).expect("written");
        assert_eq!(load(&dir.0), (Kept::default(), None));
        let mut kept = Kept::default();
        kept.found("com.netflix.ninja", &netflix(), time(0));
        store(&dir.0, &kept).expect("written");
        assert_eq!(
            fs::read(python.join("app_metadata.json")).expect("still there"),
            old
        );
    }
}
