//! The voice command: sends the audio of a WAV file to the TV as a voice search, in one of the
//! ways the protocol crate offers, once or several times on one connection, and reports what was
//! sent and how the TV reacted. It exists to find out what makes voice reliable on a device.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use std::fmt::Write as _;
use std::io::Write;
use std::time::Duration;

use androidtv_remote::keycode::{Direction, KeyCode};
use androidtv_remote::proto::remote::RemoteKeyCode;
use androidtv_remote::session::{
    Event, Features, Options, RawConfig, Session, VoiceConfig, VoiceEvent, VoiceStart, VoiceTrigger,
};
use clap::ValueEnum;
use tokio::sync::broadcast;
use tokio::time::Instant;

use crate::Error;

/// How long `--home` waits after HOME before the voice key.
pub(crate) const HOME_WAIT: Duration = Duration::from_secs(2);

/// How long events of the TV are awaited after the end of an attempt.
const AFTER_END: Duration = Duration::from_secs(1);

/// How the audio is paced.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub(crate) enum Pace {
    /// One chunk per its duration, as a microphone delivers it.
    Realtime,
    /// All at once.
    Fast,
}

/// The key that makes the TV listen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub(crate) enum VoiceKey {
    /// `KEYCODE_SEARCH` (84), as androidtvremote2 sends and the analysis describes.
    Search,
    /// `KEYCODE_ASSIST` (219).
    Assist,
    /// `KEYCODE_VOICE_ASSIST` (231).
    VoiceAssist,
}

impl VoiceKey {
    fn code(self) -> KeyCode {
        match self {
            Self::Search => RemoteKeyCode::KeycodeSearch,
            Self::Assist => RemoteKeyCode::KeycodeAssist,
            Self::VoiceAssist => RemoteKeyCode::KeycodeVoiceAssist,
        }
        .into()
    }
}

/// How the audio is sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Mode {
    /// The audio configuration in "voice begin", raw audio in chunks.
    Raw { config: RawConfig, pace: Pace },
    /// As androidtvremote2: 8 kHz, the whole file at once, wrapped, 8 to 20 KB per message.
    Legacy,
}

impl Mode {
    fn config(self) -> VoiceConfig {
        match self {
            Self::Raw { config, .. } => VoiceConfig::Raw(config),
            Self::Legacy => VoiceConfig::Legacy,
        }
    }
}

/// What starts a session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Trigger {
    /// A key press, after which the TV asks for a session.
    Key(VoiceKey),
    /// Push-to-talk: a session of the client's own.
    PushToTalk,
}

/// What the voice command does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Plan {
    pub mode: Mode,
    pub trigger: Trigger,
    /// Press HOME and wait [`HOME_WAIT`] before each attempt.
    pub home: bool,
    /// How long the TV may take to ask for the session after the key.
    pub wait: Duration,
    /// Attempts on one connection.
    pub repeat: u32,
    /// Pause between attempts.
    pub pause: Duration,
    /// After the file, silence in real time for at most this long, until the TV ends the session.
    pub tail: Duration,
}

impl Plan {
    /// Checks what the options cannot check one by one.
    ///
    /// # Errors
    ///
    /// [`Error::Input`] for push-to-talk at a rate that does not divide 16000.
    pub(crate) fn check(&self) -> Result<(), Error> {
        let rate = self.mode.config().sample_rate();
        if self.trigger == Trigger::PushToTalk && !16_000u32.is_multiple_of(rate) {
            return Err(Error::Input(format!(
                "push-to-talk needs a sample rate that divides 16000 (8000 or 16000), not {rate}"
            )));
        }
        Ok(())
    }

    /// The sample rate the audio has to have.
    pub(crate) fn sample_rate(&self) -> u32 {
        self.mode.config().sample_rate()
    }

    /// The connection options: voice, and push-to-talk when it is used.
    pub(crate) fn options(&self, timeout: Duration) -> Options {
        Options {
            voice: true,
            ptt: self.trigger == Trigger::PushToTalk,
            timeout,
            ..Options::default()
        }
    }

    /// One line on how the audio is sent.
    pub(crate) fn describe(&self) -> String {
        let how = match self.mode {
            Mode::Raw { config, pace } => format!(
                "{} Hz, raw, {}-byte chunks ({:.2} ms), {}",
                config.sample_rate(),
                config.chunk(),
                chunk_duration(config).as_secs_f64() * 1000.0,
                match pace {
                    Pace::Realtime => "in real time",
                    Pace::Fast => "all at once",
                }
            ),
            Mode::Legacy => "legacy (androidtvremote2): 8000 Hz implied, wrapped, 8-20 KB \
                             messages, all at once"
                .to_owned(),
        };
        let start = match self.trigger {
            Trigger::Key(key) => format!("{} ({})", name(key.code()), key.code().value()),
            Trigger::PushToTalk => "push-to-talk".to_owned(),
        };
        let mut line = format!("{how}; started by {start}");
        if self.home {
            let _ = write!(line, " after HOME and {} s", HOME_WAIT.as_secs());
        }
        if !self.tail.is_zero() {
            let _ = write!(line, "; then up to {} ms of silence", self.tail.as_millis());
        }
        line
    }
}

fn name(code: KeyCode) -> &'static str {
    code.name().unwrap_or("key")
}

/// How long a chunk of `config` plays: half its bytes are samples.
pub(crate) fn chunk_duration(config: RawConfig) -> Duration {
    let samples = u64::try_from(config.chunk() / 2).unwrap_or(u64::MAX);
    Duration::from_nanos(samples.saturating_mul(1_000_000_000) / u64::from(config.sample_rate()))
}

/// When chunk `index` is due, counted from `start`: chunks go one per their duration.
pub(crate) fn due(start: Instant, index: usize, every: Duration) -> Instant {
    start + every * u32::try_from(index).unwrap_or(u32::MAX)
}

/// How an attempt ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum End {
    /// The TV did not ask for a session in time.
    NotBegun,
    /// The TV ended the session (field 31), this long after it began.
    ByTv(Duration),
    /// The probe ended the session (field 32), this long after it began.
    ByClient(Duration),
    /// The TV could not start push-to-talk (error 8), this long after the start.
    Rejected(Duration),
}

/// What one attempt did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Outcome {
    /// How long the TV took to ask for the session after the key; zero for push-to-talk.
    pub began_after: Option<Duration>,
    pub end: End,
    /// Audio bytes handed to the session, silence included.
    pub bytes: usize,
}

/// Counts of the attempts, for the summary.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct Summary {
    pub outcomes: Vec<Outcome>,
}

impl Summary {
    pub(crate) fn print(&self, out: &mut impl Write) {
        let count = |want: fn(&End) -> bool| self.outcomes.iter().filter(|o| want(&o.end)).count();
        let began = self.outcomes.len() - count(|e| *e == End::NotBegun);
        let _ = writeln!(
            out,
            "summary of {} attempt(s): {began} began, {} did not; ended by the TV {}, by the \
             client {}, push-to-talk rejected {}",
            self.outcomes.len(),
            count(|e| *e == End::NotBegun),
            count(|e| matches!(e, End::ByTv(_))),
            count(|e| matches!(e, End::ByClient(_))),
            count(|e| matches!(e, End::Rejected(_))),
        );
        let latencies: Vec<String> = self
            .outcomes
            .iter()
            .map(|o| {
                o.began_after
                    .map_or("-".to_owned(), |d| format!("{} ms", d.as_millis()))
            })
            .collect();
        let _ = writeln!(out, "  begin after the key: {}", latencies.join(", "));
    }
}

/// Connects, checks what the TV granted, and runs the attempts of `plan` with `audio` (16-bit
/// mono at the plan's rate). Prints to stdout.
pub(crate) async fn voice(session: &Session, audio: &[u8], plan: &Plan) -> Result<(), Error> {
    let mut out = std::io::stdout();
    let active = session.info().active;
    if !active.contains(Features::VOICE) {
        return Err(Error::Input(
            "the TV did not grant voice for this connection".to_owned(),
        ));
    }
    if plan.trigger == Trigger::PushToTalk && !active.contains(Features::PTT_ASSISTANT) {
        return Err(Error::Input(
            "the TV does not offer push-to-talk (ptt_assistant); a TV offers it only while \
             Google's assistant is its default"
                .to_owned(),
        ));
    }
    let (summary, result) = run(session, audio, plan, &mut out).await;
    summary.print(&mut out);
    result
}

/// Runs the attempts and returns their summary, with the error that stopped them.
pub(crate) async fn run(
    session: &Session,
    audio: &[u8],
    plan: &Plan,
    out: &mut impl Write,
) -> (Summary, Result<(), Error>) {
    let mut events = session.events();
    let mut summary = Summary::default();
    for number in 1..=plan.repeat {
        if number > 1 {
            let _ = writeln!(out, "pause of {} ms", plan.pause.as_millis());
            if let Err(error) = observe(session, &mut events, plan.pause, Instant::now(), out).await
            {
                return (summary, Err(error));
            }
        }
        let _ = writeln!(out, "attempt {number} of {}", plan.repeat);
        match attempt(session, &mut events, audio, plan, out).await {
            Ok(outcome) => summary.outcomes.push(outcome),
            Err(error) => return (summary, Err(error)),
        }
    }
    (summary, Ok(()))
}

/// Prints `text` with the milliseconds since `since`.
fn say(out: &mut impl Write, since: Instant, text: &str) {
    let _ = writeln!(out, "  [{:>6} ms] {text}", since.elapsed().as_millis());
}

/// How an event reads in the report.
fn describe_event(event: &Event) -> String {
    match event {
        Event::Voice(VoiceEvent::Began { session, apps }) => {
            format!(
                "session {session}: the app recording is {}",
                apps_text(apps)
            )
        }
        Event::Voice(VoiceEvent::EndedByTv { session }) => {
            format!("the TV ended session {session} (field 31): it stopped listening")
        }
        Event::Voice(VoiceEvent::Declined { session, apps }) => format!(
            "the TV asked for session {session} nobody started (apps: {}); declined",
            apps_text(apps)
        ),
        Event::Voice(VoiceEvent::Ignored { session, apps }) => format!(
            "the TV asked for session {session} while one is open (apps: {}); not answered",
            apps_text(apps)
        ),
        Event::Voice(VoiceEvent::Rejected { session }) => format!(
            "the TV could not start push-to-talk session {session} (error 8); the connection stays"
        ),
        Event::TvError(error) => {
            let mut text = format!("the TV reported the error {error}");
            if error.code != 8 {
                text.push_str("; it closes the connection");
            }
            text
        }
        Event::ExternalKey => "a key came from elsewhere (text input)".to_owned(),
    }
}

fn apps_text(apps: &[String]) -> String {
    if apps.is_empty() {
        "none named".to_owned()
    } else {
        apps.join(", ")
    }
}

/// Waits `time`, printing the events that come; fails when the session ends.
async fn observe(
    session: &Session,
    events: &mut broadcast::Receiver<Event>,
    time: Duration,
    since: Instant,
    out: &mut impl Write,
) -> Result<(), Error> {
    let until = Instant::now() + time;
    loop {
        tokio::select! {
            () = tokio::time::sleep_until(until) => return Ok(()),
            event = events.recv() => print_received(event, since, out),
            reason = session.closed() => return Err(reason.into()),
        }
    }
}

fn print_received(
    event: Result<Event, broadcast::error::RecvError>,
    since: Instant,
    out: &mut impl Write,
) {
    match event {
        Ok(event) => say(out, since, &describe_event(&event)),
        Err(broadcast::error::RecvError::Lagged(lost)) => {
            say(out, since, &format!("{lost} event(s) of the TV lost"));
        }
        // The session keeps the sender while it lives.
        Err(broadcast::error::RecvError::Closed) => {}
    }
}

/// Whether `event` ends `session`; it is printed either way.
fn ends(event: &Event, session: i32) -> Option<bool> {
    match event {
        Event::Voice(VoiceEvent::EndedByTv { session: s }) if *s == session => Some(false),
        Event::Voice(VoiceEvent::Rejected { session: s }) if *s == session => Some(true),
        _ => None,
    }
}

/// One attempt: the trigger, the audio, the end, and a second to see what the TV does after.
async fn attempt(
    session: &Session,
    events: &mut broadcast::Receiver<Event>,
    audio: &[u8],
    plan: &Plan,
    out: &mut impl Write,
) -> Result<Outcome, Error> {
    let started = Instant::now();
    // Events left from before are printed first.
    while let Ok(event) = events.try_recv() {
        say(out, started, &describe_event(&event));
    }
    if plan.home {
        let home: KeyCode = RemoteKeyCode::KeycodeHome.into();
        session.key(home, Direction::Short).await?;
        say(
            out,
            started,
            &format!("HOME sent; waiting {} s", HOME_WAIT.as_secs()),
        );
        observe(session, events, HOME_WAIT, started, out).await?;
    }
    let trigger = Instant::now();
    let start = VoiceStart {
        trigger: match plan.trigger {
            Trigger::Key(key) => VoiceTrigger::Key(key.code()),
            Trigger::PushToTalk => VoiceTrigger::PushToTalk,
        },
        config: plan.mode.config(),
        timeout: plan.wait,
    };
    if let Trigger::Key(key) = plan.trigger {
        say(
            out,
            started,
            &format!("{} ({}) sent", name(key.code()), key.code().value()),
        );
    }
    let id = match session.start_voice_with(start).await {
        Ok(id) => id,
        Err(androidtv_remote::Error::RequestTimedOut(..)) => {
            say(
                out,
                started,
                &format!(
                    "the TV did not ask for a voice session within {} ms",
                    plan.wait.as_millis()
                ),
            );
            observe(session, events, AFTER_END, started, out).await?;
            return Ok(Outcome {
                began_after: None,
                end: End::NotBegun,
                bytes: 0,
            });
        }
        Err(error) => return Err(error.into()),
    };
    let began = Instant::now();
    let began_after = match plan.trigger {
        Trigger::Key(_) => {
            let after = began - trigger;
            say(
                out,
                started,
                &format!(
                    "voice session {id} began, {} ms after the key",
                    after.as_millis()
                ),
            );
            after
        }
        Trigger::PushToTalk => {
            say(
                out,
                started,
                &format!("push-to-talk session {id} begun; the TV does not confirm it"),
            );
            Duration::ZERO
        }
    };
    let (bytes, mut ended) = stream(session, events, id, audio, plan, began, started, out).await?;
    if ended.is_none() {
        // The TV may have ended the session after the last audio.
        ended = drain(events, id, started, out);
    }
    let end = match ended {
        Some((false, at)) => End::ByTv(at - began),
        Some((true, at)) => End::Rejected(at - began),
        None => {
            session.end_voice(id).await?;
            let after = began.elapsed();
            say(
                out,
                started,
                &format!("voice end sent, {} ms after the begin", after.as_millis()),
            );
            End::ByClient(after)
        }
    };
    let rate = plan.sample_rate();
    let seconds = bytes as f64 / 2.0 / f64::from(rate);
    let messages = match plan.mode {
        Mode::Raw { config, .. } => bytes.div_ceil(config.chunk()),
        Mode::Legacy => bytes.div_ceil(androidtv_remote::core::voice::MAX_PAYLOAD),
    };
    say(
        out,
        started,
        &format!(
            "sent about {messages} message(s), {bytes} bytes, {seconds:.2} s of audio at {rate} Hz"
        ),
    );
    if let End::ByTv(after) = end {
        say(
            out,
            started,
            &format!("ended by the TV {} ms after the begin", after.as_millis()),
        );
    }
    observe(session, events, AFTER_END, started, out).await?;
    Ok(Outcome {
        began_after: Some(began_after),
        end,
        bytes,
    })
}

/// Sends the audio, and the silence of `plan.tail`, until done or until the TV ends the session.
/// Returns the bytes handed over and, if the TV ended the session, whether by rejecting
/// push-to-talk and when.
#[allow(clippy::too_many_arguments)]
async fn stream(
    session: &Session,
    events: &mut broadcast::Receiver<Event>,
    id: i32,
    audio: &[u8],
    plan: &Plan,
    began: Instant,
    started: Instant,
    out: &mut impl Write,
) -> Result<(usize, Option<(bool, Instant)>), Error> {
    let (config, pace) = match plan.mode {
        Mode::Raw { config, pace } => (config, pace),
        Mode::Legacy => {
            if let Some(ended) = send(session, events, id, audio, started, out).await? {
                return Ok((0, Some(ended)));
            }
            return Ok((audio.len(), drain(events, id, started, out)));
        }
    };
    let every = chunk_duration(config);
    let mut sent = 0;
    if pace == Pace::Fast {
        if let Some(ended) = send(session, events, id, audio, started, out).await? {
            return Ok((sent, Some(ended)));
        }
        sent = audio.len();
        if let Some(ended) = drain(events, id, started, out) {
            return Ok((sent, Some(ended)));
        }
    } else {
        for (index, chunk) in audio.chunks(config.chunk()).enumerate() {
            let when = due(began, index, every);
            if let Some(ended) = wait_for(session, events, id, when, started, out).await? {
                return Ok((sent, Some(ended)));
            }
            if let Some(ended) = send(session, events, id, chunk, started, out).await? {
                return Ok((sent, Some(ended)));
            }
            sent += chunk.len();
        }
    }
    if plan.tail.is_zero() {
        return Ok((sent, None));
    }
    // The microphone stays open: silence in real time, until the TV ends the session.
    say(
        out,
        started,
        &format!(
            "the file is sent; silence for up to {} ms",
            plan.tail.as_millis()
        ),
    );
    let tail_start = Instant::now();
    let silence = vec![0u8; config.chunk()];
    let mut index = 0;
    while tail_start.elapsed() < plan.tail {
        let when = due(tail_start, index, every);
        if let Some(ended) = wait_for(session, events, id, when, started, out).await? {
            return Ok((sent, Some(ended)));
        }
        if let Some(ended) = send(session, events, id, &silence, started, out).await? {
            return Ok((sent, Some(ended)));
        }
        sent += silence.len();
        index += 1;
    }
    Ok((sent, None))
}

/// Hands `audio` to the session. When the session refuses it because the TV ended the session
/// meanwhile, returns how and when; the event is queued already.
async fn send(
    session: &Session,
    events: &mut broadcast::Receiver<Event>,
    id: i32,
    audio: &[u8],
    started: Instant,
    out: &mut impl Write,
) -> Result<Option<(bool, Instant)>, Error> {
    match session
        .send_voice(id, bytes::Bytes::copy_from_slice(audio))
        .await
    {
        Ok(()) => Ok(None),
        Err(androidtv_remote::Error::NoVoiceSession(_)) => match drain(events, id, started, out) {
            Some(ended) => Ok(Some(ended)),
            None => Err(androidtv_remote::Error::NoVoiceSession(id).into()),
        },
        Err(error) => Err(error.into()),
    }
}

/// Waits until `when`, printing the events that come. Returns how and when the TV ended `id`,
/// if it did.
async fn wait_for(
    session: &Session,
    events: &mut broadcast::Receiver<Event>,
    id: i32,
    when: Instant,
    started: Instant,
    out: &mut impl Write,
) -> Result<Option<(bool, Instant)>, Error> {
    loop {
        tokio::select! {
            () = tokio::time::sleep_until(when) => return Ok(None),
            event = events.recv() => {
                let at = Instant::now();
                if let Ok(event) = &event
                    && let Some(rejected) = ends(event, id)
                {
                    say(out, started, &describe_event(event));
                    return Ok(Some((rejected, at)));
                }
                print_received(event, started, out);
            }
            reason = session.closed() => return Err(reason.into()),
        }
    }
}

/// Prints the events that came already; returns how and when the TV ended `id`, if it did.
fn drain(
    events: &mut broadcast::Receiver<Event>,
    id: i32,
    started: Instant,
    out: &mut impl Write,
) -> Option<(bool, Instant)> {
    let mut ended = None;
    while let Ok(event) = events.try_recv() {
        say(out, started, &describe_event(&event));
        if ended.is_none() {
            ended = ends(&event, id).map(|rejected| (rejected, Instant::now()));
        }
    }
    ended
}

#[cfg(test)]
mod tests {
    use super::*;
    use fake_tv::{SimulatedTv, TvConfig};

    fn raw(rate: u32, chunk: usize, pace: Pace) -> Mode {
        Mode::Raw {
            config: RawConfig::new(rate, chunk).expect("valid"),
            pace,
        }
    }

    fn plan(mode: Mode) -> Plan {
        Plan {
            mode,
            trigger: Trigger::Key(VoiceKey::Search),
            home: false,
            wait: Duration::from_secs(2),
            repeat: 1,
            pause: Duration::from_millis(10),
            tail: Duration::ZERO,
        }
    }

    #[test]
    fn a_chunk_of_200_bytes_at_16_khz_lasts_6_25_ms() {
        let config = RawConfig::new(16_000, 200).expect("valid");
        assert_eq!(chunk_duration(config), Duration::from_micros(6_250));
        let config = RawConfig::new(8_000, 320).expect("valid");
        assert_eq!(chunk_duration(config), Duration::from_millis(20));
        let start = Instant::now();
        assert_eq!(due(start, 0, Duration::from_millis(20)), start);
        assert_eq!(
            due(start, 50, Duration::from_micros(6_250)),
            start + Duration::from_micros(312_500)
        );
    }

    #[test]
    fn the_keys_are_search_assist_and_voice_assist() {
        assert_eq!(VoiceKey::Search.code().value(), 84);
        assert_eq!(VoiceKey::Assist.code().value(), 219);
        assert_eq!(VoiceKey::VoiceAssist.code().value(), 231);
    }

    #[test]
    fn push_to_talk_needs_a_rate_that_divides_16000() {
        let mut ptt = plan(raw(48_000, 200, Pace::Realtime));
        ptt.trigger = Trigger::PushToTalk;
        assert!(matches!(ptt.check(), Err(Error::Input(_))));
        ptt.mode = raw(8_000, 200, Pace::Realtime);
        assert!(ptt.check().is_ok());
        ptt.mode = Mode::Legacy;
        assert!(ptt.check().is_ok());
        assert!(ptt.options(Duration::from_secs(1)).ptt);
        assert!(!plan(Mode::Legacy).options(Duration::from_secs(1)).ptt);
    }

    #[test]
    fn the_plan_describes_itself() {
        let mut p = plan(raw(16_000, 200, Pace::Realtime));
        p.home = true;
        p.tail = Duration::from_millis(1500);
        assert_eq!(
            p.describe(),
            "16000 Hz, raw, 200-byte chunks (6.25 ms), in real time; started by \
             KEYCODE_SEARCH (84) after HOME and 2 s; then up to 1500 ms of silence"
        );
        assert!(plan(Mode::Legacy).describe().starts_with("legacy"));
    }

    #[test]
    fn the_summary_counts_the_ends_and_lists_the_latencies() {
        let summary = Summary {
            outcomes: vec![
                Outcome {
                    began_after: Some(Duration::from_millis(435)),
                    end: End::ByTv(Duration::from_secs(1)),
                    bytes: 200,
                },
                Outcome {
                    began_after: None,
                    end: End::NotBegun,
                    bytes: 0,
                },
                Outcome {
                    began_after: Some(Duration::from_millis(512)),
                    end: End::ByClient(Duration::from_secs(1)),
                    bytes: 200,
                },
            ],
        };
        let mut out = Vec::new();
        summary.print(&mut out);
        let text = String::from_utf8(out).expect("text");
        assert!(
            text.contains(
                "summary of 3 attempt(s): 2 began, 1 did not; ended by the TV 1, by the client 1"
            ),
            "{text}"
        );
        assert!(text.contains("435 ms, -, 512 ms"), "{text}");
    }

    async fn session(tv: &SimulatedTv, plan: &Plan) -> Session {
        let identity = androidtv_remote::Identity::generate("atv-probe-test")
            .expect("an identity")
            .identity;
        Session::connect(
            tv.address(),
            tv.remote_port(),
            &identity,
            plan.options(Duration::from_secs(5)),
        )
        .await
        .expect("connects")
    }

    /// 0.05 s of audio at 16 kHz: 1600 bytes, 8 chunks of 200 bytes.
    fn audio() -> Vec<u8> {
        (0..1_600u32).map(|i| (i % 13) as u8).collect()
    }

    #[tokio::test]
    async fn two_attempts_in_real_time_reach_the_tv_and_are_summed_up() {
        let tv = SimulatedTv::start(TvConfig::default()).await;
        let mut p = plan(raw(16_000, 200, Pace::Realtime));
        p.repeat = 2;
        let session = session(&tv, &p).await;
        let mut out = Vec::new();
        let began = Instant::now();
        let (summary, result) = run(&session, &audio(), &p, &mut out).await;
        result.expect("runs");
        // Eight chunks of 6.25 ms each, twice, take at least 87.5 ms.
        assert!(began.elapsed() >= Duration::from_micros(87_500));
        let text = String::from_utf8(out).expect("text");
        // Shown with `--nocapture`: what a report looks like.
        println!("{text}");
        summary.print(&mut std::io::stdout());
        assert!(text.contains("KEYCODE_SEARCH (84) sent"), "{text}");
        assert!(text.contains("voice session 2 began"), "{text}");
        assert_eq!(summary.outcomes.len(), 2);
        assert!(
            summary
                .outcomes
                .iter()
                .all(|o| matches!(o.end, End::ByClient(_)))
        );
        let record = tv.record();
        assert_eq!(record.voice_ends, [1, 2]);
        assert_eq!(record.voice_chunks, [200; 16]);
        assert_eq!(record.voice_begins[1].sample_rate, 16_000);
        let mut twice = audio();
        twice.extend(audio());
        assert_eq!(record.voice_audio, twice);
    }

    #[tokio::test]
    async fn the_tail_stops_when_the_tv_ends_the_session() {
        let tv = SimulatedTv::start(TvConfig::default()).await;
        tv.end_voice_after(Some(Duration::from_millis(150)));
        let mut p = plan(raw(16_000, 200, Pace::Fast));
        p.tail = Duration::from_secs(10);
        let session = session(&tv, &p).await;
        let mut out = Vec::new();
        let (summary, result) = run(&session, &audio(), &p, &mut out).await;
        result.expect("runs");
        let text = String::from_utf8(out).expect("text");
        println!("{text}");
        let [outcome] = summary.outcomes[..] else {
            panic!("one attempt: {text}");
        };
        let End::ByTv(after) = outcome.end else {
            panic!("ended by the TV: {text}");
        };
        assert!(after < Duration::from_secs(5), "{after:?}");
        assert!(outcome.bytes > audio().len(), "silence was sent");
        assert!(text.contains("field 31"), "{text}");
        assert!(
            tv.record().voice_ends.is_empty(),
            "no voice end after the TV's"
        );
    }

    #[tokio::test]
    async fn a_rejected_push_to_talk_is_reported_and_the_next_attempt_runs() {
        let tv = SimulatedTv::start(TvConfig {
            push_to_talk_starts: false,
            ..TvConfig::default()
        })
        .await;
        let mut p = plan(raw(16_000, 200, Pace::Realtime));
        p.trigger = Trigger::PushToTalk;
        p.repeat = 2;
        let session = session(&tv, &p).await;
        let mut out = Vec::new();
        let (summary, result) = run(&session, &audio(), &p, &mut out).await;
        result.expect("runs");
        let text = String::from_utf8(out).expect("text");
        assert!(text.contains("could not start push-to-talk"), "{text}");
        assert!(
            summary
                .outcomes
                .iter()
                .all(|o| matches!(o.end, End::Rejected(_))),
            "{text}"
        );
        assert_eq!(tv.record().errors, [8, 8]);
    }

    #[tokio::test]
    async fn a_tv_that_does_not_ask_counts_as_not_begun() {
        let tv = SimulatedTv::start(TvConfig {
            voice_keys: Vec::new(),
            ..TvConfig::default()
        })
        .await;
        let mut p = plan(Mode::Legacy);
        p.wait = Duration::from_millis(50);
        let session = session(&tv, &p).await;
        let mut out = Vec::new();
        let (summary, result) = run(&session, &audio(), &p, &mut out).await;
        result.expect("runs");
        assert_eq!(summary.outcomes[0].end, End::NotBegun);
        let text = String::from_utf8(out).expect("text");
        assert!(
            text.contains("did not ask for a voice session within 50 ms"),
            "{text}"
        );
    }

    #[tokio::test]
    async fn legacy_sends_the_whole_file_wrapped() {
        let tv = SimulatedTv::start(TvConfig::default()).await;
        let p = plan(Mode::Legacy);
        let session = session(&tv, &p).await;
        let mut out = Vec::new();
        let (_, result) = run(&session, &audio(), &p, &mut out).await;
        result.expect("runs");
        let record = tv.record();
        assert_eq!(record.voice_begins[0].sample_rate, 0);
        // One wrapped payload of 8192 bytes of samples and its header of 5 bytes.
        assert_eq!(record.voice_chunks, [8_197]);
    }
}
