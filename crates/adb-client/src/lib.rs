//! Client of a TV's ADB service over TCP (ADR 0011, change `adb-protocol`).
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.
//!
//! The Android Debug Bridge (ADB) of a TV runs commands on the TV as its shell user. The driver
//! uses it in addition to the Android TV Remote protocol, never instead of it, for what that
//! protocol lacks: the foreground app, installed apps, media information and inputs (ADR 0011).
//! It is an optional mode: the user turns on debugging at the TV.
//!
//! # Scope
//!
//! The crate is the wire only (ADR 0005):
//! - It talks to the TV directly, classic ADB on port [`PORT`]: no `adb` program, no ADB server,
//!   no C library.
//! - It never reconnects, retries or backs off; the owner of the TV's connections decides
//!   (ADR 0003). A connection ends with an [`Error`] whose [`Error::kind`] tells the owner what
//!   to do: one of the six kinds of design D10, or "closed by the caller" when the owner ended
//!   it itself ([`ErrorKind::ends_connection`]).
//! - It does not depend on the SDK or on the other protocol crates.
//! - It reads what its own commands print, and nothing else: the fixed queries of [`query`] and
//!   the two switches of [`launch`] (change `adb-helper`, design D1). The output of a command the
//!   caller gives ([`Client::shell`]) is returned as it is. What the values mean for the state of
//!   a TV is the caller's rule.
//! - ADB over TLS with pairing, USB, the sync service, port forwarding and app installation are
//!   left out (design D14).
//!
//! The crate is written from the protocol description of the Android Open Source Project
//! (`packages/modules/adb`, Apache-2.0); no code of it or of another ADB client is copied.
//!
//! # Core
//!
//! The protocol decisions live in [`core`], without I/O and without a clock (design D1): the
//! [`messages`](core::message), the TV's [system description](core::description), and the
//! [state machine of a connection](core::connection::AdbMachine) with its authorisation (design
//! D4), its [streams](core::stream) (design D6), [commands](core::command) with the
//! [packets](core::shell) of `shell_v2` (design D7), [writing a file](core::file) (design D8) and
//! [liveness](core::liveness) (design D9). The machine takes received bytes, requests and the
//! time, and returns what to send, what happened and how the connection ended.
//!
//! # Client
//!
//! [`Client::connect`] is the crate for its users: a thin Tokio layer that owns the TCP
//! connection and the timers and executes what the core decides ([`client`]). It returns once
//! the TV opened the connection, with what the TV said about itself ([`Client::info`]).
//!
//! - [`Client::shell`] runs a short command and returns its output and exit code;
//! - [`Client::start`] starts a long-running command as a [`CommandStream`], read and written
//!   as it runs; [`Client::open`] opens a [`RawStream`] of bytes to any destination;
//! - [`Client::write_file`] writes a small file;
//! - [`Client::events`] reports the liveness round trips;
//! - [`Client::closed`] tells why the connection ended, and [`Client::close`] ends it.
//!
//! A caller that drops a request or a stream gives it up, and its place on the connection is
//! free again. [`Client::requests`] gives a cloneable handle for the requests.
//!
//! ```no_run
//! use adb_client::{Client, CommandLimits, Key, Options, PORT};
//!
//! # async fn example(pem: &str) -> Result<(), adb_client::Error> {
//! let key = Key::from_pem(pem)?;
//! let client = Client::connect("192.168.1.20", PORT, Options::new(key)).await?;
//! let output = client.shell("dumpsys power | grep mWakefulness=", CommandLimits::default()).await?;
//! println!("{}", String::from_utf8_lossy(&output.stdout));
//! println!("ended: {}", client.closed().await);
//! # Ok(())
//! # }
//! ```
//!
//! # What a TV tells and does
//!
//! On top of the commands (change `adb-helper`), as functions that take the client's
//! [`Requests`]:
//!
//! - [`query`] asks the TV's shell for the app in front with the wakefulness, the media sessions,
//!   the inputs with the one being shown, the labels the user gave the inputs with the inputs
//!   the user hid, the launcher's apps, and the TV's manufacturer and model;
//! - [`launch`] shows an input, the way the TV needs, and opens an app. The keys of HDMI 1 to 4 are
//!   the only keys the crate sends;
//! - [`helper`] is the client of the helper program on the TV.
//!
//! The values both sources share are exported from the crate root: [`Component`],
//! [`Wakefulness`], [`PlaybackState`], [`Position`], [`InputKind`] and [`InputState`].
//!
//! # The helper
//!
//! The TV's shell does not tell the names and images of the apps, the labels of the inputs or
//! the artwork of what plays, and it tells nothing by itself. The helper does: a program of one
//! file (`assets/adb-helper.dex`, built from `tools/adb-helper`, ADR 0012) that the client
//! writes to `/data/local/tmp` and runs as one long-running command with the rights of the shell
//! user. It only reads, and talks to the client in lines over the command's input and output.
//!
//! - [`helper::Helper::start`] installs and starts it and returns what it can do on this TV
//!   ([`helper::HelperInfo`]); a caller uses the [`query`] functions for what it cannot.
//! - The requests are [`apps`](helper::Helper::apps), [`image`](helper::Helper::image),
//!   [`inputs`](helper::Helper::inputs), [`foreground`](helper::Helper::foreground),
//!   [`watch`](helper::Helper::watch) and [`artwork`](helper::Helper::artwork);
//!   [`helper::Events`] delivers what it reports once it watches.
//! - It ends once, with a [`helper::HelperError`] whose [kind](helper::HelperError::kind) tells
//!   the owner what to do. The crate never starts it again. It ends also when Android's system
//!   process restarts ([`helper::EXIT_SYSTEM_GONE`]).
//! - [`helper::remove`] deletes its file.
//!
//! As with the connection, the decisions are in the core, without I/O and without a clock: the
//! [lines](core::helper::line), the [messages](core::helper::message), the
//! [machine of one run](core::helper::machine::Machine) and the
//! [command lines](core::helper::install). [`helper`] owns the command's stream in one task and
//! executes.
//!
//! # Key
//!
//! The client is recognised by its [`Key`], an RSA key of 2048 bits (design D3). The crate
//! generates it and reads and writes it as PEM; where it is stored is the caller's choice.
//! [`Key::public_form`] is what a TV stores of a key it allows, and [`Key::sign_token`] the
//! signature a TV that knows the key asks for (design D4). A TV that does not know the key gets
//! it offered only when the caller asks for it ([`Options::offer_key`]), since the TV then shows
//! a dialog.
//!
//! # Bounds
//!
//! The bounds of design "Bounds" of the change `adb-protocol`.
//!
//! | Bound | Value | When exceeded |
//! |---|---|---|
//! | TCP connect ([`client::CONNECT_TIMEOUT`], or the caller's); the TV's first answer; the answer to a signature ([`core::connection::ANSWER_TIMEOUT`]) | 10 s each | connection failed |
//! | The dialog on the TV | the caller's wait, at most 1 h ([`core::connection::MAX_OFFER_WAIT`]) | not confirmed; a longer wait is refused locally |
//! | The public key sent again for a token while the dialog is awaited | 3 times ([`core::connection::KEY_OFFER_REPEATS`]) | further tokens are not answered |
//! | Largest body announced | 256 KiB ([`core::message::MAX_BODY`]) | protocol error |
//! | Largest body the TV may announce at least | 4096 ([`core::message::MIN_PEER_BODY`]) | protocol error |
//! | Open streams | 8 ([`core::stream::MAX_STREAMS`]) | busy |
//! | Opening a stream | 10 s ([`core::stream::OPEN_TIMEOUT`]) | no answer; the stream is closed |
//! | A short command's time | the caller's, 10 s by default ([`core::command::DEFAULT_COMMAND_TIME`]), at most 1 h ([`core::command::MAX_COMMAND_TIME`]) | no answer; the stream is closed; a longer time is refused locally |
//! | A short command's output and error text | the caller's, 256 KiB by default ([`core::command::DEFAULT_OUTPUT_LIMIT`]), at most 4 MiB ([`core::command::MAX_OUTPUT_LIMIT`]) | cut; the stream is closed |
//! | Data queued for one stream | 1 MiB ([`core::stream::STREAM_QUEUE_MAX`]) | the write is refused as busy |
//! | Data of the TV held for one stream, sent before the data before it was taken | 1 MiB in 256 messages ([`core::stream::STREAM_HELD_MAX`]) | protocol error |
//! | A file | 1 MiB ([`core::file::FILE_MAX`]) | refused locally |
//! | Writing a file, to the TV's confirmation | 30 s ([`core::file::FILE_TIME`]) | no answer; the stream is closed |
//! | Requests queued in the Tokio layer | 16 ([`client::REQUEST_QUEUE`]) | busy |
//! | What a stream keeps for a caller that does not read | the events of 4 messages of the TV, one of them with data ([`client::STREAM_BACKLOG`]) | the stream is closed; the connection stays |
//! | Silence before a round trip | 10 s ([`core::liveness::ROUND_TRIP_AFTER`]) | a round trip is sent |
//! | Silence | 25 s ([`core::liveness::IDLE_LIMIT`]) | lost |
//! | A write the TV does not take: on the socket | 10 s ([`client::WRITE_TIMEOUT`]) | lost |
//! | A write the TV does not take: on a stream, to its acknowledgement | 30 s ([`client::STREAM_WRITE_TIMEOUT`]) | no answer; the stream is closed |
//!
//! A write on a stream that the TV does not acknowledge is not a dead connection: a command that
//! does not read its input leaves its standard input unacknowledged while the TV answers
//! everything else. The core sets no time for it; the Tokio layer gives the write up after the
//! limit of the last row with [`Request::Cancel`](core::connection::Request::Cancel), which
//! closes its stream. Only a write the socket does not take ends the connection.
//!
//! The bounds of the queries and the switches (design "Bounds" of the change `adb-helper`). The
//! output of a TV is not trusted: what is outside them is cut or dropped, and the result says so
//! (`truncated`).
//!
//! | Bound | Value | When exceeded |
//! |---|---|---|
//! | A query's time ([`QUERY_TIME`](core::query::QUERY_TIME)), a switch's ([`launch::LAUNCH_TIME`], each method to show an input) | 10 s | no answer; the connection stays |
//! | The output of the query for the app in front | 16 KiB ([`FOREGROUND_OUTPUT_LIMIT`](core::query::FOREGROUND_OUTPUT_LIMIT)) | the query fails: its output was cut |
//! | The output of the queries for the media sessions, the inputs, the user's labels, the apps and the manufacturer and model | 256 KiB ([`QUERY_OUTPUT_LIMIT`](core::query::QUERY_OUTPUT_LIMIT)) | the query fails: its output was cut |
//! | Media sessions kept | 16 ([`SESSIONS_MAX`](core::query::media::SESSIONS_MAX)) | the rest is dropped |
//! | Inputs kept | 64 ([`INPUTS_MAX`](core::query::inputs::INPUTS_MAX)) | the rest is dropped |
//! | The user's labels of inputs, and the hidden inputs, kept | 64 each ([`LABELS_MAX`](core::query::input_labels::LABELS_MAX)) | the rest is dropped |
//! | Launcher activities kept | 512 ([`APPS_MAX`](core::query::apps::APPS_MAX)) | the rest is dropped |
//! | A text of the TV (title, subtitle, label, name of a device) | 200 characters ([`TEXT_MAX`](core::model::TEXT_MAX)) | cut; a control character in it becomes a space |
//! | An identifier of the TV (package, activity, input, tag of a session) | 255 bytes ([`IDENTIFIER_MAX`](core::model::IDENTIFIER_MAX)) | its entry is dropped |
//! | An input or a package the caller gives a switch | 255 bytes, of the characters the switch takes | refused locally; nothing is sent |
//! | A position in what plays | 24 h ([`POSITION_MAX`](core::model::POSITION_MAX)), and not beyond a known duration | unknown |
//!
//! The bounds of the helper's client (design "Bounds" of the change `adb-helper`). The form of the
//! helper's lines is not trusted: a line outside it ends the helper, never the connection. What the
//! helper passes on from the TV is not a reason to end it: a text is cut, and an entry or an event
//! with a name that is none is left out and counted ([`helper::Helper::unread`]).
//!
//! | Bound | Value | When exceeded |
//! |---|---|---|
//! | The helper's file | 256 KiB ([`DEX_MAX`](core::helper::install::DEX_MAX)) | the build fails |
//! | The file written again when the process ends before its greeting, with an exit code that is not the helper's own | once per start ([`REPAIR_WRITES`](core::helper::install::REPAIR_WRITES)) | unavailable |
//! | The greeting | 20 s ([`helper::GREETING_TIME`]) | unavailable |
//! | A line of the helper | 16 KiB ([`LINE_MAX`](core::helper::line::LINE_MAX)) | protocol error: the helper is ended |
//! | The bytes of an image in one line | 6144 ([`DATA_MAX`](core::helper::line::DATA_MAX)) | protocol error |
//! | The helper's own version in its greeting | 32 characters ([`VERSION_MAX`](core::helper::message::VERSION_MAX)) | protocol error |
//! | Requests in flight | 4 ([`helper::REQUESTS_MAX`]) | busy |
//! | Requests that wait for the task | 8 ([`helper::REQUEST_QUEUE`]) | busy |
//! | The answer to a request or to the client's `ping` | 30 s ([`helper::ANSWER_TIME`]) | the helper is ended: no answer |
//! | Without a line written to the helper | 30 s ([`helper::PING_AFTER`]) | a `ping` is written |
//! | Apps in one answer | 512 ([`APPS_MAX`](core::helper::message::APPS_MAX)) | protocol error |
//! | Inputs in one answer | 64 ([`INPUTS_MAX`](core::helper::message::INPUTS_MAX)) | protocol error |
//! | An image, with its size and hash checked | 128 KiB ([`IMAGE_MAX`](core::helper::message::IMAGE_MAX)) | protocol error |
//! | A text of the helper (label, title) | 200 characters ([`TEXT_MAX`](core::model::TEXT_MAX)) | cut; a control character in it becomes a space |
//! | A package, an activity or an identifier of the helper | 255 bytes ([`IDENTIFIER_MAX`](core::model::IDENTIFIER_MAX)), without a control character | its entry or event is left out and counted; an app in front is told as none |
//! | The address of artwork in the internet | 2048 bytes ([`ADDRESS_MAX`](core::helper::message::ADDRESS_MAX)), `http:` or `https:` | left out of its session |
//! | The number of a media session | 2³¹ − 1 ([`SESSION_MAX`](core::helper::message::SESSION_MAX)) | protocol error |
//! | Events that wait for the caller | 32 ([`helper::EVENT_QUEUE`]) | the helper's output is not read; while an answer is awaited, events are dropped and counted ([`helper::Event::Missed`]) |
//! | The helper's error text kept | 1 KiB ([`helper::ERROR_TEXT_MAX`]) | the rest is counted and dropped |
//! | A helper that was asked to exit | 2 s ([`helper::CLOSE_TIME`]) | its stream is closed |
//!
//! Nothing secret is logged at any level: no private key, signature, token, input or output of a
//! command, or file content (design D11).

pub mod client;
pub mod core;
mod error;
pub mod helper;
mod key;
pub mod launch;
pub mod query;

pub use bytes::Bytes;
pub use client::{
    Client, CommandEvent, CommandStream, ConnectionEvent, Options, RawStream, Requests,
    StreamWriter,
};
pub use core::command::{CommandLimits, CommandOutput};
pub use core::connection::{Authorisation, ConnectionInfo, KeyOffer};
pub use core::description::SystemDescription;
pub use core::message::{Command, Decoder, Message};
pub use core::model::{Component, InputKind, InputState, PlaybackState, Position, Wakefulness};
pub use core::shell::{Channel, quote};
pub use core::stream::StreamId;
pub use error::{Error, ErrorKind, KeyError, NameError, ProtocolError};
pub use key::{KEY_BITS, Key, NAME_MAX_LEN, TOKEN_LEN};

/// The TCP port of classic ADB on a TV.
pub const PORT: u16 = 5555;
