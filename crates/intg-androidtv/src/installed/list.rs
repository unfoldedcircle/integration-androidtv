//! The source list of an NVIDIA SHIELD paired for its apps (design D3 and D5 of the change
//! shield-apps): its order and names, the lookups of a selected source, the fallback link of a
//! launch while the SHIELD's app service is not connected, and which apps have a kept banner
//! (design D6).
//!
//! Pure: no I/O and no clock.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use std::collections::{BTreeMap, BTreeSet};

use shield_remote::MAX_APPS;

use crate::apps::Apps;

/// The longest name of an app in the source list, in characters; a longer one is cut.
pub const MAX_NAME_CHARS: usize = 100;

/// One app of a SHIELD's source list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShieldApp {
    /// The Android package, which the SHIELD starts.
    pub package: String,
    /// The name in the source list: unique, regardless of case.
    pub name: String,
}

/// The source list of a SHIELD (design D3): its enabled apps with a TV launcher entry, by the
/// SHIELD's names, sorted by name regardless of case, each name once.
///
/// Empty until the SHIELD's list was read once: the entity then shows the built-in apps
/// (`shield-apps` "A SHIELD's source list holds its installed TV apps").
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ShieldApps {
    /// The apps in the order of the source list.
    apps: Vec<ShieldApp>,
    /// The SHIELD's names, cleaned, by package: what reports change and what is kept.
    names: BTreeMap<String, String>,
    /// The packages of the list whose banner the SDK keeps (design D6).
    banners: BTreeSet<String>,
}

impl ShieldApps {
    /// The source list of these packages and names, already chosen: a kept list (design D4).
    /// Names are cleaned again; a package that comes twice keeps its first name; at most
    /// [`MAX_APPS`] packages.
    #[must_use]
    pub fn of_names(apps: impl IntoIterator<Item = (String, String)>) -> Self {
        let mut names = BTreeMap::new();
        for (package, name) in apps {
            if package.is_empty() || names.contains_key(&package) {
                continue;
            }
            if names.len() == MAX_APPS {
                break;
            }
            let name = clean_name(&name, &package);
            names.insert(package, name);
        }
        Self::build(names)
    }

    /// The list of the cleaned names: sorted, with the names made unique.
    pub(crate) fn build(names: BTreeMap<String, String>) -> Self {
        let mut sorted: Vec<(String, &String, &String)> = names
            .iter()
            .map(|(package, name)| (name.to_lowercase(), name, package))
            .collect();
        sorted.sort();
        let mut apps = Vec::with_capacity(sorted.len());
        let mut group: Option<&str> = None;
        for (lower, name, package) in &sorted {
            // The first package of a name keeps it; each other one gets its package.
            let name = if group == Some(lower.as_str()) {
                format!("{name} ({package})")
            } else {
                group = Some(lower.as_str());
                (*name).clone()
            };
            apps.push(ShieldApp {
                package: (*package).clone(),
                name,
            });
        }
        Self {
            apps,
            names,
            banners: BTreeSet::new(),
        }
    }

    /// The same list with these packages marked as having a kept banner; a package that is not
    /// in the list is left out.
    #[must_use]
    pub fn with_banners(mut self, banners: &BTreeSet<String>) -> Self {
        self.banners = banners
            .iter()
            .filter(|package| self.names.contains_key(*package))
            .cloned()
            .collect();
        self
    }

    /// Whether the app of `package` has a kept banner.
    #[must_use]
    pub fn has_banner(&self, package: &str) -> bool {
        self.banners.contains(package)
    }

    /// Whether both lists hold the same apps under the same names, whatever their banners: what
    /// the keeper writes.
    #[must_use]
    pub fn same_apps(&self, other: &Self) -> bool {
        self.names == other.names
    }

    /// The apps in the order of the source list.
    #[must_use]
    pub fn apps(&self) -> &[ShieldApp] {
        &self.apps
    }

    /// The names of the source list, in its order.
    #[must_use]
    pub fn source_list(&self) -> Vec<String> {
        self.apps.iter().map(|app| app.name.clone()).collect()
    }

    /// Whether the list holds no app: the SHIELD's list was not read yet.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.apps.is_empty()
    }

    /// The number of apps.
    #[must_use]
    pub fn len(&self) -> usize {
        self.apps.len()
    }

    /// The SHIELD's names by package, cleaned and without the suffix of a name that comes
    /// twice: what is kept.
    #[must_use]
    pub fn names(&self) -> &BTreeMap<String, String> {
        &self.names
    }

    /// The app with this name in the source list, regardless of case.
    #[must_use]
    pub fn by_name(&self, name: &str) -> Option<&ShieldApp> {
        let wanted = name.to_lowercase();
        self.apps
            .iter()
            .find(|app| app.name.to_lowercase() == wanted)
    }

    /// The app with this package.
    #[must_use]
    pub fn by_package(&self, package: &str) -> Option<&ShieldApp> {
        self.apps.iter().find(|app| app.package == package)
    }

    /// The app a selected source names (`shield-apps` "A selected source is looked up in a
    /// SHIELD's list first"): a name of the source list regardless of case, else a package of
    /// the list.
    #[must_use]
    pub fn find(&self, source: &str) -> Option<&ShieldApp> {
        self.by_name(source).or_else(|| self.by_package(source))
    }

    /// The name of the package in the source list (`shield-apps` "The foreground app of a
    /// SHIELD is named by its list").
    #[must_use]
    pub fn name_of(&self, package: &str) -> Option<&str> {
        self.by_package(package).map(|app| app.name.as_str())
    }
}

/// The SHIELD's name trimmed, without control characters, cut at [`MAX_NAME_CHARS`]; the
/// package for an empty one.
#[must_use]
pub fn clean_name(name: &str, package: &str) -> String {
    let cleaned: String = name.chars().filter(|c| !c.is_control()).collect();
    let cut: String = cleaned.trim().chars().take(MAX_NAME_CHARS).collect();
    let cut = cut.trim_end();
    if cut.is_empty() {
        package.to_owned()
    } else {
        cut.to_owned()
    }
}

/// What a launch of a SHIELD app opens while the SHIELD's app service is not connected (design
/// D5): the link of the built-in app of the package's name in the tables, when it is no store
/// link; else the package itself, which the remote connection opens as its Play Store link,
/// while the option `store_fallback` is on; else nothing.
#[must_use]
pub fn fallback(package: &str, apps: &Apps, store_fallback: bool) -> Option<String> {
    let link = apps
        .table_name(package)
        .and_then(|name| apps.source_link(&name).map(str::to_owned))
        .filter(|link| !is_store_link(link));
    link.or_else(|| store_fallback.then(|| package.to_owned()))
}

/// Whether a link leads to an app store: `market://…` or `https://play.google.com/…`.
#[must_use]
pub fn is_store_link(link: &str) -> bool {
    let link = link.to_ascii_lowercase();
    link.starts_with("market://") || link.starts_with("https://play.google.com/")
}

#[cfg(test)]
mod tests {
    use shield_remote::{App, AppList};

    use super::*;

    fn app(package: &str, name: &str) -> App {
        App {
            package: package.to_owned(),
            name: name.to_owned(),
            enabled: true,
            tv_app: true,
            ..App::default()
        }
    }

    fn list(apps: Vec<App>) -> AppList {
        AppList {
            received: apps.len(),
            apps,
            announced: false,
        }
    }

    fn names(apps: &ShieldApps) -> Vec<&str> {
        apps.apps().iter().map(|app| app.name.as_str()).collect()
    }

    /// Spec "Installed apps".
    #[test]
    fn the_apps_are_sorted_by_name_regardless_of_case() {
        let apps = ShieldApps::from(&list(vec![
            app("com.netflix.ninja", "Netflix"),
            app("org.xbmc.kodi", "Kodi"),
            app("com.google.android.youtube.tv", "YouTube"),
            app("com.example.alpha", "alpha"),
        ]));
        assert_eq!(names(&apps), ["alpha", "Kodi", "Netflix", "YouTube"]);
        assert_eq!(apps.source_list(), ["alpha", "Kodi", "Netflix", "YouTube"]);
        assert_eq!(apps.len(), 4);
    }

    /// Spec "An app without a TV launcher entry".
    #[test]
    fn names_are_trimmed_cleaned_and_cut_and_an_empty_one_is_the_package() {
        let long = "é".repeat(150);
        let apps = ShieldApps::from(&list(vec![
            app("a.trimmed", "  Trimmed \t"),
            app("b.control", "Con\u{7}trol\nled"),
            app("c.long", &long),
            app("d.empty", "  "),
            app("e.only.control", "\u{1}\u{2}"),
        ]));
        let by = |package: &str| apps.name_of(package).expect("listed").to_owned();
        assert_eq!(by("a.trimmed"), "Trimmed");
        assert_eq!(by("b.control"), "Controlled");
        assert_eq!(by("c.long").chars().count(), MAX_NAME_CHARS);
        assert_eq!(by("c.long"), "é".repeat(100));
        assert_eq!(by("d.empty"), "d.empty");
        assert_eq!(by("e.only.control"), "e.only.control");
        // A cut that ends on a space is trimmed again.
        let cut = format!("{} tail", "x".repeat(99));
        assert_eq!(clean_name(&cut, "p"), "x".repeat(99));
    }

    /// Spec "Two apps with one name".
    #[test]
    fn a_name_that_comes_twice_names_the_other_packages_with_the_package() {
        let apps = ShieldApps::from(&list(vec![
            app("org.xbmc.kodi.beta", "Kodi"),
            app("org.xbmc.kodi", "Kodi"),
            app("org.xbmc.kodi.nightly", "kodi"),
            app("com.example.z", "Zed"),
        ]));
        assert_eq!(
            names(&apps),
            [
                "Kodi",
                "Kodi (org.xbmc.kodi.beta)",
                "kodi (org.xbmc.kodi.nightly)",
                "Zed"
            ]
        );
        assert_eq!(apps.name_of("org.xbmc.kodi"), Some("Kodi"));
        // The same list in another order gives the same names.
        let again = ShieldApps::from(&list(vec![
            app("com.example.z", "Zed"),
            app("org.xbmc.kodi.nightly", "kodi"),
            app("org.xbmc.kodi", "Kodi"),
            app("org.xbmc.kodi.beta", "Kodi"),
        ]));
        assert_eq!(again, apps);
    }

    #[test]
    fn a_package_that_comes_twice_keeps_its_first_name() {
        let apps = ShieldApps::of_names([
            ("org.xbmc.kodi".to_owned(), "Kodi".to_owned()),
            ("org.xbmc.kodi".to_owned(), "Other".to_owned()),
            (String::new(), "No package".to_owned()),
        ]);
        assert_eq!(names(&apps), ["Kodi"]);
    }

    #[test]
    fn a_source_is_found_by_name_regardless_of_case_then_by_package() {
        let apps = ShieldApps::from(&list(vec![
            app("org.xbmc.kodi", "Kodi"),
            app("com.netflix.ninja", "Netflix"),
            // A name that is another app's package.
            app("com.example.tricky", "org.xbmc.kodi"),
        ]));
        assert_eq!(
            apps.find("kodi").map(|app| app.package.as_str()),
            Some("org.xbmc.kodi")
        );
        assert_eq!(
            apps.find("NETFLIX").map(|app| app.package.as_str()),
            Some("com.netflix.ninja")
        );
        assert_eq!(
            apps.find("com.netflix.ninja").map(|app| app.name.as_str()),
            Some("Netflix")
        );
        // The name comes first.
        assert_eq!(
            apps.find("org.xbmc.kodi").map(|app| app.package.as_str()),
            Some("com.example.tricky")
        );
        assert_eq!(apps.find("HDMI 1"), None);
        assert_eq!(apps.by_name("com.netflix.ninja"), None);
        assert_eq!(apps.by_package("Netflix"), None);
        assert_eq!(apps.name_of("com.example.unknown"), None);
    }

    /// Design D5 with the shipped `apps.json`.
    #[test]
    fn the_fallback_is_the_built_in_link_then_the_play_store_while_the_option_is_on() {
        let apps = Apps::built_in();
        let cases = [
            ("com.netflix.ninja", true, Some("netflix://")),
            ("com.netflix.ninja", false, Some("netflix://")),
            (
                "com.google.android.youtube.tv",
                true,
                Some("https://www.youtube.com"),
            ),
            (
                "com.google.android.youtube.tv",
                false,
                Some("https://www.youtube.com"),
            ),
            // Kodi's built-in entry is a store link.
            ("org.xbmc.kodi", true, Some("org.xbmc.kodi")),
            ("org.xbmc.kodi", false, None),
            ("com.example.unknown", true, Some("com.example.unknown")),
            ("com.example.unknown", false, None),
        ];
        for (package, store_fallback, expected) in cases {
            assert_eq!(
                fallback(package, &apps, store_fallback).as_deref(),
                expected,
                "{package}, option {store_fallback}"
            );
        }
    }

    #[test]
    fn store_links_are_market_and_play_google_com() {
        assert!(is_store_link("market://launch?id=org.xbmc.kodi"));
        assert!(is_store_link("MARKET://details?id=x"));
        assert!(is_store_link("https://play.google.com/store/"));
        assert!(!is_store_link("netflix://"));
        assert!(!is_store_link("https://www.youtube.com"));
        assert!(!is_store_link("https://play.hbomax.com"));
    }

    #[test]
    fn the_kept_names_rebuild_the_same_list() {
        let apps = ShieldApps::from(&list(vec![
            app("org.xbmc.kodi.beta", "Kodi"),
            app("org.xbmc.kodi", "Kodi"),
            app("com.netflix.ninja", " Netflix "),
        ]));
        let kept = ShieldApps::of_names(
            apps.names()
                .iter()
                .map(|(package, name)| (package.clone(), name.clone())),
        );
        assert_eq!(kept, apps);
        assert_eq!(
            apps.names().get("com.netflix.ninja").map(String::as_str),
            Some("Netflix")
        );
    }
}
