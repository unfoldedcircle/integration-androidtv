//! The commands of the entities of a TV for its device task (design D9 of the change
//! device-connection, design D7 of the change media-player): the interface the entities send
//! keys, app links and runs of them through.
//!
//! [`DeviceCommands`] puts a command into the bounded queue of the TV's task and waits for the
//! result. Every command is a [`Run`] of steps for the sequencer of the task (ADR 0009); a key or a
//! link is a run of one step. Each step to send asks the machine of the task: it is sent on the
//! connection while it is up, and answered at once otherwise. "OK" means that the command was
//! handed to the TV (`command-mapping` "The result of a command tells whether it was sent");
//! nothing is kept to be sent later.
//!
//! A voice start is a command too (design D4, D5 of the change voice-assistant): a run of one
//! step, answered with a [`VoiceLink`] once the TV's voice session began. The audio goes through
//! the link, past the sequencer; the task keeps the TV's voice session and ends it when the link
//! is dropped without [`VoiceLink::finish`].
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use std::fmt;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use adb_client::ErrorKind as AdbErrorKind;
use androidtv_remote::keycode::{Direction, KeyCode};
use androidtv_remote::session::VoiceStart;
use androidtv_remote::{Error, ErrorKind};
use google_cast::ErrorKind as CastErrorKind;
use tokio::sync::mpsc::error::TrySendError;
use tokio::sync::{mpsc, oneshot, watch};
use ucr_integration::entity;

use super::machine::Route;
use super::network::TvRequests;

/// The commands that can wait in the queue of a TV. A further one is answered
/// [`CommandError::Busy`].
pub const QUEUE: usize = 8;

/// How long [`DeviceCommands::send`] waits for the result: the 10 s a write may take on the
/// session, and a margin. Then it gives [`CommandError::NotConnected`].
pub const REPLY_LIMIT: Duration = Duration::from_secs(12);

/// The steps of a TV that are sent at the same time at most: the sequencer of the task sends one
/// step at a time, in the order of the runs (design D7 of the change media-player).
pub const IN_FLIGHT: usize = 1;

/// A command for the TV.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Command {
    /// A key press, or the start or end of a long press.
    Key {
        /// The key.
        key: KeyCode,
        /// Short, start of a long press, end of a long press.
        direction: Direction,
    },
    /// Open an app by a link or a package name.
    LaunchApp(String),
    /// Steps sent one after the other, with waits between them, as one command.
    Run(Run),
    /// A held button of an entity (design D7, D9 of the change remote-entity): the start of the
    /// long press of its key, answered when the start was handed to the TV. The key stays held
    /// until a [`Command::Release`] of the entity, the next command of the TV, or the end of the
    /// connection.
    Hold(Run),
    /// The end of the held button of an entity; without a held button, the end of what is left of
    /// the entity's run, such as the repetitions of a `send_cmd` answered at its start. Answered
    /// at once, also when nothing runs.
    Release(EntityId),
    /// As [`Command::Release`], but the button may still be held: the SDK ended the hold because no
    /// sign of the button came in time, or because of another command of the TV. The shell command
    /// of the button is not run again when the button goes on (design D10 of the change
    /// adb-features).
    Interrupted(EntityId),
    /// Seek the media Google Cast reports to this position in seconds (design D4 of the change
    /// cast-media-info).
    Seek(u32),
    /// Set the volume through Google Cast to this percentage.
    SetVolume(u8),
    /// A volume step or the mute toggle: through Google Cast while Google Cast can change the
    /// volume, otherwise one short press of `key` (design D3 of the change cast-media-info).
    Volume {
        /// What Google Cast is asked for.
        change: VolumeChange,
        /// The key pressed instead.
        key: KeyCode,
    },
    /// Start an app of an NVIDIA SHIELD by its package through the SHIELD's app service, or
    /// open the fallback on the remote service while that service is not connected (design D5
    /// of the change shield-apps).
    LaunchShield {
        /// The package of the app.
        package: String,
        /// The link or package the remote service opens instead; `None`: none.
        fallback: Option<String>,
    },
    /// Ask the TV over ADB, or do the command's fallback on the remote service while ADB is not
    /// connected (design D6 of the change adb-features).
    Adb(AdbCommand),
    /// Start a voice session on the TV (design D4 of the change voice-assistant), answered with
    /// a [`VoiceLink`] through [`DeviceCommands::voice`].
    Voice {
        /// How to start it.
        start: VoiceStart,
        /// The link's place in the task, from [`DeviceCommands::voice`].
        ticket: Ticket,
    },
}

/// A command over ADB (design D6 of the change adb-features): what the source list of a TV with ADB
/// asks for, and the user's own shell commands (design D10).
///
/// The fallback is used only while ADB is not connected, decided when the command is sent. Once it
/// was sent over ADB there is no second way: the TV may have done it.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum AdbCommand {
    /// Open an app as the TV's launcher does.
    OpenApp {
        /// The package of the app.
        package: String,
        /// The activity of the app, from the list; `None`: the TV is asked for it first.
        activity: Option<String>,
        /// The link or package the remote service opens instead (`installed::list::fallback`);
        /// every app of ADB's list has one.
        fallback: String,
    },
    /// Show an input of the TV.
    ShowInput {
        /// The TV's identifier of the input.
        id: String,
        /// The number of its HDMI port, by which some TVs are asked for it; `None` for another
        /// connector, or if it is not known.
        port: Option<u8>,
        /// The key pressed instead; `None` for an input without one.
        fallback: Option<KeyCode>,
    },
    /// Run this command of the user in the TV's shell, as it was written; checked by
    /// [`shell::step`](crate::adb::shell::step). It has no fallback.
    Shell(String),
}

impl AdbCommand {
    /// What the remote service is asked for instead: a link or a short key press; `None`: there
    /// is no other way.
    #[must_use]
    pub fn fallback(&self) -> Option<Command> {
        match self {
            AdbCommand::OpenApp { fallback, .. } => Some(Command::LaunchApp(fallback.clone())),
            AdbCommand::ShowInput { fallback, .. } => fallback.map(|key| Command::Key {
                key,
                direction: Direction::Short,
            }),
            AdbCommand::Shell(_) => None,
        }
    }
}

/// The number that ties a voice start to the link it is answered with.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Ticket(u64);

impl Ticket {
    /// A ticket no other start has had in this process.
    fn next() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Ticket(NEXT.fetch_add(1, Ordering::Relaxed))
    }
}

/// What a volume command asks of Google Cast.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VolumeChange {
    /// Up by this step, in percent of the range.
    Up(u8),
    /// Down by this step, in percent of the range.
    Down(u8),
    /// Mute when Google Cast reported the TV as not muted, unmute otherwise.
    MuteToggle,
}

impl Command {
    /// The connection the command needs. The steps of a [`Run`] each ask for their own.
    #[must_use]
    pub fn route(&self) -> Route {
        match self {
            Command::Key { .. }
            | Command::LaunchApp(_)
            | Command::Run(_)
            | Command::Hold(_)
            | Command::Release(_)
            | Command::Interrupted(_)
            | Command::Voice { .. } => Route::Remote,
            Command::Seek(_) => Route::Cast,
            Command::SetVolume(_) => Route::CastVolume,
            Command::Volume { .. } => Route::CastVolumeOrKey,
            Command::LaunchShield { fallback, .. } => Route::ShieldOrLink {
                fallback: fallback.is_some(),
            },
            Command::Adb(command) if command.fallback().is_some() => Route::AdbOrRemote,
            Command::Adb(_) => Route::Adb,
        }
    }
}

/// A command as the sequencer of the task carries it out (ADR 0009): its steps, planned
/// completely before anything is sent, and when it is answered. Built with [`Run::new`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Run {
    pub(crate) steps: Vec<Step>,
    pub(crate) answer: AnswerWhen,
    /// The entity the run is for, for a [`Command::Release`] of that entity.
    pub(crate) entity: Option<EntityId>,
    /// What makes another run the same command, which replaces what is left of this one.
    pub(crate) same: Option<SameKey>,
}

impl Run {
    /// A run of these steps, answered when the last one was handed to the TV.
    #[must_use]
    pub fn new(steps: Vec<Step>) -> Self {
        Self {
            steps,
            answer: AnswerWhen::Done,
            entity: None,
            same: None,
        }
    }

    /// The run, answered as `answer` says.
    #[must_use]
    pub fn answered(mut self, answer: AnswerWhen) -> Self {
        self.answer = answer;
        self
    }

    /// The run of `entity`: a [`Command::Release`] of the entity ends what is left of it.
    #[must_use]
    pub fn of(mut self, entity: EntityId) -> Self {
        self.entity = Some(entity);
        self
    }

    /// The run of a command that another run of the same entity with the same key replaces
    /// while it is carried out (design D7 of the change remote-entity).
    #[must_use]
    pub fn replaced_by(mut self, same: SameKey) -> Self {
        self.same = Some(same);
        self
    }

    /// The entity the run is for.
    #[must_use]
    pub fn entity(&self) -> Option<&EntityId> {
        self.entity.as_ref()
    }

    /// What makes another run the same command.
    #[must_use]
    pub fn same(&self) -> Option<&SameKey> {
        self.same.as_ref()
    }

    /// The steps, in order.
    #[must_use]
    pub fn steps(&self) -> &[Step] {
        &self.steps
    }

    /// When the run is answered.
    #[must_use]
    pub fn answer(&self) -> AnswerWhen {
        self.answer
    }
}

impl From<Command> for Run {
    /// A key or a link is a run of one step; a run stays itself.
    fn from(command: Command) -> Self {
        match command {
            Command::Run(run) => run,
            command => Run::new(vec![Step::Send(command)]),
        }
    }
}

/// One step of a [`Run`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    /// Send a key or a link. The machine decides whether it can be sent, as for a command.
    Send(Command),
    /// Wait this long after the step before was handed to the TV.
    Wait(Duration),
    /// Send nothing, but ask the machine whether a command could be sent now: the run of a
    /// command that has nothing to send, such as `on` for a TV that is on, is still answered
    /// "not connected" or "needs pairing" when the TV cannot be reached.
    Check,
}

impl Step {
    /// The text of the user's shell command the step runs.
    #[must_use]
    pub fn shell(&self) -> Option<&str> {
        match self {
            Step::Send(Command::Adb(AdbCommand::Shell(text))) => Some(text),
            _ => None,
        }
    }
}

/// When a [`Run`] is answered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum AnswerWhen {
    /// After its last step was handed to the TV, or when a step failed.
    Done,
    /// After its first step was handed to the TV, or when that step failed: the Integration
    /// API's repeat mode for a `send_cmd` with a `repeat` over 2 (design D6 of the change
    /// remote-entity). A later failure ends the run without an answer.
    Started,
    /// As soon as its first step is on its way to the TV, without waiting for the TV to answer it,
    /// or at once if the run has to wait behind another one: a held button with a shell command
    /// (design D10 of the change adb-features), whose answer can take longer than the Remote's
    /// next message about the button. A step that cannot be sent is still answered with its error.
    Accepted,
}

/// The identifier of an entity, such as `remote.0123456789ab`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct EntityId(pub String);

impl fmt::Display for EntityId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// What makes two runs of an entity the same command (design D7 of the change remote-entity): the
/// name of a `send_cmd` and its hold time.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SameKey {
    /// The command name as the Remote sent it.
    pub command: String,
    /// The hold time of the command.
    pub hold: Duration,
}

/// Why a command was not sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum CommandError {
    /// The TV is not connected, or the connection ended before the command was sent.
    NotConnected,
    /// The TV rejected the identity of the driver and has to be paired again.
    NeedsPairing,
    /// The queue of the TV is full.
    Busy,
    /// The connection refused the command; the kind tells why.
    Failed(ErrorKind),
    /// The task of the TV has ended: the TV was removed, or the driver stops.
    Stopped,
    /// Google Cast failed the command; the kind tells why (design D4 of the change
    /// cast-media-info).
    Cast(google_cast::ErrorKind),
    /// The TV did not grant voice, or push-to-talk, on the connection (design D8 of the change
    /// voice-assistant).
    VoiceNotGranted,
    /// The SHIELD has no app with the package (design D5 of the change shield-apps).
    AppNotFound,
    /// The SHIELD did not answer the launch in time; it may have started the app.
    Timeout,
    /// The SHIELD answered the launch with this other result.
    LaunchRefused(i32),
    /// The remote connection is up, but the SHIELD's app service is not, and the launch has no
    /// fallback.
    ShieldNotConnected,
    /// The remote connection is up, but ADB is not, and the command has no other way (design D6 of
    /// the change adb-features).
    AdbNotConnected,
    /// The TV answered over ADB that it did not start the app or the input: it has none of that
    /// kind anymore.
    AdbNotStarted,
    /// ADB failed the command; the kind tells why. Without an answer in time the TV may have done
    /// it.
    Adb(AdbErrorKind),
    /// The user's shell command ended with this exit code, or without one (design D10 of the change
    /// adb-features).
    AdbExit(Option<u8>),
    /// The user's shell command wrote more than [`MAX_OUTPUT`](crate::adb::shell::MAX_OUTPUT) and
    /// was ended.
    AdbOutput,
}

impl fmt::Display for CommandError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CommandError::NotConnected => f.write_str("the TV is not connected"),
            CommandError::NeedsPairing => f.write_str("the TV has to be paired again"),
            CommandError::Busy => f.write_str("too many commands for the TV"),
            CommandError::Failed(kind) => write!(f, "the command failed: {kind:?}"),
            CommandError::Stopped => f.write_str("the connection of the TV has ended"),
            CommandError::Cast(kind) => write!(f, "the Google Cast command failed: {kind:?}"),
            CommandError::VoiceNotGranted => {
                f.write_str("the TV did not grant voice on this connection")
            }
            CommandError::AppNotFound => f.write_str("the SHIELD has no such app"),
            CommandError::Timeout => f.write_str("the SHIELD did not answer in time"),
            CommandError::LaunchRefused(result) => {
                write!(f, "the SHIELD did not start the app (result {result})")
            }
            CommandError::ShieldNotConnected => {
                f.write_str("the app service of the SHIELD is not connected")
            }
            CommandError::AdbNotConnected => f.write_str("ADB of the TV is not connected"),
            CommandError::AdbNotStarted => f.write_str("the TV did not start the app or the input"),
            CommandError::Adb(kind) => write!(f, "the ADB command failed: {kind:?}"),
            CommandError::AdbExit(Some(code)) => {
                write!(f, "the shell command ended with the exit code {code}")
            }
            CommandError::AdbExit(None) => {
                f.write_str("the shell command ended without an exit code")
            }
            CommandError::AdbOutput => {
                f.write_str("the shell command wrote more than 256 KiB and was ended")
            }
        }
    }
}

impl std::error::Error for CommandError {}

impl From<CommandError> for entity::CommandError {
    /// The answer a Remote gets (design D9): 409 when the TV needs pairing, 400 for a request
    /// the TV cannot take, 503 for everything else. A failed Google Cast command (design D4 of
    /// the change cast-media-info): 500 when Google Cast refused it, did not answer it or plays
    /// nothing, 400 for a value it cannot take, 503 when the connection ended meanwhile. A
    /// SHIELD launch (design D5 of the change shield-apps): 404 for an app the SHIELD does not
    /// have, 408 without an answer in time. An ADB command (design D6 of the change adb-features):
    /// 404 for an app or an input the TV did not start, 408 without an answer in time, 503 when
    /// the connection ended meanwhile, 500 when the TV or the client refused it, and for a shell
    /// command of the user that failed (its design D10).
    fn from(error: CommandError) -> Self {
        let text = error.to_string();
        match error {
            CommandError::NeedsPairing => entity::CommandError::Conflict(text),
            CommandError::AppNotFound | CommandError::AdbNotStarted => {
                entity::CommandError::NotFound(text)
            }
            CommandError::Timeout | CommandError::Adb(AdbErrorKind::NoAnswer) => {
                entity::CommandError::Timeout
            }
            CommandError::Adb(kind) if !kind.ends_connection() => {
                entity::CommandError::Failed(text)
            }
            CommandError::Failed(ErrorKind::InvalidRequest)
            | CommandError::Cast(CastErrorKind::InvalidRequest) => {
                entity::CommandError::BadRequest(text)
            }
            CommandError::Cast(
                CastErrorKind::Refused | CastErrorKind::Timeout | CastErrorKind::NoMediaSession,
            )
            | CommandError::LaunchRefused(_)
            | CommandError::AdbExit(_)
            | CommandError::AdbOutput => entity::CommandError::Failed(text),
            _ => entity::CommandError::ServiceUnavailable(text),
        }
    }
}

/// A command in the queue, with where its result goes.
#[derive(Debug)]
pub(crate) struct Queued {
    pub(crate) command: Command,
    pub(crate) reply: oneshot::Sender<Result<(), CommandError>>,
    /// Where the link of a voice start goes, before its result.
    pub(crate) link: Option<oneshot::Sender<VoiceLink>>,
}

/// How the TV's voice session of a [`VoiceLink`] ended without [`VoiceLink::finish`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VoiceEnd {
    /// The TV stopped listening (design D7 of the change voice-assistant).
    ByTv,
    /// The TV could not start the push-to-talk session (error code 8); the connection stays.
    Rejected,
    /// The connection ended, or the task ended the session for another start.
    Lost,
}

/// The audio requests of a connection, without its type: what a [`VoiceLink`] sends.
pub trait VoiceAudio: Send + Sync + 'static {
    /// Sends audio of the voice session.
    fn send(&self, session: i32, audio: Vec<u8>) -> BoxedSend<'_>;

    /// Ends the voice session with "voice end".
    fn end(&self, session: i32) -> BoxedSend<'_>;
}

/// The future of a [`VoiceAudio`] request.
pub type BoxedSend<'a> = Pin<Box<dyn Future<Output = Result<(), Error>> + Send + 'a>>;

impl<R: TvRequests> VoiceAudio for R {
    fn send(&self, session: i32, audio: Vec<u8>) -> BoxedSend<'_> {
        Box::pin(self.send_voice(session, audio))
    }

    fn end(&self, session: i32) -> BoxedSend<'_> {
        Box::pin(self.end_voice(session))
    }
}

/// An open voice session on the TV, as the handler of the voice entity holds it (design D5 of
/// the change voice-assistant): the TV's identifier of the session, the audio requests of the
/// connection, how the task reports its end, and a guard. Dropping it without
/// [`finish`](Self::finish) makes the task end the TV's session.
pub struct VoiceLink {
    session: i32,
    audio: Arc<dyn VoiceAudio>,
    end: oneshot::Receiver<VoiceEnd>,
    /// The end once it was reported.
    ended: Option<VoiceEnd>,
    /// Told `()` by [`finish`](Self::finish); dropped otherwise, which the task sees.
    guard: Option<oneshot::Sender<()>>,
}

impl fmt::Debug for VoiceLink {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("VoiceLink")
            .field("session", &self.session)
            .finish_non_exhaustive()
    }
}

/// The task's side of a [`VoiceLink`].
#[derive(Debug)]
pub(crate) struct LinkEnds {
    /// Tells `Ok(())` once the link finished, an error once it was dropped without.
    pub(crate) guard: oneshot::Receiver<()>,
    /// Where the task reports an end of the session that the link did not make.
    pub(crate) end: oneshot::Sender<VoiceEnd>,
}

impl VoiceLink {
    /// A link to the voice session `session` with these audio requests, and the task's side.
    pub(crate) fn new(session: i32, audio: Arc<dyn VoiceAudio>) -> (Self, LinkEnds) {
        let (guard, guarded) = oneshot::channel();
        let (end_tx, end) = oneshot::channel();
        let link = Self {
            session,
            audio,
            end,
            ended: None,
            guard: Some(guard),
        };
        let ends = LinkEnds {
            guard: guarded,
            end: end_tx,
        };
        (link, ends)
    }

    /// The TV's identifier of the session: negative for push-to-talk.
    #[must_use]
    pub fn session(&self) -> i32 {
        self.session
    }

    /// Sends audio, as it arrives (design D3 of the change voice-assistant).
    ///
    /// # Errors
    ///
    /// The error of the connection: [`Error::NoVoiceSession`] when the session has ended,
    /// [`Error::Lost`] when the connection has.
    pub async fn send(&self, audio: Vec<u8>) -> Result<(), Error> {
        self.audio.send(self.session, audio).await
    }

    /// Waits until the task reports that the session ended without the link: by the TV, rejected
    /// or lost. Cancel-safe: a wait that is dropped loses nothing, and a later call returns the
    /// same end.
    pub async fn ended(&mut self) -> VoiceEnd {
        if let Some(end) = self.ended {
            return end;
        }
        // A task that is gone took the connection with it.
        let end = (&mut self.end).await.unwrap_or(VoiceEnd::Lost);
        self.ended = Some(end);
        end
    }

    /// Ends the session: the audio still waiting, then "voice end", and the task forgets it.
    ///
    /// # Errors
    ///
    /// The error of the connection.
    pub async fn finish(mut self) -> Result<(), Error> {
        let ended = self.audio.end(self.session).await;
        if let Some(guard) = self.guard.take() {
            let _ = guard.send(());
        }
        ended
    }
}

/// Sends the commands of the entities to the task of one TV. Cheap to clone; every clone sends
/// to the same task, also after the task was started again.
#[derive(Debug, Clone)]
pub struct DeviceCommands {
    queue: watch::Receiver<mpsc::Sender<Queued>>,
}

impl DeviceCommands {
    /// Sends the command and waits for its result, at most [`REPLY_LIMIT`].
    ///
    /// # Errors
    ///
    /// [`CommandError::Busy`] at once when [`QUEUE`] commands wait;
    /// [`CommandError::Stopped`] at once when the task of the TV has ended; otherwise what the
    /// task answers, and [`CommandError::NotConnected`] when no answer comes in time or the
    /// connection the command was sent on ended.
    pub async fn send(&self, command: Command) -> Result<(), CommandError> {
        self.queued(command, None).await
    }

    /// Starts a voice session on the TV as `start` says (design D4 of the change
    /// voice-assistant): a command of one step, in its place among the other commands of the
    /// TV, at most [`REPLY_LIMIT`].
    ///
    /// # Errors
    ///
    /// Those of [`send`](Self::send); [`CommandError::VoiceNotGranted`] when the TV did not grant
    /// voice or push-to-talk; [`CommandError::Failed`] with
    /// [`ErrorKind::RequestTimedOut`] when the TV did not ask for the session after the key.
    pub async fn voice(&self, start: VoiceStart) -> Result<VoiceLink, CommandError> {
        let (link, linked) = oneshot::channel();
        let command = Command::Voice {
            start,
            ticket: Ticket::next(),
        };
        self.queued(command, Some(link)).await?;
        // The task hands the link over before it answers.
        linked.await.map_err(|_| CommandError::NotConnected)
    }

    async fn queued(
        &self,
        command: Command,
        link: Option<oneshot::Sender<VoiceLink>>,
    ) -> Result<(), CommandError> {
        let queue = self.queue.borrow().clone();
        let (reply, result) = oneshot::channel();
        queue
            .try_send(Queued {
                command,
                reply,
                link,
            })
            .map_err(|error| match error {
                TrySendError::Full(_) => CommandError::Busy,
                TrySendError::Closed(_) => CommandError::Stopped,
            })?;
        match tokio::time::timeout(REPLY_LIMIT, result).await {
            Ok(Ok(result)) => result,
            // The task dropped the command: the connection it was sent on ended.
            Ok(Err(_)) | Err(_) => Err(CommandError::NotConnected),
        }
    }
}

/// The queue of a TV, on the side of its task.
#[derive(Debug)]
pub struct CommandReceiver {
    rx: mpsc::Receiver<Queued>,
}

impl CommandReceiver {
    /// The next command; `None` when every [`DeviceCommands`] is gone and the queue is empty.
    pub(crate) async fn recv(&mut self) -> Option<Queued> {
        self.rx.recv().await
    }
}

/// Opens the queue of a TV for each task that is started for it; held by the registry.
/// Dropping it ends the queue: [`DeviceCommands::send`] gives [`CommandError::Stopped`] once the
/// last task has ended.
#[derive(Debug)]
pub struct CommandQueues {
    current: watch::Sender<mpsc::Sender<Queued>>,
}

impl CommandQueues {
    /// A new queue for a task that starts. The commands still waiting in the queue of a task
    /// before it are answered [`CommandError::NotConnected`].
    #[must_use]
    pub fn open(&self) -> CommandReceiver {
        let (tx, rx) = mpsc::channel(QUEUE);
        self.current.send_replace(tx);
        CommandReceiver { rx }
    }
}

/// The commands of a TV, and its queues. Until a queue is [opened](CommandQueues::open), a
/// command gives [`CommandError::Stopped`].
#[must_use]
pub fn channel() -> (DeviceCommands, CommandQueues) {
    // A queue nobody receives from: closed.
    let (closed, _) = mpsc::channel(1);
    let (current, queue) = watch::channel(closed);
    (DeviceCommands { queue }, CommandQueues { current })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key() -> Command {
        Command::Key {
            key: "HOME".parse().expect("a key"),
            direction: Direction::Short,
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_command_gets_the_answer_of_the_task() {
        let (commands, queues) = channel();
        let mut rx = queues.open();
        let task = tokio::spawn(async move {
            let first = rx.recv().await.expect("a command");
            assert_eq!(first.command, key());
            first.reply.send(Ok(())).expect("waits");
            let second = rx.recv().await.expect("a command");
            second
                .reply
                .send(Err(CommandError::NeedsPairing))
                .expect("waits");
        });
        assert_eq!(commands.send(key()).await, Ok(()));
        assert_eq!(commands.send(key()).await, Err(CommandError::NeedsPairing));
        task.await.expect("the task");
    }

    #[tokio::test(start_paused = true)]
    async fn a_full_queue_gives_busy() {
        let (commands, queues) = channel();
        let _rx = queues.open();
        let waiting: Vec<_> = (0..QUEUE)
            .map(|_| {
                let commands = commands.clone();
                tokio::spawn(async move { commands.send(key()).await })
            })
            .collect();
        tokio::task::yield_now().await;
        assert_eq!(commands.send(key()).await, Err(CommandError::Busy));
        // The others wait for an answer that never comes.
        for waiting in waiting {
            assert_eq!(
                waiting.await.expect("a result"),
                Err(CommandError::NotConnected)
            );
        }
    }

    #[tokio::test(start_paused = true)]
    async fn an_answer_that_never_comes_gives_not_connected_after_the_limit() {
        let (commands, queues) = channel();
        let mut rx = queues.open();
        let held = tokio::spawn(async move {
            let queued = rx.recv().await.expect("a command");
            // Held, never answered.
            tokio::time::sleep(Duration::from_secs(60)).await;
            drop(queued);
        });
        let started = tokio::time::Instant::now();
        assert_eq!(commands.send(key()).await, Err(CommandError::NotConnected));
        assert_eq!(started.elapsed(), REPLY_LIMIT);
        held.abort();
    }

    #[tokio::test(start_paused = true)]
    async fn a_dropped_command_gives_not_connected() {
        let (commands, queues) = channel();
        let mut rx = queues.open();
        tokio::spawn(async move {
            let queued = rx.recv().await.expect("a command");
            drop(queued);
            rx
        });
        assert_eq!(commands.send(key()).await, Err(CommandError::NotConnected));
    }

    #[tokio::test(start_paused = true)]
    async fn an_ended_task_gives_stopped() {
        let (commands, queues) = channel();
        assert_eq!(commands.send(key()).await, Err(CommandError::Stopped));
        let rx = queues.open();
        drop(rx);
        assert_eq!(commands.send(key()).await, Err(CommandError::Stopped));
        drop(queues);
        assert_eq!(commands.send(key()).await, Err(CommandError::Stopped));
    }

    #[tokio::test(start_paused = true)]
    async fn a_task_started_again_takes_the_commands_of_every_clone() {
        let (commands, queues) = channel();
        let clone = commands.clone();
        drop(queues.open());
        let mut rx = queues.open();
        tokio::spawn(async move {
            while let Some(queued) = rx.recv().await {
                let _ = queued.reply.send(Ok(()));
            }
        });
        assert_eq!(clone.send(key()).await, Ok(()));
        assert_eq!(commands.send(key()).await, Ok(()));
    }

    #[test]
    fn the_answers_of_a_remote() {
        let status = |error: CommandError| entity::CommandError::from(error).status();
        assert_eq!(status(CommandError::NotConnected), 503);
        assert_eq!(status(CommandError::NeedsPairing), 409);
        assert_eq!(status(CommandError::Busy), 503);
        assert_eq!(status(CommandError::Failed(ErrorKind::InvalidRequest)), 400);
        assert_eq!(status(CommandError::Failed(ErrorKind::Lost)), 503);
        assert_eq!(status(CommandError::Stopped), 503);
        assert_eq!(status(CommandError::VoiceNotGranted), 503);
        assert_eq!(status(CommandError::AppNotFound), 404);
        assert_eq!(status(CommandError::Timeout), 408);
        assert_eq!(status(CommandError::LaunchRefused(2)), 500);
        assert_eq!(status(CommandError::ShieldNotConnected), 503);
        assert_eq!(status(CommandError::AdbNotConnected), 503);
        assert_eq!(status(CommandError::AdbNotStarted), 404);
        assert_eq!(status(CommandError::AdbExit(Some(127))), 500);
        assert_eq!(status(CommandError::AdbExit(None)), 500);
        assert_eq!(status(CommandError::AdbOutput), 500);
        let text = CommandError::AdbExit(Some(127)).to_string();
        assert!(text.contains("127"), "{text}");
    }

    /// Design D6 of the change adb-features: "timeout" without an answer, "service unavailable"
    /// when the connection ended meanwhile.
    #[test]
    fn the_answers_of_a_failed_adb_command() {
        let status = |kind| entity::CommandError::from(CommandError::Adb(kind)).status();
        assert_eq!(status(AdbErrorKind::NoAnswer), 408);
        for kind in [
            AdbErrorKind::Lost,
            AdbErrorKind::Protocol,
            AdbErrorKind::Closed,
        ] {
            assert_eq!(status(kind), 503, "{kind:?}");
        }
        for kind in [AdbErrorKind::Refused, AdbErrorKind::RefusedLocally] {
            assert_eq!(status(kind), 500, "{kind:?}");
        }
    }

    #[test]
    fn the_answers_of_a_failed_google_cast_command() {
        let status = |kind| entity::CommandError::from(CommandError::Cast(kind)).status();
        for kind in [
            CastErrorKind::Refused,
            CastErrorKind::Timeout,
            CastErrorKind::NoMediaSession,
        ] {
            assert_eq!(status(kind), 500, "{kind:?}");
        }
        assert_eq!(status(CastErrorKind::InvalidRequest), 400);
        for kind in [
            CastErrorKind::Lost,
            CastErrorKind::Closed,
            CastErrorKind::Unreachable,
            CastErrorKind::Protocol,
        ] {
            assert_eq!(status(kind), 503, "{kind:?}");
        }
    }

    #[test]
    fn each_command_names_its_connection() {
        let hdmi: KeyCode = "TV_INPUT_HDMI_1".parse().expect("a key");
        let volume_up = Command::Volume {
            change: VolumeChange::Up(5),
            key: "VOLUME_UP".parse().expect("a key"),
        };
        for (command, route) in [
            (key(), Route::Remote),
            (Command::LaunchApp("netflix://".to_owned()), Route::Remote),
            (Command::Run(Run::new(Vec::new())), Route::Remote),
            (Command::Seek(600), Route::Cast),
            (
                Command::Voice {
                    start: VoiceStart::default(),
                    ticket: Ticket::next(),
                },
                Route::Remote,
            ),
            (Command::SetVolume(30), Route::CastVolume),
            (volume_up, Route::CastVolumeOrKey),
            (
                Command::LaunchShield {
                    package: "org.xbmc.kodi".to_owned(),
                    fallback: None,
                },
                Route::ShieldOrLink { fallback: false },
            ),
            (
                Command::LaunchShield {
                    package: "com.netflix.ninja".to_owned(),
                    fallback: Some("netflix://".to_owned()),
                },
                Route::ShieldOrLink { fallback: true },
            ),
            (
                Command::Adb(AdbCommand::OpenApp {
                    package: "org.xbmc.kodi".to_owned(),
                    activity: None,
                    fallback: "org.xbmc.kodi".to_owned(),
                }),
                Route::AdbOrRemote,
            ),
            (
                Command::Adb(AdbCommand::ShowInput {
                    id: "com.example.tvinput/.Hdmi/HW5".to_owned(),
                    port: Some(1),
                    fallback: Some(hdmi),
                }),
                Route::AdbOrRemote,
            ),
            (
                Command::Adb(AdbCommand::ShowInput {
                    id: "com.example.tvinput/.Tuner/HW0".to_owned(),
                    port: None,
                    fallback: None,
                }),
                Route::Adb,
            ),
            (
                Command::Adb(AdbCommand::Shell("input keyevent 26".to_owned())),
                Route::Adb,
            ),
        ] {
            assert_eq!(command.route(), route, "{command:?}");
        }
    }

    /// Design D6 of the change adb-features: an app has its link, an input its key or nothing.
    #[test]
    fn the_fallback_of_an_adb_command_is_a_link_or_a_key() {
        let hdmi: KeyCode = "TV_INPUT_HDMI_2".parse().expect("a key");
        let open = AdbCommand::OpenApp {
            package: "com.netflix.ninja".to_owned(),
            activity: Some("com.netflix.ninja.MainActivity".to_owned()),
            fallback: "netflix://".to_owned(),
        };
        assert_eq!(
            open.fallback(),
            Some(Command::LaunchApp("netflix://".to_owned()))
        );
        let show = |fallback| AdbCommand::ShowInput {
            id: "com.example.tvinput/.Hdmi/HW6".to_owned(),
            port: Some(2),
            fallback,
        };
        assert_eq!(
            show(Some(hdmi)).fallback(),
            Some(Command::Key {
                key: hdmi,
                direction: Direction::Short
            })
        );
        assert_eq!(show(None).fallback(), None);
    }
}
