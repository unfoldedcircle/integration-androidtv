//! One connection to the simulated ADB device: the daemon's side of the protocol.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.
//!
//! The connection's loop reads from the socket, takes the timers of its commands and the faults
//! of the test, and hands what it writes to a task of its own: it never waits for a write, so it
//! reads while the client does not.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use adb_client::core::helper::install;
use adb_client::core::message::{
    AUTH_PUBLIC_KEY, AUTH_SIGNATURE, AUTH_TOKEN, HEADER_LEN, MAX_BODY, VERSION_WITH_CHECKSUM,
    checksum_required,
};
use adb_client::{Command, Decoder, Message};
use bytes::{BufMut, BytesMut};
use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::net::tcp::OwnedWriteHalf;
use tokio::sync::{broadcast, mpsc};
use tokio::task::JoinSet;
use tokio::time::Instant;

use super::command::{
    self, EXIT, FileCommand, Input, NEW_FILE_MODE, PacketReader, STDERR, STDOUT, Script, StoredFile,
};
use super::helper::{Act, NOT_THE_DEX, Run};
use super::key;
use super::{AdbAuth, ClosedBy, Dialog, Fault, Push, Received, Sent, Shared, StreamRecord, World};
use super::{SHELL_V2, WriteMode};

/// The pause between the parts of a split write, so the client reads them apart.
const SPLIT_PAUSE: Duration = Duration::from_millis(2);

/// The version `adbd` sends with `STLS`.
const STLS_VERSION: u32 = 0x0100_0000;

/// Size of one read from the socket.
const READ_SIZE: usize = 64 * 1024;

/// The bytes of a token.
const TOKEN_LEN: usize = 20;

/// What the socket between Android's daemon and a command holds: a command that writes more has
/// not ended before the client took the rest.
const SOCKET_BUFFER: usize = 200 * 1024;

/// Serves one connection until either side ends it.
pub(super) async fn serve(shared: Arc<Shared>, tcp: TcpStream) {
    let _ = tcp.set_nodelay(true);
    let _open = Open::new(&shared);
    let (mut reader, writer) = tcp.into_split();
    let (out, out_rx) = mpsc::unbounded_channel();
    let writing = tokio::spawn(write_loop(writer, out_rx, Arc::clone(&shared)));
    let (timers, mut timer_rx) = mpsc::unbounded_channel();
    let mut pushes = shared.pushes.subscribe();
    let mut connection = Connection::new(shared, timers);
    let mut buf = vec![0u8; READ_SIZE];
    let closed_by_tv = loop {
        let step = tokio::select! {
            read = reader.read(&mut buf) => match read {
                Ok(0) | Err(_) => break false,
                Ok(n) => connection.on_bytes(&buf[..n]),
            },
            Some(timer) = timer_rx.recv() => connection.on_timer(timer),
            push = pushes.recv() => match push {
                Ok(Push::Fault(fault)) => connection.on_fault(fault),
                // What was held is flushed below.
                Ok(Push::Resume) => Step::Go,
                Ok(Push::Close) | Err(broadcast::error::RecvError::Closed) => Step::Close,
                // What was missed may have been the helper's; looking again does no harm.
                Ok(Push::Helper) | Err(broadcast::error::RecvError::Lagged(_)) => {
                    connection.on_helper_change()
                }
            },
        };
        connection.flush(&out);
        if step == Step::Close {
            break true;
        }
    };
    connection.end();
    if closed_by_tv {
        // At once, whatever waits to be written: the socket closes with both halves.
        writing.abort();
    }
}

/// Writes what the connection hands over, in order, cut as the write mode says.
async fn write_loop(
    mut writer: OwnedWriteHalf,
    mut out: mpsc::UnboundedReceiver<Vec<u8>>,
    shared: Arc<Shared>,
) {
    while let Some(bytes) = out.recv().await {
        let mode = shared.state().write_mode;
        let written = match mode {
            WriteMode::Split(size) => {
                let mut result = Ok(());
                for part in bytes.chunks(size.max(1)) {
                    result = writer.write_all(part).await;
                    if result.is_err() {
                        break;
                    }
                    tokio::time::sleep(SPLIT_PAUSE).await;
                }
                result
            }
            WriteMode::Whole | WriteMode::Joined => writer.write_all(&bytes).await,
        };
        if written.is_err() {
            return;
        }
    }
}

/// Counts an open connection in the record while it lives.
struct Open(Arc<Shared>);

impl Open {
    fn new(shared: &Arc<Shared>) -> Self {
        shared.record(|r| {
            r.connections += 1;
            r.open += 1;
        });
        Self(Arc::clone(shared))
    }
}

impl Drop for Open {
    fn drop(&mut self) {
        self.0.record(|r| r.open -= 1);
    }
}

/// What the loop does after an input.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Step {
    Go,
    Close,
}

/// A pause of a command or the dialog that has passed.
#[derive(Debug, Clone, Copy)]
enum Timer {
    /// The user answered the dialog.
    Dialog,
    /// The scripted answer of the stream is due.
    Answer(u32),
    /// The next line of the stream is due.
    Line(u32),
    /// The helper of the stream has something to do.
    Helper(u32),
    /// A step of the TV the helper reads is due.
    HelperStep,
}

/// Where the connection is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    /// Waiting for the client's `CNXN`.
    Greeting,
    /// A token was sent.
    Authorising,
    /// `STLS` was sent; nothing more happens.
    Tls,
    /// The connection is open.
    Open,
}

/// What a command does while it runs.
#[derive(Debug)]
enum Running {
    /// It waits for its scripted answer.
    Answer(Script),
    /// It copies standard input to standard output.
    Echo,
    /// It writes lines; the index of the next one.
    Lines {
        lines: Vec<Vec<u8>>,
        next: usize,
        pause: Duration,
        exit_code: u8,
    },
    /// It writes a file.
    File(FileCommand),
    /// It is the helper program.
    Helper(Box<Run>),
    /// It runs and does nothing.
    Endless,
    /// It has ended.
    Done,
}

/// A stream with a command.
#[derive(Debug)]
struct Stream {
    remote: u32,
    separated: bool,
    running: Running,
    /// Output not yet sent: packets with `shell_v2`, the terminal's bytes without.
    out: BytesMut,
    /// Whether a `WRTE` waits for the client's `OKAY`.
    in_flight: bool,
    /// Whether the command ended: the stream is closed when its output is taken.
    ended: bool,
    /// Whether the client's last data was not acknowledged.
    unacknowledged: bool,
    packets: PacketReader,
    /// The most bytes of output in one message, if less than the connection's largest body.
    message_size: Option<usize>,
    /// The time of the earliest timer set for the helper.
    helper_timer: Option<Instant>,
    /// The bytes of standard input received.
    input: usize,
    /// The index of its record.
    record: usize,
}

struct Connection {
    id: u64,
    shared: Arc<Shared>,
    decoder: Decoder,
    phase: Phase,
    /// The version of the connection: the smaller of both announcements, once the client's
    /// `CNXN` came.
    version: u32,
    /// The largest body the simulator writes: the smaller of both announcements.
    max_body: usize,
    token: Option<[u8; TOKEN_LEN]>,
    /// Public keys received on this connection.
    offers: usize,
    /// The public key the dialog shows and how the user answers it, once it is shown.
    dialog: Option<(String, Dialog)>,
    streams: HashMap<u32, Stream>,
    /// Messages to write at the next flush, with their header for the record.
    outputs: Vec<(Option<Sent>, Vec<u8>)>,
    timers: mpsc::UnboundedSender<Timer>,
    /// The tasks that wait for the timers; dropped with the connection.
    tasks: JoinSet<()>,
}

impl Connection {
    fn new(shared: Arc<Shared>, timers: mpsc::UnboundedSender<Timer>) -> Self {
        let id = {
            let mut state = shared.state();
            state.next_connection += 1;
            state.next_connection
        };
        let max_body = usize::try_from(shared.config.max_body).unwrap_or(usize::MAX);
        let mut decoder = Decoder::new(max_body);
        // As `adbd`, every checksum is verified until the client's `CNXN` set the version.
        decoder.set_version(VERSION_WITH_CHECKSUM);
        Self {
            id,
            shared,
            decoder,
            phase: Phase::Greeting,
            version: VERSION_WITH_CHECKSUM,
            max_body: MAX_BODY,
            token: None,
            offers: 0,
            dialog: None,
            streams: HashMap::new(),
            outputs: Vec::new(),
            timers,
            tasks: JoinSet::new(),
        }
    }

    // --- Writing ---

    /// Queues a message for the next flush.
    fn send(&mut self, message: Message) {
        let with_checksum = checksum_required(self.version);
        let Ok(bytes) = message.encode(usize::MAX, with_checksum) else {
            return;
        };
        let sent = Sent {
            connection: self.id,
            command: message.command,
            arg0: message.arg0,
            arg1: message.arg1,
            len: message.body.len(),
        };
        self.outputs.push((Some(sent), bytes));
    }

    /// Hands the queued messages to the writer: one write each, or one for all of them.
    fn flush(&mut self, out: &mpsc::UnboundedSender<Vec<u8>>) {
        if self.outputs.is_empty() {
            return;
        }
        let (silent, paused, mode) = {
            let state = self.shared.state();
            (state.silent, state.paused, state.write_mode)
        };
        if paused {
            return;
        }
        let outputs = std::mem::take(&mut self.outputs);
        if silent {
            return;
        }
        let sent: Vec<Sent> = outputs.iter().filter_map(|(sent, _)| *sent).collect();
        if !sent.is_empty() {
            self.shared.record(|r| r.sent.extend(sent));
        }
        if mode == WriteMode::Joined {
            let joined = outputs.into_iter().flat_map(|(_, bytes)| bytes).collect();
            let _ = out.send(joined);
        } else {
            for (_, bytes) in outputs {
                let _ = out.send(bytes);
            }
        }
    }

    fn violation(&self, what: String) {
        self.shared.record(|r| r.violations.push(what));
    }

    // --- Reading ---

    fn on_bytes(&mut self, bytes: &[u8]) -> Step {
        self.decoder.push(bytes);
        loop {
            match self.decoder.next_message() {
                Ok(Some(message)) => {
                    let received = Received {
                        connection: self.id,
                        message: message.clone(),
                    };
                    self.shared.record(|r| r.received.push(received));
                    if self.on_message(message) == Step::Close {
                        return Step::Close;
                    }
                }
                Ok(None) => return Step::Go,
                Err(error) => {
                    // As `adbd`: the transport is closed.
                    self.violation(format!("a message that does not decode: {error}"));
                    return Step::Close;
                }
            }
        }
    }

    fn on_message(&mut self, message: Message) -> Step {
        match (self.phase, message.command) {
            (Phase::Greeting, Command::Cnxn) => self.on_connect(&message),
            (Phase::Authorising, Command::Auth) => self.on_auth(&message),
            (Phase::Open, Command::Open) => self.on_open(&message),
            (Phase::Open, Command::Okay) => self.on_okay(message.arg1),
            (Phase::Open, Command::Wrte) => return self.on_write(&message),
            (Phase::Open, Command::Clse) => self.on_close(message.arg0, message.arg1),
            // `adbd` drops what does not fit where the connection is.
            _ => {}
        }
        Step::Go
    }

    fn on_connect(&mut self, message: &Message) {
        let config = &self.shared.config;
        self.version = message.arg0.min(config.version);
        self.decoder.set_version(self.version);
        self.max_body = usize::try_from(message.arg1.min(config.max_body)).unwrap_or(MAX_BODY);
        match config.authorisation {
            AdbAuth::None => self.open_connection(),
            AdbAuth::Tls => {
                self.phase = Phase::Tls;
                self.send(Message::new(Command::Stls, STLS_VERSION, 0, Vec::new()));
            }
            AdbAuth::Keys(_) => {
                self.phase = Phase::Authorising;
                self.send_token();
            }
        }
    }

    /// The device's `CNXN`: the connection is open.
    fn open_connection(&mut self) {
        self.phase = Phase::Open;
        let config = &self.shared.config;
        let message = Message::new(
            Command::Cnxn,
            config.version,
            config.max_body,
            config.description.encode(),
        );
        self.send(message);
    }

    /// A new token of 20 bytes, different for every one the simulator sends.
    fn send_token(&mut self) {
        let count = {
            let mut state = self.shared.state();
            state.tokens += 1;
            state.tokens
        };
        let digest = Sha256::new()
            .chain_update(count.to_le_bytes())
            .chain_update(self.id.to_le_bytes())
            .finalize();
        let mut token = [0u8; TOKEN_LEN];
        token.copy_from_slice(&digest[..TOKEN_LEN]);
        self.token = Some(token);
        self.shared.record(|r| r.tokens += 1);
        self.send(Message::new(Command::Auth, AUTH_TOKEN, 0, token.to_vec()));
    }

    fn on_auth(&mut self, message: &Message) {
        let AdbAuth::Keys(keys) = &self.shared.config.authorisation else {
            return;
        };
        let retry_token = keys.retry_token;
        match message.arg0 {
            AUTH_SIGNATURE => {
                let Some(token) = self.token else {
                    return;
                };
                let allowed = self.shared.state().allowed.clone();
                let accepted = allowed.iter().any(|form| {
                    key::public_key(form)
                        .is_ok_and(|key| key::verifies(&key, &token, &message.body))
                });
                if accepted {
                    self.shared.record(|r| r.signatures_accepted += 1);
                    self.open_connection();
                } else {
                    // As `adbd`: a new token, for the next key or the public key.
                    self.shared.record(|r| r.signatures_rejected += 1);
                    self.send_token();
                }
            }
            AUTH_PUBLIC_KEY => {
                let body = message.body.strip_suffix(b"\0").unwrap_or(&message.body);
                let form = String::from_utf8_lossy(body).into_owned();
                self.offers += 1;
                self.shared.record(|r| r.public_keys.push(form.clone()));
                if let Err(problem) = key::public_key(&form) {
                    self.violation(format!("a public key that is not one: {problem:?}"));
                    return;
                }
                if retry_token && self.offers == 1 {
                    // The part of Android that shows the dialog was not ready.
                    self.send_token();
                    return;
                }
                if self.dialog.is_some() {
                    return;
                }
                let dialog = self.shared.state().dialog.unwrap_or(keys.dialog);
                self.dialog = Some((form, dialog));
                self.shared.record(|r| r.dialogs += 1);
                match dialog {
                    Dialog::Allow { after, .. } | Dialog::Deny { after } => {
                        self.schedule(after, Timer::Dialog);
                    }
                    Dialog::Unanswered => {}
                }
            }
            _ => {}
        }
    }

    fn on_dialog_answered(&mut self) {
        let Some((form, dialog)) = self.dialog.clone() else {
            return;
        };
        match dialog {
            Dialog::Allow { always, .. } => {
                if self.phase != Phase::Authorising {
                    return;
                }
                if always {
                    self.shared.state().allowed.push(form);
                }
                self.open_connection();
            }
            Dialog::Deny { .. } => self.shared.record(|r| r.denials += 1),
            Dialog::Unanswered => {}
        }
    }

    // --- Streams ---

    fn on_open(&mut self, message: &Message) {
        let remote = message.arg0;
        let body = message.body.strip_suffix(b"\0").unwrap_or(&message.body);
        let destination = String::from_utf8_lossy(body).into_owned();
        if remote == 0 {
            self.violation(format!("OPEN of {destination:?} without a stream number"));
            return;
        }
        let shell_v2 = self.shared.config.description.has_feature(SHELL_V2);
        let command = match (
            destination.strip_prefix("shell,v2,raw:"),
            destination.strip_prefix("shell:"),
        ) {
            (Some(command), _) if shell_v2 => Some((true, command.to_owned())),
            (_, Some(command)) => Some((false, command.to_owned())),
            _ => None,
        };
        let Some((separated, command)) = command else {
            // A service the device does not have: `CLSE` with 0 as its number.
            self.shared.record(|r| r.refused.push(destination));
            self.send(Message::new(Command::Clse, 0, remote, Vec::new()));
            return;
        };
        let local = self.shared.next_stream();
        let mut index = 0;
        let record = StreamRecord {
            connection: self.id,
            local,
            remote,
            destination,
            command: command.clone(),
            separated,
            stdin: Vec::new(),
            stdin_closed: false,
            exit_code: None,
            closed_by: None,
        };
        self.shared.record(|r| {
            index = r.streams.len();
            r.streams.push(record);
        });
        let running = self.running(&command);
        let stream = Stream {
            remote,
            separated,
            running: Running::Done,
            out: BytesMut::new(),
            in_flight: false,
            ended: false,
            unacknowledged: false,
            packets: PacketReader::default(),
            message_size: None,
            helper_timer: None,
            input: 0,
            record: index,
        };
        self.streams.insert(local, stream);
        self.send(Message::new(Command::Okay, local, remote, Vec::new()));
        self.start(local, running);
        self.pump(local);
    }

    /// What `command` does: scripted, a file, the helper's, `echo`, an interactive shell, or not
    /// found.
    fn running(&self, command: &str) -> Running {
        let script = self.shared.state().commands.get(command).cloned();
        if let Some(script) = script {
            return match script {
                Script::Echo => Running::Echo,
                Script::Endless => Running::Endless,
                Script::Lines {
                    lines,
                    pause,
                    exit_code,
                } => Running::Lines {
                    lines,
                    next: 0,
                    pause,
                    exit_code,
                },
                answer @ Script::Answer { .. } => Running::Answer(answer),
            };
        }
        if let Some(file) = command::file_command(command) {
            return Running::File(file);
        }
        if let Some(running) = self.helper_command(command) {
            return running;
        }
        if command.trim().is_empty() {
            // An interactive shell.
            return Running::Endless;
        }
        if command == "echo" || command.starts_with("echo ") {
            let text = command.get(5..).unwrap_or_default();
            return Running::Answer(Script::output(format!("{text}\n")));
        }
        let program = command::program(command);
        let error = format!("/system/bin/sh: {program}: inaccessible or not found\n");
        Running::Answer(Script::answer(Vec::new(), error, 127))
    }

    /// The commands that install, start and remove the helper, on the device's files; `None` for
    /// every other one, and for the start on a device that was given no helper.
    fn helper_command(&self, command: &str) -> Option<Running> {
        let (directory, path) = (install::DIRECTORY, install::path());
        let mut state = self.shared.state();
        let answer = if command == install::check_command(path) {
            let file = state.files.get(path);
            let there = file.is_some_and(|file| !file.content.is_empty());
            Script::answer("", "", u8::from(!there))
        } else if command == install::cleanup_command(directory, path) {
            state.remove_helper_files(Some(path));
            Script::output("")
        } else if command == install::remove_command(directory) {
            state.remove_helper_files(None);
            Script::output("")
        } else if command == install::start_command(path) && state.helper.is_some() {
            if state.has_helper_file() {
                return Some(Running::Helper(Box::new(Run::new(Instant::now()))));
            }
            let error = "the simulated helper's file does not hold its dex\n";
            Script::answer("", error, NOT_THE_DEX)
        } else {
            return None;
        };
        Some(Running::Answer(answer))
    }

    /// Starts the command of a stream.
    fn start(&mut self, local: u32, running: Running) {
        let running = match running {
            Running::Answer(Script::Answer {
                stdout,
                stderr,
                exit_code,
                delay,
            }) if delay.is_zero() => {
                self.output(local, STDOUT, &stdout);
                self.output(local, STDERR, &stderr);
                self.exit(local, exit_code);
                return;
            }
            Running::Answer(Script::Answer { delay, .. }) => {
                self.schedule(delay, Timer::Answer(local));
                running
            }
            Running::Lines { .. } => {
                if let Some(stream) = self.streams.get_mut(&local) {
                    stream.running = running;
                }
                self.next_line(local);
                return;
            }
            Running::File(file) => {
                let created = StoredFile {
                    content: Vec::new(),
                    mode: NEW_FILE_MODE,
                };
                self.shared.state().files.insert(file.tmp.clone(), created);
                Running::File(file)
            }
            Running::Helper(run) => {
                let message_size = {
                    let state = self.shared.state();
                    state.helper.as_ref().and_then(World::message_size)
                };
                if let Some(stream) = self.streams.get_mut(&local) {
                    stream.running = Running::Helper(run);
                    stream.message_size = message_size;
                }
                self.look_at_helper(local);
                return;
            }
            other => other,
        };
        if let Some(stream) = self.streams.get_mut(&local) {
            stream.running = running;
        }
    }

    /// Writes the next line of a stream, and sets the timer for the one after or ends it.
    fn next_line(&mut self, local: u32) {
        let Some(stream) = self.streams.get_mut(&local) else {
            return;
        };
        let Running::Lines {
            lines,
            next,
            pause,
            exit_code,
        } = &mut stream.running
        else {
            return;
        };
        let line = lines.get(*next).cloned();
        *next += 1;
        let (more, pause, exit_code) = (*next < lines.len(), *pause, *exit_code);
        if let Some(line) = line {
            self.output(local, STDOUT, &line);
        }
        if more {
            self.schedule(pause, Timer::Line(local));
        } else {
            self.exit(local, exit_code);
        }
    }

    /// Output of a stream's command, on `channel` (standard output or error).
    fn output(&mut self, local: u32, channel: u8, data: &[u8]) {
        let Some(stream) = self.streams.get_mut(&local) else {
            return;
        };
        if data.is_empty() {
            return;
        }
        if stream.separated {
            command::output_packets(channel, data, &mut stream.out);
        } else {
            command::terminal(data, &mut stream.out);
        }
    }

    /// The command of a stream ended with `code`.
    fn exit(&mut self, local: u32, code: u8) {
        let Some(stream) = self.streams.get_mut(&local) else {
            return;
        };
        if stream.separated {
            command::packet(EXIT, &[code], &mut stream.out);
        }
        stream.ended = true;
        stream.running = Running::Done;
        let index = stream.record;
        self.shared
            .record(|r| r.streams[index].exit_code = Some(code));
    }

    /// Sends the next part of a stream's output if the client took the one before, or closes
    /// the stream once its command ended and everything was taken. As configured, what is left
    /// of a command that ended does not wait for the client.
    fn pump(&mut self, local: u32) {
        while self.pump_once(local) {}
    }

    /// Whether there may be more to send at once.
    fn pump_once(&mut self, local: u32) -> bool {
        let max_body = self.max_body;
        let rest_at_once = self.shared.state().rest_at_once;
        let Some(stream) = self.streams.get_mut(&local) else {
            return false;
        };
        let hung_up = rest_at_once && stream.ended && stream.out.len() <= SOCKET_BUFFER;
        if stream.in_flight && !hung_up {
            return false;
        }
        let remote = stream.remote;
        if !stream.out.is_empty() {
            let size = stream.message_size.map_or(max_body, |size| size.max(1));
            let len = stream.out.len().min(max_body).min(size);
            let body = stream.out.split_to(len).freeze();
            stream.in_flight = true;
            self.send(Message::new(Command::Wrte, local, remote, body));
            return true;
        }
        if stream.ended {
            self.remove(local, ClosedBy::Tv);
            self.send(Message::new(Command::Clse, local, remote, Vec::new()));
        }
        false
    }

    /// The stream ends: its command is killed.
    fn remove(&mut self, local: u32, by: ClosedBy) {
        if let Some(stream) = self.streams.remove(&local) {
            let index = stream.record;
            self.shared
                .record(|r| r.streams[index].closed_by = Some(by));
        }
    }

    /// The client's `OKAY` for the simulator's data on a stream.
    fn on_okay(&mut self, local: u32) {
        if let Some(stream) = self.streams.get_mut(&local) {
            stream.in_flight = false;
            self.pump(local);
            // The client took what the helper wrote: it can write what it held back.
            self.look_at_helper(local);
            self.pump(local);
        }
    }

    /// The client's data on a stream: standard input of its command.
    fn on_write(&mut self, message: &Message) -> Step {
        let (remote, local) = (message.arg0, message.arg1);
        let (unacknowledged, close_after, helper_reads_nothing) = {
            let state = self.shared.state();
            let helper = state.helper.as_ref();
            (
                state.unacknowledged_writes,
                state.close_after_input,
                helper.is_some_and(|world| world.reads_nothing()),
            )
        };
        let Some(stream) = self.streams.get_mut(&local).filter(|s| s.remote == remote) else {
            return Step::Go;
        };
        let unread = helper_reads_nothing && matches!(stream.running, Running::Helper(_));
        let unacknowledged = unacknowledged || unread;
        let premature = stream.unacknowledged;
        let parsed = if stream.separated {
            stream.packets.push(&message.body)
        } else {
            Ok(vec![Input::Data(message.body.to_vec())])
        };
        let (inputs, wrong_kind) = match parsed {
            Ok(inputs) => (inputs, None),
            Err(kind) => (Vec::new(), Some(kind)),
        };
        for input in &inputs {
            if let Input::Data(data) = input {
                stream.input += data.len();
            }
        }
        let (total, index) = (stream.input, stream.record);
        if premature {
            self.violation(format!(
                "WRTE on stream {local} before the OKAY of the one before"
            ));
        }
        if let Some(kind) = wrong_kind {
            self.violation(format!("a packet of kind {kind} from the client"));
        }
        self.shared.record(|r| {
            for input in &inputs {
                match input {
                    Input::Data(data) => r.streams[index].stdin.extend_from_slice(data),
                    Input::Close => r.streams[index].stdin_closed = true,
                }
            }
        });
        if !unread {
            for input in inputs {
                self.on_input(local, input);
            }
        }
        if close_after.is_some_and(|limit| total >= limit) {
            return Step::Close;
        }
        if unacknowledged {
            if let Some(stream) = self.streams.get_mut(&local) {
                stream.unacknowledged = true;
            }
        } else {
            self.send(Message::new(Command::Okay, local, remote, Vec::new()));
        }
        self.pump(local);
        Step::Go
    }

    /// Standard input, or its close, for a stream's command.
    fn on_input(&mut self, local: u32, input: Input) {
        let Some(stream) = self.streams.get(&local) else {
            return;
        };
        match (&stream.running, input) {
            (Running::Echo, Input::Data(data)) => self.output(local, STDOUT, &data),
            (Running::Echo, Input::Close) => self.exit(local, 0),
            (Running::File(file), Input::Data(data)) => {
                let mut state = self.shared.state();
                if let Some(stored) = state.files.get_mut(&file.tmp) {
                    stored.content.extend_from_slice(&data);
                }
            }
            (Running::File(file), Input::Close) => {
                let code = self.finish_file(&file.clone());
                self.exit(local, code);
            }
            (Running::Helper(_), input) => {
                let now = Instant::now();
                self.run_helper(local, |run, world, _| match input {
                    Input::Data(data) => run.input(&data, world, now),
                    Input::Close => run.input_closed(),
                });
            }
            _ => {}
        }
    }

    /// Lets the helper of a stream do what is due by itself.
    fn look_at_helper(&mut self, local: u32) {
        let now = Instant::now();
        self.run_helper(local, |run, world, blocked| run.look(world, now, blocked));
    }

    /// Lets the helper of a stream run, does what it said, and sets the timer for the next time.
    /// `step` is told whether the client has not taken yet what the helper wrote.
    fn run_helper(
        &mut self,
        local: u32,
        step: impl FnOnce(&mut Run, &mut World, bool) -> Vec<Act>,
    ) {
        let Some(stream) = self.streams.get_mut(&local) else {
            return;
        };
        let blocked = stream.in_flight || !stream.out.is_empty();
        let Running::Helper(run) = &mut stream.running else {
            return;
        };
        let (acts, deadline, tv_step) = {
            let mut state = self.shared.state();
            let Some(world) = state.helper.as_mut() else {
                return;
            };
            let acts = step(run, world, blocked);
            // The client's next `OKAY` lets a blocked helper run again, not the time.
            let wrote = acts.iter().any(|act| matches!(act, Act::Write(_)));
            let deadline = run.deadline(world, blocked || wrote);
            (acts, deadline, world.arm())
        };
        let timer = deadline.filter(|at| stream.helper_timer.is_none_or(|set| *at < set));
        if timer.is_some() {
            stream.helper_timer = timer;
        }
        if let Some(at) = timer {
            self.schedule_at(at, Timer::Helper(local));
        }
        if let Some(at) = tv_step {
            self.schedule_at(at, Timer::HelperStep);
        }
        for act in acts {
            match act {
                Act::Read(line) => self.shared.record(|r| r.helper_lines.push(line)),
                Act::Violation(what) => self.violation(what),
                Act::Write(bytes) => self.output(local, STDOUT, &bytes),
                Act::Exit {
                    exit_code,
                    error_text,
                } => {
                    self.output(local, STDERR, error_text.as_bytes());
                    self.exit(local, exit_code);
                }
            }
        }
    }

    /// The TV the helper reads changed, or its fault.
    fn on_helper_change(&mut self) -> Step {
        let locals: Vec<u32> = self.streams.keys().copied().collect();
        for local in locals {
            self.look_at_helper(local);
            self.pump(local);
        }
        Step::Go
    }

    /// The rest of the file's command line once `cat` ended: the size check, the permission
    /// bits and the move into place, or the removal of the temporary file.
    fn finish_file(&self, file: &FileCommand) -> u8 {
        let mut state = self.shared.state();
        let Some(mut stored) = state.files.remove(&file.tmp) else {
            return 1;
        };
        if stored.content.len() != file.size {
            return 1;
        }
        stored.mode = file.mode;
        state.files.insert(file.path.clone(), stored);
        0
    }

    /// The client closed a stream.
    fn on_close(&mut self, remote: u32, local: u32) {
        let known = self
            .streams
            .get(&local)
            .is_some_and(|stream| stream.remote == remote || remote == 0);
        if known {
            self.remove(local, ClosedBy::Client);
        }
    }

    // --- Timers and faults ---

    /// Sends `timer` back to the loop after `pause`, counted from now.
    fn schedule(&mut self, pause: Duration, timer: Timer) {
        self.schedule_at(Instant::now() + pause, timer);
    }

    /// Sends `timer` back to the loop at `at`.
    fn schedule_at(&mut self, at: Instant, timer: Timer) {
        let timers = self.timers.clone();
        self.tasks.spawn(async move {
            tokio::time::sleep_until(at).await;
            let _ = timers.send(timer);
        });
    }

    fn on_timer(&mut self, timer: Timer) -> Step {
        match timer {
            Timer::Dialog => self.on_dialog_answered(),
            Timer::Answer(local) => {
                let answer = self
                    .streams
                    .get_mut(&local)
                    .map(|stream| std::mem::replace(&mut stream.running, Running::Done));
                if let Some(Running::Answer(Script::Answer {
                    stdout,
                    stderr,
                    exit_code,
                    ..
                })) = answer
                {
                    self.output(local, STDOUT, &stdout);
                    self.output(local, STDERR, &stderr);
                    self.exit(local, exit_code);
                }
                self.pump(local);
            }
            Timer::Line(local) => {
                self.next_line(local);
                self.pump(local);
            }
            Timer::Helper(local) => {
                if let Some(stream) = self.streams.get_mut(&local) {
                    stream.helper_timer = None;
                }
                self.look_at_helper(local);
                self.pump(local);
            }
            Timer::HelperStep => {
                if let Some(world) = self.shared.state().helper.as_mut() {
                    world.run_steps(Instant::now());
                }
                // Every connection's helper sees the change; this one sets the next timer.
                let _ = self.shared.pushes.send(Push::Helper);
            }
        }
        Step::Go
    }

    fn on_fault(&mut self, fault: Fault) -> Step {
        let header = |command: u32, length: u32, checksum: u32, magic: u32| -> Vec<u8> {
            let mut out = Vec::with_capacity(HEADER_LEN);
            for word in [command, 0, 0, length, checksum, magic] {
                out.put_u32_le(word);
            }
            out
        };
        let bytes = match fault {
            Fault::BadMagic => {
                let okay = Command::Okay.value();
                header(okay, 0, 0, okay)
            }
            Fault::OversizedLength => {
                let wrte = Command::Wrte.value();
                let length = u32::try_from(self.max_body + 1).unwrap_or(u32::MAX);
                header(wrte, length, 0, !wrte)
            }
            Fault::BadChecksum => {
                let wrte = Command::Wrte.value();
                let mut bytes = header(wrte, 1, u32::from(b'x') + 1, !wrte);
                bytes.push(b'x');
                bytes
            }
            Fault::UnknownCommand => {
                let sync = u32::from_le_bytes(*b"SYNC");
                let mut bytes = header(sync, 5, 0, !sync);
                bytes.extend_from_slice(b"hello");
                bytes
            }
        };
        self.outputs.push((None, bytes));
        Step::Go
    }

    /// The connection ended: the commands of its open streams are killed.
    fn end(&mut self) {
        let locals: Vec<u32> = self.streams.keys().copied().collect();
        for local in locals {
            self.remove(local, ClosedBy::Connection);
        }
    }
}
