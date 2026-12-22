//! The protocol of the helper program on the TV, without I/O: its lines, its messages, the machine
//! of its client and the command lines that install and start it (design D8, D10, D15 of the
//! change adb-helper).
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

pub mod install;
pub mod line;
pub mod machine;
pub mod message;
