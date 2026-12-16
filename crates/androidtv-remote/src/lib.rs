//! Client for the Android TV Remote Service v2 protocol.
//!
//! The protocol has two TLS services on the TV. The client authenticates with a self-signed
//! certificate, its [`Identity`]:
//!
//! - **Pairing** (port 6467): the TV shows a six-character code, and the client proves that it
//!   knows the code together with both certificates. Afterwards the TV trusts the identity.
//!   See [`pairing`].
//! - **Remote** (port 6466): key presses, app links and voice go to the TV; power state,
//!   foreground app and volume come back. See [`session`].
//!
//! Messages are protobuf, each prefixed with its length as a varint ([`framing`]).
//!
//! The protocol is not published. The message definitions in `proto/` come from
//! <https://github.com/tronikos/androidtvremote2> (Apache-2.0), whose behaviour this crate
//! follows.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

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
    /// Messages of the remote service, `remotemessage.proto`.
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
