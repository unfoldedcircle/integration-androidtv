//! The seam between the connections of a TV and its entities (design D12 and D13 of the change
//! device-connection, design D11 of the change media-player).
//!
//! The registry asks the [`DeviceHooks`] to add, update and remove the entities of a TV when the
//! configured TVs change, keeps what they return for each TV, and gives each TV's task the
//! [`TvView`] the hooks make from it. The task tells the view, in order, what the
//! connection learns: a session is ready, the TV reported a change, the session ended, or it was
//! closed because nobody uses the TV; and what Google Cast reports, or that it was lost. What a
//! Remote sees when it subscribes is the SDK's: it keeps the attributes of the entities.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use std::future::Future;
use std::sync::Arc;

use google_cast::api::CastState;
use ucr_integration::DeviceHandle;

use super::commands::DeviceCommands;
use super::machine::{Report, TvInfo};
use crate::adb::front::Now;
use crate::adb::sources::Lists;
use crate::apps::Apps;
use crate::installed::list::InstalledApps;
use crate::profiles::Profiles;
use crate::store::Tv;

/// What the connection of one TV tells its entities, called by the TV's task in the order it
/// happens.
///
/// The calls are synchronous and must not wait: the task executes the connection's decisions
/// one after the other, and a view that waits holds them all. A view that has to send updates
/// to the SDK hands them to a task of its own, in order (ADR 0003 item 6: the reducer of the
/// reports has no I/O).
pub trait TvView: Send + 'static {
    /// A session is ready: what the TV told about itself. The reports of its state follow; the
    /// first one carries everything the TV reported while the session started.
    fn connected(&mut self, info: &TvInfo);

    /// The ready session reported a change: only the fields that changed are set.
    fn report(&mut self, report: &Report);

    /// The session ended while the TV is used; the task connects again. What the SDK shows
    /// meanwhile follows from the device's connection.
    fn ended(&mut self);

    /// The session was closed because nobody uses the TV anymore, or the task ends.
    fn released(&mut self);

    /// The Google Cast session reported a snapshot: the receiver and the media status, each
    /// complete (design D2 of the change cast-media-info). Nothing by default.
    fn cast(&mut self, state: &CastState) {
        let _ = state;
    }

    /// Google Cast ended and is not re-opened at once: what it showed is cleared (design D10 of
    /// the change cast-media-info). Nothing by default.
    fn cast_lost(&mut self) {}

    /// The TV rejected a push-to-talk session on the ready session: later sessions on it use the
    /// search key (design D2 of the change voice-assistant). Nothing by default.
    fn push_to_talk_rejected(&mut self) {}

    /// The source list of a SHIELD paired for its apps changed (design D4 of the change
    /// shield-apps): what the keeper published, also the kept list at the task's start. Empty
    /// when no list was read yet, and when the TV is no longer paired for the SHIELD's apps: the
    /// built-in apps apply then. Nothing by default.
    fn shield_apps(&mut self, apps: &Arc<InstalledApps>) {
        let _ = apps;
    }

    /// What ADB told of the TV's inputs and apps changed (design D3 of the change adb-features):
    /// what the keeper published, also the kept lists at the task's start. Empty when nothing was
    /// read yet, and when the TV no longer has ADB; without apps on a SHIELD paired for its apps.
    /// Nothing by default. [`Lists`] prints names, which are not for the log.
    fn adb_lists(&mut self, lists: &Arc<Lists>) {
        let _ = lists;
    }

    /// What the helper program tells of the TV at this moment changed (design D7, D8 of the change
    /// adb-features): the app in front, the input the TV shows, and what the app plays. Empty while
    /// no helper runs, and when the TV no longer has ADB. Nothing by default. The titles in it
    /// are not for the log.
    fn adb_now(&mut self, now: &Arc<Now>) {
        let _ = now;
    }
}

/// What the registry asks of the entities of the TVs. One value serves every TV; what belongs to
/// one TV is its [`Entities`](Self::Entities), which the registry keeps with the TV, so that no
/// map behind a lock is needed (ADR 0002).
///
/// Each call may wait, for example to add entities to the SDK, and logs its own failures: the
/// registry goes on with the TV in any case.
pub trait DeviceHooks: Send + Sync + 'static {
    /// The view the task of a TV reports to.
    type View: TvView;

    /// What the hooks keep for one TV: its entities and what they share with its view.
    type Entities: Send + 'static;

    /// A TV was configured, or found at the start: add its entities to `device`. `commands`
    /// sends their commands to the TV's task, also after the task was started again.
    fn added(
        &self,
        device: &DeviceHandle,
        tv: &Tv,
        commands: DeviceCommands,
    ) -> impl Future<Output = Self::Entities> + Send;

    /// The stored TV changed, for example its name, an option, or its manufacturer and model.
    fn updated(
        &self,
        entities: &mut Self::Entities,
        device: &DeviceHandle,
        old: &Tv,
        new: &Tv,
    ) -> impl Future<Output = ()> + Send;

    /// The TV was removed. Its task has ended, and its device and the entities of the device
    /// were removed from the SDK.
    fn removed(
        &self,
        entities: Self::Entities,
        device: &DeviceHandle,
        tv: &Tv,
    ) -> impl Future<Output = ()> + Send;

    /// A view for a task of the TV that starts. A task started again after a failure gets a new
    /// one.
    fn view(&self, entities: &Self::Entities) -> Self::View;

    /// The device profiles, for the settle time of each connection (design D11 of the change
    /// voice-assistant); the built-in default by default.
    fn profiles(&self) -> Arc<Profiles> {
        Arc::new(Profiles::built_in())
    }

    /// The app tables, which say for the keeper of ADB which app is a home screen or a screensaver
    /// (design D7 of the change adb-features); `None` for the built-in ones, by default.
    fn apps(&self) -> Option<Arc<Apps>> {
        None
    }
}

/// Hooks that add no entity: the driver connects to no TV, because no Remote can use one.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoEntities;

/// A view that shows nothing.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoView;

impl TvView for NoView {
    fn connected(&mut self, _: &TvInfo) {}

    fn report(&mut self, _: &Report) {}

    fn ended(&mut self) {}

    fn released(&mut self) {}
}

impl DeviceHooks for NoEntities {
    type View = NoView;
    type Entities = ();

    async fn added(&self, _: &DeviceHandle, _: &Tv, _: DeviceCommands) {}

    async fn updated(&self, (): &mut (), _: &DeviceHandle, _: &Tv, _: &Tv) {}

    async fn removed(&self, (): (), _: &DeviceHandle, _: &Tv) {}

    fn view(&self, (): &()) -> NoView {
        NoView
    }
}
