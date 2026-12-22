//! The tasks of all configured TVs (design D12 of the change device-connection).
//!
//! [`Devices`] follows the changes of the configured TVs: a TV that is added gets a device of
//! the SDK with the TV's connection wait, its entities through the [`DeviceHooks`], and a task; a
//! TV that changes passes its new record to its task, and a changed connection wait to the SDK; a TV that is removed has its task ended, its connections closed and
//! its device removed. A task that ends by a panic is started again with a fresh machine, at
//! most [`RESTARTS`] times in [`RESTART_WINDOW`]; after that the TV is left unreachable until
//! its record changes or the driver starts again. [`Devices::stop`] ends every task.
//!
//! When the SHIELD pairing of a TV disappears (the TV is removed, its SHIELD apps are turned off,
//! or a restored backup lacks it), a job of its own asks the SHIELD to forget the pairing and
//! deletes the kept app list (design D10 of the change shield-apps). When the ADB member disappears,
//! a job of the same queue deletes the driver's file on the TV and what is kept of ADB (design D12
//! of the change adb-features). At the start, what is kept for TVs without the one or the other is
//! deleted. The artwork scope of a removed TV is cleared once its entities are removed, and so is
//! the scope of a TV whose kept list is deleted at the start.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use adb_client::helper::{self, RemoveError};
use tokio::sync::{Semaphore, oneshot, watch};
use tokio::task::{AbortHandle, JoinError, JoinHandle, JoinSet};
use tokio::time::Instant;
use tracing::{debug, error, info, warn};
use ucr_integration::artwork::ArtworkStore;
use ucr_integration::config::DeviceChange;
use ucr_integration::{DeviceConnection, DeviceHandle, IntegrationHandle};

use super::commands::{self, CommandQueues};
use super::network::{AdbConnector, Network, ShieldConnector};
use super::task::DeviceTask;
use super::view::DeviceHooks;
use crate::adb;
use crate::installed::file;
use crate::shield::keeper;
use crate::store::{Adb, ShieldPairing, Tv, TvStore};

/// How long the tasks may take to end, together, when the driver stops, and a task of a TV
/// that is removed. What is left then is aborted.
pub const STOP_LIMIT: Duration = Duration::from_secs(2);

/// How often a task of one TV is started again after a panic within [`RESTART_WINDOW`].
pub const RESTARTS: usize = 3;

/// The time in which [`RESTARTS`] count.
pub const RESTART_WINDOW: Duration = Duration::from_secs(10 * 60);

/// How long the SHIELD may take to be asked to forget a pairing that disappeared: connect, unpair
/// and close (design D10 of the change shield-apps). The kept list is deleted then in any case.
pub const UNPAIR_LIMIT: Duration = Duration::from_secs(5);

/// How long a TV may take to delete the driver's file after its ADB member disappeared: connect with
/// the old key, delete and close (design D12 of the change adb-features). What is kept of ADB is
/// deleted then in any case.
pub const ADB_REMOVAL_LIMIT: Duration = Duration::from_secs(5);

/// How many SHIELD pairings and ADB members are removed at the same time at most, together.
pub const REMOVAL_JOBS: usize = 4;

/// The registry of the device tasks. Started with [`Devices::start`], ended with
/// [`Devices::stop`].
#[derive(Debug)]
pub struct Devices {
    stop: Option<oneshot::Sender<()>>,
    run: JoinHandle<()>,
}

impl Devices {
    /// Starts to follow the configured TVs of `store`: the TVs stored now first, then every
    /// change. The registry is the one follower of the store that adds and removes devices.
    #[must_use]
    pub fn start<H: DeviceHooks, N: Network + Clone>(
        integration: IntegrationHandle,
        store: TvStore,
        hooks: H,
        network: N,
    ) -> Self {
        Self::start_with_data_dir(integration, store, hooks, network, None)
    }

    /// As [`start`](Self::start), with the driver's data directory, where the keepers of the
    /// SHIELDs' lists keep them (design D4, D10 of the change shield-apps). Without one, nothing
    /// is kept and nothing is deleted there.
    #[must_use]
    pub fn start_with_data_dir<H: DeviceHooks, N: Network + Clone>(
        integration: IntegrationHandle,
        store: TvStore,
        hooks: H,
        network: N,
        data_dir: Option<PathBuf>,
    ) -> Self {
        let (stop, stopped) = oneshot::channel();
        let registry = Registry {
            integration,
            store,
            hooks,
            network,
            data_dir,
            removals: Arc::new(Semaphore::new(REMOVAL_JOBS)),
            entries: HashMap::new(),
            tasks: JoinSet::new(),
            owners: HashMap::new(),
        };
        let run = tokio::spawn(registry.run(stopped));
        Self {
            stop: Some(stop),
            run,
        }
    }

    /// Ends every task: their connections are closed. Waits at most [`STOP_LIMIT`] for them and
    /// aborts what is left. The devices stay with the SDK.
    pub async fn stop(mut self) {
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }
        // The registry bounds its own wait; the margin is for the abort.
        let margin = Duration::from_millis(500);
        if tokio::time::timeout(STOP_LIMIT + margin, &mut self.run)
            .await
            .is_err()
        {
            warn!("the registry of the TVs did not end in time: aborted");
            self.run.abort();
        }
    }
}

impl Drop for Devices {
    fn drop(&mut self) {
        // Stopping is `stop`; dropping without it still ends the tasks.
        self.run.abort();
    }
}

/// One TV of the registry.
struct Entry<E> {
    device: DeviceHandle,
    /// What the hooks keep for the TV.
    entities: E,
    /// The record, as the task was told last.
    tv: Tv,
    /// The record for the task; dropping it ends the task.
    target: watch::Sender<Tv>,
    queues: CommandQueues,
    /// The running task; `None` after too many panics.
    task: Option<tokio::task::Id>,
    /// When the task was started again after a panic.
    restarts: VecDeque<Instant>,
}

struct Registry<H: DeviceHooks, N: Network + Clone> {
    integration: IntegrationHandle,
    store: TvStore,
    hooks: H,
    network: N,
    data_dir: Option<PathBuf>,
    /// The jobs that remove a SHIELD pairing or an ADB member, at most [`REMOVAL_JOBS`] at a time.
    removals: Arc<Semaphore>,
    entries: HashMap<String, Entry<H::Entities>>,
    tasks: JoinSet<()>,
    /// The TV of each task, and how to abort it.
    owners: HashMap<tokio::task::Id, (String, AbortHandle)>,
}

impl<H: DeviceHooks, N: Network + Clone> Registry<H, N> {
    async fn run(mut self, mut stopped: oneshot::Receiver<()>) {
        // Before any TV is added: no entity shows an image of the scopes it clears.
        remove_unpaired_lists(&self.store, self.data_dir.clone(), &self.integration).await;
        remove_adb_leftovers(&self.store, self.data_dir.clone(), &self.integration).await;
        let mut changes = self.store.changes();
        let mut following = true;
        loop {
            tokio::select! {
                biased;
                _ = &mut stopped => break,
                change = changes.next(), if following => match change {
                    Some(DeviceChange::Added(tv)) => self.added(tv).await,
                    Some(DeviceChange::Updated { old, new }) => self.updated(&old, new).await,
                    Some(DeviceChange::Removed(tv)) => self.removed(&tv).await,
                    Some(_) => {}
                    // The store is gone: the TVs stay as they are until the driver stops.
                    None => following = false,
                },
                Some(joined) = self.tasks.join_next_with_id(), if !self.tasks.is_empty() => {
                    self.ended(joined).await;
                }
            }
        }
        self.stop_all().await;
    }

    async fn added(&mut self, tv: Tv) {
        let id = tv.id().to_owned();
        if self.entries.contains_key(&id) {
            return;
        }
        let device = match self.integration.add_device(&id).await {
            Ok(device) => device,
            Err(failed) => {
                error!(tv = %id, error = %failed, "the TV cannot be added to the driver");
                return;
            }
        };
        // Before the task starts, and so before the device reports a connection: no command of
        // the TV waits by the builder's value (design D1 of the change connect-wait).
        set_connect_wait(&device, &tv).await;
        let (commands, queues) = commands::channel();
        let entities = self.hooks.added(&device, &tv, commands).await;
        let (target, _) = watch::channel(tv.clone());
        let mut entry = Entry {
            device,
            entities,
            tv,
            target,
            queues,
            task: None,
            restarts: VecDeque::new(),
        };
        self.spawn(&mut entry);
        debug!(tv = %id, "the TV is added");
        self.entries.insert(id, entry);
    }

    async fn updated(&mut self, old: &Tv, new: Tv) {
        let Some(entry) = self.entries.get_mut(new.id()) else {
            return;
        };
        if new.options().connect_wait_ms() != old.options().connect_wait_ms() {
            set_connect_wait(&entry.device, &new).await;
        }
        entry.tv = new.clone();
        entry.target.send_replace(new.clone());
        self.hooks
            .updated(&mut entry.entities, &entry.device, old, &new)
            .await;
        if entry.task.is_none() {
            // Left after too many panics: the changed record gets a task again.
            info!(tv = new.id(), "the TV changed: its task is started again");
            entry.restarts.clear();
            self.spawn_for(new.id());
        }
        if old.shield().is_some() && new.shield().is_none() {
            // The task stops the keeper of the list with the record.
            self.forget_shield(old);
        }
        if old.adb().is_some() && new.adb().is_none() {
            // The task closes its ADB connection with the record.
            info!(tv = new.id(), "ADB of the TV is turned off");
            self.forget_adb(old);
        }
    }

    async fn removed(&mut self, tv: &Tv) {
        let Some(entry) = self.entries.remove(tv.id()) else {
            return;
        };
        let Entry {
            device,
            entities,
            target,
            task,
            ..
        } = entry;
        // The task ends with its connections.
        drop(target);
        if let Some(task) = task {
            self.wait_for(task).await;
        }
        if let Err(failed) = device.remove().await {
            debug!(tv = tv.id(), error = %failed, "the device cannot be removed");
        }
        self.hooks.removed(entities, &device, tv).await;
        // The entities are gone: no Remote is shown an image of the scope anymore.
        clear_artwork(&self.integration, tv.id()).await;
        if tv.shield().is_some() {
            self.forget_shield(tv);
        }
        if tv.adb().is_some() {
            self.forget_adb(tv);
        }
        debug!(tv = tv.id(), "the TV is removed");
    }

    /// Asks the SHIELD of the TV to forget the pairing of its apps, within [`UNPAIR_LIMIT`], and
    /// deletes the kept list whatever the result, in a job of its own (design D10 of the change
    /// shield-apps).
    fn forget_shield(&self, tv: &Tv) {
        let id = tv.id().to_owned();
        let pairing = tv.shield().cloned();
        let address = tv.address().to_owned();
        let connector = self.network.shield().clone();
        let dir = self
            .data_dir
            .as_deref()
            .and_then(|data_dir| keeper::dir_of(data_dir, &id));
        let jobs = self.removals.clone();
        tokio::spawn(async move {
            // The semaphore is never closed.
            let _job = jobs.acquire_owned().await;
            if let Some(pairing) = pairing
                && !address.is_empty()
            {
                let unpaired =
                    tokio::time::timeout(UNPAIR_LIMIT, unpair(connector, address, pairing)).await;
                match unpaired {
                    Ok(Ok(())) => debug!(tv = id, "the SHIELD was asked to forget the pairing"),
                    Ok(Err(failed)) => {
                        debug!(tv = id, error = %failed, "the SHIELD pairing was not removed on the SHIELD");
                    }
                    Err(_) => debug!(tv = id, "the SHIELD did not take the removal in time"),
                }
            }
            if let Some(dir) = dir {
                remove_list(&id, dir).await;
            }
        });
    }

    /// Deletes what belongs to the ADB member of `tv`, which the stored TV no longer has, in a job
    /// of its own (design D12 of the change adb-features): the driver's file on the TV, with the old
    /// key and within [`ADB_REMOVAL_LIMIT`], and whatever the TV did, the TV's directory of ADB and
    /// the kept images of the apps in its list. A TV that got ADB again meanwhile keeps everything:
    /// it belongs to the new member.
    fn forget_adb(&self, tv: &Tv) {
        let Some(member) = tv.adb().cloned() else {
            return;
        };
        let id = tv.id().to_owned();
        let address = tv.address().to_owned();
        let connector = self.network.adb().clone();
        let dir = self
            .data_dir
            .as_deref()
            .and_then(|data_dir| adb::dir_of(data_dir, &id));
        let store = self.store.clone();
        let artwork = self.integration.artwork();
        let jobs = self.removals.clone();
        tokio::spawn(async move {
            // The semaphore is never closed.
            let _job = jobs.acquire_owned().await;
            let has_adb_again = || store.get(&id).is_some_and(|tv| tv.adb().is_some());
            if has_adb_again() {
                debug!(tv = id, "the TV has ADB again: nothing of it is removed");
                return;
            }
            if !address.is_empty() {
                let removed = remove_helper(connector, address, &member);
                match tokio::time::timeout(ADB_REMOVAL_LIMIT, removed).await {
                    Ok(Ok(())) => debug!(tv = id, "the driver's file on the TV is deleted"),
                    Ok(Err(failed)) => {
                        debug!(tv = id, error = %failed, "the driver's file on the TV was not deleted");
                    }
                    Err(_) => debug!(tv = id, "the TV did not delete the driver's file in time"),
                }
            }
            if has_adb_again() {
                return;
            }
            let Some(dir) = dir else {
                return;
            };
            // The SHIELD's banners are kept under the same keys; they go with its pairing.
            let shield = store.get(&id).is_some_and(|tv| tv.shield().is_some());
            if !shield {
                remove_images(&artwork.scoped(&id), &id, dir.clone()).await;
            }
            remove_list(&id, dir).await;
        });
    }

    /// Waits at most [`STOP_LIMIT`] for the task to end, handling the others that end meanwhile;
    /// aborts it then.
    async fn wait_for(&mut self, task: tokio::task::Id) {
        let deadline = Instant::now() + STOP_LIMIT;
        loop {
            match tokio::time::timeout_at(deadline, self.tasks.join_next_with_id()).await {
                Ok(Some(joined)) => {
                    let id = match &joined {
                        Ok((id, ())) => *id,
                        Err(failed) => failed.id(),
                    };
                    if id == task {
                        self.owners.remove(&id);
                        return;
                    }
                    self.ended(joined).await;
                }
                Ok(None) => return,
                Err(_) => {
                    warn!("the task of a removed TV did not end in time: aborted");
                    self.abort(task);
                    return;
                }
            }
        }
    }

    fn abort(&mut self, task: tokio::task::Id) {
        // The task ends at its next await; the set reaps it.
        if let Some((_, handle)) = self.owners.remove(&task) {
            handle.abort();
        }
    }

    /// A task ended: started again after a panic, within the bound.
    async fn ended(&mut self, joined: Result<(tokio::task::Id, ()), JoinError>) {
        let (task, panicked) = match joined {
            Ok((task, ())) => (task, false),
            Err(failed) => (failed.id(), failed.is_panic()),
        };
        let Some((id, _)) = self.owners.remove(&task) else {
            return;
        };
        let Some(entry) = self.entries.get_mut(&id) else {
            return;
        };
        if entry.task != Some(task) {
            return;
        }
        entry.task = None;
        if !panicked {
            // The SDK removed the device or stopped.
            debug!(tv = %id, "the task of the TV ended");
            return;
        }
        let now = Instant::now();
        while entry
            .restarts
            .front()
            .is_some_and(|at| now.duration_since(*at) >= RESTART_WINDOW)
        {
            entry.restarts.pop_front();
        }
        if entry.restarts.len() < RESTARTS {
            entry.restarts.push_back(now);
            error!(tv = %id, "the task of the TV failed: it is started again");
            self.spawn_for(&id);
        } else {
            error!(
                tv = %id,
                "the task of the TV failed too often: the TV is unreachable until it is changed or the driver starts again"
            );
            let device = entry.device.clone();
            let _ = device.set_connection(DeviceConnection::Unreachable).await;
        }
    }

    fn spawn_for(&mut self, id: &str) {
        if let Some(mut entry) = self.entries.remove(id) {
            self.spawn(&mut entry);
            self.entries.insert(id.to_owned(), entry);
        }
    }

    /// Starts a task for the TV of the entry, with a fresh machine.
    fn spawn(&mut self, entry: &mut Entry<H::Entities>) {
        let task = DeviceTask::new(
            entry.device.clone(),
            entry.target.subscribe(),
            entry.queues.open(),
            self.store.clone(),
            self.network.clone(),
            self.hooks.view(&entry.entities),
        )
        .with_profiles(self.hooks.profiles())
        .with_data_dir(self.data_dir.clone())
        .with_artwork(Some(self.integration.artwork()));
        let task = match self.hooks.apps() {
            Some(apps) => task.with_apps(apps),
            None => task,
        };
        let handle = self.tasks.spawn(task.run());
        entry.task = Some(handle.id());
        self.owners
            .insert(handle.id(), (entry.tv.id().to_owned(), handle));
    }

    /// Ends every task: each closes its connections. Waits at most [`STOP_LIMIT`] and aborts
    /// what is left.
    async fn stop_all(&mut self) {
        // Dropping the records ends the tasks.
        self.entries.clear();
        let ended = async { while self.tasks.join_next().await.is_some() {} };
        if tokio::time::timeout(STOP_LIMIT, ended).await.is_err() {
            warn!(
                tasks = self.tasks.len(),
                "the tasks of the TVs did not end in time: aborted"
            );
            self.tasks.shutdown().await;
        }
    }
}

/// Deletes the kept lists of the TVs that have no SHIELD pairing (design D10 of the change
/// shield-apps), also of one whose keeper wrote while its pairing was removed, and clears the
/// artwork scopes of those TVs, which may hold banners.
async fn remove_unpaired_lists(
    store: &TvStore,
    data_dir: Option<PathBuf>,
    integration: &IntegrationHandle,
) {
    let paired = |tv: &Tv| tv.shield().is_some();
    let removed = remove_others(store, data_dir, keeper::DIR_NAME, paired).await;
    if removed.is_empty() {
        return;
    }
    debug!(
        removed = removed.len(),
        "the kept app lists of TVs without a SHIELD pairing are deleted"
    );
    for tv in removed {
        clear_artwork(integration, &tv).await;
    }
}

/// Deletes what is kept of ADB for TVs that have none (design D12 of the change adb-features): of a
/// removal the driver did not finish. The artwork scopes of those TVs, which may hold images of
/// their apps, are cleared, but for a SHIELD paired for its apps, whose banners are in it.
async fn remove_adb_leftovers(
    store: &TvStore,
    data_dir: Option<PathBuf>,
    integration: &IntegrationHandle,
) {
    let has_adb = |tv: &Tv| tv.adb().is_some();
    let removed = remove_others(store, data_dir, adb::DIR_NAME, has_adb).await;
    if removed.is_empty() {
        return;
    }
    debug!(
        removed = removed.len(),
        "what was kept of ADB for TVs without it is deleted"
    );
    for tv in removed {
        if store.get(&tv).is_none_or(|tv| tv.shield().is_none()) {
            clear_artwork(integration, &tv).await;
        }
    }
}

/// Deletes the directories in the directory `name` of `data_dir` whose TV is not stored or not one
/// that `keep` says; returns the identifiers of those TVs. Nothing without a data directory.
async fn remove_others(
    store: &TvStore,
    data_dir: Option<PathBuf>,
    name: &'static str,
    keep: impl Fn(&Tv) -> bool,
) -> Vec<String> {
    let Some(data_dir) = data_dir else {
        return Vec::new();
    };
    let kept: HashSet<String> = store
        .all()
        .iter()
        .filter(|tv| keep(tv))
        .map(|tv| tv.id().to_owned())
        .collect();
    tokio::task::spawn_blocking(move || file::remove_others(&data_dir, name, &kept))
        .await
        .unwrap_or_default()
}

/// Clears the artwork scope of the TV `tv` (design D6, D10 of the change shield-apps); what
/// cannot be removed is logged.
/// Gives the SDK the connection wait of `tv` for its device: how long a command that wakes the
/// Remote waits for the TV's connection (design D1, D7 of the change connect-wait). Always the
/// TV's own value, also the default, so that the builder's value applies to no TV.
async fn set_connect_wait(device: &DeviceHandle, tv: &Tv) {
    let millis = tv.options().connect_wait_ms();
    let wait = Duration::from_millis(u64::from(millis));
    match device.set_connect_wait(Some(wait)).await {
        Ok(()) => debug!(
            tv = tv.id(),
            wait_ms = millis,
            "the connection wait of the TV is set"
        ),
        // Only when the driver stops.
        Err(failed) => {
            debug!(tv = tv.id(), error = %failed, "the connection wait of the TV cannot be set");
        }
    }
}

async fn clear_artwork(integration: &IntegrationHandle, tv: &str) {
    if let Err(failed) = integration.artwork().scoped(tv).clear().await {
        debug!(tv, error = %failed, "the artwork of the TV cannot be removed");
    }
}

/// Connects to the SHIELD with the pairing, asks it to forget the pairing, and closes.
async fn unpair<C: ShieldConnector>(
    connector: C,
    address: String,
    pairing: ShieldPairing,
) -> Result<(), shield_remote::Error> {
    let identity = Arc::new(pairing.load()?);
    let client = connector.connect(address, identity).await?;
    let result = client.unpair().await;
    client.close().await;
    result
}

/// Connects to the TV with the key of the old member, which is not offered to it, deletes the
/// driver's file there, and closes.
async fn remove_helper<C: AdbConnector>(
    connector: C,
    address: String,
    member: &Adb,
) -> Result<(), RemoveError> {
    let key = Arc::new(member.load()?);
    let client = connector.connect(address, member.port(), key).await?;
    let result = helper::remove(&client.requests()).await;
    client.close().await;
    result
}

/// Removes the kept images of the apps in the list of the TV's directory `dir` from its artwork
/// scope (design D9, D12 of the change adb-features); what cannot be removed is logged.
async fn remove_images(artwork: &ArtworkStore, tv: &str, dir: PathBuf) {
    let list = tokio::task::spawn_blocking(move || file::load(&dir)).await;
    let Ok((Some(list), _)) = list else {
        return;
    };
    for app in list.apps() {
        if let Err(failed) = artwork.remove(&app.package).await {
            debug!(tv, package = app.package, error = %failed, "the image cannot be removed");
        }
    }
}

/// Deletes the kept list of the TV; what cannot be deleted is logged.
async fn remove_list(tv: &str, dir: PathBuf) {
    let removed = tokio::task::spawn_blocking(move || file::remove(&dir)).await;
    match removed {
        Ok(Ok(())) => {}
        Ok(Err(failed)) => debug!(tv, error = %failed, "the kept app list cannot be deleted"),
        Err(_) => debug!(tv, "the kept app list was not deleted"),
    }
}
