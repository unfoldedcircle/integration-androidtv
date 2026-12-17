//! Which app may be looked up, and when again (design D3 and D7 of the change app-metadata). Pure:
//! the time is passed in.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use std::collections::HashMap;
use std::time::{Duration, SystemTime};

use crate::entities::cast::Moment;

/// The longest package name that is looked up.
pub const MAX_PACKAGE_LEN: usize = 255;

/// How long an app the store does not know is not asked for again. Kept across restarts.
pub const NOT_IN_STORE_PAUSE: Duration = Duration::from_secs(7 * 24 * 60 * 60);

/// How long an app is not asked for again after any other failure. In memory only.
pub const FAILED_PAUSE: Duration = Duration::from_secs(15 * 60);

/// Whether `package` is an Android package name (`app-metadata` "Only package names are looked
/// up"): at most 255 characters, two or more parts separated by dots, each part a letter
/// followed by letters, digits and underscores. Only such a name is ever put into a URL.
#[must_use]
pub fn valid(package: &str) -> bool {
    if package.is_empty() || package.len() > MAX_PACKAGE_LEN {
        return false;
    }
    let mut parts = 0;
    for part in package.split('.') {
        let mut chars = part.chars();
        let starts_with_letter = chars.next().is_some_and(|c| c.is_ascii_alphabetic());
        if !starts_with_letter || !chars.all(|c| c.is_ascii_alphanumeric() || c == '_') {
            return false;
        }
        parts += 1;
    }
    parts >= 2
}

/// What a lookup found for an app.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    /// The name of the app in the store.
    pub name: String,
    /// The address of its icon on Google's image server, as the page gives it; `None` if the
    /// page had none the driver accepts, or the icon could not be loaded.
    pub icon: Option<String>,
}

/// Why an app is not asked for until a time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pause {
    /// The store does not know the app: until this wall-clock time, kept across restarts.
    NotInStore(SystemTime),
    /// The lookup failed: until this time of the monotonic clock, for this run only.
    Failed(std::time::Instant),
}

impl Pause {
    /// The pause after the store answered that it does not know the app at `now`.
    #[must_use]
    pub fn not_in_store(now: Moment) -> Self {
        Self::NotInStore(now.wall + NOT_IN_STORE_PAUSE)
    }

    /// The pause after any other failure at `now`.
    #[must_use]
    pub fn failed(now: Moment) -> Self {
        Self::Failed(now.instant + FAILED_PAUSE)
    }

    /// Whether the pause is over at `now`.
    #[must_use]
    pub fn is_over(&self, now: Moment) -> bool {
        match self {
            Self::NotInStore(until) => now.wall >= *until,
            Self::Failed(until) => now.instant >= *until,
        }
    }
}

/// What the driver knows of one app.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// The name and icon found; `None` while nothing was found.
    pub found: Option<Found>,
    /// Why the app is not asked for until a time; `None` once a lookup succeeded.
    pub pause: Option<Pause>,
}

impl Entry {
    /// A lookup that succeeded.
    #[must_use]
    pub fn found(found: Found) -> Self {
        Self {
            found: Some(found),
            pause: None,
        }
    }
}

/// Whether the app with the entry `entry` may be looked up at `now`: never looked up, or its
/// pause is over. An app found once is never asked for again (D-AM-3).
#[must_use]
pub fn wanted(entry: Option<&Entry>, now: Moment) -> bool {
    match entry {
        None => true,
        Some(Entry {
            pause: Some(pause), ..
        }) => pause.is_over(now),
        Some(Entry { pause: None, .. }) => false,
    }
}

/// What the driver knows of all apps: the snapshot the lookup service publishes, shared by all
/// TVs.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Known {
    entries: HashMap<String, Entry>,
}

impl Known {
    /// Nothing known.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The entry of `package`.
    #[must_use]
    pub fn get(&self, package: &str) -> Option<&Entry> {
        self.entries.get(package)
    }

    /// What was found for `package`, if anything.
    #[must_use]
    pub fn found(&self, package: &str) -> Option<&Found> {
        self.entries.get(package)?.found.as_ref()
    }

    /// Whether `package` may be looked up at `now`: a package name whose lookup is wanted.
    #[must_use]
    pub fn wanted(&self, package: &str, now: Moment) -> bool {
        valid(package) && wanted(self.get(package), now)
    }

    /// Sets the entry of `package`.
    pub fn set(&mut self, package: impl Into<String>, entry: Entry) {
        self.entries.insert(package.into(), entry);
    }

    /// Every entry.
    pub fn iter(&self) -> impl Iterator<Item = (&str, &Entry)> {
        self.entries
            .iter()
            .map(|(package, entry)| (package.as_str(), entry))
    }

    /// How many apps are known.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether no app is known.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use super::*;

    fn at(start: Moment, secs: u64) -> Moment {
        Moment {
            instant: start.instant + Duration::from_secs(secs),
            wall: start.wall + Duration::from_secs(secs),
        }
    }

    fn start() -> Moment {
        Moment {
            instant: Instant::now(),
            wall: SystemTime::UNIX_EPOCH + Duration::from_secs(1_800_000_000),
        }
    }

    #[test]
    fn package_names_are_valid() {
        for package in [
            "com.netflix.ninja",
            "a.b",
            "A1.b_2",
            "com.google.android.youtube.tv",
        ] {
            assert!(valid(package), "{package}");
        }
        let long = format!("a.{}", "b".repeat(254));
        assert_eq!(long.len(), 256);
        let longest = format!("a.{}", "b".repeat(253));
        assert!(valid(&longest));
        for package in [
            "netflix",
            "com..x",
            "1com.x",
            "com.example.app/.Main",
            "com.x?y",
            long.as_str(),
            "",
            ".com.x",
            "com.x.",
            "com._x",
            "com.x-y",
            "com.x y",
            "cöm.x",
        ] {
            assert!(!valid(package), "{package}");
        }
    }

    #[test]
    fn an_app_not_in_the_store_waits_seven_days() {
        let start = start();
        let entry = Entry {
            found: None,
            pause: Some(Pause::not_in_store(start)),
        };
        assert!(!wanted(Some(&entry), start));
        assert!(!wanted(Some(&entry), at(start, 7 * 24 * 3600 - 1)));
        assert!(wanted(Some(&entry), at(start, 7 * 24 * 3600)));
    }

    #[test]
    fn a_failed_lookup_waits_fifteen_minutes() {
        let start = start();
        let entry = Entry {
            found: None,
            pause: Some(Pause::failed(start)),
        };
        assert!(!wanted(Some(&entry), at(start, 20)));
        assert!(!wanted(Some(&entry), at(start, 15 * 60 - 1)));
        assert!(wanted(Some(&entry), at(start, 15 * 60)));
        assert!(wanted(Some(&entry), at(start, 20 * 60)));
    }

    #[test]
    fn a_found_app_is_never_asked_again_and_an_unknown_one_at_once() {
        let start = start();
        assert!(wanted(None, start));
        let found = Entry::found(Found {
            name: "Netflix".to_owned(),
            icon: None,
        });
        assert!(!wanted(Some(&found), at(start, 365 * 24 * 3600)));
        // A name found, but its icon failed: asked again after the pause.
        let without_icon = Entry {
            pause: Some(Pause::failed(start)),
            ..found
        };
        assert!(!wanted(Some(&without_icon), at(start, 60)));
        assert!(wanted(Some(&without_icon), at(start, 15 * 60)));
    }

    #[test]
    fn only_package_names_are_wanted() {
        let known = Known::new();
        assert!(known.wanted("com.example.app", start()));
        assert!(!known.wanted("com.example.app/.Main", start()));
    }
}
