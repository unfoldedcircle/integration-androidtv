//! A simulated ADB device (design D12 of the change adb-protocol), built on the message codec
//! and the system description of the crate `adb-client`, and nothing of its core: the two sides
//! of the protocol are written twice.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.
//!
//! [`SimulatedAdb`] listens on a free port of the loopback interface and behaves as a TV's ADB
//! daemon (`adbd`) where a client can tell:
//!
//! - **Connecting.** It answers the client's `CNXN` with its own ([`AdbAuth::None`]), with a
//!   request for TLS ([`AdbAuth::Tls`]), or with a token to sign ([`AdbAuth::Keys`]). A signature
//!   is verified with the crate `rsa` against the public keys it allows, in the form a TV stores
//!   them (`adb_keys`); a signature it rejects gets a new token. A public key shows the dialog,
//!   which is answered as configured ([`Dialog`]); "always allow" stores the key. As the daemon of
//!   Android 5 to 10 does when the part of Android that shows the dialog was not ready, it can
//!   answer the first public key with a further token ([`KeyAuth::retry_token`]).
//! - **Messages.** Its protocol version decides the checksums: version `0x01000000` sends them and
//!   verifies every one it receives. A message that cannot be decoded ends the connection.
//! - **Streams.** It numbers its streams with a counter from 1, never twice, answers `OPEN` with
//!   `OKAY`, or with `CLSE(0, id)` for a service it does not have (`ping:` among them), and keeps
//!   one `WRTE` in flight per stream until the client's `OKAY`. It reads independently of its
//!   writes, so a large transfer in both directions does not stall.
//! - **Commands** on `shell,v2,raw:<command>` (when its features list `shell_v2`), with the
//!   packets of `shell_v2`, and on `shell:<command>`, as a terminal: output and error text
//!   combined, line ends as `\r\n`, no exit code. What a command does is chosen by its text
//!   ([`Script`]): a scripted answer, the echo of its standard input, lines with pauses, or no end
//!   at all. `echo <text>` writes the text; an unknown command fails as the TV's shell says.
//! - **Files.** The command line of design D8 is read exactly as
//!   [`command_line`](adb_client::core::file::command_line) writes it, and runs against a small
//!   store ([`SimulatedAdb::file`]): the temporary file, the size check, the permission bits and
//!   the move into place.
//! - **The helper program** of the client ([`helper`]): the commands that check, start and remove
//!   it, and a process that answers its client, for a device that was given one
//!   ([`SimulatedAdb::set_helper`]).
//! - **Faults**: writes cut into pieces and joined ([`WriteMode`]), a wrong `magic`, an oversized
//!   `length`, a wrong checksum and an unknown command ([`Fault`]), no `OKAY` for the client's
//!   data, a silent connection, one that pauses, and a close by the TV, at once or after some input.
//!
//! Everything it received and the header of everything it sent is in its [`AdbRecord`].
//!
//! Time: the simulator's pauses (a scripted delay, the dialog, the lines) are timers of the
//! Tokio runtime it runs on, set when the pause starts, so a test that advances a paused clock
//! moves them too.

use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use adb_client::core::helper::install;
use adb_client::core::message::VERSION;
use adb_client::{Command, Message, SystemDescription};
use tokio::net::TcpListener;
use tokio::sync::{broadcast, watch};
use tokio::task::{JoinHandle, JoinSet};
use tokio::time::Instant;

mod command;
mod connection;
pub mod helper;
mod key;
#[cfg(test)]
mod tests;

pub use command::{Script, StoredFile};

use helper::{HelperChange, HelperConfig, HelperFault, World};

/// The largest body the simulator announces by default: 1 MiB, as `adbd` does
/// (`MAX_PAYLOAD`). The connection takes the smaller of this and the client's.
pub const ADB_MAX_BODY: u32 = 1024 * 1024;

/// The system description of a TV with Android 11 and `shell_v2`.
pub const DESCRIPTION: &str = "device::ro.product.name=sabrina;ro.product.model=Chromecast;\
ro.product.device=sabrina;features=shell_v2,cmd,stat_v2,ls_v2,fixed_push_mkdir,apex,abb,\
fixed_push_symlink_timestamp,abb_exec,remount_shell,track_app,sendrecv_v2";

/// The system description of a TV without `shell_v2`: Fire OS 5, Android 5.1, with the closing
/// `;` of older systems.
pub const DESCRIPTION_WITHOUT_SHELL_V2: &str =
    "device::ro.product.name=full_ford;ro.product.model=KFFOWI;ro.product.device=ford;";

/// The feature of the separated output and the exit code.
const SHELL_V2: &str = "shell_v2";

/// How long the accept loop waits after a failed accept before it accepts again.
const ACCEPT_RETRY: Duration = Duration::from_millis(10);

/// What the simulated device is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdbConfig {
    /// Whether and how it asks for authorisation.
    pub authorisation: AdbAuth,
    /// The protocol version it announces: `0x01000001` ([`VERSION`]) without checksums, or
    /// `0x01000000` with checksums both ways.
    pub version: u32,
    /// The largest body it announces and takes ([`ADB_MAX_BODY`] by default).
    pub max_body: u32,
    /// The system description of its `CNXN`. Its features decide whether it has `shell_v2`.
    pub description: SystemDescription,
    /// What commands do, by their text, at the start; [`SimulatedAdb::set_command`] adds more.
    pub commands: Vec<(String, Script)>,
}

impl Default for AdbConfig {
    /// A TV with Android 11, `shell_v2`, version `0x01000001`, 1 MiB, no authorisation, and no
    /// scripted command.
    fn default() -> Self {
        Self {
            authorisation: AdbAuth::None,
            version: VERSION,
            max_body: ADB_MAX_BODY,
            description: SystemDescription::parse(DESCRIPTION.as_bytes()),
            commands: Vec::new(),
        }
    }
}

impl AdbConfig {
    /// The same device with authorisation by keys.
    #[must_use]
    pub fn with_keys(mut self, keys: KeyAuth) -> Self {
        self.authorisation = AdbAuth::Keys(keys);
        self
    }

    /// The same device with the description of a TV without `shell_v2`
    /// ([`DESCRIPTION_WITHOUT_SHELL_V2`]).
    #[must_use]
    pub fn without_shell_v2(mut self) -> Self {
        self.description = SystemDescription::parse(DESCRIPTION_WITHOUT_SHELL_V2.as_bytes());
        self
    }

    /// Whether its features list `shell_v2`.
    #[must_use]
    pub fn has_shell_v2(&self) -> bool {
        self.description.has_feature(SHELL_V2)
    }
}

/// How the simulated device asks for authorisation.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum AdbAuth {
    /// It answers `CNXN` with its own: debugging without authorisation, as a TV whose
    /// `ro.adb.secure` is 0.
    #[default]
    None,
    /// It asks for the signature of a token.
    Keys(KeyAuth),
    /// It asks for TLS (`STLS`), as for wireless debugging, and sends nothing more.
    Tls,
}

/// Authorisation by keys.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyAuth {
    /// The public keys it allows at the start, in the form of `adb_keys`: Base64 of Android's
    /// RSA public key structure, a space and a name (`Key::public_form`).
    pub allowed: Vec<String>,
    /// How the user answers the dialog a public key shows; [`SimulatedAdb::set_dialog`] changes it.
    pub dialog: Dialog,
    /// Whether it answers the first public key of a connection with a further token instead of
    /// the dialog, and shows the dialog for the next one: the daemon of Android 5 to 10 does so
    /// when the part of Android that shows the dialog was not connected to it yet.
    pub retry_token: bool,
}

impl KeyAuth {
    /// Allows the `allowed` public keys; the dialog is not answered and comes at once.
    #[must_use]
    pub fn allowing(allowed: Vec<String>) -> Self {
        Self {
            allowed,
            dialog: Dialog::Unanswered,
            retry_token: false,
        }
    }

    /// The same, with the dialog answered as `dialog`.
    #[must_use]
    pub fn answering(mut self, dialog: Dialog) -> Self {
        self.dialog = dialog;
        self
    }
}

/// How the user answers the dialog "Allow USB debugging?".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dialog {
    /// The user allows the key after `after`: the connection opens. With `always` ("Always
    /// allow from this computer") the key is stored and the next connection is authorised by its
    /// signature.
    Allow {
        /// When the user answers, from the public key.
        after: Duration,
        /// Whether "Always allow from this computer" is ticked.
        always: bool,
    },
    /// The user denies the key after `after`: nothing is sent, as `adbd` sends nothing.
    Deny {
        /// When the user answers, from the public key.
        after: Duration,
    },
    /// Nobody answers: the dialog stays on the screen.
    Unanswered,
}

/// How the simulator writes its messages.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum WriteMode {
    /// Each message in a write of its own.
    #[default]
    Whole,
    /// Each message cut into parts of this many bytes, each written on its own with a short
    /// pause, so the client reads them apart.
    Split(usize),
    /// Everything it answers to one read of the client, or one timer, in one write.
    Joined,
}

/// A fault the simulator writes at once to every open connection, outside the flow control.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fault {
    /// A header of `OKAY` whose `magic` is the command itself, not its complement.
    BadMagic,
    /// A header of `WRTE` whose `length` is one more than the largest body of the connection,
    /// without the body.
    OversizedLength,
    /// A `WRTE` with a body of one byte, for no stream (`0, 0`), whose checksum is one off. A
    /// client of version `0x01000000` verifies it; a later one ignores the checksum and the
    /// message.
    BadChecksum,
    /// A message with the command `SYNC`, which the client does not know, and a body.
    UnknownCommand,
}

/// Who ended a stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClosedBy {
    /// The client sent `CLSE`.
    Client,
    /// The simulator sent `CLSE`: its command ended and the client took all of its output.
    Tv,
    /// The connection ended while the stream was open; its command was killed.
    Connection,
}

/// A message the simulator took.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Received {
    /// The connection, counted from 1.
    pub connection: u64,
    /// The message.
    pub message: Message,
}

/// The header of a message the simulator wrote (faults excepted).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sent {
    /// The connection, counted from 1.
    pub connection: u64,
    /// The command.
    pub command: Command,
    /// The first argument.
    pub arg0: u32,
    /// The second argument.
    pub arg1: u32,
    /// The length of the body.
    pub len: usize,
}

/// A stream the simulator opened for a command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StreamRecord {
    /// The connection, counted from 1.
    pub connection: u64,
    /// The simulator's number of the stream.
    pub local: u32,
    /// The client's number of the stream.
    pub remote: u32,
    /// The destination the client opened, without the zero byte.
    pub destination: String,
    /// The command.
    pub command: String,
    /// Whether it runs with `shell_v2`.
    pub separated: bool,
    /// The standard input the command received.
    pub stdin: Vec<u8>,
    /// Whether the client closed standard input.
    pub stdin_closed: bool,
    /// The exit code, once the command ended by itself.
    pub exit_code: Option<u8>,
    /// Who ended the stream, once it ended.
    pub closed_by: Option<ClosedBy>,
}

/// What happened at the simulator since it started.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AdbRecord {
    /// Connections accepted.
    pub connections: usize,
    /// Connections open now.
    pub open: usize,
    /// Every message taken, in order.
    pub received: Vec<Received>,
    /// The header of every message written, in order; faults are not in it.
    pub sent: Vec<Sent>,
    /// Tokens sent.
    pub tokens: usize,
    /// Signatures that verified with an allowed key.
    pub signatures_accepted: usize,
    /// Signatures that verified with no allowed key.
    pub signatures_rejected: usize,
    /// The public keys offered, as received without the zero byte.
    pub public_keys: Vec<String>,
    /// Dialogs shown.
    pub dialogs: usize,
    /// Dialogs the user denied.
    pub denials: usize,
    /// Streams opened for commands, in order.
    pub streams: Vec<StreamRecord>,
    /// Destinations refused with `CLSE(0, id)`, in order.
    pub refused: Vec<String>,
    /// The lines the simulated helper read, of all its runs, in order and without their ends.
    /// What one run was sent is the [`stdin`](StreamRecord::stdin) of its stream.
    pub helper_lines: Vec<String>,
    /// What the client did that the protocol does not allow, in order: a message that does not
    /// decode (which ends the connection), a public key that is not one, data before the
    /// acknowledgement of the data before, a line the helper's protocol does not have.
    pub violations: Vec<String>,
}

impl AdbRecord {
    /// The messages taken on `connection`.
    pub fn received_on(&self, connection: u64) -> impl Iterator<Item = &Message> {
        self.received
            .iter()
            .filter(move |received| received.connection == connection)
            .map(|received| &received.message)
    }

    /// The last stream of `command`.
    #[must_use]
    pub fn stream_of(&self, command: &str) -> Option<&StreamRecord> {
        self.streams
            .iter()
            .rev()
            .find(|stream| stream.command == command)
    }

    /// The runs of the helper's command, in order: what started, was asked and ended.
    pub fn helper_runs(&self) -> impl Iterator<Item = &StreamRecord> {
        let start = install::start_command(install::path());
        self.streams
            .iter()
            .filter(move |stream| stream.command == start)
    }

    /// The helper's processes that run on the device now: neither exited nor killed with their
    /// stream.
    #[must_use]
    pub fn helpers_running(&self) -> usize {
        self.helper_runs()
            .filter(|run| run.exit_code.is_none() && run.closed_by.is_none())
            .count()
    }

    /// The headers of the `WRTE` messages written on the stream with the simulator's number
    /// `local`.
    pub fn writes_on(&self, local: u32) -> impl Iterator<Item = &Sent> {
        self.sent
            .iter()
            .filter(move |sent| sent.command == Command::Wrte && sent.arg0 == local)
    }
}

/// What the simulator changes while it runs.
#[derive(Debug, Default)]
struct State {
    /// The public keys it allows.
    allowed: Vec<String>,
    /// How the user answers the next dialog.
    dialog: Option<Dialog>,
    commands: HashMap<String, Script>,
    files: BTreeMap<String, StoredFile>,
    write_mode: WriteMode,
    silent: bool,
    /// Whether what it writes is held until the pause is over.
    paused: bool,
    /// Whether the client's data is acknowledged.
    unacknowledged_writes: bool,
    /// Whether the rest of a command that ended is sent without waiting for the client.
    rest_at_once: bool,
    /// Close the connection once a stream received this many bytes of standard input.
    close_after_input: Option<usize>,
    next_connection: u64,
    /// Tokens made, for the next one.
    tokens: u64,
    /// The helper the device runs, and what the TV shows it.
    helper: Option<World>,
}

impl State {
    fn has_helper_file(&self) -> bool {
        let file = self.files.get(install::path());
        file.is_some_and(|file| file.content == install::DEX)
    }

    /// Removes the files of the helper's name, but for the one at `keep` and the temporary
    /// file of a write to it, which may be another client's that writes it right now.
    fn remove_helper_files(&mut self, keep: Option<&str>) {
        let start = format!("{}/{}", install::DIRECTORY, install::FILE_PREFIX);
        let being_written = keep.map(|keep| format!("{keep}.tmp"));
        self.files.retain(|path, _| {
            // As the shell's `*`, which does not match a `/`.
            let of_the_name = path
                .strip_prefix(&start)
                .is_some_and(|rest| !rest.contains('/'));
            !of_the_name || keep == Some(path.as_str()) || being_written.as_ref() == Some(path)
        });
    }
}

/// What a connection is told while it runs.
#[derive(Debug, Clone, Copy)]
enum Push {
    Fault(Fault),
    Close,
    /// Something changed for the helper: the TV, or its fault.
    Helper,
    /// The pause is over: what was held is written.
    Resume,
}

struct Shared {
    config: AdbConfig,
    state: Mutex<State>,
    record: watch::Sender<AdbRecord>,
    pushes: broadcast::Sender<Push>,
    /// The simulator's next stream number, for all its connections as in `adbd`.
    next_stream: AtomicU32,
}

impl Shared {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn record(&self, change: impl FnOnce(&mut AdbRecord)) {
        self.record.send_modify(change);
    }

    fn next_stream(&self) -> u32 {
        self.next_stream.fetch_add(1, Ordering::Relaxed)
    }
}

/// A TV's ADB daemon on the loopback interface. Dropping it closes every connection.
pub struct SimulatedAdb {
    port: u16,
    shared: Arc<Shared>,
    task: JoinHandle<()>,
}

impl std::fmt::Debug for SimulatedAdb {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SimulatedAdb")
            .field("config", &self.shared.config)
            .field("port", &self.port)
            .finish_non_exhaustive()
    }
}

impl SimulatedAdb {
    /// Starts the device on a free port of `127.0.0.1`.
    ///
    /// # Panics
    ///
    /// If no loopback port can be bound.
    pub async fn start(config: AdbConfig) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let port = listener.local_addr().expect("address").port();
        let (allowed, dialog) = match &config.authorisation {
            AdbAuth::Keys(keys) => (keys.allowed.clone(), Some(keys.dialog)),
            AdbAuth::None | AdbAuth::Tls => (Vec::new(), None),
        };
        let state = State {
            allowed,
            dialog,
            commands: config.commands.iter().cloned().collect(),
            ..State::default()
        };
        let shared = Arc::new(Shared {
            config,
            state: Mutex::new(state),
            record: watch::channel(AdbRecord::default()).0,
            pushes: broadcast::channel(64).0,
            next_stream: AtomicU32::new(1),
        });
        let task = tokio::spawn(accept_loop(listener, Arc::clone(&shared)));
        Self { port, shared, task }
    }

    /// The address it listens on.
    #[must_use]
    pub fn address(&self) -> &'static str {
        "127.0.0.1"
    }

    /// The port it listens on.
    #[must_use]
    pub fn port(&self) -> u16 {
        self.port
    }

    /// What it was started with.
    #[must_use]
    pub fn config(&self) -> &AdbConfig {
        &self.shared.config
    }

    /// What `command` does from the next time it is started.
    pub fn set_command(&self, command: &str, script: Script) {
        self.shared
            .state()
            .commands
            .insert(command.to_owned(), script);
    }

    /// Allows a public key in the form of `adb_keys`, as "Always allow" does.
    pub fn allow_key(&self, public_form: &str) {
        self.shared.state().allowed.push(public_form.to_owned());
    }

    /// How the user answers the dialogs that show from now on. One that shows already keeps its
    /// answer.
    pub fn set_dialog(&self, dialog: Dialog) {
        self.shared.state().dialog = Some(dialog);
    }

    /// Forgets every allowed key, as revoking the authorisations or a factory reset does. Open
    /// connections stay open.
    pub fn forget_keys(&self) {
        self.shared.state().allowed.clear();
    }

    /// The public keys it allows now.
    #[must_use]
    pub fn allowed_keys(&self) -> Vec<String> {
        self.shared.state().allowed.clone()
    }

    /// Puts a file into its store, as an earlier write would.
    pub fn put_file(&self, path: &str, content: impl Into<Vec<u8>>, mode: u32) {
        let file = StoredFile {
            content: content.into(),
            mode,
        };
        self.shared.state().files.insert(path.to_owned(), file);
    }

    /// The file at `path` in its store.
    #[must_use]
    pub fn file(&self, path: &str) -> Option<StoredFile> {
        self.shared.state().files.get(path).cloned()
    }

    /// Every file in its store, by path.
    #[must_use]
    pub fn files(&self) -> BTreeMap<String, StoredFile> {
        self.shared.state().files.clone()
    }

    /// Gives the device a helper: from now on the command that starts it runs it, when the
    /// helper's file is there. A second call replaces the TV the helper reads, for one that runs
    /// as well; its greeting is not told again.
    pub fn set_helper(&self, config: HelperConfig) {
        {
            let mut state = self.shared.state();
            let world = World::new(config, state.helper.as_ref(), Instant::now());
            state.helper = Some(world);
        }
        let _ = self.shared.pushes.send(Push::Helper);
    }

    /// Something changes on the TV the helper reads, now: a [`HelperChange`], or the session or
    /// app in front of one. Nothing happens on a device without a helper.
    pub fn change_helper(&self, change: impl Into<HelperChange>) {
        if let Some(world) = self.shared.state().helper.as_mut() {
            world.change(change.into());
        }
        let _ = self.shared.pushes.send(Push::Helper);
    }

    /// What the helper does wrong from now on, one that runs as well; `None` for nothing.
    pub fn set_helper_fault(&self, fault: Option<HelperFault>) {
        if let Some(world) = self.shared.state().helper.as_mut() {
            world.set_fault(fault);
        }
        let _ = self.shared.pushes.send(Push::Helper);
    }

    /// Whether the helper's file is there and holds the dex the client embeds.
    #[must_use]
    pub fn has_helper_file(&self) -> bool {
        self.shared.state().has_helper_file()
    }

    /// How it writes from now on.
    pub fn set_write_mode(&self, mode: WriteMode) {
        self.shared.state().write_mode = mode;
    }

    /// Whether it writes nothing at all from now on, not even the answer to a round trip.
    pub fn set_silent(&self, silent: bool) {
        self.shared.state().silent = silent;
    }

    /// Whether what it writes is held from now on, as when its Wi-Fi pauses: nothing is lost, and
    /// all of it arrives in its order once the pause is over. It goes on reading meanwhile.
    pub fn set_paused(&self, paused: bool) {
        self.shared.state().paused = paused;
        if !paused {
            let _ = self.shared.pushes.send(Push::Resume);
        }
    }

    /// Whether it acknowledges the client's data on a stream from now on (`OKAY` after
    /// `WRTE`). Without, the client's next write on that stream waits.
    pub fn set_acknowledge_writes(&self, acknowledge: bool) {
        self.shared.state().unacknowledged_writes = !acknowledge;
    }

    /// Whether it sends what is left of a command that ended without waiting for the client's
    /// `OKAY`, and closes the stream, as Android's daemon does (AOSP `fdevent_poll.cpp`: when
    /// the command hangs up, "we fake a read"). Off at the start: each message waits.
    pub fn set_sends_the_rest_at_once(&self, at_once: bool) {
        self.shared.state().rest_at_once = at_once;
    }

    /// Closes a connection as soon as one of its streams received `bytes` bytes of standard
    /// input, before it acknowledges them; `None` turns it off.
    pub fn set_close_after_input(&self, bytes: Option<usize>) {
        self.shared.state().close_after_input = bytes;
    }

    /// Writes `fault` to every open connection at once.
    pub fn inject(&self, fault: Fault) {
        let _ = self.shared.pushes.send(Push::Fault(fault));
    }

    /// Closes every open connection at once, without a message; their commands are killed.
    pub fn close_connections(&self) {
        let _ = self.shared.pushes.send(Push::Close);
    }

    /// What happened so far.
    #[must_use]
    pub fn record(&self) -> AdbRecord {
        self.shared.record.borrow().clone()
    }

    /// Waits until what happened satisfies `condition`, and returns it. Wrap it in a timeout.
    ///
    /// # Panics
    ///
    /// Never: the simulator holds the record while it lives.
    pub async fn wait_for(&self, condition: impl FnMut(&AdbRecord) -> bool) -> AdbRecord {
        let mut record = self.shared.record.subscribe();
        let seen = record
            .wait_for(condition)
            .await
            .expect("the device is alive");
        seen.clone()
    }
}

impl Drop for SimulatedAdb {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// Accepts connections until the simulator is dropped; dropping the loop ends them.
async fn accept_loop(listener: TcpListener, shared: Arc<Shared>) {
    let mut connections = JoinSet::new();
    loop {
        let tcp = match listener.accept().await {
            Ok((tcp, _)) => tcp,
            Err(_) => {
                tokio::time::sleep(ACCEPT_RETRY).await;
                continue;
            }
        };
        while connections.try_join_next().is_some() {}
        connections.spawn(connection::serve(Arc::clone(&shared), tcp));
    }
}
