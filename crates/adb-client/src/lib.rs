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
//!   the inputs with the one being shown, and the launcher's apps;
//! - [`launch`] shows an input and opens an app;
//! - [`helper`] is the client of the helper program on the TV.
//!
//! The values both sources share are exported from the crate root: [`Component`],
//! [`Wakefulness`], [`PlaybackState`], [`Position`], [`InputKind`] and [`InputState`].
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
//! | A file | 1 MiB ([`core::file::FILE_MAX`]) | refused locally |
//! | Writing a file, to the TV's confirmation | 30 s ([`core::file::FILE_TIME`]) | no answer; the stream is closed |
//! | Requests queued in the Tokio layer | 16 ([`client::REQUEST_QUEUE`]) | busy |
//! | What a stream keeps for a caller that does not read | the events of 4 messages of the TV, one of them with data ([`client::STREAM_BACKLOG`]) | the stream is closed; the connection stays |
//! | Silence before a round trip | 10 s ([`core::liveness::ROUND_TRIP_AFTER`]) | a round trip is sent |
//! | Silence | 25 s ([`core::liveness::IDLE_LIMIT`]) | lost |
//! | A write the TV does not take: on the socket | 10 s ([`client::WRITE_TIMEOUT`]) | lost |
//! | A write the TV does not take: on a stream, to its acknowledgement | 10 s ([`client::STREAM_WRITE_TIMEOUT`]) | no answer; the stream is closed |
//!
//! A write on a stream that the TV does not acknowledge is not a dead connection: a command that
//! does not read its input leaves its standard input unacknowledged while the TV answers
//! everything else. The core sets no time for it; the Tokio layer gives the write up after the
//! limit of the last row with [`Request::Cancel`](core::connection::Request::Cancel), which
//! closes its stream. Only a write the socket does not take ends the connection.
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
