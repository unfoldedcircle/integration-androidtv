//! The protocol core: the messages, and later the connection and its streams, without I/O (ADR
//! 0005, ADR 0011, design D1 of the change adb-protocol).
//!
//! A part of the core takes received bytes, a request of the caller or the current time, and
//! returns what to do. It owns no socket, task, timer or clock. `tests/core_has_no_io.rs` keeps
//! it that way.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

pub mod description;
pub mod message;
