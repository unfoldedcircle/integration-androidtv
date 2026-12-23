//! The client of the helper program on the TV (design D15 of the change adb-helper).
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.
//!
//! The helper is a small program the client writes to the TV as one file and starts as one
//! long-running command of the TV's shell. It only reads: the launcher's apps with their names
//! and images, the TV's inputs with their labels, the app in front, and the media sessions with
//! their artwork, which it reports as they change. It tells what the TV's shell cannot.
//!
//! ```no_run
//! use adb_client::helper::{Capability, Event, Helper, HelperOptions};
//! use adb_client::{Client, query};
//!
//! # async fn example(client: Client) -> Result<(), adb_client::helper::HelperError> {
//! let requests = client.requests();
//! let (helper, mut events) = Helper::start(&requests, HelperOptions::default()).await?;
//! for app in helper.apps().await? {
//!     println!("{}: {}", app.component.package(), app.label);
//! }
//! if helper.info().has(Capability::Media) {
//!     helper.watch(true, true).await?;
//! } else {
//!     // The shell's query tells the sessions without their artwork.
//!     let _ = query::media(&requests).await;
//! }
//! loop {
//!     match events.recv().await {
//!         Ok(Event::Media(session)) => println!("{}: {:?}", session.package, session.state),
//!         Ok(Event::MediaGone(session)) => println!("session {session} is gone"),
//!         Ok(_) => {}
//!         // The helper ended; the kind of the error says what to do.
//!         Err(reason) => return Err(reason),
//!     }
//! }
//! # }
//! ```
//!
//! # Starting
//!
//! [`Helper::start`] refuses a TV without `shell_v2` with nothing sent. Else it asks whether the
//! helper's file is there, writes it if not (the one file this crate writes on a TV, read-only,
//! named after the hash of its bytes; the files of other versions are removed), starts the
//! command and waits up to 20 s for the greeting. A process that ends before its greeting gets
//! the file written again and one more start, unless this call wrote the file already or the
//! process ended with an exit code of the helper's own ([`EXIT_SYSTEM_GONE`], [`EXIT_ERROR`],
//! [`EXIT_NO_CONTEXT`]): the file is the helper then. [`remove`] deletes the file.
//!
//! # When Android's system process restarts
//!
//! The helper's process and the ADB connection live on when Android's system process ends and
//! starts again, but everything the helper holds of Android is dead then. The helper notices it
//! with its next call into Android (within a second while the app in front is watched, with the
//! client's `ping` after at most [`PING_AFTER`] otherwise) and exits with [`EXIT_SYSTEM_GONE`].
//! That is an end of the kind [`HelperErrorKind::Ended`]: the owner starts the helper again,
//! after a delay that gives Android the time to start. This is how the helper is written and
//! was not seen on a device.
//!
//! # The helper never starts again by itself
//!
//! A helper ends once, with a [`HelperError`]: every request that waits and [`Events::recv`] end
//! with it, and [`Helper::closed`] tells it. Its [kind](HelperError::kind) says what the owner
//! does: use the queries of the TV's shell ([`HelperErrorKind::Unavailable`]), start the helper
//! again with a limit and a delay of its own ([`HelperErrorKind::Ended`]), or handle the end of
//! the connection ([`HelperErrorKind::Connection`]). The crate does none of it (ADR 0003).
//!
//! # A caller that does not take the events
//!
//! The events wait in a queue of [`EVENT_QUEUE`]. When it is full:
//! - **while nothing is asked of the helper**, the task stops reading the helper's output, and
//!   the crate's flow control stops that output at the TV's ADB service. No memory grows in the
//!   client. What happens on the TV then is inferred from how Android works and was not seen on
//!   a device: the helper goes on writing into the pipe to the ADB service, and is held back
//!   only when that pipe (64 KiB on Linux) and the service's own buffer are full. Only from
//!   then on does it keep the newest state of each session only. So a caller that takes the
//!   events again first gets what filled those buffers: a run of states that may be minutes
//!   old, in their order, and the current ones after them. No change of a state is lost, but
//!   the caller is behind until it has taken them all. A [`MediaSession`] tells the TV's clock
//!   of its line, by which a caller sees how old a state is.
//! - **while a request waits for its answer** (one of the caller's, or the `ping` the client
//!   writes after 30 s without a line), the task reads on, because the answer is behind the
//!   events. An event that finds the queue full then is dropped and counted, and the count is
//!   delivered as [`Event::Missed`] before the next event, or before the end of the helper if
//!   that comes first. A caller that gets it forgets the sessions it knows and calls
//!   [`Helper::watch`] again: the helper then tells the current state.
//!
//! So a caller may wait for a request in the task that takes the events, and a caller that takes
//! no events for more than 30 s may miss some and is told. Dropping [`Events`] discards the
//! events; the requests go on.
//!
//! **What a caller that does not take the events learns late.** While the helper's output is
//! not read, the end of its process is not seen either: the TV tells it behind the output that
//! waits. It is seen when the caller takes an event, at its next request, or with the client's
//! `ping` after at most [`PING_AFTER`]; every request and [`Helper::closed`] wait as long. A line
//! that fails because the TV closed the command does not end the helper by itself: what the TV
//! sent before is read to its end, events without room are missed, and the exit code is told.
//! The end of the connection is seen at once in either case.
//!
//! # Giving up
//!
//! - **A request that is dropped** while it waits in the queue is not made. Once its line is
//!   written, the helper answers it all the same: the answer is discarded, and its place among
//!   the [`REQUESTS_MAX`] requests in flight is free when the answer came. Nothing is written
//!   to take it back.
//! - **[`Helper::close`]** asks the helper to exit, gives it [`CLOSE_TIME`], and closes the
//!   command's stream. The requests that wait end as [`HelperError::Closed`].
//! - **Dropping the [`Helper`]** closes the command's stream at once and writes nothing; the
//!   TV's ADB service then ends the process. The same happens when the future of
//!   [`Helper::start`] is dropped.
//!
//! In each case the stream is closed, so nothing of the helper stays on the TV but its file.
//!
//! # Bounds
//!
//! The helper's lines are not trusted: one outside the protocol or its bounds ends the helper as
//! a protocol error, and the connection stays open. The bounds, with their constants, are in the
//! table of the [crate's documentation](crate#bounds).
//!
//! # Nothing of the TV in the log
//!
//! No line of the helper in either direction, no label, title or name, no byte of an image and
//! nothing of the helper's error text is logged at any level, and the `Debug` output of the
//! types that hold them leaves them out (design D17). Logged at debug: the kind and the size of
//! a line, the helper's versions, a missing capability with its reason, and how the helper ended
//! with its exit code.

use std::collections::{HashMap, VecDeque};
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::time::Duration;

use bytes::{Buf, Bytes};
use tokio::sync::mpsc::error::{TryRecvError, TrySendError};
use tokio::sync::{mpsc, oneshot, watch};
use tokio::time::Instant;
use tracing::{debug, trace};

pub use crate::core::helper::machine::{
    ANSWER_TIME, CLOSE_TIME, ERROR_TEXT_MAX, EXIT_ERROR, EXIT_NO_CONTEXT, EXIT_SYSTEM_GONE, Ended,
    ErrorText, Event, GREETING_TIME, HelperError, HelperErrorKind, PING_AFTER, REQUESTS_MAX,
    RequestError, Unavailable, Violation,
};
pub use crate::core::helper::message::{
    App, AppImage, Artwork, Capability, Foreground, HelperInfo, Image, ImageFormat, ImageHash,
    ImageKind, MediaSession, Missing, SessionId, TvInput,
};

use crate::core::helper::install::{
    DEX, DIRECTORY, FILE_MODE, REPAIR_WRITES, check_command, cleanup_command, hash, path,
    remove_command, start_command,
};
use crate::core::helper::machine::{Input, Machine, Output, Reply, RequestId, is_helpers_own};
use crate::core::helper::message::Request;
use crate::core::shell::Channel;
use crate::{CommandEvent, CommandLimits, CommandStream, Error, Requests, StreamWriter};

/// The most events that wait for the caller. See the [module](self) for what happens then.
pub const EVENT_QUEUE: usize = 32;

/// The most requests that wait for the helper's task to take them. A further one is refused as
/// busy. The task takes them at once, so this is reached only by a burst.
pub const REQUEST_QUEUE: usize = 8;

/// How long the task waits before it tries a line again that the connection refused as busy.
const WRITE_RETRY: Duration = Duration::from_millis(100);

/// What a caller sets for a helper. Nothing yet: made with `HelperOptions::default()`, so an
/// option that is added later changes no caller.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct HelperOptions {}

/// How a helper was started, for a tool that shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Started {
    /// The path of the helper's file on the TV.
    pub path: &'static str,
    /// Whether this start wrote the file: it was not there, or the process ended before its
    /// greeting.
    pub written: bool,
    /// Whether the process ended before its greeting once, and greeted after the file was
    /// written again.
    pub repaired: bool,
    /// The time from the start of the command to the greeting.
    pub greeting: Duration,
}

/// Why the helper's files were not removed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum RemoveError {
    /// The TV's shell did not remove them.
    #[error("the TV did not remove the helper's files (exit code {exit_code:?})")]
    Failed {
        /// The exit code of the command.
        exit_code: Option<u8>,
    },
    /// The command had no answer; the errors are those of [`Requests::shell`].
    #[error(transparent)]
    Client(#[from] Error),
}

/// Deletes every file of the helper on the TV: the one of this version, those of other versions,
/// and what a write that was given up left. For a caller that turns ADB off for a TV.
///
/// It runs one `rm -f` and ends no helper. A caller with a helper that runs closes it first
/// ([`Helper::close`]) and then calls this: Android keeps a deleted file for the process that
/// has it open, so a helper that is not closed goes on running from the file that is gone.
///
/// On a TV without `shell_v2` nothing is sent: the helper's file was never written there.
///
/// # Errors
///
/// Those of [`RemoveError`]. The connection stays open with each of them, unless it is the reason
/// the connection ended for.
pub async fn remove(requests: &Requests) -> Result<(), RemoveError> {
    if !requests.separated() {
        return Ok(());
    }
    let command = remove_command(DIRECTORY);
    let output = requests.shell(&command, CommandLimits::default()).await?;
    debug!(exit_code = ?output.exit_code, "the helper's files removed");
    match output.exit_code {
        Some(0) => Ok(()),
        exit_code => Err(RemoveError::Failed { exit_code }),
    }
}

/// A request on its way to the task.
enum Ask {
    Request {
        id: RequestId,
        request: Request,
        reply: oneshot::Sender<Result<Reply, HelperError>>,
    },
    /// The caller closes the helper.
    Close,
}

/// A helper that runs on a TV, from [`Helper::start`]. Dropping it ends the helper's process.
/// See the [module](self).
#[derive(Debug)]
pub struct Helper {
    info: HelperInfo,
    started: Started,
    asks: mpsc::Sender<Ask>,
    /// The numbers of the requests; none is used twice.
    ids: AtomicU64,
    /// The reason the helper ended, once it has.
    end: watch::Receiver<Option<HelperError>>,
    /// The entries and events the task left out.
    unread: Arc<AtomicU64>,
}

/// What a helper says by itself, from [`Helper::start`]: nothing until [`Helper::watch`] asked
/// for it.
#[derive(Debug)]
pub struct Events {
    queue: mpsc::Receiver<(Event, Instant)>,
    end: watch::Receiver<Option<HelperError>>,
    /// The events that were dropped and not told when the helper ended.
    missed: Arc<AtomicU32>,
}

impl Events {
    /// The next event. When the helper has ended and the events before its end are taken, the
    /// reason it ended for, again with every later call. Events that were dropped before the
    /// end are told as [`Event::Missed`] before it.
    ///
    /// Cancel-safe: no event is lost when the future is dropped.
    ///
    /// # Errors
    ///
    /// The reason the helper ended for; [`HelperError::Closed`] if its owner closed or dropped
    /// it.
    pub async fn recv(&mut self) -> Result<Event, HelperError> {
        self.recv_with_time().await.map(|(event, _)| event)
    }

    /// As [`Events::recv`], with the time the helper's task took the output with the event's
    /// line from the connection: for a caller that counts a position on.
    ///
    /// [`MediaSession::position_now`] is the position at the TV's clock of the line
    /// ([`MediaSession::clock`]). This time is the caller's clock for the same moment, later by
    /// what the line took to arrive, and not later by what the event waited in the queue for
    /// the caller. It is later by more for a line that waited on the TV, as lines do after the
    /// caller did not take the events for a while (the [module](self)): a caller that needs the
    /// position exactly keeps the smallest difference between this time and the TV's clock it
    /// has seen, and counts from the TV's clock.
    ///
    /// Cancel-safe, as [`Events::recv`].
    ///
    /// # Errors
    ///
    /// Those of [`Events::recv`].
    pub async fn recv_with_time(&mut self) -> Result<(Event, Instant), HelperError> {
        match self.queue.recv().await {
            Some(event) => Ok(event),
            None => match self.missed.swap(0, Ordering::Relaxed) {
                0 => Err(end_reason(&self.end).await),
                missed => Ok((Event::Missed(missed), Instant::now())),
            },
        }
    }
}

/// The reason a helper ended for, once its task is gone.
async fn end_reason(end: &watch::Receiver<Option<HelperError>>) -> HelperError {
    let mut end = end.clone();
    match end.wait_for(Option::is_some).await {
        Ok(reason) => reason.clone().unwrap_or(HelperError::Closed),
        // The task is gone without a reason: it was stopped with its runtime.
        Err(_) => HelperError::Closed,
    }
}

impl Helper {
    /// Starts the helper on the TV of `requests` and returns it with its events, once it
    /// greeted. See the [module](self) for the steps.
    ///
    /// Dropping the future gives the start up: the command is ended if it was started. A file
    /// that was written stays.
    ///
    /// # Errors
    ///
    /// - [`HelperErrorKind::Unavailable`]: the TV has no `shell_v2` (nothing was sent), the TV
    ///   did not take the file or refused the command, the process ended before its greeting
    ///   also after the file was written again, no greeting came within 20 s, or the helper
    ///   speaks another version of the protocol. Use the queries of the TV's shell, and do not
    ///   start the helper again on this connection.
    /// - [`HelperErrorKind::Ended`]: the first line of the command was not a greeting, or a
    ///   step of the start ended with an error of the client that passes
    ///   ([`Ended::NotStarted`]: the connection was busy, or the TV did not answer in time).
    ///   The start may be tried again, with a limit and a delay.
    /// - [`HelperErrorKind::Connection`]: the connection ended meanwhile.
    pub async fn start(
        requests: &Requests,
        options: HelperOptions,
    ) -> Result<(Self, Events), HelperError> {
        let HelperOptions {} = options;
        if !requests.separated() {
            debug!("no helper on a TV without shell_v2");
            return Err(HelperError::Unavailable(Unavailable::NotSupported));
        }
        let path = path();
        let check = check_command(path);
        let output = requests
            .shell(&check, CommandLimits::default())
            .await
            .map_err(not_installed)?;
        let mut written = false;
        if output.exit_code != Some(0) {
            install(requests, path).await?;
            written = true;
        }
        debug!(dex = %hash(DEX), written, "the helper's file is on the TV");

        let mut repairs = 0;
        loop {
            match Starting::attempt(requests, path).await {
                Ok(starting) => {
                    let started = Started {
                        path,
                        written,
                        repaired: repairs > 0,
                        greeting: starting.greeting,
                    };
                    return Ok(starting.run(started));
                }
                // A file of the name that is not the helper: written again, once. Not after an
                // exit code of the helper's own: the file is the helper then, and the same file
                // would end the same way.
                Err(HelperError::Unavailable(Unavailable::Exited { exit_code, .. }))
                    if !written
                        && repairs < REPAIR_WRITES
                        && !exit_code.is_some_and(is_helpers_own) =>
                {
                    debug!(
                        ?exit_code,
                        "the helper ended before its greeting; its file is written again"
                    );
                    install(requests, path).await?;
                    written = true;
                    repairs += 1;
                }
                Err(reason) => return Err(reason),
            }
        }
    }

    /// What the helper said in its greeting: its versions, the TV's API level, and what it can
    /// do on this TV, with the reason for what it cannot.
    #[must_use]
    pub fn info(&self) -> &HelperInfo {
        &self.info
    }

    /// How this helper was started.
    #[must_use]
    pub fn started(&self) -> &Started {
        &self.started
    }

    /// The apps of the TV's launcher, with their names in the TV's language and whether each has
    /// a banner. Needs [`Capability::Apps`].
    ///
    /// # Errors
    ///
    /// As for [`Helper::foreground`].
    pub async fn apps(&self) -> Result<Vec<App>, HelperError> {
        match self.ask(Request::Apps).await? {
            Reply::Apps(apps) => Ok(apps),
            _ => Err(mismatch()),
        }
    }

    /// The banner or the icon of an app, as the TV's launcher shows it: of the activity
    /// `activity` of `package`, or of the package's launcher activity. Needs
    /// [`Capability::Images`].
    ///
    /// # Errors
    ///
    /// As for [`Helper::foreground`]; [`RequestError::NotFound`] if the app is not there or has
    /// no image of the kind, [`RequestError::TooLarge`] if the image stays over 128 KiB,
    /// [`RequestError::NotAllowed`] for a package or an activity that is no name of one.
    pub async fn image(
        &self,
        package: &str,
        activity: Option<&str>,
        kind: AppImage,
    ) -> Result<Image, HelperError> {
        let request = Request::Image {
            package: package.to_owned(),
            activity: activity.map(str::to_owned),
            kind,
        };
        match self.ask(request).await? {
            Reply::Image(image) => Ok(image),
            _ => Err(mismatch()),
        }
    }

    /// The TV's inputs with their labels, the labels the user gave them, and their states. Needs
    /// [`Capability::Inputs`].
    ///
    /// # Errors
    ///
    /// As for [`Helper::foreground`].
    pub async fn inputs(&self) -> Result<Vec<TvInput>, HelperError> {
        match self.ask(Request::Inputs).await? {
            Reply::Inputs(inputs) => Ok(inputs),
            _ => Err(mismatch()),
        }
    }

    /// The app in front and whether the TV is in use. Needs [`Capability::Foreground`].
    ///
    /// # Errors
    ///
    /// - [`HelperErrorKind::Request`]: this request failed and the helper stays.
    ///   [`RequestError::Unsupported`] if the helper lacks the capability on this TV (nothing is
    ///   written then), [`RequestError::Busy`] if [`REQUESTS_MAX`] requests are in flight, and
    ///   [`RequestError::Failed`] if Android failed it.
    /// - Every other kind: the helper has ended, for this reason.
    pub async fn foreground(&self) -> Result<Foreground, HelperError> {
        match self.ask(Request::Foreground).await? {
            Reply::Foreground(foreground) => Ok(foreground),
            _ => Err(mismatch()),
        }
    }

    /// Asks the helper to report the media sessions (`media`, needs [`Capability::Media`]) and
    /// the app in front (`foreground`, needs [`Capability::Foreground`]) as they change, from now
    /// on, as [`Events`]. The current state of what is watched comes first, also when it was
    /// watched before: calling it again is how a caller that missed events catches up.
    /// `watch(false, false)` stops the events.
    ///
    /// # Errors
    ///
    /// As for [`Helper::foreground`].
    pub async fn watch(&self, media: bool, foreground: bool) -> Result<(), HelperError> {
        match self.ask(Request::Watch { media, foreground }).await? {
            Reply::Done => Ok(()),
            _ => Err(mismatch()),
        }
    }

    /// The artwork of a media session: the image with the hash a [`MediaSession`] of an event
    /// named. Needs [`Capability::Artwork`].
    ///
    /// # Errors
    ///
    /// As for [`Helper::foreground`]; [`RequestError::Gone`] if the session is not reported any
    /// more or shows another image by now.
    pub async fn artwork(&self, session: SessionId, hash: ImageHash) -> Result<Image, HelperError> {
        match self.ask(Request::Artwork { session, hash }).await? {
            Reply::Image(image) => Ok(image),
            _ => Err(mismatch()),
        }
    }

    /// How many entries of [`Helper::apps`] and [`Helper::inputs`] and how many events were left
    /// out since the start, because the package, the activity or the identifier the TV gave for
    /// them is none the crate takes: empty, over 255 bytes, or with a control character, white
    /// space or a `/` where a name cannot hold one. The helper stays; what the caller got is less
    /// than what the TV has. A session that was left out can still be told as
    /// [gone](Event::MediaGone).
    #[must_use]
    pub fn unread(&self) -> u64 {
        self.unread.load(Ordering::Relaxed)
    }

    /// Waits until the helper has ended and returns the reason. With a helper that has ended, at
    /// once.
    pub async fn closed(&self) -> HelperError {
        end_reason(&self.end).await
    }

    /// Whether the helper has ended: every request fails at once then, for the reason
    /// [`Helper::closed`] returns. An owner that asks again whenever a request failed looks here
    /// first, so that it takes the end from its [`Events`] instead of asking for ever.
    #[must_use]
    pub fn has_ended(&self) -> bool {
        // A task that is gone without a reason takes no request either.
        self.end.borrow().is_some() || self.asks.is_closed()
    }

    /// Ends the helper: it is asked to exit and has [`CLOSE_TIME`] for it, then the command's
    /// stream is closed. Returns when that is done. The requests that wait, and every later
    /// one, end as [`HelperError::Closed`].
    ///
    /// It takes the helper by reference, so an owner that shares the helper with the tasks that
    /// ask can close it while they wait. A close whose future is dropped may happen all the
    /// same; drop the `Helper` to end it at once.
    pub async fn close(&self) {
        // Refused only by a task that is gone.
        let _ = self.asks.send(Ask::Close).await;
        end_reason(&self.end).await;
    }

    /// Hands a request to the task and waits for its answer.
    async fn ask(&self, request: Request) -> Result<Reply, HelperError> {
        let id = self.ids.fetch_add(1, Ordering::Relaxed);
        let (reply, answer) = oneshot::channel();
        let ask = Ask::Request { id, request, reply };
        match self.asks.try_send(ask) {
            Ok(()) => {}
            Err(TrySendError::Full(_)) => return Err(HelperError::Request(RequestError::Busy)),
            // The helper has ended: its task tells the reason next.
            Err(TrySendError::Closed(_)) => return Err(end_reason(&self.end).await),
        }
        match answer.await {
            Ok(result) => result,
            Err(_) => Err(end_reason(&self.end).await),
        }
    }
}

/// An answer of another kind than its request has: a fault of the crate, not of a TV.
fn mismatch() -> HelperError {
    HelperError::Request(RequestError::Rejected)
}

/// The error of a step of the start that the client ended: `step` is what it is when the TV
/// refused the step. An error that passes is none that says the TV cannot run the helper
/// (review finding I3: one busy moment turned the helper off for the whole connection).
fn start_error(error: Error, step: fn(Error) -> Unavailable) -> HelperError {
    if error.kind().ends_connection() {
        return HelperError::Connection(error);
    }
    match error {
        // No room in the connection now, or a TV that is slow now.
        Error::Busy(_) | Error::NotReady | Error::NoAnswer(..) => {
            HelperError::Ended(Ended::NotStarted(error))
        }
        // The TV refused, or the client cannot ask this TV at all.
        _ => HelperError::Unavailable(step(error)),
    }
}

/// The error of a step that checks or writes the helper's file.
fn not_installed(error: Error) -> HelperError {
    start_error(error, Unavailable::Install)
}

/// Writes the helper's file and removes the other files of its name.
async fn install(requests: &Requests, path: &str) -> Result<(), HelperError> {
    requests
        .write_file(path, FILE_MODE, Bytes::from_static(DEX))
        .await
        .map_err(not_installed)?;
    debug!(dex = %hash(DEX), bytes = DEX.len(), "the helper's file written");
    // The helper runs without it: files of other versions only take room.
    let cleanup = cleanup_command(DIRECTORY, path);
    match requests.shell(&cleanup, CommandLimits::default()).await {
        Ok(output) => debug!(exit_code = ?output.exit_code, "the helper's other files removed"),
        Err(error) if error.kind().ends_connection() => {
            return Err(HelperError::Connection(error));
        }
        Err(error) => debug!(%error, "the helper's other files were not removed"),
    }
    Ok(())
}

/// A line being written to the helper.
type Write = Pin<Box<dyn Future<Output = Result<(), Error>> + Send>>;

/// What woke the task.
enum Woke {
    Ask(Option<Ask>),
    Written(Result<(), Error>),
    /// Room in the queue of the events, or its receiver is gone.
    Room(Option<mpsc::OwnedPermit<(Event, Instant)>>),
    Stream(Result<Option<CommandEvent>, Error>),
    Time,
}

/// The task's state: the machine, the stream of the helper's command, and what is on its way
/// between them and the callers. It only executes what the machine says.
struct Driver {
    machine: Machine,
    /// The connection of the stream: its end is watched while the stream is not read.
    requests: Requests,
    stream: CommandStream,
    writer: StreamWriter,
    /// Output of the helper the machine has not taken: what follows a line that gave an event.
    rest: Bytes,
    /// When the task took `rest` from the stream: the time of the events its lines give.
    taken: Instant,
    /// The event that waits for room in the queue. While it waits, the machine is given no more
    /// output.
    held: Option<(Event, Instant)>,
    /// Events dropped since the last one that was delivered.
    missed: u32,
    /// What is left of `missed` when the helper ends: [`Events`] tells it before the end.
    missed_at_end: Arc<AtomicU32>,
    events: mpsc::Sender<(Event, Instant)>,
    /// The receiver of the events is gone: they are discarded.
    discard: bool,
    asks: mpsc::Receiver<Ask>,
    /// The helper's owner is gone.
    orphaned: bool,
    /// The callers of the requests in flight.
    waiting: HashMap<RequestId, oneshot::Sender<Result<Reply, HelperError>>>,
    /// Lines to write, in their order.
    lines: VecDeque<String>,
    /// The line being written.
    write: Option<Write>,
    /// A line failed because the TV closed the command: its output is read to the end, which
    /// tells how it ended.
    command_closed: bool,
    /// The greeting, once it came.
    info: Option<HelperInfo>,
    /// Why the helper ended, once it has.
    ended: Option<HelperError>,
    /// What [`Helper::unread`] tells: the machine's count.
    unread: Arc<AtomicU64>,
}

/// A helper whose command was started and that greeted.
struct Starting {
    driver: Driver,
    info: HelperInfo,
    greeting: Duration,
    asks: mpsc::Sender<Ask>,
    events: mpsc::Receiver<(Event, Instant)>,
}

impl Starting {
    /// Starts the helper's command and waits for its greeting. Dropping the future, or an
    /// error, drops the command's stream, which ends the command.
    async fn attempt(requests: &Requests, path: &str) -> Result<Self, HelperError> {
        let stream = requests
            .start(&start_command(path))
            .await
            .map_err(|error| start_error(error, Unavailable::Start))?;
        let started = Instant::now();
        let (asks, asks_rx) = mpsc::channel(REQUEST_QUEUE);
        let (events, events_rx) = mpsc::channel(EVENT_QUEUE);
        let mut driver = Driver {
            machine: Machine::new(started.into_std()),
            requests: requests.clone(),
            writer: stream.writer(),
            stream,
            rest: Bytes::new(),
            taken: started,
            held: None,
            missed: 0,
            missed_at_end: Arc::default(),
            events,
            discard: false,
            asks: asks_rx,
            orphaned: false,
            waiting: HashMap::new(),
            lines: VecDeque::new(),
            write: None,
            command_closed: false,
            info: None,
            ended: None,
            unread: Arc::default(),
        };
        loop {
            // A line after the greeting may have ended the helper already.
            if let Some(reason) = driver.ended.take() {
                return Err(reason);
            }
            if let Some(info) = driver.info.take() {
                let greeting = started.elapsed();
                debug!(ms = greeting.as_millis(), "the helper runs");
                return Ok(Self {
                    driver,
                    info,
                    greeting,
                    asks,
                    events: events_rx,
                });
            }
            driver.step().await;
        }
    }

    /// Hands the helper to its task and returns the caller's ends of it.
    fn run(self, started: Started) -> (Helper, Events) {
        let (end_tx, end) = watch::channel(None);
        let unread = Arc::clone(&self.driver.unread);
        let missed = Arc::clone(&self.driver.missed_at_end);
        tokio::spawn(self.driver.run(end_tx));
        let helper = Helper {
            info: self.info,
            started,
            asks: self.asks,
            ids: AtomicU64::new(1),
            end: end.clone(),
            unread,
        };
        let events = Events {
            queue: self.events,
            end,
            missed,
        };
        (helper, events)
    }
}

impl Driver {
    /// Runs the helper to its end, and tells the reason.
    async fn run(mut self, end: watch::Sender<Option<HelperError>>) {
        let reason = loop {
            if let Some(reason) = self.ended.take() {
                break reason;
            }
            self.step().await;
        };
        // The reason first: a caller whose request or event queue is dropped with the task
        // below finds it.
        end.send_replace(Some(reason));
        // Dropping the stream closes it; the TV ends the process if it still runs.
    }

    /// Waits for one thing to happen, gives it to the machine, and does what can be done at
    /// once after it.
    async fn step(&mut self) {
        let deadline = self.machine.deadline().map(Instant::from_std);
        let deliver = !self.discard && (self.held.is_some() || self.missed > 0);
        // While an event waits for room, the helper's output is not read: the TV holds it back.
        let read = self.held.is_none() && self.rest.is_empty();
        // In this order: a time that is due is never kept waiting by a helper that writes without
        // a pause. A stream that is not read does not tell that its
        // connection ended, so the connection is asked then.
        let woke = tokio::select! {
            biased;
            ask = self.asks.recv(), if !self.orphaned => Woke::Ask(ask),
            () = until(deadline) => Woke::Time,
            event = self.stream.recv(), if read => Woke::Stream(event),
            error = self.requests.connection_ended(), if !read => Woke::Stream(Err(error)),
            result = written(&mut self.write) => Woke::Written(result),
            permit = self.events.clone().reserve_owned(), if deliver => Woke::Room(permit.ok()),
        };
        let outputs = self.woke(woke);
        self.dispatch(outputs);
        self.pump();
    }

    /// Takes what woke the task, and returns what the machine says to it.
    fn woke(&mut self, woke: Woke) -> Vec<Output> {
        let now = Instant::now().into_std();
        match woke {
            Woke::Ask(Some(Ask::Request { id, request, reply })) => {
                if reply.is_closed() {
                    trace!(
                        request = request.kind(),
                        "a request its caller gave up, not made"
                    );
                    return Vec::new();
                }
                self.waiting.insert(id, reply);
                self.machine.handle(Input::Request(id, request), now)
            }
            Woke::Ask(Some(Ask::Close)) => self.machine.handle(Input::Close, now),
            Woke::Ask(None) => {
                self.orphaned = true;
                self.machine.handle(Input::Shutdown, now)
            }
            Woke::Written(Ok(())) => {
                self.write = None;
                Vec::new()
            }
            Woke::Written(Err(Error::StreamClosed)) => {
                // The command is gone, and the stream tells how (its exit code) once what the
                // TV sent before is read.
                self.write = None;
                self.command_closed = true;
                self.lines.clear();
                Vec::new()
            }
            Woke::Written(Err(error)) => {
                self.write = None;
                self.machine.handle(Input::StreamEnded(Some(error)), now)
            }
            Woke::Room(Some(permit)) => {
                if self.missed > 0 {
                    permit.send((Event::Missed(self.missed), Instant::now()));
                    self.missed = 0;
                } else if let Some(event) = self.held.take() {
                    permit.send(event);
                }
                Vec::new()
            }
            Woke::Room(None) => {
                self.discard_events();
                Vec::new()
            }
            Woke::Stream(Ok(Some(CommandEvent::Output { channel, data }))) => match channel {
                Channel::Stdout => {
                    // The machine takes it in `pump`, up to each event.
                    self.rest = data;
                    self.taken = Instant::now();
                    Vec::new()
                }
                Channel::Stderr => self.machine.handle(Input::ErrorText(&data), now),
            },
            Woke::Stream(Ok(Some(CommandEvent::Exit(code)))) => {
                self.machine.handle(Input::Exit(code), now)
            }
            Woke::Stream(Ok(None)) => self.machine.handle(Input::StreamEnded(None), now),
            Woke::Stream(Err(error)) => self.machine.handle(Input::StreamEnded(Some(error)), now),
            Woke::Time => self.machine.handle(Input::Tick, now),
        }
    }

    /// Gives the machine the helper's output up to the next event that finds no room, and starts
    /// the next write. Nothing in it waits.
    fn pump(&mut self) {
        while self.ended.is_none() {
            self.deliver();
            if self.held.is_some() {
                if !self.machine.awaits_answer() && !self.command_closed {
                    // Nothing is behind the event: the helper is held back until there is room.
                    break;
                }
                // An answer or the end is behind it: read on, and tell the caller what it missed.
                self.held = None;
                self.missed = self.missed.saturating_add(1);
                trace!(missed = self.missed, "an event dropped: its queue is full");
                continue;
            }
            if self.rest.is_empty() {
                break;
            }
            let mut bytes: &[u8] = &self.rest;
            let now = Instant::now().into_std();
            let outputs = self.machine.receive(&mut bytes, now);
            let taken = self.rest.len() - bytes.len();
            self.rest.advance(taken);
            self.dispatch(outputs);
        }
        if self.write.is_none()
            && let Some(line) = self.lines.pop_front()
        {
            trace!(len = line.len(), "a line to the helper");
            let writer = self.writer.clone();
            let line = Bytes::from(line);
            self.write = Some(Box::pin(async move {
                loop {
                    match writer.write(line.clone()).await {
                        // Nothing of it was sent: the connection has too much to do right now.
                        Err(Error::Busy(_)) => tokio::time::sleep(WRITE_RETRY).await,
                        result => return result,
                    }
                }
            }));
        }
    }

    /// Puts what waits for the caller into the queue of the events, as far as there is room:
    /// the count of the events that were dropped first.
    fn deliver(&mut self) {
        if self.discard {
            self.held = None;
            self.missed = 0;
            return;
        }
        if self.missed > 0 {
            match self
                .events
                .try_send((Event::Missed(self.missed), Instant::now()))
            {
                Ok(()) => self.missed = 0,
                Err(TrySendError::Full(_)) => return,
                Err(TrySendError::Closed(_)) => return self.discard_events(),
            }
        }
        if let Some(event) = self.held.take() {
            match self.events.try_send(event) {
                Ok(()) => {}
                Err(TrySendError::Full(event)) => self.held = Some(event),
                Err(TrySendError::Closed(_)) => self.discard_events(),
            }
        }
    }

    /// The caller dropped its [`Events`]: from now on they are read and dropped.
    fn discard_events(&mut self) {
        debug!("the helper's events are not taken any more; they are dropped");
        self.discard = true;
        self.held = None;
        self.missed = 0;
    }

    /// Does what the machine said.
    fn dispatch(&mut self, outputs: Vec<Output>) {
        // Before an answer is handed out: its caller may ask at once what its list lacks.
        self.unread.store(self.machine.unread(), Ordering::Relaxed);
        for output in outputs {
            match output {
                Output::Write(line) => self.lines.push_back(line),
                Output::Ready(info) => self.info = Some(info),
                Output::Answer(id, result) => {
                    // A caller that gave the request up is not there to take it.
                    if let Some(reply) = self.waiting.remove(&id) {
                        let _ = reply.send(result);
                    }
                }
                // One at a time: the machine is given no more output while it waits.
                Output::Event(event) => self.held = Some((event, self.taken)),
                Output::End(reason) => {
                    self.lines.clear();
                    self.write = None;
                    // What the caller did not get is told before the end, by `Events`: the end
                    // does not wait for room in the queue.
                    self.deliver();
                    let lost = u32::from(self.held.take().is_some());
                    let missed = self.missed.saturating_add(lost);
                    self.missed_at_end.store(missed, Ordering::Relaxed);
                    self.missed = 0;
                    // The requests the task did not take yet end with the reason too.
                    self.asks.close();
                    loop {
                        match self.asks.try_recv() {
                            Ok(Ask::Request { reply, .. }) => {
                                let _ = reply.send(Err(reason.clone()));
                            }
                            Ok(Ask::Close) => {}
                            Err(TryRecvError::Empty | TryRecvError::Disconnected) => break,
                        }
                    }
                    self.ended = Some(reason);
                }
            }
        }
    }
}

/// The result of the line being written; never, if none is.
async fn written(write: &mut Option<Write>) -> Result<(), Error> {
    match write {
        Some(write) => write.await,
        None => std::future::pending().await,
    }
}

/// Waits until `deadline`; for ever, if there is none.
async fn until(deadline: Option<Instant>) {
    match deadline {
        Some(deadline) => tokio::time::sleep_until(deadline).await,
        None => std::future::pending().await,
    }
}
