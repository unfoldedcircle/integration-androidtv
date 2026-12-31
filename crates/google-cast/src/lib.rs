//! A passive Google Cast client: it reads what a Cast receiver plays and sends seek and volume.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.
//!
//! The client never starts, loads or stops anything on the receiver (ADR 0004). It keeps one
//! connection and does not reconnect: the owner of the connection, the device task of the driver,
//! decides when to open it again (ADR 0003).
//!
//! # Layers
//!
//! As the protocol crate `androidtv-remote` (ADR 0005):
//!
//! | Layer | Modules | What it does |
//! |---|---|---|
//! | Wire, without state | [`framing`], [`message`], [`status`], `proto` | Frames of a 4-byte length; `CastMessage` built and read; receiver and media status parsed and merged |
//! | Core, without I/O | [`core`] | One machine per connection: `handle(input, now)` returns what to send, the state, the replies and the end; `deadline()` says when to look again |
//! | Tokio layer | [`client`] | One task per connection that runs the core over a TLS stream |
//! | What the driver uses | [`api`] | [`api::CastConnector`] and [`api::CastSession`], implemented by [`api::TlsConnector`] and [`client::Client`] |
//!
//! The crate enables no crypto provider: the caller passes the TLS configuration, normally
//! `androidtv_remote::tls::config_without_identity()` (ADR 0006).
//!
//! # Bounds
//!
//! | Bound | Value | When exceeded |
//! |---|---|---|
//! | Frame | 1 to [`MAX_FRAME`] bytes | The connection ends, kind `Protocol` |
//! | Connect: TCP, TLS, first receiver status | [`CONNECT_TIMEOUT`] by default | Kind `Unreachable` |
//! | PING | [`PING_INTERVAL`] after the last | — |
//! | PONG | [`PONG_TIMEOUT`] after the last | The connection ends, kind `Lost` |
//! | One write | [`WRITE_TIMEOUT`] | The connection ends, kind `Lost` |
//! | Request | [`REQUEST_TIMEOUT`] | The request fails, kind `Timeout`; the connection stays |
//! | Pending requests of the caller | [`COMMAND_QUEUE`] | The caller waits |
//! | Closing | [`CLOSE_TIMEOUT`] | The stream is dropped |
//!
//! Nothing of a message's payload is logged; a media status prints image addresses without
//! their query (design D14).
//!
//! # Parent
//!
//! The crate rebuilds the part of PyChromecast 14.1.1 the Python driver used (ADR 0008):
//! [`PARENT.md`](https://github.com/unfoldedcircle/integration-androidtv/blob/rust/crates/google-cast/PARENT.md)
//! lists what was taken over, the ported tests and the deliberate differences.

pub mod api;
pub mod client;
pub mod core;
pub mod error;
pub mod framing;
pub mod message;
pub mod status;

/// Generated protobuf types. Regenerate with `cargo run -p protogen`.
#[allow(missing_docs, clippy::all)]
pub mod proto {
    /// Messages of the Cast channel, `cast_channel.proto`.
    ///
    /// `CastMessage` and its enumerations have no derived `Debug`: the crate's own, in
    /// [`crate::message`], leaves the payload out (design D14).
    pub mod cast_channel {
        include!("proto/cast_channel.rs");
    }
}

pub use error::{Error, ErrorKind};

use std::time::Duration;

/// The TCP port of the Cast channel.
pub const PORT: u16 = 8009;

/// The namespace of virtual connections (CONNECT, CLOSE).
pub const NS_CONNECTION: &str = "urn:x-cast:com.google.cast.tp.connection";
/// The namespace of the heartbeat (PING, PONG).
pub const NS_HEARTBEAT: &str = "urn:x-cast:com.google.cast.tp.heartbeat";
/// The namespace of the receiver (receiver status, volume).
pub const NS_RECEIVER: &str = "urn:x-cast:com.google.cast.receiver";
/// The namespace of media (media status, seek).
pub const NS_MEDIA: &str = "urn:x-cast:com.google.cast.media";

/// The source of every message this client sends.
pub const SENDER: &str = "sender-0";
/// The destination of the receiver itself.
pub const RECEIVER: &str = "receiver-0";

/// The largest frame, in bytes, that is sent or accepted (ADR 0004). The length prefix is not
/// counted.
pub const MAX_FRAME: usize = 65_536;

/// How long a connection may take until the first receiver status: TCP, TLS and the answer.
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// A PING is sent this long after the last one.
pub const PING_INTERVAL: Duration = Duration::from_secs(10);
/// The connection is lost when no PONG arrived for this long.
pub const PONG_TIMEOUT: Duration = Duration::from_secs(20);
/// The followed app is asked for its media status this long after its last one, while its player
/// plays, is paused or loads: an app such as YouTube does not tell that the user left a video.
pub const MEDIA_INTERVAL: Duration = Duration::from_secs(5);
/// How long a request waits for its answer.
pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);
/// How long one write may take.
pub const WRITE_TIMEOUT: Duration = Duration::from_secs(10);
/// How many requests of the caller can be pending; the caller waits beyond.
pub const COMMAND_QUEUE: usize = 16;
/// How long closing may take before the stream is dropped.
pub const CLOSE_TIMEOUT: Duration = Duration::from_secs(1);
