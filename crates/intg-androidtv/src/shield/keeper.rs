//! The keeper of the app list of one SHIELD (design D4 of the change shield-apps): a Tokio task
//! per TV paired for the SHIELD's apps, started by the TV's device task. It takes the lists the
//! task reads and the reports the SHIELD sends, applies the reports after their quiet time
//! ([`Pending`]), keeps the list in `<data dir>/shield/<tv id>/apps.json` across restarts, and
//! publishes it as a `watch<Arc<ShieldApps>>` only when it differs.
//!
//! With the driver's artwork store, its worker loads the banners of the apps after each list and
//! batch of reports and keeps them in the TV's artwork scope ([`super::banners`], design D6); the
//! published list says which apps have a kept banner. When the TV's SHIELD apps are turned off,
//! [`Keeper::forget`] removes the kept banners.
//!
//! The file holds only the package and the name of each app and when the list was read; never a
//! banner address. It is written atomically (a temporary file, synced, then renamed), read when
//! the keeper starts, and ignored with a warning when it is damaged, too large or of another
//! version: the next list the SHIELD sends replaces it.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use std::collections::{BTreeSet, HashSet};
use std::fmt;
use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime};

use serde::{Deserialize, Serialize};
use shield_remote::AppList;
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;
use tokio::sync::{mpsc, watch};
use tokio::task::JoinHandle;
use tokio::time::Instant;
use tracing::{debug, info, warn};
use ucr_integration::artwork::ArtworkStore;

use super::banners::{self, Job, Wanted, Worker};
use super::list::{Batch, Change, Pending, Report, ShieldApps};

/// The directory of the kept lists in the data directory: one directory per TV in it.
pub const DIR_NAME: &str = "shield";

/// The name of the kept list in the directory of a TV.
pub const FILE_NAME: &str = "apps.json";

/// The largest kept list that is read.
pub const MAX_FILE: u64 = 1024 * 1024;

/// The version of the kept list.
pub const VERSION: u32 = 1;

/// The inputs that can wait for the keeper. A further one is dropped; the list is read again at
/// the next connection to the SHIELD.
pub const INPUT: usize = 16;

/// How long [`Keeper::stop`] waits for a write that runs.
pub const STOP_LIMIT: Duration = Duration::from_secs(2);

/// How long the keeper waits at its end for the worker of the banners to keep the banner it is
/// keeping; then it is aborted.
const WORKER_STOP: Duration = Duration::from_secs(1);

/// The directory of the TV `tv` in `data_dir`; `None` for an identifier that is no plain name:
/// only ASCII letters, digits, `-`, `_`, `:` and `.`, not starting with a dot.
#[must_use]
pub fn dir_of(data_dir: &Path, tv: &str) -> Option<PathBuf> {
    is_plain_name(tv).then(|| data_dir.join(DIR_NAME).join(tv))
}

fn is_plain_name(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('.')
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b':' | b'.'))
}

/// Why a kept list was ignored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ignored {
    /// It cannot be read.
    Unreadable(String),
    /// It is larger than [`MAX_FILE`].
    TooLarge,
    /// It is not a kept list of [`VERSION`].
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

#[derive(Serialize, Deserialize)]
struct KeptFile {
    version: u32,
    read: String,
    apps: Vec<KeptApp>,
}

#[derive(Serialize, Deserialize)]
struct KeptApp {
    package: String,
    name: String,
}

/// The content of a kept list.
#[must_use]
pub fn render(apps: &ShieldApps, read: SystemTime) -> Vec<u8> {
    let file = KeptFile {
        version: VERSION,
        read: OffsetDateTime::from(read)
            .format(&Rfc3339)
            .unwrap_or_default(),
        apps: apps
            .apps()
            .iter()
            .map(|app| KeptApp {
                package: app.package.clone(),
                name: apps
                    .names()
                    .get(&app.package)
                    .cloned()
                    .unwrap_or_else(|| app.name.clone()),
            })
            .collect(),
    };
    // Plain strings and numbers always serialise.
    serde_json::to_vec(&file).unwrap_or_default()
}

/// Reads the content of a kept list.
///
/// # Errors
///
/// [`Ignored::Damaged`] for anything but a kept list of [`VERSION`].
pub fn parse(bytes: &[u8]) -> Result<ShieldApps, Ignored> {
    let file: KeptFile =
        serde_json::from_slice(bytes).map_err(|error| Ignored::Damaged(error.to_string()))?;
    if file.version != VERSION {
        return Err(Ignored::Damaged(format!("version {}", file.version)));
    }
    OffsetDateTime::parse(&file.read, &Rfc3339)
        .map_err(|error| Ignored::Damaged(format!("the time: {error}")))?;
    Ok(ShieldApps::of_names(
        file.apps.into_iter().map(|app| (app.package, app.name)),
    ))
}

/// Reads the kept list of `dir`: `None` if there is none, and `None` with the reason if it cannot
/// be used. Blocking.
#[must_use]
pub fn load(dir: &Path) -> (Option<ShieldApps>, Option<Ignored>) {
    let file = match fs::File::open(dir.join(FILE_NAME)) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return (None, None),
        Err(error) => return (None, Some(Ignored::Unreadable(error.to_string()))),
    };
    let mut bytes = Vec::new();
    if let Err(error) = file.take(MAX_FILE + 1).read_to_end(&mut bytes) {
        return (None, Some(Ignored::Unreadable(error.to_string())));
    }
    if bytes.len() as u64 > MAX_FILE {
        return (None, Some(Ignored::TooLarge));
    }
    match parse(&bytes) {
        Ok(apps) => (Some(apps), None),
        Err(ignored) => (None, Some(ignored)),
    }
}

/// Writes the kept list of `dir` atomically: a temporary file, written and synced, then renamed
/// over the old one. Blocking.
///
/// # Errors
///
/// When the directory cannot be created or written.
pub fn store(dir: &Path, apps: &ShieldApps, read: SystemTime) -> io::Result<()> {
    fs::create_dir_all(dir)?;
    let path = dir.join(FILE_NAME);
    let temporary = dir.join(format!("{FILE_NAME}.tmp"));
    let result = (|| {
        let mut file = fs::File::create(&temporary)?;
        file.write_all(&render(apps, read))?;
        file.sync_all()?;
        fs::rename(&temporary, &path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result
}

/// Deletes the directory of a TV with its kept list; one that is not there is fine. Blocking.
///
/// # Errors
///
/// When it exists and cannot be deleted.
pub fn remove(dir: &Path) -> io::Result<()> {
    match fs::remove_dir_all(dir) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

/// Deletes the directories in `<data_dir>/shield/` of every TV not in `keep` (design D10 of the
/// change shield-apps), and returns the TVs they were of. What cannot be deleted is logged.
/// Blocking.
pub fn remove_others(data_dir: &Path, keep: &HashSet<String>) -> Vec<String> {
    let Ok(entries) = fs::read_dir(data_dir.join(DIR_NAME)) else {
        return Vec::new();
    };
    let mut removed = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        if keep.contains(name) || !is_plain_name(name) {
            continue;
        }
        match remove(&entry.path()) {
            Ok(()) => removed.push(name.to_owned()),
            Err(error) => debug!(tv = name, %error, "the kept app list cannot be deleted"),
        }
    }
    removed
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
    apps: watch::Receiver<Arc<ShieldApps>>,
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
        let (published, apps) = watch::channel(Arc::new(ShieldApps::default()));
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
    pub fn apps(&self) -> watch::Receiver<Arc<ShieldApps>> {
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
    published: watch::Sender<Arc<ShieldApps>>,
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
                    let apps = ShieldApps::from(&list);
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
    fn banners_of(&self, batch: &Batch, apps: &ShieldApps) {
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
    async fn publish(&self, current: &Arc<ShieldApps>, new: ShieldApps) {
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
fn wanted(list: &AppList, apps: &ShieldApps) -> Vec<Wanted> {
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

    async fn changed(apps: &mut watch::Receiver<Arc<ShieldApps>>) -> Arc<ShieldApps> {
        tokio::time::timeout(Duration::from_secs(5), apps.changed())
            .await
            .expect("in time")
            .expect("published");
        apps.borrow_and_update().clone()
    }

    #[test]
    fn a_kept_list_comes_back_with_only_package_and_name() {
        let apps = ShieldApps::from(&list(vec![
            app("org.xbmc.kodi.beta", "Kodi"),
            app("org.xbmc.kodi", "Kodi"),
            app("com.netflix.ninja", "Netflix"),
        ]));
        let bytes = render(
            &apps,
            SystemTime::UNIX_EPOCH + Duration::from_secs(1_800_000_000),
        );
        let text = String::from_utf8(bytes.clone()).expect("UTF-8");
        assert!(text.starts_with(r#"{"version":1,"read":"2027-01-15T08:00:00Z","apps":["#));
        assert!(!text.contains("http"), "no banner address: {text}");
        assert!(text.contains(r#"{"package":"org.xbmc.kodi.beta","name":"Kodi"}"#));
        assert_eq!(parse(&bytes), Ok(apps));
    }

    #[test]
    fn a_damaged_or_other_kept_list_is_ignored() {
        for (bytes, expected) in [
            (&b"{"[..], "EOF"),
            (
                br#"{"version":2,"read":"2026-12-19T10:00:00Z","apps":[]}"#,
                "version 2",
            ),
            (br#"{"version":1,"read":"yesterday","apps":[]}"#, "the time"),
            (br#"{"version":1,"read":"2026-12-19T10:00:00Z"}"#, "apps"),
        ] {
            match parse(bytes) {
                Err(Ignored::Damaged(reason)) => assert!(reason.contains(expected), "{reason}"),
                other => panic!("{other:?}"),
            }
        }
    }

    #[test]
    fn a_missing_too_large_or_damaged_file_is_none() {
        let dir = Dir::new();
        let tv = dir.tv();
        assert_eq!(load(&tv), (None, None));
        fs::create_dir_all(&tv).expect("a directory");
        fs::write(tv.join(FILE_NAME), vec![b' '; 1024 * 1024 + 1]).expect("written");
        assert_eq!(load(&tv), (None, Some(Ignored::TooLarge)));
        fs::write(tv.join(FILE_NAME), "[]").expect("written");
        assert!(matches!(load(&tv), (None, Some(Ignored::Damaged(_)))));
        let apps = ShieldApps::from(&list(vec![app("org.xbmc.kodi", "Kodi")]));
        store(&tv, &apps, SystemTime::now()).expect("kept");
        assert_eq!(load(&tv), (Some(apps), None));
        assert!(!tv.join(format!("{FILE_NAME}.tmp")).exists());
    }

    #[test]
    fn only_plain_names_get_a_directory() {
        let data = Path::new("/data");
        assert_eq!(
            dir_of(data, "AA:BB:CC:DD:EE:FF"),
            Some(PathBuf::from("/data/shield/AA:BB:CC:DD:EE:FF"))
        );
        assert_eq!(
            dir_of(data, "living-room_2.tv"),
            Some(PathBuf::from("/data/shield/living-room_2.tv"))
        );
        for name in ["", ".", "..", ".hidden", "a/b", "a\\b", "ä", "a b"] {
            assert_eq!(dir_of(data, name), None, "{name:?}");
        }
    }

    #[test]
    fn the_directories_of_other_tvs_are_deleted() {
        let dir = Dir::new();
        for tv in ["KEEP", "GONE", "ALSO_GONE"] {
            let path = dir_of(&dir.0, tv).expect("a plain name");
            fs::create_dir_all(&path).expect("a directory");
            fs::write(path.join(FILE_NAME), "{}").expect("written");
        }
        fs::create_dir_all(dir.0.join(DIR_NAME).join(".other")).expect("a directory");
        let keep = HashSet::from(["KEEP".to_owned()]);
        let mut removed = remove_others(&dir.0, &keep);
        removed.sort();
        assert_eq!(removed, ["ALSO_GONE", "GONE"]);
        assert!(dir.0.join("shield/KEEP/apps.json").exists());
        assert!(!dir.0.join("shield/GONE").exists());
        assert!(dir.0.join("shield/.other").exists(), "not a TV's");
        assert!(remove_others(&dir.0.join("nothing"), &keep).is_empty());
        remove(&dir.0.join("shield/KEEP")).expect("deleted");
        remove(&dir.0.join("shield/KEEP")).expect("deleted twice is fine");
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
        let apps = ShieldApps::from(&list);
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

    /// Design D6: the published list marks the apps with a kept banner, and a change of the marks
    /// alone is published but not written.
    #[test]
    fn the_marks_of_kept_banners_do_not_change_the_apps() {
        let apps = ShieldApps::from(&list(vec![
            app("org.xbmc.kodi", "Kodi"),
            app("com.netflix.ninja", "Netflix"),
        ]));
        let kept = BTreeSet::from(["org.xbmc.kodi".to_owned(), "com.example.gone".to_owned()]);
        let marked = apps.clone().with_banners(&kept);
        assert!(marked.has_banner("org.xbmc.kodi"));
        assert!(!marked.has_banner("com.netflix.ninja"));
        assert!(!marked.has_banner("com.example.gone"), "not in the list");
        assert_ne!(marked, apps);
        assert!(marked.same_apps(&apps));
        assert_eq!(
            render(&marked, SystemTime::UNIX_EPOCH),
            render(&apps, SystemTime::UNIX_EPOCH)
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
