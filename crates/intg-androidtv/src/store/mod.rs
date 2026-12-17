//! The configured TVs: the record of a TV, kept in the SDK's device store, and the one-time
//! import of the Python driver's configuration.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

mod aside;
#[expect(
    dead_code,
    reason = "the store opens the import from phase 5 of the change on"
)]
mod python;
mod record;
#[cfg(test)]
mod testing;

pub use record::{Changed, IdentityError, Options, StoredIdentity, Tv};
