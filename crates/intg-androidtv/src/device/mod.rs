//! The connections of a TV: the machine that decides (ADR 0003), its retry policy, the network
//! it uses, the commands of the entities, the sequencer that carries them out (ADR 0009) and the
//! view of what the TV reports.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

pub mod commands;
pub mod machine;
pub mod network;
pub mod registry;
pub mod retry;
pub mod sequencer;
pub mod task;
pub mod view;
