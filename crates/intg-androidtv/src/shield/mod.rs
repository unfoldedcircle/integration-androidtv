//! The installed apps of an NVIDIA SHIELD paired for them (the change shield-apps, ADR 0010):
//! which of them are in the source list ([`crate::installed`]) and the quiet time of its reports
//! ([`reports`], pure), the keeper of one SHIELD's list ([`keeper`]), which keeps it up to date
//! and across restarts, the banners of its apps ([`banners`]), and the pairing of the apps in the
//! setup ([`setup`]).
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

pub mod banners;
pub mod keeper;
pub mod reports;
pub mod setup;
