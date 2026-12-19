//! The installed apps of an NVIDIA SHIELD paired for them (the change shield-apps, ADR 0010):
//! the source list and its lookups ([`list`], pure), and the keeper of one SHIELD's list
//! ([`keeper`]), which keeps it up to date and across restarts.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

pub mod keeper;
pub mod list;
