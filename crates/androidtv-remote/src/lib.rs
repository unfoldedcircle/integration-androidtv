//! Client for the Android TV Remote Service v2 protocol.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.
//!
//! The protocol has two TLS services on the TV. The client authenticates with a self-signed
//! certificate, its [`Identity`]:
//!
//! - **Pairing** (port 6467): the TV shows a six-character code, and the client proves that it
//!   knows the code together with both certificates. Afterwards the TV trusts the identity.
//!   See [`pairing`].
//! - **Remote** (port 6466): key presses, app links, voice, volume and text requests go to the
//!   TV; power state, foreground app, volume and the focused text field come back. See
//!   [`session`].
//!
//! Messages are protobuf, each prefixed with its length as a varint ([`framing`]).
//!
//! # Core and layer
//!
//! The protocol decisions live in [`core`]: state machines without I/O that take what happened
//! and the current time, and return what to do (ADR 0005). [`pairing::Pairing`] and
//! [`session::Session`] are thin Tokio layers: one task per connection that executes the core's
//! outputs and holds no protocol decision. The crate never reconnects; a session ends with an
//! [`Error`] whose [`Error::kind`] tells its owner what to do.
//!
//! # Bounds
//!
//! | What | Limit | When exceeded |
//! |---|---|---|
//! | One message | 256 KiB ([`framing::MAX_MESSAGE_LEN`]) | The connection is closed |
//! | Connecting up to "remote start" | `Options::timeout`, 10 s by default | [`Error::Timeout`] |
//! | Each answer of the TV while pairing | 10 s ([`pairing::STEP_TIMEOUT`]) | The pairing ends |
//! | Silence on a session | 16 s ([`session::IDLE_TIMEOUT`]) | The session is lost |
//! | One write | 10 s ([`session::WRITE_TIMEOUT`]) | The session is lost |
//! | Requests waiting for a session | 16 | The caller waits |
//! | One voice payload | 200 bytes by default, even, at most 20,480; in the legacy mode 8,192 to 20,480 | Cut; legacy: split and filled |
//! | Events kept for a slow receiver | 64 | The oldest are dropped |
//!
//! # The parent
//!
//! The protocol is not published. This crate rebuilds what the Python library
//! [androidtvremote2](https://github.com/tronikos/androidtvremote2) (Apache-2.0) does, and tracks
//! it as its parent (ADR 0008): `PARENT.md` lists what was taken over, the ported tests and the
//! deliberate differences. The messages of the remote service are the maintainers' definition of
//! Android TV Remote Service 7.1, with names that follow the parent and one message type for each
//! direction; the pairing messages and the key code names come from the parent
//! (`proto/NOTICE.md`).

pub mod core;
pub mod device_cert;
mod error;
pub mod framing;
pub mod identity;
pub mod keycode;
pub mod pairing;
pub mod session;
pub mod tls;

/// Generated protobuf types. Regenerate with `cargo run -p protogen`.
#[allow(missing_docs, clippy::all)]
pub mod proto {
    /// Messages of the remote service, `remotemessage.proto`: [`ClientMessage`](remote::ClientMessage)
    /// from the client, [`ServerMessage`](remote::ServerMessage) from the TV. Also the key code
    /// names of `keycodes.proto`.
    pub mod remote {
        include!("proto/remote.rs");
    }
    /// Messages of the pairing service, `polo.proto`.
    pub mod polo {
        include!("proto/polo.rs");
    }
}

pub use device_cert::DeviceCertificate;
pub use error::{Error, ErrorKind};
pub use identity::Identity;

/// Port of the remote service on the TV.
pub const REMOTE_PORT: u16 = 6466;
/// Port of the pairing service on the TV.
pub const PAIRING_PORT: u16 = 6467;
/// mDNS service type an Android TV announces the remote service with.
pub const MDNS_SERVICE_TYPE: &str = "_androidtvremote2._tcp.local.";
