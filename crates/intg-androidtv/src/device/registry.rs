//! The tasks of all configured TVs (design D12 of the change device-connection).
//!
//! [`Devices`] follows the changes of the configured TVs: a TV that is added gets a device of
//! the SDK, its entities through the [`DeviceHooks`], and a task; a TV that changes passes its
//! new record to its task; a TV that is removed has its task ended, its connections closed and
//! its device removed. A task that ends by a panic is started again with a fresh machine, at
//! most [`RESTARTS`] times in [`RESTART_WINDOW`]; after that the TV is left unreachable until
//! its record changes or the driver starts again. [`Devices::stop`] ends every task.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use std::collections::{HashMap, VecDeque};
use std::time::Duration;

use tokio::sync::{oneshot, watch};
use tokio::task::{AbortHandle, JoinError, JoinHandle, JoinSet};
use tokio::time::Instant;
use tracing::{debug, error, info, warn};
use ucr_integration::config::DeviceChange;
use ucr_integration::{DeviceConnection, DeviceHandle, IntegrationHandle};

use super::commands::{self, CommandQueues};
use super::network::Network;
use super::task::DeviceTask;
use super::view::DeviceHooks;
use crate::store::{Tv, TvStore};

/// How long the tasks may take to end, together, when the driver stops, and a task of a TV
/// that is removed. What is left then is aborted.
pub const STOP_LIMIT: Duration = Duration::from_secs(2);

/// How often a task of one TV is started again after a panic within [`RESTART_WINDOW`].
pub const RESTARTS: usize = 3;

/// The time in which [`RESTARTS`] count.
pub const RESTART_WINDOW: Duration = Duration::from_secs(10 * 60);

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
        let (stop, stopped) = oneshot::channel();
        let registry = Registry {
            integration,
            store,
            hooks,
            network,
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
    entries: HashMap<String, Entry<H::Entities>>,
    tasks: JoinSet<()>,
    /// The TV of each task, and how to abort it.
    owners: HashMap<tokio::task::Id, (String, AbortHandle)>,
}

impl<H: DeviceHooks, N: Network + Clone> Registry<H, N> {
    async fn run(mut self, mut stopped: oneshot::Receiver<()>) {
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
        debug!(tv = tv.id(), "the TV is removed");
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
        .with_profiles(self.hooks.profiles());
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
