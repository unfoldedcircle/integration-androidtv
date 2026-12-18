//! The voice part of the protocol core (design D6 of the change protocol-crate): the state of the
//! one voice session a connection can have, its audio configuration, and how audio is cut into
//! "voice payload" messages.
//!
//! Two ways to send audio ([`VoiceConfig`]):
//!
//! - **Raw**, the default: "voice begin" carries the sample rate, mono and 16-bit; the audio goes
//!   as raw bytes in field 31, in chunks of a fixed even size (200 bytes by default), without
//!   padding. This follows the maintainers' analysis of Android TV Remote Service 7.1
//!   (2026-12-17), not yet tested on a TV.
//! - **Legacy**: what androidtvremote2 does, kept for comparison. "Voice begin" carries no audio
//!   configuration (the TV assumes 8 kHz), and each piece of audio is wrapped in androidtvremote2's
//!   `RemoteVoicePayload` message (`LegacyVoicePayload`) of 8,192 to 20,480 bytes of samples.
//!   The TV does not know that message and plays the wrapper's header as audio.
//!
//! The session machine in [`super::session`] owns the voice state and turns its decisions into
//! messages. Nothing here logs audio or message contents (design D11).
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use std::fmt;
use std::time::{Duration, Instant};

use prost::Message;

use super::session::RequestId;
use crate::Error;
use crate::keycode::KeyCode;
use crate::proto::remote::{RemoteKeyCode, RemoteVoiceBegin};

/// Legacy: most audio bytes in one "voice payload" message. androidtvremote2 says the TV closes
/// the connection on larger ones.
pub const MAX_PAYLOAD: usize = 20 * 1024;

/// Legacy: fewest audio bytes in one "voice payload" message; a shorter piece is filled with zero
/// bytes. androidtvremote2 says a SHIELD TV does not accept smaller payloads.
pub const MIN_PAYLOAD: usize = 8 * 1024;

/// How long a caller usually waits for the TV to begin a voice session (`voice-assistant` spec).
/// The session machine takes the limit with each start; this is the default a caller passes.
pub const DEFAULT_START_TIMEOUT: Duration = Duration::from_secs(2);

/// The sample rates the TV takes: 48000 must be a multiple of the rate. 44100 and 32000 are not
/// checked by the TV when the session starts and probably crash its remote service at the first
/// audio, so they are refused here.
pub const SAMPLE_RATES: [u32; 5] = [8_000, 12_000, 16_000, 24_000, 48_000];

/// The default sample rate, after the analysis of remote service 7.1.
pub const DEFAULT_SAMPLE_RATE: u32 = 16_000;

/// Audio bytes in one raw "voice payload" message by default: 6.25 ms at 16 kHz, after the
/// analysis of remote service 7.1.
pub const DEFAULT_CHUNK: usize = 200;

/// Most audio bytes in one raw "voice payload" message. The analysis found no limit; this is the
/// largest size androidtvremote2 sends.
pub const MAX_CHUNK: usize = MAX_PAYLOAD;

/// The sample rate the TV assumes when "voice begin" carries none, as in the legacy mode.
pub const LEGACY_SAMPLE_RATE: u32 = 8_000;

/// Push-to-talk needs a sample rate that divides this one.
pub const PUSH_TO_TALK_RATE_BASE: u32 = 16_000;

/// Android's `AudioFormat.CHANNEL_IN_MONO`, the only channel configuration the TV takes.
pub const CHANNEL_IN_MONO: i32 = 16;

/// Android's `AudioFormat.ENCODING_PCM_16BIT`, the only audio format the TV takes.
pub const ENCODING_PCM_16BIT: i32 = 2;

/// Legacy: cuts audio into the samples of "voice payload" messages: pieces of at most
/// [`MAX_PAYLOAD`] bytes, a piece shorter than [`MIN_PAYLOAD`] filled with zero bytes to that size.
/// Empty audio yields nothing.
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

/// Raw audio: the sample rate the TV is told and the size of each "voice payload" message.
/// Always mono and 16-bit. Built with [`RawConfig::new`], which refuses what the TV does not take.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RawConfig {
    sample_rate: u32,
    chunk: usize,
}

impl RawConfig {
    /// A configuration of `sample_rate` Hz in chunks of `chunk` bytes.
    ///
    /// # Errors
    ///
    /// [`Error::InvalidVoiceConfig`] for a rate not in [`SAMPLE_RATES`], or a chunk that is odd,
    /// empty or larger than [`MAX_CHUNK`]: the TV drops the odd byte of each message.
    pub fn new(sample_rate: u32, chunk: usize) -> Result<Self, Error> {
        if !SAMPLE_RATES.contains(&sample_rate) {
            let why = if matches!(sample_rate, 44_100 | 32_000) {
                " (it probably crashes the TV's remote service)"
            } else {
                ""
            };
            return Err(Error::InvalidVoiceConfig(format!(
                "sample rate {sample_rate} Hz is not one of 8000, 12000, 16000, 24000, 48000{why}"
            )));
        }
        if chunk == 0 || chunk % 2 == 1 || chunk > MAX_CHUNK {
            return Err(Error::InvalidVoiceConfig(format!(
                "chunk size {chunk} is not an even number of bytes from 2 to {MAX_CHUNK}"
            )));
        }
        Ok(Self { sample_rate, chunk })
    }

    /// The sample rate in Hz.
    #[must_use]
    pub const fn sample_rate(self) -> u32 {
        self.sample_rate
    }

    /// The audio bytes in one message.
    #[must_use]
    pub const fn chunk(self) -> usize {
        self.chunk
    }
}

impl Default for RawConfig {
    /// 16 kHz in chunks of 200 bytes, after the analysis of remote service 7.1.
    fn default() -> Self {
        Self {
            sample_rate: DEFAULT_SAMPLE_RATE,
            chunk: DEFAULT_CHUNK,
        }
    }
}

/// How the audio of a voice session is sent. See the module documentation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VoiceConfig {
    /// The audio configuration in "voice begin", raw audio in chunks of a fixed size.
    Raw(RawConfig),
    /// As androidtvremote2: no audio configuration (8 kHz), audio wrapped, 8 to 20 KB per message.
    Legacy,
}

impl Default for VoiceConfig {
    fn default() -> Self {
        Self::Raw(RawConfig::default())
    }
}

impl VoiceConfig {
    /// The sample rate the TV takes the audio for.
    #[must_use]
    pub const fn sample_rate(self) -> u32 {
        match self {
            Self::Raw(raw) => raw.sample_rate,
            Self::Legacy => LEGACY_SAMPLE_RATE,
        }
    }

    /// The client's "voice begin" for `session`.
    pub(crate) fn begin(self, session: i32) -> RemoteVoiceBegin {
        match self {
            Self::Raw(raw) => RemoteVoiceBegin {
                session_id: Some(session),
                // One of SAMPLE_RATES, all far below i32::MAX.
                sample_rate: Some(i32::try_from(raw.sample_rate).unwrap_or(i32::MAX)),
                channel_config: Some(CHANNEL_IN_MONO),
                audio_format: Some(ENCODING_PCM_16BIT),
                // PCM.
                codec: None,
            },
            Self::Legacy => RemoteVoiceBegin {
                session_id: Some(session),
                ..RemoteVoiceBegin::default()
            },
        }
    }

    /// Whether push-to-talk can use it: its sample rate divides 16000.
    const fn suits_push_to_talk(self) -> bool {
        PUSH_TO_TALK_RATE_BASE.is_multiple_of(self.sample_rate())
    }
}

/// What makes the TV start listening.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VoiceTrigger {
    /// A short press of this key, after which the TV asks for a session. `KEYCODE_SEARCH` by
    /// default; `KEYCODE_ASSIST` and `KEYCODE_VOICE_ASSIST` open the assistant too.
    Key(KeyCode),
    /// Push-to-talk: the client begins a session of its own, with a negative identifier and
    /// without a key press. Needs the feature [`Features::PTT_ASSISTANT`](super::session::Features).
    PushToTalk,
}

impl Default for VoiceTrigger {
    fn default() -> Self {
        Self::Key(RemoteKeyCode::KeycodeSearch.into())
    }
}

/// How to start a voice session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VoiceStart {
    /// What makes the TV listen.
    pub trigger: VoiceTrigger,
    /// How the audio is sent.
    pub config: VoiceConfig,
    /// How long the TV may take to ask for the session after the key. Push-to-talk does not wait.
    pub timeout: Duration,
}

impl Default for VoiceStart {
    /// The search key, raw audio at 16 kHz in 200-byte chunks, and a limit of 2 s.
    fn default() -> Self {
        Self {
            trigger: VoiceTrigger::default(),
            config: VoiceConfig::default(),
            timeout: DEFAULT_START_TIMEOUT,
        }
    }
}

/// What the TV did about voice, besides beginning a session the caller started.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VoiceEvent {
    /// The TV began the session the caller started with a key; `apps` are the packages of the
    /// app that records, as the TV names them.
    Began {
        /// The session.
        session: i32,
        /// The packages of the recording app.
        apps: Vec<String>,
    },
    /// The TV stopped listening and ended the open session. Audio for it is refused from now on;
    /// no "voice end" is sent.
    EndedByTv {
        /// The session.
        session: i32,
    },
    /// The TV asked for a session nobody started, for example because an app on the TV began
    /// recording. It was declined with "voice end".
    Declined {
        /// The session the TV asked for.
        session: i32,
        /// The packages of the recording app.
        apps: Vec<String>,
    },
    /// The TV asked for a session while one is open. It was not answered; the open one stays.
    Ignored {
        /// The session the TV asked for.
        session: i32,
        /// The packages of the recording app.
        apps: Vec<String>,
    },
    /// The TV could not start the push-to-talk session (error code 8); it ended. The connection
    /// stays open.
    Rejected {
        /// The session.
        session: i32,
    },
}

/// What to do with the TV's request for a session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Answer {
    /// A start waited for it: answer with "voice begin" in this configuration.
    Accept(RequestId, VoiceConfig),
    /// Nobody asked for it: answer with "voice end".
    Decline,
    /// A session is open, or the identifier is 0 (the TV rejects 0 in "voice end").
    Ignore,
}

/// The open voice session.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Open {
    id: i32,
    config: VoiceConfig,
    push_to_talk: bool,
    /// Raw audio not yet sent: less than one chunk.
    pending: Vec<u8>,
}

/// Never prints audio (design D11).
impl fmt::Debug for Open {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Open")
            .field("id", &self.id)
            .field("config", &self.config)
            .field("push_to_talk", &self.push_to_talk)
            .field("pending", &self.pending.len())
            .finish()
    }
}

/// The voice session of one connection: none, one being started, or one open. There is never
/// more than one.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) enum Voice {
    /// No session is open or being started.
    #[default]
    Idle,
    /// The key was sent; the TV has until `deadline` to ask for the session.
    Starting {
        /// The request that started it, answered with the session identifier.
        request: RequestId,
        /// When the start fails.
        deadline: Instant,
        /// The caller's limit, for the error.
        timeout: Duration,
        /// How the audio will be sent.
        config: VoiceConfig,
    },
    /// A session is open.
    Open(Open),
    /// The connection ended; no session can be started any more.
    Ended,
}

impl Voice {
    /// Starts a session for `request` with a key, if the TV granted voice and no session is open
    /// or being started.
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
        config: VoiceConfig,
    ) -> Result<(), Error> {
        self.check_free(granted)?;
        *self = Self::Starting {
            request,
            deadline: now + timeout,
            timeout,
            config,
        };
        Ok(())
    }

    /// Opens push-to-talk session `id` (negative) at once: the TV does not ask for it.
    ///
    /// # Errors
    ///
    /// [`Error::VoiceNotGranted`], [`Error::VoiceBusy`], or [`Error::InvalidVoiceConfig`] for a
    /// sample rate that does not divide 16000; the state is unchanged.
    pub(crate) fn start_push_to_talk(
        &mut self,
        granted: bool,
        id: i32,
        config: VoiceConfig,
    ) -> Result<(), Error> {
        self.check_free(granted)?;
        if !config.suits_push_to_talk() {
            return Err(Error::InvalidVoiceConfig(format!(
                "push-to-talk needs a sample rate that divides 16000 (8000 or 16000), not {}",
                config.sample_rate()
            )));
        }
        *self = Self::Open(Open {
            id,
            config,
            push_to_talk: true,
            pending: Vec::new(),
        });
        Ok(())
    }

    fn check_free(&self, granted: bool) -> Result<(), Error> {
        if !granted {
            return Err(Error::VoiceNotGranted);
        }
        match self {
            Self::Idle => Ok(()),
            Self::Starting { .. } | Self::Open(_) => Err(Error::VoiceBusy),
            Self::Ended => Err(Error::ConnectionClosed),
        }
    }

    /// The TV asked for session `session`. A start that waited for it opens the session.
    pub(crate) fn on_request(&mut self, session: i32) -> Answer {
        if session == 0 {
            return Answer::Ignore;
        }
        match *self {
            Self::Starting {
                request, config, ..
            } => {
                *self = Self::Open(Open {
                    id: session,
                    config,
                    push_to_talk: false,
                    pending: Vec::new(),
                });
                Answer::Accept(request, config)
            }
            Self::Idle => Answer::Decline,
            Self::Open(_) | Self::Ended => Answer::Ignore,
        }
    }

    /// The bodies of the "voice payload" messages for `audio` of `session`.
    ///
    /// Raw: the audio is added to what is pending, and every whole chunk is returned. Legacy: the
    /// audio is wrapped, split and filled at once.
    ///
    /// # Errors
    ///
    /// [`Error::NoVoiceSession`] when `session` is not the open session.
    pub(crate) fn audio(&mut self, session: i32, audio: &[u8]) -> Result<Vec<Vec<u8>>, Error> {
        match self {
            Self::Open(open) if open.id == session => Ok(match open.config {
                VoiceConfig::Raw(raw) => cut(&mut open.pending, audio, raw.chunk),
                VoiceConfig::Legacy => wrapped(session, audio),
            }),
            _ => Err(Error::NoVoiceSession(session)),
        }
    }

    /// Ends `session` from the client's side. Returns the bodies of the "voice payload" messages
    /// still to send before "voice end" (the pending raw audio, without an odd last byte), or
    /// `None` when the session is not open: then nothing is sent, so a second end sends nothing.
    pub(crate) fn end(&mut self, session: i32) -> Option<Vec<Vec<u8>>> {
        match self {
            Self::Open(open) if open.id == session => {
                let mut rest = std::mem::take(&mut open.pending);
                rest.truncate(rest.len() & !1);
                *self = Self::Idle;
                Some(if rest.is_empty() {
                    Vec::new()
                } else {
                    vec![rest]
                })
            }
            _ => None,
        }
    }

    /// The TV ended `session`. Returns whether it was the open one, which is then closed and its
    /// pending audio dropped.
    pub(crate) fn ended_by_tv(&mut self, session: i32) -> bool {
        match self {
            Self::Open(open) if open.id == session => {
                *self = Self::Idle;
                true
            }
            _ => false,
        }
    }

    /// The TV could not start push-to-talk. Returns the push-to-talk session that is open, which
    /// is then closed.
    pub(crate) fn rejected(&mut self) -> Option<i32> {
        match self {
            Self::Open(open) if open.push_to_talk => {
                let id = open.id;
                *self = Self::Idle;
                Some(id)
            }
            _ => None,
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
                ..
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
        match self {
            Self::Open(open) => Some(open.id),
            _ => None,
        }
    }
}

/// Raw: adds `audio` to `pending` and takes every whole chunk of `chunk` bytes off its front.
/// Less than one chunk stays pending.
fn cut(pending: &mut Vec<u8>, audio: &[u8], chunk: usize) -> Vec<Vec<u8>> {
    pending.extend_from_slice(audio);
    let whole = pending.len() / chunk * chunk;
    let chunks = pending[..whole].chunks(chunk).map(<[u8]>::to_vec).collect();
    pending.drain(..whole);
    chunks
}

/// Legacy: `audio` as androidtvremote2 sends it, wrapped in `RemoteVoicePayload` messages.
fn wrapped(session: i32, audio: &[u8]) -> Vec<Vec<u8>> {
    payloads(audio)
        .map(|samples| {
            LegacyVoicePayload {
                session_id: session,
                samples,
            }
            .encode_to_vec()
        })
        .collect()
}

/// Legacy: androidtvremote2's `RemoteVoicePayload` (proto3), which it sends as the bytes of field
/// 31. Not a message of the protocol: the TV takes field 31 as raw audio and plays this wrapper's
/// header too. Kept here, not in `remotemessage.proto`, only to reproduce androidtvremote2.
#[derive(Clone, PartialEq, Message)]
#[prost(skip_debug)]
pub(crate) struct LegacyVoicePayload {
    /// The session the audio belongs to.
    #[prost(int32, tag = "1")]
    pub(crate) session_id: i32,
    /// 16-bit PCM, 8 kHz, mono.
    #[prost(bytes = "vec", tag = "2")]
    pub(crate) samples: Vec<u8>,
}

/// Never prints audio (design D11).
impl fmt::Debug for LegacyVoicePayload {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LegacyVoicePayload")
            .field("session_id", &self.session_id)
            .field("samples", &self.samples.len())
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ErrorKind;
    use proptest::prelude::*;

    fn sizes(audio: &[u8]) -> Vec<usize> {
        payloads(audio).map(|p| p.len()).collect()
    }

    /// Spec "Audio is sent in pieces of limited size" before the change, now the legacy mode.
    #[test]
    fn fifty_thousand_bytes_are_sent_as_three_payloads_in_the_legacy_mode() {
        assert_eq!(sizes(&[7; 50_000]), [20_480, 20_480, 9_040]);
    }

    #[test]
    fn short_audio_is_filled_with_zero_bytes_in_the_legacy_mode() {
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

    #[test]
    fn the_raw_configuration_takes_the_rates_of_48_khz_and_even_chunks() {
        for rate in SAMPLE_RATES {
            assert_eq!(
                RawConfig::new(rate, 200).ok().map(RawConfig::sample_rate),
                Some(rate)
            );
        }
        for rate in [0, 11_025, 22_050, 44_100, 32_000, 96_000] {
            let error = RawConfig::new(rate, 200).expect_err("refused");
            assert_eq!(error.kind(), ErrorKind::InvalidRequest);
        }
        let crash = RawConfig::new(44_100, 200)
            .expect_err("refused")
            .to_string();
        assert!(crash.contains("crashes"), "{crash}");
        for chunk in [2, 200, 320, MAX_CHUNK] {
            assert_eq!(
                RawConfig::new(16_000, chunk).ok().map(RawConfig::chunk),
                Some(chunk)
            );
        }
        for chunk in [0, 1, 199, MAX_CHUNK + 2] {
            assert!(RawConfig::new(16_000, chunk).is_err(), "{chunk}");
        }
        assert_eq!(
            RawConfig::default(),
            RawConfig::new(16_000, 200).expect("valid")
        );
    }

    /// The bytes of the analysis for session 1: "PCM, 16 kHz, mono, 16-bit, all set (Google's
    /// app)" and "Everything by default, 8 kHz (androidtvremote2)", without the length prefix.
    #[test]
    fn voice_begin_carries_the_audio_configuration_or_none_in_the_legacy_mode() {
        let raw = VoiceConfig::default().begin(1).encode_to_vec();
        assert_eq!(raw, [0x08, 0x01, 0x50, 0x80, 0x7d, 0x58, 0x10, 0x60, 0x02]);
        let legacy = VoiceConfig::Legacy.begin(1).encode_to_vec();
        assert_eq!(legacy, [0x08, 0x01]);
        let wide = VoiceConfig::Raw(RawConfig::new(48_000, 200).expect("valid")).begin(1);
        assert_eq!(
            wide.encode_to_vec(),
            [0x08, 0x01, 0x50, 0x80, 0xf7, 0x02, 0x58, 0x10, 0x60, 0x02]
        );
    }

    fn base() -> Instant {
        // Tests may read the clock; the core itself never does.
        Instant::now()
    }

    fn open(id: i32, config: VoiceConfig) -> Voice {
        let mut voice = Voice::default();
        voice
            .start(true, 1, base(), DEFAULT_START_TIMEOUT, config)
            .expect("starts");
        assert_eq!(voice.on_request(id), Answer::Accept(1, config));
        voice
    }

    #[test]
    fn a_start_is_refused_without_voice_or_while_one_is_open_or_starting() {
        let now = base();
        let limit = DEFAULT_START_TIMEOUT;
        let config = VoiceConfig::default();
        let mut voice = Voice::default();
        let refused = voice
            .start(false, 1, now, limit, config)
            .expect_err("not granted");
        assert!(matches!(refused, Error::VoiceNotGranted));
        assert_eq!(voice, Voice::Idle);

        voice.start(true, 1, now, limit, config).expect("starts");
        let busy = voice
            .start(true, 2, now, limit, config)
            .expect_err("starting");
        assert!(matches!(busy, Error::VoiceBusy));
        assert_eq!(busy.kind(), ErrorKind::InvalidRequest);
        assert!(matches!(
            voice.start_push_to_talk(true, -1, config),
            Err(Error::VoiceBusy)
        ));

        assert_eq!(voice.on_request(9), Answer::Accept(1, config));
        assert!(matches!(
            voice.start(true, 3, now, limit, config),
            Err(Error::VoiceBusy)
        ));
        assert_eq!(voice.open(), Some(9));
    }

    #[test]
    fn a_start_expires_at_its_deadline_and_leaves_no_session() {
        let now = base();
        let limit = Duration::from_millis(500);
        let mut voice = Voice::default();
        voice
            .start(true, 4, now, limit, VoiceConfig::Legacy)
            .expect("starts");
        assert_eq!(voice.deadline(), Some(now + limit));
        assert_eq!(voice.expire(now + limit - Duration::from_millis(1)), None);
        assert_eq!(voice.expire(now + limit), Some((4, limit)));
        assert_eq!(voice, Voice::Idle);
        assert_eq!(voice.deadline(), None);
        // A late request finds no start and is declined.
        assert_eq!(voice.on_request(3), Answer::Decline);
    }

    #[test]
    fn requests_are_accepted_when_awaited_declined_when_idle_and_ignored_while_open() {
        let mut voice = Voice::default();
        assert_eq!(voice.on_request(4), Answer::Decline);
        assert_eq!(voice.on_request(0), Answer::Ignore, "0 cannot be declined");
        let mut voice = open(5, VoiceConfig::default());
        assert_eq!(voice.on_request(6), Answer::Ignore);
        assert_eq!(voice.open(), Some(5));
        voice.connection_ended();
        assert_eq!(voice.on_request(7), Answer::Ignore);
    }

    #[test]
    fn raw_audio_goes_in_whole_chunks_and_the_rest_with_the_end() {
        let config = VoiceConfig::Raw(RawConfig::new(16_000, 200).expect("valid"));
        let mut voice = open(5, config);
        let first = voice.audio(5, &[1; 450]).expect("open");
        assert_eq!(first.iter().map(Vec::len).collect::<Vec<_>>(), [200, 200]);
        let second = voice.audio(5, &[2; 170]).expect("open");
        assert_eq!(second.iter().map(Vec::len).collect::<Vec<_>>(), [200]);
        assert_eq!(second[0][..50], [1; 50]);
        assert_eq!(second[0][50..], [2; 150]);
        // 50 + 170 - 200 = 20 bytes are pending, and come with the end.
        let rest = voice.end(5).expect("open");
        assert_eq!(rest, [vec![2; 20]]);
        assert_eq!(voice.end(5), None, "a second end sends nothing");
    }

    #[test]
    fn an_odd_last_byte_is_not_sent_and_nothing_pending_sends_nothing() {
        let mut voice = open(5, VoiceConfig::default());
        assert!(voice.audio(5, &[1; 7]).expect("open").is_empty());
        assert_eq!(voice.end(5), Some(vec![vec![1; 6]]));
        let mut voice = open(5, VoiceConfig::default());
        voice.audio(5, &[1; 400]).expect("open");
        assert_eq!(voice.end(5), Some(Vec::new()));
    }

    #[test]
    fn legacy_audio_is_wrapped_split_and_filled_at_once() {
        let mut voice = open(12, VoiceConfig::Legacy);
        let bodies = voice.audio(12, &[b'a'; 30_000]).expect("open");
        let payloads: Vec<LegacyVoicePayload> = bodies
            .iter()
            .map(|b| LegacyVoicePayload::decode(b.as_slice()).expect("a payload"))
            .collect();
        assert_eq!(
            payloads.iter().map(|p| p.samples.len()).collect::<Vec<_>>(),
            [20_480, 9_520]
        );
        assert!(payloads.iter().all(|p| p.session_id == 12));
        assert_eq!(voice.end(12), Some(Vec::new()));
    }

    #[test]
    fn audio_needs_the_open_session() {
        let mut voice = open(5, VoiceConfig::default());
        assert!(matches!(
            voice.audio(6, &[0; 2]),
            Err(Error::NoVoiceSession(6))
        ));
        assert_eq!(voice.end(6), None);
        assert!(voice.end(5).is_some());
        assert!(matches!(
            voice.audio(5, &[0; 2]),
            Err(Error::NoVoiceSession(5))
        ));
    }

    #[test]
    fn the_tv_ends_the_open_session_only() {
        let mut voice = open(5, VoiceConfig::default());
        voice.audio(5, &[1; 100]).expect("open");
        assert!(!voice.ended_by_tv(4));
        assert!(voice.ended_by_tv(5));
        assert_eq!(voice, Voice::Idle, "the pending audio is dropped");
        assert!(voice.audio(5, &[1; 2]).is_err());
        assert_eq!(voice.end(5), None, "no voice end after the TV's end");
    }

    #[test]
    fn push_to_talk_opens_at_once_and_a_rejection_ends_it() {
        let mut voice = Voice::default();
        let config = VoiceConfig::default();
        assert!(matches!(
            voice.start_push_to_talk(false, -1, config),
            Err(Error::VoiceNotGranted)
        ));
        let wide = VoiceConfig::Raw(RawConfig::new(48_000, 200).expect("valid"));
        let error = voice
            .start_push_to_talk(true, -1, wide)
            .expect_err("48 kHz");
        assert!(matches!(error, Error::InvalidVoiceConfig(_)));
        assert_eq!(voice, Voice::Idle);
        assert_eq!(voice.rejected(), None);

        voice
            .start_push_to_talk(true, -1, VoiceConfig::Legacy)
            .expect("8 kHz divides 16000");
        assert_eq!(voice.open(), Some(-1));
        assert_eq!(voice.rejected(), Some(-1));
        assert_eq!(voice, Voice::Idle);
        // A session started by a key is not ended by the error.
        let mut voice = open(3, config);
        assert_eq!(voice.rejected(), None);
        assert_eq!(voice.open(), Some(3));
    }

    #[test]
    fn the_end_of_the_connection_ends_the_voice_session_for_good() {
        let now = base();
        let config = VoiceConfig::default();
        let mut voice = Voice::default();
        voice
            .start(true, 8, now, DEFAULT_START_TIMEOUT, config)
            .expect("starts");
        assert_eq!(voice.connection_ended(), Some(8));
        assert!(
            voice
                .start(true, 9, now, DEFAULT_START_TIMEOUT, config)
                .is_err()
        );
        let mut open = open(1, config);
        assert_eq!(open.connection_ended(), None);
        assert!(open.audio(1, &[0; 2]).is_err());
    }

    #[test]
    fn the_debug_output_shows_no_pending_audio() {
        let mut voice = open(5, VoiceConfig::default());
        voice.audio(5, &[0x5a; 150]).expect("open");
        let printed = format!("{voice:?}");
        assert!(printed.contains("pending: 150"), "{printed}");
        assert!(!printed.contains("90"), "{printed}");
    }

    proptest! {
        /// Raw chunking: every message has exactly the chunk size, nothing is lost or reordered,
        /// less than one chunk stays pending, and the end sends the even part of the rest.
        #[test]
        fn raw_chunks_keep_the_audio_in_order(
            half_chunk in 1usize..300,
            pieces in proptest::collection::vec(proptest::collection::vec(any::<u8>(), 0..700), 0..12),
        ) {
            let chunk = half_chunk * 2;
            let config = VoiceConfig::Raw(RawConfig::new(16_000, chunk).expect("valid"));
            let mut voice = open(7, config);
            let mut sent = Vec::new();
            for piece in &pieces {
                for body in voice.audio(7, piece).expect("open") {
                    prop_assert_eq!(body.len(), chunk);
                    sent.extend(body);
                }
            }
            let all: Vec<u8> = pieces.concat();
            prop_assert!(all.len() - sent.len() < chunk);
            let rest = voice.end(7).expect("open");
            prop_assert!(rest.len() <= 1);
            for body in rest {
                prop_assert!(body.len() % 2 == 0 && !body.is_empty() && body.len() < chunk);
                sent.extend(body);
            }
            prop_assert_eq!(sent.len(), all.len() & !1);
            prop_assert_eq!(&sent[..], &all[..sent.len()]);
        }
    }
}
