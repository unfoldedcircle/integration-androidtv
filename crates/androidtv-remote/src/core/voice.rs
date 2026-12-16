//! The voice part of the protocol core (design D6 of the change protocol-crate): the state of the
//! one voice session a connection can have, and how audio is cut into "voice payload" messages.
//!
//! The session machine in [`super::session`] owns the voice state and turns its decisions into
//! messages. Nothing here logs audio or message contents (design D11).
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use std::time::{Duration, Instant};

use super::session::RequestId;
use crate::Error;

/// Most audio bytes in one "voice payload" message. The TV closes the connection on larger ones.
pub const MAX_PAYLOAD: usize = 20 * 1024;

/// Fewest audio bytes in one "voice payload" message; a shorter piece is filled with zero bytes.
/// A SHIELD TV does not accept smaller payloads.
pub const MIN_PAYLOAD: usize = 8 * 1024;

/// How long a caller usually waits for the TV to begin a voice session (`voice-assistant` spec).
/// The session machine takes the limit with each start; this is the default a caller passes.
pub const DEFAULT_START_TIMEOUT: Duration = Duration::from_secs(2);

/// Cuts audio into the samples of "voice payload" messages: pieces of at most [`MAX_PAYLOAD`]
/// bytes, a piece shorter than [`MIN_PAYLOAD`] filled with zero bytes to that size. Empty audio
/// yields nothing.
///
/// The filling happens after the split, so the last piece of a long chunk is filled too.
pub fn payloads(audio: &[u8]) -> impl Iterator<Item = Vec<u8>> + '_ {
    audio.chunks(MAX_PAYLOAD).map(|piece| {
        let mut samples = Vec::with_capacity(piece.len().max(MIN_PAYLOAD));
        samples.extend_from_slice(piece);
        if samples.len() < MIN_PAYLOAD {
            samples.resize(MIN_PAYLOAD, 0);
        }
        samples
    })
}

/// The voice session of one connection: none, one being started, or one open. There is never
/// more than one.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) enum Voice {
    /// No session is open or being started.
    #[default]
    Idle,
    /// `KEYCODE_SEARCH` was sent; the TV has until `deadline` to send "voice begin".
    Starting {
        /// The request that started it, answered with the session identifier.
        request: RequestId,
        /// When the start fails.
        deadline: Instant,
        /// The caller's limit, for the error.
        timeout: Duration,
    },
    /// The TV began the session with this identifier.
    Open(i32),
    /// The connection ended; no session can be started any more.
    Ended,
}

impl Voice {
    /// Starts a session for `request`, if the TV granted voice and no session is open or being
    /// started.
    ///
    /// # Errors
    ///
    /// [`Error::VoiceNotGranted`] or [`Error::VoiceBusy`]; the state is unchanged.
    pub(crate) fn start(
        &mut self,
        granted: bool,
        request: RequestId,
        now: Instant,
        timeout: Duration,
    ) -> Result<(), Error> {
        if !granted {
            return Err(Error::VoiceNotGranted);
        }
        match self {
            Self::Idle => {
                *self = Self::Starting {
                    request,
                    deadline: now + timeout,
                    timeout,
                };
                Ok(())
            }
            Self::Starting { .. } | Self::Open(_) => Err(Error::VoiceBusy),
            Self::Ended => Err(Error::ConnectionClosed),
        }
    }

    /// The TV sent "voice begin" for `session`. Returns the request to answer when a start was
    /// waiting for it; the session is then open. Otherwise the message is not for us.
    pub(crate) fn begin(&mut self, session: i32) -> Option<RequestId> {
        match *self {
            Self::Starting { request, .. } => {
                *self = Self::Open(session);
                Some(request)
            }
            _ => None,
        }
    }

    /// Whether audio for `session` can be sent.
    ///
    /// # Errors
    ///
    /// [`Error::NoVoiceSession`] when `session` is not the open session.
    pub(crate) fn check_audio(&self, session: i32) -> Result<(), Error> {
        match self {
            Self::Open(open) if *open == session => Ok(()),
            _ => Err(Error::NoVoiceSession(session)),
        }
    }

    /// Ends `session`. Returns whether it was open, that is whether "voice end" has to be sent.
    /// Ending a session that is not open does nothing, so a second end sends nothing.
    pub(crate) fn end(&mut self, session: i32) -> bool {
        if *self == Self::Open(session) {
            *self = Self::Idle;
            true
        } else {
            false
        }
    }

    /// The start fails when its deadline has passed. Returns the request and its limit; no
    /// session is left.
    pub(crate) fn expire(&mut self, now: Instant) -> Option<(RequestId, Duration)> {
        match *self {
            Self::Starting {
                request,
                deadline,
                timeout,
            } if now >= deadline => {
                *self = Self::Idle;
                Some((request, timeout))
            }
            _ => None,
        }
    }

    /// The connection ended: the session ends, and so does a start, whose request is returned.
    pub(crate) fn connection_ended(&mut self) -> Option<RequestId> {
        let pending = match *self {
            Self::Starting { request, .. } => Some(request),
            _ => None,
        };
        *self = Self::Ended;
        pending
    }

    /// When a start fails, while one is waiting.
    pub(crate) fn deadline(&self) -> Option<Instant> {
        match *self {
            Self::Starting { deadline, .. } => Some(deadline),
            _ => None,
        }
    }

    /// The open session, if there is one.
    pub(crate) fn open(&self) -> Option<i32> {
        match *self {
            Self::Open(session) => Some(session),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ErrorKind;

    fn sizes(audio: &[u8]) -> Vec<usize> {
        payloads(audio).map(|p| p.len()).collect()
    }

    /// Spec "Audio is sent in pieces of limited size", scenario "50000 bytes".
    #[test]
    fn fifty_thousand_bytes_are_sent_as_three_payloads() {
        assert_eq!(sizes(&[7; 50_000]), [20_480, 20_480, 9_040]);
    }

    /// Spec "Audio is sent in pieces of limited size", scenario "Short audio".
    #[test]
    fn short_audio_is_filled_with_zero_bytes() {
        let audio = [7u8; 3_000];
        let all: Vec<Vec<u8>> = payloads(&audio).collect();
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].len(), 8_192);
        assert_eq!(&all[0][..3_000], &audio[..]);
        assert!(all[0][3_000..].iter().all(|&b| b == 0));
    }

    #[test]
    fn empty_audio_yields_nothing() {
        assert_eq!(payloads(&[]).count(), 0);
    }

    #[test]
    fn the_last_piece_of_a_long_chunk_is_filled_too() {
        assert_eq!(sizes(&[1; MAX_PAYLOAD + 1]), [MAX_PAYLOAD, MIN_PAYLOAD]);
    }

    fn base() -> Instant {
        // Tests may read the clock; the core itself never does.
        Instant::now()
    }

    #[test]
    fn a_start_is_refused_without_voice_or_while_one_is_open_or_starting() {
        let now = base();
        let limit = DEFAULT_START_TIMEOUT;
        let mut voice = Voice::default();
        let refused = voice.start(false, 1, now, limit).expect_err("not granted");
        assert!(matches!(refused, Error::VoiceNotGranted));
        assert_eq!(voice, Voice::Idle);

        voice.start(true, 1, now, limit).expect("starts");
        let busy = voice.start(true, 2, now, limit).expect_err("starting");
        assert!(matches!(busy, Error::VoiceBusy));
        assert_eq!(busy.kind(), ErrorKind::InvalidRequest);

        assert_eq!(voice.begin(9), Some(1));
        assert!(matches!(
            voice.start(true, 3, now, limit),
            Err(Error::VoiceBusy)
        ));
        assert_eq!(voice.open(), Some(9));
    }

    #[test]
    fn a_start_expires_at_its_deadline_and_leaves_no_session() {
        let now = base();
        let limit = Duration::from_millis(500);
        let mut voice = Voice::default();
        voice.start(true, 4, now, limit).expect("starts");
        assert_eq!(voice.deadline(), Some(now + limit));
        assert_eq!(voice.expire(now + limit - Duration::from_millis(1)), None);
        assert_eq!(voice.expire(now + limit), Some((4, limit)));
        assert_eq!(voice, Voice::Idle);
        assert_eq!(voice.deadline(), None);
        // A late "voice begin" finds no start.
        assert_eq!(voice.begin(3), None);
    }

    #[test]
    fn audio_needs_the_open_session_and_end_works_once() {
        let mut voice = Voice::Open(5);
        voice.check_audio(5).expect("open");
        assert!(matches!(
            voice.check_audio(6),
            Err(Error::NoVoiceSession(6))
        ));
        assert!(!voice.end(6));
        assert!(voice.end(5));
        assert!(!voice.end(5));
        assert!(matches!(
            voice.check_audio(5),
            Err(Error::NoVoiceSession(5))
        ));
    }

    #[test]
    fn the_end_of_the_connection_ends_the_voice_session_for_good() {
        let now = base();
        let mut voice = Voice::default();
        voice
            .start(true, 8, now, DEFAULT_START_TIMEOUT)
            .expect("starts");
        assert_eq!(voice.connection_ended(), Some(8));
        assert!(voice.start(true, 9, now, DEFAULT_START_TIMEOUT).is_err());
        let mut open = Voice::Open(1);
        assert_eq!(open.connection_ended(), None);
        assert!(open.check_audio(1).is_err());
    }
}
