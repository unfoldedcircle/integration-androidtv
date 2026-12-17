//! A passive Google Cast client: it reads what a Cast receiver plays and sends seek and volume.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.
//!
//! The client never starts, loads or stops anything on the receiver (ADR 0004). It keeps one
//! connection and does not reconnect: the owner of the connection, the device task of the driver,
//! decides when to open it again (ADR 0003).
//!
//! The crate is built in layers, as the protocol crate `androidtv-remote` (ADR 0005); the full
//! documentation follows with the layers.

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
/// How long a request waits for its answer.
pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);
/// How long one write may take.
pub const WRITE_TIMEOUT: Duration = Duration::from_secs(10);
/// How many requests of the caller can be pending; the caller waits beyond.
pub const COMMAND_QUEUE: usize = 16;
/// How long closing may take before the stream is dropped.
pub const CLOSE_TIMEOUT: Duration = Duration::from_secs(1);
