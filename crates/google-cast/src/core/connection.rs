//! The machine of one Cast connection: its start, the virtual connections, the heartbeat, the
//! app it follows, the requests and its end (design D2, D6, D7, D10, D12).
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use std::fmt;
use std::time::{Duration, Instant};

use bytes::Bytes;
use serde_json::{Value, json};
use tracing::{debug, trace, warn};

use super::follow::{AUDIBLE_DELAY, Follow, Join, Target};
use super::requests::{Owner, Pending, RequestId, Requests};
use crate::message::{self, Inbound};
use crate::status::{MediaStatus, PlayerState, ReceiverStatus};
use crate::{
    COMMAND_QUEUE, CONNECT_TIMEOUT, Error, MEDIA_INTERVAL, NS_CONNECTION, NS_HEARTBEAT, NS_MEDIA,
    NS_RECEIVER, PING_INTERVAL, PONG_TIMEOUT, RECEIVER, REQUEST_TIMEOUT, framing,
};

/// The message types the machine sends and reads.
const CONNECT: &str = "CONNECT";
const CLOSE: &str = "CLOSE";
const PING: &str = "PING";
const PONG: &str = "PONG";
const GET_STATUS: &str = "GET_STATUS";
const SET_VOLUME: &str = "SET_VOLUME";
const SEEK: &str = "SEEK";
const RECEIVER_STATUS: &str = "RECEIVER_STATUS";
const MEDIA_STATUS: &str = "MEDIA_STATUS";

/// What the caller asks of the receiver (design D10).
#[derive(Debug, Clone, PartialEq)]
pub enum Request {
    /// Seek the followed app to a position, in seconds. Fails with [`Error::NoMediaSession`]
    /// when the app reported no media session, and with [`Error::InvalidRequest`] when the
    /// position is negative or not finite; nothing is sent then.
    Seek(f64),
    /// Set the volume of the receiver to a level from 0 to 1 of the full range; a level outside
    /// is limited to it. A level that is not finite fails with [`Error::InvalidRequest`].
    SetVolume(f64),
    /// Mute or unmute the receiver.
    SetMuted(bool),
    /// Ask the receiver for its status again, and the followed app for its media status. The
    /// reply comes with the receiver's answer.
    Refresh,
}

/// What happened, for [`Machine::handle`].
pub enum Input {
    /// The TLS connection is up: the machine starts the Cast connection.
    Connected,
    /// A frame was received: the body of one message, without its length prefix.
    Frame(Bytes),
    /// The caller asks for something; the reply names the same [`RequestId`].
    Request(RequestId, Request),
    /// The deadline passed, or nothing else happened; the machine looks at the time.
    Tick,
    /// The caller closes the connection.
    Close,
    /// The stream ended or failed with this error, as the layer saw it.
    Ended(Error),
}

/// What the layer has to do, in the order returned.
#[expect(
    clippy::large_enum_variant,
    reason = "a few outputs per input, consumed at once; a state is rare and boxing it buys nothing"
)]
pub enum Output {
    /// Write this frame: an encoded message with its length prefix. Log its size, never its
    /// content (design D14).
    Send(Bytes),
    /// The receiver or the media status changed; this is the whole state now.
    State(CastState),
    /// The receiver sent its first status: the connection is established. Once.
    Ready,
    /// The answer to a request of the caller.
    Reply(RequestId, Result<(), Error>),
    /// Close the connection; it ended for this reason. Nothing follows.
    End(Error),
}

/// Never prints a frame (design D14).
impl fmt::Debug for Input {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Connected => f.write_str("Connected"),
            Self::Frame(frame) => write!(f, "Frame({} bytes)", frame.len()),
            Self::Request(id, request) => {
                f.debug_tuple("Request").field(id).field(request).finish()
            }
            Self::Tick => f.write_str("Tick"),
            Self::Close => f.write_str("Close"),
            Self::Ended(error) => f.debug_tuple("Ended").field(error).finish(),
        }
    }
}

/// Never prints a frame (design D14).
impl fmt::Debug for Output {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Send(frame) => write!(f, "Send({} bytes)", frame.len()),
            Self::State(state) => f.debug_tuple("State").field(state).finish(),
            Self::Ready => f.write_str("Ready"),
            Self::Reply(id, result) => f.debug_tuple("Reply").field(id).field(result).finish(),
            Self::End(reason) => f.debug_tuple("End").field(reason).finish(),
        }
    }
}

/// How the machine connects.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Options {
    /// The user agent the CONNECT messages name. Default `integration-androidtv`. A user agent
    /// that makes a CONNECT larger than [`crate::MAX_FRAME`] ends the connection with
    /// [`Error::FrameSize`].
    pub user_agent: String,
    /// How long the connection may take until the first receiver status, counted from
    /// [`Machine::new`]: TCP, TLS and the answer. Default [`CONNECT_TIMEOUT`].
    pub connect_timeout: Duration,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            user_agent: "integration-androidtv".to_owned(),
            connect_timeout: CONNECT_TIMEOUT,
        }
    }
}

/// What the receiver reports: its own status and the media status of the followed app.
///
/// Each value is complete: the media status is merged in the machine (design D8), so a snapshot
/// can replace the one before.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct CastState {
    /// The last receiver status; `None` until the first one.
    pub receiver: Option<ReceiverStatus>,
    /// The media status of the followed app; `None` while no app with media is followed, or the
    /// app has not answered yet.
    pub media: Option<Media>,
}

/// The media status of the followed app, with where and when it was taken (design D7).
#[derive(Debug, Clone, PartialEq)]
pub struct Media {
    /// The transport of the app it came from.
    pub transport: String,
    /// The session of the app it came from; a new session starts a new status.
    pub session: String,
    /// The time its position was valid: when the last message was taken that had a position, or that
    /// changed whether and how fast the player plays.
    pub taken: Instant,
    /// The status, merged from the messages of this session.
    pub status: MediaStatus,
}

/// Where the connection is.
#[derive(Debug, Clone)]
enum Phase {
    /// Waiting for [`Input::Connected`].
    Opening,
    /// Connected; waiting for the first receiver status.
    Connecting,
    /// The receiver sent its status.
    Ready,
    /// The connection ended for this reason.
    Ended(Error),
}

/// What one call of [`Machine::handle`] produced, put in the order of [`Output`] at the end.
#[derive(Default)]
struct Step {
    sends: Vec<Bytes>,
    changed: bool,
    ready: bool,
    replies: Vec<(RequestId, Result<(), Error>)>,
    end: Option<Error>,
    /// A message that could not be encoded; the connection ends with it.
    failed: Option<Error>,
}

/// The state machine of one Cast connection.
///
/// # How the layer drives it
///
/// - Create the machine with the time **before** opening the TCP connection: the connect limit
///   ([`Options::connect_timeout`]) covers TCP, TLS and the first receiver status, and
///   [`Machine::deadline`] returns it from the start.
/// - Hand every input to [`Machine::handle`] with the current time: [`Input::Connected`] once
///   TLS is up, each received frame, each request of the caller with its number, an
///   [`Input::Tick`] when the deadline passed, [`Input::Close`] when the caller closes, and
///   [`Input::Ended`] with the error the layer saw when the stream ends or fails.
/// - Execute the outputs in order: [`Output::Send`] frames first, then the state, `Ready`, the
///   replies, and at last [`Output::End`]. A reply follows the messages it depends on.
/// - Read the next request of the caller only while [`Machine::pending_requests`] is below
///   [`COMMAND_QUEUE`], so the caller waits; a request beyond fails with
///   [`Error::InvalidRequest`].
///
/// # Timing
///
/// - The connect limit holds until the first receiver status: without one in time the end is
///   [`Error::ConnectTimeout`].
/// - A PING goes out [`PING_INTERVAL`] after the last one. Once ready, the connection ends with
///   [`Error::NoHeartbeat`] when no PONG came for [`PONG_TIMEOUT`], counted from
///   [`Input::Connected`] until the first PONG.
/// - While the player of the followed app has media ([`MediaStatus::is_active`]), the app is asked for
///   its media status [`MEDIA_INTERVAL`] after its last one and after the last time it was asked. An
///   answer without a media session ends the media.
/// - A request fails with [`Error::Timeout`] after [`REQUEST_TIMEOUT`]; the connection stays.
///
/// # End reasons
///
/// [`Input::Ended`] before the connection is ready ends with the error as it is; after, with
/// [`Error::after_ready`] of it. [`Input::Close`] sends CLOSE to every open virtual connection,
/// in the order they were opened, and ends with [`Error::Closed`]. Every pending request fails
/// with the end reason, and so does every request after the end; nothing else is answered then.
#[derive(Debug)]
pub struct Machine {
    user_agent: String,
    connect_timeout: Duration,
    connect_deadline: Instant,
    phase: Phase,
    /// The open virtual connections, in the order they were opened.
    channels: Vec<String>,
    requests: Requests,
    follow: Option<Follow>,
    /// The epoch of the last app followed.
    epoch: u64,
    last_ping: Instant,
    last_pong: Instant,
    /// When the last media status was taken, or an app was asked for it.
    media_seen: Instant,
    state: CastState,
}

impl Machine {
    /// A machine for a connection that is about to be opened at `now`.
    #[must_use]
    pub fn new(options: Options, now: Instant) -> Self {
        Self {
            user_agent: options.user_agent,
            connect_timeout: options.connect_timeout,
            connect_deadline: now + options.connect_timeout,
            phase: Phase::Opening,
            channels: Vec::new(),
            requests: Requests::new(),
            follow: None,
            epoch: 0,
            last_ping: now,
            last_pong: now,
            media_seen: now,
            state: CastState::default(),
        }
    }

    /// Handles one input at `now` and returns what to do, in order.
    ///
    /// The time is looked at first: a deadline that passed acts before the input.
    pub fn handle(&mut self, input: Input, now: Instant) -> Vec<Output> {
        if let Phase::Ended(reason) = &self.phase {
            return match input {
                Input::Request(id, _) => vec![Output::Reply(id, Err(reason.clone()))],
                _ => Vec::new(),
            };
        }
        let mut step = Step::default();
        self.expire(now, &mut step);
        if let Phase::Ended(reason) = &self.phase {
            if let Input::Request(id, _) = input {
                step.replies.push((id, Err(reason.clone())));
            }
        } else {
            match input {
                Input::Connected => self.on_connected(now, &mut step),
                Input::Frame(frame) => self.on_frame(&frame, now, &mut step),
                Input::Request(id, request) => self.on_request(id, request, now, &mut step),
                Input::Tick => {}
                Input::Close => self.on_close(&mut step),
                Input::Ended(error) => {
                    let reason = if matches!(self.phase, Phase::Ready) {
                        error.after_ready()
                    } else {
                        error
                    };
                    self.end(reason, &mut step);
                }
            }
        }
        if let Some(error) = step.failed.take()
            && !matches!(self.phase, Phase::Ended(_))
        {
            self.end(error, &mut step);
        }
        self.outputs(step)
    }

    /// When the machine wants the next [`Input::Tick`]: the earliest of the connect limit
    /// (until ready), the next PING, the PONG limit (once ready), each pending request, a delayed
    /// join and the next question for the media status. `None` once the connection has ended.
    #[must_use]
    pub fn deadline(&self) -> Option<Instant> {
        let mut deadline = match self.phase {
            Phase::Ended(_) => return None,
            Phase::Opening => return Some(self.connect_deadline),
            Phase::Connecting => self.connect_deadline,
            Phase::Ready => self.last_pong + PONG_TIMEOUT,
        };
        deadline = deadline.min(self.last_ping + PING_INTERVAL);
        if let Some(request) = self.requests.deadline() {
            deadline = deadline.min(request);
        }
        if let Some(join) = self.follow.as_ref().and_then(Follow::due) {
            deadline = deadline.min(join);
        }
        if let Some(ask) = self.media_due() {
            deadline = deadline.min(ask);
        }
        Some(deadline)
    }

    /// When the followed app is asked for its media status again: while its player has media and no
    /// answer is awaited.
    fn media_due(&self) -> Option<Instant> {
        let joined = matches!(self.follow.as_ref()?.join, Join::Open);
        let media = self.state.media.as_ref()?;
        let asks = joined && media.status.is_active() && !self.requests.has(Owner::Media);
        asks.then(|| self.media_seen + MEDIA_INTERVAL)
    }

    /// The receiver and media status as known now.
    #[must_use]
    pub fn state(&self) -> &CastState {
        &self.state
    }

    /// Whether the receiver sent its first status and the connection has not ended.
    #[must_use]
    pub fn is_ready(&self) -> bool {
        matches!(self.phase, Phase::Ready)
    }

    /// Whether the connection has ended ([`Output::End`] was returned).
    #[must_use]
    pub fn has_ended(&self) -> bool {
        matches!(self.phase, Phase::Ended(_))
    }

    /// How many requests of the caller wait for an answer; at most [`COMMAND_QUEUE`].
    #[must_use]
    pub fn pending_requests(&self) -> usize {
        self.requests.callers()
    }

    fn outputs(&self, step: Step) -> Vec<Output> {
        let mut out: Vec<Output> = step.sends.into_iter().map(Output::Send).collect();
        if step.changed {
            out.push(Output::State(self.state.clone()));
        }
        if step.ready {
            out.push(Output::Ready);
        }
        out.extend(
            step.replies
                .into_iter()
                .map(|(id, result)| Output::Reply(id, result)),
        );
        if let Some(reason) = step.end {
            out.push(Output::End(reason));
        }
        out
    }

    /// Acts on the time: the connect and PONG limits, the requests without an answer, the next
    /// PING, a delayed join and the next question for the media status.
    fn expire(&mut self, now: Instant, step: &mut Step) {
        match self.phase {
            Phase::Opening | Phase::Connecting if now >= self.connect_deadline => {
                self.end(Error::ConnectTimeout(self.connect_timeout), step);
                return;
            }
            Phase::Ready if now >= self.last_pong + PONG_TIMEOUT => {
                self.end(Error::NoHeartbeat(PONG_TIMEOUT), step);
                return;
            }
            Phase::Opening | Phase::Ended(_) => return,
            Phase::Connecting | Phase::Ready => {}
        }
        for pending in self.requests.expire(now) {
            match pending.owner {
                Owner::Caller(id) => {
                    debug!(
                        request_id = pending.id,
                        "a Cast request was not answered in time"
                    );
                    step.replies
                        .push((id, Err(Error::Timeout(REQUEST_TIMEOUT))));
                }
                Owner::Receiver => {
                    debug!(
                        request_id = pending.id,
                        "the receiver did not answer GET_STATUS"
                    );
                }
                Owner::Media => self.give_up_join(&pending),
            }
        }
        if now >= self.last_ping + PING_INTERVAL {
            self.ping(now, step);
        }
        if self
            .follow
            .as_ref()
            .and_then(Follow::due)
            .is_some_and(|at| now >= at)
        {
            self.join(now, step);
        }
        if self.media_due().is_some_and(|at| now >= at) {
            self.request_media_status(now, step);
        }
    }

    fn on_connected(&mut self, now: Instant, step: &mut Step) {
        if !matches!(self.phase, Phase::Opening) {
            debug!("a second Connected is ignored");
            return;
        }
        self.phase = Phase::Connecting;
        self.last_pong = now;
        self.request_receiver_status(Owner::Receiver, now, step);
        self.ping(now, step);
    }

    fn on_frame(&mut self, frame: &[u8], now: Instant, step: &mut Step) {
        if matches!(self.phase, Phase::Opening) {
            debug!("a frame before the connection is ignored");
            return;
        }
        let inbound = match message::read(frame) {
            Ok(inbound) => inbound,
            Err(ignored) => {
                debug!(reason = %ignored, size = frame.len(), "a Cast message is ignored");
                return;
            }
        };
        if inbound.namespace == NS_HEARTBEAT {
            trace!(kind = %inbound.kind, "heartbeat received");
        } else {
            debug!(
                namespace = %inbound.namespace,
                kind = %inbound.kind,
                request_id = inbound.request_id,
                size = frame.len(),
                "Cast message received"
            );
        }
        match inbound.namespace.as_str() {
            NS_HEARTBEAT => match inbound.kind.as_str() {
                PING => self.send(RECEIVER, NS_HEARTBEAT, &json!({"type": PONG}), step),
                PONG => self.last_pong = now,
                _ => debug!(kind = %inbound.kind, "a heartbeat message is ignored"),
            },
            NS_CONNECTION if inbound.kind == CLOSE => {
                self.on_remote_close(&inbound.source, now, step)
            }
            NS_RECEIVER => self.on_answerable(&inbound, NS_RECEIVER, RECEIVER_STATUS, now, step),
            NS_MEDIA => self.on_answerable(&inbound, NS_MEDIA, MEDIA_STATUS, now, step),
            _ => {
                debug!(namespace = %inbound.namespace, kind = %inbound.kind, "a Cast message is ignored")
            }
        }
    }

    /// A message on a namespace with requests: the answer to a request, a status, or both.
    fn on_answerable(
        &mut self,
        inbound: &Inbound,
        namespace: &'static str,
        status_kind: &str,
        now: Instant,
        step: &mut Step,
    ) {
        let is_status = inbound.kind == status_kind;
        let answered = match inbound.request_id {
            0 => None,
            id => self.requests.answer(id, namespace),
        };
        if let Some(pending) = &answered {
            let result = if is_status {
                Ok(())
            } else {
                let reason = inbound.payload.get("reason").and_then(Value::as_str);
                Err(Error::refused(&inbound.kind, reason))
            };
            match (pending.owner, result) {
                (Owner::Caller(id), result) => step.replies.push((id, result)),
                (Owner::Receiver | Owner::Media, Ok(())) => {}
                (Owner::Receiver, Err(_)) => {
                    debug!(kind = %inbound.kind, "the receiver refused GET_STATUS");
                }
                (Owner::Media, Err(_)) => self.give_up_join(pending),
            }
        }
        if !is_status {
            if answered.is_none() {
                debug!(kind = %inbound.kind, "a Cast message is ignored");
            }
            return;
        }
        if namespace == NS_RECEIVER {
            if inbound.source == RECEIVER {
                self.on_receiver_status(ReceiverStatus::parse(&inbound.payload), now, step);
            } else {
                debug!("a receiver status not from the receiver is dropped");
            }
        } else {
            let answered = answered.map(|p| (p.epoch, p.owner == Owner::Media));
            self.on_media_status(inbound, answered, now, step);
        }
    }

    /// The receiver status: stored, the connection ready, and the app followed (design D6).
    fn on_receiver_status(&mut self, status: ReceiverStatus, now: Instant, step: &mut Step) {
        let target = Target::of(&status);
        if self.state.receiver.as_ref() != Some(&status) {
            self.state.receiver = Some(status);
            step.changed = true;
        }
        if matches!(self.phase, Phase::Connecting) {
            self.phase = Phase::Ready;
            step.ready = true;
        }
        if let (Some(follow), Some(target)) = (&self.follow, &target)
            && follow.transport == target.transport
            && follow.session == target.session
        {
            return;
        }
        self.unfollow(step);
        let Some(target) = target else {
            return;
        };
        self.epoch += 1;
        let open = self.channels.contains(&target.transport);
        let delayed = target.delays_join(open);
        self.follow = Some(Follow {
            transport: target.transport,
            session: target.session,
            epoch: self.epoch,
            join: Join::Delayed(now + AUDIBLE_DELAY),
        });
        if delayed {
            debug!("the join of Audible waits a second");
        } else {
            self.join(now, step);
        }
    }

    /// A media status: taken when it passes the gate of design D7, merged into the status of
    /// the same session. `answered` is the epoch of the request it answers, and whether that was a
    /// question of the core for the media status.
    fn on_media_status(
        &mut self,
        inbound: &Inbound,
        answered: Option<(u64, bool)>,
        now: Instant,
        step: &mut Step,
    ) {
        let Some(follow) = self.follow.as_mut() else {
            debug!("a media status without a followed app is dropped");
            return;
        };
        let epoch = answered.map(|(epoch, _)| epoch);
        if !follow.takes(&inbound.source, inbound.request_id, epoch) {
            debug!(
                request_id = inbound.request_id,
                "a media status from outside the followed app is dropped"
            );
            return;
        }
        self.media_seen = now;
        if answered.is_some_and(|(_, asked)| asked)
            && MediaStatus::is_none(&inbound.payload)
            && let Some(media) = &mut self.state.media
        {
            // The app was asked and has no media session: what it played is over, as if it said IDLE.
            media.status = MediaStatus {
                player_state: Some(PlayerState::Idle),
                ..MediaStatus::default()
            };
            media.taken = now;
            step.changed = true;
            return;
        }
        match &mut self.state.media {
            Some(media)
                if media.transport == follow.transport && media.session == follow.session =>
            {
                let before = (
                    media.status.player_state.clone(),
                    media.status.playback_rate,
                );
                media.status.merge(&inbound.payload);
                let plays_on =
                    before.0 == media.status.player_state && before.1 == media.status.playback_rate;
                if MediaStatus::has_position(&inbound.payload) || !plays_on {
                    media.taken = now;
                }
            }
            media => {
                let mut status = MediaStatus::default();
                status.merge(&inbound.payload);
                *media = Some(Media {
                    transport: follow.transport.clone(),
                    session: follow.session.clone(),
                    taken: now,
                    status,
                });
            }
        }
        step.changed = true;
    }

    /// A CLOSE of the receiver for a virtual connection: answered with CLOSE, the app forgotten
    /// when it was the followed one, and the receiver asked for its status again.
    fn on_remote_close(&mut self, source: &str, now: Instant, step: &mut Step) {
        if self.follow.as_ref().is_some_and(|f| f.transport == source) {
            self.unfollow(step);
        } else {
            self.close_channel(source, step);
        }
        self.request_receiver_status(Owner::Receiver, now, step);
    }

    fn on_request(&mut self, id: RequestId, request: Request, now: Instant, step: &mut Step) {
        if matches!(self.phase, Phase::Opening) {
            step.replies.push((
                id,
                Err(Error::InvalidRequest("the connection is not open yet")),
            ));
            return;
        }
        if self.requests.callers() >= COMMAND_QUEUE {
            step.replies.push((
                id,
                Err(Error::InvalidRequest("too many requests are pending")),
            ));
            return;
        }
        match request {
            Request::Seek(position) => self.seek(id, position, now, step),
            Request::SetVolume(level) => {
                if !level.is_finite() {
                    step.replies.push((
                        id,
                        Err(Error::InvalidRequest("a volume level that is not finite")),
                    ));
                    return;
                }
                // `abs` turns a clamped -0.0 into 0.
                let level = level.clamp(0.0, 1.0).abs();
                self.set_volume(id, &json!({"level": level}), now, step);
            }
            Request::SetMuted(muted) => self.set_volume(id, &json!({"muted": muted}), now, step),
            Request::Refresh => {
                self.request_receiver_status(Owner::Caller(id), now, step);
                let joined = self
                    .follow
                    .as_ref()
                    .is_some_and(|f| !matches!(f.join, Join::Delayed(_)));
                if joined && !self.requests.has(Owner::Media) {
                    self.request_media_status(now, step);
                }
            }
        }
    }

    fn seek(&mut self, id: RequestId, position: f64, now: Instant, step: &mut Step) {
        if !position.is_finite() || position < 0.0 {
            step.replies.push((
                id,
                Err(Error::InvalidRequest(
                    "a position that is negative or not finite",
                )),
            ));
            return;
        }
        let session = self
            .follow
            .as_ref()
            .zip(self.state.media.as_ref())
            .and_then(|(follow, media)| {
                let current =
                    media.transport == follow.transport && media.session == follow.session;
                let media_session = media.status.media_session_id.filter(|_| current)?;
                Some((
                    follow.transport.clone(),
                    follow.session.clone(),
                    media_session,
                    follow.epoch,
                ))
            });
        let Some((transport, session, media_session, epoch)) = session else {
            step.replies.push((id, Err(Error::NoMediaSession)));
            return;
        };
        let request_id = self.requests.open(NS_MEDIA, Owner::Caller(id), epoch, now);
        // Without `resumeState`: the player keeps its state (D-CI-8).
        let payload = json!({
            "type": SEEK,
            "requestId": request_id,
            "mediaSessionId": media_session,
            "sessionId": session,
            // `abs` turns -0.0 into 0.
            "currentTime": position.abs(),
        });
        self.send(&transport, NS_MEDIA, &payload, step);
    }

    fn set_volume(&mut self, id: RequestId, volume: &Value, now: Instant, step: &mut Step) {
        let request_id = self
            .requests
            .open(NS_RECEIVER, Owner::Caller(id), self.epoch, now);
        let payload = json!({"type": SET_VOLUME, "requestId": request_id, "volume": volume});
        self.send(RECEIVER, NS_RECEIVER, &payload, step);
    }

    fn on_close(&mut self, step: &mut Step) {
        for channel in std::mem::take(&mut self.channels) {
            self.write(&channel, NS_CONNECTION, &close_payload(), step);
        }
        self.end(Error::Closed, step);
    }

    /// Ends the connection: every pending request fails with the reason.
    fn end(&mut self, reason: Error, step: &mut Step) {
        for pending in self.requests.drain() {
            if let Owner::Caller(id) = pending.owner {
                step.replies.push((id, Err(reason.clone())));
            }
        }
        debug!(kind = ?reason.kind(), "the Cast connection ended");
        self.phase = Phase::Ended(reason.clone());
        step.end = Some(reason);
    }

    fn ping(&mut self, now: Instant, step: &mut Step) {
        self.last_ping = now;
        self.send(RECEIVER, NS_HEARTBEAT, &json!({"type": PING}), step);
    }

    /// Sends GET_STATUS to the receiver for `owner`.
    fn request_receiver_status(&mut self, owner: Owner, now: Instant, step: &mut Step) {
        let request_id = self.requests.open(NS_RECEIVER, owner, self.epoch, now);
        let payload = json!({"type": GET_STATUS, "requestId": request_id});
        self.send(RECEIVER, NS_RECEIVER, &payload, step);
    }

    /// Joins the followed app: CONNECT (with its first message) and media GET_STATUS, whose
    /// answer opens the gate.
    fn join(&mut self, now: Instant, step: &mut Step) {
        if let Some(request_id) = self.request_media_status(now, step)
            && let Some(follow) = self.follow.as_mut()
        {
            follow.join = Join::Waiting(request_id);
        }
    }

    /// Sends media GET_STATUS to the followed app, as the core's request.
    fn request_media_status(&mut self, now: Instant, step: &mut Step) -> Option<u32> {
        let (transport, epoch) = self
            .follow
            .as_ref()
            .map(|f| (f.transport.clone(), f.epoch))?;
        self.media_seen = now;
        let request_id = self.requests.open(NS_MEDIA, Owner::Media, epoch, now);
        let payload = json!({"type": GET_STATUS, "requestId": request_id});
        self.send(&transport, NS_MEDIA, &payload, step);
        Some(request_id)
    }

    /// The core's media GET_STATUS failed or timed out: when the join waited for it, the gate
    /// opens and broadcasts are taken from now on (design D7).
    fn give_up_join(&mut self, pending: &Pending) {
        if let Some(follow) = self.follow.as_mut()
            && follow.epoch == pending.epoch
            && follow.give_up(pending.id)
        {
            debug!(
                request_id = pending.id,
                "no answer to the join; media broadcasts are taken"
            );
        }
    }

    /// Stops following the app: CLOSE to its transport, its media status forgotten.
    fn unfollow(&mut self, step: &mut Step) {
        let Some(follow) = self.follow.take() else {
            return;
        };
        self.close_channel(&follow.transport, step);
        self.requests.cancel(Owner::Media);
        if self.state.media.take().is_some() {
            step.changed = true;
        }
    }

    /// Sends CLOSE to `destination` when a virtual connection to it is open.
    fn close_channel(&mut self, destination: &str, step: &mut Step) {
        if let Some(at) = self.channels.iter().position(|c| c == destination) {
            self.channels.remove(at);
            self.write(destination, NS_CONNECTION, &close_payload(), step);
        } else {
            debug!("CLOSE for a virtual connection that is not open");
        }
    }

    /// Sends a message, preceded by CONNECT when it is the first to `destination`.
    fn send(&mut self, destination: &str, namespace: &str, payload: &Value, step: &mut Step) {
        if !self.channels.iter().any(|c| c == destination) {
            self.channels.push(destination.to_owned());
            let connect = self.connect_payload();
            self.write(destination, NS_CONNECTION, &connect, step);
        }
        self.write(destination, namespace, payload, step);
    }

    /// Encodes one message into the step; after a message that cannot be encoded, nothing more
    /// is sent and the connection ends with the error.
    fn write(&self, destination: &str, namespace: &str, payload: &Value, step: &mut Step) {
        if step.failed.is_some() {
            return;
        }
        let kind = payload
            .get("type")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let request_id = payload
            .get("requestId")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        match framing::encode(&message::json(destination, namespace, payload)) {
            Ok(frame) => {
                if namespace == NS_HEARTBEAT {
                    trace!(kind, "heartbeat sent");
                } else {
                    debug!(
                        namespace,
                        kind,
                        request_id,
                        size = frame.len(),
                        "Cast message sent"
                    );
                }
                step.sends.push(frame);
            }
            Err(error) => {
                warn!(namespace, kind, "a Cast message is too large to be sent");
                step.failed = Some(error);
            }
        }
    }

    /// The CONNECT of the parent (`socket_client.py:961-991`) with this client's user agent.
    fn connect_payload(&self) -> Value {
        json!({
            "type": CONNECT,
            "origin": {},
            "userAgent": self.user_agent,
            "senderInfo": {
                "sdkType": 2,
                "version": "15.605.1.3",
                "browserVersion": "44.0.2403.30",
                "platform": 4,
                "systemVersion": "Macintosh; Intel Mac OS X10_10_3",
                "connectionType": 1,
            },
        })
    }
}

fn close_payload() -> Value {
    json!({"type": CLOSE, "origin": {}})
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::follow::AUDIBLE;
    use crate::proto::cast_channel::CastMessage;
    use crate::proto::cast_channel::cast_message::{PayloadType, ProtocolVersion};
    use crate::{ErrorKind, SENDER};
    use prost::Message;

    const SPOTIFY: &str = "CC32E753";

    fn t0() -> Instant {
        // Tests may read the clock; the machine itself never does.
        Instant::now()
    }

    fn secs(s: u64) -> Duration {
        Duration::from_secs(s)
    }

    fn ms(m: u64) -> Duration {
        Duration::from_millis(m)
    }

    /// A frame from `source` on `namespace` with `payload` as its JSON text.
    fn frame(source: &str, namespace: &str, payload: &Value) -> Input {
        let msg = CastMessage {
            protocol_version: ProtocolVersion::Castv210 as i32,
            source_id: source.into(),
            destination_id: SENDER.into(),
            namespace: namespace.into(),
            payload_type: PayloadType::String as i32,
            payload_utf8: Some(payload.to_string()),
            payload_binary: None,
        };
        Input::Frame(msg.encode_to_vec().into())
    }

    /// A message the machine sent, decoded.
    #[derive(Debug, Clone, PartialEq)]
    struct Sent {
        destination: String,
        namespace: String,
        payload: Value,
    }

    impl Sent {
        fn kind(&self) -> &str {
            self.payload["type"].as_str().expect("a type")
        }

        fn id(&self) -> u32 {
            let id = self.payload["requestId"]
                .as_u64()
                .expect("a request number");
            u32::try_from(id).expect("a request number fits")
        }

        fn short(&self) -> (&str, &str, &str) {
            (&self.destination, &self.namespace, self.kind())
        }
    }

    fn decode(frame: &Bytes) -> CastMessage {
        let len = u32::from_be_bytes(frame[..4].try_into().expect("a prefix")) as usize;
        assert_eq!(len, frame.len() - 4, "the prefix is the length");
        CastMessage::decode(&frame[4..]).expect("our own frames decode")
    }

    fn sent(outputs: &[Output]) -> Vec<Sent> {
        outputs
            .iter()
            .filter_map(|o| match o {
                Output::Send(frame) => {
                    let msg = decode(frame);
                    assert_eq!(msg.source_id, SENDER);
                    let text = msg.payload_utf8.expect("a text payload");
                    Some(Sent {
                        destination: msg.destination_id,
                        namespace: msg.namespace,
                        payload: serde_json::from_str(&text).expect("JSON"),
                    })
                }
                _ => None,
            })
            .collect()
    }

    /// Destination, namespace and type of each message sent.
    fn kinds(outputs: &[Output]) -> Vec<(String, String, String)> {
        sent(outputs)
            .iter()
            .map(|s| {
                let (d, n, k) = s.short();
                (d.to_owned(), n.to_owned(), k.to_owned())
            })
            .collect()
    }

    fn expect_kinds(outputs: &[Output], expected: &[(&str, &str, &str)]) {
        let expected: Vec<(String, String, String)> = expected
            .iter()
            .map(|(d, n, k)| ((*d).to_owned(), (*n).to_owned(), (*k).to_owned()))
            .collect();
        assert_eq!(kinds(outputs), expected);
    }

    fn replies(outputs: Vec<Output>) -> Vec<(RequestId, Result<(), Error>)> {
        outputs
            .into_iter()
            .filter_map(|o| match o {
                Output::Reply(id, result) => Some((id, result)),
                _ => None,
            })
            .collect()
    }

    /// The only reply, which answers `id`.
    fn only_reply(outputs: Vec<Output>, id: RequestId) -> Result<(), Error> {
        let mut all = replies(outputs);
        assert_eq!(all.len(), 1, "one reply");
        let (answered, result) = all.remove(0);
        assert_eq!(answered, id);
        result
    }

    fn end(outputs: &[Output]) -> Option<&Error> {
        outputs.iter().find_map(|o| match o {
            Output::End(reason) => Some(reason),
            _ => None,
        })
    }

    fn states(outputs: &[Output]) -> Vec<CastState> {
        outputs
            .iter()
            .filter_map(|o| match o {
                Output::State(state) => Some(state.clone()),
                _ => None,
            })
            .collect()
    }

    fn has_ready(outputs: &[Output]) -> bool {
        outputs.iter().any(|o| matches!(o, Output::Ready))
    }

    /// The running apps of a receiver status: one with the media namespace.
    fn app(transport: &str, session: &str, app_id: &str) -> Value {
        json!([{
            "appId": app_id,
            "displayName": "App",
            "namespaces": [{"name": "urn:x-cast:com.google.cast.debugoverlay"}, {"name": NS_MEDIA}],
            "sessionId": session,
            "transportId": transport,
            "statusText": "",
        }])
    }

    fn receiver_status(request_id: u32, apps: &Value) -> Value {
        json!({
            "type": RECEIVER_STATUS,
            "requestId": request_id,
            "status": {
                "applications": apps,
                "volume": {"controlType": "attenuation", "level": 0.5, "muted": false, "stepInterval": 0.05},
            },
        })
    }

    fn media_status(request_id: u32, media_session: i64, player_state: &str) -> Value {
        json!({
            "type": MEDIA_STATUS,
            "requestId": request_id,
            "status": [{
                "mediaSessionId": media_session,
                "playerState": player_state,
                "currentTime": 12.5,
                "media": {"duration": 100.0, "metadata": {"metadataType": 0, "title": "Title"}},
            }],
        })
    }

    fn status_from_receiver(request_id: u32, apps: &Value) -> Input {
        frame(RECEIVER, NS_RECEIVER, &receiver_status(request_id, apps))
    }

    /// A machine whose TLS connection is up at `now`.
    fn connected(now: Instant) -> Machine {
        let mut m = Machine::new(Options::default(), now);
        m.handle(Input::Connected, now);
        m
    }

    /// A ready machine whose receiver runs no app.
    fn ready(now: Instant) -> Machine {
        let mut m = connected(now);
        m.handle(status_from_receiver(1, &json!([])), now);
        assert!(m.is_ready());
        m
    }

    /// Reports the app on `transport` with `session` and returns the number of the join's
    /// GET_STATUS.
    fn report_app(m: &mut Machine, transport: &str, session: &str, now: Instant) -> u32 {
        let out = m.handle(
            status_from_receiver(0, &app(transport, session, SPOTIFY)),
            now,
        );
        let get_status = sent(&out).pop().expect("a GET_STATUS");
        assert_eq!(get_status.short(), (transport, NS_MEDIA, GET_STATUS));
        get_status.id()
    }

    /// A ready machine that follows the app on `t1` with `s1`, which reported media session 1.
    fn following(now: Instant) -> Machine {
        let mut m = ready(now);
        let join = report_app(&mut m, "t1", "s1", now);
        m.handle(
            frame("t1", NS_MEDIA, &media_status(join, 1, "PLAYING")),
            now,
        );
        assert!(m.state().media.is_some());
        m
    }

    // --- 3.2: the start, the virtual connections, the heartbeat --------------------------------

    #[test]
    fn nothing_is_sent_before_the_connection_is_up() {
        let now = t0();
        let mut m = Machine::new(Options::default(), now);
        assert_eq!(m.deadline(), Some(now + CONNECT_TIMEOUT));
        assert!(m.handle(Input::Tick, now + secs(5)).is_empty());
        let out = m.handle(frame(RECEIVER, NS_HEARTBEAT, &json!({"type": PING})), now);
        assert!(out.is_empty(), "{out:?}");
    }

    /// Spec "Connect".
    #[test]
    fn the_connection_starts_with_connect_get_status_and_ping() {
        let now = t0();
        let mut m = Machine::new(Options::default(), now);
        let out = m.handle(Input::Connected, now + secs(1));
        expect_kinds(
            &out,
            &[
                (RECEIVER, NS_CONNECTION, CONNECT),
                (RECEIVER, NS_RECEIVER, GET_STATUS),
                (RECEIVER, NS_HEARTBEAT, PING),
            ],
        );
        let messages = sent(&out);
        assert_eq!(
            messages[0].payload,
            json!({
                "type": "CONNECT",
                "origin": {},
                "userAgent": "integration-androidtv",
                "senderInfo": {
                    "sdkType": 2,
                    "version": "15.605.1.3",
                    "browserVersion": "44.0.2403.30",
                    "platform": 4,
                    "systemVersion": "Macintosh; Intel Mac OS X10_10_3",
                    "connectionType": 1,
                },
            })
        );
        assert_eq!(
            messages[1].payload,
            json!({"type": "GET_STATUS", "requestId": 1})
        );
        assert_eq!(messages[2].payload, json!({"type": "PING"}));
        assert!(!has_ready(&out) && !m.is_ready());

        let out = m.handle(status_from_receiver(1, &json!([])), now + secs(2));
        assert!(
            matches!(out.as_slice(), [Output::State(_), Output::Ready]),
            "{out:?}"
        );
        assert!(m.is_ready());
        let state = m.state();
        assert_eq!(
            state.receiver.as_ref().map(|r| r.volume.level),
            Some(Some(0.5))
        );
        assert!(state.media.is_none());

        // Ready once; an unchanged status changes nothing.
        let out = m.handle(status_from_receiver(0, &json!([])), now + secs(3));
        assert!(out.is_empty(), "{out:?}");
    }

    #[test]
    fn a_broadcast_receiver_status_makes_the_connection_ready_too() {
        let now = t0();
        let mut m = connected(now);
        let out = m.handle(status_from_receiver(0, &json!([])), now);
        assert!(has_ready(&out));
    }

    #[test]
    fn the_options_name_the_user_agent_and_the_connect_limit() {
        let now = t0();
        let options = Options {
            user_agent: "atv-probe".into(),
            connect_timeout: secs(3),
        };
        let mut m = Machine::new(options, now);
        assert_eq!(m.deadline(), Some(now + secs(3)));
        let out = m.handle(Input::Connected, now);
        assert_eq!(sent(&out)[0].payload["userAgent"], json!("atv-probe"));
        let out = m.handle(Input::Tick, now + secs(3));
        let reason = end(&out).expect("ended");
        assert!(
            matches!(reason, Error::ConnectTimeout(d) if *d == secs(3)),
            "{reason:?}"
        );
    }

    #[test]
    fn a_user_agent_too_large_for_a_frame_ends_the_connection() {
        let now = t0();
        let options = Options {
            user_agent: "x".repeat(crate::MAX_FRAME),
            ..Options::default()
        };
        let mut m = Machine::new(options, now);
        let out = m.handle(Input::Connected, now);
        assert!(sent(&out).is_empty());
        assert_eq!(end(&out).map(Error::kind), Some(ErrorKind::Protocol));
        assert!(m.has_ended());
    }

    #[test]
    fn without_a_receiver_status_the_connect_limit_ends_the_connection() {
        // (time of Connected, time of the tick, ended)
        for (connected_at, tick, ended) in [
            (None, 9_999, false),
            (None, 10_000, true),
            (Some(3_000), 9_999, false),
            (Some(3_000), 10_000, true),
            (Some(9_000), 12_000, true),
        ] {
            let now = t0();
            let mut m = Machine::new(Options::default(), now);
            if let Some(at) = connected_at {
                m.handle(Input::Connected, now + ms(at));
                assert_eq!(m.deadline(), Some(now + CONNECT_TIMEOUT));
            }
            let out = m.handle(Input::Tick, now + ms(tick));
            let reason = end(&out);
            assert_eq!(reason.is_some(), ended, "{connected_at:?} {tick}");
            if let Some(reason) = reason {
                assert!(matches!(reason, Error::ConnectTimeout(_)), "{reason:?}");
                assert_eq!(reason.kind(), ErrorKind::Unreachable);
                assert_eq!(m.deadline(), None);
            }
        }
    }

    #[test]
    fn a_ping_goes_out_ten_seconds_after_the_last_one() {
        let now = t0();
        let mut m = ready(now);
        assert_eq!(m.deadline(), Some(now + PING_INTERVAL));
        // (tick in ms, a PING is sent)
        for (tick, ping) in [
            (9_999, false),
            (10_000, true),
            (15_000, false),
            (20_000, true),
        ] {
            let out = m.handle(Input::Tick, now + ms(tick));
            let expected: &[(&str, &str, &str)] = if ping {
                &[(RECEIVER, NS_HEARTBEAT, PING)]
            } else {
                &[]
            };
            expect_kinds(&out, expected);
            // Keep the connection alive.
            m.handle(
                frame(RECEIVER, NS_HEARTBEAT, &json!({"type": PONG})),
                now + ms(tick),
            );
        }
        assert_eq!(m.deadline(), Some(now + secs(30)));
    }

    /// Spec "Receiver vanished".
    #[test]
    fn no_pong_for_twenty_seconds_ends_the_connection_as_lost() {
        // (time of the PONG in ms, tick in ms, ended)
        for (pong, tick, ended) in [
            (None, 19_999, false),
            (None, 20_000, true),
            (Some(5_000), 24_999, false),
            (Some(5_000), 25_000, true),
        ] {
            let now = t0();
            let mut m = ready(now);
            if let Some(at) = pong {
                m.handle(
                    frame(RECEIVER, NS_HEARTBEAT, &json!({"type": PONG})),
                    now + ms(at),
                );
            }
            let deadline = m.deadline().expect("a deadline");
            assert!(deadline <= now + ms(pong.unwrap_or(0)) + PONG_TIMEOUT);
            let out = m.handle(Input::Tick, now + ms(tick));
            assert_eq!(end(&out).is_some(), ended, "{pong:?} {tick}");
            if let Some(reason) = end(&out) {
                assert!(matches!(reason, Error::NoHeartbeat(d) if *d == PONG_TIMEOUT));
                assert_eq!(reason.kind(), ErrorKind::Lost);
            }
        }
    }

    /// Spec "Ping".
    #[test]
    fn a_ping_of_the_receiver_is_answered_with_pong() {
        let now = t0();
        let mut m = ready(now);
        let out = m.handle(frame(RECEIVER, NS_HEARTBEAT, &json!({"type": PING})), now);
        expect_kinds(&out, &[(RECEIVER, NS_HEARTBEAT, PONG)]);
        assert_eq!(sent(&out)[0].payload, json!({"type": "PONG"}));
    }

    /// Ported from PyChromecast 14.1.1, tests/test_socket_client.py::test_channel_not_open_when_connecting
    #[test]
    fn channel_not_open_when_connecting() {
        // As: the first message to a destination is preceded by CONNECT, once. While the
        // connection is not up nothing is sent and no channel counts as open.
        let now = t0();
        let mut m = Machine::new(Options::default(), now);
        let out = m.handle(Input::Request(1, Request::SetVolume(0.5)), now);
        assert!(sent(&out).is_empty());
        assert!(only_reply(out, 1).is_err());

        let out = m.handle(Input::Connected, now);
        let namespaces: Vec<String> = sent(&out).into_iter().map(|s| s.namespace).collect();
        assert_eq!(namespaces, [NS_CONNECTION, NS_RECEIVER, NS_HEARTBEAT]);
        m.handle(status_from_receiver(1, &json!([])), now);

        // receiver-0 is open: no second CONNECT.
        let out = m.handle(Input::Request(2, Request::SetVolume(0.5)), now);
        expect_kinds(&out, &[(RECEIVER, NS_RECEIVER, SET_VOLUME)]);

        // The first message to an app is preceded by CONNECT.
        let out = m.handle(status_from_receiver(0, &app("t1", "s1", SPOTIFY)), now);
        expect_kinds(
            &out,
            &[("t1", NS_CONNECTION, CONNECT), ("t1", NS_MEDIA, GET_STATUS)],
        );
    }

    #[test]
    fn an_end_of_the_stream_keeps_its_kind_before_ready_and_is_lost_after() {
        let now = t0();
        let mut m = connected(now);
        let out = m.handle(Input::Ended(Error::ConnectionClosed), now);
        assert!(matches!(end(&out), Some(Error::ConnectionClosed)));

        let mut m = ready(now);
        let out = m.handle(Input::Ended(Error::ConnectionClosed), now);
        let reason = end(&out).expect("ended");
        assert!(matches!(reason, Error::Lost(inner) if matches!(**inner, Error::ConnectionClosed)));
        assert_eq!(reason.kind(), ErrorKind::Lost);

        let mut m = ready(now);
        let out = m.handle(Input::Ended(Error::FrameSize(70_000)), now);
        assert_eq!(end(&out).map(Error::kind), Some(ErrorKind::Protocol));
    }

    /// Spec "Reply without a type" and "Unknown namespace".
    #[test]
    fn a_message_the_client_cannot_read_is_ignored_and_the_connection_stays() {
        let now = t0();
        let mut m = following(now);
        let state = m.state().clone();
        let undecodable = Input::Frame(Bytes::from_static(&[0x12, 100, b'x']));
        let no_type = frame(
            RECEIVER,
            NS_RECEIVER,
            &json!({"responseType": "GET_APP_AVAILABILITY", "requestId": 7}),
        );
        let unknown_namespace = frame(
            "t1",
            "urn:x-cast:com.example",
            &json!({"type": "MEDIA_STATUS"}),
        );
        let unknown_type = frame(RECEIVER, NS_RECEIVER, &json!({"type": "LAUNCH_STATUS"}));
        let connect = frame(RECEIVER, NS_CONNECTION, &json!({"type": "CONNECT"}));
        for input in [
            undecodable,
            no_type,
            unknown_namespace,
            unknown_type,
            connect,
        ] {
            let out = m.handle(input, now);
            assert!(out.is_empty(), "{out:?}");
        }
        assert_eq!(m.state(), &state);
        let out = m.handle(frame(RECEIVER, NS_HEARTBEAT, &json!({"type": PING})), now);
        expect_kinds(&out, &[(RECEIVER, NS_HEARTBEAT, PONG)]);
    }

    // --- 3.3: following the app --------------------------------------------------------------

    /// Spec "App started".
    #[test]
    fn an_app_with_media_is_joined() {
        let now = t0();
        let mut m = ready(now);
        let out = m.handle(status_from_receiver(0, &app("t1", "s1", SPOTIFY)), now);
        expect_kinds(
            &out,
            &[("t1", NS_CONNECTION, CONNECT), ("t1", NS_MEDIA, GET_STATUS)],
        );
        let get_status = &sent(&out)[1];
        assert_eq!(
            get_status.payload,
            json!({"type": "GET_STATUS", "requestId": get_status.id()})
        );
        // The receiver status changed; no media yet.
        let state = states(&out).pop().expect("a state");
        assert!(state.media.is_none());
    }

    /// Ported from PyChromecast 14.1.1, tests/test_new_cast_status.py::test_new_app_on_same_transport
    #[test]
    fn new_app_on_same_transport() {
        let now = t0();
        let mut m = ready(now);
        let out = m.handle(
            status_from_receiver(0, &app("transport", "member-session", "705D30C6")),
            now,
        );
        expect_kinds(
            &out,
            &[
                ("transport", NS_CONNECTION, CONNECT),
                ("transport", NS_MEDIA, GET_STATUS),
            ],
        );

        let out = m.handle(
            status_from_receiver(0, &app("transport", "group-session", SPOTIFY)),
            now,
        );
        expect_kinds(
            &out,
            &[
                ("transport", NS_CONNECTION, CLOSE),
                ("transport", NS_CONNECTION, CONNECT),
                ("transport", NS_MEDIA, GET_STATUS),
            ],
        );
        let join = sent(&out)[2].id();
        let follow = m.follow.as_ref().expect("an app is followed");
        assert_eq!(follow.session, "group-session");

        // Plus (design D7): a broadcast before the answer to the join is dropped, the answer is
        // taken as the status of the new session.
        let out = m.handle(
            frame("transport", NS_MEDIA, &media_status(0, 1, "PLAYING")),
            now,
        );
        assert!(out.is_empty(), "{out:?}");
        let out = m.handle(
            frame("transport", NS_MEDIA, &media_status(join, 2, "PAUSED")),
            now,
        );
        let media = states(&out).pop().and_then(|s| s.media).expect("media");
        assert_eq!(media.session, "group-session");
        assert_eq!(media.status.media_session_id, Some(2));
    }

    /// Ported from PyChromecast 14.1.1, tests/test_new_cast_status.py::test_same_app
    #[test]
    fn same_app() {
        let now = t0();
        let mut m = ready(now);
        m.handle(
            status_from_receiver(0, &app("transport", "session", SPOTIFY)),
            now,
        );

        let out = m.handle(
            status_from_receiver(0, &app("transport", "session", SPOTIFY)),
            now,
        );

        assert!(sent(&out).is_empty(), "{out:?}");
    }

    #[test]
    fn another_transport_closes_the_old_one_and_forgets_its_media() {
        let now = t0();
        let mut m = following(now);
        let out = m.handle(status_from_receiver(0, &app("t2", "s2", SPOTIFY)), now);
        expect_kinds(
            &out,
            &[
                ("t1", NS_CONNECTION, CLOSE),
                ("t2", NS_CONNECTION, CONNECT),
                ("t2", NS_MEDIA, GET_STATUS),
            ],
        );
        assert_eq!(
            sent(&out)[0].payload,
            json!({"type": "CLOSE", "origin": {}})
        );
        let state = states(&out).pop().expect("a state");
        assert!(state.media.is_none());
    }

    /// Spec "App without media".
    #[test]
    fn an_app_without_media_is_not_joined() {
        let now = t0();
        let without_media = json!([{
            "appId": "E8C28D3C",
            "displayName": "Backdrop",
            "namespaces": [{"name": "urn:x-cast:com.google.cast.sse"}],
            "sessionId": "s1",
            "transportId": "t1",
        }]);
        let mut m = ready(now);
        let out = m.handle(status_from_receiver(0, &without_media), now);
        assert!(sent(&out).is_empty());
        assert!(m.state().media.is_none());

        // An app followed before is closed and its media forgotten; so when no app runs.
        for apps in [without_media, json!([])] {
            let mut m = following(now);
            let out = m.handle(status_from_receiver(0, &apps), now);
            expect_kinds(&out, &[("t1", NS_CONNECTION, CLOSE)]);
            assert!(m.state().media.is_none());
        }
    }

    #[test]
    fn audible_is_joined_a_second_later() {
        let now = t0();
        let mut m = ready(now);
        let out = m.handle(status_from_receiver(0, &app("t1", "s1", AUDIBLE)), now);
        assert!(sent(&out).is_empty());
        assert_eq!(m.deadline(), Some(now + AUDIBLE_DELAY));
        assert!(sent(&m.handle(Input::Tick, now + ms(999))).is_empty());
        let out = m.handle(Input::Tick, now + AUDIBLE_DELAY);
        expect_kinds(
            &out,
            &[("t1", NS_CONNECTION, CONNECT), ("t1", NS_MEDIA, GET_STATUS)],
        );

        // Another app before the second is over: nothing was opened, nothing to close.
        let mut m = ready(now);
        m.handle(status_from_receiver(0, &app("t1", "s1", AUDIBLE)), now);
        let out = m.handle(status_from_receiver(0, &app("t2", "s2", SPOTIFY)), now);
        expect_kinds(
            &out,
            &[("t2", NS_CONNECTION, CONNECT), ("t2", NS_MEDIA, GET_STATUS)],
        );
        assert!(sent(&m.handle(Input::Tick, now + AUDIBLE_DELAY)).is_empty());
    }

    /// Spec "App closed".
    #[test]
    fn a_close_of_the_followed_app_is_acknowledged() {
        let now = t0();
        let mut m = following(now);
        let out = m.handle(frame("t1", NS_CONNECTION, &json!({"type": CLOSE})), now);
        expect_kinds(
            &out,
            &[
                ("t1", NS_CONNECTION, CLOSE),
                (RECEIVER, NS_RECEIVER, GET_STATUS),
            ],
        );
        let state = states(&out).pop().expect("a state");
        assert!(state.media.is_none());

        // The receiver still reports the app: it is joined again.
        let out = m.handle(status_from_receiver(0, &app("t1", "s1", SPOTIFY)), now);
        expect_kinds(
            &out,
            &[("t1", NS_CONNECTION, CONNECT), ("t1", NS_MEDIA, GET_STATUS)],
        );
    }

    #[test]
    fn a_close_of_the_receiver_connection_opens_it_again() {
        let now = t0();
        let mut m = following(now);
        let out = m.handle(frame(RECEIVER, NS_CONNECTION, &json!({"type": CLOSE})), now);
        expect_kinds(
            &out,
            &[
                (RECEIVER, NS_CONNECTION, CLOSE),
                (RECEIVER, NS_CONNECTION, CONNECT),
                (RECEIVER, NS_RECEIVER, GET_STATUS),
            ],
        );
        assert!(m.state().media.is_some(), "the app is still followed");

        // A CLOSE for a connection that is not open is not answered.
        let out = m.handle(frame("t9", NS_CONNECTION, &json!({"type": CLOSE})), now);
        expect_kinds(&out, &[(RECEIVER, NS_RECEIVER, GET_STATUS)]);
    }

    // --- 3.4: the media status gate ----------------------------------------------------------

    /// Spec "Status of the app before".
    #[test]
    fn a_media_status_of_the_app_before_is_ignored() {
        let now = t0();
        let mut m = following(now);
        let join = report_app(&mut m, "t2", "s2", now);
        m.handle(
            frame("t2", NS_MEDIA, &media_status(join, 5, "PLAYING")),
            now,
        );
        let state = m.state().clone();
        for request_id in [0, join, 1] {
            let out = m.handle(
                frame("t1", NS_MEDIA, &media_status(request_id, 1, "PAUSED")),
                now,
            );
            assert!(out.is_empty(), "{out:?}");
        }
        assert_eq!(m.state(), &state);
        assert_eq!(state.media.map(|m| m.transport), Some("t2".to_owned()));
    }

    /// Spec "Broadcast before the answer".
    #[test]
    fn a_broadcast_before_the_answer_is_ignored_and_the_answer_taken() {
        let now = t0();
        let mut m = ready(now);
        let join = report_app(&mut m, "t1", "s1", now);
        let out = m.handle(frame("t1", NS_MEDIA, &media_status(0, 1, "PLAYING")), now);
        assert!(out.is_empty(), "{out:?}");
        assert!(m.state().media.is_none());
        let out = m.handle(frame("t1", NS_MEDIA, &media_status(join, 1, "PAUSED")), now);
        let media = states(&out).pop().and_then(|s| s.media).expect("media");
        assert_eq!(
            media.status.player_state,
            Some(crate::status::PlayerState::Paused)
        );
        // From now on broadcasts are taken.
        let out = m.handle(frame("t1", NS_MEDIA, &media_status(0, 1, "PLAYING")), now);
        let media = states(&out).pop().and_then(|s| s.media).expect("media");
        assert_eq!(
            media.status.player_state,
            Some(crate::status::PlayerState::Playing)
        );
    }

    #[test]
    fn a_late_status_of_the_session_before_on_the_same_transport_is_ignored() {
        let now = t0();
        let mut m = following(now);
        // A refresh of the first session is still pending when the session changes.
        let out = m.handle(Input::Request(9, Request::Refresh), now);
        let refresh = sent(&out)
            .into_iter()
            .find(|s| s.namespace == NS_MEDIA)
            .expect("a media GET_STATUS")
            .id();
        let join = report_app(&mut m, "t1", "s2", now);
        // Late messages of the first session: a broadcast, the answer to the refresh.
        for request_id in [0, refresh] {
            let out = m.handle(
                frame("t1", NS_MEDIA, &media_status(request_id, 1, "PLAYING")),
                now,
            );
            assert!(states(&out).is_empty(), "{out:?}");
        }
        assert!(m.state().media.is_none());
        m.handle(
            frame("t1", NS_MEDIA, &media_status(join, 2, "BUFFERING")),
            now,
        );
        // The answer to the refresh of the first session after the gate opened: still not taken.
        let out = m.handle(
            frame("t1", NS_MEDIA, &media_status(refresh, 1, "PLAYING")),
            now,
        );
        assert!(states(&out).is_empty(), "{out:?}");
        let media = m.state().media.clone().expect("media");
        assert_eq!(
            (media.session.as_str(), media.status.media_session_id),
            ("s2", Some(2))
        );
    }

    #[test]
    fn a_join_without_an_answer_takes_broadcasts_after_the_request_limit() {
        let now = t0();
        let mut m = ready(now);
        report_app(&mut m, "t1", "s1", now);
        // Keep the connection alive.
        m.handle(
            frame(RECEIVER, NS_HEARTBEAT, &json!({"type": PONG})),
            now + secs(9),
        );
        let before = now + REQUEST_TIMEOUT - ms(1);
        m.handle(Input::Tick, before);
        let out = m.handle(
            frame("t1", NS_MEDIA, &media_status(0, 1, "PLAYING")),
            before,
        );
        assert!(out.is_empty(), "{out:?}");

        let after = now + REQUEST_TIMEOUT;
        let out = m.handle(Input::Tick, after);
        assert!(end(&out).is_none());
        let out = m.handle(frame("t1", NS_MEDIA, &media_status(0, 1, "PLAYING")), after);
        assert_eq!(states(&out).len(), 1);
    }

    /// The media GET_STATUS messages sent, each to its transport.
    fn asked(out: &[Output]) -> Vec<u32> {
        let ask = ("t1", NS_MEDIA, GET_STATUS);
        let sent = sent(out).into_iter().filter(|m| m.short() == ask);
        sent.map(|m| m.id()).collect()
    }

    /// The receiver is alive: a PONG at `now`.
    fn pong(m: &mut Machine, now: Instant) {
        m.handle(frame(RECEIVER, NS_HEARTBEAT, &json!({"type": PONG})), now);
    }

    /// #149: YouTube does not tell that the user left a video, and answers IDLE when it is asked. The
    /// app is asked [`MEDIA_INTERVAL`] after its last status while its player has media.
    #[test]
    fn an_app_that_plays_is_asked_until_it_is_idle() {
        let now = t0();
        let mut m = following(now);
        assert_eq!(m.deadline(), Some(now + MEDIA_INTERVAL));
        let early = now + MEDIA_INTERVAL - ms(1);
        assert!(asked(&m.handle(Input::Tick, early)).is_empty());
        // A status the app sends by itself counts.
        for (state, at) in [
            ("PLAYING", secs(4)),
            ("PAUSED", secs(8)),
            ("BUFFERING", secs(12)),
        ] {
            let out = m.handle(frame("t1", NS_MEDIA, &media_status(0, 1, state)), now + at);
            assert!(asked(&out).is_empty(), "{state}");
            pong(&mut m, now + at);
        }
        let due = now + secs(12) + MEDIA_INTERVAL;
        let out = m.handle(Input::Tick, due);
        let [question] = asked(&out)[..] else {
            panic!("one question: {out:?}");
        };
        assert!(
            asked(&m.handle(Input::Tick, due + ms(1))).is_empty(),
            "once"
        );
        // The answer: the user left the video.
        let answer = media_status(question, 1, "IDLE");
        let out = m.handle(frame("t1", NS_MEDIA, &answer), due + ms(50));
        let media = states(&out).pop().and_then(|s| s.media).expect("media");
        assert_eq!(media.status.player_state, Some(PlayerState::Idle));
        for later in [secs(5), secs(10), secs(15)] {
            pong(&mut m, due + later);
            assert!(asked(&m.handle(Input::Tick, due + later)).is_empty());
        }
    }

    /// An app without a media session answers with an empty status: its media is over. An empty
    /// broadcast says nothing, as before.
    #[test]
    fn an_answer_without_a_media_session_ends_the_media() {
        let now = t0();
        let mut m = following(now);
        let empty = |id: u32| json!({"type": MEDIA_STATUS, "requestId": id, "status": []});
        m.handle(frame("t1", NS_MEDIA, &empty(0)), now + secs(1));
        assert!(m.state().media.is_some());
        let due = now + secs(1) + MEDIA_INTERVAL;
        let question = asked(&m.handle(Input::Tick, due))[0];
        let out = m.handle(frame("t1", NS_MEDIA, &empty(question)), due);
        let media = states(&out).pop().and_then(|s| s.media).expect("media");
        let idle = MediaStatus {
            player_state: Some(PlayerState::Idle),
            ..MediaStatus::default()
        };
        assert_eq!(media.status, idle);
        pong(&mut m, due + secs(6));
        assert!(asked(&m.handle(Input::Tick, due + secs(6))).is_empty());
        // The app plays again.
        let again = media_status(0, 2, "PLAYING");
        m.handle(frame("t1", NS_MEDIA, &again), due + secs(7));
        let media = m.state().media.as_ref();
        assert!(media.is_some_and(|media| media.status.is_active()));
    }

    /// The position is valid from the message that had it, not from an answer without one. When the
    /// player goes on or stops, the last position counts from then on.
    #[test]
    fn a_status_without_a_position_does_not_renew_it() {
        let now = t0();
        let mut m = following(now);
        for (state, at, valid) in [
            ("PLAYING", secs(4), now),
            ("PAUSED", secs(5), now + secs(5)),
            ("PAUSED", secs(6), now + secs(5)),
            ("PLAYING", secs(9), now + secs(9)),
        ] {
            let entry = json!({"mediaSessionId": 1, "playerState": state});
            let status = json!({"type": MEDIA_STATUS, "requestId": 0, "status": [entry]});
            m.handle(frame("t1", NS_MEDIA, &status), now + at);
            let taken = m.state().media.as_ref().map(|media| media.taken);
            assert_eq!(taken, Some(valid), "{state} after {at:?}");
        }
    }

    /// An app that refuses the question or does not answer is asked again, and never in a circle.
    #[test]
    fn an_app_that_does_not_answer_is_asked_again_later() {
        let now = t0();
        let mut m = following(now);
        let first = now + MEDIA_INTERVAL;
        let question = asked(&m.handle(Input::Tick, first))[0];
        let refused = json!({"type": "INVALID_REQUEST", "requestId": question});
        assert!(asked(&m.handle(frame("t1", NS_MEDIA, &refused), first)).is_empty());
        let second = first + MEDIA_INTERVAL;
        assert!(asked(&m.handle(Input::Tick, second - ms(1))).is_empty());
        assert_eq!(asked(&m.handle(Input::Tick, second)).len(), 1);
        // No answer: the next question comes when the time of this one is over.
        let third = second + REQUEST_TIMEOUT;
        pong(&mut m, third - ms(1));
        assert!(asked(&m.handle(Input::Tick, third - ms(1))).is_empty());
        assert_eq!(asked(&m.handle(Input::Tick, third)).len(), 1);
        assert!(m.state().media.is_some(), "what was reported stays");
    }

    #[test]
    fn a_refused_join_takes_broadcasts_at_once() {
        let now = t0();
        let mut m = ready(now);
        let join = report_app(&mut m, "t1", "s1", now);
        let refused =
            json!({"type": "INVALID_REQUEST", "requestId": join, "reason": "INVALID_COMMAND"});
        m.handle(frame("t1", NS_MEDIA, &refused), now);
        let out = m.handle(frame("t1", NS_MEDIA, &media_status(0, 1, "PLAYING")), now);
        assert_eq!(states(&out).len(), 1);
    }

    #[test]
    fn the_media_status_names_its_origin_and_time_and_is_merged() {
        let now = t0();
        let mut m = following(now);
        let media = m.state().media.clone().expect("media");
        assert_eq!(
            (media.transport.as_str(), media.session.as_str()),
            ("t1", "s1")
        );
        assert_eq!(media.taken, now);
        assert_eq!(media.status.current_time, Some(12.5));

        // A report with the position only keeps the rest.
        let later = now + secs(4);
        let position =
            json!({"type": MEDIA_STATUS, "requestId": 0, "status": [{"currentTime": 16.5}]});
        let out = m.handle(frame("t1", NS_MEDIA, &position), later);
        let media = states(&out).pop().and_then(|s| s.media).expect("media");
        assert_eq!(media.taken, later);
        assert_eq!(media.status.current_time, Some(16.5));
        assert_eq!(media.status.duration, Some(100.0));
        assert_eq!(media.status.media_session_id, Some(1));
        assert_eq!(
            media.status.metadata.and_then(|m| m.title),
            Some("Title".to_owned())
        );
    }

    #[test]
    fn a_media_status_without_a_followed_app_is_dropped() {
        let now = t0();
        let mut m = ready(now);
        let out = m.handle(frame("t1", NS_MEDIA, &media_status(0, 1, "PLAYING")), now);
        assert!(out.is_empty(), "{out:?}");
        // A receiver status from an app is not the receiver's.
        let out = m.handle(
            frame(
                "t1",
                NS_RECEIVER,
                &receiver_status(0, &app("t1", "s1", SPOTIFY)),
            ),
            now,
        );
        assert!(out.is_empty(), "{out:?}");
    }

    // --- 3.5: requests -----------------------------------------------------------------------

    #[test]
    fn request_numbers_count_up_from_one() {
        let now = t0();
        let mut m = connected(now);
        let ids: Vec<u32> = (1..=3)
            .flat_map(|id| sent(&m.handle(Input::Request(id, Request::SetMuted(true)), now)))
            .map(|s| s.id())
            .collect();
        // 1 was the receiver GET_STATUS of the start.
        assert_eq!(ids, [2, 3, 4]);
    }

    #[test]
    fn at_most_sixteen_requests_of_the_caller_are_pending() {
        let now = t0();
        let mut m = ready(now);
        for id in 0..COMMAND_QUEUE as u64 {
            let out = m.handle(Input::Request(id, Request::SetVolume(0.5)), now);
            assert_eq!(sent(&out).len(), 1);
        }
        assert_eq!(m.pending_requests(), COMMAND_QUEUE);
        let out = m.handle(Input::Request(99, Request::SetVolume(0.5)), now);
        assert!(sent(&out).is_empty());
        let error = only_reply(out, 99).expect_err("refused");
        assert_eq!(error.kind(), ErrorKind::InvalidRequest);
        assert_eq!(m.pending_requests(), COMMAND_QUEUE);
    }

    #[test]
    fn an_answer_is_matched_by_number_and_namespace() {
        let now = t0();
        let mut m = ready(now);
        let out = m.handle(Input::Request(7, Request::SetVolume(0.3)), now);
        let id = sent(&out)[0].id();
        // The same number on the media namespace, and another number: no answer.
        let out = m.handle(
            frame(RECEIVER, NS_MEDIA, &media_status(id, 1, "PLAYING")),
            now,
        );
        assert!(replies(out).is_empty());
        let out = m.handle(status_from_receiver(id + 1, &json!([])), now);
        assert!(replies(out).is_empty());
        // The status type of the namespace with the number: success, and taken as status.
        let mut answer = receiver_status(id, &json!([]));
        answer["status"]["volume"]["level"] = json!(0.3);
        let out = m.handle(frame(RECEIVER, NS_RECEIVER, &answer), now);
        assert_eq!(states(&out).len(), 1);
        only_reply(out, 7).expect("success");
        assert_eq!(m.pending_requests(), 0);
    }

    /// Spec "Refused".
    #[test]
    fn an_error_answer_fails_the_request_as_refused() {
        let now = t0();
        let mut m = following(now);
        let out = m.handle(Input::Request(3, Request::Seek(30.0)), now);
        let id = sent(&out)[0].id();
        let refusal = json!({"type": "INVALID_REQUEST", "requestId": id, "reason": "INVALID_MEDIA_SESSION_ID"});
        let out = m.handle(frame("t1", NS_MEDIA, &refusal), now);
        assert!(end(&out).is_none());
        let error = only_reply(out, 3).expect_err("refused");
        assert_eq!(error.kind(), ErrorKind::Refused);
        assert!(
            matches!(&error, Error::Refused { kind, reason } if kind == "INVALID_REQUEST"
                && reason.as_deref() == Some("INVALID_MEDIA_SESSION_ID")),
            "{error:?}"
        );
    }

    /// Spec "No answer".
    #[test]
    fn a_request_without_an_answer_fails_and_the_connection_stays() {
        let now = t0();
        let mut m = ready(now);
        m.handle(Input::Request(4, Request::SetVolume(0.2)), now + secs(1));
        m.handle(
            frame(RECEIVER, NS_HEARTBEAT, &json!({"type": PONG})),
            now + secs(9),
        );
        assert_eq!(m.deadline(), Some(now + secs(10)), "the next PING");
        m.handle(Input::Tick, now + secs(10));
        assert_eq!(m.deadline(), Some(now + secs(11)), "the request");
        assert!(replies(m.handle(Input::Tick, now + ms(10_999))).is_empty());
        let out = m.handle(Input::Tick, now + secs(11));
        assert!(end(&out).is_none());
        let error = only_reply(out, 4).expect_err("timed out");
        assert!(matches!(error, Error::Timeout(d) if d == REQUEST_TIMEOUT));
        assert!(m.is_ready());
    }

    /// Spec "Nothing plays".
    #[test]
    fn a_seek_without_a_media_session_sends_nothing() {
        let now = t0();
        let no_session = json!({"type": MEDIA_STATUS, "requestId": 0, "status": []});
        let no_app = ready(now);
        let mut not_answered = ready(now);
        report_app(&mut not_answered, "t1", "s1", now);
        let mut idle = ready(now);
        let join = report_app(&mut idle, "t1", "s1", now);
        let mut answer = no_session.clone();
        answer["requestId"] = json!(join);
        idle.handle(frame("t1", NS_MEDIA, &answer), now);
        assert!(idle.state().media.is_some());
        for mut m in [no_app, not_answered, idle] {
            let out = m.handle(Input::Request(5, Request::Seek(10.0)), now);
            assert!(sent(&out).is_empty());
            let error = only_reply(out, 5).expect_err("no media session");
            assert_eq!(error.kind(), ErrorKind::NoMediaSession);
        }
    }

    #[test]
    fn a_seek_names_the_media_session_and_keeps_the_player_state() {
        let now = t0();
        let mut m = following(now);
        let out = m.handle(Input::Request(6, Request::Seek(42.5)), now);
        let seek = sent(&out).pop().expect("a SEEK");
        assert_eq!(
            seek.payload,
            json!({
                "type": "SEEK",
                "requestId": seek.id(),
                "mediaSessionId": 1,
                "sessionId": "s1",
                "currentTime": 42.5,
            })
        );
        assert_eq!(seek.destination, "t1");
        assert!(seek.payload.get("resumeState").is_none(), "D-CI-8");
        let out = m.handle(
            frame("t1", NS_MEDIA, &media_status(seek.id(), 1, "PAUSED")),
            now,
        );
        assert_eq!(states(&out).len(), 1, "the answer is a status");
        only_reply(out, 6).expect("success");
    }

    #[test]
    fn values_that_cannot_be_sent_are_refused() {
        let now = t0();
        let mut m = following(now);
        for request in [
            Request::Seek(-1.0),
            Request::Seek(f64::NAN),
            Request::Seek(f64::INFINITY),
            Request::SetVolume(f64::NAN),
            Request::SetVolume(f64::NEG_INFINITY),
        ] {
            let out = m.handle(Input::Request(8, request.clone()), now);
            assert!(sent(&out).is_empty(), "{request:?}");
            let error = only_reply(out, 8).expect_err("invalid");
            assert_eq!(error.kind(), ErrorKind::InvalidRequest, "{request:?}");
        }
    }

    /// Spec "Above the range".
    #[test]
    fn the_volume_is_set_on_the_receiver_as_a_fraction() {
        let now = t0();
        let mut m = ready(now);
        for (request, volume) in [
            (Request::SetVolume(1.05), json!({"level": 1.0})),
            (Request::SetVolume(-0.5), json!({"level": 0.0})),
            (Request::SetVolume(-0.0), json!({"level": 0.0})),
            (Request::SetVolume(0.25), json!({"level": 0.25})),
            (Request::SetMuted(true), json!({"muted": true})),
            (Request::SetMuted(false), json!({"muted": false})),
        ] {
            let out = m.handle(Input::Request(1, request.clone()), now);
            let set = sent(&out).pop().expect("a SET_VOLUME");
            assert_eq!(
                set.short(),
                (RECEIVER, NS_RECEIVER, SET_VOLUME),
                "{request:?}"
            );
            assert_eq!(
                set.payload,
                json!({"type": "SET_VOLUME", "requestId": set.id(), "volume": volume}),
                "{request:?}"
            );
            assert!(!set.payload.to_string().contains("-0"), "{request:?}");
        }
    }

    #[test]
    fn a_refresh_asks_the_receiver_and_the_followed_app() {
        let now = t0();
        let mut m = ready(now);
        let out = m.handle(Input::Request(1, Request::Refresh), now);
        expect_kinds(&out, &[(RECEIVER, NS_RECEIVER, GET_STATUS)]);
        let id = sent(&out)[0].id();
        only_reply(m.handle(status_from_receiver(id, &json!([])), now), 1).expect("success");

        let mut m = following(now);
        let out = m.handle(Input::Request(2, Request::Refresh), now);
        expect_kinds(
            &out,
            &[
                (RECEIVER, NS_RECEIVER, GET_STATUS),
                ("t1", NS_MEDIA, GET_STATUS),
            ],
        );
        let media = sent(&out)[1].id();
        let out = m.handle(
            frame("t1", NS_MEDIA, &media_status(media, 1, "PAUSED")),
            now,
        );
        assert_eq!(states(&out).len(), 1, "the answer is taken");
        assert!(
            replies(out).is_empty(),
            "the reply comes with the receiver's answer"
        );
    }

    #[test]
    fn the_end_fails_every_pending_request_and_every_later_one() {
        let now = t0();
        let mut m = following(now);
        m.handle(Input::Request(1, Request::SetVolume(0.5)), now);
        m.handle(Input::Request(2, Request::Seek(3.0)), now);
        let out = m.handle(Input::Ended(Error::ConnectionClosed), now);
        assert!(matches!(out.last(), Some(Output::End(_))), "{out:?}");
        let failed = replies(out);
        assert_eq!(failed.iter().map(|(id, _)| *id).collect::<Vec<_>>(), [1, 2]);
        for (_, result) in failed {
            assert_eq!(result.expect_err("failed").kind(), ErrorKind::Lost);
        }
        assert_eq!(m.deadline(), None);
        let out = m.handle(Input::Request(3, Request::Refresh), now);
        assert_eq!(
            only_reply(out, 3).expect_err("ended").kind(),
            ErrorKind::Lost
        );
        for input in [
            Input::Tick,
            Input::Close,
            Input::Connected,
            Input::Ended(Error::Closed),
        ] {
            assert!(m.handle(input, now + secs(60)).is_empty());
        }
    }

    // --- 3.6: closing ------------------------------------------------------------------------

    /// Ported from PyChromecast 14.1.1, tests/test_socket_client.py::test_cleanup_closes_all_channels
    #[test]
    fn cleanup_closes_all_channels() {
        let now = t0();
        let mut m = following(now);
        let out = m.handle(Input::Close, now);
        let closes: Vec<(String, String, Value)> = sent(&out)
            .into_iter()
            .map(|s| (s.destination, s.namespace, s.payload))
            .collect();
        let expected: Vec<(String, String, Value)> = [RECEIVER, "t1"]
            .into_iter()
            .map(|dest| {
                (
                    dest.to_owned(),
                    NS_CONNECTION.to_owned(),
                    json!({"type": "CLOSE", "origin": {}}),
                )
            })
            .collect();
        assert_eq!(closes, expected);
        assert!(
            matches!(out.last(), Some(Output::End(Error::Closed))),
            "{out:?}"
        );
        assert!(m.channels.is_empty());
        assert!(m.handle(Input::Close, now).is_empty());
    }

    #[test]
    fn close_follows_the_order_the_connections_were_opened() {
        let now = t0();
        let mut m = following(now);
        // The receiver closes receiver-0, which is opened again after t1.
        m.handle(frame(RECEIVER, NS_CONNECTION, &json!({"type": CLOSE})), now);
        let out = m.handle(Input::Close, now);
        expect_kinds(
            &out,
            &[
                ("t1", NS_CONNECTION, CLOSE),
                (RECEIVER, NS_CONNECTION, CLOSE),
            ],
        );
    }

    #[test]
    fn close_before_the_connection_sends_nothing() {
        let now = t0();
        let mut m = Machine::new(Options::default(), now);
        let out = m.handle(Input::Close, now);
        assert!(
            matches!(out.as_slice(), [Output::End(Error::Closed)]),
            "{out:?}"
        );
    }

    #[test]
    fn debug_shows_no_frame() {
        let input = frame(
            RECEIVER,
            NS_MEDIA,
            &json!({"type": "MEDIA_STATUS", "secret": "token"}),
        );
        assert!(!format!("{input:?}").contains("token"));
        let now = t0();
        let mut m = connected(now);
        let out = m.handle(frame(RECEIVER, NS_HEARTBEAT, &json!({"type": PING})), now);
        let text = format!("{out:?}");
        assert!(
            text.starts_with("[Send(") && !text.contains("PONG"),
            "{text}"
        );
    }

    // --- 3.7, 3.8: properties ----------------------------------------------------------------

    mod properties {
        use super::*;
        use proptest::prelude::*;
        use std::collections::HashSet;

        /// What the client must never send (spec "The client only observes").
        const FORBIDDEN: [&str; 4] = ["LAUNCH", "LOAD", "STOP", "QUEUE_"];

        #[derive(Debug, Clone)]
        enum Step {
            Connected,
            Bytes(Vec<u8>),
            Message(&'static str, &'static str, Value),
            Request(Request),
            Advance(u64),
            Close,
            Ended,
        }

        fn source() -> impl Strategy<Value = &'static str> {
            prop::sample::select(vec![RECEIVER, "t1", "t2"])
        }

        fn receiver_message() -> impl Strategy<Value = Value> {
            let apps = prop_oneof![
                1 => Just(json!([])),
                6 => (
                    prop::sample::select(vec!["t1", "t2"]),
                    prop::sample::select(vec!["s1", "s2"]),
                    prop::sample::select(vec![SPOTIFY, AUDIBLE]),
                    proptest::bool::weighted(0.85),
                )
                    .prop_map(|(transport, session, app_id, media)| {
                        let mut apps = app(transport, session, app_id);
                        if !media {
                            apps[0]["namespaces"] = json!([]);
                        }
                        apps
                    }),
            ];
            (0..12u32, apps).prop_map(|(id, apps)| receiver_status(id, &apps))
        }

        fn media_message() -> impl Strategy<Value = Value> {
            (
                prop_oneof![3 => Just(0u32), 4 => 1..40u32],
                0..3i64,
                prop::sample::select(vec!["PLAYING", "PAUSED", "IDLE", "BUFFERING"]),
            )
                .prop_map(|(id, session, state)| media_status(id, session, state))
        }

        fn refusal() -> impl Strategy<Value = Value> {
            (
                1..40u32,
                prop::sample::select(vec![
                    "INVALID_REQUEST",
                    "LOAD_FAILED",
                    "INVALID_PLAYER_STATE",
                ]),
            )
                .prop_map(|(id, kind)| json!({"type": kind, "requestId": id, "reason": "X"}))
        }

        fn message() -> impl Strategy<Value = Step> {
            prop_oneof![
                4 => receiver_message().prop_map(|v| Step::Message(RECEIVER, NS_RECEIVER, v)),
                6 => (source(), media_message()).prop_map(|(s, v)| Step::Message(s, NS_MEDIA, v)),
                2 => (source(), refusal(), proptest::bool::ANY).prop_map(|(s, v, media)| {
                    Step::Message(s, if media { NS_MEDIA } else { NS_RECEIVER }, v)
                }),
                3 => Just(Step::Message(RECEIVER, NS_HEARTBEAT, json!({"type": PONG}))),
                1 => Just(Step::Message(RECEIVER, NS_HEARTBEAT, json!({"type": PING}))),
                1 => source().prop_map(|s| Step::Message(s, NS_CONNECTION, json!({"type": CLOSE}))),
                1 => source().prop_map(|s| Step::Message(s, "urn:x-cast:com.example", json!({"type": "X"}))),
            ]
        }

        fn number() -> impl Strategy<Value = f64> {
            prop_oneof![
                6 => -10.0..1_000.0f64,
                1 => Just(f64::NAN),
                1 => Just(f64::INFINITY),
                1 => Just(-0.0),
            ]
        }

        fn request() -> impl Strategy<Value = Request> {
            prop_oneof![
                3 => number().prop_map(Request::Seek),
                3 => number().prop_map(|n| Request::SetVolume(n / 500.0)),
                1 => proptest::bool::ANY.prop_map(Request::SetMuted),
                2 => Just(Request::Refresh),
            ]
        }

        fn step() -> impl Strategy<Value = Step> {
            prop_oneof![
                1 => Just(Step::Connected),
                1 => proptest::collection::vec(any::<u8>(), 0..48).prop_map(Step::Bytes),
                12 => message(),
                6 => request().prop_map(Step::Request),
                4 => (0..3_000u64).prop_map(Step::Advance),
                1 => (0..25_000u64).prop_map(Step::Advance),
                1 => Just(Step::Close),
                1 => Just(Step::Ended),
            ]
        }

        fn input(step: Step) -> Input {
            match step {
                Step::Connected => Input::Connected,
                Step::Bytes(bytes) => Input::Frame(bytes.into()),
                Step::Message(source, namespace, payload) => frame(source, namespace, &payload),
                Step::Request(_) | Step::Advance(_) => Input::Tick,
                Step::Close => Input::Close,
                Step::Ended => Input::Ended(Error::ConnectionClosed),
            }
        }

        /// Checks one message the machine sent against the allowed list of the spec.
        fn check_sent(sent: &Sent, followed: &[Option<String>]) -> Result<(), TestCaseError> {
            let kind = sent.kind();
            prop_assert!(
                !FORBIDDEN.iter().any(|f| kind.starts_with(f)),
                "forbidden: {:?}",
                sent.short()
            );
            let allowed = match (sent.namespace.as_str(), kind) {
                (NS_CONNECTION, CONNECT | CLOSE) => true,
                (NS_HEARTBEAT, PING | PONG) | (NS_RECEIVER, GET_STATUS | SET_VOLUME) => {
                    sent.destination == RECEIVER
                }
                (NS_MEDIA, GET_STATUS | SEEK) => followed.contains(&Some(sent.destination.clone())),
                _ => false,
            };
            prop_assert!(
                allowed,
                "not allowed: {:?}, followed {:?}",
                sent.short(),
                followed
            );
            Ok(())
        }

        proptest! {
            #![proptest_config(ProptestConfig::with_cases(512))]

            /// Arbitrary frames, requests, ticks and closes never panic, and every message the
            /// core sends is one the spec allows: never LAUNCH, LOAD, STOP or a queue type
            /// (design, Risks: passive only).
            ///
            /// And the bounds: at most 16 pending requests of the caller and 2 of the core; no
            /// deadline later than 20 s after the last PONG (or the start); a media status in
            /// the state always comes from the followed transport and session; every request
            /// is answered at most once; nothing after the end but failed replies.
            #[test]
            fn the_core_only_observes_and_keeps_its_bounds(
                start_following in proptest::bool::weighted(0.7),
                steps in proptest::collection::vec(step(), 0..80),
            ) {
                let prefix = [
                    Step::Connected,
                    Step::Message(RECEIVER, NS_RECEIVER, receiver_status(1, &app("t1", "s1", SPOTIFY))),
                    Step::Message("t1", NS_MEDIA, media_status(2, 1, "PLAYING")),
                ];
                let prefix = if start_following { &prefix[..] } else { &[] };
                let start = t0();
                let mut now = start;
                let mut m = Machine::new(Options::default(), now);
                let mut last_pong = now;
                let mut answered = HashSet::new();
                for (id, step) in (0u64..).zip(prefix.iter().cloned().chain(steps)) {
                    let ended_before = m.has_ended();
                    let opening = matches!(m.phase, Phase::Opening);
                    match &step {
                        Step::Advance(ms) => now += Duration::from_millis(*ms),
                        Step::Connected if opening => last_pong = now,
                        Step::Message(_, NS_HEARTBEAT, payload)
                            if !opening && payload["type"] == json!(PONG) => last_pong = now,
                        _ => {}
                    }
                    let input = match step {
                        Step::Request(request) => Input::Request(id, request),
                        other => input(other),
                    };
                    let before = m.follow.as_ref().map(|f| f.transport.clone());
                    let outputs = m.handle(input, now);

                    // The app before too: a question that is due is sent before the input is read.
                    let followed = [before, m.follow.as_ref().map(|f| f.transport.clone())];
                    for message in sent(&outputs) {
                        prop_assert!(!ended_before, "sent after the end");
                        check_sent(&message, &followed)?;
                    }
                    let ends = outputs.iter().filter(|o| matches!(o, Output::End(_))).count();
                    prop_assert!(ends <= 1);
                    if ends == 1 {
                        prop_assert!(!ended_before, "ended twice");
                        prop_assert!(matches!(outputs.last(), Some(Output::End(_))), "End is last");
                    }
                    if let Some(Output::State(state)) =
                        outputs.iter().rev().find(|o| matches!(o, Output::State(_)))
                    {
                        prop_assert_eq!(state, m.state());
                    }
                    for output in &outputs {
                        if let Output::Reply(request, result) = output {
                            prop_assert!(answered.insert(*request), "answered twice: {}", request);
                            if ended_before {
                                prop_assert!(result.is_err());
                            }
                        }
                    }
                    if ended_before {
                        prop_assert!(outputs.iter().all(|o| matches!(o, Output::Reply(_, Err(_)))));
                    }

                    prop_assert!(m.requests.callers() <= COMMAND_QUEUE);
                    prop_assert!(m.requests.core() <= 2);
                    if let Some(media) = &m.state().media {
                        let follow = m.follow.as_ref();
                        prop_assert!(follow.is_some(), "media without a followed app");
                        if let Some(follow) = follow {
                            prop_assert_eq!(&media.transport, &follow.transport);
                            prop_assert_eq!(&media.session, &follow.session);
                        }
                    }
                    match m.deadline() {
                        Some(deadline) => prop_assert!(deadline <= last_pong + PONG_TIMEOUT),
                        None => prop_assert!(m.has_ended()),
                    }
                }
            }
        }

        proptest! {
            #![proptest_config(ProptestConfig::with_cases(64))]

            /// Requests that are never answered never make more than 16 of the caller pending.
            #[test]
            fn requests_of_the_caller_stay_bounded(requests in proptest::collection::vec(request(), 0..60)) {
                let now = t0();
                let mut m = following(now);
                for (id, request) in (0u64..).zip(requests) {
                    m.handle(Input::Request(id, request), now);
                    prop_assert!(m.pending_requests() <= COMMAND_QUEUE);
                    prop_assert!(m.requests.core() <= 2);
                }
            }
        }
    }
}
