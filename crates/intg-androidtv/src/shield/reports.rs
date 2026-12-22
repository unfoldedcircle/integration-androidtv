//! What an NVIDIA SHIELD tells about its installed apps (design D3 and D4 of the change
//! shield-apps): which of its apps are in the source list, and the quiet time of its reports of
//! installed, updated and removed apps.
//!
//! Pure: no I/O and no clock. The time of a report is passed in.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use shield_remote::{App, AppList, Event, MAX_APPS};

use crate::installed::list::{ShieldApps, clean_name};

/// Reports are applied this long after the last one (design D4).
pub const QUIET_TIME: Duration = Duration::from_secs(2);

/// Reports are applied at the latest this long after the first one of a batch, also while more
/// come (design D4).
pub const MAX_WAIT: Duration = Duration::from_secs(10);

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
    /// The list after a batch of reports (design D4): an installed or updated app that is
    /// enabled and has a TV launcher entry is in the list with its new name, any other one and a
    /// removed one is not. A new package beyond [`MAX_APPS`] is left out.
    #[must_use]
    pub fn apply(&self, batch: &Batch) -> Self {
        let mut names = self.names().clone();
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
}
