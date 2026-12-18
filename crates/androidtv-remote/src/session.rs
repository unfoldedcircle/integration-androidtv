//! A session with the remote service of an Android TV: the Tokio layer around the session core
//! (design D5, D6, D10 of the change protocol-crate).
//!
//! [`Session::connect`] establishes the connection and returns once the TV is ready for
//! commands. A task then owns the connection: it feeds the core what the TV sends, executes what
//! the core asks for, keeps the [`State`] up to date and answers the requests of the
//! [`Session`]. It holds no protocol decision of its own. The session ends when the `Session` is
//! dropped, when the TV closes the connection, when nothing was exchanged for [`IDLE_TIMEOUT`],
//! or when the TV does not take a write within [`WRITE_TIMEOUT`]; [`Session::closed`] tells why.
//! The task publishes the reason in a watch channel, so that `closed` can be called any number
//! of times, and a wait that is dropped (a losing `select!` branch) loses nothing.
//!
//! [`Session::requests`] gives a cloneable [`Requests`] handle for key presses, app links, voice
//! sessions, volume and text requests, so that one future can wait for the end with
//! [`Session::closed`] while others send requests (D10 of device-connection, D4 of
//! voice-assistant). Events, such as the TV's end of a voice session, go to [`Session::events`];
//! the TV's text field and keyboard to [`Session::text_input`] (D19 of protocol-crate).
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use std::collections::HashMap;
use std::time::Duration;

use bytes::Bytes;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::{broadcast, mpsc, oneshot, watch};
use tokio::task::JoinHandle;
use tokio::time::Instant;
use tokio_rustls::client::TlsStream;
use tracing::{debug, warn};

use crate::core::session::{Input, Output, Reply, Report, Request, RequestId, SessionMachine};
use crate::framing::FrameDecoder;
use crate::keycode::{Direction, KeyCode};
use crate::tls::TlsInfo;
use crate::{Error, Identity, tls};

pub use crate::core::session::{
    AppLaunch, CONNECT_TIMEOUT, DeviceInfo, Event, Features, FieldText, IDLE_TIMEOUT,
    IME_MASK_ACTION, Options, PLACEHOLDER_PACKAGE, START_SETTLE, TextField, TvError, Volume,
    VolumeAdjustment, VolumeControl, codec_name, text_len,
};
pub use crate::core::voice::DEFAULT_START_TIMEOUT as VOICE_START_TIMEOUT;
pub use crate::core::voice::{RawConfig, VoiceConfig, VoiceEvent, VoiceStart, VoiceTrigger};

/// Events kept for a receiver of [`Session::events`] that falls behind; older ones are dropped.
const EVENT_QUEUE: usize = 64;

/// How long the TV may take to accept one write before the connection counts as lost.
pub const WRITE_TIMEOUT: Duration = Duration::from_secs(10);

/// Requests waiting for the task. A request is a few bytes or one piece of audio; the bound
/// makes a caller wait when the connection stalls instead of queueing without limit.
const COMMAND_QUEUE: usize = 16;

/// Size of one read from the connection.
const READ_SIZE: usize = 8 * 1024;

/// What the TV reported last.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct State {
    /// Whether the TV is on.
    pub is_on: bool,
    /// Package name of the app in the foreground. Only known when the input method feature is
    /// active; empty otherwise.
    pub current_app: String,
    /// Volume and the output device, once the TV reported them.
    pub volume: Option<Volume>,
}

/// What the TV reported last about text input (design D19). Only reported by a TV that was
/// granted the input-method feature.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TextInput {
    /// The text field that has the focus, with its text as the TV reported it last; `None` when
    /// no field has it.
    pub field: Option<TextField>,
    /// Whether the TV's keyboard is shown, as the TV reported it last; `false` until it did.
    pub keyboard: bool,
}

/// What was negotiated when the session started.
#[derive(Debug, Clone)]
pub struct SessionInfo {
    /// What the TV reports about itself.
    pub device: DeviceInfo,
    /// Features the TV supports, unknown bits included.
    pub supported: Features,
    /// Features in use: the supported ones that were asked for.
    pub active: Features,
    /// The voice codecs the TV takes besides PCM, as numbers ([`codec_name`] names them).
    pub voice_codecs: Vec<i32>,
    /// What the TLS handshake negotiated.
    pub tls: TlsInfo,
}

/// A request of the [`Session`] for the task, with where to send the answer.
struct Command {
    request: Request,
    reply: oneshot::Sender<Result<Reply, Error>>,
}

/// An established session. Dropping it ends the connection at once; [`Session::close`] closes it
/// gracefully.
#[derive(Debug)]
pub struct Session {
    requests: Requests,
    state: watch::Receiver<State>,
    text: watch::Receiver<TextInput>,
    events: broadcast::Sender<Event>,
    info: SessionInfo,
    /// The reason the session ended, once it has.
    end: watch::Receiver<Option<Error>>,
    /// Asks the task to close the connection gracefully; taken by [`Session::close`].
    stop: Option<oneshot::Sender<()>>,
    task: JoinHandle<()>,
}

impl std::fmt::Debug for Command {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Command")
    }
}

/// A handle to send key presses, app links, voice, volume and text requests on a [`Session`], from
/// [`Session::requests`].
///
/// Clones share the session's request queue. A handle does not keep the connection open: once
/// the session has ended, or its `Session` was dropped, every request fails with
/// [`Error::Lost`], as it does on the `Session`.
#[derive(Debug, Clone)]
pub struct Requests {
    commands: mpsc::Sender<Command>,
}

impl Requests {
    /// Sends a key press.
    ///
    /// # Errors
    ///
    /// [`Error::Lost`] if the session has ended.
    pub async fn key(&self, key: KeyCode, direction: Direction) -> Result<(), Error> {
        self.request(Request::Key { key, direction })
            .await
            .map(|_| ())
    }

    /// Asks the TV to open an app by a link or a package identifier (spec "Apps are opened by a
    /// link"). The TV does not answer.
    ///
    /// # Errors
    ///
    /// [`Error::Lost`] if the session has ended.
    pub async fn launch_app(&self, app: &str) -> Result<(), Error> {
        self.request(Request::LaunchApp(app.to_owned()))
            .await
            .map(|_| ())
    }

    /// Asks the TV to open an app by a link with the request's other fields (design D21): the
    /// app to open it in, its Play Store page when that app is missing, and the start of
    /// playback. The link follows the rule of [`Requests::launch_app`]; what `launch` does not ask
    /// for is left out. The TV does not answer.
    ///
    /// # Errors
    ///
    /// [`Error::Lost`] if the session has ended.
    pub async fn launch_app_with(&self, launch: AppLaunch) -> Result<(), Error> {
        self.request(Request::LaunchAppWith(launch))
            .await
            .map(|_| ())
    }

    /// Starts a voice session as `start` says: with a key, waiting up to its timeout for the TV
    /// to ask for the session, or with push-to-talk, which returns its negative identifier at
    /// once. A push-to-talk session the TV cannot start ends with [`VoiceEvent::Rejected`].
    ///
    /// The request takes its place in the session's queue, after the requests of every clone
    /// that came first: a key sent before the start reaches the TV before the voice key.
    ///
    /// # Errors
    ///
    /// [`Error::VoiceNotGranted`], [`Error::VoiceBusy`], [`Error::RequestTimedOut`] if the TV did
    /// not ask for a voice session in time (none is left open), [`Error::PushToTalkNotGranted`]
    /// or [`Error::InvalidVoiceConfig`] for push-to-talk at a sample rate that does not divide
    /// 16000, [`Error::Lost`] if the session has ended.
    pub async fn start_voice_with(&self, start: VoiceStart) -> Result<i32, Error> {
        match self.request(Request::StartVoice(start)).await? {
            Reply::VoiceStarted(id) => Ok(id),
            Reply::Sent => Err(Error::Protocol("no voice session was begun".into())),
        }
    }

    /// Sends audio of the open voice session: 16-bit, mono samples at the rate of its
    /// configuration, of any length. Raw audio goes in chunks of the configured size; what does
    /// not fill a chunk waits for more audio or the end. Legacy audio is split and filled at once.
    ///
    /// # Errors
    ///
    /// [`Error::NoVoiceSession`] if `session` is not the open voice session, [`Error::Lost`] if
    /// the session has ended.
    pub async fn send_voice(&self, session: i32, audio: Bytes) -> Result<(), Error> {
        self.request(Request::VoiceAudio { session, audio })
            .await
            .map(|_| ())
    }

    /// Ends the open voice session: sends the audio still waiting (without an odd last byte),
    /// then "voice end". A second end, or an end after the TV ended the session, does nothing.
    ///
    /// # Errors
    ///
    /// [`Error::Lost`] if the session has ended.
    pub async fn end_voice(&self, session: i32) -> Result<(), Error> {
        self.request(Request::EndVoice { session })
            .await
            .map(|_| ())
    }

    /// Sets the volume level, the mute state or both, in the TV's units (from [`Volume::min`] to
    /// [`Volume::max`] of [`State::volume`]); what is `None` stays. The request names the output
    /// device of the last volume the TV reported, as the TV ignores one for another device; the
    /// level is not checked against the range. The TV does not answer; it reports the new volume
    /// when it applied the request.
    ///
    /// # Errors
    ///
    /// [`Error::VolumeNotGranted`], [`Error::NoVolumeState`] before the TV reported its volume,
    /// [`Error::InvalidVolumeRequest`] with neither a level nor mute or a level above
    /// `i32::MAX`, [`Error::Lost`] if the session has ended.
    pub async fn set_volume(&self, level: Option<u32>, muted: Option<bool>) -> Result<(), Error> {
        self.request(Request::SetVolume { level, muted })
            .await
            .map(|_| ())
    }

    /// Raises or lowers the volume by one step of the TV, or toggles mute, for the output device
    /// of the last volume the TV reported. The TV does not answer; it reports the new volume when
    /// it applied the request.
    ///
    /// # Errors
    ///
    /// [`Error::VolumeNotGranted`], [`Error::NoVolumeState`] before the TV reported its volume,
    /// [`Error::Lost`] if the session has ended.
    pub async fn adjust_volume(&self, adjustment: VolumeAdjustment) -> Result<(), Error> {
        self.request(Request::AdjustVolume(adjustment))
            .await
            .map(|_| ())
    }

    /// Replaces the whole text of the focused text field with `text` (design D19): one "batch
    /// edit" for the field's editor and the latest text id, which replaces the text from 0 to
    /// its length in UTF-16 code units. The TV reports the new text in [`Session::text_input`],
    /// marked as this client's edit ([`FieldText::predicted`]); an edit with a stale id is
    /// ignored by the TV without an answer.
    ///
    /// # Errors
    ///
    /// [`Error::ImeNotGranted`], [`Error::NoTextField`] when no field has the focus,
    /// [`Error::InvalidTextRequest`] before the TV reported the field's text, [`Error::Lost`] if
    /// the session has ended.
    pub async fn set_text(&self, text: &str) -> Result<(), Error> {
        self.request(Request::SetText(text.to_owned()))
            .await
            .map(|_| ())
    }

    /// Runs the action of the focused field's enter key ([`TextField::action`]), for example
    /// search: a "batch edit" with an "editor action". For a field without an action it sends a
    /// short press of `KEYCODE_ENTER`.
    ///
    /// # Errors
    ///
    /// [`Error::ImeNotGranted`], [`Error::NoTextField`] when no field has the focus,
    /// [`Error::Lost`] if the session has ended.
    pub async fn editor_action(&self) -> Result<(), Error> {
        self.request(Request::EditorAction).await.map(|_| ())
    }

    /// Types `text` blind, for no known field (design D19): a "batch edit" for the editor 0,
    /// which the TV types as key events. Meant for the TV's keyboard when no field is reported;
    /// delete with [`Requests::ime_key`] and `KEYCODE_DEL`. After a key from elsewhere the TV
    /// sends [`Event::ExternalKey`]. A TV without an input method in place does nothing.
    ///
    /// # Errors
    ///
    /// [`Error::ImeNotGranted`], [`Error::Lost`] if the session has ended.
    pub async fn type_text(&self, text: &str) -> Result<(), Error> {
        self.request(Request::TypeText(text.to_owned()))
            .await
            .map(|_| ())
    }

    /// Sends a key press through the TV's input method ("input-method key"), not through the
    /// input device as [`Requests::key`] does.
    ///
    /// # Errors
    ///
    /// [`Error::ImeNotGranted`], [`Error::Lost`] if the session has ended.
    pub async fn ime_key(&self, key: KeyCode) -> Result<(), Error> {
        self.request(Request::ImeKey(key)).await.map(|_| ())
    }

    /// Asks the TV to show (`true`) or hide its keyboard. The TV reports the change in
    /// [`Session::text_input`] when it made it.
    ///
    /// # Errors
    ///
    /// [`Error::ImeNotGranted`], [`Error::Lost`] if the session has ended.
    pub async fn show_keyboard(&self, show: bool) -> Result<(), Error> {
        self.request(Request::ShowKeyboard(show)).await.map(|_| ())
    }

    /// Queues a request for the session's task and waits for its answer. Waits while the queue
    /// is full.
    async fn request(&self, request: Request) -> Result<Reply, Error> {
        let (reply, answer) = oneshot::channel();
        self.commands
            .send(Command { request, reply })
            .await
            .map_err(|_| Error::Lost(Box::new(Error::ConnectionClosed)))?;
        answer
            .await
            .map_err(|_| Error::Lost(Box::new(Error::ConnectionClosed)))?
    }
}

impl Session {
    /// Connects to the remote service of the TV at `host` and waits until it is ready.
    ///
    /// `port` is [`REMOTE_PORT`](crate::REMOTE_PORT) on a real TV. `options.timeout` limits
    /// connecting, the TLS handshake and the negotiation together. Dropping the future closes
    /// whatever it opened.
    ///
    /// # Errors
    ///
    /// The errors of [`tls::connect`]; [`Error::Unauthorized`] if the TV ends the connection
    /// with an error alert before it is ready (it does not know the identity);
    /// [`Error::Timeout`] if it does not become ready in time; [`Error::ConnectionClosed`] if it
    /// closes the connection before.
    pub async fn connect(
        host: &str,
        port: u16,
        identity: &Identity,
        options: Options,
    ) -> Result<Self, Error> {
        // The core's deadline covers connecting as well.
        let machine = SessionMachine::new(options, Instant::now().into_std());
        let tls::Connection { stream, info: tls } =
            tls::connect(host, port, identity, options.timeout).await?;
        let (state_tx, mut state) = watch::channel(State::default());
        let (text_tx, mut text) = watch::channel(TextInput::default());
        let (commands, command_rx) = mpsc::channel(COMMAND_QUEUE);
        let (ready_tx, ready_rx) = oneshot::channel();
        let (end_tx, end) = watch::channel(None);
        let (events, _) = broadcast::channel(EVENT_QUEUE);
        let (stop, stop_rx) = oneshot::channel();
        let reports = Reports {
            state: state_tx,
            text: text_tx,
            events: events.clone(),
            ready: Some(ready_tx),
        };
        let task = tokio::spawn(async move {
            let reason = run(machine, stream, command_rx, stop_rx, reports).await;
            end_tx.send_replace(Some(reason));
        });
        let Ok(ready) = ready_rx.await else {
            // The task ended before the session was ready: its end reason says why.
            return Err(end_reason(&end).await);
        };
        // What the TV reported while connecting is the initial state, not a change.
        state.mark_unchanged();
        text.mark_unchanged();
        if !ready.missing.is_empty() {
            warn!(missing = ?ready.missing, "the TV lacks features for key presses or app links");
        }
        Ok(Self {
            requests: Requests { commands },
            state,
            text,
            events,
            info: SessionInfo {
                device: ready.device,
                supported: ready.supported,
                active: ready.active,
                voice_codecs: ready.voice_codecs,
                tls,
            },
            end,
            stop: Some(stop),
            task,
        })
    }

    /// What was negotiated when the session started.
    #[must_use]
    pub fn info(&self) -> &SessionInfo {
        &self.info
    }

    /// The latest state the TV reported. Changes after the session became ready are marked as
    /// changed; what the TV reported while connecting is the initial value.
    #[must_use]
    pub fn state(&self) -> watch::Receiver<State> {
        self.state.clone()
    }

    /// The text field that has the focus, its text and whether the keyboard is shown, as the TV
    /// reported them last (design D19); changes after the session became ready are marked as
    /// changed. Only reported by a TV that was granted the input-method feature.
    #[must_use]
    pub fn text_input(&self) -> watch::Receiver<TextInput> {
        self.text.clone()
    }

    /// A receiver of what the TV does from now on that is not state: the voice events (the TV
    /// ended a session, asked for one nobody started, rejected push-to-talk), a key from
    /// elsewhere after blind typing ([`Event::ExternalKey`]) and its errors.
    /// Subscribe before the request whose events matter. A receiver that falls more than 64
    /// events behind loses the oldest.
    #[must_use]
    pub fn events(&self) -> broadcast::Receiver<Event> {
        self.events.subscribe()
    }

    /// A cloneable handle to send key presses, app links and voice on this session, while the owner
    /// of the `Session` waits on [`Session::closed`].
    #[must_use]
    pub fn requests(&self) -> Requests {
        self.requests.clone()
    }

    /// Sends a key press.
    ///
    /// # Errors
    ///
    /// [`Error::Lost`] if the session has ended.
    pub async fn key(&self, key: KeyCode, direction: Direction) -> Result<(), Error> {
        self.requests.key(key, direction).await
    }

    /// Asks the TV to open an app by a link or a package identifier (spec "Apps are opened by a
    /// link"). The TV does not answer.
    ///
    /// # Errors
    ///
    /// [`Error::Lost`] if the session has ended.
    pub async fn launch_app(&self, app: &str) -> Result<(), Error> {
        self.requests.launch_app(app).await
    }

    /// Asks the TV to open an app by a link with the request's other fields; see
    /// [`Requests::launch_app_with`].
    ///
    /// # Errors
    ///
    /// Those of [`Requests::launch_app_with`].
    pub async fn launch_app_with(&self, launch: AppLaunch) -> Result<(), Error> {
        self.requests.launch_app_with(launch).await
    }

    /// Starts a voice session in the default way (design D6): sends the search key, waits up to
    /// `timeout` for the TV to ask for a session, and begins it with raw audio at 16 kHz in
    /// 200-byte chunks. Returns the identifier of the voice session.
    ///
    /// # Errors
    ///
    /// [`Error::VoiceNotGranted`], [`Error::VoiceBusy`], [`Error::RequestTimedOut`] if the TV did
    /// not ask for a voice session in time (none is left open), [`Error::Lost`] if the session has
    /// ended.
    pub async fn start_voice(&self, timeout: Duration) -> Result<i32, Error> {
        self.start_voice_with(VoiceStart {
            timeout,
            ..VoiceStart::default()
        })
        .await
    }

    /// Starts a voice session as `start` says; see [`Requests::start_voice_with`].
    ///
    /// # Errors
    ///
    /// Those of [`Requests::start_voice_with`].
    pub async fn start_voice_with(&self, start: VoiceStart) -> Result<i32, Error> {
        self.requests.start_voice_with(start).await
    }

    /// Sends audio of the open voice session; see [`Requests::send_voice`].
    ///
    /// # Errors
    ///
    /// [`Error::NoVoiceSession`] if `session` is not the open voice session, [`Error::Lost`] if
    /// the session has ended.
    pub async fn send_voice(&self, session: i32, audio: Bytes) -> Result<(), Error> {
        self.requests.send_voice(session, audio).await
    }

    /// Ends the open voice session; see [`Requests::end_voice`].
    ///
    /// # Errors
    ///
    /// [`Error::Lost`] if the session has ended.
    pub async fn end_voice(&self, session: i32) -> Result<(), Error> {
        self.requests.end_voice(session).await
    }

    /// Sets the volume level, the mute state or both; see [`Requests::set_volume`].
    ///
    /// # Errors
    ///
    /// Those of [`Requests::set_volume`].
    pub async fn set_volume(&self, level: Option<u32>, muted: Option<bool>) -> Result<(), Error> {
        self.requests.set_volume(level, muted).await
    }

    /// One step of the volume, or mute toggled; see [`Requests::adjust_volume`].
    ///
    /// # Errors
    ///
    /// Those of [`Requests::adjust_volume`].
    pub async fn adjust_volume(&self, adjustment: VolumeAdjustment) -> Result<(), Error> {
        self.requests.adjust_volume(adjustment).await
    }

    /// Replaces the whole text of the focused text field; see [`Requests::set_text`].
    ///
    /// # Errors
    ///
    /// Those of [`Requests::set_text`].
    pub async fn set_text(&self, text: &str) -> Result<(), Error> {
        self.requests.set_text(text).await
    }

    /// Runs the action of the focused field's enter key; see [`Requests::editor_action`].
    ///
    /// # Errors
    ///
    /// Those of [`Requests::editor_action`].
    pub async fn editor_action(&self) -> Result<(), Error> {
        self.requests.editor_action().await
    }

    /// Types text blind, for no known field; see [`Requests::type_text`].
    ///
    /// # Errors
    ///
    /// Those of [`Requests::type_text`].
    pub async fn type_text(&self, text: &str) -> Result<(), Error> {
        self.requests.type_text(text).await
    }

    /// Sends a key press through the TV's input method; see [`Requests::ime_key`].
    ///
    /// # Errors
    ///
    /// Those of [`Requests::ime_key`].
    pub async fn ime_key(&self, key: KeyCode) -> Result<(), Error> {
        self.requests.ime_key(key).await
    }

    /// Asks the TV to show or hide its keyboard; see [`Requests::show_keyboard`].
    ///
    /// # Errors
    ///
    /// Those of [`Requests::show_keyboard`].
    pub async fn show_keyboard(&self, show: bool) -> Result<(), Error> {
        self.requests.show_keyboard(show).await
    }

    /// Waits until the session ends and returns why: an error whose [`Error::kind`] tells the
    /// owner what to do.
    ///
    /// Cancel-safe: the reason stays with the session, so a wait that is dropped, for example
    /// in a `select!` branch that loses, loses nothing, and every call returns the same reason.
    pub async fn closed(&self) -> Error {
        end_reason(&self.end).await
    }

    /// Closes the connection gracefully and waits until it is closed: the messages already
    /// handed over are written, the TV gets the TLS close message and may answer what it still
    /// has to say before it closes its side. Takes at most two seconds: the TV gets one second to
    /// take the close message and one to close its side.
    ///
    /// Dropping the session instead ends the connection at once, with a reset when the TV's last
    /// messages are still unread.
    pub async fn close(mut self) {
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }
        let _ = tokio::time::timeout(2 * CLOSE_TIMEOUT, end_reason(&self.end)).await;
    }
}

impl Drop for Session {
    /// Ends the task, also while [`Requests`] handles are left: they do not keep the connection.
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// Waits until the task has published why the session ended. A task that ended without a
/// reason (it panicked) counts as a closed connection.
async fn end_reason(end: &watch::Receiver<Option<Error>>) -> Error {
    let mut end = end.clone();
    match end.wait_for(Option::is_some).await {
        Ok(reason) => reason.clone().unwrap_or(Error::ConnectionClosed),
        Err(_) => Error::ConnectionClosed,
    }
}

/// The task that owns the session's connection.
async fn run(
    mut machine: SessionMachine,
    mut stream: TlsStream<TcpStream>,
    mut commands: mpsc::Receiver<Command>,
    mut stop: oneshot::Receiver<()>,
    mut reports: Reports,
) -> Error {
    let mut pending: HashMap<RequestId, oneshot::Sender<Result<Reply, Error>>> = HashMap::new();
    let mut next_id: RequestId = 0;
    let mut decoder = FrameDecoder::new();
    let mut buf = vec![0u8; READ_SIZE];
    let mut stop_open = true;
    let mut outputs = machine.handle(Input::Tick, Instant::now().into_std());

    loop {
        for output in outputs.drain(..) {
            match output {
                Output::Send { kind, frame } => {
                    debug!(sent = kind, bytes = frame.len(), "session");
                    let write = tokio::time::timeout(WRITE_TIMEOUT, stream.write_all(&frame));
                    let failed = match write.await {
                        Ok(Ok(())) => None,
                        Ok(Err(e)) => Some(Error::from_io(e)),
                        Err(_) => Some(Error::WriteStalled(WRITE_TIMEOUT)),
                    };
                    if let Some(error) = failed {
                        // The core decides what the failure means and ends the session; what
                        // it still has to say comes in the next round.
                        let more = machine
                            .handle(Input::ConnectionEnded(error), Instant::now().into_std());
                        return finish(more, &mut pending, &mut reports, stream).await;
                    }
                }
                Output::Report(report) => reports.apply(report),
                Output::Result(id, result) => {
                    if let Some(reply) = pending.remove(&id) {
                        let _ = reply.send(result);
                    }
                }
                Output::Close(reason) => {
                    debug!(%reason, "session ended");
                    fail_pending(&mut pending);
                    close(stream).await;
                    return reason;
                }
            }
        }

        let deadline = machine.deadline().map(Instant::from_std);
        let input = tokio::select! {
            read = stream.read(&mut buf) => match read {
                Ok(0) => Input::ConnectionEnded(Error::ConnectionClosed),
                Ok(n) => match decoder.decode(&buf[..n]) {
                    Ok(frames) => {
                        let now = Instant::now().into_std();
                        outputs = frames
                            .into_iter()
                            .flat_map(|frame| machine.handle(Input::Frame(frame), now))
                            .collect();
                        continue;
                    }
                    Err(error) => Input::ConnectionEnded(error),
                },
                Err(e) => Input::ConnectionEnded(Error::from_io(e)),
            },
            command = commands.recv() => match command {
                Some(Command { request, reply }) => {
                    next_id += 1;
                    pending.insert(next_id, reply);
                    Input::Request(next_id, request)
                }
                // Every sender is gone. Unreachable while the `Session` lives, and dropping it
                // aborts the task; kept so that the task never waits on a closed queue.
                None => Input::ConnectionEnded(Error::ConnectionClosed),
            },
            () = sleep_until(deadline) => Input::Tick,
            // Only `Session::close` sends. A dropped sender means the `Session` is gone and the
            // task is being aborted; the branch is then not polled again.
            stopped = &mut stop, if stop_open => match stopped {
                Ok(()) => {
                    debug!("closing the session");
                    fail_pending(&mut pending);
                    close_gracefully(stream, &mut buf).await;
                    return Error::ConnectionClosed;
                }
                Err(_) => {
                    stop_open = false;
                    continue;
                }
            },
        };
        outputs = machine.handle(input, Instant::now().into_std());
    }
}

/// Executes the outputs after the connection failed: answers, reports and the reason the core
/// gives. Nothing is written any more.
async fn finish(
    outputs: Vec<Output>,
    pending: &mut HashMap<RequestId, oneshot::Sender<Result<Reply, Error>>>,
    reports: &mut Reports,
    stream: TlsStream<TcpStream>,
) -> Error {
    let mut reason = Error::ConnectionClosed;
    for output in outputs {
        match output {
            Output::Send { .. } => {}
            Output::Report(report) => reports.apply(report),
            Output::Result(id, result) => {
                if let Some(reply) = pending.remove(&id) {
                    let _ = reply.send(result);
                }
            }
            Output::Close(error) => reason = error,
        }
    }
    fail_pending(pending);
    close(stream).await;
    reason
}

/// Where the task puts what the core reports.
struct Reports {
    state: watch::Sender<State>,
    text: watch::Sender<TextInput>,
    events: broadcast::Sender<Event>,
    ready: Option<oneshot::Sender<crate::core::session::Ready>>,
}

impl Reports {
    /// Applies a report: the ready information once, the state as it changes, events to whoever
    /// listens.
    fn apply(&mut self, report: Report) {
        let state = &self.state;
        match report {
            Report::Ready(info) => {
                if let Some(ready) = self.ready.take() {
                    let _ = ready.send(info);
                }
            }
            Report::Power(is_on) => {
                state.send_if_modified(|s| std::mem::replace(&mut s.is_on, is_on) != is_on);
            }
            Report::CurrentApp(app) => {
                state.send_if_modified(|s| {
                    if s.current_app == app {
                        false
                    } else {
                        s.current_app = app;
                        true
                    }
                });
            }
            Report::Volume(volume) => {
                state.send_if_modified(|s| {
                    if s.volume.as_ref() == Some(&volume) {
                        false
                    } else {
                        s.volume = Some(volume);
                        true
                    }
                });
            }
            Report::TextField(field) => {
                self.text.send_if_modified(|t| {
                    if t.field == field {
                        false
                    } else {
                        t.field = field;
                        true
                    }
                });
            }
            Report::Keyboard(shown) => {
                self.text
                    .send_if_modified(|t| std::mem::replace(&mut t.keyboard, shown) != shown);
            }
            Report::Text(text) => {
                self.text.send_if_modified(|t| match &mut t.field {
                    Some(field) if field.text.as_ref() != Some(&text) => {
                        field.text = Some(text);
                        true
                    }
                    _ => false,
                });
            }
            Report::Selection { start, end } => {
                self.text.send_if_modified(|t| {
                    match t.field.as_mut().and_then(|field| field.text.as_mut()) {
                        Some(text)
                            if (text.selection_start, text.selection_end) != (start, end) =>
                        {
                            text.selection_start = start;
                            text.selection_end = end;
                            true
                        }
                        _ => false,
                    }
                });
            }
            Report::Event(event) => {
                // Nobody listening is fine.
                let _ = self.events.send(event);
            }
        }
    }
}

/// Answers requests the core did not answer before the end: the session is gone.
fn fail_pending(pending: &mut HashMap<RequestId, oneshot::Sender<Result<Reply, Error>>>) {
    for (_, reply) in pending.drain() {
        let _ = reply.send(Err(Error::Lost(Box::new(Error::ConnectionClosed))));
    }
}

/// How long closing waits for the TV to take the TLS close message. A TV that stopped reading
/// would otherwise keep the task forever; after the limit the connection is simply dropped.
const CLOSE_TIMEOUT: Duration = Duration::from_secs(1);

/// Closes the connection: a graceful TLS close if the TV takes it within [`CLOSE_TIMEOUT`], else
/// the connection is dropped.
async fn close(mut stream: TlsStream<TcpStream>) {
    let _ = tokio::time::timeout(CLOSE_TIMEOUT, stream.shutdown()).await;
}

/// Closes the connection on request of the client: the TLS close message, then whatever the TV
/// still sends is read and dropped until it closes its side, each within [`CLOSE_TIMEOUT`].
/// Reading to the end keeps the client's side from resetting the connection over unread data.
async fn close_gracefully(mut stream: TlsStream<TcpStream>, buf: &mut [u8]) {
    if tokio::time::timeout(CLOSE_TIMEOUT, stream.shutdown())
        .await
        .is_err()
    {
        return;
    }
    let _ = tokio::time::timeout(CLOSE_TIMEOUT, async {
        while let Ok(n) = stream.read(buf).await {
            if n == 0 {
                break;
            }
        }
    })
    .await;
}

/// Sleeps until the deadline, or forever without one.
async fn sleep_until(deadline: Option<Instant>) {
    match deadline {
        Some(deadline) => tokio::time::sleep_until(deadline).await,
        None => std::future::pending().await,
    }
}
