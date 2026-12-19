//! The session core (design D1, D4 to D9): a state machine for one connection to a SHIELD's
//! remote service, without I/O and without a clock.
//!
//! The layer creates a [`ShieldMachine`] once TLS is up and calls [`ShieldMachine::handle`]
//! with what happened: [`Input::Tick`] right away (the machine then sends the greeting), the
//! bytes of every read, the caller's requests, a tick when [`ShieldMachine::deadline`] has
//! passed, and the end of the connection. The machine answers with [`Output`]s for the layer to
//! execute in order: writes, the access level once, events, the results of requests and the end
//! of the connection.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use std::collections::VecDeque;
use std::fmt;
use std::time::{Duration, Instant};

use prost::Message;
use tracing::{debug, warn};

use super::framing::{Decoder, Frame, encode};
use super::message;
use super::model::{Access, AccessLevel, AppList, Event, HostInfo, LaunchResult, Services};
use crate::proto::shield::{
    self, AppsCommand, AppsMessage, AuthCommand, AuthMessage, Envelope, HostInfoCommand,
    HostInfoMessage, PairingStatus, Service,
};
use crate::{Error, Identity, PairingFailure};

/// Limit for connecting, the TLS handshake and the answer to the greeting together.
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// Limit for each pairing step: the code shown after the request, the result after the code.
/// When it passes, the pairing has failed and the connection is closed.
pub const STEP_TIMEOUT: Duration = Duration::from_secs(10);
/// Limit for the answer to a host information, app list or launch request. When it passes,
/// "no answer" is reported and the connection stays.
pub const ANSWER_TIMEOUT: Duration = Duration::from_secs(10);
/// A round-trip message is sent this often once the SHIELD answered the greeting.
pub const ROUND_TRIP_INTERVAL: Duration = Duration::from_secs(5);
/// With nothing received for this long, the connection counts as lost.
pub const IDLE_TIMEOUT: Duration = Duration::from_secs(16);
/// The most apps kept from a list; the rest are cut, with a log line.
pub const MAX_APPS: usize = 1000;
/// Round-trip messages remembered for their round-trip time.
const ROUND_TRIPS_KEPT: usize = 4;

/// What the machine needs to know about the connection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Options {
    /// The client's name in the greeting, shown on the TV while pairing.
    pub client_name: String,
    /// Whether the connection presents a client identity. With one, the access level "none"
    /// means the SHIELD no longer knows it ([`Error::NotPaired`]), and unpair is allowed.
    pub has_identity: bool,
    /// Limit for the answer to the greeting, counted from the creation of the machine, which
    /// the layer does before it connects.
    pub timeout: Duration,
}

impl Options {
    /// Options for `client_name`, without an identity, with [`CONNECT_TIMEOUT`].
    #[must_use]
    pub fn new(client_name: impl Into<String>) -> Self {
        Self {
            client_name: client_name.into(),
            has_identity: false,
            timeout: CONNECT_TIMEOUT,
        }
    }
}

/// Identifies a request, to match its result.
pub type RequestId = u64;

/// A request of the caller.
#[derive(Clone, PartialEq, Eq)]
pub enum Request {
    /// Asks the SHIELD to show a pairing code on the TV. Answered with [`Reply::CodeShown`].
    RequestCode,
    /// Sends the code the user read, with the client identifier. Answered with
    /// [`Reply::Paired`].
    SendCode {
        /// Six digits, leading zeros included.
        code: String,
        /// The client installation's identifier ([`crate::new_client_id`]).
        client_id: String,
    },
    /// Asks for host information. Answered with [`Reply::HostInfo`].
    HostInfo,
    /// Asks for the installed apps. Answered with [`Reply::Apps`].
    Apps,
    /// Starts the app with this package. Answered with [`Reply::Launch`].
    Launch(String),
    /// Asks the SHIELD to forget the identity of this connection. Answered with
    /// [`Reply::Sent`]; the SHIELD does not answer.
    Unpair,
}

/// Never prints the code or the client identifier (design D10).
impl fmt::Debug for Request {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::RequestCode => f.write_str("RequestCode"),
            Self::SendCode { .. } => f.write_str("SendCode"),
            Self::HostInfo => f.write_str("HostInfo"),
            Self::Apps => f.write_str("Apps"),
            Self::Launch(package) => f.debug_tuple("Launch").field(package).finish(),
            Self::Unpair => f.write_str("Unpair"),
        }
    }
}

/// The answer to a request.
#[derive(Debug, Clone)]
pub enum Reply {
    /// The message was handed to the layer; the SHIELD does not answer it.
    Sent,
    /// The SHIELD shows a code on the TV.
    CodeShown,
    /// Paired: the identity the SHIELD issued. The connection is authorised.
    Paired(Identity),
    /// Host information.
    HostInfo(HostInfo),
    /// The installed apps.
    Apps(AppList),
    /// The result of a launch.
    Launch(LaunchResult),
}

/// What happened, as the layer tells the machine.
pub enum Input {
    /// The bytes of one read from the connection.
    Received(Vec<u8>),
    /// A request of the caller.
    Request(RequestId, Request),
    /// The [`ShieldMachine::deadline`] has passed, or the layer just wants the timers checked.
    Tick,
    /// The connection ended, with the error the layer saw.
    ConnectionEnded(Error),
}

/// Never prints what was received (design D10).
impl fmt::Debug for Input {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Received(bytes) => write!(f, "Received({} bytes)", bytes.len()),
            Self::Request(id, request) => {
                f.debug_tuple("Request").field(id).field(request).finish()
            }
            Self::Tick => f.write_str("Tick"),
            Self::ConnectionEnded(error) => f.debug_tuple("ConnectionEnded").field(error).finish(),
        }
    }
}

/// What the layer has to do, in the order returned.
pub enum Output {
    /// Writes these bytes with one write, and flushes them, before the next output.
    Send {
        /// The kind of message, for the log, for example `"launch"`. Log this and the length,
        /// never the bytes (design D10).
        kind: &'static str,
        /// The bytes of the write.
        bytes: Vec<u8>,
    },
    /// The SHIELD answered the greeting: the connection is established. Comes once.
    Ready(Access),
    /// Something the caller may want to know.
    Event(Event),
    /// The answer to a request.
    Result(RequestId, Result<Reply, Error>),
    /// Closes the connection; it has ended for this reason. Nothing follows it.
    Close(Error),
}

/// Never prints what is sent (design D10).
impl fmt::Debug for Output {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Send { kind, bytes } => write!(f, "Send({kind}, {} bytes)", bytes.len()),
            Self::Ready(access) => f.debug_tuple("Ready").field(access).finish(),
            Self::Event(event) => f.debug_tuple("Event").field(event).finish(),
            Self::Result(id, result) => f.debug_tuple("Result").field(id).field(result).finish(),
            Self::Close(reason) => f.debug_tuple("Close").field(reason).finish(),
        }
    }
}

#[derive(Debug)]
enum Phase {
    /// The greeting is not sent yet.
    New,
    /// The greeting is sent; waiting for the access level.
    Greeting,
    /// The SHIELD answered the greeting.
    Ready,
    /// The connection has ended for this reason.
    Ended(Error),
}

/// Where a pairing stands (design D5).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Pairing {
    /// No code is shown.
    Idle,
    /// A code was requested; waiting for "code shown" until the deadline.
    AwaitShown(RequestId, Instant),
    /// The SHIELD shows a code; waiting for the caller.
    Shown,
    /// The code was sent; waiting for the result until the deadline.
    AwaitResult(RequestId, Instant),
}

/// The state machine of one connection to a SHIELD.
#[derive(Debug)]
pub struct ShieldMachine {
    options: Options,
    phase: Phase,
    connect_deadline: Instant,
    decoder: Decoder,
    /// When bytes arrived last; the connection is lost [`IDLE_TIMEOUT`] after it.
    last_received: Instant,
    access: Access,
    /// When the next round-trip message is due.
    next_round_trip: Option<Instant>,
    /// Round-trip messages sent and not answered yet: timestamp and when it was sent.
    round_trips: VecDeque<(u64, Instant)>,
    /// The time of creation, and the wall clock at that time in milliseconds since 1970, for the
    /// timestamps of round-trip messages.
    created: Instant,
    created_unix_millis: u64,
    pairing: Pairing,
    host_info: Vec<(RequestId, Instant)>,
    apps: Vec<(RequestId, Instant)>,
    launch: Option<(RequestId, Instant)>,
}

impl ShieldMachine {
    /// A machine for a connection about to be made at `now`. `unix_millis` is the wall clock at
    /// `now` in milliseconds since 1970: round-trip messages carry the current time.
    #[must_use]
    pub fn new(options: Options, now: Instant, unix_millis: u64) -> Self {
        Self {
            connect_deadline: now + options.timeout,
            options,
            phase: Phase::New,
            decoder: Decoder::new(),
            last_received: now,
            access: Access {
                level: AccessLevel::None,
                device_name: String::new(),
                services: Services::empty(),
            },
            next_round_trip: None,
            round_trips: VecDeque::new(),
            created: now,
            created_unix_millis: unix_millis,
            pairing: Pairing::Idle,
            host_info: Vec::new(),
            apps: Vec::new(),
            launch: None,
        }
    }

    /// Handles one input at `now` and returns what to do, in order.
    ///
    /// The first call sends the greeting. Timers are checked first, with every input: a deadline
    /// that has passed acts before the input. After [`Output::Close`] every request is answered
    /// with the reason and everything else is ignored.
    pub fn handle(&mut self, input: Input, now: Instant) -> Vec<Output> {
        let mut out = Vec::new();
        if matches!(self.phase, Phase::New) {
            self.phase = Phase::Greeting;
            let hello = message::hello(&self.options.client_name, Services::CLIENT.bits());
            send(&mut out, "hello", &hello);
        }
        self.expire(now, &mut out);
        if let Phase::Ended(reason) = &self.phase {
            if let Input::Request(id, _) = input {
                out.push(Output::Result(id, Err(reason.clone())));
            }
            return out;
        }
        match input {
            Input::Received(bytes) => self.on_received(&bytes, now, &mut out),
            Input::Request(id, request) => self.on_request(id, request, now, &mut out),
            Input::Tick => {}
            Input::ConnectionEnded(error) => {
                let reason = match self.phase {
                    Phase::Ready => Error::Lost(Box::new(error)),
                    _ => error,
                };
                self.end(reason, &mut out);
            }
        }
        out
    }

    /// When the machine wants the next [`Input::Tick`]. `None` once the connection has ended.
    #[must_use]
    pub fn deadline(&self) -> Option<Instant> {
        let mut deadlines: Vec<Instant> = Vec::new();
        match self.phase {
            Phase::Ended(_) => return None,
            Phase::New | Phase::Greeting => deadlines.push(self.connect_deadline),
            Phase::Ready => {
                deadlines.push(self.last_received + IDLE_TIMEOUT);
                deadlines.extend(self.next_round_trip);
            }
        }
        if let Pairing::AwaitShown(_, deadline) | Pairing::AwaitResult(_, deadline) = self.pairing {
            deadlines.push(deadline);
        }
        deadlines.extend(self.host_info.iter().map(|(_, deadline)| *deadline));
        deadlines.extend(self.apps.iter().map(|(_, deadline)| *deadline));
        deadlines.extend(self.launch.map(|(_, deadline)| deadline));
        deadlines.extend(self.decoder.deadline());
        deadlines.into_iter().min()
    }

    /// The SHIELD's answer to the greeting so far, with the access level of the connection now:
    /// full after a successful pairing.
    #[must_use]
    pub fn access(&self) -> &Access {
        &self.access
    }

    /// Whether the connection has ended.
    #[must_use]
    pub fn has_ended(&self) -> bool {
        matches!(self.phase, Phase::Ended(_))
    }

    /// Acts on every deadline that has passed.
    fn expire(&mut self, now: Instant, out: &mut Vec<Output>) {
        match self.phase {
            Phase::Ended(_) | Phase::New => return,
            Phase::Greeting if now >= self.connect_deadline => {
                let reason = Error::Timeout(self.options.timeout, "waiting for the access level");
                self.end(reason, out);
                return;
            }
            Phase::Ready if now >= self.last_received + IDLE_TIMEOUT => {
                self.end(Error::Idle(IDLE_TIMEOUT), out);
                return;
            }
            Phase::Greeting | Phase::Ready => {}
        }
        if let Pairing::AwaitShown(id, deadline) | Pairing::AwaitResult(id, deadline) = self.pairing
            && now >= deadline
        {
            self.pairing = Pairing::Idle;
            let failure = Error::Pairing(PairingFailure::NoAnswer(STEP_TIMEOUT));
            out.push(Output::Result(id, Err(failure.clone())));
            self.end(failure, out);
            return;
        }
        expire_waiters(
            &mut self.host_info,
            now,
            "the host information request",
            out,
        );
        expire_waiters(&mut self.apps, now, "the app list request", out);
        if let Some((id, deadline)) = self.launch
            && now >= deadline
        {
            self.launch = None;
            out.push(Output::Result(
                id,
                Err(Error::NoAnswer(ANSWER_TIMEOUT, "the launch")),
            ));
        }
        match self.decoder.poll(now) {
            Ok(frames) => {
                for frame in frames {
                    self.on_frame(frame, now, out);
                    if self.has_ended() {
                        return;
                    }
                }
            }
            Err(error) => {
                self.end(error, out);
                return;
            }
        }
        if let Some(due) = self.next_round_trip
            && now >= due
        {
            let timestamp = self.created_unix_millis
                + u64::try_from(now.duration_since(self.created).as_millis()).unwrap_or(u64::MAX);
            send(out, "round_trip", &message::round_trip(timestamp));
            if self.round_trips.len() == ROUND_TRIPS_KEPT {
                self.round_trips.pop_front();
            }
            self.round_trips.push_back((timestamp, now));
            self.next_round_trip = Some(now + ROUND_TRIP_INTERVAL);
        }
    }

    /// Ends the connection: answers every waiting request with the reason and closes.
    fn end(&mut self, reason: Error, out: &mut Vec<Output>) {
        if let Pairing::AwaitShown(id, _) | Pairing::AwaitResult(id, _) = self.pairing {
            out.push(Output::Result(id, Err(reason.clone())));
        }
        self.pairing = Pairing::Idle;
        for (id, _) in self.host_info.drain(..).chain(self.apps.drain(..)) {
            out.push(Output::Result(id, Err(reason.clone())));
        }
        if let Some((id, _)) = self.launch.take() {
            out.push(Output::Result(id, Err(reason.clone())));
        }
        self.next_round_trip = None;
        out.push(Output::Close(reason.clone()));
        self.phase = Phase::Ended(reason);
    }

    fn on_received(&mut self, bytes: &[u8], now: Instant, out: &mut Vec<Output>) {
        if bytes.is_empty() {
            return;
        }
        self.last_received = now;
        match self.decoder.push(bytes, now) {
            Ok(frames) => {
                for frame in frames {
                    self.on_frame(frame, now, out);
                    if self.has_ended() {
                        return;
                    }
                }
            }
            Err(error) => self.end(error, out),
        }
    }

    /// One complete message from the SHIELD.
    fn on_frame(&mut self, frame: Frame, now: Instant, out: &mut Vec<Output>) {
        let Ok(envelope) = Envelope::decode(frame.bytes.as_slice()) else {
            debug!(
                bytes = frame.bytes.len(),
                "a message that does not decode, ignored"
            );
            return;
        };
        if message::is_round_trip(&envelope) {
            self.on_round_trip(envelope.timestamp, now, out);
            return;
        }
        let service = message::service_of(&envelope);
        match Service::try_from(service) {
            Ok(Service::Auth) => self.on_auth(&envelope.payload, now, out),
            Ok(Service::HostInfo) => self.on_host_info(&envelope.payload, out),
            Ok(Service::Apps) => self.on_apps(&envelope.payload, frame.announced, out),
            _ => debug!(
                service,
                bytes = envelope.payload.len(),
                "a message of a service the client does not use, ignored"
            ),
        }
    }

    fn on_round_trip(&mut self, timestamp: u64, now: Instant, out: &mut Vec<Output>) {
        match self
            .round_trips
            .iter()
            .position(|(sent, _)| *sent == timestamp)
        {
            Some(index) => {
                let (_, sent_at) = self.round_trips.remove(index).unwrap_or((timestamp, now));
                out.push(Output::Event(Event::RoundTrip(now.duration_since(sent_at))));
            }
            None => debug!("a round-trip message the client did not send, ignored"),
        }
    }

    fn on_auth(&mut self, payload: &[u8], now: Instant, out: &mut Vec<Output>) {
        let Ok(message) = AuthMessage::decode(payload) else {
            debug!(
                bytes = payload.len(),
                "an access message that does not decode, ignored"
            );
            return;
        };
        match AuthCommand::try_from(message.command) {
            Ok(AuthCommand::AccessLevel) => self.on_access_level(&message.body, now, out),
            Ok(AuthCommand::CodeShown) => {
                if let Pairing::AwaitShown(id, _) = self.pairing {
                    self.pairing = Pairing::Shown;
                    out.push(Output::Result(id, Ok(Reply::CodeShown)));
                } else {
                    debug!("\"code shown\" without a code request, ignored");
                }
            }
            Ok(AuthCommand::PairingResult) => self.on_pairing_result(&message.body, out),
            _ => debug!(
                command = message.command,
                bytes = message.body.len(),
                "an access message the client does not use, ignored"
            ),
        }
    }

    fn on_access_level(&mut self, body: &[u8], now: Instant, out: &mut Vec<Output>) {
        let Ok(level) = shield::AccessLevel::decode(body) else {
            debug!(
                bytes = body.len(),
                "an access level that does not decode, ignored"
            );
            return;
        };
        self.access = Access {
            level: AccessLevel::from(level.level),
            device_name: level.device_name,
            services: Services::from_bits(level.capabilities),
        };
        if !matches!(self.phase, Phase::Greeting) {
            out.push(Output::Event(Event::AccessLevel(self.access.clone())));
            return;
        }
        if self.options.has_identity && self.access.level == AccessLevel::None {
            self.end(Error::NotPaired, out);
            return;
        }
        debug!(
            level = %self.access.level,
            services = %self.access.services,
            "the SHIELD answered the greeting"
        );
        self.phase = Phase::Ready;
        self.next_round_trip = Some(now + ROUND_TRIP_INTERVAL);
        out.push(Output::Ready(self.access.clone()));
    }

    fn on_pairing_result(&mut self, body: &[u8], out: &mut Vec<Output>) {
        // Holds the identity: never logged (design D10).
        let Ok(result) = shield::PairingResult::decode(body) else {
            debug!(
                bytes = body.len(),
                "a pairing result that does not decode, ignored"
            );
            return;
        };
        let waiting = match self.pairing {
            Pairing::AwaitShown(id, _) | Pairing::AwaitResult(id, _) => Some(id),
            Pairing::Idle | Pairing::Shown => None,
        };
        let shown = self.pairing == Pairing::Shown;
        self.pairing = Pairing::Idle;
        let failure = match PairingStatus::try_from(result.result) {
            Ok(PairingStatus::Paired) => {
                // The SHIELD authorised this connection.
                self.access.level = AccessLevel::Full;
                out.push(Output::Event(Event::AccessLevel(self.access.clone())));
                let identity = Identity::from_der(result.private_key, result.certificate)
                    .map_err(|e| Error::Protocol(format!("the issued identity: {e}")));
                match waiting {
                    Some(id) => out.push(Output::Result(id, identity.map(Reply::Paired))),
                    None => debug!("a pairing result nobody waits for, ignored"),
                }
                return;
            }
            Ok(PairingStatus::WrongCode) => PairingFailure::WrongCode,
            Ok(PairingStatus::Expired) => PairingFailure::Expired,
            Ok(PairingStatus::Replaced) => PairingFailure::Replaced,
            Ok(PairingStatus::IdentityFailed) => PairingFailure::IdentityNotCreated(result.message),
            _ => PairingFailure::Failed(result.result, result.message),
        };
        debug!(result = result.result, "pairing failed");
        match waiting {
            Some(id) => out.push(Output::Result(id, Err(Error::Pairing(failure)))),
            None if shown => out.push(Output::Event(Event::PairingEnded(failure))),
            None => debug!("a pairing result without a code, ignored"),
        }
    }

    fn on_host_info(&mut self, payload: &[u8], out: &mut Vec<Output>) {
        let info = HostInfoMessage::decode(payload)
            .ok()
            .filter(|m| m.command == HostInfoCommand::HostInfo as i32)
            .and_then(|m| shield::HostInfo::decode(m.body.as_slice()).ok());
        let Some(info) = info else {
            debug!(
                bytes = payload.len(),
                "a host information message not used, ignored"
            );
            return;
        };
        if self.host_info.is_empty() {
            debug!("host information nobody waits for, ignored");
        }
        let info = HostInfo::from(info);
        for (id, _) in self.host_info.drain(..) {
            out.push(Output::Result(id, Ok(Reply::HostInfo(info.clone()))));
        }
    }

    fn on_apps(&mut self, payload: &[u8], announced: bool, out: &mut Vec<Output>) {
        let Ok(message) = AppsMessage::decode(payload) else {
            debug!(
                bytes = payload.len(),
                "an apps message that does not decode, ignored"
            );
            return;
        };
        let body = message.body.as_slice();
        let undecodable = || {
            debug!(
                command = message.command,
                bytes = body.len(),
                "an apps message whose body does not decode, ignored"
            );
        };
        match AppsCommand::try_from(message.command) {
            Ok(AppsCommand::List) => {
                let Ok(list) = shield::AppList::decode(body) else {
                    return undecodable();
                };
                if self.apps.is_empty() {
                    debug!("an app list nobody waits for, ignored");
                    return;
                }
                let list = app_list(list, announced);
                for (id, _) in self.apps.drain(..) {
                    out.push(Output::Result(id, Ok(Reply::Apps(list.clone()))));
                }
            }
            Ok(AppsCommand::LaunchResult) => {
                let Ok(result) = shield::LaunchResult::decode(body) else {
                    return undecodable();
                };
                match self.launch.take() {
                    Some((id, _)) => out.push(Output::Result(
                        id,
                        Ok(Reply::Launch(LaunchResult::from(result.result))),
                    )),
                    None => debug!(
                        result = result.result,
                        "a launch result nobody waits for, dropped"
                    ),
                }
            }
            Ok(
                command @ (AppsCommand::AppAdded
                | AppsCommand::AppUpdated
                | AppsCommand::AppRemoved),
            ) => {
                let Ok(app) = shield::App::decode(body) else {
                    return undecodable();
                };
                let event = match command {
                    AppsCommand::AppAdded => Event::AppAdded(app.into()),
                    AppsCommand::AppUpdated => Event::AppUpdated(app.into()),
                    _ => Event::AppRemoved(app.package),
                };
                out.push(Output::Event(event));
            }
            _ => debug!(
                command = message.command,
                bytes = body.len(),
                "an apps message the client does not use, ignored"
            ),
        }
    }

    fn on_request(&mut self, id: RequestId, request: Request, now: Instant, out: &mut Vec<Output>) {
        if !matches!(self.phase, Phase::Ready) {
            out.push(Output::Result(id, Err(Error::NotAuthorized)));
            return;
        }
        let refused =
            |out: &mut Vec<Output>, error: Error| out.push(Output::Result(id, Err(error)));
        match request {
            Request::RequestCode => {
                if self.pairing_step_waits() {
                    return refused(out, Error::Busy("a pairing step waits for its answer"));
                }
                send(out, "code_request", &message::code_request());
                self.pairing = Pairing::AwaitShown(id, now + STEP_TIMEOUT);
            }
            Request::SendCode { code, client_id } => {
                if code.len() != 6 || !code.bytes().all(|b| b.is_ascii_digit()) {
                    return refused(out, Error::InvalidRequest("the code is not six digits"));
                }
                if client_id.is_empty() {
                    return refused(out, Error::InvalidRequest("the client identifier is empty"));
                }
                match self.pairing {
                    Pairing::Shown => {}
                    Pairing::Idle => {
                        return refused(
                            out,
                            Error::InvalidRequest("no code is shown; request one first"),
                        );
                    }
                    Pairing::AwaitShown(..) | Pairing::AwaitResult(..) => {
                        return refused(out, Error::Busy("a pairing step waits for its answer"));
                    }
                }
                send(out, "code", &message::code(&code, &client_id));
                self.pairing = Pairing::AwaitResult(id, now + STEP_TIMEOUT);
            }
            Request::HostInfo => {
                if !self.access.services.contains(Services::HOST_INFO) {
                    return refused(out, Error::ServiceNotOffered("host information"));
                }
                if self.host_info.is_empty() {
                    send(out, "host_info_request", &message::host_info_request());
                }
                self.host_info.push((id, now + ANSWER_TIMEOUT));
            }
            Request::Apps => {
                if let Err(error) = self.apps_allowed() {
                    return refused(out, error);
                }
                if self.apps.is_empty() {
                    send(out, "app_list_request", &message::app_list_request());
                }
                self.apps.push((id, now + ANSWER_TIMEOUT));
            }
            Request::Launch(package) => {
                if let Err(error) = self.apps_allowed() {
                    return refused(out, error);
                }
                if package.is_empty() {
                    return refused(out, Error::InvalidRequest("the package is empty"));
                }
                if self.launch.is_some() {
                    return refused(out, Error::Busy("a launch waits for its answer"));
                }
                send(out, "launch", &message::launch(&package));
                self.launch = Some((id, now + ANSWER_TIMEOUT));
            }
            Request::Unpair => {
                if !self.options.has_identity {
                    return refused(out, Error::NoIdentity);
                }
                send(out, "unpair", &message::unpair());
                out.push(Output::Result(id, Ok(Reply::Sent)));
            }
        }
    }

    fn pairing_step_waits(&self) -> bool {
        matches!(
            self.pairing,
            Pairing::AwaitShown(..) | Pairing::AwaitResult(..)
        )
    }

    /// Whether a request of the apps service may be sent (design D4).
    fn apps_allowed(&self) -> Result<(), Error> {
        if !self.access.is_authorised() {
            return Err(Error::NotAuthorized);
        }
        if !self.access.services.contains(Services::APPS) {
            return Err(Error::ServiceNotOffered("apps"));
        }
        Ok(())
    }
}

/// Adds the writes of `envelope` to the outputs.
fn send(out: &mut Vec<Output>, kind: &'static str, envelope: &Envelope) {
    for bytes in encode(envelope) {
        out.push(Output::Send { kind, bytes });
    }
}

/// Answers the waiters whose deadline has passed with "no answer".
fn expire_waiters(
    waiters: &mut Vec<(RequestId, Instant)>,
    now: Instant,
    what: &'static str,
    out: &mut Vec<Output>,
) {
    waiters.retain(|&(id, deadline)| {
        let expired = now >= deadline;
        if expired {
            out.push(Output::Result(
                id,
                Err(Error::NoAnswer(ANSWER_TIMEOUT, what)),
            ));
        }
        !expired
    });
}

/// The list as the caller gets it: each package once, the first entry kept, at most
/// [`MAX_APPS`] (design D6).
fn app_list(list: shield::AppList, announced: bool) -> AppList {
    let received = list.apps.len();
    let mut seen = std::collections::HashSet::new();
    let mut apps: Vec<_> = list
        .apps
        .into_iter()
        .filter(|app| seen.insert(app.package.clone()))
        .map(super::model::App::from)
        .collect();
    if apps.len() > MAX_APPS {
        warn!(
            apps = apps.len(),
            kept = MAX_APPS,
            "the SHIELD listed more apps than are kept; the rest are cut"
        );
        apps.truncate(MAX_APPS);
    }
    AppList {
        apps,
        received,
        announced,
    }
}
