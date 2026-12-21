//! Liveness of an open connection (design D9 of the change adb-protocol), without I/O and
//! without a clock.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.
//!
//! ADB has no ping, and a TV that loses Wi-Fi in standby leaves the TCP connection half open.
//!
//! - After [`ROUND_TRIP_AFTER`] without received bytes, the core opens a stream to
//!   [`ROUND_TRIP_DESTINATION`], which no TV has. The TV answers `CLSE` without starting a
//!   process; an `OKAY` counts as an answer too, and the stream is closed at once. The time from
//!   the `OPEN` to the answer is an event.
//! - One round trip is on its way at a time. One that is not answered is given up with the
//!   opening of streams, after 10 s; the next one follows when the silence has lasted another
//!   [`ROUND_TRIP_AFTER`].
//! - [`IDLE_LIMIT`] without any received bytes: the connection is lost ([`Error::Idle`]).
//!   Bytes on any stream count, so a busy connection needs no round trip. Bytes count before
//!   the silence is checked: those the layer hands to the core late are a sign of life all the
//!   same, and do not end the connection.
//!
//! The round trip has a slot of its own beyond the [`MAX_STREAMS`](super::stream::MAX_STREAMS)
//! of the caller: with eight quiet long-running commands open, the TV is still asked, and the
//! caller never gets "busy" because of it.
//!
//! [`Error::Idle`]: crate::Error::Idle

use std::time::{Duration, Instant};

use super::stream::StreamId;

/// The silence after which a round trip is sent: 10 s.
pub const ROUND_TRIP_AFTER: Duration = Duration::from_secs(10);

/// The silence after which the connection is lost: 25 s.
pub const IDLE_LIMIT: Duration = Duration::from_secs(25);

/// The destination of the round trip: a service no TV has.
pub const ROUND_TRIP_DESTINATION: &str = "ping:";

/// The state of the round trip of one connection.
#[derive(Debug, Default)]
pub struct Liveness {
    /// The round trip on its way: its stream and when it was sent.
    pending: Option<(StreamId, Instant)>,
    /// When the last round trip was sent, or tried.
    last_sent: Option<Instant>,
}

impl Liveness {
    /// No round trip yet.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// When the connection is lost if nothing arrives.
    #[must_use]
    pub fn idle_deadline(last_received: Instant) -> Instant {
        last_received + IDLE_LIMIT
    }

    /// When the next round trip is due; `None` while one is on its way.
    #[must_use]
    pub fn round_trip_due(&self, last_received: Instant) -> Option<Instant> {
        if self.pending.is_some() {
            return None;
        }
        let since = self
            .last_sent
            .map_or(last_received, |sent| sent.max(last_received));
        Some(since + ROUND_TRIP_AFTER)
    }

    /// The earliest of the deadlines of liveness.
    #[must_use]
    pub fn deadline(&self, last_received: Instant) -> Instant {
        let idle = Self::idle_deadline(last_received);
        self.round_trip_due(last_received)
            .map_or(idle, |due| due.min(idle))
    }

    /// A round trip was sent on `stream` at `now`, or tried and not sent (`None`).
    pub fn sent(&mut self, stream: Option<StreamId>, now: Instant) {
        self.last_sent = Some(now);
        self.pending = stream.map(|stream| (stream, now));
    }

    /// Whether `stream` is the round trip's.
    #[must_use]
    pub fn is_round_trip(&self, stream: StreamId) -> bool {
        self.pending.is_some_and(|(s, _)| s == stream)
    }

    /// The round trip on `stream` was answered at `now`, or given up (`now` is `None`): returns
    /// its time if it was answered.
    pub fn answered(&mut self, stream: StreamId, now: Option<Instant>) -> Option<Duration> {
        let (_, sent) = self.pending.filter(|(s, _)| *s == stream)?;
        self.pending = None;
        now.map(|now| now.saturating_duration_since(sent))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::message::Message;
    use crate::core::stream::Streams;

    fn stream_id() -> StreamId {
        let mut streams = Streams::new(4096);
        let mut out: Vec<Message> = Vec::new();
        streams
            .open(ROUND_TRIP_DESTINATION, Instant::now(), &mut out)
            .expect("opens")
    }

    #[test]
    fn a_round_trip_is_due_after_10_seconds_of_silence() {
        let start = Instant::now();
        let mut liveness = Liveness::new();
        assert_eq!(
            liveness.round_trip_due(start),
            Some(start + ROUND_TRIP_AFTER)
        );
        assert_eq!(liveness.deadline(start), start + ROUND_TRIP_AFTER);
        let stream = stream_id();
        let sent = start + ROUND_TRIP_AFTER;
        liveness.sent(Some(stream), sent);
        assert!(liveness.is_round_trip(stream));
        // While it is on its way, only the silence limit counts.
        assert_eq!(liveness.round_trip_due(start), None);
        assert_eq!(liveness.deadline(start), start + IDLE_LIMIT);
        let answer = sent + Duration::from_millis(40);
        assert_eq!(
            liveness.answered(stream, Some(answer)),
            Some(Duration::from_millis(40))
        );
        assert!(!liveness.is_round_trip(stream));
        // The answer is received bytes: the next one is 10 s later.
        assert_eq!(
            liveness.round_trip_due(answer),
            Some(answer + ROUND_TRIP_AFTER)
        );
    }

    #[test]
    fn a_round_trip_that_is_given_up_is_followed_by_another_after_10_seconds() {
        let start = Instant::now();
        let mut liveness = Liveness::new();
        let stream = stream_id();
        let sent = start + ROUND_TRIP_AFTER;
        liveness.sent(Some(stream), sent);
        assert_eq!(liveness.answered(stream, None), None);
        // Counted from the round trip, as nothing was received since.
        assert_eq!(
            liveness.round_trip_due(start),
            Some(sent + ROUND_TRIP_AFTER)
        );
        // A round trip that could not be sent waits as long.
        liveness.sent(None, sent);
        assert_eq!(
            liveness.round_trip_due(start),
            Some(sent + ROUND_TRIP_AFTER)
        );
    }

    #[test]
    fn the_silence_limit_is_25_seconds() {
        let start = Instant::now();
        assert_eq!(
            Liveness::idle_deadline(start),
            start + Duration::from_secs(25)
        );
    }
}
