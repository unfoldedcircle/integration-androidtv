//! The task of one TV (ADR 0003 item 3, ADR 0009; design D10 of the change device-connection,
//! design D7 of the change media-player).
//!
//! The task owns the [`Machine`] of the TV, the [`Sequencer`] of its commands and every resource
//! of its I/O. It turns what happens into [`Event`]s, hands them to the machine with the current
//! time, and executes the [`Effect`]s the machine returns, in order, before it takes the next
//! input. It decides nothing itself: connecting, the SDK's view and whether a step can be sent
//! are the machine's; the order and timing of the steps are the sequencer's.
//!
//! Its inputs: the stored TV, `wanted` and `woken`, the remote session, Google Cast (design D2 of
//! the change cast-media-info) and the SHIELD's app service with what the [`Keeper`] of its list
//! publishes (design D2, D4 of the change shield-apps), ADB with what the keeper of its lists
//! publishes (design D2, D3 of the change adb-features), the lookups, the commands and their
//! results, abandoned replies, the guard of the open voice session, and the deadlines. It ends
//! when the registry closes the stored TV's channel or the SDK stops. It keeps the open voice
//! session (design D5 of the change voice-assistant) and ends it when its [`VoiceLink`] is
//! dropped, before another start and before a close on purpose.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use std::cmp::Ordering;
use std::collections::hash_map::RandomState;
use std::collections::{HashMap, VecDeque};
use std::future::Future;
use std::hash::BuildHasher;
use std::net::IpAddr;
use std::path::PathBuf;
use std::pin::{Pin, pin};
use std::sync::{Arc, OnceLock};
use std::task::{Context, Poll, Waker};
use std::time::Duration;

use adb_client::launch::{self, Category, Launched};
use adb_client::query::{Product, QueryError};
use androidtv_remote::keycode::Direction;
use androidtv_remote::session::{Event as TvEvent, Options, State, VoiceEvent};
use androidtv_remote::{Error, ErrorKind, Identity};
use google_cast::api::{CastConnector, CastSession, CastState};
use tokio::sync::{broadcast, oneshot, watch};
use tokio::task::{AbortHandle, JoinSet};
use tokio::time::Instant;
use tracing::{debug, error, info, warn};
use ucr_integration::artwork::ArtworkStore;
use ucr_integration::{DeviceConnection, DeviceHandle, Wanted};

use super::commands::{
    AdbCommand, Command, CommandError, CommandReceiver, LinkEnds, Queued, Run, Step, Ticket,
    VoiceAudio, VoiceEnd, VoiceLink,
};
use super::machine::{
    ADB_SHORT_LOGGED, AdbTarget, CommandId, Effect, Event, Fingerprint, Generation, Link, Machine,
    Notice, Present, Reason, Reconnect, Rejection, Report, Route, Store, Target,
};
use super::network::{AdbConnector, Connection, Network, ShieldConnector, TvRequests, TvSession};
use super::retry;
use super::sequencer::{self, Payload, ReplyId, Sequencer, StepId};
use super::view::TvView;
use crate::adb::front::Now;
use crate::adb::sources::Lists;
use crate::adb::{self, keeper::Keeper as AdbKeeper, shell};
use crate::apps::Apps;
use crate::entities::cast::{self, CastRequest};
use crate::installed::list::InstalledApps;
use crate::profiles::Profiles;
use crate::shield::keeper::{self, Keeper};
use crate::shield::reports::Report as AppReport;
use crate::store::{Adb, DeviceInfo, ShieldPairing, StoredIdentity, Tv, TvStore};

/// How long a write into the stored TV may take. A write that fails or takes longer is logged;
/// the machine keeps its value and the next change writes again.
pub const STORE_LIMIT: Duration = Duration::from_secs(5);

/// How long the ends of the long presses may take to be sent before the task closes a session on
/// purpose (ADR 0009 item 4); the session is closed then anyway.
pub const RELEASE_LIMIT: Duration = Duration::from_secs(1);

/// How long one Google Cast command may take before it is answered "server error" (design D4 of
/// the change cast-media-info): below the SDK's command limit of 10 s, so that a Remote gets this
/// answer and not the SDK's.
pub const CAST_COMMAND_LIMIT: Duration = Duration::from_secs(5);

/// How long the launch of a SHIELD app may take before it is answered "timeout" (design D5 of
/// the change shield-apps): below the SDK's command limit of 10 s, as [`CAST_COMMAND_LIMIT`].
pub const SHIELD_COMMAND_LIMIT: Duration = Duration::from_secs(5);

/// How long one ADB command may take before it is answered "timeout" (design D6 of the change
/// adb-features): below the SDK's command limit of 10 s, as [`CAST_COMMAND_LIMIT`].
pub const ADB_COMMAND_LIMIT: Duration = Duration::from_secs(5);

/// The identities the task remembers, to tell the store which one an attempt used: the current
/// one and the one before.
const KNOWN_IDENTITIES: usize = 2;

/// The session of the Google Cast connector of a network.
type CastOf<N> = <<N as Network>::Cast as CastConnector>::Session;

/// The task of one TV. Build it with [`DeviceTask::new`] and [`run`](DeviceTask::run) it.
pub struct DeviceTask<N: Network, V: TvView> {
    /// The TV's identifier, for the log and the store.
    id: String,
    device: DeviceHandle,
    store: TvStore,
    network: N,
    view: V,
    target: watch::Receiver<Tv>,
    commands: CommandReceiver,
    jitter: Box<dyn FnMut() -> f64 + Send>,
    profiles: Arc<Profiles>,
    apps: Option<Arc<Apps>>,
    data_dir: Option<PathBuf>,
    artwork: Option<ArtworkStore>,
}

impl<N: Network, V: TvView> std::fmt::Debug for DeviceTask<N, V> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DeviceTask")
            .field("id", &self.id)
            .finish_non_exhaustive()
    }
}

impl<N: Network, V: TvView> DeviceTask<N, V> {
    /// A task for the TV in `target`, on the SDK's `device`. It writes into `store`, connects
    /// through `network`, reports to `view`, and takes the commands of `commands`. The
    /// registry ends it by dropping the sender of `target`.
    #[must_use]
    pub fn new(
        device: DeviceHandle,
        target: watch::Receiver<Tv>,
        commands: CommandReceiver,
        store: TvStore,
        network: N,
        view: V,
    ) -> Self {
        let id = target.borrow().id().to_owned();
        Self {
            id,
            device,
            store,
            network,
            view,
            target,
            commands,
            jitter: Box::new(retry::jitter),
            profiles: Arc::new(Profiles::built_in()),
            apps: None,
            data_dir: None,
            artwork: None,
        }
    }

    /// The same task with the driver's data directory, where the keeper of a SHIELD's list keeps
    /// it (design D4 of the change shield-apps), and the keeper of ADB's lists those (design D5 of
    /// the change adb-features); without one, no list is kept across restarts.
    #[must_use]
    pub fn with_data_dir(mut self, data_dir: Option<PathBuf>) -> Self {
        self.data_dir = data_dir;
        self
    }

    /// The same task with the driver's artwork store, where the keeper of a SHIELD's list keeps
    /// the banners of its apps (design D6 of the change shield-apps), and the keeper of ADB the
    /// images of the TV's apps (design D9 of the change adb-features); without one, no banner and
    /// no image is loaded.
    #[must_use]
    pub fn with_artwork(mut self, artwork: Option<ArtworkStore>) -> Self {
        self.artwork = artwork;
        self
    }

    /// The same task with the app tables, by which the keeper of ADB tells a home screen and a
    /// screensaver from an app (design D7 of the change adb-features); the built-in ones by
    /// default.
    #[must_use]
    pub fn with_apps(mut self, apps: Arc<Apps>) -> Self {
        self.apps = Some(apps);
        self
    }

    /// The same task with the device profiles, whose settle time each connection takes (design
    /// D11 of the change voice-assistant); the built-in default by default.
    #[must_use]
    pub fn with_profiles(mut self, profiles: Arc<Profiles>) -> Self {
        self.profiles = profiles;
        self
    }

    /// The same task with another source of the jitter of the delays, values in `0.0..1.0`;
    /// [`retry::jitter`] by default.
    #[must_use]
    pub fn with_jitter(mut self, jitter: impl FnMut() -> f64 + Send + 'static) -> Self {
        self.jitter = Box::new(jitter);
        self
    }

    /// Runs the task until the registry ends it, the device is removed or the SDK stops.
    pub async fn run(self) {
        self.runner().run().await;
    }

    /// The task, ready to run.
    fn runner(self) -> Runner<N, V> {
        let Self {
            id,
            device,
            store,
            network,
            view,
            mut target,
            commands,
            jitter,
            profiles,
            apps,
            data_dir,
            artwork,
        } = self;
        let tv = target.borrow_and_update().clone();
        let mut identities = Identities::default();
        let first = identities.target(&tv);
        log_reconnect(&id, first.reconnect);
        let shield_dir = data_dir.as_deref().and_then(|dir| keeper::dir_of(dir, &id));
        let adb_dir = data_dir.as_deref().and_then(|dir| adb::dir_of(dir, &id));
        let changed = device.wanted();
        let woken = device.wanted();
        Runner {
            machine: Machine::new(first.clone(), jitter),
            last_target: first,
            identities,
            id,
            device,
            store,
            network,
            view,
            target,
            commands,
            commands_open: true,
            changed,
            woken,
            io: Io::default(),
            sequencer: Sequencer::new(),
            follow: Vec::new(),
            replies: HashMap::new(),
            next_reply: 0,
            pending: HashMap::new(),
            next_command: 0,
            profiles,
            voice: None,
            voice_links: HashMap::new(),
            voice_to_end: None,
            shield_dir,
            artwork,
            keeper: None,
            adb_dir,
            apps,
            adb_keeping: None,
            is_off: false,
            other_shield_noticed: false,
        }
    }
}

/// What the task learned, before it becomes an event.
enum Input<R, S, C> {
    /// The stored TV changed.
    Target,
    /// The SDK's `wanted` or `woken`.
    Use { wanted: bool, woken: bool },
    /// The attempt of this generation returned.
    Attempt(Generation, Result<Connection<R, S>, Error>),
    /// The session of this generation reported a change.
    Report(Generation),
    /// The session of this generation reported what the TV did about voice.
    Voice(Generation, VoiceEvent),
    /// The link of the open voice session finished (`true`) or was dropped without it.
    VoiceGuard(bool),
    /// The session of this generation ended.
    Ended(Generation, Error),
    /// The Google Cast attempt of this generation returned.
    CastAttempt(Generation, Result<C, google_cast::Error>),
    /// The Google Cast session of this generation has a new snapshot.
    CastReport(Generation),
    /// The Google Cast session of this generation ended.
    CastEnded(Generation, google_cast::Error),
    /// The SHIELD attempt of this generation returned.
    ShieldAttempt(
        Generation,
        Result<shield_remote::Client, shield_remote::Error>,
    ),
    /// The SHIELD's connection of this generation reported something.
    ShieldEvent(Generation, shield_remote::Event),
    /// The SHIELD's connection of this generation lost reports: the list is read again.
    ShieldLagged(Generation),
    /// The SHIELD's connection of this generation ended.
    ShieldEnded(Generation, shield_remote::Error),
    /// The list request on the SHIELD's connection returned; a stop drops a request that runs.
    ShieldList(Result<shield_remote::AppList, shield_remote::Error>),
    /// The keeper published another list.
    ShieldApps,
    /// The ADB attempt of this generation returned.
    AdbAttempt(Generation, Result<adb_client::Client, adb_client::Error>),
    /// The ADB connection of this generation ended.
    AdbEnded(Generation, adb_client::Error),
    /// The keeper of ADB's lists published others.
    AdbLists,
    /// The keeper of ADB published what the helper tells of the TV now.
    AdbNow,
    /// The keeper of ADB ended by itself.
    AdbKeeperEnded,
    /// An identification or the search returned.
    Found(Found),
    /// A command of an entity.
    Command(Queued),
    /// A step was handed to the TV, or why not.
    Sent(StepId, Result<Done, CommandError>),
    /// Nobody waits for the reply of a run anymore.
    Abandoned(ReplyId),
    /// Something finished that needs no event: the end of the queue.
    Nothing,
    /// The machine's deadline passed.
    Tick,
    /// The sequencer's deadline passed.
    Waited,
    /// The registry ends the task, or the SDK removed the device or stopped.
    Shutdown,
}

/// The result of an identification or a search.
enum Found {
    Identified {
        generation: Generation,
        address: String,
        identifier: Option<String>,
    },
    Searched {
        generation: Generation,
        addresses: Vec<String>,
    },
}

/// A boxed attempt, dropped to abort it.
type Attempt<R, S> = Pin<Box<dyn Future<Output = Result<Connection<R, S>, Error>> + Send>>;

/// A boxed Google Cast attempt, dropped to abort it.
type CastAttempt<C> = Pin<Box<dyn Future<Output = Result<C, google_cast::Error>> + Send>>;

/// A boxed SHIELD attempt, dropped to abort it.
type ShieldAttempt =
    Pin<Box<dyn Future<Output = Result<shield_remote::Client, shield_remote::Error>> + Send>>;

/// A boxed list request on the SHIELD's connection, dropped when the connection ends.
type ShieldRead =
    Pin<Box<dyn Future<Output = Result<shield_remote::AppList, shield_remote::Error>> + Send>>;

/// The SHIELD's connection of a generation (design D2 of the change shield-apps).
struct ShieldLive {
    generation: Generation,
    /// The address it was opened to.
    address: String,
    /// Dropping it ends the connection; a stop closes it gracefully.
    client: shield_remote::Client,
    /// Its reports; `None` once the sender is gone.
    events: Option<broadcast::Receiver<shield_remote::Event>>,
}

/// A boxed ADB attempt, dropped to abort it.
type AdbAttempt =
    Pin<Box<dyn Future<Output = Result<adb_client::Client, adb_client::Error>> + Send>>;

/// The ADB connection of a generation (design D2 of the change adb-features).
struct AdbLive {
    generation: Generation,
    /// Dropping it ends the connection at once.
    client: adb_client::Client,
}

/// The Google Cast session of a generation.
struct CastLive<C> {
    generation: Generation,
    /// Shared with the command in flight on it.
    session: Arc<C>,
    state: watch::Receiver<CastState>,
    /// The snapshot the machine was told of last: what the view shows and the commands start
    /// from.
    snapshot: CastState,
}

/// The session of a generation.
struct Live<R, S> {
    generation: Generation,
    requests: R,
    state: watch::Receiver<State>,
    /// What the TV does that is not state; `None` once its sender is gone.
    events: Option<broadcast::Receiver<TvEvent>>,
    /// The last voice session the TV ended or rejected, for a link registered after the event.
    last_end: Option<(i32, VoiceEnd)>,
    /// What was reported last; `None` before the first report.
    last: Option<State>,
    /// Tells when the session has ended; dropping it closes the connection.
    session: S,
}

/// A task of a [`JoinSet`] of the task: its generation, and what it does.
struct Spawned {
    generation: Generation,
    /// The address of an identification; `None` for a search or a step.
    address: Option<String>,
    /// The step it sends; `None` for an identification or a search.
    step: Option<StepId>,
    abort: AbortHandle,
}

/// What a step that was handed to the TV did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Done {
    /// A key or a link.
    Handed,
    /// The TV was asked over ADB to show an input.
    Input,
    /// A voice start: the TV's session began.
    Voice {
        /// The link's place.
        ticket: Ticket,
        /// The TV's identifier of the session.
        session: i32,
    },
}

/// The result of a step that was sent.
type Sent = (StepId, Result<Done, CommandError>);

/// The open voice session of a connection (design D5 of the change voice-assistant).
struct OpenVoice {
    generation: Generation,
    session: i32,
    ends: LinkEnds,
}

impl OpenVoice {
    /// Tells the link how the session ended; nobody listening is fine.
    fn report(self, end: VoiceEnd) {
        let _ = self.ends.end.send(end);
    }
}

/// The I/O of the task, keyed by generation.
struct Io<R, S, C> {
    attempt: Option<(Generation, Attempt<R, S>)>,
    session: Option<Live<R, S>>,
    cast_attempt: Option<(Generation, CastAttempt<C>)>,
    cast: Option<CastLive<C>>,
    /// Why the last Google Cast attempt or session ended, for the log.
    cast_end: Option<String>,
    shield_attempt: Option<(Generation, ShieldAttempt)>,
    shield: Option<ShieldLive>,
    shield_read: Option<(Generation, ShieldRead)>,
    /// Why the last SHIELD attempt or connection ended, for the log.
    shield_end: Option<String>,
    /// The address of the last SHIELD attempt: the host the banners of its connection come
    /// from.
    shield_address: String,
    adb_attempt: Option<(Generation, AdbAttempt)>,
    adb: Option<AdbLive>,
    /// Why the last ADB attempt or connection ended, for the log.
    adb_end: Option<String>,
    lookups: JoinSet<Found>,
    looking: HashMap<tokio::task::Id, Spawned>,
    sending: JoinSet<Sent>,
    sent: HashMap<tokio::task::Id, Spawned>,
}

impl<R, S, C> Default for Io<R, S, C> {
    fn default() -> Self {
        Self {
            attempt: None,
            session: None,
            cast_attempt: None,
            cast: None,
            cast_end: None,
            shield_attempt: None,
            shield: None,
            shield_read: None,
            shield_end: None,
            shield_address: String::new(),
            adb_attempt: None,
            adb: None,
            adb_end: None,
            lookups: JoinSet::new(),
            looking: HashMap::new(),
            sending: JoinSet::new(),
            sent: HashMap::new(),
        }
    }
}

impl<R, S, C: CastSession> Io<R, S, C> {
    /// Ends every piece of I/O of the generation. A Google Cast session is closed in a task of
    /// its own, bounded by the client's close limit, so that a receiver that does not answer
    /// holds nothing (design D2 of the change cast-media-info).
    fn stop(&mut self, generation: Generation) {
        if self
            .attempt
            .as_ref()
            .is_some_and(|(current, _)| *current == generation)
        {
            self.attempt = None;
        }
        if self
            .cast_attempt
            .as_ref()
            .is_some_and(|(current, _)| *current == generation)
        {
            self.cast_attempt = None;
        }
        if self
            .cast
            .as_ref()
            .is_some_and(|live| live.generation == generation)
            && let Some(live) = self.cast.take()
        {
            close_cast(live.session);
        }
        if self
            .session
            .as_ref()
            .is_some_and(|live| live.generation == generation)
        {
            // Dropping the session closes the connection; the commands on it end below.
            self.session = None;
        }
        if self
            .shield_attempt
            .as_ref()
            .is_some_and(|(current, _)| *current == generation)
        {
            self.shield_attempt = None;
        }
        if self
            .shield_read
            .as_ref()
            .is_some_and(|(current, _)| *current == generation)
        {
            self.shield_read = None;
        }
        if self
            .shield
            .as_ref()
            .is_some_and(|live| live.generation == generation)
            && let Some(live) = self.shield.take()
        {
            // Closed gracefully in a task of its own; the crate bounds the close.
            tokio::spawn(live.client.close());
        }
        if self
            .adb_attempt
            .as_ref()
            .is_some_and(|(current, _)| *current == generation)
        {
            self.adb_attempt = None;
        }
        if self
            .adb
            .as_ref()
            .is_some_and(|live| live.generation == generation)
        {
            // ADB has no goodbye: dropping the client closes the connection at once.
            self.adb = None;
        }
        for spawned in self.looking.values().chain(self.sent.values()) {
            if spawned.generation == generation {
                spawned.abort.abort();
            }
        }
    }
}

/// The identities of the stored TV, loaded once per change.
#[derive(Default)]
struct Identities {
    /// The stored identity the target was made of.
    stored: Option<StoredIdentity>,
    /// It loaded, for the connections.
    loaded: Option<Arc<Identity>>,
    /// The identities by their fingerprint, the newest last.
    known: Vec<(Fingerprint, StoredIdentity)>,
    /// The stored SHIELD pairing the target was made of (design D2 of the change shield-apps).
    shield: Option<ShieldPairing>,
    /// It loaded, for the SHIELD's connections.
    shield_loaded: Option<Arc<shield_remote::Identity>>,
    /// The stored ADB member the target was made of (design D2 of the change adb-features).
    adb: Option<Adb>,
    /// Its key loaded, for the ADB connections.
    adb_loaded: Option<Arc<adb_client::Key>>,
}

impl Identities {
    /// What the machine needs of `tv`. Loads its identity if it is another one.
    fn target(&mut self, tv: &Tv) -> Target {
        if tv.identity() != self.stored.as_ref() {
            self.stored = tv.identity().cloned();
            self.loaded = None;
            if let Some(stored) = &self.stored {
                match stored.load() {
                    Ok(identity) => {
                        self.loaded = Some(Arc::new(identity));
                        self.known.retain(|(_, known)| known != stored);
                        self.known.push((fingerprint(stored), stored.clone()));
                        if self.known.len() > KNOWN_IDENTITIES {
                            self.known.remove(0);
                        }
                    }
                    // The error names the part that failed and never quotes the PEM text.
                    Err(failed) => error!(
                        tv = tv.id(),
                        error = %failed,
                        "the stored identity of the TV cannot be used: it has to be paired again"
                    ),
                }
            }
        }
        let identity = match (&self.stored, &self.loaded) {
            (Some(stored), Some(_)) => Some(fingerprint(stored)),
            _ => None,
        };
        let same_shield = match (tv.shield(), &self.shield) {
            (Some(new), Some(old)) => new.same_pairing(old),
            (None, None) => true,
            _ => false,
        };
        if !same_shield {
            self.shield_loaded = None;
            if let Some(pairing) = tv.shield() {
                match pairing.load() {
                    Ok(identity) => self.shield_loaded = Some(Arc::new(identity)),
                    // The error names the part that failed and never quotes the PEM text.
                    Err(failed) => error!(
                        tv = tv.id(),
                        error = %failed,
                        "the stored SHIELD pairing of the TV cannot be used: its apps have to be \
                         paired again"
                    ),
                }
            }
        }
        // The mark is the record's; the pairing is the same.
        self.shield = tv.shield().cloned();
        let shield = match (&self.shield, &self.shield_loaded) {
            (Some(pairing), Some(_)) => Some(shield_fingerprint(pairing)),
            _ => None,
        };
        let adb = self.adb_target(tv);
        Target {
            address: tv.address().to_owned(),
            identifier: tv.id().to_owned(),
            identity,
            // Google Cast follows the option "Google Cast media information" (design D2 of the
            // change cast-media-info).
            cast: tv.options().cast_media_info,
            needs_pairing: tv.needs_pairing(),
            manufacturer_known: !tv.manufacturer().is_empty(),
            // The stored support, not an option (design D2 of the change voice-by-support).
            voice: tv.supports_voice(),
            push_to_talk: tv.supports_push_to_talk(),
            shield,
            shield_needs_pairing: tv.shield().is_some_and(ShieldPairing::needs_pairing),
            adb,
            remote_service_version: tv.remote_service_version().to_owned(),
            os_version: tv.os_version().to_owned(),
            // The delays of all connections of the TV (design D1 of the change
            // reconnect-policy).
            reconnect: Reconnect::from_millis(
                tv.options().reconnect_initial_ms(),
                tv.options().reconnect_max_ms(),
                tv.options().reconnect_factor_tenths(),
            ),
        }
    }

    /// What the machine needs of the ADB member of `tv`. Loads its key if it is another one; a
    /// key that cannot be used is no ADB.
    fn adb_target(&mut self, tv: &Tv) -> Option<AdbTarget> {
        let same_key = match (tv.adb(), &self.adb) {
            (Some(new), Some(old)) => new.same_key(old),
            (new, old) => new.is_none() && old.is_none(),
        };
        if !same_key {
            self.adb_loaded = None;
            if let Some(adb) = tv.adb() {
                match adb.load() {
                    Ok(key) => self.adb_loaded = Some(Arc::new(key)),
                    // The error names what is wrong and never quotes the PEM text.
                    Err(failed) => error!(
                        tv = tv.id(),
                        error = %failed,
                        "the stored ADB key of the TV cannot be used: ADB has to be set up again"
                    ),
                }
            }
        }
        // The port, the mark and the count of setups are the record's; the key is the same.
        self.adb = tv.adb().cloned();
        let adb = self.adb.as_ref().filter(|_| self.adb_loaded.is_some())?;
        Some(AdbTarget {
            key: adb_fingerprint(adb),
            port: adb.port(),
            needs_authorisation: adb.needs_authorisation(),
            set_ups: adb.set_ups(),
        })
    }

    /// The stored ADB member whose key has this fingerprint, if it is the current one.
    fn find_adb(&self, key: Fingerprint) -> Option<&Adb> {
        self.adb.as_ref().filter(|adb| adb_fingerprint(adb) == key)
    }

    /// The stored SHIELD pairing with this fingerprint, if it is the current one.
    fn find_shield(&self, fingerprint: Fingerprint) -> Option<&ShieldPairing> {
        self.shield
            .as_ref()
            .filter(|pairing| shield_fingerprint(pairing) == fingerprint)
    }

    /// The stored identity with this fingerprint, if it is one of the last ones.
    fn find(&self, fingerprint: Fingerprint) -> Option<&StoredIdentity> {
        self.known
            .iter()
            .find(|(known, _)| *known == fingerprint)
            .map(|(_, stored)| stored)
    }
}

/// Logs the reconnection settings of a TV, when its task starts and when they change (design D7
/// of the change reconnect-policy).
fn log_reconnect(id: &str, reconnect: Reconnect) {
    debug!(
        tv = id,
        initial = ?reconnect.initial,
        max = ?reconnect.max,
        factor = f64::from(reconnect.factor_tenths) / 10.0,
        "the reconnection settings of the TV"
    );
}

/// A hash of the identity, so that the machine sees a new pairing without holding it. The keys
/// are random per process, and the value is never logged.
fn fingerprint(identity: &StoredIdentity) -> Fingerprint {
    static KEYS: OnceLock<RandomState> = OnceLock::new();
    // Serialising two strings does not fail; the bytes are only hashed.
    let bytes = serde_json::to_vec(identity).unwrap_or_default();
    Fingerprint(KEYS.get_or_init(RandomState::new).hash_one(bytes))
}

/// A hash of the SHIELD pairing without its mark, as [`fingerprint`].
fn shield_fingerprint(pairing: &ShieldPairing) -> Fingerprint {
    static KEYS: OnceLock<RandomState> = OnceLock::new();
    let mut unmarked = pairing.clone();
    unmarked.set_needs_pairing(false);
    let bytes = serde_json::to_vec(&unmarked).unwrap_or_default();
    Fingerprint(KEYS.get_or_init(RandomState::new).hash_one(bytes))
}

/// A hash of the ADB key without the port and the mark, as [`fingerprint`].
fn adb_fingerprint(adb: &Adb) -> Fingerprint {
    static KEYS: OnceLock<RandomState> = OnceLock::new();
    Fingerprint(adb.hash_key(KEYS.get_or_init(RandomState::new)))
}

/// The running task.
struct Runner<N: Network, V: TvView> {
    machine: Machine,
    /// The target the machine was given last.
    last_target: Target,
    identities: Identities,
    id: String,
    device: DeviceHandle,
    store: TvStore,
    network: N,
    view: V,
    target: watch::Receiver<Tv>,
    commands: CommandReceiver,
    /// Whether the queue of the commands can still deliver.
    commands_open: bool,
    /// Waits for a change of `wanted`.
    changed: Wanted,
    /// Waits for a wake.
    woken: Wanted,
    io: Io<N::Requests, N::Session, CastOf<N>>,
    sequencer: Sequencer,
    /// What the sequencer returned and the task has not done yet.
    follow: Vec<sequencer::Effect>,
    /// The replies of the runs the sequencer has not answered yet.
    replies: HashMap<ReplyId, oneshot::Sender<Result<(), CommandError>>>,
    next_reply: u64,
    /// The steps the machine was asked about and has not answered yet.
    pending: HashMap<CommandId, (StepId, Payload)>,
    next_command: u64,
    profiles: Arc<Profiles>,
    /// The open voice session, while its link is held.
    voice: Option<OpenVoice>,
    /// Where the links of the voice starts go that wait in the sequencer.
    voice_links: HashMap<Ticket, oneshot::Sender<VoiceLink>>,
    /// A voice session whose link was dropped without being finished: ended before anything
    /// else.
    voice_to_end: Option<(Generation, i32)>,
    /// Where the keeper keeps the SHIELD's list; `None` without a data directory.
    shield_dir: Option<PathBuf>,
    /// Where the keeper keeps the banners; `None` without the driver's artwork store.
    artwork: Option<ArtworkStore>,
    /// The keeper of the SHIELD's list and what it publishes, while the TV has a SHIELD pairing.
    keeper: Option<(Keeper, watch::Receiver<Arc<InstalledApps>>)>,
    /// Where the keeper of ADB's lists keeps them; `None` without a data directory.
    adb_dir: Option<PathBuf>,
    /// The app tables for the keeper of ADB; `None` for the built-in ones.
    apps: Option<Arc<Apps>>,
    /// The keeper of ADB's lists, while the TV has ADB.
    adb_keeping: Option<AdbKeeping>,
    /// Whether the TV was off when it last told, also on an earlier session.
    is_off: bool,
    /// Whether another certificate of the SHIELD than the paired one was logged in this run.
    other_shield_noticed: bool,
}

/// The keeper of ADB's lists (design D3 of the change adb-features), as the task sees it.
struct AdbKeeping {
    keeper: AdbKeeper,
    /// What it publishes.
    lists: watch::Receiver<Arc<Lists>>,
    /// What the helper tells of the TV now.
    now: watch::Receiver<Arc<Now>>,
    /// The connection it was told last.
    connection: Option<Generation>,
}

/// The SDK cannot be told the connection anymore: the driver stops.
struct SdkStopped;

impl<N: Network, V: TvView> Runner<N, V> {
    async fn run(&mut self) {
        let (has_shield, has_adb) = {
            let tv = self.target.borrow();
            (tv.shield().is_some(), tv.adb().is_some())
        };
        self.follow_keeper(has_shield).await;
        self.follow_adb_keeper(has_adb, has_shield).await;
        self.run_machine().await;
        // A write of a keeper ends before the registry may delete its directory.
        let shield = self.keeper.take();
        let adb = self.adb_keeping.take();
        tokio::join!(
            async {
                if let Some((keeper, _)) = shield {
                    keeper.stop().await;
                }
            },
            async {
                if let Some(adb) = adb {
                    adb.keeper.stop().await;
                }
            },
        );
    }

    async fn run_machine(&mut self) {
        if self.changed.get() {
            let event = Event::Use {
                wanted: true,
                woken: false,
            };
            if self.on_event(event).await.is_err() {
                return;
            }
        }
        while !self.machine.has_ended() {
            let input = self.next().await;
            let event = self.event(input).await;
            if self.on_events(event).await.is_err() {
                return;
            }
            self.tell_adb_keeper();
        }
    }

    /// Starts the keeper of ADB's lists when the TV has ADB, and stops it when it has none anymore:
    /// the view then shows nothing of ADB. The keeper of a SHIELD paired for its apps reads no apps
    /// (design D5 of the change adb-features).
    async fn follow_adb_keeper(&mut self, has_adb: bool, has_shield: bool) {
        match (&self.adb_keeping, has_adb) {
            (None, true) => {
                let apps = self.apps.get_or_insert_with(|| Arc::new(Apps::built_in()));
                let keeper = AdbKeeper::start(
                    self.id.clone(),
                    self.adb_dir.clone(),
                    self.store.clone(),
                    has_shield,
                    apps.clone(),
                    self.artwork.clone(),
                );
                self.adb_keeping = Some(AdbKeeping {
                    lists: keeper.lists(),
                    now: keeper.now(),
                    keeper,
                    connection: None,
                });
            }
            (Some(_), false) => {
                // ADB is turned off: the images of the apps go with it.
                if let Some(AdbKeeping { keeper, .. }) = self.adb_keeping.take() {
                    keeper.forget().await;
                }
                self.view.adb_lists(&Arc::default());
                self.view.adb_now(&Arc::default());
            }
            (Some(adb), true) => adb.keeper.follow_shield(has_shield),
            (None, false) => {}
        }
    }

    /// Tells the keeper of ADB's lists the connection there is, if it is another one than it was
    /// told last. Called after everything that can open or end one.
    fn tell_adb_keeper(&mut self) {
        let Some(adb) = &mut self.adb_keeping else {
            return;
        };
        let live = self.io.adb.as_ref();
        let connection = live.map(|live| live.generation);
        if connection == adb.connection {
            return;
        }
        adb.connection = connection;
        match live {
            Some(live) => adb.keeper.connected(live.client.requests()),
            None => adb.keeper.disconnected(),
        }
    }

    /// Starts the keeper of the SHIELD's list when the TV has a SHIELD pairing, and stops it when
    /// it has none anymore: the view then shows no SHIELD list.
    async fn follow_keeper(&mut self, has_shield: bool) {
        match (&self.keeper, has_shield) {
            (None, true) => {
                let keeper = Keeper::start(
                    self.id.clone(),
                    self.shield_dir.clone(),
                    self.artwork.clone(),
                );
                let mut apps = keeper.apps();
                // What it publishes first is passed on as a change.
                apps.mark_changed();
                self.keeper = Some((keeper, apps));
            }
            (Some(_), false) => {
                // The SHIELD apps are turned off: the banners go with them.
                if let Some((keeper, _)) = self.keeper.take() {
                    keeper.forget().await;
                }
                self.view.shield_apps(&Arc::new(InstalledApps::default()));
            }
            _ => {}
        }
    }

    /// Hands the event to the machine and executes the effects in order.
    async fn on_event(&mut self, event: Event) -> Result<(), SdkStopped> {
        self.on_events(Some(event)).await
    }

    /// Hands the event, if any, to the machine, and then the steps the sequencer sends meanwhile,
    /// each followed by the execution of the machine's effects, until nothing is left. A voice
    /// session whose link was dropped is ended first.
    async fn on_events(&mut self, event: Option<Event>) -> Result<(), SdkStopped> {
        self.end_dropped_voice().await;
        let mut events: VecDeque<Event> = event.into_iter().collect();
        loop {
            events.extend(self.follow());
            let Some(event) = events.pop_front() else {
                return Ok(());
            };
            let now = Instant::now().into_std();
            for effect in self.machine.on_event(event, now) {
                self.execute(effect).await?;
            }
        }
    }

    /// Does what the sequencer returned: answers runs, and turns the steps to send into commands
    /// for the machine.
    fn follow(&mut self) -> Vec<Event> {
        let mut events = Vec::new();
        for effect in std::mem::take(&mut self.follow) {
            match effect {
                sequencer::Effect::Send { step, payload } => {
                    self.next_command += 1;
                    let id = CommandId(self.next_command);
                    let route = match &payload {
                        Payload::Command(command) => command.route(),
                        Payload::Check => Route::Remote,
                    };
                    self.pending.insert(id, (step, payload));
                    events.push(Event::Command { id, route });
                }
                sequencer::Effect::Answer { reply, result } => {
                    if let Some(reply) = self.replies.remove(&reply) {
                        let _ = reply.send(result);
                    }
                }
            }
        }
        events
    }

    /// Waits for the next input.
    async fn next(&mut self) -> Input<N::Requests, N::Session, CastOf<N>> {
        let Self {
            machine,
            sequencer,
            replies,
            target,
            commands,
            commands_open,
            changed,
            woken,
            io,
            voice,
            keeper,
            adb_keeping,
            ..
        } = self;
        let deadline = machine.deadline().map(Instant::from_std);
        let waited = sequencer.deadline().map(Instant::from_std);
        let open = *commands_open;
        tokio::select! {
            biased;
            changed = target.changed() => match changed {
                Ok(()) => Input::Target,
                Err(_) => Input::Shutdown,
            },
            wanted = changed.changed() => match wanted {
                // A wake that came with the change is taken with it, not twice (design D10).
                Ok(true) => Input::Use {
                    wanted: true,
                    woken: matches!(now_or_never(woken.woken()), Some(Ok(()))),
                },
                Ok(false) => Input::Use { wanted: false, woken: false },
                Err(_) => Input::Shutdown,
            },
            result = woken.woken() => match result {
                Ok(()) => Input::Use { wanted: changed.get(), woken: true },
                Err(_) => Input::Shutdown,
            },
            (generation, result) = attempt(&mut io.attempt) => {
                io.attempt = None;
                Input::Attempt(generation, result)
            },
            heard = heard(&mut io.session) => match heard {
                Heard::Report(generation) => Input::Report(generation),
                Heard::Voice(generation, event) => Input::Voice(generation, event),
                Heard::Ended(generation, reason) => {
                    io.session = None;
                    Input::Ended(generation, reason)
                }
            },
            finished = guarded(voice) => Input::VoiceGuard(finished),
            (generation, result) = attempt_cast(&mut io.cast_attempt) => {
                io.cast_attempt = None;
                Input::CastAttempt(generation, result)
            },
            heard = heard_cast(&mut io.cast) => match heard {
                Heard::Report(generation) => Input::CastReport(generation),
                // Google Cast has no voice.
                Heard::Voice(..) => Input::Nothing,
                Heard::Ended(generation, reason) => {
                    io.cast = None;
                    Input::CastEnded(generation, reason)
                }
            },
            (generation, result) = attempt_shield(&mut io.shield_attempt) => {
                io.shield_attempt = None;
                Input::ShieldAttempt(generation, result)
            },
            heard = heard_shield(&mut io.shield) => match heard {
                ShieldHeard::Event(generation, event) => Input::ShieldEvent(generation, event),
                ShieldHeard::Lagged(generation) => Input::ShieldLagged(generation),
                ShieldHeard::Ended(generation, reason) => {
                    io.shield = None;
                    io.shield_read = None;
                    Input::ShieldEnded(generation, reason)
                }
            },
            (_, result) = read_shield(&mut io.shield_read) => {
                io.shield_read = None;
                Input::ShieldList(result)
            },
            (generation, result) = attempt_adb(&mut io.adb_attempt) => {
                io.adb_attempt = None;
                Input::AdbAttempt(generation, result)
            },
            (generation, reason) = ended_adb(&io.adb) => {
                io.adb = None;
                Input::AdbEnded(generation, reason)
            },
            published = published(keeper) => match published {
                Ok(()) => Input::ShieldApps,
                // The keeper ended: what it published last stays.
                Err(_) => {
                    *keeper = None;
                    Input::Nothing
                }
            },
            published = published_by_adb(adb_keeping) => match published {
                Ok(Published::Lists) => Input::AdbLists,
                Ok(Published::Now) => Input::AdbNow,
                // The lists stay, as the SHIELD's; what it told of this moment does not.
                Err(_) => {
                    *adb_keeping = None;
                    Input::AdbKeeperEnded
                }
            },
            Some(joined) = io.lookups.join_next_with_id(), if !io.lookups.is_empty() => {
                match joined {
                    Ok((task, found)) => {
                        io.looking.remove(&task);
                        Input::Found(found)
                    }
                    // Aborted or failed: nothing found.
                    Err(failed) => match io.looking.remove(&failed.id()) {
                        Some(Spawned { generation, address: Some(address), .. }) => {
                            Input::Found(Found::Identified { generation, address, identifier: None })
                        }
                        Some(Spawned { generation, address: None, .. }) => {
                            Input::Found(Found::Searched { generation, addresses: Vec::new() })
                        }
                        None => Input::Nothing,
                    },
                }
            },
            Some(joined) = io.sending.join_next_with_id(), if !io.sending.is_empty() => {
                match joined {
                    Ok((task, (step, result))) => {
                        io.sent.remove(&task);
                        Input::Sent(step, result)
                    }
                    // Aborted with its connection: not sent.
                    Err(failed) => match io.sent.remove(&failed.id()).and_then(|s| s.step) {
                        Some(step) => Input::Sent(step, Err(CommandError::NotConnected)),
                        None => Input::Nothing,
                    },
                }
            },
            reply = closed(replies), if !replies.is_empty() => Input::Abandoned(reply),
            queued = commands.recv(), if open => match queued {
                Some(queued) => Input::Command(queued),
                None => {
                    *commands_open = false;
                    Input::Nothing
                }
            },
            () = sleep_until(deadline) => Input::Tick,
            () = sleep_until(waited) => Input::Waited,
        }
    }

    /// The event of an input, after the I/O it needs.
    async fn event(&mut self, input: Input<N::Requests, N::Session, CastOf<N>>) -> Option<Event> {
        match input {
            Input::Target => {
                let tv = self.target.borrow_and_update().clone();
                self.follow_keeper(tv.shield().is_some()).await;
                self.follow_adb_keeper(tv.adb().is_some(), tv.shield().is_some())
                    .await;
                let target = self.identities.target(&tv);
                if target == self.last_target {
                    return None;
                }
                if target.adb != self.last_target.adb
                    && let Some(adb) = &self.adb_keeping
                {
                    adb.keeper.set_up_again();
                }
                if target.reconnect != self.last_target.reconnect {
                    log_reconnect(&self.id, target.reconnect);
                }
                self.last_target = target.clone();
                Some(Event::Configured(target))
            }
            Input::Use { wanted, woken } => Some(Event::Use { wanted, woken }),
            Input::Attempt(generation, Ok(connection)) => {
                let Connection {
                    info,
                    requests,
                    mut state,
                    events,
                    session,
                } = connection;
                // What the TV reported while the session started is its first report.
                state.mark_changed();
                self.io.session = Some(Live {
                    generation,
                    requests,
                    state,
                    events: Some(events),
                    last_end: None,
                    session,
                    last: None,
                });
                Some(Event::AttemptSucceeded { generation, info })
            }
            Input::Attempt(generation, Err(failed)) => {
                debug!(tv = %self.id, error = %failed, "the attempt failed");
                Some(Event::AttemptFailed {
                    generation,
                    kind: failed.kind(),
                })
            }
            Input::Report(generation) => {
                let live = self.io.session.as_mut()?;
                let now = live.state.borrow_and_update().clone();
                let report = changes(live.last.as_ref(), &now);
                let is_off = !now.is_on;
                live.last = Some(now);
                if std::mem::replace(&mut self.is_off, is_off)
                    && !is_off
                    && let Some(adb) = &self.adb_keeping
                {
                    adb.keeper.used_again();
                }
                report.map(|report| Event::Report { generation, report })
            }
            Input::Voice(generation, event) => {
                self.voice_event(generation, event);
                None
            }
            Input::VoiceGuard(finished) => {
                if let Some(open) = self.voice.take()
                    && !finished
                {
                    // The handler let go without ending the session: the task ends it (design
                    // D5 of the change voice-assistant).
                    self.voice_to_end = Some((open.generation, open.session));
                }
                None
            }
            Input::Ended(generation, reason) => {
                debug!(tv = %self.id, reason = %reason, "the session ended");
                // The crate ended the voice session with the connection.
                if let Some(open) = self.voice.take_if(|open| open.generation == generation) {
                    open.report(VoiceEnd::Lost);
                }
                self.voice_to_end = None;
                // Nothing of a run is sent on another session (ADR 0009 item 4).
                let now = Instant::now().into_std();
                self.follow.extend(self.sequencer.connection_ended(now));
                Some(Event::ConnectionEnded {
                    generation,
                    kind: reason.kind(),
                })
            }
            Input::CastAttempt(generation, Ok(session)) => {
                let mut state = session.state();
                // The status the receiver sent while the session started is its first snapshot.
                state.mark_changed();
                let snapshot = state.borrow().clone();
                self.io.cast = Some(CastLive {
                    generation,
                    session: Arc::new(session),
                    state,
                    snapshot,
                });
                Some(Event::CastConnected { generation })
            }
            Input::CastAttempt(generation, Err(failed)) => {
                debug!(tv = %self.id, error = %failed, "the Google Cast attempt failed");
                self.io.cast_end = Some(failed.to_string());
                Some(Event::CastEnded { generation })
            }
            Input::CastReport(generation) => {
                let live = self
                    .io
                    .cast
                    .as_mut()
                    .filter(|live| live.generation == generation)?;
                live.snapshot = live.state.borrow_and_update().clone();
                let volume = cast::can_set_volume(&live.snapshot);
                Some(Event::CastReport { generation, volume })
            }
            Input::CastEnded(generation, reason) => {
                debug!(tv = %self.id, reason = %reason, "the Google Cast session ended");
                self.io.cast_end = Some(reason.to_string());
                Some(Event::CastEnded { generation })
            }
            Input::ShieldAttempt(generation, Ok(client)) => {
                self.shield_connected(generation, client);
                Some(Event::ShieldConnected { generation })
            }
            Input::ShieldAttempt(generation, Err(failed)) => {
                debug!(tv = %self.id, error = %failed, "the SHIELD attempt failed");
                self.io.shield_end = Some(failed.to_string());
                Some(Event::ShieldEnded {
                    generation,
                    kind: failed.kind(),
                })
            }
            Input::ShieldEvent(generation, event) => {
                self.shield_event(generation, &event);
                None
            }
            Input::ShieldLagged(generation) => {
                debug!(tv = %self.id, "reports of the SHIELD were lost: the list is read again");
                self.read_shield_apps(generation);
                None
            }
            Input::ShieldEnded(generation, reason) => {
                debug!(tv = %self.id, reason = %reason, "the SHIELD's connection ended");
                self.io.shield_end = Some(reason.to_string());
                Some(Event::ShieldEnded {
                    generation,
                    kind: reason.kind(),
                })
            }
            Input::ShieldList(Ok(list)) => {
                let address = self.io.shield.as_ref().map_or("", |live| &live.address);
                if let Some((keeper, _)) = &self.keeper
                    && !keeper.list(list, address)
                {
                    debug!(tv = %self.id, "the keeper is busy: the list is read at the next connection");
                }
                None
            }
            Input::ShieldList(Err(failed)) => {
                // Without an answer the list stays as it was (design D4 of the change
                // shield-apps).
                debug!(tv = %self.id, error = %failed, "the app list of the SHIELD was not read");
                None
            }
            Input::ShieldApps => {
                if let Some((_, apps)) = &mut self.keeper {
                    let apps = apps.borrow_and_update().clone();
                    self.view.shield_apps(&apps);
                }
                None
            }
            Input::AdbAttempt(generation, Ok(client)) => {
                debug!(
                    tv = %self.id,
                    %generation,
                    authorisation = ?client.info().authorisation,
                    "the ADB attempt is connected"
                );
                self.io.adb = Some(AdbLive { generation, client });
                Some(Event::AdbConnected { generation })
            }
            Input::AdbAttempt(generation, Err(failed)) => {
                debug!(tv = %self.id, %generation, error = %failed, "the ADB attempt failed");
                self.io.adb_end = Some(failed.to_string());
                Some(Event::AdbEnded {
                    generation,
                    kind: failed.kind(),
                })
            }
            Input::AdbEnded(generation, reason) => {
                debug!(tv = %self.id, %generation, reason = %reason, "the ADB connection ended");
                self.io.adb_end = Some(reason.to_string());
                if let Some(adb) = &mut self.adb_keeping
                    && adb.connection.take_if(|told| *told == generation).is_some()
                {
                    adb.keeper.connection_lost();
                }
                Some(Event::AdbEnded {
                    generation,
                    kind: reason.kind(),
                })
            }
            Input::AdbLists => {
                if let Some(adb) = &mut self.adb_keeping {
                    let lists = adb.lists.borrow_and_update().clone();
                    self.view.adb_lists(&lists);
                }
                None
            }
            Input::AdbNow => {
                if let Some(adb) = &mut self.adb_keeping {
                    let now = adb.now.borrow_and_update().clone();
                    self.view.adb_now(&now);
                }
                None
            }
            Input::AdbKeeperEnded => {
                self.view.adb_now(&Arc::default());
                None
            }
            Input::Found(Found::Identified {
                generation,
                address,
                identifier,
            }) => Some(Event::Identified {
                generation,
                address,
                identifier,
            }),
            Input::Found(Found::Searched {
                generation,
                addresses,
            }) => Some(Event::SearchFinished {
                generation,
                addresses,
            }),
            Input::Command(Queued {
                command,
                reply,
                link,
            }) => {
                if let (Some(link), Command::Voice { ticket, .. }) = (link, &command) {
                    // Starts nobody waits for anymore leave no link behind.
                    self.voice_links.retain(|_, waiting| !waiting.is_closed());
                    self.voice_links.insert(*ticket, link);
                }
                self.next_reply += 1;
                let id = ReplyId(self.next_reply);
                self.replies.insert(id, reply);
                let now = Instant::now().into_std();
                let effects = match command {
                    Command::Run(run) if self.sequencer.has_run(&run, now) => {
                        debug!(tv = %self.id, "the shell command of the held button ran already");
                        vec![sequencer::Effect::Answer {
                            reply: id,
                            result: Ok(()),
                        }]
                    }
                    Command::Hold(run) => self.sequencer.hold(id, run, now),
                    Command::Release(entity) => self.sequencer.release_entity(id, &entity, now),
                    Command::Interrupted(entity) => {
                        self.sequencer.interrupt_entity(id, &entity, now)
                    }
                    command => self.sequencer.submit(id, Run::from(command), now),
                };
                self.follow.extend(effects);
                None
            }
            Input::Sent(step, result) => {
                if result == Err(CommandError::AppNotFound)
                    && let Some(generation) = self.io.shield.as_ref().map(|live| live.generation)
                {
                    // The list is out of date (design D4 of the change shield-apps).
                    self.read_shield_apps(generation);
                }
                if result == Err(CommandError::AdbNotStarted)
                    && let Some(adb) = &self.adb_keeping
                {
                    // ADB's list is out of date (`adb-mode` "An app is started through ADB").
                    adb.keeper.read_again();
                }
                self.step_sent(step, result);
                None
            }
            Input::Abandoned(reply) => {
                // Nobody listens: the reply is dropped, a waiting run is not sent.
                self.replies.remove(&reply);
                if let Some(run) = self.sequencer.abandoned(reply) {
                    let texts = run.steps.iter().filter_map(Step::shell);
                    shell::log_not_run(&self.id, texts, &"the Remote no longer waits for it");
                }
                None
            }
            Input::Waited => {
                let now = Instant::now().into_std();
                self.follow.extend(self.sequencer.tick(now));
                None
            }
            Input::Nothing => None,
            Input::Tick => Some(Event::Tick),
            Input::Shutdown => Some(Event::Shutdown),
        }
    }

    /// Executes one effect.
    async fn execute(&mut self, effect: Effect) -> Result<(), SdkStopped> {
        match effect {
            Effect::Link(link) => {
                let connection = match link {
                    Link::Connecting => DeviceConnection::Connecting,
                    Link::Connected => DeviceConnection::Connected,
                    Link::Unreachable => DeviceConnection::Unreachable,
                    Link::Disconnected => DeviceConnection::Disconnected,
                };
                if self.device.set_connection(connection).await.is_err() {
                    debug!(tv = %self.id, "the SDK has stopped: the task ends");
                    return Err(SdkStopped);
                }
            }
            Effect::Connect {
                generation,
                address,
            } => {
                let options = session_options(&self.target.borrow(), &self.profiles);
                debug!(tv = %self.id, voice = options.voice, settle = ?options.settle, "the session options");
                let attempt: Attempt<N::Requests, N::Session> = match &self.identities.loaded {
                    Some(identity) => {
                        Box::pin(self.network.connect(address, identity.clone(), options))
                    }
                    None => Box::pin(std::future::ready(Err(no_identity()))),
                };
                self.io.attempt = Some((generation, attempt));
            }
            Effect::Stop { generation } => self.stop(generation).await,
            Effect::Identify {
                generation,
                address,
            } => {
                let identify = self
                    .identities
                    .loaded
                    .clone()
                    .map(|identity| self.network.identify(address.clone(), identity));
                let target = address.clone();
                let found = async move {
                    let identifier = match identify {
                        Some(identify) => identify.await.ok(),
                        None => None,
                    };
                    Found::Identified {
                        generation,
                        address: target,
                        identifier,
                    }
                };
                let abort = self.io.lookups.spawn(found);
                self.io.looking.insert(
                    abort.id(),
                    Spawned {
                        generation,
                        address: Some(address),
                        step: None,
                        abort,
                    },
                );
            }
            Effect::Search { generation } => {
                let search = self.network.search();
                let abort = self.io.lookups.spawn(async move {
                    Found::Searched {
                        generation,
                        addresses: search.await,
                    }
                });
                self.io.looking.insert(
                    abort.id(),
                    Spawned {
                        generation,
                        address: None,
                        step: None,
                        abort,
                    },
                );
            }
            Effect::Store(store) => self.store(store).await,
            Effect::Present(present) => match present {
                Present::Connected(info) => self.view.connected(&info),
                Present::Report(report) => self.view.report(&report),
                Present::Ended => self.view.ended(),
                Present::Released => self.view.released(),
                Present::Cast { generation } => {
                    if let Some(live) = self
                        .io
                        .cast
                        .as_ref()
                        .filter(|live| live.generation == generation)
                    {
                        self.view.cast(&live.snapshot);
                    }
                }
                Present::CastLost => self.view.cast_lost(),
            },
            Effect::Execute { generation, id } => self.send(generation, id),
            Effect::Answer { id, rejection } => {
                if let Some((step, _)) = self.pending.remove(&id) {
                    let answer = match rejection {
                        Rejection::NotConnected => CommandError::NotConnected,
                        Rejection::NeedsPairing => CommandError::NeedsPairing,
                        Rejection::ShieldNotConnected => CommandError::ShieldNotConnected,
                        Rejection::AdbNotConnected => CommandError::AdbNotConnected,
                    };
                    self.step_done(step, Err(answer));
                }
            }
            Effect::OpenCast {
                generation,
                address,
            } => {
                debug!(tv = %self.id, %generation, address, "connecting Google Cast");
                let connector = self.network.cast().clone();
                let attempt: CastAttempt<CastOf<N>> = Box::pin(async move {
                    let ip = resolve(&address).await?;
                    connector.connect(ip).await
                });
                self.io.cast_attempt = Some((generation, attempt));
            }
            Effect::OpenShield {
                generation,
                address,
            } => {
                debug!(tv = %self.id, %generation, address, "connecting the SHIELD's app service");
                self.io.shield_address.clone_from(&address);
                let attempt: ShieldAttempt = match &self.identities.shield_loaded {
                    Some(identity) => {
                        Box::pin(self.network.shield().connect(address, identity.clone()))
                    }
                    // The machine opens none without a loaded identity.
                    None => Box::pin(std::future::ready(Err(shield_remote::Error::NoIdentity))),
                };
                self.io.shield_attempt = Some((generation, attempt));
            }
            Effect::OpenAdb {
                generation,
                address,
                port,
            } => {
                debug!(tv = %self.id, %generation, address, port, "connecting ADB");
                let attempt: AdbAttempt = match &self.identities.adb_loaded {
                    Some(key) => Box::pin(self.network.adb().connect(address, port, key.clone())),
                    // The machine opens none without a loaded key.
                    None => Box::pin(std::future::ready(Err(adb_client::Error::NotReady))),
                };
                self.io.adb_attempt = Some((generation, attempt));
            }
            Effect::Notice(notice) => self.notice(notice),
        }
        Ok(())
    }

    /// Keeps the SHIELD's connection of the generation and reads the list on it (design D4 of the
    /// change shield-apps). A certificate of the SHIELD other than the paired one is logged once
    /// per run and changes nothing else (design D9).
    fn shield_connected(&mut self, generation: Generation, client: shield_remote::Client) {
        let fingerprint = client.info().tls.fingerprint;
        if let Some(pairing) = &self.identities.shield
            && pairing.fingerprint() != fingerprint
            && !self.other_shield_noticed
        {
            self.other_shield_noticed = true;
            warn!(
                tv = %self.id,
                "the SHIELD presents another certificate than at its pairing"
            );
        }
        let events = client.events();
        self.io.shield = Some(ShieldLive {
            generation,
            address: self.io.shield_address.clone(),
            client,
            events: Some(events),
        });
        self.read_shield_apps(generation);
    }

    /// Asks the SHIELD's connection of the generation for the list, unless a request runs.
    fn read_shield_apps(&mut self, generation: Generation) {
        let Some(live) = self
            .io
            .shield
            .as_ref()
            .filter(|live| live.generation == generation)
        else {
            return;
        };
        if self.io.shield_read.is_some() {
            return;
        }
        let requests = live.client.requests();
        self.io.shield_read = Some((generation, Box::pin(async move { requests.apps().await })));
    }

    /// Hands a report of the SHIELD to the keeper. A report the keeper cannot take is dropped:
    /// the list is read at the next connection (design D4 of the change shield-apps).
    fn shield_event(&mut self, generation: Generation, event: &shield_remote::Event) {
        let Some(live) = self
            .io
            .shield
            .as_ref()
            .filter(|live| live.generation == generation)
        else {
            return;
        };
        let Some(report) = AppReport::of(event) else {
            return;
        };
        if let Some((keeper, _)) = &self.keeper
            && !keeper.report(report, &live.address)
        {
            debug!(tv = %self.id, "the keeper is busy: a report of the SHIELD is dropped");
        }
    }

    /// Hands the result of a step to the sequencer; what it returns is done next.
    fn step_done(&mut self, step: StepId, result: Result<(), CommandError>) {
        let now = Instant::now().into_std();
        if let Err(failed) = &result
            && let Some(left) = self.sequencer.left_after_answer(step)
        {
            // The Remote has its answer already (design D14 of the change remote-entity).
            warn!(tv = %self.id, error = %failed, left, "a command answered at its start failed");
        }
        if let Err(failed) = &result
            && let Some(text) = self.sequencer.unsent_shell(step)
        {
            shell::log_not_run(&self.id, [text], failed);
        }
        self.follow.extend(self.sequencer.sent(step, result, now));
    }

    /// Hands the result of a step that was sent to the sequencer. The link of a voice session
    /// that began goes to its handler first, so that it has the link with the answer.
    fn step_sent(&mut self, step: StepId, result: Result<Done, CommandError>) {
        let result = match result {
            Ok(Done::Handed) => Ok(()),
            Ok(Done::Input) => {
                // Nothing else tells which input the TV shows while its input app stays in front.
                if let Some(adb) = &self.adb_keeping {
                    adb.keeper.input_switched();
                }
                Ok(())
            }
            Ok(Done::Voice { ticket, session }) => self.voice_began(ticket, session),
            Err(failed) => {
                // The links of starts that failed are not needed anymore.
                self.voice_links.retain(|_, waiting| !waiting.is_closed());
                Err(failed)
            }
        };
        self.step_done(step, result);
    }

    /// Keeps the voice session that began and hands its link to the handler (design D5 of the
    /// change voice-assistant).
    fn voice_began(&mut self, ticket: Ticket, session: i32) -> Result<(), CommandError> {
        let waiting = self.voice_links.remove(&ticket);
        let Some(live) = self.io.session.as_mut() else {
            // The connection ended meanwhile, and the session with it.
            return Err(CommandError::NotConnected);
        };
        let audio: Arc<dyn VoiceAudio> = Arc::new(live.requests.clone());
        let (link, ends) = VoiceLink::new(session, audio);
        let generation = live.generation;
        let ended = live
            .last_end
            .take()
            .filter(|(ended, _)| *ended == session)
            .map(|(_, end)| end);
        let Some(waiting) = waiting else {
            self.voice_to_end = Some((generation, session));
            return Err(CommandError::NotConnected);
        };
        if let Err(link) = waiting.send(link) {
            // Nobody waits for the link anymore: the session is ended.
            drop(link);
            self.voice_to_end = Some((generation, session));
            return Err(CommandError::NotConnected);
        }
        let open = OpenVoice {
            generation,
            session,
            ends,
        };
        debug!(tv = %self.id, session, "a voice session began");
        match ended {
            Some(end) => open.report(end),
            None => self.voice = Some(open),
        }
        Ok(())
    }

    /// Hands what the TV did about voice to the link of the open session.
    fn voice_event(&mut self, generation: Generation, event: VoiceEvent) {
        let Some(live) = self
            .io
            .session
            .as_mut()
            .filter(|live| live.generation == generation)
        else {
            return;
        };
        let (session, end) = match event {
            VoiceEvent::EndedByTv { session } => {
                debug!(tv = %self.id, session, "the TV ended the voice session");
                (session, VoiceEnd::ByTv)
            }
            VoiceEvent::Rejected { session } => {
                warn!(
                    tv = %self.id,
                    "the TV rejected push-to-talk: voice sessions on this connection use the \
                     search key; the voice profile \"Voice search\" avoids it for this TV"
                );
                // The view remembers it for the connection (design D2 of the change
                // voice-assistant).
                self.view.push_to_talk_rejected();
                (session, VoiceEnd::Rejected)
            }
            VoiceEvent::Began { session, apps } => {
                info!(tv = %self.id, session, ?apps, "the TV asked for the voice session");
                return;
            }
            VoiceEvent::Declined { session, apps } => {
                debug!(tv = %self.id, session, ?apps, "the TV asked for a voice session nobody started");
                return;
            }
            VoiceEvent::Ignored { session, apps } => {
                debug!(tv = %self.id, session, ?apps, "the TV asked for a voice session while one is open");
                return;
            }
        };
        match self.voice.take_if(|open| open.session == session) {
            Some(open) => open.report(end),
            // The link is not registered yet: it learns the end when it is.
            None => live.last_end = Some((session, end)),
        }
    }

    /// Ends the voice session whose link was dropped without being finished, at most
    /// [`RELEASE_LIMIT`].
    async fn end_dropped_voice(&mut self) {
        let Some((generation, session)) = self.voice_to_end.take() else {
            return;
        };
        let Some(live) = self
            .io
            .session
            .as_ref()
            .filter(|live| live.generation == generation)
        else {
            return;
        };
        debug!(tv = %self.id, session, "the voice session was left open: it is ended");
        let ended = tokio::time::timeout(RELEASE_LIMIT, live.requests.end_voice(session)).await;
        if !matches!(ended, Ok(Ok(()))) {
            debug!(tv = %self.id, session, "the voice session was not ended");
        }
    }

    /// Ends the open voice session of the generation before its connection is closed, at most
    /// [`RELEASE_LIMIT`]; its link learns that it was lost.
    async fn end_voice_before_close(&mut self, generation: Generation) {
        let open = self
            .voice
            .take_if(|open| open.generation == generation)
            .map(|open| {
                let session = open.session;
                open.report(VoiceEnd::Lost);
                session
            });
        let dropped = self
            .voice_to_end
            .take_if(|(dropped, _)| *dropped == generation)
            .map(|(_, session)| session);
        let Some(session) = open.or(dropped) else {
            return;
        };
        let Some(live) = self.io.session.as_ref() else {
            return;
        };
        debug!(tv = %self.id, session, "the voice session is ended before the close");
        let ended = tokio::time::timeout(RELEASE_LIMIT, live.requests.end_voice(session)).await;
        if !matches!(ended, Ok(Ok(()))) {
            debug!(tv = %self.id, session, "the voice session was not ended before the close");
        }
    }

    /// Sends the step on the connection of the generation: the remote session, or the Google
    /// Cast, SHIELD or ADB connection. A check sends nothing: the machine let it pass.
    fn send(&mut self, generation: Generation, id: CommandId) {
        let Some((step, payload)) = self.pending.remove(&id) else {
            return;
        };
        if self
            .io
            .cast
            .as_ref()
            .is_some_and(|live| live.generation == generation)
        {
            self.send_cast(generation, step, payload);
            return;
        }
        if self
            .io
            .shield
            .as_ref()
            .is_some_and(|live| live.generation == generation)
        {
            self.send_shield(generation, step, payload);
            return;
        }
        if self
            .io
            .adb
            .as_ref()
            .is_some_and(|live| live.generation == generation)
        {
            self.send_adb(generation, step, payload);
            return;
        }
        let command = match payload {
            Payload::Check => None,
            Payload::Command(command) => Some(command),
        };
        self.send_remote(generation, step, command);
    }

    /// Sends the step on the remote session of the generation; `None` is a check, which sends
    /// nothing: the machine let it pass. The launch of a SHIELD app opens its fallback (design D5
    /// of the change shield-apps), and an ADB command does its fallback (design D6 of the change
    /// adb-features).
    fn send_remote(&mut self, generation: Generation, step: StepId, command: Option<Command>) {
        let Some(live) = self
            .io
            .session
            .as_ref()
            .filter(|live| live.generation == generation)
        else {
            self.step_done(step, Err(CommandError::NotConnected));
            return;
        };
        let Some(command) = command else {
            self.step_done(step, Ok(()));
            return;
        };
        let command = match command {
            Command::LaunchShield {
                package,
                fallback: Some(fallback),
            } => {
                let store = !fallback.contains(':');
                debug!(
                    tv = %self.id,
                    package,
                    play_store = store,
                    "the SHIELD's app service is not connected: the app is opened by its fallback"
                );
                Command::LaunchApp(fallback)
            }
            Command::Adb(command) => {
                let Some(fallback) = command.fallback() else {
                    // The machine sends a command without a fallback over ADB only.
                    self.step_done(step, Err(CommandError::AdbNotConnected));
                    return;
                };
                debug!(tv = %self.id, ?command, "ADB is not connected: the fallback is used");
                fallback
            }
            command => command,
        };
        let requests = live.requests.clone();
        // Another start ends the open voice session first (design D5 of the change
        // voice-assistant); its link learns that it was lost.
        let mut open = None;
        if matches!(command, Command::Voice { .. }) {
            if let Some(voice) = self.voice.take() {
                open = Some(voice.session);
                voice.report(VoiceEnd::Lost);
            }
            if let Some((_, session)) = self.voice_to_end.take() {
                open = Some(session);
            }
        }
        let abort = self
            .io
            .sending
            .spawn(async move { (step, send(&requests, command, open).await) });
        self.io.sent.insert(
            abort.id(),
            Spawned {
                generation,
                address: None,
                step: Some(step),
                abort,
            },
        );
    }

    /// Sends the launch of a SHIELD app on the SHIELD's connection of the generation, at most
    /// [`SHIELD_COMMAND_LIMIT`] (design D5 of the change shield-apps). A connection that has
    /// ended before the launch was sent opens the fallback on the remote session; once sent, a
    /// launch has none.
    fn send_shield(&mut self, generation: Generation, step: StepId, payload: Payload) {
        let Some(live) = self.io.shield.as_ref() else {
            self.step_done(step, Err(CommandError::NotConnected));
            return;
        };
        let Payload::Command(Command::LaunchShield { package, fallback }) = payload else {
            // The machine sends only SHIELD launches there; a check passes.
            let result = match payload {
                Payload::Check => Ok(()),
                Payload::Command(_) => Err(CommandError::NotConnected),
            };
            self.step_done(step, result);
            return;
        };
        if now_or_never(live.client.closed()).is_some() {
            // Not sent: as when the SHIELD's service is down.
            let remote = self.io.session.as_ref().map(|live| live.generation);
            match (remote, fallback) {
                (Some(remote), Some(fallback)) => {
                    let command = Command::LaunchShield {
                        package,
                        fallback: Some(fallback),
                    };
                    self.send_remote(remote, step, Some(command));
                }
                _ => self.step_done(step, Err(CommandError::ShieldNotConnected)),
            }
            return;
        }
        let requests = live.client.requests();
        let tv = self.id.clone();
        let abort = self.io.sending.spawn(async move {
            let result = launch_shield(&requests, &package).await;
            debug!(tv, package, ?result, "SHIELD launch");
            (step, result.map(|()| Done::Handed))
        });
        self.io.sent.insert(
            abort.id(),
            Spawned {
                generation,
                address: None,
                step: Some(step),
                abort,
            },
        );
    }

    /// Sends an ADB command on the ADB connection of the generation, at most
    /// [`ADB_COMMAND_LIMIT`] (design D6 of the change adb-features). A connection that has ended
    /// before the command was sent uses the fallback on the remote session, as when ADB is not
    /// connected; once sent, a command has none.
    fn send_adb(&mut self, generation: Generation, step: StepId, payload: Payload) {
        let Some(live) = self.io.adb.as_ref() else {
            self.step_done(step, Err(CommandError::AdbNotConnected));
            return;
        };
        let Payload::Command(Command::Adb(command)) = payload else {
            // The machine sends only ADB commands there; a check passes.
            let result = match payload {
                Payload::Check => Ok(()),
                Payload::Command(_) => Err(CommandError::NotConnected),
            };
            self.step_done(step, result);
            return;
        };
        if now_or_never(live.client.closed()).is_some() {
            // Not sent: as when ADB is not connected.
            let remote = self.io.session.as_ref().map(|live| live.generation);
            match remote {
                Some(remote) => self.send_remote(remote, step, Some(Command::Adb(command))),
                None => self.step_done(step, Err(CommandError::NotConnected)),
            }
            return;
        }
        let requests = live.client.requests();
        let product = product(&self.target.borrow(), live.client.info());
        let tv = self.id.clone();
        let done = match &command {
            AdbCommand::ShowInput { .. } => Done::Input,
            // An input a user's command switched is seen by the app in front, or within 10 s.
            AdbCommand::OpenApp { .. } | AdbCommand::Shell(_) => Done::Handed,
        };
        let abort = self.io.sending.spawn(async move {
            let started = Instant::now();
            let result = send_adb(&tv, &requests, &product, &command).await;
            // A command of the user has its own lines in the log.
            if !matches!(command, AdbCommand::Shell(_)) {
                debug!(tv, ?command, ?result, time = ?started.elapsed(), "ADB command");
            }
            (step, result.map(|()| done))
        });
        self.follow.extend(self.sequencer.handed(step));
        self.io.sent.insert(
            abort.id(),
            Spawned {
                generation,
                address: None,
                step: Some(step),
                abort,
            },
        );
    }

    /// Sends the step on the Google Cast session of the generation (design D4 of the change
    /// cast-media-info): the request is computed from the snapshot of that session now, and
    /// bounded by [`CAST_COMMAND_LIMIT`].
    fn send_cast(&mut self, generation: Generation, step: StepId, payload: Payload) {
        let Some(live) = self.io.cast.as_ref() else {
            self.step_done(step, Err(CommandError::NotConnected));
            return;
        };
        let request = match &payload {
            Payload::Command(command) => cast::request(command, &live.snapshot),
            Payload::Check => None,
        };
        let Some(request) = request else {
            // The machine sends only Google Cast commands, and a step only while Google Cast
            // reports a level: a step without one cannot be computed.
            self.step_done(step, Err(CommandError::NotConnected));
            return;
        };
        let session = live.session.clone();
        let tv = self.id.clone();
        let abort = self.io.sending.spawn(async move {
            let result = send_cast(&*session, request).await;
            debug!(tv, ?request, ?result, "Google Cast command");
            (step, result.map(|()| Done::Handed))
        });
        self.io.sent.insert(
            abort.id(),
            Spawned {
                generation,
                address: None,
                step: Some(step),
                abort,
            },
        );
    }

    /// Ends every piece of I/O of the generation. A session closed on purpose first gets the ends
    /// of the long presses the sequencer started (ADR 0009 item 4), at most [`RELEASE_LIMIT`];
    /// then nothing more of the active run is sent.
    async fn stop(&mut self, generation: Generation) {
        let live = self
            .io
            .session
            .as_ref()
            .is_some_and(|live| live.generation == generation);
        if !live {
            if let Some(open) = self.voice.take_if(|open| open.generation == generation) {
                open.report(VoiceEnd::Lost);
            }
            self.io.stop(generation);
            return;
        }
        // The open voice session ends with "voice end" before the close (design D5 of the change
        // voice-assistant).
        self.end_voice_before_close(generation).await;
        let ends = self.sequencer.release();
        if !ends.is_empty() {
            let deadline = Instant::now() + RELEASE_LIMIT;
            let released = tokio::time::timeout_at(deadline, self.release(generation, ends)).await;
            if released.is_err() {
                debug!(tv = %self.id, "the ends of the long presses were not sent in time");
            }
        }
        self.io.stop(generation);
        let now = Instant::now().into_std();
        self.follow.extend(self.sequencer.connection_ended(now));
    }

    /// Waits for the step in flight on the generation, so that the end of a long press follows
    /// its start, and sends the ends.
    async fn release(&mut self, generation: Generation, ends: Vec<Command>) {
        while self
            .io
            .sent
            .values()
            .any(|spawned| spawned.generation == generation)
        {
            let Some(joined) = self.io.sending.join_next_with_id().await else {
                break;
            };
            match joined {
                Ok((task, (step, result))) => {
                    self.io.sent.remove(&task);
                    self.step_sent(step, result);
                }
                Err(failed) => {
                    self.io.sent.remove(&failed.id());
                }
            }
        }
        let Some(live) = self.io.session.as_ref() else {
            return;
        };
        let requests = live.requests.clone();
        for end in ends {
            debug!(tv = %self.id, command = ?end, "the long press is ended before the close");
            if let Err(failed) = send(&requests, end, None).await {
                debug!(tv = %self.id, error = %failed, "the end of a long press was not sent");
            }
        }
    }

    /// Writes into the stored TV, at most [`STORE_LIMIT`].
    async fn store(&mut self, store: Store) {
        let id = self.id.as_str();
        let what = match &store {
            Store::NeedsPairing { needs: true, .. } => "the mark \"needs pairing\"",
            Store::NeedsPairing { needs: false, .. } => "the removal of the mark \"needs pairing\"",
            Store::Address(_) => "the address",
            Store::DeviceInfo { .. } => "the manufacturer and the model",
            Store::PushToTalk(_) => "the push-to-talk support",
            Store::SupportsVoice => "the voice support",
            Store::Versions { .. } => "the versions",
            Store::ShieldNeedsPairing { .. } => "the mark of the SHIELD pairing",
            Store::AdbNeedsAuthorisation { .. } => "the mark of ADB",
        };
        let written = match store {
            Store::NeedsPairing { needs, identity } => {
                let Some(used) = self.identities.find(identity) else {
                    // Paired again twice meanwhile: the mark belongs to no stored identity.
                    debug!(tv = %id, "the identity of the attempt is not stored anymore");
                    return;
                };
                let write = async {
                    if needs {
                        self.store.mark_needs_pairing(id, Some(used)).await
                    } else {
                        self.store.clear_needs_pairing(id, used).await
                    }
                };
                tokio::time::timeout(STORE_LIMIT, write).await
            }
            Store::Address(address) => {
                tokio::time::timeout(STORE_LIMIT, self.store.set_address(id, &address)).await
            }
            Store::DeviceInfo {
                manufacturer,
                model,
            } => {
                let info = DeviceInfo {
                    manufacturer,
                    model,
                };
                tokio::time::timeout(STORE_LIMIT, self.store.complete_device_info(id, info)).await
            }
            Store::PushToTalk(supports) => {
                info!(tv = %id, supports, "the push-to-talk support of the TV changed");
                let write = self.store.set_push_to_talk(id, supports);
                tokio::time::timeout(STORE_LIMIT, write).await
            }
            Store::SupportsVoice => {
                let written =
                    tokio::time::timeout(STORE_LIMIT, self.store.set_supports_voice(id)).await;
                if matches!(written, Ok(Ok(true))) {
                    info!(tv = %id, "the TV supports voice: its voice entity is added");
                }
                written
            }
            Store::Versions {
                remote_service_version,
                os_version,
            } => {
                let (old_service, old_os) = {
                    let tv = self.target.borrow();
                    (
                        tv.remote_service_version().to_owned(),
                        tv.os_version().to_owned(),
                    )
                };
                let write = self
                    .store
                    .set_versions(id, &remote_service_version, &os_version);
                let written = tokio::time::timeout(STORE_LIMIT, write).await;
                if matches!(written, Ok(Ok(true))) {
                    if !remote_service_version.is_empty() && remote_service_version != old_service {
                        info!(
                            tv = %id,
                            old = %old_service,
                            new = %remote_service_version,
                            "the remote service version of the TV changed"
                        );
                    }
                    if !os_version.is_empty() && os_version != old_os {
                        info!(
                            tv = %id,
                            old = %old_os,
                            new = %os_version,
                            "the Android version of the TV changed"
                        );
                    }
                }
                written
            }
            Store::ShieldNeedsPairing { identity } => {
                let Some(used) = self.identities.find_shield(identity) else {
                    debug!(tv = %id, "the SHIELD pairing of the attempt is not stored anymore");
                    return;
                };
                let write = self.store.mark_shield_needs_pairing(id, used);
                tokio::time::timeout(STORE_LIMIT, write).await
            }
            Store::AdbNeedsAuthorisation { key } => {
                let Some(used) = self.identities.find_adb(key) else {
                    debug!(tv = %id, "the ADB key of the attempt is not stored anymore");
                    return;
                };
                let write = self.store.mark_adb_needs_authorisation(id, used);
                tokio::time::timeout(STORE_LIMIT, write).await
            }
        };
        match written {
            Ok(Ok(_)) => debug!(tv = %id, what, "stored"),
            Ok(Err(failed)) => {
                warn!(tv = %id, what, error = %failed, "the TV cannot be stored");
            }
            Err(_) => warn!(tv = %id, what, "the TV was not stored in time"),
        }
    }

    /// Why the last ADB attempt or connection ended, for the log.
    fn adb_end(&self, took_too_long: bool) -> &str {
        if took_too_long {
            "the attempt took too long"
        } else {
            self.io.adb_end.as_deref().unwrap_or("unknown")
        }
    }

    /// Writes the log line of a notice (design D16).
    fn notice(&self, notice: Notice) {
        let tv = self.id.as_str();
        match notice {
            Notice::Attempt { address } => debug!(tv, address, "connecting"),
            Notice::Delay { delay } => debug!(tv, ?delay, "the next attempt waits"),
            Notice::Unreachable { reason } => {
                let reason = match reason {
                    Reason::Error(kind) => format!("{kind:?}"),
                    Reason::TimedOut => "the attempt took too long".to_owned(),
                    Reason::OtherDevice => "another device answered at the address".to_owned(),
                };
                info!(tv, reason, "the TV cannot be reached");
            }
            Notice::Reachable => info!(tv, "the TV is connected again"),
            Notice::Lost { reason, stable } => {
                info!(tv, reason = ?reason, stable, "the connection to the TV was lost");
            }
            Notice::Verifying { address } => {
                debug!(
                    tv,
                    address, "the TV rejected the identity: reading its certificate"
                );
            }
            Notice::IdentityRejected => warn!(
                tv,
                "the TV rejected the identity of the driver: it has to be paired again"
            ),
            Notice::OtherDevice {
                address,
                identifier,
            } => info!(
                tv,
                address,
                other = identifier,
                "another device answers at the address of the TV"
            ),
            Notice::OtherIdentifier { identifier } => warn!(
                tv,
                certificate = identifier,
                "the connected TV presents another identifier than the stored one"
            ),
            Notice::IdentityUnusable => {
                error!(tv, "the stored identity of the TV cannot be used");
            }
            Notice::NoIdentity => warn!(tv, "the TV has no identity: it has to be paired"),
            Notice::Searching => debug!(tv, "searching the network for the TV"),
            Notice::AddressFound { address } => {
                info!(tv, address, "the TV was found at a new address");
            }
            Notice::CastConnected => info!(tv, "Google Cast is connected"),
            Notice::CastFailed { first, timed_out } => {
                let reason = if timed_out {
                    "the attempt took too long"
                } else {
                    self.io.cast_end.as_deref().unwrap_or("unknown")
                };
                if first {
                    info!(tv, reason, "Google Cast cannot be reached");
                } else {
                    debug!(tv, reason, "Google Cast cannot be reached");
                }
            }
            Notice::CastLost { stable } => {
                let reason = self.io.cast_end.as_deref().unwrap_or("unknown");
                info!(tv, reason, stable, "the Google Cast connection was lost");
            }
            Notice::ShieldConnected => info!(tv, "the SHIELD's app service is connected"),
            Notice::ShieldFailed { first, kind } => {
                let reason = match kind {
                    None => "the attempt took too long",
                    Some(_) => self.io.shield_end.as_deref().unwrap_or("unknown"),
                };
                if first {
                    info!(tv, reason, "the SHIELD's app service cannot be reached");
                } else {
                    debug!(tv, reason, "the SHIELD's app service cannot be reached");
                }
            }
            Notice::ShieldLost { kind, stable } => {
                let reason = self.io.shield_end.as_deref().unwrap_or("unknown");
                info!(
                    tv,
                    ?kind,
                    reason,
                    stable,
                    "the SHIELD's app service was lost"
                );
            }
            Notice::ShieldNotPaired => info!(
                tv,
                "the SHIELD no longer knows the pairing of its apps: they have to be paired again"
            ),
            Notice::AdbConnected { quiet: false } => info!(tv, "ADB is connected"),
            Notice::AdbConnected { quiet: true } => debug!(tv, "ADB is connected"),
            Notice::AdbFailed { first, kind } => {
                let reason = self.adb_end(kind.is_none());
                if first {
                    info!(
                        tv,
                        ?kind,
                        reason,
                        "ADB cannot be reached: it is tried again"
                    );
                } else {
                    debug!(
                        tv,
                        ?kind,
                        reason,
                        "ADB cannot be reached: it is tried again"
                    );
                }
            }
            Notice::AdbLost { kind, short } => {
                let reason = self.adb_end(false);
                match short.cmp(&ADB_SHORT_LOGGED) {
                    Ordering::Less => info!(tv, ?kind, reason, "the ADB connection was lost"),
                    Ordering::Equal => info!(
                        tv,
                        ?kind,
                        reason,
                        "the ADB connection is lost soon again and again: it is tried further, and \
                         logged at debug only"
                    ),
                    Ordering::Greater => {
                        debug!(tv, ?kind, reason, "the ADB connection was lost");
                    }
                }
            }
            Notice::AdbAsleep { kind } => {
                let reason = self.adb_end(kind.is_none());
                debug!(
                    tv,
                    ?kind,
                    reason,
                    "ADB ended while the TV is off: it is connected when the TV is on"
                );
            }
            Notice::AdbNotAuthorised => warn!(
                tv,
                "the TV does not know the ADB key: ADB has to be set up again, the remote control \
                 keeps working"
            ),
            Notice::AdbTlsRequired => info!(
                tv,
                "the ADB port of the TV asks for an encrypted connection (wireless debugging), \
                 which is not supported: it is tried again with the next connection to the TV"
            ),
        }
    }
}

/// The error of an attempt without a usable identity; the machine makes none.
fn no_identity() -> Error {
    Error::Identity("no identity is stored".to_owned())
}

/// What changed between two states of the TV; `None` if nothing did. Without a state before,
/// everything known is a change.
fn changes(before: Option<&State>, now: &State) -> Option<Report> {
    let report = match before {
        None => Report {
            power: Some(now.is_on),
            app: Some(now.current_app.clone()).filter(|app| !app.is_empty()),
            volume: now.volume.clone(),
        },
        Some(before) => Report {
            power: (before.is_on != now.is_on).then_some(now.is_on),
            app: (before.current_app != now.current_app).then(|| now.current_app.clone()),
            volume: now.volume.clone().filter(|_| before.volume != now.volume),
        },
    };
    let empty = report.power.is_none() && report.app.is_none() && report.volume.is_none();
    (!empty).then_some(report)
}

/// Sends a key, a link or a voice start on a session. A voice start ends the open voice session
/// first, if any.
async fn send<R: TvRequests>(
    requests: &R,
    command: Command,
    open: Option<i32>,
) -> Result<Done, CommandError> {
    if let Command::Voice { start, ticket } = command {
        if let Some(session) = open {
            let _ = requests.end_voice(session).await;
        }
        return match requests.start_voice(start).await {
            Ok(session) => Ok(Done::Voice { ticket, session }),
            Err(Error::VoiceNotGranted | Error::PushToTalkNotGranted) => {
                Err(CommandError::VoiceNotGranted)
            }
            Err(failed) => Err(match failed.kind() {
                ErrorKind::Lost => CommandError::NotConnected,
                kind => CommandError::Failed(kind),
            }),
        };
    }
    let sent = match command {
        Command::Key { key, direction } => requests.key(key, direction).await,
        Command::LaunchApp(app) => requests.launch_app(app).await,
        // The task sends the fallback as a link; without one, it is not sent here.
        Command::LaunchShield { fallback, .. } => match fallback {
            Some(fallback) => requests.launch_app(fallback).await,
            None => return Err(CommandError::ShieldNotConnected),
        },
        // As above: the task sends the fallback.
        Command::Adb(_) => return Err(CommandError::AdbNotConnected),
        // The fallback of a volume command (design D3 of the change cast-media-info).
        Command::Volume { key, .. } => requests.key(key, Direction::Short).await,
        // The machine sends them on Google Cast only.
        Command::Seek(_) | Command::SetVolume(_) => return Err(CommandError::NotConnected),
        // The sequencer never sends a run, a hold or a release as a step.
        Command::Run(_) | Command::Hold(_) | Command::Release(_) | Command::Interrupted(_) => {
            return Err(CommandError::Failed(ErrorKind::InvalidRequest));
        }
        Command::Voice { .. } => unreachable!("a voice start is sent above"),
    };
    sent.map(|()| Done::Handed)
        .map_err(|failed| match failed.kind() {
            // The connection ended before the command was handed to the TV.
            ErrorKind::Lost => CommandError::NotConnected,
            kind => CommandError::Failed(kind),
        })
}

/// Starts an app on the SHIELD, at most [`SHIELD_COMMAND_LIMIT`] (design D5 of the change
/// shield-apps): "not found" for an app the SHIELD does not have, "timeout" without an answer,
/// and "service unavailable" when the connection ended meanwhile, without a fallback: the SHIELD
/// may have started the app.
async fn launch_shield(
    requests: &shield_remote::Requests,
    package: &str,
) -> Result<(), CommandError> {
    let launched = tokio::time::timeout(SHIELD_COMMAND_LIMIT, requests.launch(package)).await;
    match launched {
        Ok(Ok(shield_remote::LaunchResult::Started)) => Ok(()),
        Ok(Ok(shield_remote::LaunchResult::NoSuchApp)) => Err(CommandError::AppNotFound),
        Ok(Ok(shield_remote::LaunchResult::Other(result))) => {
            Err(CommandError::LaunchRefused(result))
        }
        Ok(Err(failed)) if failed.kind() == shield_remote::ErrorKind::NoAnswer => {
            Err(CommandError::Timeout)
        }
        Ok(Err(_)) => Err(CommandError::ShieldNotConnected),
        Err(_) => Err(CommandError::Timeout),
    }
}

/// What the TV is, by which the ways to show an input are chosen: the stored manufacturer and
/// model, which the Android TV Remote connection told. Without a model, the one the ADB connection
/// told when it was opened, so that the TV is not asked for it.
fn product(tv: &Tv, adb: &adb_client::ConnectionInfo) -> Product {
    let model = match tv.model() {
        "" => adb.description.model.as_deref().unwrap_or_default(),
        model => model,
    };
    Product::new(tv.manufacturer(), model)
}

/// Does an ADB command, at most [`ADB_COMMAND_LIMIT`] (design D6 of the change adb-features): "not
/// found" when the TV did not start the app or the input, "timeout" without an answer, and
/// "service unavailable" when the connection ended meanwhile, without a fallback: the TV may have
/// done it. An input is shown in the ways that `product` has, and the next one is tried only when
/// the TV said that it started nothing. A shell command of the user is run once (its design D10).
async fn send_adb(
    tv: &str,
    requests: &adb_client::Requests,
    product: &Product,
    command: &AdbCommand,
) -> Result<(), CommandError> {
    match command {
        AdbCommand::OpenApp {
            package, activity, ..
        } => {
            let category = Category::LeanbackLauncher;
            launched(launch::open_app(
                requests,
                package,
                activity.as_deref(),
                category,
            ))
            .await
        }
        AdbCommand::ShowInput { id, port, .. } => {
            launched(async {
                let methods = launch::input_methods(product, *port);
                let shown = launch::show_input_by(requests, id, &methods).await?;
                debug!(tv, method = ?shown.method, "asked the TV for the input");
                Ok(shown.launched)
            })
            .await
        }
        AdbCommand::Shell(text) => shell::run(tv, requests, text).await,
    }
}

/// The result of asking the TV to start something, at most [`ADB_COMMAND_LIMIT`].
async fn launched(
    launched: impl Future<Output = Result<Launched, QueryError>>,
) -> Result<(), CommandError> {
    match tokio::time::timeout(ADB_COMMAND_LIMIT, launched).await {
        Ok(Ok(Launched::Started)) => Ok(()),
        Ok(Ok(_)) => Err(CommandError::AdbNotStarted),
        Ok(Err(QueryError::Client(failed))) => Err(CommandError::Adb(failed.kind())),
        // The TV's list of activities is not one the client knows, or too long.
        Ok(Err(_)) => Err(CommandError::Adb(adb_client::ErrorKind::Refused)),
        Err(_) => Err(CommandError::Adb(adb_client::ErrorKind::NoAnswer)),
    }
}

/// Sends a request on a Google Cast session, at most [`CAST_COMMAND_LIMIT`] (design D4 of the
/// change cast-media-info).
async fn send_cast<C: CastSession>(session: &C, request: CastRequest) -> Result<(), CommandError> {
    let sent = tokio::time::timeout(CAST_COMMAND_LIMIT, async {
        match request {
            CastRequest::Seek(position) => session.seek(position).await,
            CastRequest::SetVolume(level) => session.set_volume(level).await,
            CastRequest::SetMuted(muted) => session.set_muted(muted).await,
        }
    })
    .await;
    match sent {
        Ok(Ok(())) => Ok(()),
        Ok(Err(failed)) => Err(CommandError::Cast(failed.kind())),
        Err(_) => Err(CommandError::Cast(google_cast::ErrorKind::Timeout)),
    }
}

/// Closes a Google Cast session in a task of its own, at most the client's close limit. The
/// command in flight on it was aborted with its generation; if it still holds the session, the
/// session is dropped instead, which closes it without waiting.
fn close_cast<C: CastSession>(session: Arc<C>) {
    tokio::spawn(async move {
        if let Ok(session) = Arc::try_unwrap(session) {
            let _ = tokio::time::timeout(google_cast::CLOSE_TIMEOUT, session.close()).await;
        }
    });
}

/// The IP address of the remote connection's address: the address itself, or the first address
/// a host name resolves to (design D1 of the change cast-media-info).
async fn resolve(address: &str) -> Result<IpAddr, google_cast::Error> {
    if let Ok(ip) = address.parse::<IpAddr>() {
        return Ok(ip);
    }
    let unresolved = || {
        google_cast::Error::Io(Arc::new(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            "the address of the TV resolves to nothing",
        )))
    };
    let mut found = tokio::net::lookup_host((address, google_cast::PORT))
        .await
        .map_err(|failed| google_cast::Error::Io(Arc::new(failed)))?;
    found
        .next()
        .map(|socket| socket.ip())
        .ok_or_else(unresolved)
}

/// The first reply nobody waits for anymore; waits forever while every reply is awaited.
fn closed(
    replies: &mut HashMap<ReplyId, oneshot::Sender<Result<(), CommandError>>>,
) -> impl Future<Output = ReplyId> + '_ {
    std::future::poll_fn(move |cx| {
        for (id, reply) in replies.iter_mut() {
            if reply.poll_closed(cx).is_ready() {
                return Poll::Ready(*id);
            }
        }
        Poll::Pending
    })
}

/// The output of a future if it is ready at once, without waiting.
fn now_or_never<F: Future>(future: F) -> Option<F::Output> {
    let future = pin!(future);
    match future.poll(&mut Context::from_waker(Waker::noop())) {
        Poll::Ready(output) => Some(output),
        Poll::Pending => None,
    }
}

/// The result of the attempt in the slot; waits forever without one.
async fn attempt<R, S>(
    slot: &mut Option<(Generation, Attempt<R, S>)>,
) -> (Generation, Result<Connection<R, S>, Error>) {
    match slot {
        Some((generation, attempt)) => (*generation, attempt.await),
        None => std::future::pending().await,
    }
}

/// What the session of a generation did.
enum Heard<E = Error> {
    /// It reported a change.
    Report(Generation),
    /// It reported what the TV did about voice.
    Voice(Generation, VoiceEvent),
    /// It ended for this reason.
    Ended(Generation, E),
}

/// The result of the Google Cast attempt in the slot; waits forever without one.
async fn attempt_cast<C>(
    slot: &mut Option<(Generation, CastAttempt<C>)>,
) -> (Generation, Result<C, google_cast::Error>) {
    match slot {
        Some((generation, attempt)) => (*generation, attempt.await),
        None => std::future::pending().await,
    }
}

/// The result of the SHIELD attempt in the slot; waits forever without one.
async fn attempt_shield(
    slot: &mut Option<(Generation, ShieldAttempt)>,
) -> (
    Generation,
    Result<shield_remote::Client, shield_remote::Error>,
) {
    match slot {
        Some((generation, attempt)) => (*generation, attempt.await),
        None => std::future::pending().await,
    }
}

/// The answer to the list request in the slot; waits forever without one.
async fn read_shield(
    slot: &mut Option<(Generation, ShieldRead)>,
) -> (
    Generation,
    Result<shield_remote::AppList, shield_remote::Error>,
) {
    match slot {
        Some((generation, read)) => (*generation, read.await),
        None => std::future::pending().await,
    }
}

/// What the SHIELD's connection of a generation did.
enum ShieldHeard {
    Event(Generation, shield_remote::Event),
    Lagged(Generation),
    Ended(Generation, shield_remote::Error),
}

/// The next report or the end of the SHIELD's connection, reports first; waits forever without
/// one. Cancel-safe.
async fn heard_shield(slot: &mut Option<ShieldLive>) -> ShieldHeard {
    let Some(live) = slot else {
        return std::future::pending().await;
    };
    let generation = live.generation;
    tokio::select! {
        biased;
        heard = shield_event(&mut live.events) => match heard {
            Some(event) => ShieldHeard::Event(generation, event),
            None => ShieldHeard::Lagged(generation),
        },
        reason = live.client.closed() => ShieldHeard::Ended(generation, reason),
    }
}

/// The next event of the SHIELD's connection, `None` when some were lost; waits forever once
/// its sender is gone.
async fn shield_event(
    events: &mut Option<broadcast::Receiver<shield_remote::Event>>,
) -> Option<shield_remote::Event> {
    loop {
        let Some(receiver) = events else {
            return std::future::pending().await;
        };
        match receiver.recv().await {
            Ok(event) => return Some(event),
            Err(broadcast::error::RecvError::Lagged(_)) => return None,
            Err(broadcast::error::RecvError::Closed) => *events = None,
        }
    }
}

/// The result of the ADB attempt in the slot; waits forever without one.
async fn attempt_adb(
    slot: &mut Option<(Generation, AdbAttempt)>,
) -> (Generation, Result<adb_client::Client, adb_client::Error>) {
    match slot {
        Some((generation, attempt)) => (*generation, attempt.await),
        None => std::future::pending().await,
    }
}

/// The end of the ADB connection in the slot; waits forever without one. Cancel-safe.
async fn ended_adb(slot: &Option<AdbLive>) -> (Generation, adb_client::Error) {
    match slot {
        Some(live) => (live.generation, live.client.closed().await),
        None => std::future::pending().await,
    }
}

/// Waits until the keeper publishes another list; forever without a keeper.
async fn published(
    keeper: &mut Option<(Keeper, watch::Receiver<Arc<InstalledApps>>)>,
) -> Result<(), watch::error::RecvError> {
    match keeper {
        Some((_, apps)) => apps.changed().await,
        None => std::future::pending().await,
    }
}

/// What the keeper of ADB published.
enum Published {
    Lists,
    Now,
}

/// Waits until the keeper of ADB publishes other lists, or something else about this moment, the
/// lists first; forever without a keeper.
async fn published_by_adb(
    keeping: &mut Option<AdbKeeping>,
) -> Result<Published, watch::error::RecvError> {
    let Some(adb) = keeping else {
        return std::future::pending().await;
    };
    tokio::select! {
        biased;
        changed = adb.lists.changed() => changed.map(|()| Published::Lists),
        changed = adb.now.changed() => changed.map(|()| Published::Now),
    }
}

/// The next snapshot or the end of the Google Cast session, snapshots first; waits forever
/// without one.
async fn heard_cast<C: CastSession>(slot: &mut Option<CastLive<C>>) -> Heard<google_cast::Error> {
    let Some(CastLive {
        generation,
        session,
        state,
        ..
    }) = slot
    else {
        return std::future::pending().await;
    };
    tokio::select! {
        biased;
        // An error: the client's task has ended, and its end follows.
        Ok(()) = state.changed() => Heard::Report(*generation),
        reason = session.closed() => Heard::Ended(*generation, reason),
    }
}

/// The next report or the end of the session, reports first; waits forever without one.
async fn heard<R, S: TvSession>(slot: &mut Option<Live<R, S>>) -> Heard {
    let Some(live) = slot else {
        return std::future::pending().await;
    };
    let generation = live.generation;
    tokio::select! {
        biased;
        // An error: the session's task has ended, and its end follows.
        Ok(()) = live.state.changed() => Heard::Report(generation),
        // `recv()` is cancel-safe too.
        event = voice_event(&mut live.events) => Heard::Voice(generation, event),
        // `closed()` is cancel-safe: a wait that loses to a report loses nothing.
        reason = live.session.closed() => Heard::Ended(generation, reason),
    }
}

/// The next voice event of the session; waits forever once its sender is gone.
async fn voice_event(events: &mut Option<broadcast::Receiver<TvEvent>>) -> VoiceEvent {
    loop {
        let Some(receiver) = events else {
            return std::future::pending().await;
        };
        match receiver.recv().await {
            Ok(TvEvent::Voice(event)) => return event,
            // The TV's errors are logged by the crate.
            Ok(_) => {}
            Err(broadcast::error::RecvError::Lagged(lost)) => {
                debug!(lost, "voice events were lost");
            }
            Err(broadcast::error::RecvError::Closed) => *events = None,
        }
    }
}

/// Whether the link of the open voice session finished (`true`) or was dropped without it;
/// waits forever without an open session. Cancel-safe.
async fn guarded(voice: &mut Option<OpenVoice>) -> bool {
    match voice {
        Some(open) => (&mut open.ends.guard).await.is_ok(),
        None => std::future::pending().await,
    }
}

/// The options of a connection to the stored TV (design D9, D11 of the change voice-assistant):
/// voice and push-to-talk when the TV is stored as supporting voice (design D2 of the change
/// voice-by-support), and the settle time of its device profile. The protocol crate asks only
/// for what the TV offers.
fn session_options(tv: &Tv, profiles: &Profiles) -> Options {
    let voice = tv.supports_voice();
    Options {
        voice,
        ptt: voice,
        settle: profiles.select(tv.manufacturer(), tv.model()).settle(),
        ..Options::default()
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
    use std::sync::Mutex;

    use androidtv_remote::keycode::Direction;
    use ucr_integration::Integration;

    use super::*;
    use crate::device::commands::{self, DeviceCommands, Step};
    use crate::device::machine::{Route, TvInfo};
    use crate::device::network::{NoAdb, NoShield};
    use crate::store::testing::{TestDir, capture_async_log};

    const ID: &str = "0A1B2C3D4E5F";

    /// What the stub network and the view were asked to do.
    #[derive(Clone, Default)]
    struct Calls(Arc<Mutex<Vec<String>>>);

    impl Calls {
        fn push(&self, call: impl Into<String>) {
            self.0.lock().expect("calls").push(call.into());
        }

        fn take(&self) -> Vec<String> {
            std::mem::take(&mut *self.0.lock().expect("calls"))
        }
    }

    /// A network that answers at once: a connection that stays up, the TV's own identifier and
    /// one address.
    #[derive(Clone, Default)]
    struct Stub(Calls);

    #[derive(Clone)]
    struct StubRequests(Calls);

    impl TvRequests for StubRequests {
        async fn key(
            &self,
            key: androidtv_remote::keycode::KeyCode,
            _: Direction,
        ) -> Result<(), Error> {
            self.0.push(format!("key {}", key.value()));
            Ok(())
        }

        async fn launch_app(&self, app: String) -> Result<(), Error> {
            self.0.push(format!("app {app}"));
            Ok(())
        }

        /// A session with the identifier 7 for a key, -7 for push-to-talk.
        async fn start_voice(
            &self,
            start: androidtv_remote::session::VoiceStart,
        ) -> Result<i32, Error> {
            Ok(match start.trigger {
                androidtv_remote::session::VoiceTrigger::Key(key) => {
                    self.0.push(format!("voice start key {}", key.value()));
                    7
                }
                androidtv_remote::session::VoiceTrigger::PushToTalk => {
                    self.0.push("voice start ptt");
                    -7
                }
            })
        }

        async fn send_voice(&self, session: i32, audio: Vec<u8>) -> Result<(), Error> {
            self.0
                .push(format!("voice audio {session} {}", audio.len()));
            Ok(())
        }

        async fn end_voice(&self, session: i32) -> Result<(), Error> {
            self.0.push(format!("voice end {session}"));
            Ok(())
        }
    }

    /// A session that lasts until the task drops it; it keeps the state's sender until then.
    struct StubSession {
        _report: watch::Sender<State>,
    }

    impl TvSession for StubSession {
        async fn closed(&self) -> Error {
            std::future::pending().await
        }
    }

    /// A Google Cast that connects at once with an empty snapshot.
    #[derive(Clone, Default)]
    struct StubCast;

    /// A Google Cast session that lasts until the task drops it.
    struct StubCastSession(watch::Sender<CastState>);

    impl CastSession for StubCastSession {
        fn state(&self) -> watch::Receiver<CastState> {
            self.0.subscribe()
        }

        async fn seek(&self, _: f64) -> Result<(), google_cast::Error> {
            Ok(())
        }

        async fn set_volume(&self, _: f64) -> Result<(), google_cast::Error> {
            Ok(())
        }

        async fn set_muted(&self, _: bool) -> Result<(), google_cast::Error> {
            Ok(())
        }

        async fn refresh(&self) -> Result<(), google_cast::Error> {
            Ok(())
        }

        async fn closed(&self) -> google_cast::Error {
            std::future::pending().await
        }

        async fn close(self) {}
    }

    impl CastConnector for StubCast {
        type Session = StubCastSession;

        fn connect(
            &self,
            _: IpAddr,
        ) -> impl Future<Output = Result<StubCastSession, google_cast::Error>> + Send {
            std::future::ready(Ok(StubCastSession(watch::channel(CastState::default()).0)))
        }
    }

    impl Network for Stub {
        type Requests = StubRequests;
        type Session = StubSession;
        type Cast = StubCast;
        type Shield = NoShield;
        type Adb = NoAdb;

        fn cast(&self) -> &StubCast {
            &StubCast
        }

        fn shield(&self) -> &NoShield {
            &NoShield
        }

        fn adb(&self) -> &NoAdb {
            &NoAdb
        }

        fn connect(
            &self,
            address: String,
            _: Arc<Identity>,
            options: Options,
        ) -> impl Future<Output = Result<Connection<StubRequests, StubSession>, Error>> + Send + 'static
        {
            let calls = self.0.clone();
            async move {
                calls.push(format!(
                    "connect {address} voice {} settle {}",
                    options.voice,
                    options.settle.as_millis()
                ));
                // A TV that does nothing about voice.
                let (_, events) = broadcast::channel(1);
                let (report, state) = watch::channel(State {
                    is_on: true,
                    ..State::default()
                });
                Ok(Connection {
                    info: TvInfo {
                        manufacturer: "Acme".to_owned(),
                        model: "Stub".to_owned(),
                        identifier: Some(ID.to_owned()),
                        voice: options.voice,
                        push_to_talk: options.ptt,
                        offers_push_to_talk: true,
                        offers_voice: options.voice,
                        remote_service_version: String::new(),
                        os_version: String::new(),
                    },
                    requests: StubRequests(calls),
                    state,
                    events,
                    session: StubSession { _report: report },
                })
            }
        }

        fn identify(
            &self,
            address: String,
            _: Arc<Identity>,
        ) -> impl Future<Output = Result<String, Error>> + Send + 'static {
            self.0.push(format!("identify {address}"));
            std::future::ready(Ok(ID.to_owned()))
        }

        fn search(&self) -> impl Future<Output = Vec<String>> + Send + 'static {
            self.0.push("search");
            std::future::ready(vec!["192.0.2.9".to_owned()])
        }
    }

    /// A view that records what it is told.
    struct Recorded(Calls);

    impl TvView for Recorded {
        fn connected(&mut self, info: &TvInfo) {
            self.0.push(format!("connected {}", info.manufacturer));
        }

        fn report(&mut self, report: &Report) {
            self.0.push(format!("report {:?}", report.power));
        }

        fn ended(&mut self) {
            self.0.push("ended");
        }

        fn released(&mut self) {
            self.0.push("released");
        }

        fn cast(&mut self, _: &CastState) {
            self.0.push("cast");
        }

        fn cast_lost(&mut self) {
            self.0.push("cast lost");
        }
    }

    fn generated() -> StoredIdentity {
        let generated = Identity::generate("test-remote").expect("an identity");
        StoredIdentity::new(generated.certificate_pem, generated.key_pem)
    }

    fn tv(identity: &StoredIdentity) -> Tv {
        let mut tv = Tv::new(ID);
        tv.set_address("192.0.2.1");
        tv.set_identity(Some(identity.clone()));
        tv
    }

    struct Setup {
        runner: Runner<Stub, Recorded>,
        calls: Calls,
        viewed: Calls,
        store: TvStore,
        target: watch::Sender<Tv>,
        commands: DeviceCommands,
        _queues: commands::CommandQueues,
        _dir: TestDir,
    }

    async fn setup(identity: &StoredIdentity) -> Setup {
        let dir = TestDir::new();
        let (store, _) = TvStore::open(dir.path()).await.expect("a store");
        store
            .devices()
            .replace(vec![tv(identity)])
            .await
            .expect("stored");
        let integration = Integration::builder(crate::metadata().expect("metadata"))
            .listen(([127, 0, 0, 1], 0))
            .mdns(false)
            .bind()
            .await
            .expect("bind");
        let handle = integration.handle();
        tokio::spawn(integration.run_until(std::future::pending::<()>()));
        let device = handle.add_device(ID).await.expect("a device");
        let (target, target_rx) = watch::channel(tv(identity));
        let (commands, queues) = commands::channel();
        let calls = Calls::default();
        let viewed = Calls::default();
        let task = DeviceTask::new(
            device,
            target_rx,
            queues.open(),
            store.clone(),
            Stub(calls.clone()),
            Recorded(viewed.clone()),
        )
        .with_jitter(|| 0.0);
        Setup {
            runner: task.runner(),
            calls,
            viewed,
            store,
            target,
            commands,
            _queues: queues,
            _dir: dir,
        }
    }

    /// Distinct generations, as a machine gives them out.
    fn generations(identity: &StoredIdentity, count: usize) -> Vec<Generation> {
        let mut identities = Identities::default();
        let mut machine = Machine::new(identities.target(&tv(identity)), || 0.0);
        let mut now = std::time::Instant::now();
        let mut found = Vec::new();
        let mut event = Event::Use {
            wanted: true,
            woken: false,
        };
        while found.len() < count {
            for effect in machine.on_event(event, now) {
                if let Effect::Connect { generation, .. } | Effect::Search { generation } = effect {
                    found.push(generation);
                }
            }
            now += Duration::from_secs(31);
            event = Event::Tick;
        }
        found.truncate(count);
        found
    }

    /// The index of the variant; a new variant does not compile until it is listed here and
    /// executed below.
    fn variant(effect: &Effect) -> usize {
        match effect {
            Effect::Link(_) => 0,
            Effect::Connect { .. } => 1,
            Effect::Stop { .. } => 2,
            Effect::Identify { .. } => 3,
            Effect::Search { .. } => 4,
            Effect::Store(_) => 5,
            Effect::Present(_) => 6,
            Effect::Execute { .. } => 7,
            Effect::Answer { .. } => 8,
            Effect::OpenCast { .. } => 9,
            Effect::Notice(_) => 10,
            Effect::OpenShield { .. } => 11,
            Effect::OpenAdb { .. } => 12,
        }
    }
    const VARIANTS: usize = 13;

    /// The next command, past the reports of the session.
    async fn next_command(runner: &mut Runner<Stub, Recorded>) -> Queued {
        loop {
            match runner.next().await {
                Input::Command(queued) => return queued,
                Input::Report(_) | Input::Nothing => {}
                _ => panic!("a command"),
            }
        }
    }

    /// The command the sequencer makes of a queued command of one step: its id and route.
    async fn step_of(runner: &mut Runner<Stub, Recorded>, queued: Queued) -> (CommandId, Route) {
        assert!(runner.event(Input::Command(queued)).await.is_none());
        let [Event::Command { id, route }] = runner.follow()[..] else {
            panic!("one step to send");
        };
        (id, route)
    }

    /// Waits for the result of the step that was sent and hands it to the sequencer.
    async fn sent_result(runner: &mut Runner<Stub, Recorded>) {
        loop {
            match runner.next().await {
                input @ Input::Sent(..) => {
                    assert!(runner.event(input).await.is_none());
                    assert!(runner.follow().is_empty(), "the answer only");
                    return;
                }
                Input::Report(_) | Input::Nothing => {}
                _ => panic!("the result of a step"),
            }
        }
    }

    #[tokio::test]
    async fn every_effect_is_executed() {
        let identity = generated();
        let mut setup = setup(&identity).await;
        let [first, second, third, fourth, fifth, sixth, seventh, eighth] =
            generations(&identity, 8)[..]
        else {
            panic!("eight generations");
        };
        let fingerprint = setup.runner.last_target.identity.expect("an identity");
        let runner = &mut setup.runner;
        let mut executed = [false; VARIANTS];
        let mut run = async |runner: &mut Runner<Stub, Recorded>, effect: Effect| {
            executed[variant(&effect)] = true;
            assert!(runner.execute(effect).await.is_ok());
        };

        for link in [
            Link::Connecting,
            Link::Connected,
            Link::Unreachable,
            Link::Disconnected,
        ] {
            run(runner, Effect::Link(link)).await;
        }

        // An attempt, stopped; then one that connects.
        let connect = |generation| Effect::Connect {
            generation,
            address: "192.0.2.1".to_owned(),
        };
        run(runner, connect(first)).await;
        assert!(runner.io.attempt.is_some());
        run(runner, Effect::Stop { generation: first }).await;
        assert!(runner.io.attempt.is_none());
        run(runner, connect(second)).await;
        let Input::Attempt(generation, result) = runner.next().await else {
            panic!("the attempt");
        };
        assert_eq!(generation, second);
        assert!(
            runner
                .event(Input::Attempt(generation, result))
                .await
                .is_some()
        );
        assert!(runner.io.session.is_some());

        // An identification and a search, each with its result.
        run(
            runner,
            Effect::Identify {
                generation: third,
                address: "192.0.2.5".to_owned(),
            },
        )
        .await;
        run(runner, Effect::Search { generation: fourth }).await;
        let mut found = Vec::new();
        while found.len() < 2 {
            match runner.next().await {
                Input::Found(Found::Identified {
                    generation,
                    identifier,
                    ..
                }) => found.push((generation, identifier.unwrap_or_default())),
                Input::Found(Found::Searched {
                    generation,
                    addresses,
                }) => found.push((generation, addresses.join(","))),
                // The first report of the session.
                Input::Report(generation) => assert_eq!(generation, second),
                _ => panic!("a result"),
            }
        }
        found.sort();
        assert_eq!(
            found,
            [(third, ID.to_owned()), (fourth, "192.0.2.9".to_owned())]
        );

        // The store, in place.
        run(
            runner,
            Effect::Store(Store::Address("192.0.2.7".to_owned())),
        )
        .await;
        let needs = |needs| {
            Effect::Store(Store::NeedsPairing {
                needs,
                identity: fingerprint,
            })
        };
        run(runner, needs(true)).await;
        assert!(setup.store.get(ID).expect("stored").needs_pairing());
        let runner = &mut setup.runner;
        run(runner, needs(false)).await;
        let info = Store::DeviceInfo {
            manufacturer: "Acme".to_owned(),
            model: "Stub".to_owned(),
        };
        run(runner, Effect::Store(info)).await;
        run(runner, Effect::Store(Store::PushToTalk(true))).await;
        let stored = setup.store.get(ID).expect("stored");
        assert_eq!(stored.address(), "192.0.2.7");
        assert!(!stored.needs_pairing());
        assert_eq!(stored.manufacturer(), "Acme");
        assert!(stored.supports_push_to_talk());

        // The view, in order.
        let runner = &mut setup.runner;
        for present in [
            Present::Connected(TvInfo {
                manufacturer: "Acme".to_owned(),
                ..TvInfo::default()
            }),
            Present::Report(Report {
                power: Some(true),
                ..Report::default()
            }),
            Present::Ended,
            Present::Released,
        ] {
            run(runner, Effect::Present(present)).await;
        }
        assert_eq!(
            setup.viewed.take(),
            ["connected Acme", "report Some(true)", "ended", "released"]
        );

        // A command sent on the session, one answered at once.
        let commands = setup.commands.clone();
        let key = Command::Key {
            key: "HOME".parse().expect("a key"),
            direction: Direction::Short,
        };
        let sent = tokio::spawn({
            let key = key.clone();
            let commands = commands.clone();
            async move { commands.send(key).await }
        });
        let runner = &mut setup.runner;
        let queued = next_command(runner).await;
        let (id, route) = step_of(runner, queued).await;
        assert_eq!(route, Route::Remote);
        run(
            runner,
            Effect::Execute {
                generation: second,
                id,
            },
        )
        .await;
        sent_result(runner).await;
        assert_eq!(sent.await.expect("a result"), Ok(()));
        let answered = tokio::spawn(async move { commands.send(key).await });
        let queued = next_command(runner).await;
        let (id, _) = step_of(runner, queued).await;
        run(
            runner,
            Effect::Answer {
                id,
                rejection: Rejection::NeedsPairing,
            },
        )
        .await;
        assert!(runner.follow().is_empty(), "answered, nothing to send");
        assert_eq!(
            answered.await.expect("a result"),
            Err(CommandError::NeedsPairing)
        );

        // Google Cast: an attempt that connects, its snapshot shown and cleared, and its stop.
        run(
            runner,
            Effect::OpenCast {
                generation: fifth,
                address: "192.0.2.1".to_owned(),
            },
        )
        .await;
        assert!(runner.io.cast_attempt.is_some());
        let connected = loop {
            match runner.next().await {
                input @ Input::CastAttempt(..) => break runner.event(input).await,
                Input::Report(_) | Input::Nothing => {}
                _ => panic!("the Google Cast attempt"),
            }
        };
        assert_eq!(connected, Some(Event::CastConnected { generation: fifth }));
        for present in [Present::Cast { generation: fifth }, Present::CastLost] {
            run(runner, Effect::Present(present)).await;
        }
        assert_eq!(setup.viewed.take(), ["cast", "cast lost"]);
        let runner = &mut setup.runner;
        run(runner, Effect::Stop { generation: fifth }).await;
        assert!(runner.io.cast.is_none());

        // The SHIELD: without a SHIELD identity the attempt fails at once, as "connection
        // failed" of a network without a SHIELD would.
        run(
            runner,
            Effect::OpenShield {
                generation: sixth,
                address: "192.0.2.1".to_owned(),
            },
        )
        .await;
        assert!(runner.io.shield_attempt.is_some());
        let ended = loop {
            match runner.next().await {
                input @ Input::ShieldAttempt(..) => break runner.event(input).await,
                Input::Report(_) | Input::Nothing => {}
                _ => panic!("the SHIELD attempt"),
            }
        };
        assert_eq!(
            ended,
            Some(Event::ShieldEnded {
                generation: sixth,
                kind: shield_remote::ErrorKind::RefusedLocally
            })
        );

        // ADB: an attempt that is stopped; then one without a key, which fails at once. The machine
        // opens none without a loaded key.
        let open = |generation| Effect::OpenAdb {
            generation,
            address: "192.0.2.1".to_owned(),
            port: 5555,
        };
        run(runner, open(seventh)).await;
        assert!(runner.io.adb_attempt.is_some());
        run(
            runner,
            Effect::Stop {
                generation: seventh,
            },
        )
        .await;
        assert!(runner.io.adb_attempt.is_none());
        run(runner, open(eighth)).await;
        let ended = loop {
            match runner.next().await {
                input @ Input::AdbAttempt(..) => break runner.event(input).await,
                Input::Report(_) | Input::Nothing => {}
                _ => panic!("the ADB attempt"),
            }
        };
        assert_eq!(
            ended,
            Some(Event::AdbEnded {
                generation: eighth,
                kind: adb_client::ErrorKind::RefusedLocally
            })
        );

        // A notice is a line.
        run(runner, Effect::Notice(Notice::Searching)).await;

        // The session is closed by its stop.
        run(runner, Effect::Stop { generation: second }).await;
        assert!(runner.io.session.is_none());

        assert_eq!(executed, [true; VARIANTS]);
        let calls = setup.calls.take();
        assert!(calls.contains(&format!("key {}", 3)), "{calls:?}");
        drop(setup.target);
    }

    /// The index of the sequencer's effect; a new variant does not compile until it is listed here
    /// and executed below.
    fn sequenced(effect: &sequencer::Effect) -> usize {
        match effect {
            sequencer::Effect::Send {
                payload: Payload::Command(_),
                ..
            } => 0,
            sequencer::Effect::Send {
                payload: Payload::Check,
                ..
            } => 1,
            sequencer::Effect::Answer { .. } => 2,
        }
    }

    /// Design D6 of the change adb-features: the ADB connection ended, and the task has not heard of
    /// it yet as a command is to be sent on it. Nothing was sent, so the fallback is used.
    #[tokio::test]
    async fn a_command_for_an_adb_connection_that_has_ended_uses_its_fallback() {
        let identity = generated();
        let mut setup = setup(&identity).await;
        let runner = &mut setup.runner;
        let used = Event::Use {
            wanted: true,
            woken: false,
        };
        assert!(runner.on_event(used).await.is_ok());
        while runner.io.session.is_none() {
            let input = runner.next().await;
            let event = runner.event(input).await;
            assert!(runner.on_events(event).await.is_ok());
        }
        let tv = fake_tv::adb::SimulatedAdb::start(fake_tv::adb::AdbConfig::default()).await;
        let key = Arc::new(adb_client::Key::generate().expect("a key"));
        let options = adb_client::Options::new(key);
        let client = adb_client::Client::connect("127.0.0.1", tv.port(), options)
            .await
            .expect("connected");
        tv.close_connections();
        client.closed().await;
        let generation = generations(&identity, 8)[7];

        let commands = setup.commands.clone();
        let open = Command::Adb(AdbCommand::OpenApp {
            package: "com.netflix.ninja".to_owned(),
            activity: Some("com.netflix.ninja.MainActivity".to_owned()),
            fallback: "netflix://".to_owned(),
        });
        let sent = tokio::spawn(async move { commands.send(open).await });
        let queued = next_command(runner).await;
        let (id, route) = step_of(runner, queued).await;
        assert_eq!(route, Route::AdbOrRemote);
        runner.io.adb = Some(AdbLive { generation, client });
        let execute = Effect::Execute { generation, id };
        assert!(runner.execute(execute).await.is_ok());
        // Its end is another input of the task, not of this test.
        runner.io.adb = None;
        sent_result(runner).await;
        assert_eq!(sent.await.expect("a result"), Ok(()));
        assert!(setup.calls.take().contains(&"app netflix://".to_owned()));
        assert_eq!(tv.record().streams.len(), 0, "nothing was sent over ADB");
        drop(setup.target);
    }

    #[tokio::test]
    async fn every_sequencer_effect_is_executed() {
        // A subscriber of its own, so that the log lines of this test do not race with the
        // interest of the log test next to it.
        let _log = capture_async_log();
        let identity = generated();
        let mut setup = setup(&identity).await;
        let runner = &mut setup.runner;
        let used = Event::Use {
            wanted: true,
            woken: false,
        };
        assert!(runner.on_event(used).await.is_ok());
        while runner.io.session.is_none() {
            let input = runner.next().await;
            let event = runner.event(input).await;
            assert!(runner.on_events(event).await.is_ok());
        }
        let mut executed = [false; 3];
        let home = Command::Key {
            key: "HOME".parse().expect("a key"),
            direction: Direction::Short,
        };
        let runs = [
            Run::new(vec![Step::Check]),
            Run::new(Vec::new()),
            Run::from(home),
        ];
        for (n, run) in runs.into_iter().enumerate() {
            let (reply, result) = oneshot::channel();
            let id = ReplyId(1000 + n as u64);
            runner.replies.insert(id, reply);
            let now = Instant::now().into_std();
            let effects = runner.sequencer.submit(id, run, now);
            assert_eq!(effects.len(), 1, "{effects:?}");
            executed[sequenced(&effects[0])] = true;
            runner.follow.extend(effects);
            assert!(runner.on_events(None).await.is_ok());
            if n == 2 {
                sent_result(runner).await;
            }
            assert_eq!(result.await, Ok(Ok(())));
        }
        assert_eq!(executed, [true; 3]);
        let calls = setup.calls.take();
        let keys: Vec<&String> = calls.iter().filter(|c| c.starts_with("key")).collect();
        assert_eq!(keys, ["key 3"], "the check sent nothing");
        drop(setup.target);
    }

    #[tokio::test]
    async fn neither_the_identity_nor_its_fingerprint_is_logged() {
        let log = capture_async_log();
        let identity = generated();
        let mut setup = setup(&identity).await;
        let first = setup.runner.last_target.identity.expect("a fingerprint");

        // Used, connected, reported; then paired again, connected with the new identity.
        let runner = &mut setup.runner;
        let used = Event::Use {
            wanted: true,
            woken: false,
        };
        assert!(runner.on_event(used).await.is_ok());
        for _ in 0..2 {
            let input = runner.next().await;
            if let Some(event) = runner.event(input).await {
                assert!(runner.on_event(event).await.is_ok());
            }
        }
        let again = generated();
        setup.target.send_replace(tv(&again));
        let runner = &mut setup.runner;
        for _ in 0..3 {
            let input = runner.next().await;
            if let Some(event) = runner.event(input).await {
                assert!(runner.on_event(event).await.is_ok());
            }
        }
        let second = runner.last_target.identity.expect("a fingerprint");
        assert_ne!(first, second);
        assert!(runner.on_event(Event::Shutdown).await.is_ok());

        let text = log.text();
        assert!(text.contains(ID), "the log has lines of the TV: {text}");
        for secret in [&identity, &again] {
            let json = serde_json::to_value(secret).expect("json");
            for part in ["certificate", "key"] {
                let pem = json[part].as_str().expect("text");
                let body = pem.lines().nth(1).expect("a line of the PEM text");
                assert!(!text.contains(body), "{part} in the log");
            }
        }
        assert!(!text.contains("BEGIN"), "PEM text in the log");
        for Fingerprint(value) in [first, second] {
            assert!(!text.contains(&value.to_string()), "a fingerprint");
            assert!(!text.contains(&format!("{value:x}")), "a fingerprint");
        }
        let calls = setup.calls.take();
        assert_eq!(
            calls
                .iter()
                .filter(|call| call.starts_with("connect"))
                .count(),
            2,
            "{calls:?}"
        );
    }

    /// Design D2, D13 of the change adb-features: the machine gets the port and the mark of the
    /// record with a fingerprint of the key alone; the key is loaded once; one that does not load
    /// is no ADB and a line without its content.
    #[test]
    fn the_adb_member_of_a_tv_becomes_its_target() {
        let log = capture_async_log();
        let key = || {
            let key = adb_client::Key::generate().expect("a key");
            key.to_pkcs8_pem().to_string()
        };
        let (first, second) = (key(), key());
        let with = |adb: Adb| {
            let mut tv = Tv::new(ID);
            tv.set_adb(Some(adb));
            tv
        };
        let mut identities = Identities::default();
        assert_eq!(identities.target(&Tv::new(ID)).adb, None);

        let stored = Adb::new(first.clone(), 5555);
        let target = identities.target(&with(stored.clone())).adb.expect("ADB");
        assert_eq!((target.port, target.needs_authorisation), (5555, false));
        let loaded = identities.adb_loaded.clone().expect("loaded");
        assert_eq!(identities.find_adb(target.key), Some(&stored));

        // Another port and the mark: the same key, not loaded again.
        let mut moved = Adb::new(first.clone(), 5556);
        moved.set_needs_authorisation(true);
        let changed = identities.target(&with(moved)).adb.expect("ADB");
        assert_eq!((changed.port, changed.needs_authorisation), (5556, true));
        assert_eq!(changed.key, target.key);
        let again = identities.adb_loaded.clone().expect("loaded");
        assert!(Arc::ptr_eq(&loaded, &again));

        // Another key: another fingerprint, and the old one is not the stored key anymore.
        let other = identities.target(&with(Adb::new(second.clone(), 5555)));
        let other = other.adb.expect("ADB");
        assert_ne!(other.key, target.key);
        assert_eq!(identities.find_adb(target.key), None);

        // A key that does not load, and no member.
        let broken = Adb::new("-----BEGIN PRIVATE KEY-----\nc2VjcmV0", 5555);
        assert_eq!(identities.target(&with(broken)).adb, None);
        assert!(identities.adb_loaded.is_none());
        let text = log.text();
        assert_eq!(
            text.matches("the stored ADB key of the TV cannot be used")
                .count(),
            1,
            "{text}"
        );
        assert!(!text.contains("c2VjcmV0"), "{text}");
        assert!(!text.contains("BEGIN"), "{text}");
        assert_eq!(identities.target(&Tv::new(ID)).adb, None);
        assert!(identities.find_adb(other.key).is_none());
    }

    /// Design D9, D11 of the change voice-assistant; design D2 of the change voice-by-support:
    /// voice and push-to-talk are asked for exactly when the TV is stored as supporting voice.
    #[test]
    fn the_options_of_a_connection_follow_the_voice_support_and_the_device_profile() {
        let mut tv = Tv::new(ID);
        let off = session_options(&tv, &Profiles::built_in());
        assert!(!off.voice && !off.ptt, "{off:?}");
        assert_eq!(off.settle, androidtv_remote::session::START_SETTLE);
        assert_eq!(off.timeout, Options::default().timeout);

        // Push-to-talk support alone asks for nothing.
        tv.set_supports_push_to_talk(true);
        let ptt_only = session_options(&tv, &Profiles::built_in());
        assert!(!ptt_only.voice && !ptt_only.ptt, "{ptt_only:?}");

        tv.set_supports_voice(true);
        tv.set_manufacturer("Acme");
        let profile = br#"{"manufacturer": "Acme", "settle_ms": 0}"#;
        let profile = crate::profiles::parse("acme.json", profile).expect("a profile");
        let on = session_options(&tv, &Profiles::new(vec![profile.profile]));
        assert!(on.voice && on.ptt, "{on:?}");
        assert_eq!(on.settle, Duration::ZERO);
    }

    #[test]
    fn a_report_carries_what_changed() {
        let on = State {
            is_on: true,
            current_app: "com.example".to_owned(),
            volume: None,
        };
        let first = changes(None, &on).expect("a report");
        assert_eq!(
            first,
            Report {
                power: Some(true),
                app: Some("com.example".to_owned()),
                volume: None
            }
        );
        assert_eq!(changes(Some(&on), &on), None);
        let off = State {
            is_on: false,
            ..on.clone()
        };
        assert_eq!(
            changes(Some(&on), &off),
            Some(Report {
                power: Some(false),
                ..Report::default()
            })
        );
        let empty = changes(None, &State::default()).expect("the power");
        assert_eq!(empty.app, None);
    }
}
