//! ADB of a TV, where the driver has it ([`Tv::adb`](crate::store::Tv::adb); the change
//! adb-features): where what is kept for it is, the task that reads the TV's inputs and apps
//! ([`keeper`]) with the helper program it runs on the TV (`program`), the source list made of
//! them ([`sources`], pure), the app in front ([`front`], pure) and what it plays ([`media`],
//! pure), the user's own commands ([`shell`]), and the conversation of the setup that turns ADB on
//! ([`setup`]).
//!
//! The connection is the device task's ([`device::machine`](crate::device::machine)), and what
//! belongs to ADB is removed by the registry ([`device::registry`](crate::device::registry)).
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use std::path::{Path, PathBuf};

use crate::installed::file;

pub mod front;
pub mod keeper;
pub mod media;
mod program;
pub mod setup;
pub mod shell;
pub mod sources;

/// The directory of what is kept of ADB in the data directory: one directory per TV in it.
pub const DIR_NAME: &str = "adb";

/// The directory of the TV `tv` in `data_dir`; `None` for an identifier that is no plain name
/// ([`file::dir_of`]).
#[must_use]
pub fn dir_of(data_dir: &Path, tv: &str) -> Option<PathBuf> {
    file::dir_of(data_dir, DIR_NAME, tv)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What is deleted with a TV's ADB is one directory below `adb`, whatever a stored identifier is.
    #[test]
    fn the_directory_of_a_tv_is_one_below_the_directory_of_adb() {
        let data = Path::new("/data");
        let of = |tv: &str| dir_of(data, tv);
        let expected = data.join("adb").join("0A1B2C3D4E01");
        assert_eq!(of("0A1B2C3D4E01"), Some(expected));
        for tv in ["", ".", "..", "../shield", "a/b", "/etc", "..\\shield"] {
            assert_eq!(of(tv), None, "{tv:?}");
        }
    }
}
