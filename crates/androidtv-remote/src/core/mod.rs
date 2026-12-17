//! The protocol core: state machines without I/O (ADR 0005, design D2 of the change
//! protocol-crate).
//!
//! A machine takes an input and the current time and returns what to do: messages to send,
//! reports, results and the end of the connection. It owns no socket, task, timer or clock;
//! `deadline()` says when it wants to be called again. The Tokio layer in [`crate::pairing`] and
//! [`crate::session`] executes the outputs. `tests/core_has_no_io.rs` keeps it that way.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

pub mod pairing;
pub mod session;
pub mod voice;
