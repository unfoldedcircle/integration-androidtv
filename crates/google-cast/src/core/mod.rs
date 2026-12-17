//! The core: the state machine of one Cast connection, without I/O (ADR 0005, design D2).
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.
//!
//! [`Machine`] takes an [`Input`] and the current time and returns what to do: frames to write,
//! the changed state, that the connection is ready, the replies to requests and the end of the
//! connection. It owns no socket, task, timer or clock; [`Machine::deadline`] says when it wants
//! to be called again. The Tokio layer executes the outputs. `tests/core_has_no_io.rs` keeps it
//! that way.
//!
//! The machine only observes (spec "The client only observes"): it sends CONNECT and CLOSE,
//! PING and PONG, GET_STATUS to the receiver and to the followed app, and SET_VOLUME to the
//! receiver and SEEK to the followed app when the caller asks for them, nothing else.

mod connection;
mod follow;
mod requests;

pub use connection::{CastState, Input, Machine, Media, Options, Output, Request};
pub use requests::RequestId;
