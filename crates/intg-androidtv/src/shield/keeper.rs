//! The keeper of the app list of one SHIELD (design D4 of the change shield-apps): a Tokio task
//! per TV paired for the SHIELD's apps, started by the TV's device task. It takes the lists the
//! task reads and the reports the SHIELD sends, applies the reports after their quiet time
//! ([`Pending`]), keeps the list in `<data dir>/shield/<tv id>/apps.json` across restarts, and
//! publishes it as a `watch<Arc<InstalledApps>>` only when it differs.
//!
//! With the driver's artwork store, its worker loads the banners of the apps after each list and
//! batch of reports and keeps them in the TV's artwork scope ([`super::banners`], design D6); the
//! published list says which apps have a kept banner. When the TV's SHIELD apps are turned off,
//! [`Keeper::forget`] removes the kept banners.
//!
//! The file ([`crate::installed::file`]) is read when the keeper starts, and ignored with a warning
//! when it is damaged, too large or of another version: the next list the SHIELD sends replaces
//! it.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use std::collections::{BTreeSet, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime};

use shield_remote::AppList;
use tokio::sync::{mpsc, watch};
use tokio::task::JoinHandle;
use tokio::time::Instant;
use tracing::{debug, info, warn};
use ucr_integration::artwork::ArtworkStore;

use super::banners::{self, Job, Wanted, Worker};
use super::reports::{Batch, Change, Pending, Report};
use crate::installed::file::{self, load, store};
use crate::installed::list::InstalledApps;

pub use crate::installed::file::FILE_NAME;

/// The directory of the kept lists of SHIELDs in the data directory: one directory per TV in it.
pub const DIR_NAME: &str = "shield";

/// The inputs that can wait for the keeper. A further one is dropped; the list is read again at
/// the next connection to the SHIELD.
pub const INPUT: usize = 16;

/// How long [`Keeper::stop`] waits for a write that runs.
pub const STOP_LIMIT: Duration = Duration::from_secs(2);

/// How long the keeper waits at its end for the worker of the banners to keep the banner it is
/// keeping; then it is aborted.
const WORKER_STOP: Duration = Duration::from_secs(1);

/// The directory of the SHIELD `tv` in `data_dir` ([`file::dir_of`]).
#[must_use]
pub fn dir_of(data_dir: &Path, tv: &str) -> Option<PathBuf> {
    file::dir_of(data_dir, DIR_NAME, tv)
}

/// What the device task hands the keeper, with the address of the SHIELD's connection it came
/// on: the only host banners are loaded from.
#[derive(Debug)]
enum Input {
    /// The SHIELD's answer to a list request.
    List(AppList, String),
    /// A report of the SHIELD.
    Report(Report, String),
}

/// The keeper of one SHIELD's list. Dropping it ends the task; [`Keeper::stop`] also waits for a
/// write that runs.
#[derive(Debug)]
pub struct Keeper {
    input: mpsc::Sender<Input>,
    apps: watch::Receiver<Arc<InstalledApps>>,
    /// Set by [`Keeper::forget`]: the kept banners are removed at the end.
    forget: Arc<AtomicBool>,
    task: JoinHandle<()>,
}

impl Keeper {
    /// Starts the keeper of the TV `tv`. With `dir`, the kept list in it is read first and each
    /// change is written there; without, nothing is kept. With `artwork`, the driver's artwork
    /// store, the banners of the apps are loaded and kept in the TV's scope of it; without, no
    /// banner is loaded.
    #[must_use]
    pub fn start(tv: String, dir: Option<PathBuf>, artwork: Option<ArtworkStore>) -> Self {
        let (input, inputs) = mpsc::channel(INPUT);
        let (published, apps) = watch::channel(Arc::new(InstalledApps::default()));
        let forget = Arc::new(AtomicBool::new(false));
        let banners = artwork.map(|artwork| Banners::start(&tv, artwork.scoped(tv.as_str())));
        let keeping = Keeping {
            tv,
            dir,
            published,
            banners,
            address: String::new(),
            forget: forget.clone(),
        };
        let task = tokio::spawn(keeping.run(inputs));
        Self {
            input,
            apps,
            forget,
            task,
        }
    }

    /// The published list: empty until a list was kept or read.
    #[must_use]
    pub fn apps(&self) -> watch::Receiver<Arc<InstalledApps>> {
        self.apps.clone()
    }

    /// Hands over the SHIELD's answer to a list request on the connection to `address`. Returns
    /// `false` if it was dropped because the input is full.
    pub fn list(&self, list: AppList, address: &str) -> bool {
        self.send(Input::List(list, address.to_owned()))
    }

    /// Hands over a report of the SHIELD on the connection to `address`. Returns `false` if it
    /// was dropped because the input is full: the list is read again at the next connection.
    pub fn report(&self, report: Report, address: &str) -> bool {
        self.send(Input::Report(report, address.to_owned()))
    }

    fn send(&self, input: Input) -> bool {
        self.input.try_send(input).is_ok()
    }

    /// Ends the keeper and waits at most [`STOP_LIMIT`] for a write that runs. Reports that wait
    /// for their quiet time are dropped, and so are banners that are being loaded.
    pub async fn stop(self) {
        let Self { input, task, .. } = self;
        drop(input);
        let abort = task.abort_handle();
        if tokio::time::timeout(STOP_LIMIT, task).await.is_err() {
            abort.abort();
        }
    }

    /// Ends the keeper as [`stop`](Self::stop) does, and removes the kept banners of its apps:
    /// the TV's SHIELD apps were turned off (`device-configuration` "Removing a SHIELD's apps
    /// removes the pairing on the SHIELD").
    pub async fn forget(self) {
        self.forget.store(true, Ordering::SeqCst);
        self.stop().await;
    }
}

/// The worker of the banners while the keeper runs, in the TV's artwork scope.
struct Banners {
    jobs: mpsc::Sender<Job>,
    kept: watch::Receiver<BTreeSet<String>>,
    stop: watch::Sender<bool>,
    worker: JoinHandle<()>,
    store: ArtworkStore,
}

impl Banners {
    fn start(tv: &str, store: ArtworkStore) -> Self {
        let (jobs, queue) = mpsc::channel(banners::JOBS);
        let (kept_sender, kept) = watch::channel(BTreeSet::new());
        let (stop, stopped) = watch::channel(false);
        let worker = Worker::new(tv.to_owned(), store.clone(), kept_sender, stopped);
        let worker = tokio::spawn(worker.run(queue));
        Self {
            jobs,
            kept,
            stop,
            worker,
            store,
        }
    }

    /// Hands a job to the worker; a job it cannot take is dropped (see [`banners::JOBS`]).
    fn ask(&self, tv: &str, job: Job) {
        if self.jobs.try_send(job).is_err() {
            debug!(
                tv,
                "the banners are busy: they are loaded after the next list"
            );
        }
    }

    /// Ends the worker; with `forget`, then removes the banners of `packages` and every kept one.
    async fn end(self, tv: &str, forget: bool, packages: impl IntoIterator<Item = String>) {
        let Self {
            stop,
            mut worker,
            kept,
            store,
            ..
        } = self;
        stop.send_replace(true);
        if tokio::time::timeout(WORKER_STOP, &mut worker)
            .await
            .is_err()
        {
            worker.abort();
        }
        if !forget {
            return;
        }
        let mut removed: BTreeSet<String> = kept.borrow().clone();
        removed.extend(packages);
        for package in &removed {
            if let Err(error) = store.remove(package).await {
                debug!(tv, package, %error, "the banner cannot be removed");
            }
        }
        debug!(
            tv,
            banners = removed.len(),
            "the banners of the SHIELD's apps are removed"
        );
    }
}

/// The task of one keeper.
struct Keeping {
    tv: String,
    dir: Option<PathBuf>,
    published: watch::Sender<Arc<InstalledApps>>,
    banners: Option<Banners>,
    /// The address of the SHIELD's connection of the last input.
    address: String,
    forget: Arc<AtomicBool>,
}

impl Keeping {
    async fn run(mut self, mut inputs: mpsc::Receiver<Input>) {
        self.read_kept().await;
        let mut pending = Pending::default();
        loop {
            let due = pending.due().map(Instant::from_std);
            let next = tokio::select! {
                input = inputs.recv() => match input {
                    Some(input) => Some(input),
                    None => break,
                },
                () = sleep_until(due) => None,
                () = kept_changed(self.banners.as_mut()) => {
                    let current = self.published.borrow().clone();
                    let apps = (*current).clone();
                    self.publish(&current, apps).await;
                    continue;
                }
            };
            let now = Instant::now().into_std();
            let current = self.published.borrow().clone();
            let new = match next {
                Some(Input::List(list, address)) => {
                    let apps = InstalledApps::from(&list);
                    info!(
                        tv = self.tv,
                        apps = apps.len(),
                        received = list.received,
                        changed = !apps.same_apps(&current),
                        "the app list of the SHIELD was read"
                    );
                    if let Some(banners) = &self.banners {
                        let apps = wanted(&list, &apps);
                        let job = Job::List {
                            address: address.clone(),
                            apps,
                        };
                        banners.ask(&self.tv, job);
                    }
                    self.address = address;
                    apps
                }
                Some(Input::Report(report, address)) => {
                    debug!(
                        tv = self.tv,
                        package = report.package(),
                        removed = matches!(report, Report::Removed(_)),
                        "the SHIELD reported an app"
                    );
                    pending.report(report, now);
                    self.address = address;
                    continue;
                }
                None => {
                    let Some(batch) = pending.take(now) else {
                        continue;
                    };
                    let apps = current.apply(&batch);
                    debug!(
                        tv = self.tv,
                        packages = batch.len(),
                        changed = !apps.same_apps(&current),
                        "the reports of the SHIELD are applied"
                    );
                    self.banners_of(&batch, &apps);
                    apps
                }
            };
            self.publish(&current, new).await;
        }
        if let Some(banners) = self.banners.take() {
            let forget = self.forget.load(Ordering::SeqCst);
            let packages = self.published.borrow().apps().to_vec();
            let packages = packages.into_iter().map(|app| app.package);
            banners.end(&self.tv, forget, packages).await;
        }
    }

    /// Reads the kept list and publishes it; the worker looks for the kept banners of its apps.
    async fn read_kept(&mut self) {
        let Some(dir) = &self.dir else {
            return;
        };
        let path = dir.clone();
        let tv = &self.tv;
        match tokio::task::spawn_blocking(move || load(&path)).await {
            Ok((Some(apps), _)) => {
                debug!(
                    tv,
                    apps = apps.len(),
                    "the kept app list of the SHIELD is read"
                );
                if let Some(banners) = &self.banners {
                    let packages = apps.apps().iter().map(|app| app.package.clone());
                    banners.ask(tv, Job::Known(packages.collect()));
                }
                self.published.send_replace(Arc::new(apps));
            }
            Ok((None, Some(ignored))) => {
                warn!(tv, reason = %ignored, "the kept app list of the SHIELD is ignored");
            }
            Ok((None, None)) | Err(_) => {}
        }
    }

    /// Asks the worker to load the banners of the apps a batch installed or updated, and to
    /// remove those of the apps it removed from the list.
    fn banners_of(&self, batch: &Batch, apps: &InstalledApps) {
        let Some(banners) = &self.banners else {
            return;
        };
        let mut load = Vec::new();
        let mut remove = Vec::new();
        for (package, change) in batch.changes() {
            match change {
                Change::Installed(app) if apps.by_package(package).is_some() => {
                    load.push(Wanted {
                        package: package.clone(),
                        url: app.banner_url.clone(),
                    });
                }
                Change::Installed(_) | Change::Removed => remove.push(package.clone()),
            }
        }
        if !remove.is_empty() {
            banners.ask(&self.tv, Job::Remove(remove));
        }
        if !load.is_empty() {
            let job = Job::Load {
                address: self.address.clone(),
                apps: load,
            };
            banners.ask(&self.tv, job);
        }
    }

    /// Publishes `new` with the apps that have a kept banner, if that differs from `current`,
    /// and writes it if its apps differ.
    async fn publish(&self, current: &Arc<InstalledApps>, new: InstalledApps) {
        let new = match &self.banners {
            Some(banners) => new.with_banners(&banners.kept.borrow()),
            None => new,
        };
        if new == **current {
            return;
        }
        let write = !new.same_apps(current);
        let new = Arc::new(new);
        self.published.send_replace(new.clone());
        let (Some(dir), true) = (&self.dir, write) else {
            return;
        };
        let dir = dir.clone();
        let tv = &self.tv;
        let kept = tokio::task::spawn_blocking(move || store(&dir, &new, SystemTime::now()));
        match kept.await {
            Ok(Ok(())) => {}
            Ok(Err(error)) => warn!(tv, %error, "the app list of the SHIELD cannot be kept"),
            Err(_) => warn!(tv, "the app list of the SHIELD was not kept"),
        }
    }
}

/// The apps of the source list `apps` with the banner addresses `list` gives them; the first
/// address of a package that comes twice, none without an address.
fn wanted(list: &AppList, apps: &InstalledApps) -> Vec<Wanted> {
    let mut seen = HashSet::new();
    list.apps
        .iter()
        .filter(|app| !app.banner_url.is_empty() && apps.by_package(&app.package).is_some())
        .filter(|app| seen.insert(app.package.as_str()))
        .map(|app| Wanted {
            package: app.package.clone(),
            url: app.banner_url.clone(),
        })
        .collect()
}

/// Waits until the worker publishes other kept banners; forever without a worker or once it
/// ended.
async fn kept_changed(banners: Option<&mut Banners>) {
    match banners {
        Some(banners) => {
            if banners.kept.changed().await.is_err() {
                std::future::pending::<()>().await;
            }
        }
        None => std::future::pending().await,
    }
}

/// Sleeps until the deadline; forever without one.
async fn sleep_until(deadline: Option<Instant>) {
    match deadline {
        Some(deadline) => tokio::time::sleep_until(deadline).await,
        None => std::future::pending().await,
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::sync::atomic::{AtomicU32, Ordering};

    use shield_remote::App;

    use super::*;
    use crate::store::testing::capture_async_log;

    const SHIELD: &str = "192.0.2.1";

    struct Dir(PathBuf);

    impl Dir {
        fn new() -> Self {
            static NEXT: AtomicU32 = AtomicU32::new(0);
            let name = format!(
                "intg-androidtv-keeper-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            );
            let dir = std::env::temp_dir().join(name);
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).expect("a directory");
            Self(dir)
        }

        fn tv(&self) -> PathBuf {
            dir_of(&self.0, "0A1B2C3D4E5F").expect("a plain name")
        }
    }

    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn app(package: &str, name: &str) -> App {
        App {
            package: package.to_owned(),
            name: name.to_owned(),
            enabled: true,
            tv_app: true,
            banner_url: format!("http://192.0.2.1:8987/{package}.png"),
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

    async fn changed(apps: &mut watch::Receiver<Arc<InstalledApps>>) -> Arc<InstalledApps> {
        tokio::time::timeout(Duration::from_secs(5), apps.changed())
            .await
            .expect("in time")
            .expect("published");
        apps.borrow_and_update().clone()
    }

    /// The file of a SHIELD is written byte for byte as by the versions before `installed`, and
    /// read back.
    #[test]
    fn the_file_of_a_shield_is_the_one_of_the_last_version() {
        const FILE: &str = concat!(
            r#"{"version":1,"read":"2027-01-15T08:00:00Z","apps":["#,
            r#"{"package":"org.xbmc.kodi","name":"Kodi"},"#,
            r#"{"package":"org.xbmc.kodi.beta","name":"Kodi"},"#,
            r#"{"package":"com.netflix.ninja","name":"Netflix"}]}"#,
        );
        let apps = InstalledApps::from(&list(vec![
            app("org.xbmc.kodi.beta", "Kodi"),
            app("com.netflix.ninja", "Netflix"),
            app("org.xbmc.kodi", "Kodi"),
        ]));
        let read = SystemTime::UNIX_EPOCH + Duration::from_secs(1_800_000_000);
        assert_eq!(
            String::from_utf8(file::render(&apps, read)).as_deref(),
            Ok(FILE)
        );
        assert_eq!(file::parse(FILE.as_bytes()), Ok(apps));
    }

    /// Spec "kept across restarts": a list read is kept and published at the next start before
    /// any connection.
    #[tokio::test]
    async fn a_list_is_published_kept_and_read_again_at_the_start() {
        let dir = Dir::new();
        let keeper = Keeper::start("TV".to_owned(), Some(dir.tv()), None);
        let mut apps = keeper.apps();
        assert!(apps.borrow().is_empty());
        assert!(keeper.list(
            list(vec![
                app("org.xbmc.kodi", "Kodi"),
                app("com.netflix.ninja", "Netflix"),
            ]),
            SHIELD
        ));
        let read = changed(&mut apps).await;
        assert_eq!(read.source_list(), ["Kodi", "Netflix"]);
        keeper.stop().await;
        assert_eq!(load(&dir.tv()).0.as_ref(), Some(&*read));

        let keeper = Keeper::start("TV".to_owned(), Some(dir.tv()), None);
        let mut apps = keeper.apps();
        let kept = changed(&mut apps).await;
        assert_eq!(kept, read);
        // The same list again publishes nothing.
        assert!(keeper.list(
            list(vec![
                app("com.netflix.ninja", "Netflix"),
                app("org.xbmc.kodi", "Kodi"),
            ]),
            SHIELD
        ));
        assert!(
            tokio::time::timeout(Duration::from_millis(200), apps.changed())
                .await
                .is_err()
        );
        keeper.stop().await;
    }

    /// Spec "An app is installed" and "An update reported as removed, then installed": one
    /// publication per batch, 2 s after the last report.
    #[tokio::test(start_paused = true)]
    async fn reports_are_applied_after_the_quiet_time_in_one_publication() {
        let keeper = Keeper::start("TV".to_owned(), None, None);
        let mut apps = keeper.apps();
        keeper.list(list(vec![app("com.netflix.ninja", "Netflix")]), SHIELD);
        changed(&mut apps).await;
        let start = Instant::now();
        keeper.report(Report::Removed("com.netflix.ninja".to_owned()), SHIELD);
        tokio::time::sleep(Duration::from_millis(500)).await;
        keeper.report(
            Report::Installed(app("com.netflix.ninja", "Netflix")),
            SHIELD,
        );
        keeper.report(Report::Installed(app("org.xbmc.kodi", "Kodi")), SHIELD);
        let after = changed(&mut apps).await;
        assert_eq!(start.elapsed(), Duration::from_millis(2_500));
        assert_eq!(after.source_list(), ["Kodi", "Netflix"]);
        // An update that changes nothing publishes nothing.
        keeper.report(Report::Removed("org.xbmc.kodi".to_owned()), SHIELD);
        keeper.report(Report::Installed(app("org.xbmc.kodi", "Kodi")), SHIELD);
        tokio::time::sleep(Duration::from_secs(3)).await;
        assert!(!apps.has_changed().expect("open"));
        keeper.stop().await;
    }

    /// Design D6: the banners asked for are those of the apps of the source list, with the first
    /// address of a package that comes twice, and none without an address.
    #[test]
    fn the_banners_of_a_list_are_those_of_its_source_list() {
        let mut hidden = app("com.example.hidden", "Hidden");
        hidden.tv_app = false;
        let mut twice = app("org.xbmc.kodi", "Kodi");
        twice.banner_url = "http://192.0.2.1:8987/second.png".to_owned();
        let mut without = app("com.example.plain", "Plain");
        without.banner_url = String::new();
        let list = list(vec![
            app("org.xbmc.kodi", "Kodi"),
            hidden,
            twice,
            without,
            app("com.netflix.ninja", "Netflix"),
        ]);
        let apps = InstalledApps::from(&list);
        let wanted = wanted(&list, &apps);
        let wanted: Vec<(&str, &str)> = wanted
            .iter()
            .map(|w| (w.package.as_str(), w.url.as_str()))
            .collect();
        assert_eq!(
            wanted,
            [
                ("org.xbmc.kodi", "http://192.0.2.1:8987/org.xbmc.kodi.png"),
                (
                    "com.netflix.ninja",
                    "http://192.0.2.1:8987/com.netflix.ninja.png"
                ),
            ]
        );
    }

    #[tokio::test(start_paused = true)]
    async fn the_input_holds_sixteen() {
        let keeper = Keeper::start("TV".to_owned(), None, None);
        // The keeper's task has not run yet: nothing is taken.
        let taken = (0..20)
            .filter(|n| keeper.report(Report::Removed(format!("p{n}")), SHIELD))
            .count();
        assert_eq!(taken, INPUT);
        keeper.stop().await;
    }

    #[tokio::test]
    async fn a_damaged_kept_list_is_ignored_with_a_warning_and_replaced() {
        let dir = Dir::new();
        fs::create_dir_all(dir.tv()).expect("a directory");
        fs::write(dir.tv().join(FILE_NAME), "{\"version\":1").expect("written");
        let captured = capture_async_log();
        let keeper = Keeper::start("TV".to_owned(), Some(dir.tv()), None);
        tokio::time::sleep(Duration::from_millis(100)).await;
        let log = captured.text();
        assert!(log.contains("WARN"), "{log}");
        assert!(log.contains("is ignored"), "{log}");
        let mut apps = keeper.apps();
        assert!(apps.borrow().is_empty());
        keeper.list(list(vec![app("org.xbmc.kodi", "Kodi")]), SHIELD);
        changed(&mut apps).await;
        keeper.stop().await;
        assert_eq!(load(&dir.tv()).0.map(|apps| apps.len()), Some(1));
    }
}
