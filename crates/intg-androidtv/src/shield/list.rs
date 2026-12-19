//! The source list of an NVIDIA SHIELD paired for its apps (design D3, D4 and D5 of the change
//! shield-apps): which of the SHIELD's apps are in it and under which names, the lookups of a
//! selected source, the fallback link of a launch while the SHIELD's app service is not
//! connected, the quiet time of the SHIELD's reports of installed, updated and removed apps, and
//! which apps have a kept banner (design D6).
//!
//! Pure: no I/O and no clock. The time of a report is passed in.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, Instant};

use shield_remote::{App, AppList, Event, MAX_APPS};

use crate::apps::Apps;

/// The longest name of an app in the source list, in characters; a longer one is cut.
pub const MAX_NAME_CHARS: usize = 100;

/// Reports are applied this long after the last one (design D4).
pub const QUIET_TIME: Duration = Duration::from_secs(2);

/// Reports are applied at the latest this long after the first one of a batch, also while more
/// come (design D4).
pub const MAX_WAIT: Duration = Duration::from_secs(10);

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

impl From<&AppList> for ShieldApps {
    /// The source list of the SHIELD's answer to a list request.
    fn from(list: &AppList) -> Self {
        Self::of_names(
            list.apps
                .iter()
                .filter(|app| is_listed(app))
                .map(|app| (app.package.clone(), app.name.clone())),
        )
    }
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
    fn build(names: BTreeMap<String, String>) -> Self {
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

    /// The list after a batch of reports (design D4): an installed or updated app that is
    /// enabled and has a TV launcher entry is in the list with its new name, any other one and a
    /// removed one is not. A new package beyond [`MAX_APPS`] is left out.
    #[must_use]
    pub fn apply(&self, batch: &Batch) -> Self {
        let mut names = self.names.clone();
        for (package, change) in &batch.changes {
            match change {
                Change::Installed(app) if is_listed(app) => {
                    if names.contains_key(package) || names.len() < MAX_APPS {
                        names.insert(package.clone(), clean_name(&app.name, package));
                    }
                }
                Change::Installed(_) | Change::Removed => {
                    names.remove(package);
                }
            }
        }
        Self::build(names)
    }
}

/// Whether the SHIELD lists the app as one a user starts: enabled, with a TV launcher entry.
fn is_listed(app: &App) -> bool {
    app.enabled && app.tv_app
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

/// A report of the SHIELD about one app.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Report {
    /// The app was installed or updated.
    Installed(App),
    /// The app with this package was removed.
    Removed(String),
}

impl Report {
    /// The report of an event of the SHIELD's connection; `None` for an event that is none.
    #[must_use]
    pub fn of(event: &Event) -> Option<Self> {
        match event {
            Event::AppAdded(app) | Event::AppUpdated(app) => Some(Self::Installed(app.clone())),
            Event::AppRemoved(package) => Some(Self::Removed(package.clone())),
            _ => None,
        }
    }

    /// The package the report is about.
    #[must_use]
    pub fn package(&self) -> &str {
        match self {
            Self::Installed(app) => &app.package,
            Self::Removed(package) => package,
        }
    }
}

/// The change of one app in a batch: the last report about it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Change {
    /// Installed or updated, also when it was reported removed before in the batch: an update.
    Installed(App),
    /// Removed.
    Removed,
}

/// Reports applied together.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Batch {
    changes: BTreeMap<String, Change>,
}

impl Batch {
    /// The change of each package.
    #[must_use]
    pub fn changes(&self) -> &BTreeMap<String, Change> {
        &self.changes
    }

    /// The number of packages that changed.
    #[must_use]
    pub fn len(&self) -> usize {
        self.changes.len()
    }

    /// Whether nothing changed.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.changes.is_empty()
    }
}

/// The reports that wait for the quiet time (design D4): a batch is due [`QUIET_TIME`] after
/// its last report and at the latest [`MAX_WAIT`] after its first. Per package only the last
/// report counts, so an app reported removed and then installed again within the batch is an
/// update and stays in the list.
#[derive(Debug, Clone, Default)]
pub struct Pending {
    batch: Batch,
    first: Option<Instant>,
    last: Option<Instant>,
}

impl Pending {
    /// Adds a report that came at `now`.
    pub fn report(&mut self, report: Report, now: Instant) {
        let (package, change) = match report {
            Report::Installed(app) => (app.package.clone(), Change::Installed(app)),
            Report::Removed(package) => (package, Change::Removed),
        };
        self.batch.changes.insert(package, change);
        self.first.get_or_insert(now);
        self.last = Some(now);
    }

    /// When the batch is due; `None` without a report.
    #[must_use]
    pub fn due(&self) -> Option<Instant> {
        let first = self.first?;
        let last = self.last?;
        Some((last + QUIET_TIME).min(first + MAX_WAIT))
    }

    /// The batch, once it is due at `now`; the next report starts a new one.
    pub fn take(&mut self, now: Instant) -> Option<Batch> {
        if self.due()? > now {
            return None;
        }
        self.first = None;
        self.last = None;
        Some(std::mem::take(&mut self.batch))
    }

    /// Whether no report waits.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.batch.is_empty()
    }
}

#[cfg(test)]
mod tests {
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
    fn only_enabled_apps_with_a_tv_launcher_entry_are_listed() {
        let mut disabled = app("com.example.off", "Off");
        disabled.enabled = false;
        let mut phone = app("com.example.phone", "Phone");
        phone.tv_app = false;
        let apps = ShieldApps::from(&list(vec![disabled, phone, app("org.xbmc.kodi", "Kodi")]));
        assert_eq!(names(&apps), ["Kodi"]);
    }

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
    fn a_thousand_apps_are_listed_and_more_are_cut() {
        let many: Vec<App> = (0..1200)
            .map(|n| {
                app(
                    &format!("com.example.app{n:04}"),
                    &format!("App {}", n % 500),
                )
            })
            .collect();
        let apps = ShieldApps::of_names(
            many.iter()
                .map(|app| (app.package.clone(), app.name.clone())),
        );
        assert_eq!(apps.len(), MAX_APPS);
        let source_list = apps.source_list();
        let unique: std::collections::BTreeSet<String> =
            source_list.iter().map(|name| name.to_lowercase()).collect();
        assert_eq!(unique.len(), MAX_APPS, "every name once");
        assert!(apps.find("App 7").is_some());
        // A report does not grow the list beyond the bound, but renames a listed app.
        let mut pending = Pending::default();
        let start = Instant::now();
        pending.report(Report::Installed(app("com.example.new", "New")), start);
        pending.report(
            Report::Installed(app("com.example.app0000", "Renamed")),
            start,
        );
        let batch = pending.take(start + MAX_WAIT).expect("due");
        let after = apps.apply(&batch);
        assert_eq!(after.len(), MAX_APPS);
        assert_eq!(after.by_package("com.example.new"), None);
        assert_eq!(after.name_of("com.example.app0000"), Some("Renamed"));
    }

    /// Spec "By package", and the order of the lookups.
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

    fn at(start: Instant, millis: u64) -> Instant {
        start + Duration::from_millis(millis)
    }

    /// Spec "An app is installed".
    #[test]
    fn reports_are_applied_two_seconds_after_the_last() {
        let start = Instant::now();
        let mut pending = Pending::default();
        assert_eq!(pending.due(), None);
        assert!(pending.take(start).is_none());
        pending.report(Report::Installed(app("com.example.a", "A")), start);
        assert_eq!(pending.due(), Some(at(start, 2_000)));
        pending.report(
            Report::Installed(app("com.example.b", "B")),
            at(start, 1_500),
        );
        assert_eq!(pending.due(), Some(at(start, 3_500)));
        assert!(pending.take(at(start, 3_499)).is_none());
        let batch = pending.take(at(start, 3_500)).expect("due");
        assert_eq!(batch.len(), 2);
        assert!(pending.is_empty());
        assert_eq!(pending.due(), None);
        let apps = ShieldApps::default().apply(&batch);
        assert_eq!(names(&apps), ["A", "B"]);
    }

    #[test]
    fn reports_that_keep_coming_are_applied_ten_seconds_after_the_first() {
        let start = Instant::now();
        let mut pending = Pending::default();
        for n in 0..12u64 {
            pending.report(
                Report::Installed(app(&format!("com.example.{n}"), "N")),
                at(start, n * 1_000),
            );
        }
        assert_eq!(pending.due(), Some(at(start, 10_000)));
        let batch = pending.take(at(start, 11_000)).expect("due");
        assert_eq!(batch.len(), 12);
        // The next report starts a new batch.
        pending.report(
            Report::Removed("com.example.0".to_owned()),
            at(start, 11_500),
        );
        assert_eq!(pending.due(), Some(at(start, 13_500)));
    }

    /// Spec "An update reported as removed, then installed".
    #[test]
    fn removed_then_installed_within_the_batch_is_an_update_that_stays_in_place() {
        let start = Instant::now();
        let before = ShieldApps::from(&list(vec![
            app("com.netflix.ninja", "Netflix"),
            app("org.xbmc.kodi", "Kodi"),
        ]));
        let mut pending = Pending::default();
        pending.report(Report::Removed("com.netflix.ninja".to_owned()), start);
        pending.report(
            Report::Installed(app("com.netflix.ninja", "Netflix")),
            at(start, 1_000),
        );
        let batch = pending.take(at(start, 3_000)).expect("due");
        assert_eq!(
            batch.changes().get("com.netflix.ninja"),
            Some(&Change::Installed(app("com.netflix.ninja", "Netflix")))
        );
        let after = before.apply(&batch);
        assert_eq!(after, before, "nothing to report");
        // A new name replaces the old one.
        let mut pending = Pending::default();
        pending.report(Report::Removed("com.netflix.ninja".to_owned()), start);
        pending.report(
            Report::Installed(app("com.netflix.ninja", "Netflix 2")),
            start,
        );
        let after = before.apply(&pending.take(at(start, 2_000)).expect("due"));
        assert_eq!(names(&after), ["Kodi", "Netflix 2"]);
    }

    #[test]
    fn a_removal_stays_a_removal_and_an_installed_then_removed_app_is_removed() {
        let start = Instant::now();
        let before = ShieldApps::from(&list(vec![
            app("com.netflix.ninja", "Netflix"),
            app("org.xbmc.kodi", "Kodi"),
        ]));
        let mut pending = Pending::default();
        pending.report(Report::Removed("org.xbmc.kodi".to_owned()), start);
        pending.report(Report::Installed(app("com.example.new", "New")), start);
        pending.report(
            Report::Removed("com.example.new".to_owned()),
            at(start, 500),
        );
        let after = before.apply(&pending.take(at(start, 2_500)).expect("due"));
        assert_eq!(names(&after), ["Netflix"]);
        // An update that disables an app or takes its TV launcher entry removes it.
        let mut disabled = app("com.netflix.ninja", "Netflix");
        disabled.enabled = false;
        pending.report(Report::Installed(disabled), start);
        let after = after.apply(&pending.take(at(start, 2_000)).expect("due"));
        assert!(after.is_empty());
    }

    #[test]
    fn a_report_is_made_of_the_app_events_only() {
        let kodi = app("org.xbmc.kodi", "Kodi");
        assert_eq!(
            Report::of(&Event::AppAdded(kodi.clone())),
            Some(Report::Installed(kodi.clone()))
        );
        assert_eq!(
            Report::of(&Event::AppUpdated(kodi.clone())),
            Some(Report::Installed(kodi.clone()))
        );
        assert_eq!(
            Report::of(&Event::AppRemoved("org.xbmc.kodi".to_owned())),
            Some(Report::Removed("org.xbmc.kodi".to_owned()))
        );
        assert_eq!(
            Report::of(&Event::RoundTrip(Duration::from_millis(5))),
            None
        );
        assert_eq!(Report::Installed(kodi).package(), "org.xbmc.kodi");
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
