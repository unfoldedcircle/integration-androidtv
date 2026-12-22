//! The protocol core, without I/O (ADR 0005, ADR 0011, design D1 of the change adb-protocol):
//! the [messages](message), the TV's [system description](description), the
//! [`connection`] with its authorisation, its [streams](stream), the [packets](shell) of
//! `shell_v2`, [commands](command), [writing a file](mod@file) and [liveness]. On top of the
//! commands (change adb-helper): the values a TV tells ([`model`]), the [queries](query) of its
//! shell, [showing an input and opening an app](launch) with the
//! [ways to show an input](input_method) of a TV, and the protocol of the [helper] program on the
//! TV.
//!
//! A part of the core takes received bytes, a request of the caller or the current time, and
//! returns what to do. It owns no socket, task, timer or clock. `tests/core_has_no_io.rs` keeps
//! it that way.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

pub mod command;
pub mod connection;
pub mod description;
pub mod file;
pub mod helper;
pub mod input_method;
pub mod launch;
pub mod liveness;
pub mod message;
pub mod model;
pub mod query;
pub mod shell;
pub mod stream;
