//! The connection state machine of one TV (ADR 0003; design D2 to D8 of the change
//! device-connection).
//!
//! One [`Machine`] per TV decides everything that is policy for its connections: when to connect,
//! wait, retry, verify a rejection, search for a new address or stop; the mark "needs pairing";
//! what the SDK is told about the connection; whether a command can be sent; and the Google Cast
//! connection, the connection to the app service of an NVIDIA SHIELD (design D2 of the change
//! shield-apps) and the ADB connection (design D2 of the change adb-features), which all follow
//! the remote connection. It owns no socket, task, timer or clock: the
//! device task hands it [`Event`]s with the current time and executes the [`Effect`]s it returns,
//! in order, and sleeps until [`Machine::deadline`] to hand it an [`Event::Tick`].
//!
//! Every remote attempt, verification, search, Google Cast attempt, SHIELD attempt and ADB attempt
//! gets a new [`Generation`].
//! An event carries the generation of the I/O it comes from, and an event of a generation that is
//! not the current one of its part changes nothing, so a late result of an ended connection cannot
//! act.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use std::fmt;
use std::time::{Duration, Instant};

use adb_client::ErrorKind as AdbErrorKind;
use androidtv_remote::ErrorKind;
use androidtv_remote::session::Volume;
use shield_remote::ErrorKind as ShieldErrorKind;

use ucr_integration::supervisor::RetryPolicy;

/// How long one attempt of the remote connection may take before it is stopped and counts as
/// failed.
pub const ATTEMPT_LIMIT: Duration = Duration::from_secs(10);

/// How long the certificate at the address may take to be read after a rejection; a verification
/// that takes longer counts as rejected (design D5).
pub const VERIFY_LIMIT: Duration = Duration::from_secs(10);

/// How long a connection that adds voice support is not told to the SDK as connected: the record
/// that is written then connects once more, and a command the SDK passes on in between would be lost
/// (design D2 of the change voice-by-support). Told after it if no record came.
pub const VOICE_LIMIT: Duration = Duration::from_secs(1);

/// How long a used TV is without success before the first search for a new address (design D6).
pub const SEARCH_AFTER: Duration = Duration::from_secs(30);

/// The time between the starts of two searches. A search that still runs then is stopped and
/// started anew, so a search never lasts longer.
pub const SEARCH_INTERVAL: Duration = Duration::from_secs(30);

/// The most addresses of one search whose certificate is read.
pub const MAX_CANDIDATES: usize = 8;

/// How long one Google Cast attempt may take (`cast-media-info` "Attempt limited in time").
pub const CAST_ATTEMPT_LIMIT: Duration = Duration::from_secs(10);

/// How long one attempt of the SHIELD's connection may take: TCP, TLS and the greeting (design D2
/// of the change shield-apps).
pub const SHIELD_ATTEMPT_LIMIT: Duration = Duration::from_secs(10);

/// How long one ADB attempt may take: TCP, the TV's answer and the proof of the key (design D2 of
/// the change adb-features).
pub const ADB_ATTEMPT_LIMIT: Duration = Duration::from_secs(10);

/// The ADB connections in a row that end soon and are logged at info; further ones at debug.
pub const ADB_SHORT_LOGGED: u32 = 3;

/// The generation of one piece of I/O: a remote attempt and the session it leads to, a
/// verification, a search with its identifications, a Google Cast attempt and its connection, a
/// SHIELD attempt and its connection, or an ADB attempt and its connection.
/// Generations increase and are never reused within a machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Generation(u64);

impl Generation {
    /// The number, for logs.
    #[must_use]
    pub fn get(self) -> u64 {
        self.0
    }
}

impl fmt::Display for Generation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

/// A hash of the stored pairing identity, so that the machine sees a new pairing without holding
/// the identity. Never printed: its `Debug` hides the value (design D16).
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct Fingerprint(pub u64);

impl fmt::Debug for Fingerprint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Fingerprint(..)")
    }
}

/// The number the device task gives a command of an entity handler; the payload stays in the
/// task.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct CommandId(pub u64);

/// What the machine needs to know of the stored TV, as plain values (design D2, D11). The task
/// builds it from the record at the start and on every change and hands it in with
/// [`Event::Configured`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    /// The address to connect to: an IP address or a host name. Empty: not known, the TV is
    /// searched by its identifier.
    pub address: String,
    /// The TV's own identifier: the MAC address in its certificate, without separators.
    pub identifier: String,
    /// The fingerprint of the stored identity. `None`: no identity is stored, so the TV needs
    /// pairing and no attempt is made.
    pub identity: Option<Fingerprint>,
    /// Whether the option "Google Cast media information" is enabled.
    pub cast: bool,
    /// The stored mark "needs pairing".
    pub needs_pairing: bool,
    /// Whether the record knows the manufacturer; if not, it is stored at the next connection.
    pub manufacturer_known: bool,
    /// Whether the record says that the TV supports voice: a connection asks the TV for voice and
    /// push-to-talk with it, and a change connects again (design D9 of the change
    /// voice-assistant, design D2 of the change voice-by-support). A connection whose TV offers
    /// voice while it is not set stores the support; the machine does not set it itself.
    pub voice: bool,
    /// Whether the record says that the TV offers push-to-talk; compared at every connection
    /// (design D17 of the change voice-assistant).
    pub push_to_talk: bool,
    /// The fingerprint of the stored SHIELD identity (design D2 of the change shield-apps).
    /// `None`: the TV is not paired for the SHIELD's apps, and the SHIELD's service is not
    /// connected.
    pub shield: Option<Fingerprint>,
    /// The stored mark of the SHIELD pairing: the SHIELD no longer knows it.
    pub shield_needs_pairing: bool,
    /// What is stored for ADB (design D2 of the change adb-features). `None`: the TV has no ADB,
    /// or its key cannot be used, and ADB is not connected.
    pub adb: Option<AdbTarget>,
    /// The stored version of the TV's Android TV Remote Service; empty while unknown. Compared at
    /// every connection (design D9 of the change voice-by-support).
    pub remote_service_version: String,
    /// The stored Android version of the TV; empty while unknown. Compared at every connection.
    pub os_version: String,
    /// The reconnection settings of the TV: the delays of all its connections (design D1 of the
    /// change reconnect-policy).
    pub reconnect: Reconnect,
}

/// What the machine needs to know of the stored ADB member of a TV (design D2 of the change
/// adb-features).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AdbTarget {
    /// The fingerprint of the stored key.
    pub key: Fingerprint,
    /// The TV's ADB port.
    pub port: u16,
    /// The stored mark: the TV does not know the key.
    pub needs_authorisation: bool,
    /// How often the user set ADB up again with this key: another count starts ADB over.
    pub set_ups: u32,
}

/// The reconnection settings of a TV as plain values, from which the machine builds the SDK's
/// [`RetryPolicy`] (design D1 of the change reconnect-policy). The factor is kept in tenths so
/// that a [`Target`] can be compared exactly.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Reconnect {
    /// The delay before the second attempt.
    pub initial: Duration,
    /// The longest delay between two attempts.
    pub max: Duration,
    /// How much a delay grows after each further failed attempt, in tenths: 20 is twice as long.
    pub factor_tenths: u8,
}

impl Reconnect {
    /// The settings of whole milliseconds and tenths, as the record of a TV holds them.
    #[must_use]
    pub fn from_millis(initial_ms: u16, max_ms: u32, factor_tenths: u8) -> Self {
        Self {
            initial: Duration::from_millis(initial_ms.into()),
            max: Duration::from_millis(max_ms.into()),
            factor_tenths,
        }
    }

    /// The SDK's retry policy with these delays and this factor; the jitter, the stable uptime
    /// and the least gap between two attempts stay the SDK's.
    #[must_use]
    pub fn policy(&self) -> RetryPolicy {
        RetryPolicy::default()
            .with_backoff(self.initial, self.max)
            .with_factor(f64::from(self.factor_tenths) / 10.0)
    }
}

/// What a ready session tells about the TV.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TvInfo {
    /// The manufacturer the TV reports; empty if it reports none.
    pub manufacturer: String,
    /// The model the TV reports; empty if it reports none.
    pub model: String,
    /// The identifier in the certificate the TV presented, if it could be read.
    pub identifier: Option<String>,
    /// Whether the TV granted voice on the connection.
    pub voice: bool,
    /// Whether the TV granted push-to-talk on the connection.
    pub push_to_talk: bool,
    /// Whether the TV offers push-to-talk, whether or not it was asked for.
    pub offers_push_to_talk: bool,
    /// Whether the TV offers voice, whether or not it was asked for (design D1 of the change
    /// voice-by-support).
    pub offers_voice: bool,
    /// The version of its Android TV Remote Service the TV reports; empty if it reports none.
    pub remote_service_version: String,
    /// The Android version the TV reports; empty if it reports none.
    pub os_version: String,
}

/// What the TV reported on the current session: only the fields that changed.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Report {
    /// Whether the TV is on.
    pub power: Option<bool>,
    /// The package name of the app in the foreground.
    pub app: Option<String>,
    /// The volume.
    pub volume: Option<Volume>,
}

/// Which connection a command needs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Route {
    /// The remote service: keys, app links.
    Remote,
    /// Google Cast: seek.
    Cast,
    /// Google Cast while it can change the volume (design D3 of the change cast-media-info):
    /// `volume`.
    CastVolume,
    /// Google Cast while it can change the volume, else the remote service: a volume step and
    /// the mute toggle with "Google Cast volume".
    CastVolumeOrKey,
    /// The SHIELD's app service while it is connected, else the remote service if the command
    /// has a fallback: the launch of a SHIELD app (design D5 of the change shield-apps).
    ShieldOrLink {
        /// Whether the command has a link or a package to open on the remote service.
        fallback: bool,
    },
    /// ADB only: a command without another way (design D6 of the change adb-features).
    Adb,
    /// ADB while it is connected, else the remote service: a command that has a key or a link for
    /// it (design D6 of the change adb-features).
    AdbOrRemote,
}

/// What happened, for [`Machine::on_event`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// The SDK's `Wanted` changed: whether a Remote uses the TV, and whether one started to use
    /// it (a wake). A wake that comes with the change to wanted is given once, in one event.
    Use {
        /// Whether a Remote uses the TV.
        wanted: bool,
        /// Whether a Remote started to use the TV since the last event.
        woken: bool,
    },
    /// The stored TV, at the start and after every change.
    Configured(Target),
    /// The attempt of this generation returned a ready session.
    AttemptSucceeded {
        /// The generation of the attempt.
        generation: Generation,
        /// What the session tells about the TV.
        info: TvInfo,
    },
    /// The attempt of this generation failed with an error of this kind.
    AttemptFailed {
        /// The generation of the attempt.
        generation: Generation,
        /// `Error::kind()` of the protocol crate.
        kind: ErrorKind,
    },
    /// The session of this generation ended for a reason of this kind.
    ConnectionEnded {
        /// The generation of the session.
        generation: Generation,
        /// `Error::kind()` of the end reason.
        kind: ErrorKind,
    },
    /// The session of this generation reported a change.
    Report {
        /// The generation of the session.
        generation: Generation,
        /// The changed fields.
        report: Report,
    },
    /// The certificate at an address was read, for a verification or a search.
    Identified {
        /// The generation of the verification or the search.
        generation: Generation,
        /// The address that was read.
        address: String,
        /// The identifier in the certificate; `None` when it could not be read.
        identifier: Option<String>,
    },
    /// The search of this generation returned these addresses. A failed search returns none.
    SearchFinished {
        /// The generation of the search.
        generation: Generation,
        /// The addresses of the services found.
        addresses: Vec<String>,
    },
    /// An entity handler sent a command.
    Command {
        /// The number the task gave the command.
        id: CommandId,
        /// The connection the command needs.
        route: Route,
    },
    /// The Google Cast attempt of this generation is connected.
    CastConnected {
        /// The generation of the Google Cast attempt.
        generation: Generation,
    },
    /// The Google Cast attempt or connection of this generation failed or ended.
    CastEnded {
        /// The generation of the Google Cast attempt.
        generation: Generation,
    },
    /// The Google Cast connection of this generation reported a new snapshot; the snapshot stays
    /// in the task (design D3 of the change cast-media-info).
    CastReport {
        /// The generation of the Google Cast connection.
        generation: Generation,
        /// Whether Google Cast can change the volume now: it reports a level, and its control
        /// type is not `fixed`.
        volume: bool,
    },
    /// The SHIELD attempt of this generation is connected (design D2 of the change
    /// shield-apps).
    ShieldConnected {
        /// The generation of the SHIELD attempt.
        generation: Generation,
    },
    /// The SHIELD attempt or connection of this generation failed or ended.
    ShieldEnded {
        /// The generation of the SHIELD attempt.
        generation: Generation,
        /// `Error::kind()` of the SHIELD's protocol crate.
        kind: ShieldErrorKind,
    },
    /// The ADB attempt of this generation is connected: the TV knows the key (design D2 of the
    /// change adb-features).
    AdbConnected {
        /// The generation of the ADB attempt.
        generation: Generation,
    },
    /// The ADB attempt or connection of this generation failed or ended.
    AdbEnded {
        /// The generation of the ADB attempt.
        generation: Generation,
        /// `Error::kind()` of the ADB client.
        kind: AdbErrorKind,
    },
    /// The deadline passed.
    Tick,
    /// The task ends. Every later event gives no effect.
    Shutdown,
}

/// What the SDK is told about the connection (`DeviceHandle::set_connection`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Link {
    /// An attempt runs; the entities stay as they were.
    Connecting,
    /// A ready session.
    Connected,
    /// The TV cannot be reached; the entities are unavailable.
    Unreachable,
    /// Not connected because nobody uses the TV; the entities keep their state.
    Disconnected,
}

/// What the task writes into the stored TV, each in place (design D11).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Store {
    /// Set or remove the mark "needs pairing", only while the stored identity is still the one
    /// with this fingerprint.
    NeedsPairing {
        /// Whether the TV needs pairing.
        needs: bool,
        /// The identity the attempt used.
        identity: Fingerprint,
    },
    /// The TV was found at this address.
    Address(String),
    /// Manufacturer and model the TV reported, while the record has none.
    DeviceInfo {
        /// The manufacturer.
        manufacturer: String,
        /// The model.
        model: String,
    },
    /// Whether the TV offers push-to-talk, when it differs from the record (design D17 of the
    /// change voice-assistant).
    PushToTalk(bool),
    /// The TV offers voice and the record says it does not support it: store that it does
    /// (design D1 of the change voice-by-support). There is no effect that removes it.
    SupportsVoice,
    /// The versions the TV reported, when one that is not empty differs from the record (design
    /// D9 of the change voice-by-support). An empty version leaves the stored one.
    Versions {
        /// The version of the TV's Android TV Remote Service.
        remote_service_version: String,
        /// The TV's Android version.
        os_version: String,
    },
    /// Set the mark of the SHIELD pairing, only while the stored SHIELD identity is still the
    /// one with this fingerprint (design D2 of the change shield-apps).
    ShieldNeedsPairing {
        /// The SHIELD identity the attempt used.
        identity: Fingerprint,
    },
    /// Set the mark of the ADB member, only while the stored key is still the one with this
    /// fingerprint (design D2 of the change adb-features).
    AdbNeedsAuthorisation {
        /// The key the attempt used.
        key: Fingerprint,
    },
}

/// What the task passes to the view of the entities (design D13), in order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Present {
    /// A session is ready.
    Connected(TvInfo),
    /// The ready session reported a change.
    Report(Report),
    /// The session ended; the machine reconnects.
    Ended,
    /// The session was closed because nobody uses the TV, or the task ends.
    Released,
    /// The Google Cast connection of this generation reported a snapshot (design D3 of the
    /// change cast-media-info).
    Cast {
        /// The generation of the Google Cast connection.
        generation: Generation,
    },
    /// Google Cast ended and is not re-opened at once: what it showed is cleared.
    CastLost,
}

/// Why a command is answered at once instead of sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rejection {
    /// No usable connection (503 service unavailable).
    NotConnected,
    /// The TV needs pairing (409 conflict).
    NeedsPairing,
    /// The remote connection is up, but the SHIELD's app service is not connected and the
    /// command has no fallback (503 service unavailable, design D5 of the change shield-apps).
    ShieldNotConnected,
    /// The remote connection is up, but ADB is not connected and the command has no other way
    /// (503 service unavailable, design D6 of the change adb-features).
    AdbNotConnected,
}

/// Why an attempt failed, for a log line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reason {
    /// The protocol crate's kind of the error.
    Error(ErrorKind),
    /// The attempt took longer than [`ATTEMPT_LIMIT`].
    TimedOut,
    /// Another device answered at the address (design D5).
    OtherDevice,
}

/// What is worth a log line (design D16). The task chooses the level; nothing here is secret.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Notice {
    /// An attempt starts (debug).
    Attempt {
        /// The address of the attempt.
        address: String,
    },
    /// The next attempt waits (debug).
    Delay {
        /// How long, from now.
        delay: Duration,
    },
    /// The first failed attempt in a row (info).
    Unreachable {
        /// Why it failed.
        reason: Reason,
    },
    /// Connected after the TV was unreachable (info).
    Reachable,
    /// An established connection ended (info).
    Lost {
        /// Why it ended.
        reason: ErrorKind,
        /// Whether it was up long enough to start the delays over.
        stable: bool,
    },
    /// The TV rejected the identity; the certificate at the address is read (debug).
    Verifying {
        /// The address.
        address: String,
    },
    /// The identity was rejected: the TV is marked as needing pairing and the attempts stop
    /// (warn).
    IdentityRejected,
    /// Another device answered at the address of the TV (info).
    OtherDevice {
        /// The address.
        address: String,
        /// The identifier of the other device.
        identifier: String,
    },
    /// The certificate of the connected TV carries another identifier than the stored one; the
    /// connection is kept (warn).
    OtherIdentifier {
        /// The identifier in the certificate.
        identifier: String,
    },
    /// The stored identity cannot be used; once per identity (error).
    IdentityUnusable,
    /// No identity is stored; the TV needs pairing; once per identity (warn).
    NoIdentity,
    /// A search for the TV starts (debug).
    Searching,
    /// The TV was found at a new address (info).
    AddressFound {
        /// The new address.
        address: String,
    },
    /// Google Cast is connected (info).
    CastConnected,
    /// A Google Cast attempt failed: the first in a row (info), or a further one (debug), so
    /// that a TV without Google Cast fills no log.
    CastFailed {
        /// Whether it is the first failure since Google Cast was connected.
        first: bool,
        /// Whether it took longer than [`CAST_ATTEMPT_LIMIT`].
        timed_out: bool,
    },
    /// An established Google Cast connection ended (info).
    CastLost {
        /// Whether it was up long enough to be opened again at once.
        stable: bool,
    },
    /// The SHIELD's app service is connected (info).
    ShieldConnected,
    /// A SHIELD attempt failed: the first in a row (info), or a further one (debug).
    ShieldFailed {
        /// Whether it is the first failure since the SHIELD's service was connected.
        first: bool,
        /// Why: `None` when it took longer than [`SHIELD_ATTEMPT_LIMIT`].
        kind: Option<ShieldErrorKind>,
    },
    /// An established connection to the SHIELD's service ended (info).
    ShieldLost {
        /// Why it ended.
        kind: ShieldErrorKind,
        /// Whether it was up long enough to be opened again at once.
        stable: bool,
    },
    /// The SHIELD answered "not paired": no attempt until it is paired again (info).
    ShieldNotPaired,
    /// ADB is connected (info; debug for one that is `quiet`).
    AdbConnected {
        /// Whether the last [`ADB_SHORT_LOGGED`] connections all ended soon.
        quiet: bool,
    },
    /// An ADB attempt failed while the TV is on: the first in a row (info), or a further one
    /// (debug), since a TV without ADB is tried without an end.
    AdbFailed {
        /// Whether it is the first failure since ADB was connected or its settings changed.
        /// Never after connections that are `quiet`.
        first: bool,
        /// Why: `None` when it took longer than [`ADB_ATTEMPT_LIMIT`].
        kind: Option<AdbErrorKind>,
    },
    /// An established ADB connection ended while the TV is on (info). A TV that ends it soon again
    /// and again would fill the log: after [`ADB_SHORT_LOGGED`] in a row it is debug.
    AdbLost {
        /// Why it ended.
        kind: AdbErrorKind,
        /// The connections in a row that ended soon, this one included; 0 for one that was up
        /// long enough to start the delays over.
        short: u32,
    },
    /// An ADB attempt or connection ended while the TV is off: no failure, and nothing follows
    /// before the TV is on (debug).
    AdbAsleep {
        /// Why: `None` when an attempt took longer than [`ADB_ATTEMPT_LIMIT`].
        kind: Option<AdbErrorKind>,
    },
    /// The TV does not know the ADB key: no attempt until ADB is set up again (warn).
    AdbNotAuthorised,
    /// The TV's ADB port asks for TLS: no attempt until the remote connection is opened the next
    /// time (info).
    AdbTlsRequired,
}

/// What the task does, in the order returned.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Effect {
    /// Tell the SDK (`set_connection`). Never repeats the value sent before.
    Link(Link),
    /// Start an attempt to this address with the current identity and options.
    Connect {
        /// The generation of the attempt and of its session.
        generation: Generation,
        /// The address.
        address: String,
    },
    /// End every piece of I/O of this generation: an attempt, a session, a verification, a
    /// search with its identifications, a Google Cast, SHIELD or ADB attempt or connection, and
    /// the commands in flight on it.
    Stop {
        /// The generation.
        generation: Generation,
    },
    /// Read the identifier in the certificate of the device at this address (pairing port).
    Identify {
        /// The generation of the verification or the search.
        generation: Generation,
        /// The address.
        address: String,
    },
    /// Search the network for Android TV devices.
    Search {
        /// The generation of the search.
        generation: Generation,
    },
    /// Write into the stored TV.
    Store(Store),
    /// Pass to the view of the entities.
    Present(Present),
    /// Send the command on the connection of this generation.
    Execute {
        /// The generation of the session, or of the Google Cast, SHIELD or ADB connection.
        generation: Generation,
        /// The command.
        id: CommandId,
    },
    /// Answer the command at once.
    Answer {
        /// The command.
        id: CommandId,
        /// Why it is not sent.
        rejection: Rejection,
    },
    /// Open a Google Cast connection to this address.
    OpenCast {
        /// The generation of the Google Cast attempt and its connection.
        generation: Generation,
        /// The address of the remote connection.
        address: String,
    },
    /// Open a connection to the SHIELD's app service at this address with the stored SHIELD
    /// identity (design D2 of the change shield-apps).
    OpenShield {
        /// The generation of the SHIELD attempt and its connection.
        generation: Generation,
        /// The address of the remote connection.
        address: String,
    },
    /// Open an ADB connection to this address with the stored key, without offering the key to the
    /// TV (design D2 of the change adb-features).
    OpenAdb {
        /// The generation of the ADB attempt and its connection.
        generation: Generation,
        /// The address of the remote connection.
        address: String,
        /// The TV's ADB port.
        port: u16,
    },
    /// Write a log line.
    Notice(Notice),
}

/// One attempt of the remote connection.
#[derive(Debug, Clone)]
struct Attempt {
    generation: Generation,
    started: Instant,
    /// A wake, a new identity or a found address came while it ran: if it fails, the next
    /// attempt follows at once.
    retry_at_once: bool,
    address: String,
    identity: Fingerprint,
}

/// The verification of a rejection (design D5).
#[derive(Debug, Clone)]
struct Verification {
    generation: Generation,
    started: Instant,
    /// The rejected attempt.
    attempt: Attempt,
}

/// The remote connection (design D3).
#[derive(Debug, Clone)]
enum Remote {
    /// Not wanted.
    Idle,
    /// An attempt runs.
    Connecting(Attempt),
    /// The identity was rejected; the certificate at the address is read.
    Verifying(Verification),
    /// A ready session.
    Connected {
        generation: Generation,
        since: Instant,
        address: String,
    },
    /// The delay before the next attempt; `None` until an address is known.
    Waiting { until: Option<Instant> },
    /// The identity was rejected, or there is none: no attempt until a wake or a new identity.
    Stopped,
}

/// The search for a new address (design D6).
#[derive(Debug, Default)]
struct Search {
    running: Option<SearchRun>,
    last_start: Option<Instant>,
    /// A search was asked for at this time, before the regular one.
    requested: Option<Instant>,
}

#[derive(Debug)]
struct SearchRun {
    generation: Generation,
    /// Whether the addresses came back.
    listed: bool,
    /// The candidates whose certificate is still read.
    pending: Vec<String>,
}

/// The Google Cast connection (design D8).
#[derive(Debug, Clone, Copy)]
enum CastState {
    /// Not opened: the option is off, or the remote connection is not up.
    Off,
    Connecting {
        generation: Generation,
        started: Instant,
    },
    Connected {
        generation: Generation,
        since: Instant,
    },
    Waiting {
        until: Instant,
    },
    /// The TV is off: wait until it reports that it is on.
    Asleep,
}

#[derive(Debug)]
struct Cast {
    state: CastState,
    failed: u32,
    last_end: Option<Instant>,
    /// Whether the connected Google Cast can change the volume now (design D3 of the change
    /// cast-media-info).
    volume: bool,
    /// Whether the view was given a snapshot since it was last told that Google Cast is lost.
    shown: bool,
    /// Whether attempts failed since Google Cast was last connected, for the log.
    failing: bool,
}

/// The connection to the SHIELD's app service (design D2 of the change shield-apps).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ShieldState {
    /// Not wanted: no SHIELD identity, or the remote connection is not up.
    Off,
    Connecting {
        generation: Generation,
        started: Instant,
    },
    Connected {
        generation: Generation,
        since: Instant,
    },
    Waiting {
        until: Instant,
    },
    /// The SHIELD answered "not paired", or the stored pairing carries the mark: no attempt
    /// until a new SHIELD identity.
    Stopped,
}

#[derive(Debug)]
struct Shield {
    state: ShieldState,
    failed: u32,
    last_end: Option<Instant>,
    /// Whether attempts failed since the SHIELD's service was last connected, for the log.
    failing: bool,
}

impl Shield {
    fn new(target: &Target) -> Self {
        let state = if target.shield.is_some() && target.shield_needs_pairing {
            ShieldState::Stopped
        } else {
            ShieldState::Off
        };
        Self {
            state,
            failed: 0,
            last_end: None,
            failing: false,
        }
    }
}

/// Why ADB is not tried anymore.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AdbStop {
    /// The TV does not know the key, or the stored member carries the mark: until a changed
    /// member.
    NotAuthorised,
    /// The TV's port asks for TLS: until the remote connection is opened the next time, or a
    /// changed member.
    TlsRequired,
}

/// The ADB connection (design D2 of the change adb-features).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AdbState {
    /// Not wanted: no ADB member, or the remote connection is not up.
    Off,
    Connecting {
        generation: Generation,
        started: Instant,
        /// The key of this attempt: the only one its result may mark.
        key: Fingerprint,
    },
    Connected {
        generation: Generation,
        since: Instant,
    },
    /// After a failure, or the gap to the end of the last attempt. Never while the TV is off.
    Waiting {
        until: Instant,
    },
    /// The connection ended, failed or was not opened while the TV is off: opened when the TV
    /// reports that it is on.
    Asleep,
    Stopped(AdbStop),
}

#[derive(Debug)]
struct Adb {
    state: AdbState,
    failed: u32,
    last_end: Option<Instant>,
    /// Whether attempts failed since ADB was last connected, for the log.
    failing: bool,
    /// The connections in a row that ended soon while the TV was on, for the log.
    short: u32,
}

impl Adb {
    fn new(target: &Target) -> Self {
        Self {
            state: Self::unopened(target.adb),
            failed: 0,
            last_end: None,
            failing: false,
            short: 0,
        }
    }

    /// Whether the connections end soon again and again, so that they are logged at debug.
    fn quiet(&self) -> bool {
        self.short >= ADB_SHORT_LOGGED
    }

    /// The state before anything was opened for this member.
    fn unopened(member: Option<AdbTarget>) -> AdbState {
        match member {
            Some(member) if member.needs_authorisation => AdbState::Stopped(AdbStop::NotAuthorised),
            _ => AdbState::Off,
        }
    }
}

impl Default for Cast {
    fn default() -> Self {
        Self {
            state: CastState::Off,
            failed: 0,
            last_end: None,
            volume: false,
            shown: false,
            failing: false,
        }
    }
}

/// The connection state machine of one TV. See the [module](self).
pub struct Machine {
    target: Target,
    /// The SDK's retry policy with the TV's reconnection settings: the delays, the gap between
    /// attempts, a stable connection. Built anew when the settings change.
    policy: RetryPolicy,
    /// The source of the `sample` of [`RetryPolicy::delay`].
    jitter: Box<dyn FnMut() -> f64 + Send>,
    /// The last generation given out.
    generations: u64,
    wanted: bool,
    remote: Remote,
    /// Failed attempts in a row.
    failed: u32,
    /// When the last attempt or connection ended, for the gap between attempts.
    last_end: Option<Instant>,
    /// Since when the used TV is without success, for the search.
    unsuccessful_since: Option<Instant>,
    /// What the SDK is told when nobody uses the TV (design D7).
    settled: Link,
    /// What the SDK was told last.
    link: Option<Link>,
    /// The mark "needs pairing".
    marked: bool,
    /// Whether the identity's problem was logged already.
    noticed: bool,
    search: Search,
    /// The TV reported that it is off, on the current remote connection: Google Cast and ADB are
    /// not opened then.
    tv_off: bool,
    cast: Cast,
    shield: Shield,
    adb: Adb,
    /// After [`Event::Shutdown`].
    ended: bool,
}

impl fmt::Debug for Machine {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Machine")
            .field("target", &self.target)
            .field("wanted", &self.wanted)
            .field("remote", &self.remote)
            .field("failed", &self.failed)
            .field("marked", &self.marked)
            .field("search", &self.search)
            .field("cast", &self.cast)
            .field("shield", &self.shield)
            .field("adb", &self.adb)
            .field("ended", &self.ended)
            .finish_non_exhaustive()
    }
}

impl Machine {
    /// A machine for the stored TV, not wanted, with this source of the jitter: values in
    /// `0.0..1.0` ([`super::retry::jitter`] in production), the `sample` of the SDK's
    /// [`RetryPolicy::delay`].
    #[must_use]
    pub fn new(target: Target, jitter: impl FnMut() -> f64 + Send + 'static) -> Self {
        Self {
            marked: target.needs_pairing,
            shield: Shield::new(&target),
            adb: Adb::new(&target),
            policy: target.reconnect.policy(),
            target,
            jitter: Box::new(jitter),
            generations: 0,
            wanted: false,
            remote: Remote::Idle,
            failed: 0,
            last_end: None,
            unsuccessful_since: None,
            settled: Link::Disconnected,
            link: None,
            noticed: false,
            search: Search::default(),
            tv_off: false,
            cast: Cast::default(),
            ended: false,
        }
    }

    /// Handles one event at `now` and returns what to do, in order.
    ///
    /// Deadlines that have passed act first, with every event, so [`Machine::deadline`] is never
    /// in the past afterwards. After [`Event::Shutdown`] nothing is returned.
    pub fn on_event(&mut self, event: Event, now: Instant) -> Vec<Effect> {
        let mut out = Vec::new();
        if self.ended {
            return out;
        }
        self.expire(now, &mut out);
        match event {
            Event::Use { wanted, woken } => self.on_use(wanted, woken, now, &mut out),
            Event::Configured(target) => self.on_configured(target, now, &mut out),
            Event::AttemptSucceeded { generation, info } => {
                self.on_succeeded(generation, info, now, &mut out);
            }
            Event::AttemptFailed { generation, kind } => {
                self.on_failed(generation, kind, now, &mut out);
            }
            Event::ConnectionEnded { generation, kind } => {
                self.on_ended(generation, kind, now, &mut out);
            }
            Event::Report { generation, report } => {
                self.on_report(generation, report, now, &mut out)
            }
            Event::Identified {
                generation,
                address,
                identifier,
            } => self.on_identified(generation, address, identifier, now, &mut out),
            Event::SearchFinished {
                generation,
                addresses,
            } => self.on_search_finished(generation, addresses, &mut out),
            Event::Command { id, route } => self.on_command(id, route, &mut out),
            Event::CastConnected { generation } => {
                self.on_cast_connected(generation, now, &mut out);
            }
            Event::CastEnded { generation } => self.on_cast_ended(generation, now, &mut out),
            Event::CastReport { generation, volume } => {
                self.on_cast_report(generation, volume, &mut out);
            }
            Event::ShieldConnected { generation } => {
                self.on_shield_connected(generation, now, &mut out);
            }
            Event::ShieldEnded { generation, kind } => {
                self.on_shield_ended(generation, kind, now, &mut out);
            }
            Event::AdbConnected { generation } => {
                self.on_adb_connected(generation, now, &mut out);
            }
            Event::AdbEnded { generation, kind } => {
                self.on_adb_ended(generation, kind, now, &mut out);
            }
            Event::Tick => {}
            Event::Shutdown => {
                self.shutdown(now, &mut out);
                return out;
            }
        }
        self.expire(now, &mut out);
        out
    }

    /// When the machine wants the next [`Event::Tick`]: the earliest of the attempt limit, the end
    /// of the delay, the verification limit, the next search, and the attempt limits and delays
    /// of Google Cast, the SHIELD and ADB. `None` when nothing is timed, and after
    /// [`Event::Shutdown`].
    #[must_use]
    pub fn deadline(&self) -> Option<Instant> {
        if self.ended {
            return None;
        }
        let remote = match &self.remote {
            Remote::Connecting(attempt) => Some(attempt.started + ATTEMPT_LIMIT),
            Remote::Verifying(verification) => Some(verification.started + VERIFY_LIMIT),
            Remote::Waiting { until } => *until,
            // Not told yet, since it adds voice support.
            Remote::Connected { since, .. } if self.link != Some(Link::Connected) => {
                Some(*since + VOICE_LIMIT)
            }
            Remote::Idle | Remote::Connected { .. } | Remote::Stopped => None,
        };
        let cast = match self.cast.state {
            CastState::Connecting { started, .. } => Some(started + CAST_ATTEMPT_LIMIT),
            CastState::Waiting { until } => Some(until),
            CastState::Off | CastState::Connected { .. } | CastState::Asleep => None,
        };
        let shield = match self.shield.state {
            ShieldState::Connecting { started, .. } => Some(started + SHIELD_ATTEMPT_LIMIT),
            ShieldState::Waiting { until } => Some(until),
            ShieldState::Off | ShieldState::Connected { .. } | ShieldState::Stopped => None,
        };
        let adb = match self.adb.state {
            AdbState::Connecting { started, .. } => Some(started + ADB_ATTEMPT_LIMIT),
            AdbState::Waiting { until } => Some(until),
            AdbState::Off
            | AdbState::Connected { .. }
            | AdbState::Asleep
            | AdbState::Stopped(_) => None,
        };
        [remote, self.search_due(), cast, shield, adb]
            .into_iter()
            .flatten()
            .min()
    }

    /// Whether the machine has ended ([`Event::Shutdown`]).
    #[must_use]
    pub fn has_ended(&self) -> bool {
        self.ended
    }

    // --- the remote connection (design D3, D4, D7) ---------------------------------------------

    fn generation(&mut self) -> Generation {
        self.generations += 1;
        Generation(self.generations)
    }

    fn link(&mut self, link: Link, out: &mut Vec<Effect>) {
        if self.link != Some(link) {
            self.link = Some(link);
            out.push(Effect::Link(link));
        }
    }

    fn is_connected(&self) -> bool {
        matches!(self.remote, Remote::Connected { .. })
    }

    /// "Make an attempt": at once, or after the gap to the end of the last one.
    fn attempt(&mut self, now: Instant, out: &mut Vec<Effect>) {
        let Some(identity) = self.target.identity else {
            if !self.noticed {
                self.noticed = true;
                out.push(Effect::Notice(Notice::NoIdentity));
            }
            self.stop(out);
            return;
        };
        if self.target.address.is_empty() {
            // Nothing to connect to: search for the TV at once, and every interval after.
            self.remote = Remote::Waiting { until: None };
            self.unsuccessful_since.get_or_insert(now);
            self.search.requested.get_or_insert(now);
            self.settled = Link::Unreachable;
            self.link(Link::Unreachable, out);
            return;
        }
        if let Some(end) = self.last_end
            && now < end + self.policy.min_gap()
        {
            self.remote = Remote::Waiting {
                until: Some(end + self.policy.min_gap()),
            };
            return;
        }
        let generation = self.generation();
        let address = self.target.address.clone();
        self.remote = Remote::Connecting(Attempt {
            generation,
            started: now,
            retry_at_once: false,
            address: address.clone(),
            identity,
        });
        self.link(Link::Connecting, out);
        out.push(Effect::Notice(Notice::Attempt {
            address: address.clone(),
        }));
        out.push(Effect::Connect {
            generation,
            address,
        });
    }

    /// After a failed attempt: wait the delay from its start, or try again at once.
    fn fail(&mut self, attempt: &Attempt, reason: Reason, now: Instant, out: &mut Vec<Effect>) {
        self.failed += 1;
        self.unsuccessful_since.get_or_insert(now);
        self.settled = Link::Unreachable;
        self.link(Link::Unreachable, out);
        if self.failed == 1 {
            out.push(Effect::Notice(Notice::Unreachable { reason }));
        }
        if attempt.retry_at_once {
            self.failed = 0;
            self.attempt(now, out);
            return;
        }
        let delay = self.delay(self.failed);
        let mut until = attempt.started + delay;
        if let Some(end) = self.last_end {
            until = until.max(end + self.policy.min_gap());
        }
        let until = until.max(now);
        out.push(Effect::Notice(Notice::Delay { delay: until - now }));
        self.remote = Remote::Waiting { until: Some(until) };
    }

    /// No attempt until a wake or a new identity.
    fn stop(&mut self, out: &mut Vec<Effect>) {
        self.remote = Remote::Stopped;
        self.unsuccessful_since = None;
        self.stop_search(out);
        self.settled = Link::Unreachable;
        self.link(Link::Unreachable, out);
    }

    /// Ends the I/O of the remote connection: an attempt, a verification or a session.
    fn stop_remote(&mut self, now: Instant, out: &mut Vec<Effect>) {
        match &self.remote {
            Remote::Connecting(attempt) => {
                out.push(Effect::Stop {
                    generation: attempt.generation,
                });
                self.last_end = Some(now);
            }
            Remote::Verifying(verification) => out.push(Effect::Stop {
                generation: verification.generation,
            }),
            Remote::Connected { generation, .. } => {
                out.push(Effect::Stop {
                    generation: *generation,
                });
                self.last_end = Some(now);
            }
            Remote::Idle | Remote::Waiting { .. } | Remote::Stopped => {}
        }
    }

    fn on_use(&mut self, wanted: bool, woken: bool, now: Instant, out: &mut Vec<Effect>) {
        if !wanted {
            if self.wanted {
                self.release(now, out);
            }
            return;
        }
        self.wanted = true;
        match &mut self.remote {
            Remote::Idle => {
                self.failed = 0;
                self.attempt(now, out);
            }
            Remote::Waiting { .. } | Remote::Stopped if woken => {
                self.failed = 0;
                self.attempt(now, out);
            }
            Remote::Connecting(attempt) if woken => attempt.retry_at_once = true,
            Remote::Verifying(verification) if woken => verification.attempt.retry_at_once = true,
            _ => {}
        }
    }

    /// Nobody uses the TV: stop everything and tell the SDK what it settled on (design D7).
    fn release(&mut self, now: Instant, out: &mut Vec<Effect>) {
        let was_connected = self.is_connected();
        self.stop_cast(now, out);
        self.stop_shield(now, out);
        self.stop_adb(now, out);
        self.stop_search(out);
        self.stop_remote(now, out);
        if was_connected {
            self.settled = Link::Disconnected;
            self.failed = 0;
        }
        self.wanted = false;
        self.remote = Remote::Idle;
        self.unsuccessful_since = None;
        self.link(self.settled, out);
        if was_connected {
            out.push(Effect::Present(Present::Released));
        }
    }

    fn shutdown(&mut self, now: Instant, out: &mut Vec<Effect>) {
        let was_connected = self.is_connected();
        self.stop_cast(now, out);
        self.stop_shield(now, out);
        self.stop_adb(now, out);
        self.stop_search(out);
        self.stop_remote(now, out);
        if was_connected {
            out.push(Effect::Present(Present::Released));
        }
        self.remote = Remote::Idle;
        self.wanted = false;
        self.ended = true;
    }

    fn on_configured(&mut self, target: Target, now: Instant, out: &mut Vec<Effect>) {
        let old = std::mem::replace(&mut self.target, target);
        // Other reconnection settings apply from the next delay: a wait that runs keeps its end,
        // and nothing else follows (design D2 of the change reconnect-policy).
        if old.reconnect != self.target.reconnect {
            self.policy = self.target.reconnect.policy();
        }
        let identity_changed = old.identity != self.target.identity;
        let address_changed = old.address != self.target.address;
        // Other stored voice support asks the TV for other features (design D9 of the change
        // voice-assistant, design D2 of the change voice-by-support): a ready session or a
        // running attempt is replaced. Support a connection added connects once more this way.
        let voice_changed = old.voice != self.target.voice;
        if identity_changed {
            // A new pairing: the record's mark belongs to it, and its problems are logged anew.
            self.marked = self.target.needs_pairing;
            self.noticed = false;
        }
        if voice_changed && !identity_changed {
            match &self.remote {
                Remote::Connected { .. } => {
                    self.stop_cast(now, out);
                    self.stop_shield(now, out);
                    self.stop_adb(now, out);
                    self.stop_remote(now, out);
                    self.failed = 0;
                    // The entities keep their state through the new attempt.
                    self.link(Link::Connecting, out);
                    out.push(Effect::Present(Present::Ended));
                    self.attempt(now, out);
                }
                Remote::Connecting(_) => {
                    self.stop_remote(now, out);
                    self.attempt(now, out);
                }
                Remote::Verifying(_) | Remote::Waiting { .. } | Remote::Stopped | Remote::Idle => {}
            }
        }
        if identity_changed {
            match &mut self.remote {
                Remote::Stopped | Remote::Waiting { .. } => {
                    self.failed = 0;
                    self.attempt(now, out);
                }
                Remote::Connected { .. } => {
                    self.stop_cast(now, out);
                    self.stop_shield(now, out);
                    self.stop_adb(now, out);
                    self.stop_remote(now, out);
                    self.failed = 0;
                    // The entities keep their state through the attempt with the new identity.
                    self.link(Link::Connecting, out);
                    out.push(Effect::Present(Present::Ended));
                    self.attempt(now, out);
                }
                Remote::Connecting(attempt) => attempt.retry_at_once = true,
                Remote::Verifying(verification) => verification.attempt.retry_at_once = true,
                Remote::Idle => {}
            }
        } else if address_changed && matches!(self.remote, Remote::Waiting { .. }) {
            self.failed = 0;
            self.attempt(now, out);
        }
        if old.cast != self.target.cast {
            if self.target.cast {
                self.start_cast(now, out);
            } else {
                self.stop_cast(now, out);
                self.cast_lost(out);
            }
        }
        self.shield_configured(&old, now, out);
        self.adb_configured(old.adb, now, out);
    }

    fn on_succeeded(
        &mut self,
        generation: Generation,
        info: TvInfo,
        now: Instant,
        out: &mut Vec<Effect>,
    ) {
        let Remote::Connecting(attempt) = &self.remote else {
            return;
        };
        if attempt.generation != generation {
            return;
        }
        let attempt = attempt.clone();
        let was_unreachable = self.settled == Link::Unreachable;
        self.remote = Remote::Connected {
            generation,
            since: now,
            address: attempt.address.clone(),
        };
        self.settled = Link::Disconnected;
        self.unsuccessful_since = None;
        // A connection only adds voice support, never removes it; the record's change connects
        // again, asking for voice (design D1, D2 of the change voice-by-support). The SDK is told of
        // that connection: it holds a key press that woke the Remote until then.
        let adds_voice = info.offers_voice && !self.target.voice;
        if !adds_voice {
            self.link(Link::Connected, out);
        }
        out.push(Effect::Present(Present::Connected(info.clone())));
        if self.marked {
            self.marked = false;
            out.push(Effect::Store(Store::NeedsPairing {
                needs: false,
                identity: attempt.identity,
            }));
        }
        if !self.target.manufacturer_known && !info.manufacturer.is_empty() {
            self.target.manufacturer_known = true;
            out.push(Effect::Store(Store::DeviceInfo {
                manufacturer: info.manufacturer,
                model: info.model,
            }));
        }
        // At every connection, whatever is known of the TV (design D17 of the change
        // voice-assistant).
        if info.offers_push_to_talk != self.target.push_to_talk {
            self.target.push_to_talk = info.offers_push_to_talk;
            out.push(Effect::Store(Store::PushToTalk(info.offers_push_to_talk)));
        }
        if adds_voice {
            out.push(Effect::Store(Store::SupportsVoice));
        }
        let reported = |reported: &str, stored: &str| !reported.is_empty() && reported != stored;
        if reported(
            &info.remote_service_version,
            &self.target.remote_service_version,
        ) || reported(&info.os_version, &self.target.os_version)
        {
            if !info.remote_service_version.is_empty() {
                self.target
                    .remote_service_version
                    .clone_from(&info.remote_service_version);
            }
            if !info.os_version.is_empty() {
                self.target.os_version.clone_from(&info.os_version);
            }
            out.push(Effect::Store(Store::Versions {
                remote_service_version: info.remote_service_version.clone(),
                os_version: info.os_version.clone(),
            }));
        }
        if let Some(identifier) = info.identifier
            && !self.target.identifier.is_empty()
            && !same_identifier(&identifier, &self.target.identifier)
        {
            out.push(Effect::Notice(Notice::OtherIdentifier { identifier }));
        }
        if was_unreachable {
            out.push(Effect::Notice(Notice::Reachable));
        }
        self.stop_search(out);
        self.tv_off = false;
        self.start_cast(now, out);
        self.start_shield(now, out);
        self.start_adb(now, out);
    }

    fn on_failed(
        &mut self,
        generation: Generation,
        kind: ErrorKind,
        now: Instant,
        out: &mut Vec<Effect>,
    ) {
        let Remote::Connecting(attempt) = &self.remote else {
            return;
        };
        if attempt.generation != generation {
            return;
        }
        let attempt = attempt.clone();
        self.last_end = Some(now);
        match kind {
            ErrorKind::IdentityRejected => {
                // Before the mark: is it the TV at the address at all (design D5)?
                let generation = self.generation();
                let address = attempt.address.clone();
                self.remote = Remote::Verifying(Verification {
                    generation,
                    started: now,
                    attempt,
                });
                self.settled = Link::Unreachable;
                self.link(Link::Unreachable, out);
                out.push(Effect::Notice(Notice::Verifying {
                    address: address.clone(),
                }));
                out.push(Effect::Identify {
                    generation,
                    address,
                });
            }
            ErrorKind::InvalidRequest => {
                if !self.noticed {
                    self.noticed = true;
                    out.push(Effect::Notice(Notice::IdentityUnusable));
                }
                self.fail(&attempt, Reason::Error(kind), now, out);
            }
            // Everything else, also a kind added later, is retried.
            _ => self.fail(&attempt, Reason::Error(kind), now, out),
        }
    }

    /// The verification says that the identity was rejected: mark and stop (design D5).
    fn rejected(&mut self, verification: &Verification, now: Instant, out: &mut Vec<Effect>) {
        let attempt = &verification.attempt;
        if self.target.identity != Some(attempt.identity) {
            // Paired again meanwhile: the new identity was not tried yet, and is never marked.
            self.fail(
                attempt,
                Reason::Error(ErrorKind::IdentityRejected),
                now,
                out,
            );
            return;
        }
        if !self.marked {
            self.marked = true;
            out.push(Effect::Store(Store::NeedsPairing {
                needs: true,
                identity: attempt.identity,
            }));
        }
        out.push(Effect::Notice(Notice::IdentityRejected));
        self.stop(out);
        if attempt.retry_at_once {
            // A Remote started to use the TV meanwhile: one attempt.
            self.failed = 0;
            self.attempt(now, out);
        }
    }

    fn on_ended(
        &mut self,
        generation: Generation,
        kind: ErrorKind,
        now: Instant,
        out: &mut Vec<Effect>,
    ) {
        let Remote::Connected {
            generation: current,
            since,
            ..
        } = self.remote
        else {
            return;
        };
        if current != generation {
            return;
        }
        self.last_end = Some(now);
        self.unsuccessful_since.get_or_insert(now);
        self.stop_cast(now, out);
        self.stop_shield(now, out);
        self.stop_adb(now, out);
        let stable = self.policy.is_stable(now.duration_since(since));
        out.push(Effect::Notice(Notice::Lost {
            reason: kind,
            stable,
        }));
        if stable {
            // At once, and the entities keep their state through that attempt.
            self.failed = 0;
            self.link(Link::Connecting, out);
            out.push(Effect::Present(Present::Ended));
            self.remote = Remote::Waiting {
                until: Some(now + self.policy.min_gap()),
            };
        } else {
            // A connection that ends soon counts as a failed attempt; the delay is from its end.
            self.failed += 1;
            self.settled = Link::Unreachable;
            self.link(Link::Unreachable, out);
            out.push(Effect::Present(Present::Ended));
            let delay = self.delay(self.failed).max(self.policy.min_gap());
            out.push(Effect::Notice(Notice::Delay { delay }));
            self.remote = Remote::Waiting {
                until: Some(now + delay),
            };
        }
    }

    fn on_report(
        &mut self,
        generation: Generation,
        report: Report,
        now: Instant,
        out: &mut Vec<Effect>,
    ) {
        let Remote::Connected {
            generation: current,
            ..
        } = self.remote
        else {
            return;
        };
        if current != generation {
            return;
        }
        let power = report.power;
        out.push(Effect::Present(Present::Report(report)));
        if let Some(on) = power {
            self.tv_off = !on;
            self.cast_power(on, now, out);
            self.adb_power(on, now, out);
        }
    }

    /// Decides where a command goes (design D3 of the change cast-media-info): a volume step
    /// with "Google Cast volume" goes to Google Cast while it can change the volume, and to the
    /// remote service otherwise, at the moment it is sent. The launch of a SHIELD app goes to the
    /// SHIELD's service while it is connected, and to the remote service with its fallback
    /// otherwise (design D5 of the change shield-apps). An ADB command goes to ADB while it is
    /// connected, and to the remote service otherwise if it has a key or a link for it (design D6
    /// of the change adb-features).
    fn on_command(&mut self, id: CommandId, route: Route, out: &mut Vec<Effect>) {
        let remote = match &self.remote {
            Remote::Connected { generation, .. } => Some(*generation),
            _ => None,
        };
        let cast = match self.cast.state {
            CastState::Connected { generation, .. } => Some(generation),
            _ => None,
        };
        let volume = cast.filter(|_| self.cast.volume);
        let shield = match self.shield.state {
            ShieldState::Connected { generation, .. } => Some(generation),
            _ => None,
        };
        let adb = match self.adb.state {
            AdbState::Connected { generation, .. } => Some(generation),
            _ => None,
        };
        let generation = match route {
            Route::Remote => remote,
            Route::Cast => cast,
            Route::CastVolume => volume,
            Route::CastVolumeOrKey => volume.or(remote),
            Route::ShieldOrLink { fallback } => shield.or(remote.filter(|_| fallback)),
            Route::Adb => adb,
            Route::AdbOrRemote => adb.or(remote),
        };
        let effect = match generation {
            Some(generation) => Effect::Execute { generation, id },
            None => {
                let rejection = match route {
                    Route::ShieldOrLink { .. } if remote.is_some() => Rejection::ShieldNotConnected,
                    Route::Adb if remote.is_some() => Rejection::AdbNotConnected,
                    _ => self.rejection(),
                };
                Effect::Answer { id, rejection }
            }
        };
        out.push(effect);
    }

    /// Why a command cannot be sent now.
    fn rejection(&self) -> Rejection {
        let stopped = matches!(self.remote, Remote::Stopped);
        if stopped || self.target.identity.is_none() || (self.marked && !self.is_connected()) {
            Rejection::NeedsPairing
        } else {
            Rejection::NotConnected
        }
    }

    /// Acts on every deadline that has passed.
    fn expire(&mut self, now: Instant, out: &mut Vec<Effect>) {
        // A deadline that acts never sets another one that has passed already; the bound only
        // guards against a mistake in that.
        for _ in 0..4 {
            if self.deadline().is_none_or(|deadline| deadline > now) {
                return;
            }
            self.expire_remote(now, out);
            if self.search_due().is_some_and(|due| due <= now) {
                self.start_search(now, out);
            }
            self.expire_cast(now, out);
            self.expire_shield(now, out);
            self.expire_adb(now, out);
        }
    }

    fn expire_remote(&mut self, now: Instant, out: &mut Vec<Effect>) {
        match &self.remote {
            Remote::Connecting(attempt) if now >= attempt.started + ATTEMPT_LIMIT => {
                let attempt = attempt.clone();
                out.push(Effect::Stop {
                    generation: attempt.generation,
                });
                self.last_end = Some(now);
                self.fail(&attempt, Reason::TimedOut, now, out);
            }
            Remote::Verifying(verification) if now >= verification.started + VERIFY_LIMIT => {
                let verification = verification.clone();
                out.push(Effect::Stop {
                    generation: verification.generation,
                });
                self.rejected(&verification, now, out);
            }
            Remote::Waiting { until: Some(until) } if now >= *until => self.attempt(now, out),
            Remote::Connected { since, .. } if now >= *since + VOICE_LIMIT => {
                self.link(Link::Connected, out);
            }
            _ => {}
        }
    }

    // --- the search for a new address (design D5, D6) ------------------------------------------

    /// When the next search is due, while one is.
    fn search_due(&self) -> Option<Instant> {
        let searching = matches!(
            self.remote,
            Remote::Connecting(_) | Remote::Verifying(_) | Remote::Waiting { .. }
        );
        if !self.wanted || !searching {
            return None;
        }
        if self.search.running.is_none()
            && let Some(requested) = self.search.requested
        {
            return Some(requested);
        }
        let since = self.unsuccessful_since?;
        let mut due = since + SEARCH_AFTER;
        if let Some(last) = self.search.last_start {
            due = due.max(last + SEARCH_INTERVAL);
        }
        Some(due)
    }

    fn start_search(&mut self, now: Instant, out: &mut Vec<Effect>) {
        self.stop_search(out);
        let generation = self.generation();
        self.search.running = Some(SearchRun {
            generation,
            listed: false,
            pending: Vec::new(),
        });
        self.search.last_start = Some(now);
        out.push(Effect::Notice(Notice::Searching));
        out.push(Effect::Search { generation });
    }

    fn stop_search(&mut self, out: &mut Vec<Effect>) {
        self.search.requested = None;
        if let Some(run) = self.search.running.take() {
            out.push(Effect::Stop {
                generation: run.generation,
            });
        }
    }

    fn on_search_finished(
        &mut self,
        generation: Generation,
        addresses: Vec<String>,
        out: &mut Vec<Effect>,
    ) {
        let current = self.target.address.clone();
        let Some(run) = &mut self.search.running else {
            return;
        };
        if run.generation != generation || run.listed {
            return;
        }
        run.listed = true;
        for address in addresses {
            if run.pending.len() == MAX_CANDIDATES {
                break;
            }
            if address.is_empty() || address == current || run.pending.contains(&address) {
                continue;
            }
            run.pending.push(address);
        }
        if run.pending.is_empty() {
            // Nothing new: the attempts go on, and the next search follows at its time.
            self.search.running = None;
            return;
        }
        for address in &run.pending {
            out.push(Effect::Identify {
                generation,
                address: address.clone(),
            });
        }
    }

    fn on_identified(
        &mut self,
        generation: Generation,
        address: String,
        identifier: Option<String>,
        now: Instant,
        out: &mut Vec<Effect>,
    ) {
        if let Remote::Verifying(verification) = &self.remote
            && verification.generation == generation
            && verification.attempt.address == address
        {
            let verification = verification.clone();
            self.on_verified(&verification, identifier, now, out);
            return;
        }
        let Some(run) = &mut self.search.running else {
            return;
        };
        let Some(index) = run.pending.iter().position(|pending| *pending == address) else {
            return;
        };
        if run.generation != generation {
            return;
        }
        run.pending.remove(index);
        let own = identifier
            .as_deref()
            .is_some_and(|identifier| same_identifier(identifier, &self.target.identifier));
        if own {
            self.found(address, now, out);
        } else if run.pending.is_empty() {
            self.search.running = None;
        }
    }

    fn on_verified(
        &mut self,
        verification: &Verification,
        identifier: Option<String>,
        now: Instant,
        out: &mut Vec<Effect>,
    ) {
        match identifier {
            Some(identifier) if !same_identifier(&identifier, &self.target.identifier) => {
                // Another device took the address: no pairing problem, search for the TV now.
                out.push(Effect::Notice(Notice::OtherDevice {
                    address: verification.attempt.address.clone(),
                    identifier,
                }));
                self.search.requested = Some(now);
                self.fail(&verification.attempt, Reason::OtherDevice, now, out);
            }
            _ => self.rejected(verification, now, out),
        }
    }

    /// The search found the TV at this address: store it and try it at once.
    fn found(&mut self, address: String, now: Instant, out: &mut Vec<Effect>) {
        self.search.requested = None;
        if let Some(run) = self.search.running.take()
            && !run.pending.is_empty()
        {
            // The reads of the other candidates are not needed anymore.
            out.push(Effect::Stop {
                generation: run.generation,
            });
        }
        self.target.address.clone_from(&address);
        out.push(Effect::Store(Store::Address(address.clone())));
        out.push(Effect::Notice(Notice::AddressFound { address }));
        self.failed = 0;
        match &mut self.remote {
            Remote::Waiting { .. } => self.attempt(now, out),
            Remote::Connecting(attempt) => attempt.retry_at_once = true,
            Remote::Verifying(verification) => verification.attempt.retry_at_once = true,
            Remote::Idle | Remote::Connected { .. } | Remote::Stopped => {}
        }
    }

    // --- Google Cast (design D8) ----------------------------------------------------------------

    /// The address of the remote connection while it is up, and the option is on.
    fn cast_address(&self) -> Option<String> {
        match &self.remote {
            Remote::Connected { address, .. } if self.target.cast => Some(address.clone()),
            _ => None,
        }
    }

    /// The remote connection is up, or the option was turned on: open Google Cast.
    fn start_cast(&mut self, now: Instant, out: &mut Vec<Effect>) {
        if self.cast_address().is_none() || !matches!(self.cast.state, CastState::Off) {
            return;
        }
        self.cast.failed = 0;
        if self.tv_off {
            self.cast.state = CastState::Asleep;
        } else {
            self.open_cast(now, out);
        }
    }

    /// Opens Google Cast, or waits for the gap to the end of the last attempt.
    fn open_cast(&mut self, now: Instant, out: &mut Vec<Effect>) {
        let Some(address) = self.cast_address() else {
            self.cast.state = CastState::Off;
            return;
        };
        if let Some(end) = self.cast.last_end
            && now < end + self.policy.min_gap()
        {
            self.cast.state = CastState::Waiting {
                until: end + self.policy.min_gap(),
            };
            return;
        }
        let generation = self.generation();
        self.cast.state = CastState::Connecting {
            generation,
            started: now,
        };
        out.push(Effect::OpenCast {
            generation,
            address,
        });
    }

    /// Ends Google Cast: the remote connection ended or was released, or the option is off.
    fn stop_cast(&mut self, now: Instant, out: &mut Vec<Effect>) {
        if let CastState::Connecting { generation, .. } | CastState::Connected { generation, .. } =
            self.cast.state
        {
            out.push(Effect::Stop { generation });
            self.cast.last_end = Some(now);
        }
        self.cast.state = CastState::Off;
        self.cast.failed = 0;
        self.cast.volume = false;
    }

    /// Google Cast ended and is not re-opened at once: the view clears what it showed, once
    /// (design D3, D10 of the change cast-media-info).
    fn cast_lost(&mut self, out: &mut Vec<Effect>) {
        if self.cast.shown {
            self.cast.shown = false;
            out.push(Effect::Present(Present::CastLost));
        }
    }

    /// A Google Cast attempt failed: logged at the first failure in a row.
    fn cast_attempt_failed(&mut self, timed_out: bool, out: &mut Vec<Effect>) {
        out.push(Effect::Notice(Notice::CastFailed {
            first: !self.cast.failing,
            timed_out,
        }));
        self.cast.failing = true;
    }

    /// The TV reported whether it is on.
    fn cast_power(&mut self, on: bool, now: Instant, out: &mut Vec<Effect>) {
        match self.cast.state {
            CastState::Waiting { .. } | CastState::Asleep if on => {
                // At once, without the rest of a delay.
                self.cast.failed = 0;
                self.open_cast(now, out);
            }
            CastState::Waiting { .. } if !on => self.cast.state = CastState::Asleep,
            _ => {}
        }
    }

    /// A Google Cast attempt failed, or a connection ended: wait the delay, or sleep while the TV
    /// is off.
    fn cast_failed(&mut self, from: Instant, now: Instant) {
        self.cast.failed += 1;
        if self.tv_off {
            self.cast.state = CastState::Asleep;
            return;
        }
        let delay = self.delay(self.cast.failed);
        let until = (from + delay).max(now + self.policy.min_gap());
        self.cast.state = CastState::Waiting { until };
    }

    /// The delay after `failed` failures in a row: the SDK's policy with a sample of the jitter
    /// source. The SDK takes a sample that is not a number as no jitter (integration-rust-sdk#178).
    fn delay(&mut self, failed: u32) -> Duration {
        let sample = (self.jitter)();
        self.policy.delay(failed, sample)
    }

    fn on_cast_connected(&mut self, generation: Generation, now: Instant, out: &mut Vec<Effect>) {
        if let CastState::Connecting {
            generation: current,
            ..
        } = self.cast.state
            && current == generation
        {
            self.cast.state = CastState::Connected {
                generation,
                since: now,
            };
            self.cast.volume = false;
            self.cast.failing = false;
            out.push(Effect::Notice(Notice::CastConnected));
        }
    }

    /// A snapshot of the connected Google Cast: the view shows it, and the routes of the volume
    /// commands follow whether Google Cast can change the volume (design D3 of the change
    /// cast-media-info).
    fn on_cast_report(&mut self, generation: Generation, volume: bool, out: &mut Vec<Effect>) {
        if let CastState::Connected {
            generation: current,
            ..
        } = self.cast.state
            && current == generation
        {
            self.cast.volume = volume;
            self.cast.shown = true;
            out.push(Effect::Present(Present::Cast { generation }));
        }
    }

    /// The end of an attempt or a connection. A stable connection is opened again at once and
    /// the view keeps what it shows; everything else clears it (design D3 of the change
    /// cast-media-info).
    fn on_cast_ended(&mut self, generation: Generation, now: Instant, out: &mut Vec<Effect>) {
        match self.cast.state {
            CastState::Connecting {
                generation: current,
                started,
            } if current == generation => {
                self.cast.last_end = Some(now);
                self.cast_attempt_failed(false, out);
                self.cast_failed(started, now);
                self.cast_lost(out);
            }
            CastState::Connected {
                generation: current,
                since,
            } if current == generation => {
                self.cast.last_end = Some(now);
                self.cast.volume = false;
                let stable = self.policy.is_stable(now.duration_since(since));
                out.push(Effect::Notice(Notice::CastLost { stable }));
                if stable {
                    self.cast.failed = 0;
                    if self.tv_off {
                        self.cast.state = CastState::Asleep;
                        self.cast_lost(out);
                    } else {
                        self.open_cast(now, out);
                    }
                } else {
                    self.cast_failed(now, now);
                    self.cast_lost(out);
                }
            }
            _ => {}
        }
    }

    fn expire_cast(&mut self, now: Instant, out: &mut Vec<Effect>) {
        match self.cast.state {
            CastState::Connecting {
                generation,
                started,
            } if now >= started + CAST_ATTEMPT_LIMIT => {
                out.push(Effect::Stop { generation });
                self.cast.last_end = Some(now);
                self.cast_attempt_failed(true, out);
                self.cast_failed(started, now);
                self.cast_lost(out);
            }
            CastState::Waiting { until } if now >= until => self.open_cast(now, out),
            _ => {}
        }
    }

    // --- the SHIELD's app service (design D2 of the change shield-apps) ------------------------

    /// The address of the remote connection while it is up and the SHIELD's service is wanted:
    /// a SHIELD identity without the mark. Unlike Google Cast, it does not sleep while the TV
    /// reports that it is off: the SHIELD answers in standby, and a launch wakes it.
    fn shield_address(&self) -> Option<String> {
        match &self.remote {
            Remote::Connected { address, .. }
                if self.target.shield.is_some() && self.shield.state != ShieldState::Stopped =>
            {
                Some(address.clone())
            }
            _ => None,
        }
    }

    /// The remote connection is up, or a new SHIELD identity is stored: open the SHIELD's
    /// service.
    fn start_shield(&mut self, now: Instant, out: &mut Vec<Effect>) {
        if self.shield_address().is_none() || self.shield.state != ShieldState::Off {
            return;
        }
        self.shield.failed = 0;
        self.open_shield(now, out);
    }

    /// Opens the SHIELD's service, or waits for the gap to the end of the last attempt.
    fn open_shield(&mut self, now: Instant, out: &mut Vec<Effect>) {
        let Some(address) = self.shield_address() else {
            if self.shield.state != ShieldState::Stopped {
                self.shield.state = ShieldState::Off;
            }
            return;
        };
        if let Some(end) = self.shield.last_end
            && now < end + self.policy.min_gap()
        {
            self.shield.state = ShieldState::Waiting {
                until: end + self.policy.min_gap(),
            };
            return;
        }
        let generation = self.generation();
        self.shield.state = ShieldState::Connecting {
            generation,
            started: now,
        };
        out.push(Effect::OpenShield {
            generation,
            address,
        });
    }

    /// Ends the SHIELD's service: the remote connection ended or was released. `Stopped` stays.
    fn stop_shield(&mut self, now: Instant, out: &mut Vec<Effect>) {
        if let ShieldState::Connecting { generation, .. }
        | ShieldState::Connected { generation, .. } = self.shield.state
        {
            out.push(Effect::Stop { generation });
            self.shield.last_end = Some(now);
        }
        if self.shield.state != ShieldState::Stopped {
            self.shield.state = ShieldState::Off;
        }
        self.shield.failed = 0;
    }

    /// A new record: another SHIELD identity starts over and replaces a running connection; a
    /// mark stops it; no identity ends it.
    fn shield_configured(&mut self, old: &Target, now: Instant, out: &mut Vec<Effect>) {
        let identity_changed = old.shield != self.target.shield;
        let marked = self.target.shield.is_some() && self.target.shield_needs_pairing;
        if identity_changed {
            self.stop_shield(now, out);
            self.shield.state = if marked {
                ShieldState::Stopped
            } else {
                ShieldState::Off
            };
            self.shield.failing = false;
            self.start_shield(now, out);
        } else if marked && self.shield.state != ShieldState::Stopped {
            // The mark of a restored record for the same pairing.
            self.stop_shield(now, out);
            self.shield.state = ShieldState::Stopped;
        }
    }

    /// A SHIELD attempt failed, or a connection ended that is not opened again at once: wait the
    /// delay of the SDK's policy from `from`.
    fn shield_failed(&mut self, from: Instant, now: Instant) {
        self.shield.failed += 1;
        let delay = self.delay(self.shield.failed);
        let until = (from + delay).max(now + self.policy.min_gap());
        self.shield.state = ShieldState::Waiting { until };
    }

    /// A SHIELD attempt failed: logged at the first failure in a row.
    fn shield_attempt_failed(&mut self, kind: Option<ShieldErrorKind>, out: &mut Vec<Effect>) {
        out.push(Effect::Notice(Notice::ShieldFailed {
            first: !self.shield.failing,
            kind,
        }));
        self.shield.failing = true;
    }

    /// The SHIELD no longer knows the pairing: mark it and stop until a new identity.
    fn shield_not_paired(&mut self, out: &mut Vec<Effect>) {
        self.shield.state = ShieldState::Stopped;
        self.shield.failed = 0;
        out.push(Effect::Notice(Notice::ShieldNotPaired));
        if let Some(identity) = self.target.shield
            && !self.target.shield_needs_pairing
        {
            self.target.shield_needs_pairing = true;
            out.push(Effect::Store(Store::ShieldNeedsPairing { identity }));
        }
    }

    fn on_shield_connected(&mut self, generation: Generation, now: Instant, out: &mut Vec<Effect>) {
        if let ShieldState::Connecting {
            generation: current,
            ..
        } = self.shield.state
            && current == generation
        {
            self.shield.state = ShieldState::Connected {
                generation,
                since: now,
            };
            self.shield.failing = false;
            out.push(Effect::Notice(Notice::ShieldConnected));
        }
    }

    /// The end of an attempt or a connection: "not paired" stops, a stable connection that was
    /// lost is opened again at once, anything else waits the delay.
    fn on_shield_ended(
        &mut self,
        generation: Generation,
        kind: ShieldErrorKind,
        now: Instant,
        out: &mut Vec<Effect>,
    ) {
        match self.shield.state {
            ShieldState::Connecting {
                generation: current,
                started,
            } if current == generation => {
                self.shield.last_end = Some(now);
                if kind == ShieldErrorKind::NotPaired {
                    self.shield_not_paired(out);
                } else {
                    self.shield_attempt_failed(Some(kind), out);
                    self.shield_failed(started, now);
                }
            }
            ShieldState::Connected {
                generation: current,
                since,
            } if current == generation => {
                self.shield.last_end = Some(now);
                if kind == ShieldErrorKind::NotPaired {
                    self.shield_not_paired(out);
                    return;
                }
                let stable = self.policy.is_stable(now.duration_since(since));
                out.push(Effect::Notice(Notice::ShieldLost { kind, stable }));
                if stable && kind == ShieldErrorKind::Lost {
                    self.shield.failed = 0;
                    self.open_shield(now, out);
                } else {
                    self.shield_failed(now, now);
                }
            }
            _ => {}
        }
    }

    fn expire_shield(&mut self, now: Instant, out: &mut Vec<Effect>) {
        match self.shield.state {
            ShieldState::Connecting {
                generation,
                started,
            } if now >= started + SHIELD_ATTEMPT_LIMIT => {
                out.push(Effect::Stop { generation });
                self.shield.last_end = Some(now);
                self.shield_attempt_failed(None, out);
                self.shield_failed(started, now);
            }
            ShieldState::Waiting { until } if now >= until => self.open_shield(now, out),
            _ => {}
        }
    }

    // --- ADB (design D2 of the change adb-features) ---------------------------------------------

    /// The remote connection is up, or a changed ADB member is stored: open ADB, or sleep while
    /// the TV is off.
    fn start_adb(&mut self, now: Instant, out: &mut Vec<Effect>) {
        if self.target.adb.is_none() || !self.is_connected() || self.adb.state != AdbState::Off {
            return;
        }
        self.adb.failed = 0;
        if self.tv_off {
            self.adb.state = AdbState::Asleep;
        } else {
            self.open_adb(now, out);
        }
    }

    /// Opens ADB at the address of the remote connection, or waits for the gap to the end of the
    /// last attempt. Called only while the TV is not reported as off.
    fn open_adb(&mut self, now: Instant, out: &mut Vec<Effect>) {
        let (Remote::Connected { address, .. }, Some(member)) = (&self.remote, self.target.adb)
        else {
            self.adb.state = Adb::unopened(self.target.adb);
            return;
        };
        let address = address.clone();
        if let Some(end) = self.adb.last_end
            && now < end + self.policy.min_gap()
        {
            self.adb.state = AdbState::Waiting {
                until: end + self.policy.min_gap(),
            };
            return;
        }
        let generation = self.generation();
        self.adb.state = AdbState::Connecting {
            generation,
            started: now,
            key: member.key,
        };
        out.push(Effect::OpenAdb {
            generation,
            address,
            port: member.port,
        });
    }

    /// Ends ADB: the remote connection ended or was released, or the member changed. A stop
    /// because of the key stays; one because of TLS ends here, so that the next remote connection
    /// tries again.
    fn stop_adb(&mut self, now: Instant, out: &mut Vec<Effect>) {
        if let AdbState::Connecting { generation, .. } | AdbState::Connected { generation, .. } =
            self.adb.state
        {
            out.push(Effect::Stop { generation });
            self.adb.last_end = Some(now);
        }
        if self.adb.state != AdbState::Stopped(AdbStop::NotAuthorised) {
            self.adb.state = AdbState::Off;
        }
        self.adb.failed = 0;
        self.adb.short = 0;
    }

    /// A new record. Another key or port, a member that comes or goes, ADB that was set up again with
    /// the same key, or a mark that was taken away starts over; the mark stops. The same
    /// member changes nothing: a record written before the mark was stored does not lead out of
    /// `Stopped`.
    fn adb_configured(&mut self, old: Option<AdbTarget>, now: Instant, out: &mut Vec<Effect>) {
        let new = self.target.adb;
        let changed = match (old, new) {
            (Some(old), Some(new)) => {
                let authorised = old.needs_authorisation && !new.needs_authorisation;
                old.key != new.key
                    || old.port != new.port
                    || old.set_ups != new.set_ups
                    || authorised
            }
            (old, new) => old.is_some() != new.is_some(),
        };
        let marked = new.is_some_and(|member| member.needs_authorisation);
        if changed || (marked && self.adb.state != AdbState::Stopped(AdbStop::NotAuthorised)) {
            self.stop_adb(now, out);
            self.adb.state = Adb::unopened(new);
            self.adb.failing = false;
            self.start_adb(now, out);
        }
    }

    /// The TV reported whether it is on. An open connection and a running attempt go on while it
    /// is off; a wait ends, since nothing is opened then.
    fn adb_power(&mut self, on: bool, now: Instant, out: &mut Vec<Effect>) {
        match self.adb.state {
            AdbState::Asleep if on => {
                self.adb.failed = 0;
                self.open_adb(now, out);
            }
            AdbState::Waiting { .. } if !on => self.adb.state = AdbState::Asleep,
            _ => {}
        }
    }

    /// The next attempt after a failure: the delay of the TV's reconnection settings from `from`.
    fn delay_adb(&mut self, from: Instant, now: Instant) {
        self.adb.failed += 1;
        let delay = self.delay(self.adb.failed);
        let until = (from + delay).max(now + self.policy.min_gap());
        self.adb.state = AdbState::Waiting { until };
    }

    /// An attempt or a connection ended while the TV is off: no failure (design D2, "Standby").
    fn sleep_adb(&mut self, kind: Option<AdbErrorKind>, out: &mut Vec<Effect>) {
        self.adb.state = AdbState::Asleep;
        out.push(Effect::Notice(Notice::AdbAsleep { kind }));
    }

    /// An attempt that began at `started` failed; `None`: it took too long. Logged at the first
    /// failure in a row.
    fn adb_attempt_failed(
        &mut self,
        kind: Option<AdbErrorKind>,
        started: Instant,
        now: Instant,
        out: &mut Vec<Effect>,
    ) {
        if self.tv_off {
            self.sleep_adb(kind, out);
            return;
        }
        out.push(Effect::Notice(Notice::AdbFailed {
            first: !self.adb.failing && !self.adb.quiet(),
            kind,
        }));
        self.adb.failing = true;
        self.delay_adb(started, now);
    }

    fn on_adb_connected(&mut self, generation: Generation, now: Instant, out: &mut Vec<Effect>) {
        if let AdbState::Connecting {
            generation: current,
            ..
        } = self.adb.state
            && current == generation
        {
            self.adb.state = AdbState::Connected {
                generation,
                since: now,
            };
            self.adb.failing = false;
            let quiet = self.adb.quiet();
            out.push(Effect::Notice(Notice::AdbConnected { quiet }));
        }
    }

    /// The end of an attempt or a connection. An attempt whose key the TV does not know stops and
    /// marks that key; one the TV answered with TLS stops; every other end waits the delay, or
    /// sleeps while the TV is off. A connection that was up for long starts the delays over.
    fn on_adb_ended(
        &mut self,
        generation: Generation,
        kind: AdbErrorKind,
        now: Instant,
        out: &mut Vec<Effect>,
    ) {
        match self.adb.state {
            AdbState::Connecting {
                generation: current,
                started,
                key,
            } if current == generation => {
                self.adb.last_end = Some(now);
                match kind {
                    AdbErrorKind::NotAuthorised => {
                        self.adb.state = AdbState::Stopped(AdbStop::NotAuthorised);
                        out.push(Effect::Notice(Notice::AdbNotAuthorised));
                        out.push(Effect::Store(Store::AdbNeedsAuthorisation { key }));
                    }
                    AdbErrorKind::TlsRequired => {
                        self.adb.state = AdbState::Stopped(AdbStop::TlsRequired);
                        out.push(Effect::Notice(Notice::AdbTlsRequired));
                    }
                    kind => self.adb_attempt_failed(Some(kind), started, now, out),
                }
            }
            AdbState::Connected {
                generation: current,
                since,
            } if current == generation => {
                self.adb.last_end = Some(now);
                if self.policy.is_stable(now.duration_since(since)) {
                    self.adb.failed = 0;
                    self.adb.short = 0;
                } else if !self.tv_off {
                    self.adb.short += 1;
                }
                if self.tv_off {
                    self.sleep_adb(Some(kind), out);
                } else {
                    let short = self.adb.short;
                    out.push(Effect::Notice(Notice::AdbLost { kind, short }));
                    self.delay_adb(now, now);
                }
            }
            _ => {}
        }
    }

    fn expire_adb(&mut self, now: Instant, out: &mut Vec<Effect>) {
        match self.adb.state {
            AdbState::Connecting {
                generation,
                started,
                ..
            } if now >= started + ADB_ATTEMPT_LIMIT => {
                out.push(Effect::Stop { generation });
                self.adb.last_end = Some(now);
                self.adb_attempt_failed(None, started, now, out);
            }
            AdbState::Waiting { until } if now >= until => self.open_adb(now, out),
            _ => {}
        }
    }
}

/// Whether two identifiers name the same device: the MAC address without separators, in any case.
fn same_identifier(a: &str, b: &str) -> bool {
    !a.is_empty() && a.eq_ignore_ascii_case(b)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ADDRESS: &str = "192.168.1.20";
    const OTHER: &str = "192.168.1.30";
    const ID: &str = "AABBCCDDEEFF";
    const FP: Fingerprint = Fingerprint(7);

    fn ms(ms: u64) -> Duration {
        Duration::from_millis(ms)
    }

    fn secs(secs: u64) -> Duration {
        Duration::from_secs(secs)
    }

    /// The reconnection settings of a TV with the default options (design D3 of the change
    /// reconnect-policy).
    fn defaults() -> Reconnect {
        let options = crate::store::Options::default();
        Reconnect::from_millis(
            options.reconnect_initial_ms(),
            options.reconnect_max_ms(),
            options.reconnect_factor_tenths(),
        )
    }

    /// The SDK's retry policy with the default options, which the machine uses for
    /// [`target`].
    fn policy() -> RetryPolicy {
        defaults().policy()
    }

    /// Other reconnection settings: 2000 ms, 60000 ms and 1.5 (spec `connection-lifecycle`
    /// "Other reconnection settings").
    fn other() -> Reconnect {
        Reconnect::from_millis(2000, 60_000, 15)
    }

    fn target() -> Target {
        Target {
            address: ADDRESS.to_owned(),
            identifier: ID.to_owned(),
            identity: Some(FP),
            cast: false,
            needs_pairing: false,
            manufacturer_known: true,
            voice: false,
            push_to_talk: false,
            shield: None,
            shield_needs_pairing: false,
            adb: None,
            remote_service_version: String::new(),
            os_version: String::new(),
            reconnect: defaults(),
        }
    }

    /// The gaps between the attempts from the start: the first at once, then each attempt's
    /// distance to the one before.
    fn gaps(times: &[Duration]) -> Vec<u128> {
        std::iter::once(Duration::ZERO)
            .chain(times.iter().copied())
            .collect::<Vec<_>>()
            .windows(2)
            .map(|pair| (pair[1] - pair[0]).as_millis())
            .collect()
    }

    fn info() -> TvInfo {
        TvInfo {
            manufacturer: "NVIDIA".to_owned(),
            model: "SHIELD Android TV".to_owned(),
            identifier: Some(ID.to_owned()),
            ..TvInfo::default()
        }
    }

    fn quiet(effects: Vec<Effect>) -> Vec<Effect> {
        effects
            .into_iter()
            .filter(|effect| !matches!(effect, Effect::Notice(_)))
            .collect()
    }

    fn connect_of(effects: &[Effect]) -> Option<Generation> {
        effects.iter().find_map(|effect| match effect {
            Effect::Connect { generation, .. } => Some(*generation),
            _ => None,
        })
    }

    fn links(effects: &[Effect]) -> Vec<Link> {
        effects
            .iter()
            .filter_map(|effect| match effect {
                Effect::Link(link) => Some(*link),
                _ => None,
            })
            .collect()
    }

    fn connect(generation: Generation, address: &str) -> Effect {
        Effect::Connect {
            generation,
            address: address.to_owned(),
        }
    }

    /// A machine with a clock of its own. Tests may read the clock; the machine never does.
    struct Tv {
        m: Machine,
        start: Instant,
        now: Instant,
    }

    impl Tv {
        fn new(target: Target) -> Self {
            Self::with_jitter(target, 0.0)
        }

        fn with_jitter(target: Target, jitter: f64) -> Self {
            let start = Instant::now();
            Self {
                m: Machine::new(target, move || jitter),
                start,
                now: start,
            }
        }

        /// The time since the start.
        fn at(&self) -> Duration {
            self.now - self.start
        }

        fn wait(&mut self, duration: Duration) {
            self.now += duration;
        }

        /// The effects without the log lines.
        fn on(&mut self, event: Event) -> Vec<Effect> {
            quiet(self.m.on_event(event, self.now))
        }

        fn tick(&mut self) -> Vec<Effect> {
            self.on(Event::Tick)
        }

        /// Moves the clock to the deadline and ticks.
        fn next(&mut self) -> Vec<Effect> {
            let deadline = self.m.deadline().expect("a deadline");
            assert!(deadline >= self.now, "the deadline is in the past");
            self.now = deadline;
            self.tick()
        }

        /// The time until the deadline.
        fn until_deadline(&self) -> Option<Duration> {
            self.m.deadline().map(|deadline| deadline - self.now)
        }

        fn wake(&mut self) -> Vec<Effect> {
            self.on(Event::Use {
                wanted: true,
                woken: true,
            })
        }

        fn release(&mut self) -> Vec<Effect> {
            self.on(Event::Use {
                wanted: false,
                woken: false,
            })
        }

        fn succeed(&mut self, generation: Generation) -> Vec<Effect> {
            self.on(Event::AttemptSucceeded {
                generation,
                info: info(),
            })
        }

        fn fail(&mut self, generation: Generation, kind: ErrorKind) -> Vec<Effect> {
            self.on(Event::AttemptFailed { generation, kind })
        }

        fn end(&mut self, generation: Generation, kind: ErrorKind) -> Vec<Effect> {
            self.on(Event::ConnectionEnded { generation, kind })
        }

        fn command(&mut self, id: u64) -> Vec<Effect> {
            self.on(Event::Command {
                id: CommandId(id),
                route: Route::Remote,
            })
        }

        /// Wanted and connected; returns the generation of the session.
        fn connected(&mut self) -> Generation {
            let generation = connect_of(&self.wake()).expect("an attempt");
            self.succeed(generation);
            generation
        }

        /// Wanted, and every attempt so far failed at once, `count` times; returns the
        /// generation of the last attempt.
        fn failing(&mut self, count: usize) -> Generation {
            let mut generation = connect_of(&self.wake()).expect("an attempt");
            for _ in 1..count {
                self.fail(generation, ErrorKind::Unreachable);
                generation = self.next_attempt();
            }
            self.fail(generation, ErrorKind::Unreachable);
            generation
        }

        /// Moves through the deadlines, a search among them, to the next attempt.
        fn next_attempt(&mut self) -> Generation {
            for _ in 0..4 {
                if let Some(generation) = connect_of(&self.next()) {
                    return generation;
                }
            }
            panic!("no attempt follows");
        }

        /// The time until the next attempt while the machine waits for it.
        fn attempt_in(&self) -> Option<Duration> {
            match self.m.remote {
                Remote::Waiting { until } => until.map(|until| until - self.now),
                _ => None,
            }
        }

        /// The times of the attempts from now on, while each fails at once, until `end`.
        fn attempt_times(&mut self, end: Duration) -> Vec<Duration> {
            let mut times = Vec::new();
            while self.at() < end {
                let effects = self.next();
                if let Some(generation) = connect_of(&effects) {
                    times.push(self.at());
                    self.fail(generation, ErrorKind::Unreachable);
                }
            }
            times
        }
    }

    // --- 3.2: the rows of design D3 and the scenarios of connection-lifecycle ----------------

    /// "A Remote connects and subscribes", "An entity is subscribed".
    #[test]
    fn a_remote_that_uses_the_tv_connects_at_once() {
        let mut tv = Tv::new(target());
        assert_eq!(tv.m.deadline(), None);
        let effects = tv.wake();
        let generation = connect_of(&effects).expect("an attempt");
        assert_eq!(
            effects,
            [Effect::Link(Link::Connecting), connect(generation, ADDRESS)]
        );
        assert_eq!(tv.until_deadline(), Some(ATTEMPT_LIMIT));
    }

    #[test]
    fn the_first_use_without_a_wake_connects_too() {
        let mut tv = Tv::new(target());
        let effects = tv.on(Event::Use {
            wanted: true,
            woken: false,
        });
        assert!(connect_of(&effects).is_some());
    }

    /// Row `AttemptSucceeded` in `Connecting`.
    #[test]
    fn a_ready_session_is_connected() {
        let mut tv = Tv::new(target());
        let generation = connect_of(&tv.wake()).expect("an attempt");
        tv.wait(ms(300));
        assert_eq!(
            tv.succeed(generation),
            [
                Effect::Link(Link::Connected),
                Effect::Present(Present::Connected(info())),
            ]
        );
        assert_eq!(tv.m.deadline(), None);
    }

    /// Row `Store(DeviceInfo)`: "Missing device information is completed from the TV", once.
    #[test]
    fn a_missing_manufacturer_is_stored_once() {
        let mut tv = Tv::new(Target {
            manufacturer_known: false,
            ..target()
        });
        let generation = tv.connected();
        let stored = Effect::Store(Store::DeviceInfo {
            manufacturer: "NVIDIA".to_owned(),
            model: "SHIELD Android TV".to_owned(),
        });
        tv.wait(secs(60));
        tv.end(generation, ErrorKind::Lost);
        let generation = connect_of(&tv.next()).expect("the immediate attempt");
        assert!(!tv.succeed(generation).contains(&stored));

        let mut tv = Tv::new(Target {
            manufacturer_known: false,
            ..target()
        });
        let generation = connect_of(&tv.wake()).expect("an attempt");
        assert!(tv.succeed(generation).contains(&stored));
    }

    /// Push-to-talk support is compared at every connection and stored when it differs, also
    /// for a TV whose manufacturer is known (design D17 of the change voice-assistant).
    #[test]
    fn push_to_talk_support_is_stored_when_it_differs_at_every_connection() {
        let offering = TvInfo {
            offers_push_to_talk: true,
            ..info()
        };
        let succeed = |tv: &mut Tv, generation, info: &TvInfo| {
            tv.on(Event::AttemptSucceeded {
                generation,
                info: info.clone(),
            })
        };
        let stored = |effects: &[Effect]| -> Vec<bool> {
            effects
                .iter()
                .filter_map(|effect| match effect {
                    Effect::Store(Store::PushToTalk(supports)) => Some(*supports),
                    _ => None,
                })
                .collect()
        };
        // Stored without, offered: stored once.
        let mut tv = Tv::new(target());
        let generation = connect_of(&tv.wake()).expect("an attempt");
        assert_eq!(stored(&succeed(&mut tv, generation, &offering)), [true]);
        tv.wait(secs(60));
        tv.end(generation, ErrorKind::Lost);
        let generation = connect_of(&tv.next()).expect("the immediate attempt");
        assert!(stored(&succeed(&mut tv, generation, &offering)).is_empty());
        // No longer offered: stored as not offered.
        tv.wait(secs(60));
        tv.end(generation, ErrorKind::Lost);
        let generation = connect_of(&tv.next()).expect("the immediate attempt");
        assert_eq!(stored(&succeed(&mut tv, generation, &info())), [false]);
        // The record says so already: nothing.
        let mut tv = Tv::new(Target {
            push_to_talk: true,
            ..target()
        });
        let generation = connect_of(&tv.wake()).expect("an attempt");
        assert!(stored(&succeed(&mut tv, generation, &offering)).is_empty());
    }

    /// Other stored voice support connects again, so that the TV is asked for the new features
    /// (design D9 of the change voice-assistant, design D2 of the change voice-by-support); a
    /// running attempt is replaced.
    #[test]
    fn a_changed_voice_support_connects_again() {
        let mut tv = Tv::new(target());
        let generation = tv.connected();
        tv.wait(secs(60));
        let effects = tv.on(Event::Configured(Target {
            voice: true,
            ..target()
        }));
        assert!(
            effects.contains(&Effect::Stop { generation }),
            "{effects:?}"
        );
        assert!(effects.contains(&Effect::Present(Present::Ended)));
        let next = match connect_of(&effects) {
            Some(next) => next,
            None => connect_of(&tv.next()).expect("an attempt after the gap"),
        };
        assert_ne!(next, generation);
        // Another option changes nothing of the connection.
        tv.succeed(next);
        let effects = tv.on(Event::Configured(Target {
            voice: true,
            cast: false,
            needs_pairing: false,
            ..target()
        }));
        assert!(effects.is_empty(), "{effects:?}");
        // During an attempt: the attempt is replaced.
        let mut tv = Tv::new(target());
        let attempt = connect_of(&tv.wake()).expect("an attempt");
        let effects = tv.on(Event::Configured(Target {
            voice: true,
            ..target()
        }));
        assert!(
            effects.contains(&Effect::Stop {
                generation: attempt
            }),
            "{effects:?}"
        );
        let next = match connect_of(&effects) {
            Some(next) => next,
            None => connect_of(&tv.next()).expect("an attempt after the gap"),
        };
        assert_ne!(next, attempt);
    }

    /// The store effects of a ready session about voice support and the versions.
    fn voice_and_versions(effects: &[Effect]) -> Vec<Store> {
        effects
            .iter()
            .filter_map(|effect| match effect {
                Effect::Store(store @ (Store::SupportsVoice | Store::Versions { .. })) => {
                    Some(store.clone())
                }
                _ => None,
            })
            .collect()
    }

    fn succeed_with(tv: &mut Tv, generation: Generation, info: &TvInfo) -> Vec<Effect> {
        tv.on(Event::AttemptSucceeded {
            generation,
            info: info.clone(),
        })
    }

    /// A connection only adds voice support (design D1 of the change voice-by-support): a TV
    /// stored without it that offers voice emits `SupportsVoice`, at every such connection until
    /// the record says so; one stored with it emits nothing, offered or not; no report removes
    /// it. The machine does not set `Target::voice` itself.
    #[test]
    fn a_connection_that_offers_voice_stores_the_support_and_never_removes_it() {
        let offering = TvInfo {
            offers_voice: true,
            ..info()
        };
        let mut tv = Tv::new(target());
        let generation = connect_of(&tv.wake()).expect("an attempt");
        assert_eq!(
            voice_and_versions(&succeed_with(&mut tv, generation, &offering)),
            [Store::SupportsVoice]
        );
        assert!(!tv.m.target.voice, "the record decides");
        // Reported again before the record arrived: emitted again; the store writes nothing.
        tv.wait(secs(60));
        tv.end(generation, ErrorKind::Lost);
        let generation = connect_of(&tv.next()).expect("the immediate attempt");
        assert_eq!(
            voice_and_versions(&succeed_with(&mut tv, generation, &offering)),
            [Store::SupportsVoice]
        );
        // Stored with it: nothing, whether the TV offers voice or not.
        for offered in [&offering, &info()] {
            let mut tv = Tv::new(Target {
                voice: true,
                ..target()
            });
            let generation = connect_of(&tv.wake()).expect("an attempt");
            let effects = succeed_with(&mut tv, generation, offered);
            assert!(voice_and_versions(&effects).is_empty(), "{effects:?}");
        }
        // Stored without it, not offered: nothing.
        let mut tv = Tv::new(target());
        let generation = connect_of(&tv.wake()).expect("an attempt");
        assert!(voice_and_versions(&succeed_with(&mut tv, generation, &info())).is_empty());
    }

    /// Support added by a connection reaches the machine as a `Configured` with `voice`, which
    /// connects once more, asking for voice; the next report of voice emits nothing (design D2
    /// of the change voice-by-support).
    #[test]
    fn added_voice_support_connects_once_more() {
        let offering = TvInfo {
            offers_voice: true,
            ..info()
        };
        let mut tv = Tv::new(target());
        let generation = connect_of(&tv.wake()).expect("an attempt");
        // Not told as connected: the SDK would pass on a held key press, which would be lost.
        assert_eq!(links(&succeed_with(&mut tv, generation, &offering)), []);
        tv.wait(Duration::from_millis(50));
        let effects = tv.on(Event::Configured(Target {
            voice: true,
            ..target()
        }));
        assert!(
            effects.contains(&Effect::Stop { generation }),
            "{effects:?}"
        );
        assert_eq!(links(&effects), []);
        let next = match connect_of(&effects) {
            Some(next) => next,
            None => connect_of(&tv.next()).expect("an attempt after the gap"),
        };
        let effects = succeed_with(&mut tv, next, &offering);
        assert!(voice_and_versions(&effects).is_empty());
        assert_eq!(links(&effects), [Link::Connected]);
        // The same record again: nothing more.
        let effects = tv.on(Event::Configured(Target {
            voice: true,
            ..target()
        }));
        assert!(effects.is_empty(), "{effects:?}");
    }

    /// The record that adds voice support may not come, as when it cannot be written: the connection
    /// is told as connected after [`VOICE_LIMIT`], once.
    #[test]
    fn a_connection_is_told_when_the_voice_support_is_not_stored() {
        let offering = TvInfo {
            offers_voice: true,
            ..info()
        };
        let mut tv = Tv::new(target());
        let generation = connect_of(&tv.wake()).expect("an attempt");
        assert_eq!(links(&succeed_with(&mut tv, generation, &offering)), []);
        tv.wait(VOICE_LIMIT - Duration::from_millis(1));
        assert_eq!(links(&tv.on(Event::Tick)), []);
        assert_eq!(links(&tv.next()), [Link::Connected]);
        assert_eq!(tv.m.deadline(), None);
    }

    /// The versions the TV reports are stored when one that is not empty differs from the
    /// record; the same or empty ones emit nothing, and a `Configured` with other versions does
    /// nothing (design D9 of the change voice-by-support).
    #[test]
    fn the_versions_are_stored_when_they_differ() {
        let reporting = |service: &str, os: &str| TvInfo {
            remote_service_version: service.to_owned(),
            os_version: os.to_owned(),
            ..info()
        };
        let versions = |service: &str, os: &str| Store::Versions {
            remote_service_version: service.to_owned(),
            os_version: os.to_owned(),
        };
        let mut tv = Tv::new(target());
        let generation = connect_of(&tv.wake()).expect("an attempt");
        assert_eq!(
            voice_and_versions(&succeed_with(
                &mut tv,
                generation,
                &reporting("7.1.1035172387", "12")
            )),
            [versions("7.1.1035172387", "12")]
        );
        // The same at the next connection: nothing.
        tv.wait(secs(60));
        tv.end(generation, ErrorKind::Lost);
        let generation = connect_of(&tv.next()).expect("the immediate attempt");
        assert!(
            voice_and_versions(&succeed_with(
                &mut tv,
                generation,
                &reporting("7.1.1035172387", "12")
            ))
            .is_empty()
        );
        // None reported: nothing.
        tv.wait(secs(60));
        tv.end(generation, ErrorKind::Lost);
        let generation = connect_of(&tv.next()).expect("the immediate attempt");
        assert!(
            voice_and_versions(&succeed_with(&mut tv, generation, &reporting("", ""))).is_empty()
        );
        // An update of the remote service, without the Android version.
        tv.wait(secs(60));
        tv.end(generation, ErrorKind::Lost);
        let generation = connect_of(&tv.next()).expect("the immediate attempt");
        assert_eq!(
            voice_and_versions(&succeed_with(
                &mut tv,
                generation,
                &reporting("7.2.1100000000", "")
            )),
            [versions("7.2.1100000000", "")]
        );
        // The record with other versions: no effect, the session stays.
        let effects = tv.on(Event::Configured(Target {
            remote_service_version: "7.2.1100000000".to_owned(),
            os_version: "12".to_owned(),
            ..target()
        }));
        assert!(effects.is_empty(), "{effects:?}");
        // A record that knows them: nothing.
        let mut tv = Tv::new(Target {
            remote_service_version: "7.1.1035172387".to_owned(),
            os_version: "12".to_owned(),
            ..target()
        });
        let generation = connect_of(&tv.wake()).expect("an attempt");
        assert!(
            voice_and_versions(&succeed_with(
                &mut tv,
                generation,
                &reporting("7.1.1035172387", "12")
            ))
            .is_empty()
        );
    }

    #[test]
    fn a_tv_without_a_manufacturer_stores_nothing() {
        let mut tv = Tv::new(Target {
            manufacturer_known: false,
            ..target()
        });
        let generation = connect_of(&tv.wake()).expect("an attempt");
        let effects = tv.on(Event::AttemptSucceeded {
            generation,
            info: TvInfo::default(),
        });
        assert!(
            !effects
                .iter()
                .any(|effect| matches!(effect, Effect::Store(_)))
        );
    }

    /// A certificate with another identifier is logged; the connection is kept (design D16).
    #[test]
    fn another_identifier_of_a_connected_tv_is_only_logged() {
        let mut tv = Tv::new(target());
        let generation = connect_of(&tv.wake()).expect("an attempt");
        let effects = tv.m.on_event(
            Event::AttemptSucceeded {
                generation,
                info: TvInfo {
                    identifier: Some("112233445566".to_owned()),
                    ..info()
                },
            },
            tv.now,
        );
        assert!(effects.contains(&Effect::Link(Link::Connected)));
        assert!(effects.contains(&Effect::Notice(Notice::OtherIdentifier {
            identifier: "112233445566".to_owned()
        })));
    }

    /// "The Remote wakes up": after standby the attempt follows without a delay.
    #[test]
    fn the_remote_wakes_up() {
        let mut tv = Tv::new(target());
        tv.connected();
        tv.wait(secs(60));
        tv.release();
        tv.wait(secs(600));
        let effects = tv.wake();
        let generation = connect_of(&effects).expect("an attempt at once");
        assert_eq!(
            effects,
            [Effect::Link(Link::Connecting), connect(generation, ADDRESS)]
        );
    }

    /// Never two attempts within 50 ms, also after a release and a wake.
    #[test]
    fn a_wake_right_after_a_release_waits_for_the_gap() {
        let mut tv = Tv::new(target());
        tv.connected();
        tv.release();
        tv.wait(ms(10));
        assert_eq!(tv.wake(), []);
        assert_eq!(tv.until_deadline(), Some(ms(40)));
        let effects = tv.next();
        let generation = connect_of(&effects).expect("an attempt after the gap");
        assert_eq!(
            effects,
            [Effect::Link(Link::Connecting), connect(generation, ADDRESS)]
        );
    }

    /// "Standby" ("A disconnect nobody needs keeps the states"), "The Remote enters standby".
    #[test]
    fn standby_while_connected_keeps_the_states() {
        let mut tv = Tv::new(target());
        let generation = tv.connected();
        tv.wait(secs(60));
        assert_eq!(
            tv.release(),
            [
                Effect::Stop { generation },
                Effect::Link(Link::Disconnected),
                Effect::Present(Present::Released),
            ]
        );
        assert_eq!(tv.m.deadline(), None);
        tv.wait(secs(3600));
        assert_eq!(tv.tick(), []);
    }

    /// "Standby during a connection attempt": the attempts stop.
    #[test]
    fn standby_during_a_connection_attempt() {
        // An attempt runs.
        let mut tv = Tv::new(target());
        let generation = connect_of(&tv.wake()).expect("an attempt");
        assert_eq!(
            tv.release(),
            [
                Effect::Stop { generation },
                Effect::Link(Link::Disconnected)
            ]
        );
        assert_eq!(tv.m.deadline(), None);

        // Between two attempts of a TV that is not reachable: it stays unreachable (settled).
        let mut tv = Tv::new(target());
        tv.failing(3);
        assert_eq!(tv.release(), []);
        assert_eq!(tv.m.deadline(), None);
        tv.wait(secs(3600));
        assert_eq!(tv.tick(), []);

        // During an attempt after failures: the attempt is stopped and the TV stays unreachable.
        let mut tv = Tv::new(target());
        tv.failing(2);
        let generation = tv.next_attempt();
        assert_eq!(
            tv.release(),
            [Effect::Stop { generation }, Effect::Link(Link::Unreachable)]
        );
    }

    /// A release in the moment after a stable connection ended: nothing failed since it was up.
    #[test]
    fn a_release_after_a_stable_loss_is_disconnected() {
        let mut tv = Tv::new(target());
        let generation = tv.connected();
        tv.wait(secs(60));
        tv.end(generation, ErrorKind::Lost);
        let generation = connect_of(&tv.next()).expect("the immediate attempt");
        assert_eq!(
            tv.release(),
            [
                Effect::Stop { generation },
                Effect::Link(Link::Disconnected)
            ]
        );
    }

    /// "Connect requests overlap": the running attempt continues; a wake during it makes the
    /// next attempt at once if it fails.
    #[test]
    fn connect_requests_overlap() {
        let mut tv = Tv::new(target());
        let generation = connect_of(&tv.wake()).expect("an attempt");
        tv.wait(ms(200));
        assert_eq!(tv.wake(), []);
        assert_eq!(
            tv.on(Event::Use {
                wanted: true,
                woken: false
            }),
            []
        );
        tv.wait(ms(100));
        assert_eq!(
            tv.fail(generation, ErrorKind::Unreachable),
            [Effect::Link(Link::Unreachable)]
        );
        // At once: only the gap of 50 ms after the end of the attempt.
        assert_eq!(tv.until_deadline(), Some(policy().min_gap()));
        let effects = tv.next();
        assert_eq!(
            links(&effects),
            [Link::Connecting],
            "a new attempt: {effects:?}"
        );
        assert!(connect_of(&effects).is_some());
    }

    /// A subscription without a wake during an attempt changes nothing.
    #[test]
    fn a_use_without_a_wake_during_an_attempt_keeps_the_delays() {
        let mut tv = Tv::new(target());
        let generation = connect_of(&tv.wake()).expect("an attempt");
        tv.on(Event::Use {
            wanted: true,
            woken: false,
        });
        tv.fail(generation, ErrorKind::Unreachable);
        assert_eq!(tv.until_deadline(), Some(policy().initial()));
    }

    /// "A second Remote": a wake while connected opens nothing.
    #[test]
    fn a_wake_while_connected_changes_nothing() {
        let mut tv = Tv::new(target());
        tv.connected();
        tv.wait(secs(5));
        assert_eq!(tv.wake(), []);
        assert_eq!(tv.m.deadline(), None);
    }

    /// "The TV does not answer": the attempt ends after 10 s and is retried.
    #[test]
    fn the_tv_does_not_answer() {
        let mut tv = Tv::new(target());
        let first = connect_of(&tv.wake()).expect("an attempt");
        let effects = tv.next();
        assert_eq!(tv.at(), ATTEMPT_LIMIT);
        assert_eq!(
            effects,
            [
                Effect::Stop { generation: first },
                Effect::Link(Link::Unreachable)
            ]
        );
        // The delay of 0.5 s counts from the start, so only the gap is left.
        assert_eq!(tv.until_deadline(), Some(policy().min_gap()));
        let second = connect_of(&tv.next()).expect("the next attempt");
        assert!(second > first);
        // A late failure of the stopped attempt changes nothing.
        assert_eq!(tv.fail(first, ErrorKind::Unreachable), []);
    }

    /// "The TV is switched off at the mains": with the default reconnection settings at once,
    /// then after about 0.5, 1, 2 and 4 seconds, and from the delay of 5 s on, about every 5 s.
    #[test]
    fn the_tv_is_switched_off_at_the_mains() {
        let mut tv = Tv::new(target());
        let generation = connect_of(&tv.wake()).expect("an attempt at once");
        assert_eq!(tv.at(), Duration::ZERO);
        tv.fail(generation, ErrorKind::Unreachable);
        let times = tv.attempt_times(secs(28));
        assert_eq!(
            gaps(&times),
            [500, 1000, 2000, 4000, 5000, 5000, 5000, 5000]
        );
    }

    /// "Other reconnection settings": with 2000 ms, 60000 ms and 1.5 at once, then after about
    /// 2, 3, 4.5 and 6.75 seconds, and so on, and from the delay of 60 s on, about every 60 s.
    #[test]
    fn other_reconnection_settings() {
        let mut tv = Tv::new(Target {
            reconnect: other(),
            ..target()
        });
        let generation = connect_of(&tv.wake()).expect("an attempt at once");
        tv.fail(generation, ErrorKind::Unreachable);
        let times = tv.attempt_times(secs(330));
        assert_eq!(
            gaps(&times),
            [
                2000, 3000, 4500, 6750, 10125, 15187, 22781, 34171, 51257, 60000, 60000, 60000
            ]
        );
    }

    /// The jitter shortens each delay by up to a fifth.
    #[test]
    fn the_jitter_shortens_the_delays() {
        let mut tv = Tv::with_jitter(target(), 1.0);
        let generation = connect_of(&tv.wake()).expect("an attempt at once");
        tv.fail(generation, ErrorKind::Unreachable);
        let times = tv.attempt_times(secs(23));
        assert_eq!(
            gaps(&times),
            [400, 800, 1600, 3200, 4000, 4000, 4000, 4000, 4000]
        );
    }

    /// A jitter source that yields no number gives the undisturbed delays: the SDK takes it as no
    /// jitter since integration-rust-sdk#178; the driver's own guard was removed with that pin.
    #[test]
    fn a_jitter_that_is_not_a_number_counts_as_none() {
        let mut tv = Tv::with_jitter(target(), f64::NAN);
        let generation = connect_of(&tv.wake()).expect("an attempt at once");
        tv.fail(generation, ErrorKind::Unreachable);
        let times = tv.attempt_times(secs(10));
        assert_eq!(times.first(), Some(&policy().initial()));
        assert_eq!(times.get(1), Some(&ms(1500)));
    }

    /// "An attempt that timed out": with a maximum delay of 30 s, a delay of 16 s after an
    /// attempt of 10 s is 6 s.
    #[test]
    fn an_attempt_that_timed_out() {
        let mut tv = Tv::new(Target {
            reconnect: Reconnect::from_millis(500, 30_000, 20),
            ..target()
        });
        tv.failing(5);
        let generation = tv.next_attempt();
        let started = tv.at();
        let effects = tv.next();
        assert_eq!(tv.at(), started + ATTEMPT_LIMIT);
        assert!(effects.contains(&Effect::Stop { generation }));
        assert_eq!(tv.attempt_in(), Some(secs(6)));
    }

    /// An attempt that fails after a long time: the delay counts from its start.
    #[test]
    fn the_delay_counts_from_the_start_of_the_attempt() {
        let mut tv = Tv::new(target());
        tv.failing(3);
        let generation = tv.next_attempt();
        tv.wait(secs(3));
        tv.fail(generation, ErrorKind::Unreachable);
        // delay(4) = 4 s from the start, 3 s of which have passed.
        assert_eq!(tv.until_deadline(), Some(secs(1)));
    }

    /// "Wake-up while waiting": the next attempt is made at once and the delays start over.
    #[test]
    fn wake_up_while_waiting() {
        let mut tv = Tv::new(target());
        tv.failing(8);
        // The TV's maximum delay.
        assert_eq!(tv.attempt_in(), Some(secs(5)));
        assert_eq!(tv.attempt_in(), Some(policy().max()));
        tv.wait(secs(1));
        let generation = connect_of(&tv.wake()).expect("an attempt at once");
        tv.fail(generation, ErrorKind::Unreachable);
        assert_eq!(tv.until_deadline(), Some(policy().initial()));
    }

    /// The machine applies the policy of the TV's settings from the start (design D1 of the
    /// change reconnect-policy).
    #[test]
    fn the_machine_applies_the_tvs_policy() {
        assert_eq!(Tv::new(target()).m.policy, policy());
        assert_eq!(policy().initial(), ms(500));
        assert_eq!(policy().max(), secs(5));
        assert!((policy().factor() - 2.0).abs() < f64::EPSILON);
        let tv = Tv::new(Target {
            reconnect: other(),
            ..target()
        });
        assert_eq!(tv.m.policy, other().policy());
    }

    /// Spec `driver-setup` "A changed reconnection setting applies without a restart" (design D2
    /// of the change reconnect-policy): a wait that runs keeps its end, nothing follows, and the
    /// next delay is the new policy's for the same count of failed attempts.
    #[test]
    fn other_reconnection_settings_apply_from_the_next_delay() {
        let mut tv = Tv::new(target());
        tv.failing(4);
        assert_eq!(tv.attempt_in(), Some(secs(4)));
        tv.wait(secs(1));
        let changed = Target {
            reconnect: other(),
            ..target()
        };
        let effects = tv.m.on_event(Event::Configured(changed), tv.now);
        assert_eq!(effects, [], "no effect, not even a notice");
        assert_eq!(tv.attempt_in(), Some(secs(3)), "the wait keeps its end");
        let generation = tv.next_attempt();
        tv.fail(generation, ErrorKind::Unreachable);
        // The fifth failed attempt: 2 s × 1.5⁴.
        assert_eq!(tv.attempt_in(), Some(ms(10_125)));
        assert_eq!(tv.attempt_in(), Some(other().policy().delay(5, 0.0)));
    }

    /// never sees the entity as unavailable.
    #[test]
    fn recovered_at_once() {
        let mut tv = Tv::new(target());
        let generation = tv.connected();
        tv.wait(secs(60));
        assert_eq!(
            tv.end(generation, ErrorKind::Lost),
            [
                Effect::Link(Link::Connecting),
                Effect::Present(Present::Ended)
            ]
        );
        assert_eq!(tv.until_deadline(), Some(policy().min_gap()));
        let effects = tv.next();
        let generation = connect_of(&effects).expect("the immediate attempt");
        assert_eq!(effects, [connect(generation, ADDRESS)]);
        assert_eq!(
            links(&tv.succeed(generation)),
            [Link::Connected],
            "never unreachable"
        );
    }

    /// "Not recovered": the entities change to unavailable when the immediate attempt fails,
    /// and back when a later attempt succeeds.
    #[test]
    fn not_recovered() {
        let mut tv = Tv::new(target());
        let generation = tv.connected();
        tv.wait(secs(60));
        tv.end(generation, ErrorKind::Lost);
        let generation = connect_of(&tv.next()).expect("the immediate attempt");
        assert_eq!(
            tv.fail(generation, ErrorKind::Unreachable),
            [Effect::Link(Link::Unreachable)]
        );
        assert_eq!(tv.until_deadline(), Some(policy().initial()));
        let generation = connect_of(&tv.next()).expect("the next attempt");
        assert_eq!(links(&tv.succeed(generation)), [Link::Connected]);
    }

    /// "A TV that drops every connection at once": the pauses grow as for failed attempts, up
    /// to the TV's maximum delay, and the entities are unavailable between the connections.
    #[test]
    fn a_tv_that_drops_every_connection_at_once() {
        let mut tv = Tv::new(target());
        let mut generation = tv.connected();
        let mut pauses = Vec::new();
        for _ in 0..9 {
            tv.wait(secs(1));
            let effects = tv.end(generation, ErrorKind::Lost);
            assert_eq!(links(&effects), [Link::Unreachable]);
            let ended = tv.at();
            let effects = tv.next();
            generation = connect_of(&effects).expect("the next attempt");
            pauses.push((tv.at() - ended).as_millis());
            assert_eq!(links(&tv.succeed(generation)), [Link::Connected]);
        }
        assert_eq!(
            pauses,
            [500, 1000, 2000, 4000, 5000, 5000, 5000, 5000, 5000]
        );
    }

    /// "Lost soon after a wake": unavailable, and the next attempt after about 0.5 s.
    #[test]
    fn lost_soon_after_a_wake() {
        let mut tv = Tv::new(target());
        let generation = tv.connected();
        tv.wait(secs(10));
        assert_eq!(
            tv.end(generation, ErrorKind::Lost),
            [
                Effect::Link(Link::Unreachable),
                Effect::Present(Present::Ended)
            ]
        );
        assert_eq!(tv.until_deadline(), Some(policy().initial()));
    }

    /// "A late answer of an old connection": events of an ended generation change nothing.
    #[test]
    fn an_event_of_an_old_generation_changes_nothing() {
        let mut tv = Tv::new(target());
        let old = tv.connected();
        tv.wait(secs(60));
        tv.end(old, ErrorKind::Lost);
        let current = connect_of(&tv.next()).expect("the immediate attempt");
        let late = [
            Event::Report {
                generation: old,
                report: Report {
                    power: Some(false),
                    ..Report::default()
                },
            },
            Event::ConnectionEnded {
                generation: old,
                kind: ErrorKind::Lost,
            },
            Event::AttemptSucceeded {
                generation: old,
                info: info(),
            },
            Event::AttemptFailed {
                generation: old,
                kind: ErrorKind::IdentityRejected,
            },
        ];
        for event in late {
            assert_eq!(tv.m.on_event(event.clone(), tv.now), [], "{event:?}");
        }
        tv.succeed(current);
        let report = Report {
            power: Some(true),
            ..Report::default()
        };
        assert_eq!(
            tv.on(Event::Report {
                generation: old,
                report: report.clone()
            }),
            []
        );
        assert_eq!(
            tv.on(Event::Report {
                generation: current,
                report: report.clone()
            }),
            [Effect::Present(Present::Report(report))]
        );
    }

    /// Row `Shutdown`: everything stops, and every later event gives no effect.
    #[test]
    fn shutdown_stops_everything_and_then_nothing() {
        let mut tv = Tv::new(target());
        let generation = tv.connected();
        assert_eq!(
            tv.on(Event::Shutdown),
            [
                Effect::Stop { generation },
                Effect::Present(Present::Released)
            ]
        );
        assert!(tv.m.has_ended());
        assert_eq!(tv.m.deadline(), None);
        assert_eq!(tv.wake(), []);
        assert_eq!(tv.command(1), []);
        assert_eq!(tv.end(generation, ErrorKind::Lost), []);
    }

    /// Rows `Configured` with a new identity fingerprint, by state.
    #[test]
    fn a_new_identity_connects_at_once() {
        let paired_again = Target {
            identity: Some(Fingerprint(8)),
            ..target()
        };

        // Waiting: at once, and the delays start over.
        let mut tv = Tv::new(target());
        tv.failing(8);
        tv.wait(secs(1));
        let generation = connect_of(&tv.on(Event::Configured(paired_again.clone())))
            .expect("an attempt at once");
        tv.fail(generation, ErrorKind::Unreachable);
        assert_eq!(tv.until_deadline(), Some(policy().initial()));

        // Connected: the session is closed, the entities keep their state, a new attempt.
        let mut tv = Tv::new(target());
        let generation = tv.connected();
        assert_eq!(
            tv.on(Event::Configured(paired_again.clone())),
            [
                Effect::Stop { generation },
                Effect::Link(Link::Connecting),
                Effect::Present(Present::Ended),
            ]
        );
        let effects = tv.next();
        assert_eq!(tv.at(), policy().min_gap());
        assert!(connect_of(&effects).is_some());

        // Connecting: the attempt is completed; if it fails, the next follows at once.
        let mut tv = Tv::new(target());
        let generation = connect_of(&tv.wake()).expect("an attempt");
        assert_eq!(tv.on(Event::Configured(paired_again.clone())), []);
        tv.fail(generation, ErrorKind::Unreachable);
        assert_eq!(tv.until_deadline(), Some(policy().min_gap()));

        // Idle: nothing until a Remote uses the TV.
        let mut tv = Tv::new(target());
        assert_eq!(tv.on(Event::Configured(paired_again)), []);
        assert_eq!(tv.m.deadline(), None);
    }

    /// Rows `Configured` with a new address.
    #[test]
    fn a_new_address_is_used() {
        let moved = Target {
            address: OTHER.to_owned(),
            ..target()
        };

        // Waiting: at once, to the new address.
        let mut tv = Tv::new(target());
        tv.failing(8);
        tv.wait(secs(1));
        let effects = tv.on(Event::Configured(moved.clone()));
        let generation = connect_of(&effects).expect("an attempt at once");
        assert!(effects.contains(&connect(generation, OTHER)));

        // Connected: the working connection stays.
        let mut tv = Tv::new(target());
        tv.connected();
        assert_eq!(tv.on(Event::Configured(moved.clone())), []);

        // Connecting: the next attempt uses it, after the usual delay.
        let mut tv = Tv::new(target());
        let generation = connect_of(&tv.wake()).expect("an attempt");
        assert_eq!(tv.on(Event::Configured(moved)), []);
        tv.fail(generation, ErrorKind::Unreachable);
        assert_eq!(tv.until_deadline(), Some(policy().initial()));
        let effects = tv.next();
        let generation = connect_of(&effects).expect("the next attempt");
        assert!(effects.contains(&connect(generation, OTHER)));
    }

    /// A record that changes nothing the machine uses gives no effect.
    #[test]
    fn the_same_record_again_changes_nothing() {
        let mut tv = Tv::new(target());
        tv.connected();
        assert_eq!(tv.on(Event::Configured(target())), []);
    }

    /// Row `Report` in `Connected`.
    #[test]
    fn a_report_is_presented() {
        let mut tv = Tv::new(target());
        let generation = tv.connected();
        let report = Report {
            app: Some("com.netflix.ninja".to_owned()),
            ..Report::default()
        };
        assert_eq!(
            tv.on(Event::Report {
                generation,
                report: report.clone()
            }),
            [Effect::Present(Present::Report(report))]
        );
    }

    /// A `Link` equal to the one before is not sent (design D7).
    #[test]
    fn a_link_is_never_repeated() {
        let mut tv = Tv::new(target());
        let mut sent = Vec::new();
        let generation = connect_of(&tv.wake()).expect("an attempt");
        sent.extend(links(&[Effect::Link(Link::Connecting)]));
        sent.extend(links(&tv.fail(generation, ErrorKind::Unreachable)));
        for _ in 0..5 {
            let effects = tv.next();
            sent.extend(links(&effects));
            if let Some(generation) = connect_of(&effects) {
                sent.extend(links(&tv.fail(generation, ErrorKind::Unreachable)));
            }
        }
        assert_eq!(sent.len(), 12, "{sent:?}");
        assert!(sent.windows(2).all(|pair| pair[0] != pair[1]), "{sent:?}");
    }

    /// No attempt without a stored identity: the TV needs pairing.
    #[test]
    fn a_tv_without_an_identity_is_not_connected() {
        let mut tv = Tv::new(Target {
            identity: None,
            ..target()
        });
        let effects = tv.m.on_event(
            Event::Use {
                wanted: true,
                woken: true,
            },
            tv.now,
        );
        assert_eq!(
            effects,
            [
                Effect::Notice(Notice::NoIdentity),
                Effect::Link(Link::Unreachable)
            ]
        );
        assert_eq!(tv.m.deadline(), None);
        assert_eq!(tv.wake(), []);
        let generation = connect_of(&tv.on(Event::Configured(target()))).expect("paired");
        assert!(
            tv.succeed(generation)
                .contains(&Effect::Link(Link::Connected))
        );
    }

    /// An error kind that is not a rejection is retried, also one the machine does not know.
    #[test]
    fn every_other_error_is_retried() {
        for kind in [
            ErrorKind::Unreachable,
            ErrorKind::Lost,
            ErrorKind::Protocol,
            ErrorKind::RequestTimedOut,
            ErrorKind::InvalidRequest,
            ErrorKind::PairingRejected,
            ErrorKind::InvalidCode,
        ] {
            let mut tv = Tv::new(target());
            let generation = connect_of(&tv.wake()).expect("an attempt");
            let effects = tv.fail(generation, kind);
            assert_eq!(effects, [Effect::Link(Link::Unreachable)], "{kind:?}");
            assert_eq!(tv.until_deadline(), Some(policy().initial()), "{kind:?}");
        }
    }

    /// An identity that cannot be loaded is logged as an error once, and retried.
    #[test]
    fn an_unusable_identity_is_logged_once() {
        let mut tv = Tv::new(target());
        let mut notices = 0;
        let mut generation = connect_of(&tv.wake()).expect("an attempt");
        for _ in 0..3 {
            let effects = tv.m.on_event(
                Event::AttemptFailed {
                    generation,
                    kind: ErrorKind::InvalidRequest,
                },
                tv.now,
            );
            notices += effects
                .iter()
                .filter(|effect| matches!(effect, Effect::Notice(Notice::IdentityUnusable)))
                .count();
            generation = connect_of(&tv.next()).expect("the next attempt");
        }
        assert_eq!(notices, 1);
    }

    // --- 4.1: a rejected identity (design D5) --------------------------------------------------

    fn identify_of(effects: &[Effect]) -> Vec<(Generation, String)> {
        effects
            .iter()
            .filter_map(|effect| match effect {
                Effect::Identify {
                    generation,
                    address,
                } => Some((*generation, address.clone())),
                _ => None,
            })
            .collect()
    }

    fn search_of(effects: &[Effect]) -> Option<Generation> {
        effects.iter().find_map(|effect| match effect {
            Effect::Search { generation } => Some(*generation),
            _ => None,
        })
    }

    fn identified(generation: Generation, address: &str, identifier: Option<&str>) -> Event {
        Event::Identified {
            generation,
            address: address.to_owned(),
            identifier: identifier.map(str::to_owned),
        }
    }

    fn mark(needs: bool) -> Effect {
        Effect::Store(Store::NeedsPairing {
            needs,
            identity: FP,
        })
    }

    impl Tv {
        /// The attempt of this generation is rejected; returns the generation of the
        /// verification.
        fn reject(&mut self, generation: Generation) -> Generation {
            let effects = self.fail(generation, ErrorKind::IdentityRejected);
            let identify = identify_of(&effects);
            assert_eq!(identify.len(), 1, "one verification: {effects:?}");
            assert_eq!(identify[0].1, ADDRESS, "at the address of the attempt");
            identify[0].0
        }

        /// The search that is due next; returns its generation. With the default delays about
        /// ten attempts come before the first search.
        fn next_search(&mut self) -> Generation {
            for _ in 0..32 {
                let effects = self.next();
                if let Some(generation) = search_of(&effects) {
                    return generation;
                }
                if let Some(generation) = connect_of(&effects) {
                    self.fail(generation, ErrorKind::Unreachable);
                }
            }
            panic!("no search follows");
        }

        fn is_stopped(&self) -> bool {
            matches!(self.m.remote, Remote::Stopped)
        }
    }

    /// "The pairing was removed on the TV" (both requirements): the certificate carries the
    /// TV's own identifier, so the TV is marked and the attempts stop.
    #[test]
    fn the_pairing_was_removed_on_the_tv() {
        let mut tv = Tv::new(target());
        let generation = connect_of(&tv.wake()).expect("an attempt");
        let verification = tv.reject(generation);
        assert_eq!(tv.until_deadline(), Some(VERIFY_LIMIT));
        tv.wait(ms(200));
        assert_eq!(
            tv.on(identified(verification, ADDRESS, Some(ID))),
            [mark(true)]
        );
        assert!(tv.is_stopped());
        assert_eq!(tv.m.deadline(), None, "it does not retry on its own");
        tv.wait(secs(3600));
        assert_eq!(tv.tick(), []);
        // The identifier is compared without regard to case.
        let mut tv = Tv::new(target());
        let generation = connect_of(&tv.wake()).expect("an attempt");
        let verification = tv.reject(generation);
        let own = ID.to_ascii_lowercase();
        assert_eq!(
            tv.on(identified(verification, ADDRESS, Some(&own))),
            [mark(true)]
        );
    }

    /// The rejection is shown at once: unreachable, also while the certificate is read.
    #[test]
    fn a_rejection_makes_the_tv_unreachable_at_once() {
        let mut tv = Tv::new(target());
        let generation = connect_of(&tv.wake()).expect("an attempt");
        let effects = tv.fail(generation, ErrorKind::IdentityRejected);
        assert_eq!(links(&effects), [Link::Unreachable]);
    }

    /// "Also after a restart of the driver": the stored mark answers commands with "needs
    /// pairing" before any attempt.
    #[test]
    fn the_mark_is_read_from_the_record() {
        let mut tv = Tv::new(Target {
            needs_pairing: true,
            ..target()
        });
        assert_eq!(
            tv.command(1),
            [Effect::Answer {
                id: CommandId(1),
                rejection: Rejection::NeedsPairing
            }]
        );
    }

    /// "Rejected while reconnecting".
    #[test]
    fn rejected_while_reconnecting() {
        let mut tv = Tv::new(target());
        let generation = tv.connected();
        tv.wait(secs(60));
        tv.end(generation, ErrorKind::Lost);
        let generation = connect_of(&tv.next()).expect("the immediate attempt");
        let verification = tv.reject(generation);
        assert_eq!(
            tv.on(identified(verification, ADDRESS, Some(ID))),
            [mark(true)]
        );
        assert!(tv.is_stopped());
        assert_eq!(tv.m.deadline(), None);
    }

    /// "Another try after wake-up": one attempt, also with a stored mark, and a stop again
    /// without a second store of the mark.
    #[test]
    fn another_try_after_wake_up() {
        let mut tv = Tv::new(target());
        let generation = connect_of(&tv.wake()).expect("an attempt");
        let verification = tv.reject(generation);
        tv.on(identified(verification, ADDRESS, Some(ID)));
        tv.release();
        tv.wait(secs(60));
        let generation = connect_of(&tv.wake()).expect("one attempt after the wake");
        let verification = tv.reject(generation);
        assert_eq!(tv.on(identified(verification, ADDRESS, Some(ID))), []);
        assert!(tv.is_stopped());

        // A wake while the TV is stopped, without a release in between.
        tv.wait(secs(60));
        assert!(connect_of(&tv.wake()).is_some());

        // A TV imported with the mark is tried once when a Remote uses it.
        let mut tv = Tv::new(Target {
            needs_pairing: true,
            ..target()
        });
        assert!(connect_of(&tv.wake()).is_some());
    }

    /// "The mark is removed": at the next success, and stored.
    #[test]
    fn the_mark_is_removed() {
        let mut tv = Tv::new(Target {
            needs_pairing: true,
            ..target()
        });
        let generation = connect_of(&tv.wake()).expect("an attempt");
        assert_eq!(
            tv.succeed(generation),
            [
                Effect::Link(Link::Connected),
                Effect::Present(Present::Connected(info())),
                mark(false),
            ]
        );
        // Not again at the next connection.
        tv.wait(secs(60));
        tv.end(generation, ErrorKind::Lost);
        let generation = connect_of(&tv.next()).expect("the immediate attempt");
        assert!(!tv.succeed(generation).contains(&mark(false)));
    }

    /// "The link drops during the handshake": no mark, the attempt is retried.
    #[test]
    fn the_link_drops_during_the_handshake() {
        let mut tv = Tv::new(target());
        let generation = connect_of(&tv.wake()).expect("an attempt");
        let effects = tv.fail(generation, ErrorKind::Unreachable);
        assert!(identify_of(&effects).is_empty());
        assert!(
            !effects
                .iter()
                .any(|effect| matches!(effect, Effect::Store(_)))
        );
        assert!(connect_of(&tv.next()).is_some());
    }

    /// "Two TVs swapped their addresses": another device answered, so the TV is not marked; the
    /// search starts at once, finds the TV at the other address and connects.
    #[test]
    fn two_tvs_swapped_their_addresses() {
        let mut tv = Tv::new(target());
        let generation = connect_of(&tv.wake()).expect("an attempt");
        let verification = tv.reject(generation);
        tv.wait(ms(100));
        let effects = tv.on(identified(verification, ADDRESS, Some("112233445566")));
        assert!(!effects.contains(&mark(true)));
        let search = search_of(&effects).expect("a search at once");
        assert!(!tv.is_stopped());
        let effects = tv.on(Event::SearchFinished {
            generation: search,
            addresses: vec![ADDRESS.to_owned(), OTHER.to_owned()],
        });
        assert_eq!(identify_of(&effects), [(search, OTHER.to_owned())]);
        let effects = tv.on(identified(search, OTHER, Some(ID)));
        let generation = connect_of(&effects).expect("an attempt at once");
        assert_eq!(
            effects,
            [
                Effect::Store(Store::Address(OTHER.to_owned())),
                Effect::Link(Link::Connecting),
                connect(generation, OTHER),
            ]
        );
    }

    /// A verification that does not end within 10 s counts as rejected.
    #[test]
    fn a_verification_that_times_out_counts_as_rejected() {
        let mut tv = Tv::new(target());
        let generation = connect_of(&tv.wake()).expect("an attempt");
        let verification = tv.reject(generation);
        let effects = tv.next();
        assert_eq!(tv.at(), VERIFY_LIMIT);
        assert_eq!(
            effects,
            [
                Effect::Stop {
                    generation: verification
                },
                mark(true)
            ]
        );
        assert!(tv.is_stopped());
        // A late answer changes nothing.
        assert_eq!(tv.on(identified(verification, ADDRESS, Some("1122"))), []);
    }

    /// No answer from the pairing port counts as rejected too.
    #[test]
    fn an_unreadable_certificate_counts_as_rejected() {
        let mut tv = Tv::new(target());
        let generation = connect_of(&tv.wake()).expect("an attempt");
        let verification = tv.reject(generation);
        assert_eq!(tv.on(identified(verification, ADDRESS, None)), [mark(true)]);
    }

    /// A wake during the verification: the TV is marked, and one attempt follows.
    #[test]
    fn a_wake_during_the_verification_makes_one_attempt() {
        let mut tv = Tv::new(target());
        let generation = connect_of(&tv.wake()).expect("an attempt");
        let verification = tv.reject(generation);
        assert_eq!(tv.wake(), []);
        tv.wait(ms(100));
        let effects = tv.on(identified(verification, ADDRESS, Some(ID)));
        assert!(effects.contains(&mark(true)));
        let generation = connect_of(&effects).expect("one attempt");
        let verification = tv.reject(generation);
        tv.on(identified(verification, ADDRESS, Some(ID)));
        assert!(tv.is_stopped());
        assert_eq!(tv.m.deadline(), None);
    }

    /// A TV paired again while its old identity is verified is never marked (design D11).
    #[test]
    fn a_tv_paired_again_meanwhile_is_not_marked() {
        let mut tv = Tv::new(target());
        let generation = connect_of(&tv.wake()).expect("an attempt");
        let verification = tv.reject(generation);
        let paired_again = Target {
            identity: Some(Fingerprint(8)),
            ..target()
        };
        assert_eq!(tv.on(Event::Configured(paired_again)), []);
        tv.wait(ms(100));
        let effects = tv.on(identified(verification, ADDRESS, Some(ID)));
        assert!(
            !effects
                .iter()
                .any(|effect| matches!(effect, Effect::Store(_)))
        );
        assert!(connect_of(&effects).is_some(), "the new identity at once");
    }

    /// A new identity for a stopped TV: at once.
    #[test]
    fn a_new_identity_ends_the_stop() {
        let mut tv = Tv::new(target());
        let generation = connect_of(&tv.wake()).expect("an attempt");
        let verification = tv.reject(generation);
        tv.on(identified(verification, ADDRESS, Some(ID)));
        let paired_again = Target {
            identity: Some(Fingerprint(8)),
            ..target()
        };
        tv.wait(secs(5));
        let generation =
            connect_of(&tv.on(Event::Configured(paired_again))).expect("an attempt at once");
        let effects = tv.succeed(generation);
        assert!(
            !effects.contains(&mark(false)),
            "the new pairing has no mark"
        );
        // A new address alone does not.
        let mut tv = Tv::new(target());
        let generation = connect_of(&tv.wake()).expect("an attempt");
        let verification = tv.reject(generation);
        tv.on(identified(verification, ADDRESS, Some(ID)));
        let moved = Target {
            address: OTHER.to_owned(),
            ..target()
        };
        assert_eq!(tv.on(Event::Configured(moved)), []);
        assert!(tv.is_stopped());
    }

    // --- 4.2: the search for a new address (design D6) -----------------------------------------

    /// "The router gave the TV a new address": after 30 s without success a search finds it,
    /// stores the address and connects.
    #[test]
    fn the_router_gave_the_tv_a_new_address() {
        let mut tv = Tv::new(target());
        let generation = connect_of(&tv.wake()).expect("an attempt");
        tv.fail(generation, ErrorKind::Unreachable);
        let search = tv.next_search();
        assert_eq!(tv.at(), SEARCH_AFTER);
        let effects = tv.on(Event::SearchFinished {
            generation: search,
            addresses: vec![OTHER.to_owned()],
        });
        assert_eq!(identify_of(&effects), [(search, OTHER.to_owned())]);
        tv.wait(ms(300));
        let effects = tv.on(identified(search, OTHER, Some(ID)));
        assert!(effects.contains(&Effect::Store(Store::Address(OTHER.to_owned()))));
        let generation = connect_of(&effects).expect("an attempt at once");
        assert!(effects.contains(&connect(generation, OTHER)));
        assert!(
            tv.succeed(generation)
                .contains(&Effect::Link(Link::Connected))
        );
        assert_eq!(tv.m.deadline(), None, "no further search");
    }

    /// "The network is not ready": a failed search is an empty result; the attempts go on and
    /// the search is repeated 30 s after its start.
    #[test]
    fn the_network_is_not_ready() {
        let mut tv = Tv::new(target());
        let generation = connect_of(&tv.wake()).expect("an attempt");
        tv.fail(generation, ErrorKind::Unreachable);
        let first = tv.next_search();
        let started = tv.at();
        assert_eq!(
            tv.on(Event::SearchFinished {
                generation: first,
                addresses: Vec::new(),
            }),
            []
        );
        let second = tv.next_search();
        assert!(second > first);
        assert_eq!(tv.at(), started + SEARCH_INTERVAL);
        // Attempts were made in between.
        assert!(matches!(
            tv.m.remote,
            Remote::Waiting { .. } | Remote::Connecting(_)
        ));
    }

    /// "Two TVs with the same name": only the certificate identifier counts.
    #[test]
    fn two_tvs_with_the_same_name() {
        let mut tv = Tv::new(target());
        let generation = connect_of(&tv.wake()).expect("an attempt");
        tv.fail(generation, ErrorKind::Unreachable);
        let search = tv.next_search();
        tv.on(Event::SearchFinished {
            generation: search,
            addresses: vec![OTHER.to_owned()],
        });
        let effects = tv.on(identified(search, OTHER, Some("112233445566")));
        assert!(
            !effects
                .iter()
                .any(|effect| matches!(effect, Effect::Store(_)))
        );
        assert!(connect_of(&effects).is_none());
        assert!(tv.m.search.running.is_none(), "the search is over");
    }

    /// "Found while waiting": the new address is tried without waiting for the rest of the
    /// delay, and the delays start over.
    #[test]
    fn found_while_waiting() {
        // A maximum delay of 30 s, so that the search runs during a long wait.
        let mut tv = Tv::new(Target {
            reconnect: Reconnect::from_millis(500, 30_000, 20),
            ..target()
        });
        tv.failing(8);
        // The search runs while the machine waits 30 s.
        let search = tv.m.search.running.as_ref().map(|run| run.generation);
        let search = match search {
            Some(search) => search,
            None => tv.next_search(),
        };
        assert!(tv.attempt_in().is_some_and(|wait| wait > secs(5)));
        tv.wait(secs(1));
        tv.on(Event::SearchFinished {
            generation: search,
            addresses: vec![OTHER.to_owned()],
        });
        let effects = tv.on(identified(search, OTHER, Some(ID)));
        let generation = connect_of(&effects).expect("an attempt at once");
        tv.fail(generation, ErrorKind::Unreachable);
        assert_eq!(tv.attempt_in(), Some(policy().initial()));
    }

    /// "An address that was found is tried at once": an attempt that runs is completed first.
    #[test]
    fn found_during_an_attempt_is_tried_after_it() {
        let mut tv = Tv::new(target());
        tv.failing(7);
        let search = tv.next_search();
        let generation = tv.next_attempt();
        tv.on(Event::SearchFinished {
            generation: search,
            addresses: vec![OTHER.to_owned()],
        });
        let effects = tv.on(identified(search, OTHER, Some(ID)));
        assert!(
            connect_of(&effects).is_none(),
            "the attempt is completed first"
        );
        tv.wait(secs(2));
        tv.fail(generation, ErrorKind::Unreachable);
        assert_eq!(tv.until_deadline(), Some(policy().min_gap()));
        let effects = tv.next();
        let generation = connect_of(&effects).expect("the new address at once");
        assert!(effects.contains(&connect(generation, OTHER)));
    }

    /// A success stops the search, and its late results give no effect.
    #[test]
    fn a_success_stops_the_search() {
        let mut tv = Tv::new(target());
        tv.failing(7);
        let search = tv.next_search();
        let generation = tv.next_attempt();
        let effects = tv.succeed(generation);
        assert!(effects.contains(&Effect::Stop { generation: search }));
        assert_eq!(
            tv.on(Event::SearchFinished {
                generation: search,
                addresses: vec![OTHER.to_owned()],
            }),
            []
        );
        assert_eq!(tv.on(identified(search, OTHER, Some(ID))), []);
    }

    /// At most 8 candidates, without duplicates and without the current address; the TV found
    /// among them stops the reads of the others.
    #[test]
    fn a_search_reads_at_most_eight_candidates() {
        let mut tv = Tv::new(target());
        let generation = connect_of(&tv.wake()).expect("an attempt");
        tv.fail(generation, ErrorKind::Unreachable);
        let search = tv.next_search();
        let mut addresses: Vec<String> =
            (1..=12).map(|n| format!("192.168.1.{}", 100 + n)).collect();
        addresses.insert(0, ADDRESS.to_owned());
        addresses.insert(2, addresses[1].clone());
        addresses.insert(3, String::new());
        let effects = tv.on(Event::SearchFinished {
            generation: search,
            addresses,
        });
        let read: Vec<String> = identify_of(&effects).into_iter().map(|(_, a)| a).collect();
        let expected: Vec<String> = (1..=8).map(|n| format!("192.168.1.{}", 100 + n)).collect();
        assert_eq!(read, expected);
        // An address that was not asked for is not taken.
        assert_eq!(tv.on(identified(search, "192.168.1.112", Some(ID))), []);
        let effects = tv.on(identified(search, "192.168.1.104", Some(ID)));
        assert!(effects.contains(&Effect::Stop { generation: search }));
        assert!(effects.contains(&Effect::Store(Store::Address("192.168.1.104".to_owned()))));
    }

    /// One search at a time: one that still runs at its next time is started anew.
    #[test]
    fn a_search_that_does_not_end_is_started_anew() {
        let mut tv = Tv::new(target());
        let generation = connect_of(&tv.wake()).expect("an attempt");
        tv.fail(generation, ErrorKind::Unreachable);
        let first = tv.next_search();
        let started = tv.at();
        let mut effects = Vec::new();
        while tv.at() < started + SEARCH_INTERVAL {
            effects = tv.next();
            if let Some(generation) = connect_of(&effects) {
                tv.fail(generation, ErrorKind::Unreachable);
            }
        }
        let second = search_of(&effects).expect("the next search");
        assert!(effects.contains(&Effect::Stop { generation: first }));
        let stop = effects
            .iter()
            .position(|effect| *effect == Effect::Stop { generation: first });
        let start = effects
            .iter()
            .position(|effect| *effect == Effect::Search { generation: second });
        assert!(stop < start);
    }

    /// No search while stopped, connected or not used.
    #[test]
    fn no_search_while_stopped_connected_or_idle() {
        // Connected.
        let mut tv = Tv::new(target());
        tv.connected();
        assert_eq!(tv.m.deadline(), None);
        // Stopped after a rejection, also after 30 s of failures.
        let mut tv = Tv::new(target());
        tv.failing(7);
        let generation = tv.next_attempt();
        let verification = tv.reject(generation);
        let effects = tv.on(identified(verification, ADDRESS, Some(ID)));
        assert!(
            effects
                .iter()
                .all(|effect| !matches!(effect, Effect::Search { .. })),
            "{effects:?}"
        );
        assert_eq!(tv.m.deadline(), None);
        // Not used.
        let mut tv = Tv::new(target());
        tv.failing(3);
        tv.release();
        assert_eq!(tv.m.deadline(), None);
    }

    /// A TV without an address is searched for at once.
    #[test]
    fn a_tv_without_an_address_is_searched_at_once() {
        let mut tv = Tv::new(Target {
            address: String::new(),
            ..target()
        });
        let effects = tv.wake();
        assert_eq!(links(&effects), [Link::Unreachable]);
        let search = search_of(&effects).expect("a search at once");
        assert!(connect_of(&effects).is_none());
        tv.on(Event::SearchFinished {
            generation: search,
            addresses: vec![OTHER.to_owned()],
        });
        let effects = tv.on(identified(search, OTHER, Some(ID)));
        assert!(connect_of(&effects).is_some());
        // Not found: again after the interval.
        let mut tv = Tv::new(Target {
            address: String::new(),
            ..target()
        });
        let search = search_of(&tv.wake()).expect("a search at once");
        tv.on(Event::SearchFinished {
            generation: search,
            addresses: Vec::new(),
        });
        assert_eq!(tv.until_deadline(), Some(SEARCH_INTERVAL));
        assert!(search_of(&tv.next()).is_some());
    }

    // --- 4.3: commands (design D9) ---------------------------------------------------------------

    fn answer(id: u64, rejection: Rejection) -> Effect {
        Effect::Answer {
            id: CommandId(id),
            rejection,
        }
    }

    /// A command in each state of design D3.
    #[test]
    fn a_command_is_sent_only_on_a_ready_session() {
        // Idle.
        let mut tv = Tv::new(target());
        assert_eq!(tv.command(1), [answer(1, Rejection::NotConnected)]);
        // Connecting.
        let generation = connect_of(&tv.wake()).expect("an attempt");
        assert_eq!(tv.command(2), [answer(2, Rejection::NotConnected)]);
        // Waiting.
        tv.fail(generation, ErrorKind::Unreachable);
        assert_eq!(tv.command(3), [answer(3, Rejection::NotConnected)]);
        // Connected: on the session of this generation.
        let generation = connect_of(&tv.next()).expect("the next attempt");
        tv.succeed(generation);
        assert_eq!(
            tv.command(4),
            [Effect::Execute {
                generation,
                id: CommandId(4)
            }]
        );
        // Verifying: not yet marked.
        tv.wait(secs(60));
        tv.end(generation, ErrorKind::Lost);
        let generation = connect_of(&tv.next()).expect("the immediate attempt");
        let verification = tv.reject(generation);
        assert_eq!(tv.command(5), [answer(5, Rejection::NotConnected)]);
        // Stopped.
        tv.on(identified(verification, ADDRESS, Some(ID)));
        assert_eq!(tv.command(6), [answer(6, Rejection::NeedsPairing)]);
        // Marked and not connected: idle, connecting and waiting.
        tv.release();
        assert_eq!(tv.command(7), [answer(7, Rejection::NeedsPairing)]);
        tv.wait(secs(60));
        let generation = connect_of(&tv.wake()).expect("the attempt after the wake");
        assert_eq!(tv.command(8), [answer(8, Rejection::NeedsPairing)]);
        tv.fail(generation, ErrorKind::Unreachable);
        assert_eq!(tv.command(9), [answer(9, Rejection::NeedsPairing)]);
        // Connected again: the mark is removed.
        let generation = tv.next_attempt();
        tv.succeed(generation);
        assert_eq!(
            tv.command(10),
            [Effect::Execute {
                generation,
                id: CommandId(10)
            }]
        );
        // Without an identity.
        let mut tv = Tv::new(Target {
            identity: None,
            ..target()
        });
        assert_eq!(tv.command(11), [answer(11, Rejection::NeedsPairing)]);
    }

    // --- 4.4: Google Cast (design D8) -----------------------------------------------------------

    fn with_cast() -> Target {
        Target {
            cast: true,
            ..target()
        }
    }

    fn open_cast_of(effects: &[Effect]) -> Option<Generation> {
        effects.iter().find_map(|effect| match effect {
            Effect::OpenCast { generation, .. } => Some(*generation),
            _ => None,
        })
    }

    fn power(generation: Generation, on: bool) -> Event {
        Event::Report {
            generation,
            report: Report {
                power: Some(on),
                ..Report::default()
            },
        }
    }

    impl Tv {
        /// Connected with Google Cast opened; returns the generations of the session and of
        /// Google Cast.
        fn connected_with_cast(&mut self) -> (Generation, Generation) {
            let generation = connect_of(&self.wake()).expect("an attempt");
            let cast = open_cast_of(&self.succeed(generation)).expect("Google Cast");
            (generation, cast)
        }

        fn cast_waits(&self) -> Option<Duration> {
            match self.m.cast.state {
                CastState::Waiting { until } => Some(until - self.now),
                _ => None,
            }
        }
    }

    /// "Option disabled".
    #[test]
    fn no_google_cast_without_the_option() {
        let mut tv = Tv::new(target());
        let generation = connect_of(&tv.wake()).expect("an attempt");
        assert!(open_cast_of(&tv.succeed(generation)).is_none());
        assert_eq!(tv.on(power(generation, true)).len(), 1, "only the report");
    }

    /// "Option enabled": opened to the same address when the remote connection is up.
    #[test]
    fn google_cast_opens_with_the_remote_connection() {
        let mut tv = Tv::new(with_cast());
        let generation = connect_of(&tv.wake()).expect("an attempt");
        let effects = tv.succeed(generation);
        let cast = open_cast_of(&effects).expect("Google Cast");
        assert!(cast > generation);
        assert_eq!(
            effects.last(),
            Some(&Effect::OpenCast {
                generation: cast,
                address: ADDRESS.to_owned()
            })
        );
        assert_eq!(tv.until_deadline(), Some(CAST_ATTEMPT_LIMIT));
        assert_eq!(tv.on(Event::CastConnected { generation: cast }), []);
        assert_eq!(tv.m.deadline(), None);
    }

    /// "TV switched on": after the TV closed Google Cast in standby, it is opened at once when
    /// the TV reports that it is on.
    #[test]
    fn google_cast_reopens_when_the_tv_is_switched_on() {
        let mut tv = Tv::new(with_cast());
        let (generation, cast) = tv.connected_with_cast();
        tv.on(Event::CastConnected { generation: cast });
        tv.wait(secs(120));
        tv.on(power(generation, false));
        tv.wait(secs(1));
        assert_eq!(tv.on(Event::CastEnded { generation: cast }), []);
        assert_eq!(tv.m.deadline(), None, "asleep while the TV is off");
        tv.wait(secs(600));
        let effects = tv.on(power(generation, true));
        let again = open_cast_of(&effects).expect("Google Cast at once");
        assert!(again > cast);
    }

    /// A failed Google Cast attempt while the TV is off waits for "on"; a delay that runs is cut
    /// short by it.
    #[test]
    fn google_cast_sleeps_while_the_tv_is_off() {
        let mut tv = Tv::new(with_cast());
        let (generation, cast) = tv.connected_with_cast();
        tv.on(Event::CastEnded { generation: cast });
        assert_eq!(tv.cast_waits(), Some(policy().initial()));
        tv.on(power(generation, false));
        assert_eq!(tv.m.deadline(), None);
        tv.wait(secs(5));
        assert!(open_cast_of(&tv.on(power(generation, true))).is_some());
    }

    /// "Nobody needs the TV": Google Cast is closed with the remote connection.
    #[test]
    fn google_cast_is_closed_when_nobody_needs_the_tv() {
        let mut tv = Tv::new(with_cast());
        let (generation, cast) = tv.connected_with_cast();
        tv.on(Event::CastConnected { generation: cast });
        let effects = tv.release();
        assert!(effects.contains(&Effect::Stop { generation: cast }));
        assert!(effects.contains(&Effect::Stop { generation }));
        assert_eq!(tv.on(Event::CastEnded { generation: cast }), []);
        assert_eq!(tv.m.deadline(), None);
        // Also at shutdown.
        let mut tv = Tv::new(with_cast());
        let (_, cast) = tv.connected_with_cast();
        assert!(
            tv.on(Event::Shutdown)
                .contains(&Effect::Stop { generation: cast })
        );
    }

    /// "Google Cast connection lost": opened again while the remote connection is up, with the
    /// retry policy.
    #[test]
    fn a_lost_google_cast_connection_is_opened_again() {
        // After a stable connection: at once.
        let mut tv = Tv::new(with_cast());
        let (_, cast) = tv.connected_with_cast();
        tv.on(Event::CastConnected { generation: cast });
        tv.wait(secs(60));
        assert_eq!(tv.on(Event::CastEnded { generation: cast }), []);
        assert_eq!(tv.until_deadline(), Some(policy().min_gap()));
        let again = open_cast_of(&tv.next()).expect("Google Cast again");
        // After a short one: the delays grow.
        tv.on(Event::CastConnected { generation: again });
        tv.wait(secs(2));
        tv.on(Event::CastEnded { generation: again });
        assert_eq!(tv.cast_waits(), Some(policy().initial()));
        let third = open_cast_of(&tv.next()).expect("Google Cast again");
        tv.on(Event::CastEnded { generation: third });
        assert_eq!(tv.cast_waits(), Some(secs(1)));
    }

    /// "TV without Google Cast": the remote connection and the commands are not touched; the
    /// attempts follow the delays.
    #[test]
    fn a_tv_without_google_cast() {
        let mut tv = Tv::new(with_cast());
        let (generation, mut cast) = tv.connected_with_cast();
        let mut waits = Vec::new();
        for id in 0..6 {
            let effects = tv.on(Event::CastEnded { generation: cast });
            assert!(links(&effects).is_empty(), "never a link: {effects:?}");
            waits.push(tv.cast_waits().expect("a delay").as_millis());
            assert_eq!(
                tv.command(id),
                [Effect::Execute {
                    generation,
                    id: CommandId(id)
                }]
            );
            cast = open_cast_of(&tv.next()).expect("the next Google Cast attempt");
        }
        assert_eq!(waits, [500, 1000, 2000, 4000, 5000, 5000]);
        assert_eq!(tv.m.link, Some(Link::Connected));
    }

    /// "Google Cast follows the same delays", with other reconnection settings: 2, 3, 4.5 and
    /// 6.75 s (design D1 of the change reconnect-policy).
    #[test]
    fn google_cast_waits_the_delays_of_the_tvs_settings() {
        let mut tv = Tv::new(Target {
            reconnect: other(),
            ..with_cast()
        });
        let (_, mut cast) = tv.connected_with_cast();
        let mut waits = Vec::new();
        for _ in 0..4 {
            tv.on(Event::CastEnded { generation: cast });
            waits.push(tv.cast_waits().expect("a delay").as_millis());
            cast = open_cast_of(&tv.next()).expect("the next Google Cast attempt");
        }
        assert_eq!(waits, [2000, 3000, 4500, 6750]);
    }

    /// A change of the reconnection settings while Google Cast waits: the wait keeps its end,
    /// and the next delay is the new policy's (design D2 of the change reconnect-policy).
    #[test]
    fn google_cast_takes_other_reconnection_settings_from_the_next_delay() {
        let mut tv = Tv::new(with_cast());
        let (_, cast) = tv.connected_with_cast();
        tv.on(Event::CastEnded { generation: cast });
        assert_eq!(tv.cast_waits(), Some(ms(500)));
        let changed = Target {
            reconnect: other(),
            ..with_cast()
        };
        assert_eq!(tv.m.on_event(Event::Configured(changed), tv.now), []);
        assert_eq!(tv.cast_waits(), Some(ms(500)), "the wait keeps its end");
        let again = open_cast_of(&tv.next()).expect("the next Google Cast attempt");
        tv.on(Event::CastEnded { generation: again });
        assert_eq!(tv.cast_waits(), Some(ms(3000)));
    }

    /// "Attempt limited in time".
    #[test]
    fn a_google_cast_attempt_is_limited_in_time() {
        let mut tv = Tv::new(with_cast());
        let (_, cast) = tv.connected_with_cast();
        let effects = tv.next();
        assert_eq!(tv.at(), CAST_ATTEMPT_LIMIT);
        assert_eq!(effects, [Effect::Stop { generation: cast }]);
        assert!(tv.cast_waits().is_some());
        assert_eq!(tv.on(Event::CastConnected { generation: cast }), []);
    }

    /// "Google Cast while the remote connection is lost": closed with it, and opened again
    /// after the remote connection is up.
    #[test]
    fn google_cast_while_the_remote_connection_is_lost() {
        let mut tv = Tv::new(with_cast());
        let (generation, cast) = tv.connected_with_cast();
        tv.on(Event::CastConnected { generation: cast });
        tv.wait(secs(60));
        let effects = tv.end(generation, ErrorKind::Lost);
        assert_eq!(effects.first(), Some(&Effect::Stop { generation: cast }));
        let generation = connect_of(&tv.next()).expect("the immediate attempt");
        assert!(open_cast_of(&tv.fail(generation, ErrorKind::Unreachable)).is_none());
        let generation = connect_of(&tv.next()).expect("the next attempt");
        let again = open_cast_of(&tv.succeed(generation)).expect("Google Cast again");
        assert!(again > cast);
        // A late event of the old Google Cast connection changes nothing.
        assert_eq!(tv.on(Event::CastEnded { generation: cast }), []);
    }

    /// The option is followed while connected.
    #[test]
    fn the_option_opens_and_closes_google_cast() {
        let mut tv = Tv::new(target());
        tv.connected();
        let effects = tv.on(Event::Configured(with_cast()));
        let cast = open_cast_of(&effects).expect("Google Cast");
        assert_eq!(
            tv.on(Event::Configured(target())),
            [Effect::Stop { generation: cast }]
        );
        assert_eq!(tv.m.deadline(), None);
        // Not while the remote connection is down.
        let mut tv = Tv::new(target());
        tv.failing(1);
        assert!(open_cast_of(&tv.on(Event::Configured(with_cast()))).is_none());
    }

    /// Commands that need Google Cast, and generations kept apart.
    #[test]
    fn google_cast_commands_and_generations() {
        let mut tv = Tv::new(with_cast());
        let (generation, cast) = tv.connected_with_cast();
        let command = |id| Event::Command {
            id: CommandId(id),
            route: Route::Cast,
        };
        assert_eq!(
            tv.on(command(1)),
            [answer(1, Rejection::NotConnected)],
            "Google Cast is not up yet"
        );
        tv.on(Event::CastConnected { generation: cast });
        assert_eq!(
            tv.on(command(2)),
            [Effect::Execute {
                generation: cast,
                id: CommandId(2)
            }]
        );
        // A remote event with the Google Cast generation and the other way round.
        assert_eq!(tv.end(cast, ErrorKind::Lost), []);
        assert_eq!(tv.on(Event::CastEnded { generation }), []);
        assert_eq!(
            tv.command(3),
            [Effect::Execute {
                generation,
                id: CommandId(3)
            }]
        );
    }

    // --- cast-media-info 3.1: snapshots, routes, CastLost and notices --------------------------

    fn report_of(generation: Generation, volume: bool) -> Event {
        Event::CastReport { generation, volume }
    }

    fn cast_command(id: u64, route: Route) -> Event {
        Event::Command {
            id: CommandId(id),
            route,
        }
    }

    impl Tv {
        /// Connected with Google Cast connected; returns the generations of the session and of
        /// Google Cast.
        fn cast_up(&mut self) -> (Generation, Generation) {
            let (generation, cast) = self.connected_with_cast();
            self.on(Event::CastConnected { generation: cast });
            (generation, cast)
        }

        /// Connected with Google Cast connected and a snapshot shown.
        fn cast_shown(&mut self) -> (Generation, Generation) {
            let (generation, cast) = self.cast_up();
            self.on(report_of(cast, true));
            (generation, cast)
        }
    }

    #[test]
    fn a_snapshot_is_presented_and_one_of_another_generation_gives_nothing() {
        let mut tv = Tv::new(with_cast());
        let (generation, cast) = tv.connected_with_cast();
        assert_eq!(tv.on(report_of(cast, true)), [], "not connected yet");
        tv.on(Event::CastConnected { generation: cast });
        assert_eq!(
            tv.on(report_of(cast, false)),
            [Effect::Present(Present::Cast { generation: cast })]
        );
        assert_eq!(
            tv.on(report_of(generation, true)),
            [],
            "the remote generation"
        );
        tv.wait(secs(60));
        tv.on(Event::CastEnded { generation: cast });
        let again = open_cast_of(&tv.next()).expect("opened again");
        tv.on(Event::CastConnected { generation: again });
        assert_eq!(tv.on(report_of(cast, true)), [], "the old connection");
    }

    #[test]
    fn google_cast_lost_after_a_failed_attempt_and_an_unstable_end() {
        // An unstable end: cleared at once.
        let mut tv = Tv::new(with_cast());
        let (_, cast) = tv.cast_shown();
        tv.wait(secs(2));
        assert_eq!(
            tv.on(Event::CastEnded { generation: cast }),
            [Effect::Present(Present::CastLost)]
        );
        // The attempt after it fails: nothing more to clear.
        let again = open_cast_of(&tv.next()).expect("the next attempt");
        assert_eq!(tv.on(Event::CastEnded { generation: again }), []);

        // A stable end: kept through the immediate attempt, cleared when that fails.
        let mut tv = Tv::new(with_cast());
        let (_, cast) = tv.cast_shown();
        tv.wait(secs(300));
        assert_eq!(tv.on(Event::CastEnded { generation: cast }), []);
        let again = open_cast_of(&tv.next()).expect("the immediate attempt");
        assert_eq!(
            tv.on(Event::CastEnded { generation: again }),
            [Effect::Present(Present::CastLost)]
        );
        // Once only while the attempts keep failing.
        for _ in 0..4 {
            let next = open_cast_of(&tv.next()).expect("the next attempt");
            assert_eq!(tv.on(Event::CastEnded { generation: next }), []);
        }

        // A stable end whose immediate attempt succeeds: never cleared.
        let mut tv = Tv::new(with_cast());
        let (_, cast) = tv.cast_shown();
        tv.wait(secs(300));
        tv.on(Event::CastEnded { generation: cast });
        let again = open_cast_of(&tv.next()).expect("the immediate attempt");
        assert_eq!(tv.on(Event::CastConnected { generation: again }), []);
        assert_eq!(
            tv.on(report_of(again, true)),
            [Effect::Present(Present::Cast { generation: again })]
        );

        // An attempt that takes too long.
        let mut tv = Tv::new(with_cast());
        let (_, cast) = tv.cast_shown();
        tv.wait(secs(300));
        tv.on(Event::CastEnded { generation: cast });
        let again = open_cast_of(&tv.next()).expect("the immediate attempt");
        assert_eq!(
            tv.next(),
            [
                Effect::Stop { generation: again },
                Effect::Present(Present::CastLost)
            ]
        );
    }

    #[test]
    fn google_cast_lost_when_the_tv_is_off_or_the_option_is_turned_off() {
        // The TV off: its receiver closes, Google Cast sleeps.
        let mut tv = Tv::new(with_cast());
        let (generation, cast) = tv.cast_shown();
        tv.wait(secs(300));
        tv.on(power(generation, false));
        assert_eq!(
            tv.on(Event::CastEnded { generation: cast }),
            [Effect::Present(Present::CastLost)]
        );
        // The option turned off.
        let mut tv = Tv::new(with_cast());
        let (_, cast) = tv.cast_shown();
        assert_eq!(
            tv.on(Event::Configured(target())),
            [
                Effect::Stop { generation: cast },
                Effect::Present(Present::CastLost)
            ]
        );
        // The remote connection ends: the entity keeps what it shows (D-MP-5).
        let mut tv = Tv::new(with_cast());
        let (generation, cast) = tv.cast_shown();
        tv.wait(secs(60));
        let effects = tv.end(generation, ErrorKind::Lost);
        assert!(effects.contains(&Effect::Stop { generation: cast }));
        assert!(
            !effects.contains(&Effect::Present(Present::CastLost)),
            "{effects:?}"
        );
        // The next remote connection opens Google Cast; its failure decides.
        let generation = connect_of(&tv.next()).expect("the immediate attempt");
        let again = open_cast_of(&tv.succeed(generation)).expect("Google Cast again");
        assert_eq!(
            tv.on(Event::CastEnded { generation: again }),
            [Effect::Present(Present::CastLost)]
        );
    }

    #[test]
    fn a_volume_step_goes_where_the_volume_can_be_changed() {
        let mut tv = Tv::new(with_cast());
        // Neither connection: rejected.
        assert_eq!(
            tv.on(cast_command(1, Route::CastVolumeOrKey)),
            [answer(1, Rejection::NotConnected)]
        );
        let (generation, cast) = tv.cast_up();
        // Google Cast without a level or with `fixed`: the key.
        tv.on(report_of(cast, false));
        assert_eq!(
            tv.on(cast_command(2, Route::CastVolumeOrKey)),
            [Effect::Execute {
                generation,
                id: CommandId(2)
            }]
        );
        assert_eq!(
            tv.on(cast_command(3, Route::CastVolume)),
            [answer(3, Rejection::NotConnected)]
        );
        // Google Cast that can change it.
        tv.on(report_of(cast, true));
        for (id, route) in [(4, Route::CastVolumeOrKey), (5, Route::CastVolume)] {
            assert_eq!(
                tv.on(cast_command(id, route)),
                [Effect::Execute {
                    generation: cast,
                    id: CommandId(id)
                }]
            );
        }
        // Google Cast lost: the key again, and `volume` is rejected.
        tv.wait(secs(2));
        tv.on(Event::CastEnded { generation: cast });
        assert_eq!(
            tv.on(cast_command(6, Route::CastVolumeOrKey)),
            [Effect::Execute {
                generation,
                id: CommandId(6)
            }]
        );
        assert_eq!(
            tv.on(cast_command(7, Route::CastVolume)),
            [answer(7, Rejection::NotConnected)]
        );
        // A new connection starts without the volume until it reports.
        let again = open_cast_of(&tv.next()).expect("the next attempt");
        tv.on(Event::CastConnected { generation: again });
        assert_eq!(
            tv.on(cast_command(8, Route::CastVolume)),
            [answer(8, Rejection::NotConnected)]
        );
    }

    #[test]
    fn the_first_failed_google_cast_attempt_is_a_notice_and_the_next_ones_are_quiet() {
        let mut tv = Tv::new(with_cast());
        let (_, mut cast) = tv.connected_with_cast();
        let mut notices = Vec::new();
        for _ in 0..3 {
            let effects = tv.m.on_event(Event::CastEnded { generation: cast }, tv.now);
            notices.extend(effects.into_iter().filter_map(|effect| match effect {
                Effect::Notice(notice @ Notice::CastFailed { .. }) => Some(notice),
                _ => None,
            }));
            cast = open_cast_of(&tv.next()).expect("the next attempt");
        }
        let failed = |first| Notice::CastFailed {
            first,
            timed_out: false,
        };
        assert_eq!(notices, [failed(true), failed(false), failed(false)]);
        // Connected, then lost and failing: the first failure is a notice again.
        let effects =
            tv.m.on_event(Event::CastConnected { generation: cast }, tv.now);
        assert_eq!(effects, [Effect::Notice(Notice::CastConnected)]);
        tv.wait(secs(2));
        let effects = tv.m.on_event(Event::CastEnded { generation: cast }, tv.now);
        assert_eq!(
            effects,
            [Effect::Notice(Notice::CastLost { stable: false })]
        );
        let again = open_cast_of(&tv.next()).expect("the next attempt");
        let effects =
            tv.m.on_event(Event::CastEnded { generation: again }, tv.now);
        assert!(
            effects.contains(&Effect::Notice(failed(true))),
            "{effects:?}"
        );
        // An attempt that takes too long says so.
        let again = open_cast_of(&tv.next()).expect("the next attempt");
        tv.now += CAST_ATTEMPT_LIMIT;
        let effects = tv.m.on_event(Event::Tick, tv.now);
        assert!(
            effects.contains(&Effect::Notice(Notice::CastFailed {
                first: false,
                timed_out: true
            })),
            "{effects:?}"
        );
        assert!(effects.contains(&Effect::Stop { generation: again }));
    }

    // --- the SHIELD's app service (design D2, D5 of the change shield-apps) --------------------

    const SHIELD: Fingerprint = Fingerprint(70);

    fn with_shield() -> Target {
        Target {
            shield: Some(SHIELD),
            ..target()
        }
    }

    fn open_shield_of(effects: &[Effect]) -> Option<Generation> {
        effects.iter().find_map(|effect| match effect {
            Effect::OpenShield { generation, .. } => Some(*generation),
            _ => None,
        })
    }

    fn shield_ended(generation: Generation, kind: ShieldErrorKind) -> Event {
        Event::ShieldEnded { generation, kind }
    }

    fn launch(id: u64, fallback: bool) -> Event {
        Event::Command {
            id: CommandId(id),
            route: Route::ShieldOrLink { fallback },
        }
    }

    fn execute(id: u64, generation: Generation) -> Effect {
        Effect::Execute {
            generation,
            id: CommandId(id),
        }
    }

    impl Tv {
        /// Connected with the SHIELD's service opened; returns the generations of the session
        /// and of the SHIELD attempt.
        fn connected_with_shield(&mut self) -> (Generation, Generation) {
            let generation = connect_of(&self.wake()).expect("an attempt");
            let shield = open_shield_of(&self.succeed(generation)).expect("the SHIELD");
            (generation, shield)
        }

        fn shield_waits(&self) -> Option<Duration> {
            match self.m.shield.state {
                ShieldState::Waiting { until } => Some(until - self.now),
                _ => None,
            }
        }
    }

    /// "Wanted": the SHIELD's service opens with the remote connection, at its address, and
    /// only for a TV with a SHIELD identity.
    #[test]
    fn the_shield_opens_with_the_remote_connection_and_only_with_an_identity() {
        let mut tv = Tv::new(target());
        let generation = connect_of(&tv.wake()).expect("an attempt");
        assert!(open_shield_of(&tv.succeed(generation)).is_none());

        let mut tv = Tv::new(with_shield());
        let effects = tv.wake();
        assert!(
            open_shield_of(&effects).is_none(),
            "not before the remote connection"
        );
        let generation = connect_of(&effects).expect("an attempt");
        let effects = tv.succeed(generation);
        let shield = open_shield_of(&effects).expect("the SHIELD");
        assert_eq!(
            effects.last(),
            Some(&Effect::OpenShield {
                generation: shield,
                address: ADDRESS.to_owned()
            })
        );
        assert_eq!(tv.until_deadline(), Some(SHIELD_ATTEMPT_LIMIT));
        let effects =
            tv.m.on_event(Event::ShieldConnected { generation: shield }, tv.now);
        assert_eq!(effects, [Effect::Notice(Notice::ShieldConnected)]);
        assert_eq!(tv.m.deadline(), None);
    }

    /// Unlike Google Cast, the SHIELD's service stays while the TV reports that it is off.
    #[test]
    fn the_shield_does_not_sleep_while_the_tv_is_off() {
        let mut tv = Tv::new(with_shield());
        let (generation, shield) = tv.connected_with_shield();
        tv.on(Event::ShieldConnected { generation: shield });
        assert_eq!(tv.on(power(generation, false)).len(), 1, "only the report");
        tv.on(shield_ended(shield, ShieldErrorKind::ConnectionFailed));
        assert_eq!(tv.shield_waits(), Some(policy().initial()));
        assert!(
            open_shield_of(&tv.next()).is_some(),
            "also while the TV is off"
        );
    }

    /// "Never connected without the remote connection": closed with it, and opened again with
    /// the next one.
    #[test]
    fn the_shield_is_closed_with_the_remote_connection() {
        let mut tv = Tv::new(with_shield());
        let (generation, shield) = tv.connected_with_shield();
        tv.on(Event::ShieldConnected { generation: shield });
        let effects = tv.release();
        assert!(effects.contains(&Effect::Stop { generation: shield }));
        assert!(effects.contains(&Effect::Stop { generation }));
        assert_eq!(tv.on(shield_ended(shield, ShieldErrorKind::Lost)), []);
        assert_eq!(tv.m.deadline(), None);

        tv.wait(secs(1));
        let (generation, shield) = tv.connected_with_shield();
        tv.wait(secs(60));
        let effects = tv.end(generation, ErrorKind::Lost);
        assert!(effects.contains(&Effect::Stop { generation: shield }));
        assert!(open_shield_of(&effects).is_none());
        // While the remote connection waits, nothing of the SHIELD is timed.
        assert_eq!(tv.m.shield.state, ShieldState::Off);
        let again = tv.next_attempt();
        assert!(open_shield_of(&tv.succeed(again)).is_some());

        // Also at shutdown.
        let mut tv = Tv::new(with_shield());
        let (_, shield) = tv.connected_with_shield();
        assert!(
            tv.on(Event::Shutdown)
                .contains(&Effect::Stop { generation: shield })
        );
    }

    /// The SDK's retry policy: a failed attempt waits the delay from its start; a stable
    /// connection that was lost is opened again at once; an unstable one waits.
    #[test]
    fn a_failed_or_lost_shield_connection_is_opened_again_by_the_sdks_policy() {
        let mut tv = Tv::new(with_shield());
        let (_, shield) = tv.connected_with_shield();
        tv.wait(ms(200));
        tv.on(shield_ended(shield, ShieldErrorKind::ConnectionFailed));
        assert_eq!(tv.shield_waits(), Some(policy().initial() - ms(200)));
        let second = open_shield_of(&tv.next()).expect("the next attempt");
        tv.on(shield_ended(second, ShieldErrorKind::Protocol));
        assert_eq!(tv.shield_waits(), Some(policy().delay(2, 0.0)));
        let third = open_shield_of(&tv.next()).expect("the next attempt");
        tv.on(Event::ShieldConnected { generation: third });

        // Lost after a stable connection: at once, after the gap.
        tv.wait(secs(31));
        let effects = tv.on(shield_ended(third, ShieldErrorKind::Lost));
        assert!(open_shield_of(&effects).is_none());
        assert_eq!(tv.shield_waits(), Some(policy().min_gap()));
        let fourth = open_shield_of(&tv.next()).expect("at once");
        tv.on(Event::ShieldConnected { generation: fourth });

        // Lost soon after the connection: the delay.
        tv.wait(secs(1));
        tv.on(shield_ended(fourth, ShieldErrorKind::Lost));
        assert_eq!(tv.shield_waits(), Some(policy().initial()));
        // Another end of a stable connection: the delay too.
        let fifth = open_shield_of(&tv.next()).expect("the next attempt");
        tv.on(Event::ShieldConnected { generation: fifth });
        tv.wait(secs(40));
        tv.on(shield_ended(fifth, ShieldErrorKind::Protocol));
        assert_eq!(tv.shield_waits(), Some(policy().delay(2, 0.0)));
    }

    /// The SHIELD's app service with other reconnection settings: 2, 3, 4.5 and 6.75 s (design D1
    /// of the change reconnect-policy).
    #[test]
    fn the_shield_waits_the_delays_of_the_tvs_settings() {
        let mut tv = Tv::new(Target {
            reconnect: other(),
            ..with_shield()
        });
        let (_, mut shield) = tv.connected_with_shield();
        let mut waits = Vec::new();
        for _ in 0..4 {
            tv.on(shield_ended(shield, ShieldErrorKind::ConnectionFailed));
            waits.push(tv.shield_waits().expect("a delay").as_millis());
            shield = open_shield_of(&tv.next()).expect("the next attempt");
        }
        assert_eq!(waits, [2000, 3000, 4500, 6750]);
    }

    /// A change of the reconnection settings while the SHIELD's app service waits: the wait keeps
    /// its end, and the next delay is the new policy's (design D2 of the change reconnect-policy).
    #[test]
    fn the_shield_takes_other_reconnection_settings_from_the_next_delay() {
        let mut tv = Tv::new(with_shield());
        let (_, shield) = tv.connected_with_shield();
        tv.on(shield_ended(shield, ShieldErrorKind::ConnectionFailed));
        assert_eq!(tv.shield_waits(), Some(ms(500)));
        let changed = Target {
            reconnect: other(),
            ..with_shield()
        };
        assert_eq!(tv.m.on_event(Event::Configured(changed), tv.now), []);
        assert_eq!(tv.shield_waits(), Some(ms(500)), "the wait keeps its end");
        let again = open_shield_of(&tv.next()).expect("the next attempt");
        tv.on(shield_ended(again, ShieldErrorKind::ConnectionFailed));
        assert_eq!(tv.shield_waits(), Some(ms(3000)));
    }

    #[test]
    fn a_shield_attempt_is_limited_in_time() {
        let mut tv = Tv::new(with_shield());
        let (_, shield) = tv.connected_with_shield();
        tv.now += SHIELD_ATTEMPT_LIMIT;
        let effects = tv.m.on_event(Event::Tick, tv.now);
        assert!(effects.contains(&Effect::Stop { generation: shield }));
        assert!(effects.contains(&Effect::Notice(Notice::ShieldFailed {
            first: true,
            kind: None
        })));
        assert!(tv.shield_waits().is_some());
        // A late answer of the attempt changes nothing.
        assert_eq!(tv.on(Event::ShieldConnected { generation: shield }), []);
    }

    /// "Not paired": the mark is stored, and no attempt follows, also not with the next remote
    /// connection, until a new SHIELD identity.
    #[test]
    fn a_shield_that_forgot_the_pairing_stops_until_a_new_identity() {
        let mut tv = Tv::new(with_shield());
        let (generation, shield) = tv.connected_with_shield();
        let effects =
            tv.m.on_event(shield_ended(shield, ShieldErrorKind::NotPaired), tv.now);
        assert_eq!(
            effects,
            [
                Effect::Notice(Notice::ShieldNotPaired),
                Effect::Store(Store::ShieldNeedsPairing { identity: SHIELD }),
            ]
        );
        assert_eq!(tv.m.deadline(), None);
        // The stored mark comes back with the record: nothing more.
        assert_eq!(
            tv.on(Event::Configured(Target {
                shield_needs_pairing: true,
                ..with_shield()
            })),
            []
        );
        // The next remote connection opens no SHIELD.
        tv.wait(secs(60));
        tv.end(generation, ErrorKind::Lost);
        let again = tv.next_attempt();
        assert!(open_shield_of(&tv.succeed(again)).is_none());
        assert_eq!(tv.on(tv_wake_event()), []);
        // A new identity opens it at once.
        let effects = tv.on(Event::Configured(Target {
            shield: Some(Fingerprint(71)),
            ..with_shield()
        }));
        assert!(open_shield_of(&effects).is_some());
    }

    fn tv_wake_event() -> Event {
        Event::Use {
            wanted: true,
            woken: true,
        }
    }

    /// A record whose SHIELD pairing carries the mark opens nothing; a restored mark of the
    /// same pairing stops a running connection.
    #[test]
    fn a_marked_shield_pairing_is_not_connected() {
        let mut tv = Tv::new(Target {
            shield_needs_pairing: true,
            ..with_shield()
        });
        let generation = connect_of(&tv.wake()).expect("an attempt");
        assert!(open_shield_of(&tv.succeed(generation)).is_none());

        let mut tv = Tv::new(with_shield());
        let (_, shield) = tv.connected_with_shield();
        let effects = tv.on(Event::Configured(Target {
            shield_needs_pairing: true,
            ..with_shield()
        }));
        assert_eq!(effects, [Effect::Stop { generation: shield }]);
        assert_eq!(tv.m.shield.state, ShieldState::Stopped);
    }

    /// A new SHIELD identity replaces a running connection; no identity ends it.
    #[test]
    fn a_new_shield_identity_replaces_the_connection_and_none_ends_it() {
        let mut tv = Tv::new(with_shield());
        let (_, shield) = tv.connected_with_shield();
        tv.on(Event::ShieldConnected { generation: shield });
        tv.wait(secs(1));
        let effects = tv.on(Event::Configured(Target {
            shield: Some(Fingerprint(71)),
            ..with_shield()
        }));
        assert_eq!(effects.first(), Some(&Effect::Stop { generation: shield }));
        assert!(open_shield_of(&effects).is_none(), "after the gap");
        let replaced = open_shield_of(&tv.next()).expect("the new identity");
        assert!(replaced > shield);
        assert_eq!(
            tv.on(Event::Configured(target())),
            [Effect::Stop {
                generation: replaced
            }]
        );
        assert_eq!(tv.m.deadline(), None);
        // A new pairing while the remote connection is down opens nothing yet.
        let mut tv = Tv::new(target());
        tv.failing(1);
        assert!(open_shield_of(&tv.on(Event::Configured(with_shield()))).is_none());
    }

    /// "The SHIELD's service never makes entities unavailable": no SHIELD event links.
    #[test]
    fn shield_events_never_change_the_link() {
        let mut tv = Tv::new(with_shield());
        let (_, shield) = tv.connected_with_shield();
        let mut effects = tv.on(Event::ShieldConnected { generation: shield });
        tv.wait(secs(40));
        effects.extend(tv.on(shield_ended(shield, ShieldErrorKind::Lost)));
        let again = open_shield_of(&tv.next()).expect("at once");
        effects.extend(tv.on(shield_ended(again, ShieldErrorKind::NotPaired)));
        assert_eq!(links(&effects), []);
    }

    /// Design D5: where a launch goes in each state of the SHIELD and the remote connection.
    #[test]
    fn a_launch_goes_to_the_shield_else_to_its_fallback_else_is_answered() {
        // Remote up, SHIELD connecting.
        let mut tv = Tv::new(with_shield());
        let (generation, shield) = tv.connected_with_shield();
        assert_eq!(tv.on(launch(1, true)), [execute(1, generation)]);
        assert_eq!(
            tv.on(launch(2, false)),
            [answer(2, Rejection::ShieldNotConnected)]
        );
        // SHIELD connected: always the SHIELD.
        tv.on(Event::ShieldConnected { generation: shield });
        assert_eq!(tv.on(launch(3, true)), [execute(3, shield)]);
        assert_eq!(tv.on(launch(4, false)), [execute(4, shield)]);
        // SHIELD waiting.
        tv.on(shield_ended(shield, ShieldErrorKind::Lost));
        assert_eq!(tv.on(launch(5, true)), [execute(5, generation)]);
        assert_eq!(
            tv.on(launch(6, false)),
            [answer(6, Rejection::ShieldNotConnected)]
        );
        // Stopped: as when it is down.
        let again = open_shield_of(&tv.next()).expect("the next attempt");
        tv.on(shield_ended(again, ShieldErrorKind::NotPaired));
        assert_eq!(tv.on(launch(7, true)), [execute(7, generation)]);
        assert_eq!(
            tv.on(launch(8, false)),
            [answer(8, Rejection::ShieldNotConnected)]
        );
        // Remote down: as any command.
        tv.wait(secs(60));
        tv.end(generation, ErrorKind::Lost);
        assert_eq!(tv.on(launch(9, true)), [answer(9, Rejection::NotConnected)]);
        assert_eq!(
            tv.on(launch(10, false)),
            [answer(10, Rejection::NotConnected)]
        );
        // Without a SHIELD identity and with a remote connection: the fallback, else "not
        // connected" of the SHIELD.
        let mut tv = Tv::new(target());
        let generation = tv.connected();
        assert_eq!(tv.on(launch(11, true)), [execute(11, generation)]);
        assert_eq!(
            tv.on(launch(12, false)),
            [answer(12, Rejection::ShieldNotConnected)]
        );
        // A TV that needs pairing.
        let mut tv = Tv::new(Target {
            identity: None,
            ..with_shield()
        });
        tv.wake();
        assert_eq!(
            tv.on(launch(13, true)),
            [answer(13, Rejection::NeedsPairing)]
        );
        // Other routes are answered as before while the remote connection is up.
        let mut tv = Tv::new(with_cast());
        tv.connected();
        assert_eq!(
            tv.on(Event::Command {
                id: CommandId(14),
                route: Route::Cast
            }),
            [answer(14, Rejection::NotConnected)]
        );
    }

    /// Late events of another generation give no effect.
    #[test]
    fn an_event_of_an_old_shield_generation_changes_nothing() {
        let mut tv = Tv::new(with_shield());
        let (generation, shield) = tv.connected_with_shield();
        tv.on(shield_ended(shield, ShieldErrorKind::ConnectionFailed));
        let again = open_shield_of(&tv.next()).expect("the next attempt");
        assert_eq!(tv.on(Event::ShieldConnected { generation: shield }), []);
        assert_eq!(tv.on(shield_ended(shield, ShieldErrorKind::NotPaired)), []);
        // The remote generation is no SHIELD generation, and the other way round.
        assert_eq!(tv.on(Event::ShieldConnected { generation }), []);
        assert_eq!(
            tv.on(Event::ConnectionEnded {
                generation: again,
                kind: ErrorKind::Lost
            }),
            []
        );
        assert!(matches!(tv.m.shield.state, ShieldState::Connecting { .. }));
    }

    #[test]
    fn the_first_failed_shield_attempt_is_a_notice_and_the_next_ones_are_quiet() {
        let mut tv = Tv::new(with_shield());
        let (_, shield) = tv.connected_with_shield();
        let failed = |first| {
            Effect::Notice(Notice::ShieldFailed {
                first,
                kind: Some(ShieldErrorKind::ConnectionFailed),
            })
        };
        let effects = tv.m.on_event(
            shield_ended(shield, ShieldErrorKind::ConnectionFailed),
            tv.now,
        );
        assert!(effects.contains(&failed(true)), "{effects:?}");
        let again = open_shield_of(&tv.next()).expect("the next attempt");
        let effects = tv.m.on_event(
            shield_ended(again, ShieldErrorKind::ConnectionFailed),
            tv.now,
        );
        assert!(effects.contains(&failed(false)), "{effects:?}");
        let third = open_shield_of(&tv.next()).expect("the next attempt");
        tv.on(Event::ShieldConnected { generation: third });
        tv.wait(secs(40));
        let effects =
            tv.m.on_event(shield_ended(third, ShieldErrorKind::Lost), tv.now);
        assert!(effects.contains(&Effect::Notice(Notice::ShieldLost {
            kind: ShieldErrorKind::Lost,
            stable: true
        })));
        let fourth = open_shield_of(&tv.next()).expect("at once");
        let effects = tv.m.on_event(
            shield_ended(fourth, ShieldErrorKind::ConnectionFailed),
            tv.now,
        );
        assert!(effects.contains(&failed(true)), "{effects:?}");
    }

    // --- ADB (design D2, D6 of the change adb-features) ----------------------------------------

    const ADB_KEY: Fingerprint = Fingerprint(90);
    const ADB_PORT: u16 = 5555;

    /// The kinds after which ADB is tried again: every one but "not authorised" and "TLS
    /// required", also those no attempt ends with today.
    const ADB_RETRIED: [AdbErrorKind; 8] = [
        AdbErrorKind::ConnectionFailed,
        AdbErrorKind::Lost,
        AdbErrorKind::Protocol,
        AdbErrorKind::NotConfirmed,
        AdbErrorKind::Closed,
        AdbErrorKind::RefusedLocally,
        AdbErrorKind::Refused,
        AdbErrorKind::NoAnswer,
    ];

    fn member() -> AdbTarget {
        AdbTarget {
            key: ADB_KEY,
            port: ADB_PORT,
            needs_authorisation: false,
            set_ups: 0,
        }
    }

    fn with_member(adb: AdbTarget) -> Target {
        Target {
            adb: Some(adb),
            ..target()
        }
    }

    fn with_adb() -> Target {
        with_member(member())
    }

    /// The record as it comes back after the mark was stored.
    fn with_marked_adb() -> Target {
        with_member(AdbTarget {
            needs_authorisation: true,
            ..member()
        })
    }

    fn open_adb_of(effects: &[Effect]) -> Option<Generation> {
        effects.iter().find_map(|effect| match effect {
            Effect::OpenAdb { generation, .. } => Some(*generation),
            _ => None,
        })
    }

    fn adb_ended(generation: Generation, kind: AdbErrorKind) -> Event {
        Event::AdbEnded { generation, kind }
    }

    impl Tv {
        /// Connected with the ADB attempt started; returns the generations of the session and of
        /// the attempt.
        fn connected_with_adb(&mut self) -> (Generation, Generation) {
            let generation = connect_of(&self.wake()).expect("an attempt");
            let adb = open_adb_of(&self.succeed(generation)).expect("ADB");
            (generation, adb)
        }

        /// As [`connected_with_adb`](Self::connected_with_adb), with ADB connected.
        fn with_adb_ready(target: Target) -> (Self, Generation, Generation) {
            let mut tv = Tv::new(target);
            let (generation, adb) = tv.connected_with_adb();
            tv.on(Event::AdbConnected { generation: adb });
            (tv, generation, adb)
        }

        fn adb_waits(&self) -> Option<Duration> {
            match self.m.adb.state {
                AdbState::Waiting { until } => Some(until - self.now),
                _ => None,
            }
        }

        /// Every effect of an event, with the notices.
        fn all(&mut self, event: Event) -> Vec<Effect> {
            self.m.on_event(event, self.now)
        }
    }

    /// Row "Off": ADB opens with the remote connection, at its address and the port of the
    /// member, and only for a TV with a member. Row "Connecting": limited to 10 s. Row
    /// "Connected": nothing is timed.
    #[test]
    fn adb_opens_with_the_remote_connection_and_only_with_a_member() {
        let mut tv = Tv::new(target());
        let generation = connect_of(&tv.wake()).expect("an attempt");
        assert!(open_adb_of(&tv.succeed(generation)).is_none());
        assert_eq!(tv.m.adb.state, AdbState::Off);

        let mut tv = Tv::new(with_adb());
        let effects = tv.wake();
        assert!(
            open_adb_of(&effects).is_none(),
            "not before the remote connection"
        );
        let generation = connect_of(&effects).expect("an attempt");
        let effects = tv.succeed(generation);
        let adb = open_adb_of(&effects).expect("ADB");
        assert_eq!(
            effects.last(),
            Some(&Effect::OpenAdb {
                generation: adb,
                address: ADDRESS.to_owned(),
                port: ADB_PORT,
            })
        );
        assert_eq!(tv.until_deadline(), Some(ADB_ATTEMPT_LIMIT));
        let effects = tv.all(Event::AdbConnected { generation: adb });
        assert_eq!(
            effects,
            [Effect::Notice(Notice::AdbConnected { quiet: false })]
        );
        assert_eq!(tv.m.deadline(), None);
    }

    /// Spec "Remote in standby": closed with the remote connection, whatever ended it, and opened
    /// again with the next one.
    #[test]
    fn adb_is_closed_with_the_remote_connection() {
        let (mut tv, generation, adb) = Tv::with_adb_ready(with_adb());
        let effects = tv.release();
        assert!(effects.contains(&Effect::Stop { generation: adb }));
        assert!(effects.contains(&Effect::Stop { generation }));
        assert_eq!(tv.on(adb_ended(adb, AdbErrorKind::Lost)), []);
        assert_eq!(tv.m.deadline(), None);

        tv.wait(secs(1));
        let (generation, adb) = tv.connected_with_adb();
        tv.wait(secs(60));
        let effects = tv.end(generation, ErrorKind::Lost);
        assert!(effects.contains(&Effect::Stop { generation: adb }));
        assert!(open_adb_of(&effects).is_none());
        assert_eq!(tv.m.adb.state, AdbState::Off);
        let again = tv.next_attempt();
        assert!(open_adb_of(&tv.succeed(again)).is_some());

        // A wait for the next attempt ends with it, too.
        let mut tv = Tv::new(with_adb());
        let (_, adb) = tv.connected_with_adb();
        tv.on(adb_ended(adb, AdbErrorKind::ConnectionFailed));
        tv.release();
        assert_eq!(tv.m.adb.state, AdbState::Off);
        assert_eq!(tv.m.deadline(), None);

        // The remote connection is replaced: another identity, other voice support.
        for changed in [
            Target {
                identity: Some(Fingerprint(8)),
                ..with_adb()
            },
            Target {
                voice: true,
                ..with_adb()
            },
        ] {
            let (mut tv, _, adb) = Tv::with_adb_ready(with_adb());
            let effects = tv.on(Event::Configured(changed));
            assert!(effects.contains(&Effect::Stop { generation: adb }));
            assert!(open_adb_of(&effects).is_none());
            assert_eq!(tv.m.adb.state, AdbState::Off);
        }

        // Shutdown.
        let (mut tv, _, adb) = Tv::with_adb_ready(with_adb());
        assert!(
            tv.on(Event::Shutdown)
                .contains(&Effect::Stop { generation: adb })
        );
    }

    /// Row "Waiting", for each kind of error that does not stop: the delay from the start of the
    /// attempt, no mark, and a further attempt.
    #[test]
    fn a_failed_adb_attempt_waits_the_delay_whatever_its_error() {
        for kind in ADB_RETRIED {
            let mut tv = Tv::new(with_adb());
            let (_, adb) = tv.connected_with_adb();
            tv.wait(ms(200));
            let effects = tv.all(adb_ended(adb, kind));
            assert_eq!(
                effects,
                [Effect::Notice(Notice::AdbFailed {
                    first: true,
                    kind: Some(kind)
                })],
                "{kind:?}"
            );
            assert_eq!(tv.adb_waits(), Some(ms(300)), "{kind:?}");
            assert!(open_adb_of(&tv.next()).is_some(), "{kind:?}");
        }
    }

    /// Spec "A TV that starts ADB late": the delays of the TV's reconnection settings, 0.5 s
    /// doubling to 5 s by default, without an end; six minutes later the next attempt is still one
    /// delay away, and nothing was marked.
    #[test]
    fn adb_is_tried_without_an_end_by_the_tvs_reconnection_settings() {
        let mut tv = Tv::new(with_adb());
        let (_, mut adb) = tv.connected_with_adb();
        let start = tv.now;
        let mut waits = Vec::new();
        while tv.now < start + secs(6 * 60) {
            let effects = tv.on(adb_ended(adb, AdbErrorKind::ConnectionFailed));
            assert_eq!(effects, [], "no mark, no link");
            waits.push(tv.adb_waits().expect("a delay").as_millis());
            adb = open_adb_of(&tv.next()).expect("the next attempt");
        }
        assert_eq!(waits[..5], [500, 1000, 2000, 4000, 5000]);
        assert!(waits[5..].iter().all(|wait| *wait == 5000), "{waits:?}");
        assert!(waits.len() > 60, "{}", waits.len());
        tv.on(Event::AdbConnected { generation: adb });
        assert!(matches!(tv.m.adb.state, AdbState::Connected { .. }));

        // Other settings, also from the next delay after they changed.
        let mut tv = Tv::new(with_adb());
        let (_, mut adb) = tv.connected_with_adb();
        tv.on(adb_ended(adb, AdbErrorKind::ConnectionFailed));
        let changed = Target {
            reconnect: other(),
            ..with_adb()
        };
        assert_eq!(tv.all(Event::Configured(changed)), []);
        let mut waits = Vec::new();
        for _ in 0..4 {
            waits.push(tv.adb_waits().expect("a delay").as_millis());
            adb = open_adb_of(&tv.next()).expect("the next attempt");
            tv.on(adb_ended(adb, AdbErrorKind::ConnectionFailed));
        }
        assert_eq!(waits, [500, 3000, 4500, 6750]);
    }

    /// Row "Connected": a connection that is lost while the TV is on waits the delay as well; one
    /// that was up for long starts the delays over, one that ends soon does not.
    #[test]
    fn a_lost_adb_connection_waits_the_delay() {
        for kind in ADB_RETRIED {
            let (mut tv, _, adb) = Tv::with_adb_ready(with_adb());
            tv.wait(secs(31));
            let effects = tv.all(adb_ended(adb, kind));
            let lost = Notice::AdbLost { kind, short: 0 };
            assert_eq!(effects, [Effect::Notice(lost)], "{kind:?}");
            assert_eq!(tv.adb_waits(), Some(ms(500)), "{kind:?}");
        }
        // A connection that is not told by its end that the key is unknown: tried again, and the
        // next attempt tells.
        let (mut tv, _, adb) = Tv::with_adb_ready(with_adb());
        assert_eq!(tv.on(adb_ended(adb, AdbErrorKind::NotAuthorised)), []);
        assert!(tv.adb_waits().is_some());

        let (mut tv, _, mut adb) = Tv::with_adb_ready(with_adb());
        let mut waits = Vec::new();
        for _ in 0..3 {
            tv.wait(secs(1));
            tv.on(adb_ended(adb, AdbErrorKind::Lost));
            waits.push(tv.adb_waits().expect("a delay").as_millis());
            adb = open_adb_of(&tv.next()).expect("the next attempt");
            tv.on(Event::AdbConnected { generation: adb });
        }
        assert_eq!(waits, [500, 1000, 2000]);
        tv.wait(secs(31));
        tv.on(adb_ended(adb, AdbErrorKind::Lost));
        assert_eq!(tv.adb_waits(), Some(ms(500)), "the delays start over");
    }

    /// A TV that takes the connection and ends it soon, again and again: three are told at info,
    /// the rest is quiet, until one stays or the remote connection is opened again.
    #[test]
    fn adb_connections_that_end_soon_again_and_again_become_quiet() {
        let (mut tv, _, mut adb) = Tv::with_adb_ready(with_adb());
        // Connects again after a loss; returns the count of the loss and whether it is quiet.
        let mut lose = |tv: &mut Tv| {
            tv.wait(secs(1));
            let kind = AdbErrorKind::Lost;
            let [Effect::Notice(Notice::AdbLost { short, .. })] = tv.all(adb_ended(adb, kind))[..]
            else {
                panic!("a loss");
            };
            adb = open_adb_of(&tv.next()).expect("the next attempt");
            // A failure in between is not told as the first one then.
            let [Effect::Notice(Notice::AdbFailed { first, .. })] =
                tv.all(adb_ended(adb, kind))[..]
            else {
                panic!("a failure");
            };
            adb = open_adb_of(&tv.next()).expect("the next attempt");
            let connected = tv.all(Event::AdbConnected { generation: adb });
            let [Effect::Notice(Notice::AdbConnected { quiet })] = connected[..] else {
                panic!("connected");
            };
            assert_eq!(first, !quiet);
            (short, quiet)
        };
        let told: Vec<_> = (0..5).map(|_| lose(&mut tv)).collect();
        assert_eq!(
            told,
            [(1, false), (2, false), (3, true), (4, true), (5, true)]
        );
        // One that stays starts over.
        tv.wait(secs(31));
        assert_eq!(lose(&mut tv), (0, false));
        assert_eq!(lose(&mut tv), (1, false));
    }

    #[test]
    fn an_adb_attempt_is_limited_in_time() {
        let mut tv = Tv::new(with_adb());
        let (_, adb) = tv.connected_with_adb();
        tv.now += ADB_ATTEMPT_LIMIT;
        let effects = tv.all(Event::Tick);
        assert_eq!(
            effects,
            [
                Effect::Stop { generation: adb },
                Effect::Notice(Notice::AdbFailed {
                    first: true,
                    kind: None
                })
            ]
        );
        assert_eq!(tv.adb_waits(), Some(policy().min_gap()));
        // A late answer of the attempt changes nothing, also not "not authorised".
        assert_eq!(tv.on(Event::AdbConnected { generation: adb }), []);
        assert_eq!(tv.on(adb_ended(adb, AdbErrorKind::NotAuthorised)), []);
        assert!(tv.adb_waits().is_some());
    }

    /// Row "Stopped", spec "Key removed on the TV": the mark is stored for the key of the attempt,
    /// the remote connection stays, and nothing but a changed member leads out.
    #[test]
    fn a_tv_that_does_not_know_the_adb_key_stops_until_a_changed_member() {
        let stopped = || {
            let mut tv = Tv::new(with_adb());
            let (generation, adb) = tv.connected_with_adb();
            let effects = tv.all(adb_ended(adb, AdbErrorKind::NotAuthorised));
            assert_eq!(
                effects,
                [
                    Effect::Notice(Notice::AdbNotAuthorised),
                    Effect::Store(Store::AdbNeedsAuthorisation { key: ADB_KEY }),
                ]
            );
            assert_eq!(tv.m.deadline(), None);
            assert!(tv.m.is_connected());
            (tv, generation)
        };

        let (mut tv, generation) = stopped();
        // A record from before the mark was stored, changed by something else: still stopped.
        let stale = Target {
            push_to_talk: true,
            reconnect: other(),
            ..with_adb()
        };
        assert_eq!(tv.all(Event::Configured(stale)), []);
        // The mark comes back with the record; so does another option later.
        assert_eq!(tv.all(Event::Configured(with_marked_adb())), []);
        let other_option = Target {
            reconnect: other(),
            ..with_marked_adb()
        };
        assert_eq!(tv.all(Event::Configured(other_option)), []);
        // The TV goes off and on.
        for on in [false, true] {
            assert!(open_adb_of(&tv.on(power(generation, on))).is_none());
        }
        assert_eq!(tv.m.deadline(), None);
        // A wake of a Remote, and the next remote connection.
        assert_eq!(tv.on(tv_wake_event()), []);
        tv.wait(secs(60));
        tv.end(generation, ErrorKind::Lost);
        let again = tv.next_attempt();
        assert!(open_adb_of(&tv.succeed(again)).is_none());
        assert_eq!(tv.m.adb.state, AdbState::Stopped(AdbStop::NotAuthorised));
        // ADB set up again with the same key: the mark is gone.
        let effects = tv.on(Event::Configured(with_adb()));
        assert!(open_adb_of(&effects).is_some());

        // Another key, another port, or a setup that kept both, also before the mark came back with
        // the record: the mark may not have been stored at all.
        for changed in [
            AdbTarget {
                set_ups: 1,
                ..member()
            },
            AdbTarget {
                key: Fingerprint(91),
                ..member()
            },
            AdbTarget {
                port: 5556,
                ..member()
            },
        ] {
            let (mut tv, _) = stopped();
            let effects = tv.on(Event::Configured(with_member(changed)));
            assert!(open_adb_of(&effects).is_none(), "after the gap");
            assert!(open_adb_of(&tv.next()).is_some(), "{changed:?}");
        }
        // Another port with the mark: the TV still does not know the key.
        let (mut tv, _) = stopped();
        let moved = AdbTarget {
            port: 5556,
            needs_authorisation: true,
            ..member()
        };
        assert_eq!(tv.all(Event::Configured(with_member(moved))), []);
        assert_eq!(tv.m.adb.state, AdbState::Stopped(AdbStop::NotAuthorised));
    }

    /// "So that a key stored meanwhile is never marked": the end of the attempt with the old key
    /// comes after the new member.
    #[test]
    fn a_key_stored_while_an_attempt_runs_is_not_marked() {
        let mut tv = Tv::new(with_adb());
        let (_, old) = tv.connected_with_adb();
        let new_key = AdbTarget {
            key: Fingerprint(91),
            ..member()
        };
        let effects = tv.on(Event::Configured(with_member(new_key)));
        assert_eq!(effects, [Effect::Stop { generation: old }]);
        assert_eq!(tv.on(adb_ended(old, AdbErrorKind::NotAuthorised)), []);
        let new = open_adb_of(&tv.next()).expect("the new key");
        assert_eq!(tv.on(adb_ended(old, AdbErrorKind::NotAuthorised)), []);
        // The new key is marked by its own attempt only.
        assert_eq!(
            tv.on(adb_ended(new, AdbErrorKind::NotAuthorised)),
            [Effect::Store(Store::AdbNeedsAuthorisation {
                key: Fingerprint(91)
            })]
        );
    }

    /// A member with the mark opens nothing; a mark that comes with the record of the same key
    /// ends a running connection.
    #[test]
    fn a_marked_adb_member_is_not_connected() {
        let mut tv = Tv::new(with_marked_adb());
        let generation = connect_of(&tv.wake()).expect("an attempt");
        assert!(open_adb_of(&tv.succeed(generation)).is_none());
        assert_eq!(tv.m.adb.state, AdbState::Stopped(AdbStop::NotAuthorised));

        let (mut tv, _, adb) = Tv::with_adb_ready(with_adb());
        let effects = tv.on(Event::Configured(with_marked_adb()));
        assert_eq!(effects, [Effect::Stop { generation: adb }]);
        assert_eq!(tv.m.adb.state, AdbState::Stopped(AdbStop::NotAuthorised));
    }

    /// Spec "Wireless debugging only": no further attempt while the remote connection stays up,
    /// also not when the TV goes off and on; no mark; tried again with the next remote connection,
    /// or with a changed member.
    #[test]
    fn a_tv_that_asks_for_tls_is_tried_again_with_the_next_remote_connection() {
        let stopped = || {
            let mut tv = Tv::new(with_adb());
            let (generation, adb) = tv.connected_with_adb();
            let effects = tv.all(adb_ended(adb, AdbErrorKind::TlsRequired));
            assert_eq!(effects, [Effect::Notice(Notice::AdbTlsRequired)]);
            assert_eq!(tv.m.deadline(), None);
            (tv, generation)
        };
        let (mut tv, generation) = stopped();
        for on in [false, true] {
            assert!(open_adb_of(&tv.on(power(generation, on))).is_none());
        }
        let other_option = Target {
            reconnect: other(),
            ..with_adb()
        };
        assert_eq!(tv.all(Event::Configured(other_option)), []);
        tv.wait(secs(3600));
        assert_eq!(tv.m.adb.state, AdbState::Stopped(AdbStop::TlsRequired));
        tv.end(generation, ErrorKind::Lost);
        let again = tv.next_attempt();
        assert!(open_adb_of(&tv.succeed(again)).is_some());

        // The Remote's standby is the same.
        let (mut tv, _) = stopped();
        tv.release();
        tv.wait(secs(1));
        tv.connected_with_adb();

        let (mut tv, _) = stopped();
        let moved = AdbTarget {
            port: 5556,
            ..member()
        };
        tv.on(Event::Configured(with_member(moved)));
        assert!(open_adb_of(&tv.next()).is_some());
    }

    /// Row "Asleep", spec "The TV ends the connection": the connection is kept when the TV goes
    /// off; its end then is no failure, nothing is tried, and the TV that comes on is connected at
    /// once.
    #[test]
    fn a_connection_the_tv_ends_in_standby_is_opened_when_the_tv_is_on() {
        for kind in ADB_RETRIED {
            let (mut tv, generation, adb) = Tv::with_adb_ready(with_adb());
            tv.wait(secs(60));
            assert_eq!(tv.on(power(generation, false)).len(), 1, "only the report");
            assert!(matches!(tv.m.adb.state, AdbState::Connected { .. }));
            tv.wait(secs(11 * 60));
            let effects = tv.all(adb_ended(adb, kind));
            let asleep = Notice::AdbAsleep { kind: Some(kind) };
            assert_eq!(effects, [Effect::Notice(asleep)], "{kind:?}");
            assert_eq!(tv.m.adb.state, AdbState::Asleep);
            assert_eq!(tv.m.deadline(), None, "nothing is tried");
            tv.wait(secs(8 * 3600));
            let effects = tv.on(power(generation, true));
            assert!(open_adb_of(&effects).is_some(), "at once: {kind:?}");
        }
    }

    /// Spec "The TV keeps the connection": the same connection is used when the TV is on again.
    #[test]
    fn a_connection_the_tv_keeps_in_standby_is_used_further() {
        let (mut tv, generation, adb) = Tv::with_adb_ready(with_adb());
        for on in [false, true, false, true] {
            tv.wait(secs(3600));
            assert_eq!(tv.on(power(generation, on)).len(), 1, "only the report");
        }
        assert_eq!(
            tv.on(adb_command(1, Route::Adb)),
            [execute(1, adb)],
            "the same connection"
        );
    }

    /// Nothing is opened while the TV is off: an attempt that fails or takes too long then is no
    /// failure, a wait ends, and a member stored then waits for the TV.
    #[test]
    fn nothing_of_adb_is_opened_while_the_tv_is_off() {
        // An attempt that runs goes on.
        let mut tv = Tv::new(with_adb());
        let (generation, adb) = tv.connected_with_adb();
        tv.on(power(generation, false));
        assert!(matches!(tv.m.adb.state, AdbState::Connecting { .. }));
        let effects = tv.all(adb_ended(adb, AdbErrorKind::ConnectionFailed));
        assert_eq!(
            effects,
            [Effect::Notice(Notice::AdbAsleep {
                kind: Some(AdbErrorKind::ConnectionFailed)
            })]
        );
        assert_eq!(tv.m.deadline(), None);
        // The TV is on: at once, and the delays start over.
        let adb = open_adb_of(&tv.next_power(generation, true)).expect("at once");
        tv.on(adb_ended(adb, AdbErrorKind::ConnectionFailed));
        assert_eq!(tv.adb_waits(), Some(ms(500)));
        // A wait ends when the TV goes off.
        tv.on(power(generation, false));
        assert_eq!(tv.m.adb.state, AdbState::Asleep);
        assert_eq!(tv.m.deadline(), None);
        // An attempt that takes too long.
        open_adb_of(&tv.next_power(generation, true)).expect("at once");
        tv.on(power(generation, false));
        tv.now += ADB_ATTEMPT_LIMIT;
        let effects = tv.all(Event::Tick);
        assert_eq!(
            effects.last(),
            Some(&Effect::Notice(Notice::AdbAsleep { kind: None }))
        );
        assert_eq!(tv.m.deadline(), None);
        // A TV that does not know the key answers so in standby, too.
        let adb = open_adb_of(&tv.next_power(generation, true)).expect("at once");
        tv.on(power(generation, false));
        let effects = tv.on(adb_ended(adb, AdbErrorKind::NotAuthorised));
        assert_eq!(
            effects,
            [Effect::Store(Store::AdbNeedsAuthorisation { key: ADB_KEY })]
        );

        // A member stored while the TV is off.
        let mut tv = Tv::new(target());
        let generation = tv.connected();
        tv.on(power(generation, false));
        assert_eq!(tv.on(Event::Configured(with_adb())), []);
        assert_eq!(tv.m.adb.state, AdbState::Asleep);
        assert!(open_adb_of(&tv.on(power(generation, true))).is_some());
        // A new remote connection knows nothing of the TV's standby yet: ADB opens with it.
        tv.wait(secs(60));
        tv.on(power(generation, false));
        tv.end(generation, ErrorKind::Lost);
        let again = tv.next_attempt();
        assert!(open_adb_of(&tv.succeed(again)).is_some());
    }

    /// A report "on" of a TV that was not off does not cut a delay short.
    #[test]
    fn a_report_of_a_tv_that_was_on_changes_nothing_of_adb() {
        let mut tv = Tv::new(with_adb());
        let (generation, adb) = tv.connected_with_adb();
        tv.on(adb_ended(adb, AdbErrorKind::ConnectionFailed));
        assert_eq!(tv.on(power(generation, true)).len(), 1, "only the report");
        assert_eq!(tv.adb_waits(), Some(ms(500)));
    }

    /// Another key replaces a running connection, no member ends it, and a member that comes while
    /// the remote connection is down opens nothing yet.
    #[test]
    fn a_changed_adb_member_replaces_the_connection_and_none_ends_it() {
        let (mut tv, _, adb) = Tv::with_adb_ready(with_adb());
        tv.wait(secs(1));
        let new_key = AdbTarget {
            key: Fingerprint(91),
            ..member()
        };
        let effects = tv.on(Event::Configured(with_member(new_key)));
        assert_eq!(effects, [Effect::Stop { generation: adb }], "then the gap");
        let replaced = open_adb_of(&tv.next()).expect("the new key");
        assert!(replaced > adb);
        assert_eq!(
            tv.on(Event::Configured(target())),
            [Effect::Stop {
                generation: replaced
            }]
        );
        assert_eq!(tv.m.adb.state, AdbState::Off);
        assert_eq!(tv.m.deadline(), None);

        let mut tv = Tv::new(target());
        tv.failing(1);
        assert!(open_adb_of(&tv.on(Event::Configured(with_adb()))).is_none());
        assert_eq!(tv.m.adb.state, AdbState::Off);
    }

    /// Spec "ADB never makes entities unavailable": no ADB event tells the SDK or the view
    /// anything.
    #[test]
    fn adb_events_never_change_the_link() {
        let mut tv = Tv::new(with_adb());
        let (generation, adb) = tv.connected_with_adb();
        let mut effects = tv.on(adb_ended(adb, AdbErrorKind::ConnectionFailed));
        let adb = open_adb_of(&tv.next()).expect("the next attempt");
        effects.extend(tv.on(Event::AdbConnected { generation: adb }));
        tv.wait(secs(40));
        effects.extend(tv.on(adb_ended(adb, AdbErrorKind::Lost)));
        tv.on(power(generation, false));
        let adb = open_adb_of(&tv.on(power(generation, true)));
        let adb = adb.or_else(|| open_adb_of(&tv.next())).expect("an attempt");
        effects.extend(tv.on(adb_ended(adb, AdbErrorKind::NotAuthorised)));
        assert_eq!(
            effects,
            [Effect::Store(Store::AdbNeedsAuthorisation { key: ADB_KEY })]
        );
    }

    fn adb_command(id: u64, route: Route) -> Event {
        Event::Command {
            id: CommandId(id),
            route,
        }
    }

    /// Design D6: where an ADB command goes in each state of ADB and of the remote connection:
    /// with a fallback, and without one.
    #[test]
    fn an_adb_command_goes_to_adb_else_to_its_fallback_else_is_answered() {
        /// Both routes: the generation each is executed on, or its answer.
        #[track_caller]
        fn check(
            tv: &mut Tv,
            with: Result<Generation, Rejection>,
            without: Result<Generation, Rejection>,
        ) {
            for (route, expected) in [(Route::AdbOrRemote, with), (Route::Adb, without)] {
                let expected = match expected {
                    Ok(generation) => execute(1, generation),
                    Err(rejection) => answer(1, rejection),
                };
                assert_eq!(tv.on(adb_command(1, route)), [expected], "{route:?}");
            }
        }
        let no_adb = Err(Rejection::AdbNotConnected);

        // Remote up, each state of ADB: connecting, waiting, connected, asleep.
        let mut tv = Tv::new(with_adb());
        let (generation, adb) = tv.connected_with_adb();
        check(&mut tv, Ok(generation), no_adb);
        tv.on(adb_ended(adb, AdbErrorKind::ConnectionFailed));
        check(&mut tv, Ok(generation), no_adb);
        let adb = open_adb_of(&tv.next()).expect("the next attempt");
        tv.on(Event::AdbConnected { generation: adb });
        check(&mut tv, Ok(adb), Ok(adb));
        // Also in the TV's standby.
        tv.on(power(generation, false));
        check(&mut tv, Ok(adb), Ok(adb));
        tv.on(adb_ended(adb, AdbErrorKind::Lost));
        check(&mut tv, Ok(generation), no_adb);
        // Stopped, for both reasons.
        let adb = open_adb_of(&tv.on(power(generation, true)));
        let adb = adb.or_else(|| open_adb_of(&tv.next())).expect("an attempt");
        tv.on(adb_ended(adb, AdbErrorKind::NotAuthorised));
        check(&mut tv, Ok(generation), no_adb);
        // Remote down: as any command.
        tv.wait(secs(60));
        tv.end(generation, ErrorKind::Lost);
        let down = Err(Rejection::NotConnected);
        check(&mut tv, down, down);

        let mut tv = Tv::new(with_adb());
        let (generation, adb) = tv.connected_with_adb();
        tv.on(adb_ended(adb, AdbErrorKind::TlsRequired));
        check(&mut tv, Ok(generation), no_adb);
        // No ADB member.
        let mut tv = Tv::new(target());
        let generation = tv.connected();
        check(&mut tv, Ok(generation), no_adb);
        // A TV that needs pairing.
        let mut tv = Tv::new(Target {
            identity: None,
            ..with_adb()
        });
        tv.wake();
        let unpaired = Err(Rejection::NeedsPairing);
        check(&mut tv, unpaired, unpaired);
        // Nobody uses the TV.
        let mut tv = Tv::new(with_adb());
        check(&mut tv, down, down);
    }

    /// Late events of another generation give no effect.
    #[test]
    fn an_event_of_an_old_adb_generation_changes_nothing() {
        let mut tv = Tv::new(with_adb());
        let (generation, adb) = tv.connected_with_adb();
        tv.on(adb_ended(adb, AdbErrorKind::ConnectionFailed));
        let again = open_adb_of(&tv.next()).expect("the next attempt");
        assert_eq!(tv.on(Event::AdbConnected { generation: adb }), []);
        for kind in [AdbErrorKind::NotAuthorised, AdbErrorKind::TlsRequired] {
            assert_eq!(tv.on(adb_ended(adb, kind)), []);
            // The remote generation is no ADB generation, and the other way round.
            assert_eq!(tv.on(adb_ended(generation, kind)), []);
        }
        assert_eq!(tv.on(Event::AdbConnected { generation }), []);
        assert_eq!(tv.on(shield_ended(again, ShieldErrorKind::Lost)), []);
        assert_eq!(
            tv.on(Event::ConnectionEnded {
                generation: again,
                kind: ErrorKind::Lost
            }),
            []
        );
        assert!(matches!(tv.m.adb.state, AdbState::Connecting { .. }));
    }

    /// Design D14: the first failure in a row, with its kind; the others are quiet. An end in
    /// standby in between is no failure and starts no new row.
    #[test]
    fn the_first_failed_adb_attempt_is_a_notice_and_the_next_ones_are_quiet() {
        let mut tv = Tv::new(with_adb());
        let (generation, adb) = tv.connected_with_adb();
        let kind = AdbErrorKind::ConnectionFailed;
        let failed = |first| {
            [Effect::Notice(Notice::AdbFailed {
                first,
                kind: Some(kind),
            })]
        };
        assert_eq!(tv.all(adb_ended(adb, kind)), failed(true));
        for _ in 0..20 {
            let again = open_adb_of(&tv.next()).expect("the next attempt");
            assert_eq!(tv.all(adb_ended(again, kind)), failed(false));
        }
        let again = open_adb_of(&tv.next()).expect("the next attempt");
        tv.on(power(generation, false));
        tv.on(adb_ended(again, kind));
        let again = open_adb_of(&tv.next_power(generation, true)).expect("at once");
        assert_eq!(tv.all(adb_ended(again, kind)), failed(false));
        // Connected in between: a new row.
        let again = open_adb_of(&tv.next()).expect("the next attempt");
        tv.on(Event::AdbConnected { generation: again });
        tv.wait(secs(40));
        tv.on(adb_ended(again, AdbErrorKind::Lost));
        let again = open_adb_of(&tv.next()).expect("the next attempt");
        assert_eq!(tv.all(adb_ended(again, kind)), failed(true));
    }

    impl Tv {
        /// A power report a second later, so that the gap between two attempts has passed.
        fn next_power(&mut self, generation: Generation, on: bool) -> Vec<Effect> {
            self.wait(secs(1));
            self.on(power(generation, on))
        }
    }

    // --- 4.5: properties ---------------------------------------------------------------------

    mod properties {
        use super::*;
        use proptest::prelude::*;
        use std::collections::{BTreeMap, BTreeSet};

        const KINDS: [ErrorKind; 6] = [
            ErrorKind::IdentityRejected,
            ErrorKind::Unreachable,
            ErrorKind::Lost,
            ErrorKind::Protocol,
            ErrorKind::InvalidRequest,
            ErrorKind::RequestTimedOut,
        ];

        const POOL: [&str; 4] = [ADDRESS, OTHER, "192.168.1.40", ""];

        const SHIELD_KINDS: [ShieldErrorKind; 6] = [
            ShieldErrorKind::ConnectionFailed,
            ShieldErrorKind::NotPaired,
            ShieldErrorKind::Lost,
            ShieldErrorKind::Protocol,
            ShieldErrorKind::RefusedLocally,
            ShieldErrorKind::NoAnswer,
        ];

        const ADB_KINDS: [AdbErrorKind; 10] = [
            AdbErrorKind::ConnectionFailed,
            AdbErrorKind::NotAuthorised,
            AdbErrorKind::TlsRequired,
            AdbErrorKind::Lost,
            AdbErrorKind::Protocol,
            AdbErrorKind::NotConfirmed,
            AdbErrorKind::Closed,
            AdbErrorKind::RefusedLocally,
            AdbErrorKind::Refused,
            AdbErrorKind::NoAnswer,
        ];

        /// One step of the world around the machine. The numbers choose among what is live.
        #[derive(Debug, Clone)]
        enum Step {
            Use {
                wanted: bool,
                woken: bool,
            },
            Configure {
                identity: u8,
                address: u8,
                cast: bool,
                marked: bool,
                known: bool,
                shield: u8,
                shield_marked: bool,
                reconnect: u8,
                adb: u8,
                adb_marked: bool,
            },
            /// The attempt succeeds, and the TV offers voice or not.
            Succeed(usize, bool),
            /// The record says that the TV supports voice.
            AddVoice,
            Fail(usize, usize),
            End(usize, usize),
            Report(usize, Option<bool>),
            Identify(usize, u8),
            SearchDone(usize, Vec<u8>),
            Command(u8),
            CastConnected(usize),
            CastEnded(usize),
            CastReport(usize, bool),
            ShieldConnected(usize),
            ShieldEnded(usize, usize),
            AdbConnected(usize),
            AdbEnded(usize, usize),
            Stale(usize, u8),
            Mismatch(usize, u8),
            Advance(u64),
            Shutdown,
        }

        fn step() -> impl Strategy<Value = Step> {
            prop_oneof![
                3 => (any::<bool>(), any::<bool>())
                    .prop_map(|(wanted, woken)| Step::Use { wanted, woken }),
                1 => (
                    (0..4u8, 0..3u8, any::<bool>(), any::<bool>(), any::<bool>()),
                    (0..3u8, proptest::bool::weighted(0.2), 0..3u8),
                    (0..5u8, proptest::bool::weighted(0.2)),
                )
                    .prop_map(
                        |(
                            (identity, address, cast, marked, known),
                            (shield, shield_marked, reconnect),
                            (adb, adb_marked),
                        )| {
                            Step::Configure {
                                identity,
                                address,
                                cast,
                                marked,
                                known,
                                shield,
                                shield_marked,
                                reconnect,
                                adb,
                                adb_marked,
                            }
                        },
                    ),
                3 => (any::<usize>(), any::<bool>()).prop_map(|(i, voice)| Step::Succeed(i, voice)),
                1 => Just(Step::AddVoice),
                4 => (any::<usize>(), 0..KINDS.len()).prop_map(|(i, k)| Step::Fail(i, k)),
                2 => (any::<usize>(), 0..KINDS.len()).prop_map(|(i, k)| Step::End(i, k)),
                2 => (any::<usize>(), proptest::option::of(any::<bool>()))
                    .prop_map(|(i, on)| Step::Report(i, on)),
                3 => (any::<usize>(), 0..3u8).prop_map(|(i, who)| Step::Identify(i, who)),
                2 => (any::<usize>(), proptest::collection::vec(0..4u8, 0..5))
                    .prop_map(|(i, list)| Step::SearchDone(i, list)),
                2 => (0..8u8).prop_map(Step::Command),
                2 => any::<usize>().prop_map(Step::CastConnected),
                2 => any::<usize>().prop_map(Step::CastEnded),
                2 => (any::<usize>(), any::<bool>()).prop_map(|(i, v)| Step::CastReport(i, v)),
                2 => any::<usize>().prop_map(Step::ShieldConnected),
                2 => (any::<usize>(), 0..SHIELD_KINDS.len()).prop_map(|(i, k)| Step::ShieldEnded(i, k)),
                2 => any::<usize>().prop_map(Step::AdbConnected),
                3 => (any::<usize>(), 0..ADB_KINDS.len()).prop_map(|(i, k)| Step::AdbEnded(i, k)),
                2 => (any::<usize>(), 0..13u8).prop_map(|(i, kind)| Step::Stale(i, kind)),
                1 => (any::<usize>(), 0..13u8).prop_map(|(i, kind)| Step::Mismatch(i, kind)),
                3 => (0..120u64).prop_map(Step::Advance),
                3 => (0..3_000u64).prop_map(Step::Advance),
                2 => (0..40_000u64).prop_map(Step::Advance),
                1 => Just(Step::Shutdown),
            ]
        }

        fn pick<T: Clone>(items: impl IntoIterator<Item = T>, index: usize) -> Option<T> {
            let items: Vec<T> = items.into_iter().collect();
            if items.is_empty() {
                None
            } else {
                Some(items[index % items.len()].clone())
            }
        }

        /// The I/O the task would hold, by generation, and what the machine told so far.
        #[derive(Default)]
        struct World {
            attempts: BTreeSet<Generation>,
            sessions: BTreeSet<Generation>,
            identifications: BTreeMap<Generation, Vec<String>>,
            searches: BTreeSet<Generation>,
            cast_attempts: BTreeSet<Generation>,
            casts: BTreeSet<Generation>,
            shield_attempts: BTreeSet<Generation>,
            shields: BTreeSet<Generation>,
            shield_end: Option<Instant>,
            /// The SHIELD identity of the record and whether it carries the mark.
            shield_target: Option<(Fingerprint, bool)>,
            /// The SHIELD answered "not paired", and no new SHIELD identity came since.
            shield_blocked: bool,
            /// Whether the event handed in last came from the SHIELD's connection.
            shield_event: bool,
            /// The key of each ADB attempt that runs.
            adb_attempts: BTreeMap<Generation, Fingerprint>,
            adbs: BTreeSet<Generation>,
            adb_end: Option<Instant>,
            /// The ADB member of the record.
            adb_target: Option<AdbTarget>,
            /// The TV did not know the key, and no changed member came since.
            adb_blocked: bool,
            /// The TV asked for TLS on the current remote connection, and no changed member came
            /// since.
            adb_tls: bool,
            /// The key of an attempt that the event handed in last ended as "not authorised".
            adb_unknown: Option<Fingerprint>,
            /// Whether the event handed in last came from the ADB connection.
            adb_event: bool,
            /// The TV reported on the current session that it is off.
            tv_off: bool,
            /// The connected Google Cast generations that reported that they can change the
            /// volume, as last reported.
            volume: BTreeSet<Generation>,
            /// The route of the command handed in last.
            route: Option<Route>,
            /// The view was given a snapshot since it was last told that Google Cast is lost.
            cast_shown: bool,
            issued: BTreeSet<Generation>,
            remote_end: Option<Instant>,
            cast_end: Option<Instant>,
            link: Option<Link>,
            presented: bool,
            /// The last connection added voice support to the record.
            adds_voice: bool,
            wanted: bool,
            /// The machine stopped after a rejection, and no wake or new identity came since.
            blocked: bool,
            ended: bool,
        }

        impl World {
            fn is_live(&self, generation: Generation) -> bool {
                self.attempts.contains(&generation)
                    || self.sessions.contains(&generation)
                    || self.identifications.contains_key(&generation)
                    || self.searches.contains(&generation)
                    || self.cast_attempts.contains(&generation)
                    || self.casts.contains(&generation)
                    || self.shield_attempts.contains(&generation)
                    || self.shields.contains(&generation)
                    || self.adb_live().contains(&generation)
            }

            fn adb_live(&self) -> BTreeSet<Generation> {
                let attempts = self.adb_attempts.keys();
                attempts.chain(&self.adbs).copied().collect()
            }

            fn shield_live(&self) -> BTreeSet<Generation> {
                self.shield_attempts.union(&self.shields).copied().collect()
            }

            fn remote_live(&self) -> BTreeSet<Generation> {
                self.attempts.union(&self.sessions).copied().collect()
            }

            fn cast_live(&self) -> BTreeSet<Generation> {
                self.cast_attempts.union(&self.casts).copied().collect()
            }

            /// Checks the effects of one event against the invariants of the design's
            /// verification target, and records what they started and stopped.
            fn apply(&mut self, effects: &[Effect], now: Instant) -> Result<(), TestCaseError> {
                for effect in effects {
                    match effect {
                        Effect::Link(link) => {
                            prop_assert!(!self.shield_event, "a link from the SHIELD");
                            prop_assert!(!self.adb_event, "a link from ADB");
                            prop_assert_ne!(self.link, Some(*link), "a link repeated");
                            self.link = Some(*link);
                        }
                        Effect::Connect { generation, .. } => {
                            prop_assert!(self.wanted, "an attempt while not wanted");
                            prop_assert!(!self.blocked, "an attempt while stopped");
                            prop_assert!(
                                self.remote_live().is_empty(),
                                "a second attempt or connection: {:?}",
                                self.remote_live()
                            );
                            if let Some(end) = self.remote_end {
                                prop_assert!(
                                    now >= end + policy().min_gap(),
                                    "less than 50 ms apart"
                                );
                            }
                            prop_assert!(self.issued.insert(*generation), "a generation reused");
                            self.attempts.insert(*generation);
                        }
                        Effect::Stop { generation } => {
                            prop_assert!(self.is_live(*generation), "a stop of nothing");
                            if self.attempts.remove(generation) | self.sessions.remove(generation) {
                                self.remote_end = Some(now);
                            }
                            if self.cast_attempts.remove(generation) | self.casts.remove(generation)
                            {
                                self.cast_end = Some(now);
                            }
                            if self.shield_attempts.remove(generation)
                                | self.shields.remove(generation)
                            {
                                self.shield_end = Some(now);
                            }
                            if self.adb_attempts.remove(generation).is_some()
                                | self.adbs.remove(generation)
                            {
                                self.adb_end = Some(now);
                            }
                            self.identifications.remove(generation);
                            self.searches.remove(generation);
                        }
                        Effect::Identify {
                            generation,
                            address,
                        } => {
                            self.issued.insert(*generation);
                            self.identifications
                                .entry(*generation)
                                .or_default()
                                .push(address.clone());
                        }
                        Effect::Search { generation } => {
                            prop_assert!(self.wanted, "a search while not wanted");
                            prop_assert!(self.searches.is_empty(), "two searches at once");
                            prop_assert!(self.issued.insert(*generation), "a generation reused");
                            self.searches.insert(*generation);
                        }
                        Effect::Present(present) => match present {
                            Present::Connected(_) => {
                                prop_assert!(!self.presented, "connected twice");
                                self.presented = true;
                            }
                            Present::Report(_) => prop_assert!(self.presented),
                            Present::Ended | Present::Released => {
                                prop_assert!(self.presented, "an end without a connection");
                                self.presented = false;
                            }
                            Present::Cast { generation } => {
                                prop_assert!(self.casts.contains(generation), "a stale snapshot");
                                self.cast_shown = true;
                            }
                            Present::CastLost => {
                                prop_assert!(
                                    self.cast_shown,
                                    "CastLost twice, or before a snapshot"
                                );
                                self.cast_shown = false;
                            }
                        },
                        Effect::Execute { generation, .. } => {
                            // Every command goes to a current generation its route allows.
                            let session = self.sessions.contains(generation);
                            let cast = self.casts.contains(generation);
                            let volume = self.volume.contains(generation);
                            let any_volume = self.casts.iter().any(|g| self.volume.contains(g));
                            match self.route {
                                Some(Route::Remote) => prop_assert!(session),
                                Some(Route::Cast) => prop_assert!(cast),
                                Some(Route::CastVolume) => prop_assert!(cast && volume),
                                Some(Route::CastVolumeOrKey) => prop_assert!(
                                    (cast && volume) || (session && !any_volume),
                                    "a volume step on the wrong connection"
                                ),
                                Some(Route::ShieldOrLink { fallback }) => prop_assert!(
                                    self.shields.contains(generation)
                                        || (fallback && session && self.shields.is_empty()),
                                    "a launch on the wrong connection"
                                ),
                                Some(Route::Adb) => prop_assert!(self.adbs.contains(generation)),
                                // The fallback only while ADB is not connected.
                                Some(Route::AdbOrRemote) => prop_assert!(
                                    self.adbs.contains(generation)
                                        || (session && self.adbs.is_empty()),
                                    "an ADB command on the wrong connection"
                                ),
                                None => prop_assert!(false, "an execution without a command"),
                            }
                        }
                        Effect::OpenCast { generation, .. } => {
                            prop_assert!(!self.sessions.is_empty(), "Google Cast without remote");
                            prop_assert!(self.cast_live().is_empty(), "two Google Cast attempts");
                            if let Some(end) = self.cast_end {
                                prop_assert!(
                                    now >= end + policy().min_gap(),
                                    "Google Cast within 50 ms"
                                );
                            }
                            prop_assert!(self.issued.insert(*generation), "a generation reused");
                            self.cast_attempts.insert(*generation);
                        }
                        Effect::OpenShield { generation, .. } => {
                            prop_assert!(!self.sessions.is_empty(), "the SHIELD without remote");
                            prop_assert!(self.shield_live().is_empty(), "two SHIELD attempts");
                            prop_assert!(!self.shield_blocked, "the SHIELD while stopped");
                            prop_assert!(
                                matches!(self.shield_target, Some((_, false))),
                                "the SHIELD without an identity or with the mark"
                            );
                            if let Some(end) = self.shield_end {
                                prop_assert!(
                                    now >= end + policy().min_gap(),
                                    "the SHIELD within 50 ms"
                                );
                            }
                            prop_assert!(self.issued.insert(*generation), "a generation reused");
                            self.shield_attempts.insert(*generation);
                        }
                        Effect::OpenAdb {
                            generation, port, ..
                        } => {
                            prop_assert!(!self.sessions.is_empty(), "ADB without remote");
                            prop_assert!(self.adb_live().is_empty(), "two ADB attempts");
                            prop_assert!(!self.adb_blocked, "ADB although the key is unknown");
                            prop_assert!(!self.adb_tls, "ADB although the TV asks for TLS");
                            prop_assert!(!self.tv_off, "ADB opened while the TV is off");
                            let member = self.adb_target.filter(|adb| !adb.needs_authorisation);
                            prop_assert_eq!(
                                member.map(|adb| adb.port),
                                Some(*port),
                                "ADB without a member, with the mark, or at another port"
                            );
                            if let Some(end) = self.adb_end {
                                prop_assert!(now >= end + policy().min_gap(), "ADB within 50 ms");
                            }
                            prop_assert!(self.issued.insert(*generation), "a generation reused");
                            let key = member.map_or(ADB_KEY, |adb| adb.key);
                            self.adb_attempts.insert(*generation, key);
                        }
                        Effect::Store(Store::AdbNeedsAuthorisation { key }) => {
                            // Only the key of the attempt that has just ended so.
                            prop_assert_eq!(self.adb_unknown.take(), Some(*key));
                            prop_assert_eq!(self.adb_target.map(|adb| adb.key), Some(*key));
                            self.adb_blocked = true;
                        }
                        Effect::Answer {
                            rejection: Rejection::AdbNotConnected,
                            ..
                        } => {
                            prop_assert_eq!(self.route, Some(Route::Adb));
                            prop_assert!(!self.sessions.is_empty());
                            prop_assert!(self.adbs.is_empty());
                        }
                        Effect::Store(Store::ShieldNeedsPairing { identity }) => {
                            prop_assert_eq!(
                                self.shield_target.map(|(fp, _)| fp),
                                Some(*identity),
                                "the mark of another SHIELD identity"
                            );
                            self.shield_blocked = true;
                        }
                        Effect::Answer {
                            rejection: Rejection::ShieldNotConnected,
                            ..
                        } => {
                            prop_assert!(
                                matches!(self.route, Some(Route::ShieldOrLink { .. })),
                                "a SHIELD answer for another route"
                            );
                            prop_assert!(!self.sessions.is_empty());
                            prop_assert!(self.shields.is_empty());
                        }
                        Effect::Store(_) | Effect::Answer { .. } | Effect::Notice(_) => {}
                    }
                }
                prop_assert_eq!(self.adb_unknown, None, "an unknown key without its mark");
                Ok(())
            }

            /// What must hold between two events.
            fn check(&self, m: &Machine, now: Instant) -> Result<(), TestCaseError> {
                prop_assert!(m.deadline().is_none_or(|deadline| deadline > now));
                if self.ended {
                    prop_assert!(m.deadline().is_none());
                    return Ok(());
                }
                prop_assert!(self.remote_live().len() <= 1);
                prop_assert!(self.cast_live().len() <= 1);
                prop_assert!(self.searches.len() <= 1);
                prop_assert!(
                    self.cast_live().is_empty() || !self.sessions.is_empty(),
                    "Google Cast without the remote connection"
                );
                prop_assert!(self.shield_live().len() <= 1);
                prop_assert!(
                    self.shield_live().is_empty() || !self.sessions.is_empty(),
                    "the SHIELD without the remote connection"
                );
                prop_assert!(self.adb_live().len() <= 1);
                prop_assert!(
                    self.adb_live().is_empty() || !self.sessions.is_empty(),
                    "ADB without the remote connection"
                );
                self.check_adb(m)?;
                if self.presented && self.link != Some(Link::Connected) {
                    // Held back for a moment, for the record with the voice support.
                    prop_assert_eq!(self.link, Some(Link::Connecting));
                    prop_assert!(self.adds_voice, "a connection that was not told");
                    prop_assert!(m.deadline().is_some(), "it is never told");
                } else {
                    prop_assert_eq!(
                        self.presented,
                        self.link == Some(Link::Connected),
                        "Link(Connected) and Present(Connected) out of step"
                    );
                }
                if !self.wanted {
                    prop_assert!(
                        !self.is_any_live(),
                        "I/O left after the release: {:?}",
                        self.issued
                            .iter()
                            .filter(|g| self.is_live(**g))
                            .collect::<Vec<_>>()
                    );
                }
                Ok(())
            }

            /// The state of ADB is the one its table names (design D2 of the change adb-features),
            /// so that ADB neither rests while it is wanted nor waits for an attempt that must not
            /// come.
            fn check_adb(&self, m: &Machine) -> Result<(), TestCaseError> {
                let marked = self.adb_target.is_some_and(|adb| adb.needs_authorisation);
                let state = m.adb.state;
                let fits = if self.adb_target.is_none() {
                    state == AdbState::Off
                } else if self.adb_blocked || marked {
                    state == AdbState::Stopped(AdbStop::NotAuthorised)
                } else if self.sessions.is_empty() {
                    state == AdbState::Off
                } else if self.adb_tls {
                    state == AdbState::Stopped(AdbStop::TlsRequired)
                } else if !self.adb_attempts.is_empty() {
                    matches!(state, AdbState::Connecting { .. })
                } else if !self.adbs.is_empty() {
                    matches!(state, AdbState::Connected { .. })
                } else if self.tv_off {
                    state == AdbState::Asleep
                } else {
                    matches!(state, AdbState::Waiting { .. })
                };
                prop_assert!(fits, "the state of ADB: {:?}", state);
                Ok(())
            }

            fn is_any_live(&self) -> bool {
                self.issued
                    .iter()
                    .any(|generation| self.is_live(*generation))
            }
        }

        fn target_of(
            identity: u8,
            address: u8,
            cast: bool,
            marked: bool,
            known: bool,
            shield: u8,
            shield_marked: bool,
        ) -> Target {
            Target {
                address: [String::new(), ADDRESS.to_owned(), OTHER.to_owned()]
                    [usize::from(address) % 3]
                    .clone(),
                identifier: ID.to_owned(),
                identity: match identity {
                    0 => None,
                    1 => Some(Fingerprint(8)),
                    _ => Some(FP),
                },
                cast,
                needs_pairing: marked,
                manufacturer_known: known,
                voice: false,
                push_to_talk: false,
                shield: match shield {
                    0 => None,
                    1 => Some(Fingerprint(80)),
                    _ => Some(SHIELD),
                },
                shield_needs_pairing: shield_marked,
                adb: None,
                remote_service_version: String::new(),
                os_version: String::new(),
                reconnect: defaults(),
            }
        }

        /// No ADB member, or one of two keys at one of two ports, one of them also set up again.
        fn adb_of(choice: u8, needs_authorisation: bool) -> Option<AdbTarget> {
            let (key, port) = match choice {
                0 => return None,
                1 | 2 => (ADB_KEY, ADB_PORT),
                3 => (ADB_KEY, 5556),
                _ => (Fingerprint(91), ADB_PORT),
            };
            Some(AdbTarget {
                key,
                port,
                needs_authorisation,
                set_ups: u32::from(choice == 2),
            })
        }

        /// The defaults, the shortest settings a user can choose (never two attempts less than
        /// 50 ms apart, also with them), and other ones.
        fn reconnect_of(choice: u8) -> Reconnect {
            match choice {
                0 => defaults(),
                1 => Reconnect::from_millis(50, 50, 10),
                _ => other(),
            }
        }

        /// Turns a step into the event the task would hand in, and records it in the world.
        /// `None` when nothing fits the step; `Some((event, true))` for an event that must give
        /// no effect.
        fn event_of(
            step: Step,
            world: &mut World,
            m: &Machine,
            now: Instant,
        ) -> Option<(Event, bool)> {
            world.shield_event = matches!(step, Step::ShieldConnected(_) | Step::ShieldEnded(..));
            world.adb_event = matches!(step, Step::AdbConnected(_) | Step::AdbEnded(..));
            let event = match step {
                Step::Use { wanted, woken } => {
                    if wanted && (woken || !world.wanted) {
                        world.blocked = false;
                    }
                    world.wanted = wanted;
                    Event::Use { wanted, woken }
                }
                Step::Configure {
                    identity,
                    address,
                    cast,
                    marked,
                    known,
                    shield,
                    shield_marked,
                    reconnect,
                    adb,
                    adb_marked,
                } => {
                    let target = Target {
                        reconnect: reconnect_of(reconnect),
                        adb: adb_of(adb, adb_marked),
                        ..target_of(
                            identity,
                            address,
                            cast,
                            marked,
                            known,
                            shield,
                            shield_marked,
                        )
                    };
                    if target.identity != m.target.identity {
                        world.blocked = false;
                    }
                    if target.shield != m.target.shield {
                        world.shield_blocked = false;
                    }
                    world.shield_target = target.shield.map(|fp| (fp, target.shield_needs_pairing));
                    // A changed member: another key or port, another setup, or the mark taken away.
                    let same = match (world.adb_target, target.adb) {
                        (Some(old), Some(new)) => {
                            (old.key, old.port, old.set_ups) == (new.key, new.port, new.set_ups)
                                && (new.needs_authorisation || !old.needs_authorisation)
                        }
                        (old, new) => old == new,
                    };
                    if !same {
                        world.adb_blocked = false;
                        world.adb_tls = false;
                    }
                    world.adb_target = target.adb;
                    Event::Configured(target)
                }
                Step::AddVoice => Event::Configured(Target {
                    voice: true,
                    ..m.target.clone()
                }),
                Step::Succeed(index, offers_voice) => {
                    let generation = pick(world.attempts.iter().copied(), index)?;
                    world.attempts.remove(&generation);
                    world.sessions.insert(generation);
                    world.tv_off = false;
                    world.adb_tls = false;
                    world.adds_voice = offers_voice && !m.target.voice;
                    Event::AttemptSucceeded {
                        generation,
                        info: TvInfo {
                            offers_voice,
                            ..info()
                        },
                    }
                }
                Step::Fail(index, kind) => {
                    let generation = pick(world.attempts.iter().copied(), index)?;
                    world.attempts.remove(&generation);
                    world.remote_end = Some(now);
                    Event::AttemptFailed {
                        generation,
                        kind: KINDS[kind],
                    }
                }
                Step::End(index, kind) => {
                    let generation = pick(world.sessions.iter().copied(), index)?;
                    world.sessions.remove(&generation);
                    world.remote_end = Some(now);
                    Event::ConnectionEnded {
                        generation,
                        kind: KINDS[kind],
                    }
                }
                Step::Report(index, power) => {
                    let generation = pick(world.sessions.iter().copied(), index)?;
                    world.tv_off = power.map_or(world.tv_off, |on| !on);
                    Event::Report {
                        generation,
                        report: Report {
                            power,
                            ..Report::default()
                        },
                    }
                }
                Step::Identify(index, who) => {
                    let pending = world
                        .identifications
                        .iter()
                        .flat_map(|(g, list)| list.iter().map(|a| (*g, a.clone())));
                    let (generation, address) = pick(pending, index)?;
                    let list = world.identifications.get_mut(&generation)?;
                    list.retain(|a| *a != address);
                    if list.is_empty() {
                        world.identifications.remove(&generation);
                    }
                    let identifier = match who {
                        0 => Some(ID.to_owned()),
                        1 => Some("112233445566".to_owned()),
                        _ => None,
                    };
                    Event::Identified {
                        generation,
                        address,
                        identifier,
                    }
                }
                Step::SearchDone(index, list) => {
                    let generation = pick(world.searches.iter().copied(), index)?;
                    world.searches.remove(&generation);
                    Event::SearchFinished {
                        generation,
                        addresses: list
                            .into_iter()
                            .map(|n| POOL[usize::from(n) % POOL.len()].to_owned())
                            .collect(),
                    }
                }
                Step::Command(route) => {
                    let route = [
                        Route::Remote,
                        Route::Cast,
                        Route::CastVolume,
                        Route::CastVolumeOrKey,
                        Route::ShieldOrLink { fallback: true },
                        Route::ShieldOrLink { fallback: false },
                        Route::Adb,
                        Route::AdbOrRemote,
                    ][usize::from(route) % 8];
                    world.route = Some(route);
                    Event::Command {
                        id: CommandId(1),
                        route,
                    }
                }
                Step::CastConnected(index) => {
                    let generation = pick(world.cast_attempts.iter().copied(), index)?;
                    world.cast_attempts.remove(&generation);
                    world.casts.insert(generation);
                    Event::CastConnected { generation }
                }
                Step::CastEnded(index) => {
                    let generation = pick(world.cast_live(), index)?;
                    world.cast_attempts.remove(&generation);
                    world.casts.remove(&generation);
                    world.cast_end = Some(now);
                    Event::CastEnded { generation }
                }
                Step::ShieldConnected(index) => {
                    let generation = pick(world.shield_attempts.iter().copied(), index)?;
                    world.shield_attempts.remove(&generation);
                    world.shields.insert(generation);
                    Event::ShieldConnected { generation }
                }
                Step::ShieldEnded(index, kind) => {
                    let generation = pick(world.shield_live(), index)?;
                    world.shield_attempts.remove(&generation);
                    world.shields.remove(&generation);
                    world.shield_end = Some(now);
                    Event::ShieldEnded {
                        generation,
                        kind: SHIELD_KINDS[kind],
                    }
                }
                Step::AdbConnected(index) => {
                    let generation = pick(world.adb_attempts.keys().copied(), index)?;
                    world.adb_attempts.remove(&generation);
                    world.adbs.insert(generation);
                    Event::AdbConnected { generation }
                }
                Step::AdbEnded(index, kind) => {
                    let generation = pick(world.adb_live(), index)?;
                    let kind = ADB_KINDS[kind];
                    if let Some(key) = world.adb_attempts.remove(&generation) {
                        // Only the answer to an attempt stops.
                        world.adb_unknown = (kind == AdbErrorKind::NotAuthorised).then_some(key);
                        world.adb_tls = kind == AdbErrorKind::TlsRequired;
                    }
                    world.adbs.remove(&generation);
                    world.adb_end = Some(now);
                    Event::AdbEnded { generation, kind }
                }
                Step::CastReport(index, volume) => {
                    let generation = pick(world.casts.iter().copied(), index)?;
                    if volume {
                        world.volume.insert(generation);
                    } else {
                        world.volume.remove(&generation);
                    }
                    Event::CastReport { generation, volume }
                }
                Step::Stale(index, kind) => {
                    let stale = world
                        .issued
                        .iter()
                        .copied()
                        .filter(|g| !world.is_live(*g))
                        .chain([Generation(u64::MAX / 2)]);
                    let generation = pick(stale, index)?;
                    return Some((late(generation, kind), true));
                }
                Step::Mismatch(index, kind) => {
                    // A live generation with an event of another part.
                    let (generation, event) = match kind {
                        0 => (pick(world.sessions.iter().copied(), index)?, 0),
                        1 => (pick(world.cast_live(), index)?, 0),
                        2 => (pick(world.attempts.iter().copied(), index)?, 2),
                        3 => (pick(world.cast_live(), index)?, 3),
                        4 => (pick(world.remote_live(), index)?, 6),
                        5 => (pick(world.remote_live(), index)?, 7),
                        6 => (pick(world.remote_live(), index)?, 9),
                        7 => (pick(world.shield_live(), index)?, 0),
                        8 => (pick(world.cast_live(), index)?, 10),
                        9 => (pick(world.remote_live(), index)?, 11),
                        10 => (pick(world.shield_live(), index)?, 12),
                        11 => (pick(world.adb_live(), index)?, 10),
                        _ => (pick(world.adb_live(), index)?, 2),
                    };
                    return Some((late(generation, event), true));
                }
                Step::Advance(_) => Event::Tick,
                Step::Shutdown => Event::Shutdown,
            };
            Some((event, false))
        }

        /// An event of this generation, of one of the kinds that carry one.
        fn late(generation: Generation, kind: u8) -> Event {
            match kind {
                0 => Event::AttemptSucceeded {
                    generation,
                    info: info(),
                },
                1 => Event::AttemptFailed {
                    generation,
                    kind: ErrorKind::IdentityRejected,
                },
                2 => Event::ConnectionEnded {
                    generation,
                    kind: ErrorKind::Lost,
                },
                3 => Event::Report {
                    generation,
                    report: Report {
                        power: Some(true),
                        ..Report::default()
                    },
                },
                4 => identified(generation, OTHER, Some(ID)),
                5 => Event::SearchFinished {
                    generation,
                    addresses: vec![OTHER.to_owned()],
                },
                6 => Event::CastConnected { generation },
                7 => Event::CastEnded { generation },
                8 => Event::CastReport {
                    generation,
                    volume: true,
                },
                9 => Event::ShieldConnected { generation },
                10 => Event::ShieldEnded {
                    generation,
                    kind: ShieldErrorKind::NotPaired,
                },
                11 => Event::AdbConnected { generation },
                _ => adb_ended(generation, AdbErrorKind::NotAuthorised),
            }
        }

        /// A jitter from a seed, in `0.0..1.0`.
        fn jitter_from(mut seed: u64) -> impl FnMut() -> f64 + Send + 'static {
            move || {
                seed ^= seed << 13;
                seed ^= seed >> 7;
                seed ^= seed << 17;
                (seed >> 11) as f64 / (1_u64 << 53) as f64
            }
        }

        proptest! {
            #![proptest_config(ProptestConfig {
                cases: 10_000,
                failure_persistence: None,
                ..ProptestConfig::default()
            })]

            /// The invariants of the design's verification target over random sequences of
            /// events and time steps.
            #[test]
            fn the_machine_keeps_its_invariants(
                seed in 1..u64::MAX,
                cast in any::<bool>(),
                marked in proptest::bool::weighted(0.2),
                shield in 0..3u8,
                shield_marked in proptest::bool::weighted(0.2),
                adb in 0..5u8,
                adb_marked in proptest::bool::weighted(0.2),
                reconnect in 0..3u8,
                steps in proptest::collection::vec(step(), 0..100),
            ) {
                let mut now = Instant::now();
                let first = Target {
                    reconnect: reconnect_of(reconnect),
                    adb: adb_of(adb, adb_marked),
                    ..target_of(2, 1, cast, marked, true, shield, shield_marked)
                };
                let mut world = World {
                    shield_target: first.shield.map(|fp| (fp, shield_marked)),
                    adb_target: first.adb,
                    ..World::default()
                };
                let mut m = Machine::new(first, jitter_from(seed));
                for step in steps {
                    if let Step::Advance(ms) = step {
                        now += Duration::from_millis(ms);
                    }
                    let shutdown = matches!(step, Step::Shutdown);
                    let Some((event, inert)) = event_of(step, &mut world, &m, now) else {
                        continue;
                    };
                    let effects = m.on_event(event.clone(), now);
                    if world.ended || inert {
                        prop_assert_eq!(effects, Vec::new(), "{:?} gave effects", event);
                    } else {
                        world.apply(&effects, now)?;
                    }
                    if shutdown {
                        world.ended = true;
                    }
                    if matches!(m.remote, Remote::Stopped) {
                        world.blocked = true;
                    }
                    world.check(&m, now)?;
                }
            }
        }
    }
}
