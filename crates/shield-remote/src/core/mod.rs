//! The protocol core: framing and the session as state machines without I/O (ADR 0005, ADR
//! 0010, design D1).
//!
//! A machine takes an input and the current time and returns what to do: bytes to send, the
//! access level, events, results and the end of the connection. It owns no socket, task, timer
//! or clock; `deadline()` says when it wants to be called again. The Tokio layer in
//! [`crate::client`] executes the outputs. `tests/core_has_no_io.rs` keeps it that way.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

pub mod framing;
pub mod message;
pub mod model;
pub mod session;
