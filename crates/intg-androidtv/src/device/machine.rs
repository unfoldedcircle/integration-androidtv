//! The connection state machine of one TV (ADR 0003; design D2 to D8 of the change
//! device-connection).
//!
//! One [`Machine`] per TV decides everything that is policy for its connections: when to connect,
//! wait, retry, verify a rejection, search for a new address or stop; the mark "needs pairing";
//! what the SDK is told about the connection; whether a command can be sent; and the Google Cast
//! connection, which follows the remote connection. It owns no socket, task, timer or clock: the
//! device task hands it [`Event`]s with the current time and executes the [`Effect`]s it returns,
//! in order, and sleeps until [`Machine::deadline`] to hand it an [`Event::Tick`].
//!
//! Every remote attempt, verification, search and Google Cast attempt gets a new [`Generation`].
//! An event carries the generation of the I/O it comes from, and an event of a generation that is
//! not the current one of its part changes nothing, so a late result of an ended connection cannot
//! act.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use std::fmt;
use std::time::{Duration, Instant};

use androidtv_remote::ErrorKind;
use androidtv_remote::session::Volume;

use super::retry::{self, MIN_GAP, STABLE_AFTER};

/// How long one attempt of the remote connection may take before it is stopped and counts as
/// failed.
pub const ATTEMPT_LIMIT: Duration = Duration::from_secs(10);

/// How long the certificate at the address may take to be read after a rejection; a verification
/// that takes longer counts as rejected (design D5).
pub const VERIFY_LIMIT: Duration = Duration::from_secs(10);

/// How long a used TV is without success before the first search for a new address (design D6).
pub const SEARCH_AFTER: Duration = Duration::from_secs(30);

/// The time between the starts of two searches. A search that still runs then is stopped and
/// started anew, so a search never lasts longer.
pub const SEARCH_INTERVAL: Duration = Duration::from_secs(30);

/// The most addresses of one search whose certificate is read.
pub const MAX_CANDIDATES: usize = 8;

/// How long one Google Cast attempt may take (`cast-media-info` "Attempt limited in time").
pub const CAST_ATTEMPT_LIMIT: Duration = Duration::from_secs(10);

/// The generation of one piece of I/O: a remote attempt and the session it leads to, a
/// verification, a search with its identifications, or a Google Cast attempt and its connection.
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
    /// Google Cast (added by M6b): seek, volume of the receiver.
    Cast,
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
}

/// Why a command is answered at once instead of sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rejection {
    /// No usable connection (503 service unavailable).
    NotConnected,
    /// The TV needs pairing (409 conflict).
    NeedsPairing,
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
    /// search with its identifications, a Google Cast attempt or connection, and the commands in
    /// flight on it.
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
        /// The generation of the session or Google Cast connection.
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
    /// The TV reported that it is off, on the current remote connection.
    tv_off: bool,
}

impl Default for Cast {
    fn default() -> Self {
        Self {
            state: CastState::Off,
            failed: 0,
            last_end: None,
            tv_off: false,
        }
    }
}

/// The connection state machine of one TV. See the [module](self).
pub struct Machine {
    target: Target,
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
    cast: Cast,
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
            .field("ended", &self.ended)
            .finish_non_exhaustive()
    }
}

impl Machine {
    /// A machine for the stored TV, not wanted, with this source of the jitter: values in
    /// `0.0..1.0` ([`retry::jitter`] in production).
    #[must_use]
    pub fn new(target: Target, jitter: impl FnMut() -> f64 + Send + 'static) -> Self {
        Self {
            marked: target.needs_pairing,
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
            Event::CastConnected { generation } => self.on_cast_connected(generation, now),
            Event::CastEnded { generation } => self.on_cast_ended(generation, now, &mut out),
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
    /// of the delay, the verification limit, the next search, and the Google Cast attempt limit
    /// and delay. `None` when nothing is timed, and after [`Event::Shutdown`].
    #[must_use]
    pub fn deadline(&self) -> Option<Instant> {
        if self.ended {
            return None;
        }
        let remote = match &self.remote {
            Remote::Connecting(attempt) => Some(attempt.started + ATTEMPT_LIMIT),
            Remote::Verifying(verification) => Some(verification.started + VERIFY_LIMIT),
            Remote::Waiting { until } => *until,
            Remote::Idle | Remote::Connected { .. } | Remote::Stopped => None,
        };
        let cast = match self.cast.state {
            CastState::Connecting { started, .. } => Some(started + CAST_ATTEMPT_LIMIT),
            CastState::Waiting { until } => Some(until),
            CastState::Off | CastState::Connected { .. } | CastState::Asleep => None,
        };
        [remote, self.search_due(), cast]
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
            && now < end + MIN_GAP
        {
            self.remote = Remote::Waiting {
                until: Some(end + MIN_GAP),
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
        let delay = retry::delay(self.failed, (self.jitter)());
        let mut until = attempt.started + delay;
        if let Some(end) = self.last_end {
            until = until.max(end + MIN_GAP);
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
        let identity_changed = old.identity != self.target.identity;
        let address_changed = old.address != self.target.address;
        if identity_changed {
            // A new pairing: the record's mark belongs to it, and its problems are logged anew.
            self.marked = self.target.needs_pairing;
            self.noticed = false;
            match &mut self.remote {
                Remote::Stopped | Remote::Waiting { .. } => {
                    self.failed = 0;
                    self.attempt(now, out);
                }
                Remote::Connected { .. } => {
                    self.stop_cast(now, out);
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
            }
        }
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
        self.link(Link::Connected, out);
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
        self.cast.tv_off = false;
        self.start_cast(now, out);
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
        let stable = now.duration_since(since) >= STABLE_AFTER;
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
                until: Some(now + MIN_GAP),
            };
        } else {
            // A connection that ends soon counts as a failed attempt; the delay is from its end.
            self.failed += 1;
            self.settled = Link::Unreachable;
            self.link(Link::Unreachable, out);
            out.push(Effect::Present(Present::Ended));
            let delay = retry::delay(self.failed, (self.jitter)()).max(MIN_GAP);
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
            self.cast_power(on, now, out);
        }
    }

    fn on_command(&mut self, id: CommandId, route: Route, out: &mut Vec<Effect>) {
        let generation = match (route, &self.remote, &self.cast.state) {
            (Route::Remote, Remote::Connected { generation, .. }, _)
            | (Route::Cast, _, CastState::Connected { generation, .. }) => Some(*generation),
            _ => None,
        };
        let effect = match generation {
            Some(generation) => Effect::Execute { generation, id },
            None => Effect::Answer {
                id,
                rejection: self.rejection(),
            },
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
        self.stop_search(out);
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
        if self.cast.tv_off {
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
            && now < end + MIN_GAP
        {
            self.cast.state = CastState::Waiting {
                until: end + MIN_GAP,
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
    }

    /// The TV reported whether it is on.
    fn cast_power(&mut self, on: bool, now: Instant, out: &mut Vec<Effect>) {
        self.cast.tv_off = !on;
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
        if self.cast.tv_off {
            self.cast.state = CastState::Asleep;
            return;
        }
        let delay = retry::delay(self.cast.failed, (self.jitter)());
        let until = (from + delay).max(now + MIN_GAP);
        self.cast.state = CastState::Waiting { until };
    }

    fn on_cast_connected(&mut self, generation: Generation, now: Instant) {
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
        }
    }

    fn on_cast_ended(&mut self, generation: Generation, now: Instant, out: &mut Vec<Effect>) {
        match self.cast.state {
            CastState::Connecting {
                generation: current,
                started,
            } if current == generation => {
                self.cast.last_end = Some(now);
                self.cast_failed(started, now);
            }
            CastState::Connected {
                generation: current,
                since,
            } if current == generation => {
                self.cast.last_end = Some(now);
                if now.duration_since(since) >= STABLE_AFTER {
                    self.cast.failed = 0;
                    if self.cast.tv_off {
                        self.cast.state = CastState::Asleep;
                    } else {
                        self.open_cast(now, out);
                    }
                } else {
                    self.cast_failed(now, now);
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
                self.cast_failed(started, now);
            }
            CastState::Waiting { until } if now >= until => self.open_cast(now, out),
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

    fn target() -> Target {
        Target {
            address: ADDRESS.to_owned(),
            identifier: ID.to_owned(),
            identity: Some(FP),
            cast: false,
            needs_pairing: false,
            manufacturer_known: true,
        }
    }

    fn info() -> TvInfo {
        TvInfo {
            manufacturer: "NVIDIA".to_owned(),
            model: "SHIELD Android TV".to_owned(),
            identifier: Some(ID.to_owned()),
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
        assert_eq!(tv.until_deadline(), Some(MIN_GAP));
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
        assert_eq!(tv.until_deadline(), Some(retry::INITIAL_DELAY));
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
        assert_eq!(tv.until_deadline(), Some(MIN_GAP));
        let second = connect_of(&tv.next()).expect("the next attempt");
        assert!(second > first);
        // A late failure of the stopped attempt changes nothing.
        assert_eq!(tv.fail(first, ErrorKind::Unreachable), []);
    }

    /// "The TV is switched off at the mains": at once, then after about 0.5, 1, 2 and 4 seconds,
    /// and from the delay of 30 s on, about every 30 s.
    #[test]
    fn the_tv_is_switched_off_at_the_mains() {
        let mut tv = Tv::new(target());
        let generation = connect_of(&tv.wake()).expect("an attempt at once");
        assert_eq!(tv.at(), Duration::ZERO);
        tv.fail(generation, ErrorKind::Unreachable);
        let times = tv.attempt_times(secs(130));
        let gaps: Vec<u128> = std::iter::once(Duration::ZERO)
            .chain(times.iter().copied())
            .collect::<Vec<_>>()
            .windows(2)
            .map(|pair| (pair[1] - pair[0]).as_millis())
            .collect();
        assert_eq!(
            gaps,
            [500, 1000, 2000, 4000, 8000, 16000, 30000, 30000, 30000]
        );
    }

    /// The jitter shortens each delay by up to a fifth.
    #[test]
    fn the_jitter_shortens_the_delays() {
        let mut tv = Tv::with_jitter(target(), 1.0);
        let generation = connect_of(&tv.wake()).expect("an attempt at once");
        tv.fail(generation, ErrorKind::Unreachable);
        let times = tv.attempt_times(secs(100));
        let gaps: Vec<u128> = std::iter::once(Duration::ZERO)
            .chain(times.iter().copied())
            .collect::<Vec<_>>()
            .windows(2)
            .map(|pair| (pair[1] - pair[0]).as_millis())
            .collect();
        assert_eq!(
            gaps,
            [400, 800, 1600, 3200, 6400, 12800, 24000, 24000, 24000]
        );
    }

    /// "An attempt that timed out": a delay of 16 s after an attempt of 10 s is 6 s.
    #[test]
    fn an_attempt_that_timed_out() {
        let mut tv = Tv::new(target());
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
        assert_eq!(tv.attempt_in(), Some(retry::MAX_DELAY));
        tv.wait(secs(1));
        let generation = connect_of(&tv.wake()).expect("an attempt at once");
        tv.fail(generation, ErrorKind::Unreachable);
        assert_eq!(tv.until_deadline(), Some(retry::INITIAL_DELAY));
    }

    /// "Recovered at once": a connection up for 30 s or more is retried at once, and the Remote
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
        assert_eq!(tv.until_deadline(), Some(MIN_GAP));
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
        assert_eq!(tv.until_deadline(), Some(retry::INITIAL_DELAY));
        let generation = connect_of(&tv.next()).expect("the next attempt");
        assert_eq!(links(&tv.succeed(generation)), [Link::Connected]);
    }

    /// "A TV that drops every connection at once": the pauses grow as for failed attempts, up
    /// to 30 s, and the entities are unavailable between the connections.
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
            [500, 1000, 2000, 4000, 8000, 16000, 30000, 30000, 30000]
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
        assert_eq!(tv.until_deadline(), Some(retry::INITIAL_DELAY));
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
        assert_eq!(tv.until_deadline(), Some(retry::INITIAL_DELAY));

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
        assert_eq!(tv.at(), MIN_GAP);
        assert!(connect_of(&effects).is_some());

        // Connecting: the attempt is completed; if it fails, the next follows at once.
        let mut tv = Tv::new(target());
        let generation = connect_of(&tv.wake()).expect("an attempt");
        assert_eq!(tv.on(Event::Configured(paired_again.clone())), []);
        tv.fail(generation, ErrorKind::Unreachable);
        assert_eq!(tv.until_deadline(), Some(MIN_GAP));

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
        assert_eq!(tv.until_deadline(), Some(retry::INITIAL_DELAY));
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
            assert_eq!(tv.until_deadline(), Some(retry::INITIAL_DELAY), "{kind:?}");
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
}
