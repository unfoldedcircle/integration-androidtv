//! The configured TVs: the record of a TV, kept in the SDK's device store, and the one-time
//! import of the Python driver's configuration.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

mod aside;
mod python;
mod record;

pub use record::{Changed, IdentityError, Options, StoredIdentity, Tv};
