//! Client for the NVIDIA SHIELD's own remote service (ADR 0010, change `shield-protocol`).
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.
//!
//! A SHIELD runs a remote service of its own next to the Android TV Remote service: TLS on port
//! [`PORT`], found by mDNS ([`discovery`]). The driver uses it in addition to the Android TV
//! Remote protocol, never instead of it, for what that protocol lacks:
//!
//! - **Pairing:** the TV shows a six-digit code; the SHIELD creates the client's key and
//!   certificate and returns them as the [`Identity`]. Later connections present it and are
//!   authorised at once.
//! - **Host information**, also before pairing: name, address and a device identifier that stays
//!   the same until a factory reset ([`HostInfo`]).
//! - **Apps:** the installed apps ([`AppList`]), launching an app by its package with a result
//!   ([`LaunchResult`]), and reports of installed, updated and removed apps ([`Event`]).
//!
//! Keys, text, voice, volume, media and power stay with the Android TV Remote protocol (design
//! D14).
//!
//! # Core and layer
//!
//! The protocol decisions live in [`core`]: the framing and the session are state machines
//! without I/O that take what happened and the current time, and return what to do (ADR 0005).
//! [`Client`] is a thin Tokio layer: one task per connection that executes the core's outputs.
//! The crate never reconnects; a connection ends with an [`Error`] whose [`Error::kind`] tells
//! its owner what to do (ADR 0003).
//!
//! # Bounds
//!
//! | What | Limit | When exceeded |
//! |---|---|---|
//! | Connecting, TLS and the answer to the greeting | 10 s ([`CONNECT_TIMEOUT`]) | [`Error::Timeout`] |
//! | Each pairing step | 10 s ([`STEP_TIMEOUT`]) | [`PairingFailure::NoAnswer`], the connection is closed |
//! | Silence | 16 s ([`IDLE_TIMEOUT`]), with a round-trip message every 5 s | [`Error::Idle`], lost |
//! | An announced message | 1 MiB ([`core::framing::MAX_ANNOUNCED`]) | [`Error::Protocol`] |
//! | Unannounced bytes without a complete message | 64 KiB ([`core::framing::MAX_UNANNOUNCED`]) | [`Error::Protocol`] |
//! | Quiet time that ends a message without field 3 | 100 ms ([`core::framing::QUIET_TIME`]) | The message is decoded |
//! | Apps kept from a list | 1000 ([`MAX_APPS`]) | The rest are cut, logged |
//! | Answer to host information, the app list, a launch | 10 s ([`ANSWER_TIMEOUT`]) | [`Error::NoAnswer`]; the connection stays |
//! | Launches waiting | 1 | [`Error::Busy`] |
//! | Requests queued for the task | 16 ([`REQUEST_QUEUE`]) | [`Error::Busy`] |
//! | A write the SHIELD does not take | 10 s ([`WRITE_TIMEOUT`]) | [`Error::WriteStalled`], lost |
//!
//! Nothing secret is logged at any level: no code, client identifier, key, certificate or
//! identity (design D10).
//!
//! # The definitions
//!
//! The message definitions in `proto/shield.proto` are the project's own: written by hand with
//! generic names, holding only the messages the crate uses. The wire format is the one the
//! openHAB `androidtv` binding at `c4b5f93e` exchanges with a SHIELD (`proto/NOTICE.md`).

pub mod client;
pub mod core;
pub mod discovery;
mod error;
pub mod identity;
pub mod tls;

/// Generated protobuf types. Regenerate with `cargo run -p protogen`.
#[allow(missing_docs, clippy::all)]
pub mod proto {
    /// The messages of the SHIELD's remote service, `shield.proto`.
    pub mod shield {
        include!("proto/shield.rs");
    }
}

pub use client::{
    ANSWER_TIMEOUT, CONNECT_TIMEOUT, Client, ConnectionInfo, IDLE_TIMEOUT, MAX_APPS, Options,
    REQUEST_QUEUE, ROUND_TRIP_INTERVAL, Requests, STEP_TIMEOUT, WRITE_TIMEOUT,
};
pub use core::model::{
    Access, AccessLevel, App, AppCategory, AppList, Event, HostInfo, LaunchResult, Services,
};
pub use error::{Error, ErrorKind, PairingFailure};
pub use identity::{Identity, new_client_id};
pub use tls::{Fingerprint, TlsInfo};

/// Port of the SHIELD's remote service.
pub const PORT: u16 = 8987;
