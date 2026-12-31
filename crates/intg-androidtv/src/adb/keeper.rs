//! The keeper of what ADB tells of one TV (design D3 of the change adb-features): a Tokio task per
//! TV with ADB, started and stopped by the TV's device task. It runs the helper program on the TV
//! (`program`) and publishes two snapshots:
//! - the **lists**, a `watch<Arc<Lists>>`: the TV's inputs and apps, kept in
//!   `<data dir>/adb/<tv id>/apps.json` ([`crate::installed::file`]), with the apps whose image is
//!   kept in the TV's artwork scope;
//! - **now**, a `watch<Arc<Now>>`: the app in front, the input the TV shows and what the app plays,
//!   as the helper tells them; empty while no helper runs.
//!
//! [`Keeper`] says when the TV is asked for what. The device task never waits for the TV here: what
//! it tells the keeper is the newest value of a `watch`. What is asked of the TV runs in the keeper's
//! task and is dropped with the connection or the keeper. The names of the inputs and apps are not
//! for the log, [`Lists`] prints them; nor are the titles of what plays.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use std::collections::{BTreeSet, VecDeque};
use std::fmt;
use std::future::Future;
use std::io;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime};

use adb_client::Requests;
use adb_client::helper::{
    self, AppImage, Capability, Event, Helper, HelperError, HelperErrorKind, ImageHash,
    RequestError, SessionId,
};
use adb_client::query::{self, QueryError};
use tokio::sync::watch;
use tokio::task::JoinHandle;
use tokio::time::Instant;
use tracing::{debug, info, warn};
use ucr_integration::artwork::{ArtworkError, ArtworkSource, ArtworkStore};

use super::front::{Now, Told};
use super::media::{Arrived, Bridge, Covers, Media, Sessions};
use super::program::{News, Program};
use super::sources::{InputAnswers, Lists};
use crate::apps::Apps;
use crate::installed::file;
use crate::installed::list::InstalledApps;
use crate::store::TvStore;

/// How long [`Keeper::stop`] waits for a write that runs.
pub const STOP_LIMIT: Duration = Duration::from_secs(2);

/// How long after a request to watch that the helper failed it is made again: without it the TV
/// tells neither its app nor what plays.
pub const WATCH_AGAIN: Duration = Duration::from_secs(10);

/// How often a request to watch that failed is made again for one helper.
pub const WATCH_TRIES: u8 = 3;

/// After how many connections in a row that the TV ended while the helper was being started the
/// helper is left out: each of them would end before the lists are read.
pub const LOST_STARTS: u32 = 3;

/// What the device task tells the keeper: always the newest state, so nothing waits in a queue.
#[derive(Clone)]
struct Wish {
    /// The ADB connection there is, with a number of its own.
    connection: Option<(u64, Requests)>,
    /// How many connections there were.
    connections: u64,
    /// The number of the last connection that the TV ended, and not the driver; 0 for none.
    lost: u64,
    /// How often ADB was set up anew.
    set_ups: u64,
    /// Whether the TV is a SHIELD paired for its apps.
    shield: bool,
    /// How often another reading was asked for.
    again: u64,
    /// How often the TV came out of standby.
    uses: u64,
    /// How often the driver asked the TV to show an input.
    switches: u64,
}

/// The keeper of what ADB tells of one TV. Dropping it ends the task; [`Keeper::stop`] also waits for
/// a write that runs.
///
/// **The lists** are read once per connection, again when the TV is used after a standby on the same
/// connection, and when it is asked for ([`Keeper::read_again`]); never on a timer. The helper tells
/// the end of a standby; without it the device task does ([`Keeper::used_again`]). A reading is
/// published and written once, when every question has an answer or failed. What a helper that ended
/// left open is asked of the next one. [`Lists::after`] says what stays when an answer is missing.
///
/// **Now** follows the events of the helper, which are taken all the time ([`front`](super::front),
/// [`media`](super::media)). The one thing asked on a timer is the input the TV shows: every
/// [`INPUT_INTERVAL`](super::front::INPUT_INTERVAL) while it shows one, once more
/// [`ASK_AGAIN`](super::front::ASK_AGAIN) after an app that came to the front showed none, and
/// [`AFTER_SWITCH`](super::front::AFTER_SWITCH) after the driver switched an input. Never beside a
/// reading: the connection then has the helper, one question of the shell and one command of the
/// user. A helper that failed the request to tell all this is asked again [`WATCH_AGAIN`] later,
/// [`WATCH_TRIES`] times. What plays stays for a moment when its title is gone, as between two videos
/// ([`Bridge`]).
///
/// **Images** (design D8, D9) are asked of the helper one at a time: the artwork of the session that
/// is shown, of which the last one is held, and after each reading the image of every app that has
/// none kept. An app that left the list loses its image, and [`Keeper::forget`] removes them all.
///
/// **Nothing is asked in a circle.** What is asked because of what the keeper holds, and not
/// because something happened (an image that is missing, the input that is shown), is asked again
/// only after an event of the TV or after a time, never because the question before failed; and
/// never of a helper that has ended (`Program::helper`), whose end is taken first. Without that
/// the keeper would ask such a helper for ever and never start the next one.
#[derive(Debug)]
pub struct Keeper {
    wish: watch::Sender<Wish>,
    lists: watch::Receiver<Arc<Lists>>,
    now: watch::Receiver<Arc<Now>>,
    /// Set by [`Keeper::forget`]: the kept images are removed at the end.
    forget: Arc<AtomicBool>,
    task: JoinHandle<()>,
}

impl fmt::Debug for Wish {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Wish")
            .field("connected", &self.connection.is_some())
            .field("shield", &self.shield)
            .finish_non_exhaustive()
    }
}

impl Keeper {
    /// Starts the keeper of the TV `tv` of `store`. With `dir`, the kept lists in it are read first
    /// and each change is written there; without, nothing is kept. `shield`: whether the TV is a
    /// SHIELD paired for its apps. `apps` says which app is a home screen or a screensaver. With
    /// `artwork`, the driver's artwork store, the images of the apps are kept in the TV's scope of
    /// it; without, none is loaded.
    #[must_use]
    pub fn start(
        tv: String,
        dir: Option<PathBuf>,
        store: TvStore,
        shield: bool,
        apps: Arc<Apps>,
        artwork: Option<ArtworkStore>,
    ) -> Self {
        let (wish, wishes) = watch::channel(Wish {
            connection: None,
            connections: 0,
            lost: 0,
            set_ups: 0,
            shield,
            again: 0,
            uses: 0,
            switches: 0,
        });
        let (published, lists) = watch::channel(Arc::new(Lists::default()));
        let (told, now) = watch::channel(Arc::new(Now::default()));
        let forget = Arc::new(AtomicBool::new(false));
        let images = artwork.map(|artwork| Images {
            store: artwork.scoped(tv.as_str()),
            kept: BTreeSet::new(),
            failed: BTreeSet::new(),
            ended: BTreeSet::new(),
            changed: false,
        });
        let keeping = Keeping {
            tv,
            dir,
            store,
            published,
            connection: 0,
            unproved: false,
            lost_starts: 0,
            set_ups: 0,
            kept: Some(Arc::default()),
            writing: None,
            apps,
            now: told,
            images,
            shield,
            forget: forget.clone(),
        };
        let task = tokio::spawn(keeping.run(wishes));
        Self {
            wish,
            lists,
            now,
            forget,
            task,
        }
    }

    /// The published lists: empty until they were kept or read.
    #[must_use]
    pub fn lists(&self) -> watch::Receiver<Arc<Lists>> {
        self.lists.clone()
    }

    /// What the helper tells of the TV at this moment: empty while none runs.
    #[must_use]
    pub fn now(&self) -> watch::Receiver<Arc<Now>> {
        self.now.clone()
    }

    /// ADB is connected: the helper is started on this connection and the lists are read. What ran
    /// on an earlier connection is dropped.
    pub fn connected(&self, requests: Requests) {
        self.wish.send_modify(|wish| {
            wish.connections += 1;
            wish.connection = Some((wish.connections, requests));
        });
    }

    /// The driver ended the connection: whatever ran on it is dropped, and the lists stay.
    pub fn disconnected(&self) {
        self.wish
            .send_if_modified(|wish| wish.connection.take().is_some());
    }

    /// The connection ended by itself: as [`disconnected`](Self::disconnected). When the third in a
    /// row ends while the helper is being started ([`LOST_STARTS`]), the helper is taken for the
    /// reason and left out, until [`set_up_again`](Self::set_up_again).
    pub fn connection_lost(&self) {
        self.wish.send_if_modified(|wish| {
            let was_connected = wish.connection.take().is_some();
            if was_connected {
                wish.lost = wish.connections;
            }
            was_connected
        });
    }

    /// ADB was set up anew: a helper that was left out is tried again at the next connection.
    pub fn set_up_again(&self) {
        self.wish.send_modify(|wish| wish.set_ups += 1);
    }

    /// Whether the TV is a SHIELD paired for its apps. If it is, ADB has no apps; if it is no
    /// longer, they are read at once.
    pub fn follow_shield(&self, shield: bool) {
        self.wish.send_if_modified(|wish| {
            let changed = wish.shield != shield;
            wish.shield = shield;
            changed
        });
    }

    /// Asks for another reading of the lists: the TV did not find what one of them names. One that
    /// runs is finished first; any number of requests meanwhile are one. Without a connection
    /// nothing happens: the next one reads the lists.
    pub fn read_again(&self) {
        self.wish.send_modify(|wish| wish.again += 1);
    }

    /// The TV came out of standby, as the Android TV Remote connection tells: the lists are read
    /// again as with [`read_again`](Self::read_again). Nothing happens while a helper runs that tells
    /// it itself.
    pub fn used_again(&self) {
        self.wish.send_modify(|wish| wish.uses += 1);
    }

    /// The driver asked the TV to show an input: the TV is asked in a moment which one it shows.
    /// Nothing else tells it while the TV's input app stays in front.
    pub fn input_switched(&self) {
        self.wish.send_modify(|wish| wish.switches += 1);
    }

    /// Ends the keeper and waits at most [`STOP_LIMIT`] for a write that runs. What was asked of
    /// the TV is dropped at once.
    pub async fn stop(self) {
        let Self { wish, task, .. } = self;
        drop(wish);
        let abort = task.abort_handle();
        if tokio::time::timeout(STOP_LIMIT, task).await.is_err() {
            abort.abort();
        }
    }

    /// Ends the keeper as [`stop`](Self::stop) does, and removes the kept images of the TV's apps:
    /// ADB was turned off (design D12). Not those of a SHIELD paired for its apps, which are the
    /// SHIELD's banners. The registry removes the images by the kept file as well, which may be
    /// gone by then.
    pub async fn forget(self) {
        self.forget.store(true, Ordering::SeqCst);
        self.stop().await;
    }
}

/// The images of the TV's apps, in its artwork scope (design D9).
struct Images {
    store: ArtworkStore,
    /// The packages whose image is kept.
    kept: BTreeSet<String>,
    /// The packages of the list whose image the TV does not give, or one that cannot be kept: not
    /// asked for again until the driver starts again or ADB is set up anew.
    failed: BTreeSet<String>,
    /// The packages whose image was being asked for when a helper ended: asked for once more, after
    /// all the others, and `failed` when a helper ends again.
    ended: BTreeSet<String>,
    /// Whether `kept` changed since the lists were published.
    changed: bool,
}

/// The task of one keeper.
struct Keeping {
    tv: String,
    dir: Option<PathBuf>,
    store: TvStore,
    published: watch::Sender<Arc<Lists>>,
    /// The number of the last connection a session was started on.
    connection: u64,
    /// Whether [`Session::is_unproved`] was true when the last session saw the connection end.
    unproved: bool,
    /// How many connections in a row ended while the helper was being started.
    lost_starts: u32,
    /// [`Wish::set_ups`] as it was taken.
    set_ups: u64,
    /// What the file holds: nothing without a file, `None` if that is not known.
    kept: Option<Arc<Lists>>,
    /// The write that runs.
    writing: Option<Writing>,
    /// The tables that say which app is a home screen or a screensaver.
    apps: Arc<Apps>,
    /// What the helper tells now, as it is published.
    now: watch::Sender<Arc<Now>>,
    /// The images of the apps; `None` without the driver's artwork store.
    images: Option<Images>,
    /// Whether the TV is a SHIELD paired for its apps, as the device task told last.
    shield: bool,
    forget: Arc<AtomicBool>,
}

/// A write of the kept file.
struct Writing {
    lists: Arc<Lists>,
    task: JoinHandle<io::Result<()>>,
}

impl Keeping {
    async fn run(mut self, mut wishes: watch::Receiver<Wish>) {
        let shield = wishes.borrow().shield;
        self.read_kept(shield).await;
        self.find_images().await;
        // What the device task told meanwhile, and at the start.
        wishes.mark_changed();
        let mut session = None;
        loop {
            tokio::select! {
                biased;
                changed = wishes.changed() => {
                    if changed.is_err() {
                        break;
                    }
                    let wish = wishes.borrow_and_update().clone();
                    self.follow(&mut session, wish);
                }
                written = written(&mut self.writing) => self.written(written),
                step = next(&mut session) => self.step(&mut session, step),
            }
            self.settle(&mut session);
        }
        // Nothing is asked of the TV any more; a write is finished.
        drop(session);
        while self.writing.is_some() {
            let result = written(&mut self.writing).await;
            self.written(result);
        }
        if self.forget.load(Ordering::SeqCst) {
            self.forget_images().await;
        }
    }

    /// Finds the kept images of the apps of the kept list, so that they are shown before ADB is
    /// connected. Nothing is loaded here.
    async fn find_images(&mut self) {
        let Some(images) = &mut self.images else {
            return;
        };
        let lists = self.published.borrow().clone();
        for app in lists.apps.apps() {
            if images.store.cached(&app.package).await.is_some() {
                images.kept.insert(app.package.clone());
            }
        }
        debug!(
            tv = self.tv,
            images = images.kept.len(),
            "the kept images of the TV's apps are found"
        );
        images.changed = !images.kept.is_empty();
        self.mark(None);
    }

    /// Removes the kept images of the TV's apps: ADB was turned off.
    async fn forget_images(&mut self) {
        let Some(images) = self.images.take() else {
            return;
        };
        if self.shield {
            // They are the banners the SHIELD's keeper keeps under the same keys.
            return;
        }
        let mut packages = images.kept;
        let lists = self.published.borrow().clone();
        packages.extend(lists.apps.apps().iter().map(|app| app.package.clone()));
        for package in &packages {
            if let Err(error) = images.store.remove(package).await {
                debug!(tv = self.tv, package, %error, "the image of the app cannot be removed");
            }
        }
        debug!(
            tv = self.tv,
            images = packages.len(),
            "the images of the TV's apps are removed"
        );
    }

    /// After anything happened: asks the TV what can be asked now, and publishes what changed.
    fn settle(&mut self, session: &mut Option<Session>) {
        if let Some(running) = session {
            running.refresh();
            running.go(self.images.as_ref().map(|images| &images.store));
        }
        self.mark(session.as_ref());
        let now = session.as_ref().map(Session::now).unwrap_or_default();
        self.now.send_if_modified(|current| {
            let changed = **current != now;
            if changed {
                *current = Arc::new(now);
            }
            changed
        });
    }

    /// Publishes the lists with the apps whose image is kept, once nothing more is done about the
    /// images on the connection: one change for the entity, not one per image.
    fn mark(&mut self, session: Option<&Session>) {
        let changed = self.images.as_ref().is_some_and(|images| images.changed);
        if !changed || session.is_some_and(Session::has_images_to_do) {
            return;
        }
        let lists = (**self.published.borrow()).clone();
        self.publish(lists);
    }

    /// What the helper answered about an image of an app.
    fn took(&mut self, session: &mut Session, taken: Taken) {
        let Some(images) = &mut self.images else {
            return;
        };
        let tv = &self.tv;
        match taken {
            Taken::Nothing => {}
            Taken::Removed(package) => images.changed |= images.kept.remove(&package),
            Taken::App(package, AppLoaded::Kept) => images.changed |= images.kept.insert(package),
            Taken::App(package, AppLoaded::None) => {
                images.failed.insert(package);
            }
            Taken::App(_, AppLoaded::Later) => {}
            Taken::Ended(job) => {
                // It may be this image that ends the helper, which is off after a few ends.
                if images.ended.insert(job.package().to_owned()) {
                    session.jobs.push_back(job);
                } else {
                    debug!(
                        tv,
                        package = job.package(),
                        "the helper program ended twice when it was asked for the image of the app: it is not asked for again"
                    );
                    images.failed.insert(job.package().to_owned());
                }
            }
            Taken::App(_, AppLoaded::Full) => {
                debug!(
                    tv,
                    left = session.jobs.len(),
                    "the kept images are at their limit: no further one is loaded on this connection"
                );
                session.jobs.retain(|job| matches!(job, Job::Remove(_)));
                session.full = true;
            }
        }
    }

    /// Says what is done about the images after a reading told the apps `apps`: those of apps that
    /// left the list are removed, and those that are not kept are loaded, one after the other.
    fn plan_images(&mut self, session: &mut Session, apps: &[helper::App]) {
        let Some(images) = &mut self.images else {
            return;
        };
        let listed = InstalledApps::from(apps);
        let is_listed = |package: &String| listed.by_package(package).is_some();
        images.failed.retain(is_listed);
        images.ended.retain(is_listed);
        session.jobs.clear();
        let gone = images.kept.iter().filter(|package| !is_listed(package));
        session.jobs.extend(gone.cloned().map(Job::Remove));
        if session.full {
            return;
        }
        let mut seen = BTreeSet::new();
        let mut last = Vec::new();
        for app in apps {
            let package = app.component.package();
            // Of an app with several activities the first, as in the list.
            if !seen.insert(package)
                || images.kept.contains(package)
                || images.failed.contains(package)
            {
                continue;
            }
            let job = Job::Load {
                package: package.to_owned(),
                activity: app.component.activity().to_owned(),
                banner: app.banner,
            };
            if images.ended.contains(package) {
                last.push(job);
            } else {
                session.jobs.push_back(job);
            }
        }
        session.jobs.extend(last);
        debug!(
            tv = self.tv,
            jobs = session.jobs.len(),
            "the images of the TV's apps that are loaded or removed"
        );
    }

    /// Reads the kept lists and publishes them, without the apps on a SHIELD paired for its apps.
    async fn read_kept(&mut self, shield: bool) {
        let Some(dir) = self.dir.clone() else {
            return;
        };
        let tv = &self.tv;
        match tokio::task::spawn_blocking(move || file::load_lists(&dir)).await {
            Ok((Some(lists), _)) => {
                debug!(
                    tv,
                    apps = lists.apps.len(),
                    inputs = lists.inputs.len(),
                    "the kept lists of the TV are read"
                );
                let lists = Arc::new(lists);
                self.kept = Some(lists.clone());
                self.published.send_replace(if shield {
                    Arc::new(without_apps(&lists))
                } else {
                    lists
                });
            }
            Ok((None, Some(ignored))) => {
                warn!(tv, reason = %ignored, "the kept lists of the TV are ignored");
                self.kept = None;
            }
            Ok((None, None)) | Err(_) => {}
        }
    }

    /// Does what the device task told.
    fn follow(&mut self, session: &mut Option<Session>, wish: Wish) {
        if std::mem::replace(&mut self.shield, wish.shield) != wish.shield
            && let Some(images) = &mut self.images
        {
            // The images under these keys are the SHIELD's banners now, or were: when they are
            // ADB's again, each is looked for anew.
            images.kept.clear();
            images.failed.clear();
            images.ended.clear();
        }
        if wish.shield {
            // The apps are the SHIELD's from now on.
            let lists = without_apps(&self.published.borrow());
            self.publish(lists);
        }
        if wish.lost == self.connection {
            let unproved = session.as_ref().map(Session::is_unproved);
            if unproved.unwrap_or_else(|| std::mem::take(&mut self.unproved)) {
                self.lost_a_start();
            }
        }
        if wish.set_ups != self.set_ups {
            self.set_ups = wish.set_ups;
            self.lost_starts = 0;
            if let Some(images) = &mut self.images {
                images.failed.clear();
                images.ended.clear();
            }
        }
        match &wish.connection {
            Some((number, requests)) if *number != self.connection => {
                self.connection = *number;
                self.unproved = false;
                let (tv, requests) = (self.tv.clone(), requests.clone());
                let program = if self.lost_starts < LOST_STARTS {
                    Program::new(tv.clone(), requests.clone())
                } else {
                    Program::left_out(tv.clone(), requests.clone())
                };
                let has_inputs = !self.published.borrow().inputs.is_empty();
                let apps = self.apps.clone();
                let mut new = Session::new(tv, requests, program, &wish, apps);
                new.told.set_inputs(has_inputs);
                *session = Some(new);
            }
            Some(_) => {}
            None => *session = None,
        }
        if let Some(session) = session {
            session.follow(&wish);
            self.finish_reading(session);
        }
    }

    /// The TV ended the connection before it was clear that it bears what the keeper does on it.
    /// Without the helper the count starts again: then the helper is not the reason.
    fn lost_a_start(&mut self) {
        let tv = &self.tv;
        if self.lost_starts == LOST_STARTS {
            debug!(
                tv,
                "the ADB connection ends without the helper program, too"
            );
            self.lost_starts = 0;
            return;
        }
        self.lost_starts += 1;
        if self.lost_starts == LOST_STARTS {
            info!(
                tv,
                ends = LOST_STARTS,
                "the ADB connection ended at each start of the helper program: it is left out until ADB is set up again"
            );
        }
    }

    /// Takes a step of the session.
    fn step(&mut self, session: &mut Option<Session>, step: Step) {
        let Some(running) = session else {
            return;
        };
        if let Ok(taken) = running.take(step) {
            if running.has_helper && !running.is_unproved() {
                self.lost_starts = 0;
            }
            self.took(running, taken);
            self.finish_reading(running);
        } else {
            self.unproved = running.is_unproved();
            // The device task tells the next connection. What this one told in a reading it did
            // not finish is dropped: the lists stay as they are.
            debug!(
                tv = self.tv,
                "the ADB connection ended: nothing more is asked on it"
            );
            *session = None;
        }
    }

    /// Publishes and writes what the reading changed, once nothing is asked any more, and starts
    /// the next one if it was asked for.
    fn finish_reading(&mut self, session: &mut Session) {
        let Some(reading) = session.finished() else {
            return;
        };
        let lists = reading.after(&self.published.borrow());
        // No app counts as no answer, as for the list.
        let apps = reading.apps.told().filter(|apps| !apps.is_empty()).cloned();
        self.publish(lists);
        // Also what an earlier write could not keep, and over a damaged file.
        self.write();
        let has_inputs = !self.published.borrow().inputs.is_empty();
        session.told.set_inputs(has_inputs);
        if let Some(apps) = apps {
            self.plan_images(session, &apps);
        }
        session.go_on();
    }

    /// Publishes the lists, with the apps whose image is kept, and writes them if more than that
    /// changed.
    fn publish(&mut self, mut lists: Lists) {
        if let Some(images) = &mut self.images {
            lists.apps = lists.apps.with_banners(&images.kept);
            images.changed = false;
        }
        let before = self.published.borrow().clone();
        if *before == lists {
            return;
        }
        let same = before.same_kept(&lists);
        let (apps, inputs) = (lists.apps.len(), lists.inputs.len());
        self.published.send_replace(Arc::new(lists));
        if !same {
            // How many, and never their names (design D14).
            info!(tv = self.tv, apps, inputs, "the lists of the TV changed");
            self.write();
        }
    }

    /// Writes the published lists, unless the file holds them. While a write runs nothing happens:
    /// [`written`](Self::written) writes what changed meanwhile.
    fn write(&mut self) {
        let Some(dir) = &self.dir else {
            return;
        };
        let lists = self.published.borrow().clone();
        let is_kept = |kept: &Arc<Lists>| kept.same_kept(&lists);
        if self.writing.is_some() || self.kept.as_ref().is_some_and(is_kept) {
            return;
        }
        let (dir, tv, store) = (dir.clone(), self.tv.clone(), self.store.clone());
        let written = lists.clone();
        let task = tokio::task::spawn_blocking(move || {
            let has_adb = || store.get(&tv).is_some_and(|tv| tv.adb().is_some());
            write(&dir, &written, has_adb)
        });
        self.writing = Some(Writing { lists, task });
    }

    /// A write ended. One that failed is tried again after the next reading.
    fn written(&mut self, (lists, result): (Arc<Lists>, io::Result<()>)) {
        match result {
            Ok(()) => self.kept = Some(lists.clone()),
            Err(error) => {
                warn!(tv = self.tv, %error, "the lists of the TV cannot be kept");
            }
        }
        let changed = !self.published.borrow().same_kept(&lists);
        if changed {
            self.write();
        }
    }
}

/// The lists of a SHIELD paired for its apps: the apps are its own (design D5).
fn without_apps(lists: &Lists) -> Lists {
    Lists {
        apps: InstalledApps::default(),
        ..lists.clone()
    }
}

/// Writes the lists of a TV into its directory `dir`, if `has_adb` says that the stored TV has ADB.
/// Blocking.
///
/// When ADB is turned off or the TV is removed, the registry deletes the directory in a job of its
/// own, which waits neither for the device task nor for a write that runs. The stored TV loses ADB
/// before that job begins. So the write looks again when it is done: one that ends after the job
/// deletes the directory here, and one that ends before the job leaves it to that.
fn write(dir: &Path, lists: &Lists, has_adb: impl Fn() -> bool) -> io::Result<()> {
    if !has_adb() {
        return Ok(());
    }
    let written = file::store_lists(dir, lists, SystemTime::now());
    if !has_adb() {
        return file::remove(dir);
    }
    written
}

/// Waits for the end of the write that runs, and takes it; forever without one.
async fn written(writing: &mut Option<Writing>) -> (Arc<Lists>, io::Result<()>) {
    let Some(Writing { lists, task }) = writing else {
        return std::future::pending().await;
    };
    let result = task.await.unwrap_or_else(|failed| Err(failed.into()));
    let lists = lists.clone();
    *writing = None;
    (lists, result)
}

/// Waits for the next step of the session; forever without one.
async fn next(session: &mut Option<Session>) -> Step {
    match session {
        Some(session) => session.next().await,
        None => std::future::pending().await,
    }
}

/// What the keeper does on one connection. Dropping it ends the helper and gives up every question.
struct Session {
    tv: String,
    requests: Requests,
    program: Program,
    /// Whether the helper is started on this connection, and not left out.
    has_helper: bool,
    /// The request to tell whether the TV is used, until it is answered.
    watching: Option<Question<()>>,
    /// When the request to watch is made again, after the helper failed it.
    watch_again: Option<Instant>,
    /// How often it was made again for the helper that runs, since it last did what was asked.
    watch_tries: u8,
    /// Whether the TV was in standby when the helper told last.
    standby: bool,
    shield: bool,
    /// The requests for another reading, and the ends of a standby, that were taken.
    again: u64,
    uses: u64,
    reading: Reading,
    /// Whether the reading has something that was not published yet.
    unpublished: bool,
    /// Whether another reading follows this one.
    another: bool,
    /// The tables that say which app is a home screen or a screensaver.
    apps: Arc<Apps>,
    /// The app in front as the helper tells it, and what is asked about the input.
    told: Told,
    /// The question which input the TV shows, while it is asked.
    input: Option<Question<query::Inputs>>,
    /// The requests to look at the input after a switch that were taken.
    switches: u64,
    /// The media sessions the helper tells.
    sessions: Sessions,
    /// What was shown of them last, for the moment without a title between two videos.
    bridge: Bridge,
    /// What is shown of them now.
    shown: Option<Media>,
    /// The artwork that is held, and the one the TV did not give.
    covers: Covers,
    /// The image that is asked of the helper: one at a time.
    image: Option<Loading>,
    /// What is still to do about the images of the apps after the last reading, in order.
    jobs: VecDeque<Job>,
    /// Whether the kept images are at their limit: no further one is loaded on this connection.
    full: bool,
}

/// What happened on the connection.
enum Step {
    /// A question has its answer, or will have none in this reading.
    Answered,
    /// The helper answered the request to watch, or did not.
    Watching(Result<(), Unanswered>),
    /// The helper started, told something or ended.
    Program(News),
    /// The TV told which input it shows, or did not.
    Input(Result<query::Inputs, Unanswered>),
    /// The image that was asked for is there, or is not.
    Image(Loaded),
    /// The time of [`Told::deadline`] or [`Bridge::deadline`] has come, or the one to ask the
    /// helper to watch again.
    Tick,
    /// A question failed because the connection ended.
    ConnectionLost,
}

/// The connection ended.
struct ConnectionLost;

/// Something to do about the image of an app (design D9).
enum Job {
    /// The app left the list: its image is removed.
    Remove(String),
    /// The image is loaded and kept, unless one is kept already: the banner, or the icon of an
    /// app without one.
    Load {
        package: String,
        activity: String,
        banner: bool,
    },
}

impl Job {
    fn package(&self) -> &str {
        match self {
            Self::Remove(package) | Self::Load { package, .. } => package,
        }
    }
}

/// An image that is being loaded.
type Loading = Pin<Box<dyn Future<Output = Loaded> + Send>>;

/// What became of the image that was asked for.
enum Loaded {
    /// The artwork with the hash `hash` of a session.
    Art {
        session: SessionId,
        hash: ImageHash,
        image: Result<helper::Image, Unanswered>,
    },
    /// The image of an app.
    App(String, AppLoaded),
    /// The image of an app that left the list is removed.
    Removed(String),
    /// The helper ended before it gave the image of an app.
    Ended(Job),
    /// The connection ended.
    ConnectionLost,
}

/// What became of the image of an app.
enum AppLoaded {
    /// It is kept.
    Kept,
    /// The TV has none, or one that cannot be kept.
    None,
    /// Not now: the helper has no room for the request. The next reading asks again.
    Later,
    /// The kept images are at their limit.
    Full,
}

/// What a step of the session leaves to the keeper.
enum Taken {
    Nothing,
    /// The image of an app.
    App(String, AppLoaded),
    /// The image of an app that left the list is removed.
    Removed(String),
    /// The helper ended before it gave the image of an app.
    Ended(Job),
}

impl Session {
    fn new(tv: String, requests: Requests, program: Program, wish: &Wish, apps: Arc<Apps>) -> Self {
        let mut session = Self {
            tv,
            requests,
            has_helper: program.is_starting(),
            program,
            watching: None,
            watch_again: None,
            watch_tries: 0,
            standby: false,
            shield: wish.shield,
            again: wish.again,
            uses: wish.uses,
            reading: Reading::default(),
            unpublished: false,
            another: false,
            apps,
            told: Told::default(),
            input: None,
            switches: wish.switches,
            sessions: Sessions::default(),
            bridge: Bridge::default(),
            shown: None,
            covers: Covers::default(),
            image: None,
            jobs: VecDeque::new(),
            full: false,
        };
        session.read();
        session
    }

    /// Waits for the next step. Cancel-safe: every question stays asked. What was answered comes
    /// before the news of the helper, so the end of a helper takes no answer with it.
    async fn next(&mut self) -> Step {
        let Self {
            program,
            watching,
            watch_again,
            reading,
            told,
            input,
            bridge,
            image,
            ..
        } = self;
        let Reading {
            apps,
            inputs,
            shell,
            labels,
        } = reading;
        let times = [told.deadline(), bridge.deadline()];
        let times = times.map(|time| time.map(Instant::from_std));
        let deadline = times.into_iter().chain([*watch_again]).flatten().min();
        tokio::select! {
            biased;
            step = apps.next() => step,
            step = inputs.next() => step,
            step = shell.next() => step,
            step = labels.next() => step,
            watched = watched(watching) => Step::Watching(watched),
            answer = answered(input) => Step::Input(answer),
            loaded = loaded(image) => Step::Image(loaded),
            news = program.next() => Step::Program(news),
            () = sleep_until(deadline) => Step::Tick,
        }
    }

    fn take(&mut self, step: Step) -> Result<Taken, ConnectionLost> {
        let now = Instant::now().into_std();
        match step {
            Step::Answered => self.unpublished = true,
            Step::Watching(Ok(())) => self.watch_tries = 0,
            Step::Watching(Err(Unanswered::ConnectionLost)) => return Err(ConnectionLost),
            // A helper that ended tells it itself, and the next one is asked.
            Step::Watching(Err(Unanswered::HelperEnded)) => {}
            // Without it the TV tells neither its app nor what plays, and only the next
            // connection has the lists read again: it is asked again, a few times.
            Step::Watching(Err(Unanswered::Failed)) => {
                if self.watch_tries < WATCH_TRIES {
                    self.watch_tries += 1;
                    self.watch_again = Some(Instant::now() + WATCH_AGAIN);
                } else {
                    info!(
                        tv = self.tv,
                        tries = WATCH_TRIES + 1,
                        "the helper program does not tell what the TV shows and plays: it is not asked again"
                    );
                }
            }
            Step::Program(News::Started(helper)) => {
                self.watch_tries = 0;
                self.watch(&helper);
                self.ask(&helper);
            }
            Step::Program(News::Event(event, arrived)) => self.event(event, arrived),
            Step::Program(News::Ended) => {
                (self.watching, self.watch_again) = (None, None);
                self.reading.ask_later();
                // Without the helper the reading may be done.
                self.unpublished = true;
                // And nothing is told of the TV as it is now. An image that is being asked for
                // ends by itself; the images that are left are asked of the next helper.
                self.told.ended();
                self.sessions.clear();
                self.bridge.clear();
                self.covers.clear();
                self.input = None;
            }
            Step::Input(Ok(inputs)) => {
                self.input = None;
                // A TV names the input of a device connected by HDMI-CEC, which is not in the
                // source list: the input of its port is.
                let shown = inputs.shown.as_deref().map(|shown| {
                    let port = inputs.port_input(shown);
                    port.map_or(shown, |port| port.id.as_str()).to_owned()
                });
                debug!(
                    tv = self.tv,
                    shows_one = shown.is_some(),
                    "the TV told which input it shows"
                );
                self.told.answered(shown, now);
            }
            Step::Input(Err(Unanswered::ConnectionLost)) => return Err(ConnectionLost),
            Step::Input(Err(_)) => {
                self.input = None;
                self.told.unanswered(now);
            }
            Step::Image(loaded) => {
                self.image = None;
                match loaded {
                    Loaded::Art {
                        image: Ok(image), ..
                    } => self.covers.loaded(image),
                    // A helper that ended tells it itself, and is not asked again.
                    Loaded::Art {
                        image: Err(Unanswered::HelperEnded),
                        ..
                    } => {}
                    Loaded::Ended(job) => return Ok(Taken::Ended(job)),
                    // Not asked for again while the session names it.
                    Loaded::Art { session, hash, .. } => self.covers.refused(session, hash),
                    Loaded::App(package, loaded) => return Ok(Taken::App(package, loaded)),
                    Loaded::Removed(package) => return Ok(Taken::Removed(package)),
                    Loaded::ConnectionLost => return Err(ConnectionLost),
                }
            }
            Step::Tick => {
                self.told.tick(now);
                if self
                    .watch_again
                    .take_if(|at| *at <= Instant::now())
                    .is_some()
                    && let Some(helper) = self.program.helper().cloned()
                {
                    self.watch(&helper);
                }
            }
            Step::Program(News::ConnectionLost) | Step::ConnectionLost => {
                return Err(ConnectionLost);
            }
        }
        Ok(Taken::Nothing)
    }

    /// The helper told something, in a line that arrived at `arrived`.
    fn event(&mut self, event: Event, arrived: Instant) {
        match event {
            Event::Foreground(foreground) => {
                let was_in_standby = std::mem::replace(&mut self.standby, !foreground.in_use);
                if was_in_standby && foreground.in_use {
                    debug!(
                        tv = self.tv,
                        "the TV is used again: its lists are read again"
                    );
                    self.read_after_this();
                }
                let package = foreground.activity.as_ref().map(|front| front.package());
                let app = package.map(|package| (package, self.apps.kind(package)));
                let now = Instant::now().into_std();
                let published = self.told.foreground(app, foreground.in_use, now);
                debug!(
                    tv = self.tv,
                    package,
                    in_use = foreground.in_use,
                    published,
                    "the helper program told the app in front"
                );
            }
            Event::Media(session) => {
                let late = arrived.elapsed();
                let wall = SystemTime::now();
                let arrived = Arrived {
                    instant: arrived.into_std(),
                    wall: wall.checked_sub(late).unwrap_or(wall),
                };
                // The state of a session, and never its texts (design D14).
                let (id, state) = (session.id, session.state);
                let has_title = session.title.is_some();
                let package = session.package.clone();
                if self.sessions.told(*session, arrived) {
                    debug!(
                        tv = self.tv,
                        package,
                        session = %id,
                        ?state,
                        has_title,
                        "the helper program told a media session in another state"
                    );
                }
            }
            Event::MediaGone(session) => {
                self.sessions.gone(session);
                self.covers.gone(session);
            }
            // What the TV is doing now may be another thing than the helper told last.
            Event::Missed(missed) => {
                debug!(
                    tv = self.tv,
                    missed, "events of the helper program were missed: it is asked to tell anew"
                );
                self.sessions.clear();
                if let Some(helper) = self.program.helper().cloned() {
                    self.watch(&helper);
                }
            }
            _ => {}
        }
    }

    /// Asks the helper to tell the app in front, with the use of the TV, and the media sessions,
    /// as far as it can on this TV.
    fn watch(&mut self, helper: &Arc<Helper>) {
        let info = helper.info();
        let media = info.has(Capability::Media);
        let foreground = info.has(Capability::Foreground);
        self.watch_again = None;
        if !media && !foreground {
            self.watching = None;
            return;
        }
        let asked = helper.clone();
        self.watching = Some(of_helper(
            self.tv.clone(),
            "what the TV shows and plays",
            async move { asked.watch(media, foreground).await },
        ));
    }

    /// Works out what is shown of the media sessions, after anything changed.
    fn refresh(&mut self) {
        let app = self.told.playing();
        let shown = self.sessions.shown(app);
        let shown = self.bridge.over(app, shown, Instant::now().into_std());
        self.shown = shown;
        let is_coming = self.is_art_coming();
        self.covers.follow(self.shown.as_ref(), is_coming);
    }

    /// Whether the image before stays if the shown session names one that is not held: while that
    /// one is loaded, so that the image of the app does not show between two songs, and for the
    /// moment without a title, in which nothing is to change.
    fn is_art_coming(&self) -> bool {
        self.bridge.deadline().is_some() || self.missing_art().is_some()
    }

    /// The artwork the shown session names and that is not held: its session and its hash. `None`
    /// also for one the TV did not give for the session ([`Covers`]), on a TV whose helper cannot
    /// tell it, while no helper runs that can be asked, and while the media stays only for the
    /// moment without a title: its session may be gone.
    fn missing_art(&self) -> Option<(SessionId, ImageHash)> {
        if self.bridge.deadline().is_some() {
            return None;
        }
        let helper = self.program.helper()?;
        let can_be_asked = helper.info().has(Capability::Artwork);
        self.covers
            .missing(self.shown.as_ref())
            .filter(|_| can_be_asked)
    }

    /// Asks the TV what can be asked now: which input it shows, and the next image. With `store`,
    /// the TV's artwork scope, the images of the apps are kept in it.
    ///
    /// This runs after every step, so nothing here may be asked again because it failed just now
    /// (the [`Keeper`]): the input follows the times of [`Told`], an image that the TV did not give
    /// is not asked for again, and a helper that has ended is none to ask.
    fn go(&mut self, store: Option<&ArtworkStore>) {
        // Never beside a reading: the connection has room for one question of the shell then.
        if self.input.is_none() && self.told.asks() && !self.reading.asks_the_shell() {
            self.told.asked();
            let requests = self.requests.clone();
            let shown = async move { query::inputs(&requests).await };
            self.input = Some(of_shell(self.tv.clone(), "which input it shows", shown));
        }
        if self.image.is_some() {
            return;
        }
        let Some(helper) = self.program.helper().cloned() else {
            return;
        };
        let tv = self.tv.clone();
        // What plays comes before the list of apps.
        if let Some((session, hash)) = self.missing_art() {
            self.image = Some(Box::pin(async move {
                let image = of_helper(tv, "the artwork", async move {
                    helper.artwork(session, hash).await
                });
                match image.await {
                    Err(Unanswered::ConnectionLost) => Loaded::ConnectionLost,
                    image => Loaded::Art {
                        session,
                        hash,
                        image,
                    },
                }
            }));
            return;
        }
        let Some(store) = store else {
            self.jobs.clear();
            return;
        };
        if !helper.info().has(Capability::Images) {
            // Images that are kept are removed with their app all the same.
            self.jobs.retain(|job| matches!(job, Job::Remove(_)));
        }
        let store = store.clone();
        self.image = match self.jobs.pop_front() {
            Some(Job::Remove(package)) => Some(Box::pin(async move {
                if let Err(error) = store.remove(&package).await {
                    debug!(tv, package, %error, "the image of the app cannot be removed");
                }
                Loaded::Removed(package)
            })),
            Some(Job::Load {
                package,
                activity,
                banner,
            }) => Some(Box::pin(load(tv, helper, store, package, activity, banner))),
            None => None,
        };
    }

    /// Whether something is still done about the images of the apps on this connection.
    fn has_images_to_do(&self) -> bool {
        // An image that is being asked for may be artwork: it is done in a moment, too.
        !self.jobs.is_empty() || self.image.is_some()
    }

    /// What the helper tells of the TV at this moment.
    fn now(&self) -> Now {
        let is_coming = self.is_art_coming();
        let art = self.shown.as_ref();
        let art = art.and_then(|media| self.covers.of(media, is_coming));
        Now {
            front: self.told.front().clone(),
            input: self.told.input().map(str::to_owned),
            media: self.shown.clone(),
            art,
        }
    }

    /// What the device task told: the SHIELD's apps, and a reason for another reading.
    fn follow(&mut self, wish: &Wish) {
        if std::mem::replace(&mut self.switches, wish.switches) != wish.switches {
            self.told.switched(Instant::now().into_std());
        }
        if self.shield != wish.shield {
            self.shield = wish.shield;
            // The images are planned anew with the apps.
            self.jobs.clear();
            // Read at once when they are no longer the SHIELD's, else not at all.
            self.reading.apps = Answer::open(!wish.shield);
            self.unpublished = true;
            if let Some(helper) = self.program.helper().cloned() {
                self.ask(&helper);
            }
        }
        let is_asked = std::mem::replace(&mut self.again, wish.again) != wish.again;
        let is_used = std::mem::replace(&mut self.uses, wish.uses) != wish.uses && !self.is_told();
        if is_used {
            debug!(tv = self.tv, "the TV is on again: its lists are read again");
            // A helper that starts now does not tell this end of the standby once more.
            self.standby = false;
        } else if is_asked {
            debug!(tv = self.tv, "the lists of the TV are read again");
        }
        if is_asked || is_used {
            self.read_after_this();
        }
    }

    /// Whether a helper runs that tells when the TV is used.
    fn is_told(&self) -> bool {
        let helper = self.program.helper();
        helper.is_some_and(|helper| helper.info().has(Capability::Foreground))
    }

    /// Whether it is not clear yet that the connection bears what is done on it: the helper is being
    /// started, or without a helper the lists are read.
    fn is_unproved(&self) -> bool {
        if self.has_helper {
            self.program.is_starting()
        } else {
            self.unpublished
        }
    }

    /// Reads the lists again, once the reading that runs is done.
    fn read_after_this(&mut self) {
        if self.is_finished() && !self.unpublished {
            self.read();
        } else {
            self.another = true;
        }
    }

    /// Starts a reading: the shell is asked now, the helper now or once it runs.
    fn read(&mut self) {
        self.another = false;
        self.unpublished = true;
        // The reading takes the room of the question for the shown input, which is asked again
        // after it.
        if self.input.take().is_some() {
            self.told.unasked();
        }
        let requests = self.requests.clone();
        let shell = async move { query::inputs(&requests).await };
        let requests = self.requests.clone();
        let labels = async move { query::input_labels(&requests).await };
        self.reading = Reading {
            apps: Answer::open(!self.shield),
            inputs: Answer::Open,
            shell: Answer::Asked(of_shell(self.tv.clone(), "the inputs", shell)),
            labels: Answer::Asked(of_shell(
                self.tv.clone(),
                "what the user set for the inputs",
                labels,
            )),
        };
        if let Some(helper) = self.program.helper().cloned() {
            self.ask(&helper);
        }
    }

    /// Asks the helper what is open. Not repeated for a question it leaves open: a helper that ended
    /// answers none, and the next one is asked.
    fn ask(&mut self, helper: &Arc<Helper>) {
        if matches!(self.reading.apps, Answer::Open) {
            let asked = helper.clone();
            let apps = async move { asked.apps().await };
            self.reading.apps = Answer::Asked(of_helper(self.tv.clone(), "the apps", apps));
        }
        if matches!(self.reading.inputs, Answer::Open) {
            let asked = helper.clone();
            let inputs = async move { asked.inputs().await };
            self.reading.inputs = Answer::Asked(of_helper(self.tv.clone(), "the inputs", inputs));
        }
    }

    /// Whether nothing is asked, and nothing will be soon: an open question waits for a helper that
    /// is started, and not for one that is started again after a delay.
    fn is_finished(&self) -> bool {
        !(self.reading.is_asking() || (self.reading.is_open() && self.program.is_expected()))
    }

    /// The reading, once it is finished and has something new.
    fn finished(&mut self) -> Option<&Reading> {
        if !self.unpublished || !self.is_finished() {
            return None;
        }
        self.unpublished = false;
        if let Some(helper) = self.program.helper()
            && helper.unread() > 0
        {
            debug!(
                tv = self.tv,
                left_out = helper.unread(),
                "entries of the TV's lists have a name that is none: they are left out"
            );
        }
        Some(&self.reading)
    }

    /// The reading was published: another one follows if it was asked for.
    fn go_on(&mut self) {
        if self.another {
            self.read();
        }
    }
}

/// The answers of one reading.
#[derive(Default)]
struct Reading {
    /// The helper's apps.
    apps: Answer<Vec<helper::App>>,
    /// The helper's inputs.
    inputs: Answer<Vec<helper::TvInput>>,
    /// The shell's inputs.
    shell: Answer<query::Inputs>,
    /// The user's labels of the inputs.
    labels: Answer<query::InputLabels>,
}

impl Reading {
    /// Whether the TV is asked something.
    fn is_asking(&self) -> bool {
        matches!(self.apps, Answer::Asked(_))
            || matches!(self.inputs, Answer::Asked(_))
            || matches!(self.shell, Answer::Asked(_))
            || matches!(self.labels, Answer::Asked(_))
    }

    /// Whether the shell is asked something.
    fn asks_the_shell(&self) -> bool {
        matches!(self.shell, Answer::Asked(_)) || matches!(self.labels, Answer::Asked(_))
    }

    /// Whether a question waits for the helper.
    fn is_open(&self) -> bool {
        matches!(self.apps, Answer::Open) || matches!(self.inputs, Answer::Open)
    }

    /// The helper ended: what it was asked is asked of the next one.
    fn ask_later(&mut self) {
        self.apps.ask_later();
        self.inputs.ask_later();
    }

    /// The lists after this reading of the ones there are.
    fn after(&self, lists: &Lists) -> Lists {
        let inputs = InputAnswers {
            helper: self.inputs.told().map(Vec::as_slice),
            shell: self.shell.told(),
            labels: self.labels.told(),
        };
        lists.after(&inputs, self.apps.told().map(Vec::as_slice))
    }
}

/// A question to the TV that runs.
type Question<T> = Pin<Box<dyn Future<Output = Result<T, Unanswered>> + Send>>;

/// Why a question has no answer.
enum Unanswered {
    /// The helper ended before it answered.
    HelperEnded,
    /// The connection ended.
    ConnectionLost,
    /// The TV did not answer, or not in a form that is known.
    Failed,
}

/// A question of a reading, with its answer once there is one.
enum Answer<T> {
    /// Not asked: it waits for the helper.
    Open,
    /// Asked.
    Asked(Question<T>),
    /// Answered.
    Told(T),
    /// Not asked in this reading, or it failed.
    Missing,
}

/// [`Answer::Missing`]: nothing is asked before a reading.
impl<T> Default for Answer<T> {
    fn default() -> Self {
        Self::Missing
    }
}

impl<T> Answer<T> {
    /// A question for the helper, if it is `wanted`.
    fn open(wanted: bool) -> Self {
        if wanted { Self::Open } else { Self::Missing }
    }

    fn told(&self) -> Option<&T> {
        match self {
            Self::Told(answer) => Some(answer),
            _ => None,
        }
    }

    fn ask_later(&mut self) {
        if matches!(self, Self::Asked(_)) {
            *self = Self::Open;
        }
    }

    /// Waits for the answer and keeps it; forever if nothing is asked. Cancel-safe.
    async fn next(&mut self) -> Step {
        let Self::Asked(question) = self else {
            return std::future::pending().await;
        };
        let (answer, step) = match question.await {
            Ok(answer) => (Self::Told(answer), Step::Answered),
            Err(Unanswered::HelperEnded) => (Self::Open, Step::Answered),
            Err(Unanswered::Failed) => (Self::Missing, Step::Answered),
            Err(Unanswered::ConnectionLost) => (Self::Missing, Step::ConnectionLost),
        };
        *self = answer;
        step
    }
}

/// Waits for the answer to the request to watch; forever without one.
async fn watched(watching: &mut Option<Question<()>>) -> Result<(), Unanswered> {
    let Some(question) = watching else {
        return std::future::pending().await;
    };
    let answer = question.await;
    *watching = None;
    answer
}

/// Waits for the answer about the shown input; forever while it is not asked.
async fn answered(
    input: &mut Option<Question<query::Inputs>>,
) -> Result<query::Inputs, Unanswered> {
    match input {
        Some(question) => question.await,
        None => std::future::pending().await,
    }
}

/// Waits for the image that is asked for; forever without one.
async fn loaded(image: &mut Option<Loading>) -> Loaded {
    match image {
        Some(loading) => loading.await,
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

/// Loads the image of the app `package` from the helper and keeps it in `store` under the package:
/// its banner, or its icon if it has none (design D9). An image that is kept already is not asked
/// for: one image per app is written once.
async fn load(
    tv: String,
    helper: Arc<Helper>,
    store: ArtworkStore,
    package: String,
    activity: String,
    banner: bool,
) -> Loaded {
    if store.cached(&package).await.is_some() {
        return Loaded::App(package, AppLoaded::Kept);
    }
    let kind = if banner {
        AppImage::Banner
    } else {
        AppImage::Icon
    };
    let image = match helper.image(&package, Some(&activity), kind).await {
        Ok(image) => image,
        Err(error) => {
            let loaded = match (error.kind(), &error) {
                (HelperErrorKind::Connection, _) => return Loaded::ConnectionLost,
                (HelperErrorKind::Request, HelperError::Request(RequestError::Busy)) => {
                    AppLoaded::Later
                }
                // Too large, or the app has none.
                (HelperErrorKind::Request, _) => {
                    debug!(tv, package, banner, %error, "the TV gave no image of the app");
                    AppLoaded::None
                }
                // The program tells its end itself: the keeper decides whether the next one is asked.
                _ => {
                    return Loaded::Ended(Job::Load {
                        package,
                        activity,
                        banner,
                    });
                }
            };
            return Loaded::App(package, loaded);
        }
    };
    let size = image.bytes.len();
    let source = ArtworkSource::from(image.bytes).with_key(package.as_str());
    let loaded = match store.keep(source).await {
        Ok(_) => {
            debug!(tv, package, banner, size, "the image of the app is kept");
            AppLoaded::Kept
        }
        Err(ArtworkError::Storage(_)) => AppLoaded::Full,
        Err(error) => {
            debug!(tv, package, %error, "the image of the app cannot be kept");
            AppLoaded::None
        }
    };
    Loaded::App(package, loaded)
}

/// A question to the helper: `what` names it in the log. The crate gives it 30 s.
fn of_helper<T: 'static>(
    tv: String,
    what: &'static str,
    question: impl Future<Output = Result<T, HelperError>> + Send + 'static,
) -> Question<T> {
    Box::pin(async move {
        question.await.map_err(|error| match error.kind() {
            HelperErrorKind::Connection => Unanswered::ConnectionLost,
            HelperErrorKind::Request => {
                debug!(tv, %error, "the helper program did not tell {what}");
                Unanswered::Failed
            }
            // The program tells its end itself.
            _ => Unanswered::HelperEnded,
        })
    })
}

/// A question to the TV's shell, as [`of_helper`]. The crate gives it 10 s.
fn of_shell<T: 'static>(
    tv: String,
    what: &'static str,
    question: impl Future<Output = Result<T, QueryError>> + Send + 'static,
) -> Question<T> {
    Box::pin(async move {
        question.await.map_err(|error| {
            if let QueryError::Client(lost) = &error
                && lost.kind().ends_connection()
            {
                return Unanswered::ConnectionLost;
            }
            debug!(tv, %error, "the TV's shell did not tell {what}");
            Unanswered::Failed
        })
    })
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::fs;
    use std::sync::atomic::{AtomicU32, Ordering};

    use super::*;

    /// The directory of a TV, not made yet, in one of its own.
    fn dir() -> PathBuf {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let name = format!(
            "intg-androidtv-adb-keeper-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        );
        std::env::temp_dir().join(name)
    }

    /// The registry deletes the directory while the lists are written: whichever is last, it is gone.
    #[test]
    fn a_write_that_adb_was_removed_under_leaves_no_directory() {
        let dir = dir();
        let lists = Lists::default();
        write(&dir, &lists, || true).expect("written");
        assert!(dir.join(file::FILE_NAME).exists());

        // ADB goes, and the job of the registry is done, after the first look: the write brings the
        // directory back, and looks again.
        file::remove(&dir).expect("deleted by the registry");
        let looks = Cell::new(0);
        let has_adb = || {
            looks.set(looks.get() + 1);
            assert_eq!(dir.exists(), looks.get() == 2);
            looks.get() == 1
        };
        write(&dir, &lists, has_adb).expect("no failure");
        assert_eq!(looks.get(), 2);
        assert!(!dir.exists());

        // ADB went before: nothing is written, not even for a moment.
        let has_adb = || {
            assert!(!dir.exists(), "it looks before the write");
            false
        };
        write(&dir, &lists, has_adb).expect("no failure");
        assert!(!dir.exists());

        // A write that fails is told.
        fs::write(&dir, "in the way").expect("written");
        assert!(write(&dir, &lists, || true).is_err());
        fs::remove_file(&dir).expect("deleted");
    }
}
