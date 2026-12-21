//! A simulated Android TV for tests: the remote service, the pairing port and Google Cast over TLS
//! on the loopback interface.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.
//!
//! The crate is for tests only (`publish = false`); other crates of the workspace take it as a
//! development dependency. It speaks the protocol with the messages and the framing of the
//! protocol crate `androidtv-remote`, so it tests that crate's TLS and wire format end to end.
//!
//! Two forms:
//!
//! - [`FakeTv`]: one TLS port the test drives step by step. The test accepts a connection and
//!   plays the TV's side over a [`Wire`]: what is sent, when, and what is checked. The protocol
//!   crate's tests use it.
//! - [`SimulatedTv`]: a TV that serves by itself, for tests of what uses the protocol crate. Its
//!   remote service accepts sessions, rejects the client's identity with a chosen alert, closes
//!   sessions now or after a time, reports power, app and volume with its output device, applies
//!   volume requests for that device, and records the keys, app links and volume requests it
//!   receives. It has a text field on request: reports its focus, text and keyboard, applies the
//!   client's text edits with matching ids, ignores stale ones, and takes input-method keys and
//!   keyboard requests. It plays voice as remote service 7.1 does: it asks for a session after a
//!   voice key, records the client's audio configuration and audio, ends a session on request,
//!   starts or rejects push-to-talk, and rejects an invalid audio configuration with an error. Its pairing port presents the same certificate, with a chosen name and
//!   MAC, and records whether a pairing was started. In a [`PairingMode`] it pairs: it shows a
//!   code the test reads, refuses a code on request, closes as a dismissed dialog, or stays
//!   silent.
//!
//! A [`SimulatedTv`] with [`TvConfig::cast`] also runs a [`SimulatedCast`]: a Google Cast receiver
//! on a port of its own, driven by the app, the media status and the volume the test sets, built on
//! the frames and messages of the crate `google-cast`.
//!
//! Both present a certificate as an NVIDIA SHIELD does ([`TvCertificate`]) and accept every
//! client certificate unless told to reject it with one of the alerts of [`Rejection`].
//!
//! [`shield::SimulatedShield`] is a SHIELD's own remote service (crate `shield-remote`): it reads
//! each received TLS record as one message as the SHIELD does, pairs and issues identities,
//! answers host information, the app list and launches with a result chosen per package, and
//! pushes app reports, an update also as a removal followed by an addition. With
//! [`ShieldConfig::banners`] it serves the banners of its apps from a [`banners`] server on a port
//! of its own for each list and report, which stops 20 seconds after its last request.
//!
//! [`adb::SimulatedAdb`] is a TV's ADB daemon for the crate `adb-client`: authorisation by the
//! signature of a token, the dialog for a public key, or a request for TLS; both protocol
//! versions; streams with flow control; scripted commands with and without `shell_v2`; a small
//! file store behind the command line that writes a file; and faults of the wire.

pub mod adb;
pub mod banners;
mod cast;
mod certificate;
mod scripted;
pub mod shield;
mod simulated;
mod text;
mod wire;

pub use adb::{AdbConfig, SimulatedAdb};
pub use cast::{CastApp, CastMedia, CastMetadata, CastRecord, CastVolume, SimulatedCast};
pub use certificate::{DEFAULT_MAC, DEFAULT_NAME, Rejection, TvCertificate};
pub use scripted::FakeTv;
pub use shield::{ShieldConfig, SimulatedShield};
pub use simulated::{
    ASSISTANT_PACKAGE, AppLaunchRequest, KeyPress, PING_INTERVAL, PairingMode, RECORDER_PACKAGE,
    Record, SimulatedTv, TvConfig, VoiceBegin, VolumeRequest,
};
pub use text::{BatchEdit, TextEdit};
pub use wire::Wire;

/// Every feature a current TV reports, push-to-talk (bit 4) included.
pub const TV_FEATURES: i32 = 0b10_0111_1111;
