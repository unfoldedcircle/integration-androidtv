//! The helper's file on the TV, and the command lines that check, start and remove it (design
//! D8, D15 of the change adb-helper). Without I/O.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.
//!
//! The helper is one dex file, built from `tools/adb-helper` and committed as
//! `assets/adb-helper.dex` ([`DEX`]). On the TV it is
//! `/data/local/tmp/uc-adb-helper-<h>.dex`, where `<h>` is the first 16 hexadecimal digits of the
//! SHA-256 of its bytes: another version of the helper is another file. Everything about the dex
//! is worked out from its bytes; no hash of it is written down anywhere.
//!
//! | What | Command |
//! |---|---|
//! | Is the file there? | `test -s '<path>'` ([`check_command`]) |
//! | Write it | the crate's file write with [`FILE_MODE`] ([`Requests::write_file`](crate::Requests::write_file)) |
//! | Remove the other files of the name | `for f in '<dir>'/uc-adb-helper-*; do [ "$f" = '<path>' ] \|\| [ "$f" = '<path>.tmp' ] \|\| rm -f "$f"; done` ([`cleanup_command`]) |
//! | Start it | `CLASSPATH='<path>' exec app_process / --nice-name=uc-adb-helper com.unfoldedcircle.adbhelper.Main` ([`start_command`]) |
//! | Remove every file of the name | `rm -f '<dir>'/uc-adb-helper-*` ([`remove_command`]) |
//!
//! The commands hold nothing of a caller or a user: the directory and the name are constants, and
//! the hash is hexadecimal digits. The paths are quoted all the same.

use std::sync::OnceLock;

use aws_lc_rs::digest;

use super::super::shell::quote;

/// The helper program: the dex file the crate was built with.
pub const DEX: &[u8] = include_bytes!("../../../assets/adb-helper.dex");

/// The most bytes of the dex: 256 KiB, a quarter of the largest file the crate writes. The build
/// of the dex stops over it, and a unit test fails.
pub const DEX_MAX: usize = 256 * 1024;

/// The directory of the helper's file on a TV. The shell user of ADB may write there.
pub const DIRECTORY: &str = "/data/local/tmp";

/// How the name of every file of the helper starts.
pub const FILE_PREFIX: &str = "uc-adb-helper-";

/// The permission bits of the helper's file: read-only for everybody.
pub const FILE_MODE: u32 = 0o444;

/// The name of the helper's process on the TV.
pub const PROCESS_NAME: &str = "uc-adb-helper";

/// The class `app_process` runs.
pub const MAIN_CLASS: &str = "com.unfoldedcircle.adbhelper.Main";

/// How often one start writes the file again and tries once more, when the helper's process
/// ended before its greeting and the file was not written in that start: once.
pub const REPAIR_WRITES: usize = 1;

/// The first 16 hexadecimal digits of the SHA-256 of `dex`, in lower case.
#[must_use]
pub fn hash(dex: &[u8]) -> String {
    let digest = digest::digest(&digest::SHA256, dex);
    digest
        .as_ref()
        .iter()
        .take(8)
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// The path of the file of `dex` in `directory`: `<directory>/uc-adb-helper-<hash>.dex`.
#[must_use]
pub fn path_in(directory: &str, dex: &[u8]) -> String {
    format!("{directory}/{FILE_PREFIX}{}.dex", hash(dex))
}

/// The path of the helper's file on a TV: that of [`DEX`] in [`DIRECTORY`].
#[must_use]
pub fn path() -> &'static str {
    static PATH: OnceLock<String> = OnceLock::new();
    PATH.get_or_init(|| path_in(DIRECTORY, DEX))
}

/// The command that tells whether the file is there: exit code 0 for a file that is not empty.
#[must_use]
pub fn check_command(path: &str) -> String {
    format!("test -s {}", quote(path))
}

/// The command that removes the other files of the helper in `directory` and keeps the one at
/// `path`: the files of earlier versions, and the temporary files their writes left.
///
/// The temporary file of `path` itself (`<path>.tmp`, the name the crate's file write uses) is
/// kept too: it may be that of another client which writes the same version right now, and
/// whose write would fail without it. One that a write of this version left is replaced by the
/// next write of it, and removed by [`remove_command`].
#[must_use]
pub fn cleanup_command(directory: &str, path: &str) -> String {
    format!(
        "for f in {}/{FILE_PREFIX}*; do [ \"$f\" = {} ] || [ \"$f\" = {} ] || rm -f \"$f\"; done",
        quote(directory),
        quote(path),
        quote(&format!("{path}.tmp"))
    )
}

/// The command that starts the helper from the file at `path`, as one long-running command.
///
/// `exec` makes `app_process` the process the TV's ADB service started, so the signal of that
/// service at the end of the command's stream reaches the helper (design D8).
#[must_use]
pub fn start_command(path: &str) -> String {
    format!(
        "CLASSPATH={} exec app_process / --nice-name={PROCESS_NAME} {MAIN_CLASS}",
        quote(path)
    )
}

/// The command that removes every file of the helper in `directory`. Exit code 0 also when there
/// was none.
#[must_use]
pub fn remove_command(directory: &str) -> String {
    format!("rm -f {}/{FILE_PREFIX}*", quote(directory))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::file::{FILE_MAX, check_path};

    #[test]
    fn the_embedded_dex_is_a_dex_within_its_budget() {
        // `dex\n`, three digits of the format version, a zero byte.
        assert_eq!(&DEX[..4], b"dex\n");
        assert!(DEX[4..7].iter().all(u8::is_ascii_digit), "{:?}", &DEX[4..8]);
        assert_eq!(DEX[7], 0);
        // The header holds the length of the file: the whole file is embedded.
        let size = u32::from_le_bytes(DEX[32..36].try_into().expect("four bytes"));
        assert_eq!(size as usize, DEX.len());
        assert!(DEX.len() <= DEX_MAX, "{} bytes", DEX.len());
        assert_eq!(DEX_MAX, 256 * 1024);
        assert_eq!(DEX_MAX * 4, FILE_MAX);
    }

    #[test]
    fn the_path_holds_the_hash_of_the_dex() {
        // The SHA-256 of nothing and of "abc" (FIPS 180-4).
        assert_eq!(hash(b""), "e3b0c44298fc1c14");
        assert_eq!(hash(b"abc"), "ba7816bf8f01cfea");
        assert_eq!(
            path_in("/data/local/tmp", b"abc"),
            "/data/local/tmp/uc-adb-helper-ba7816bf8f01cfea.dex"
        );
        assert_eq!(
            path_in("tmp", b""),
            "tmp/uc-adb-helper-e3b0c44298fc1c14.dex"
        );
    }

    #[test]
    fn the_path_on_a_tv_is_that_of_the_embedded_dex() {
        let path = path();
        assert_eq!(path, path_in(DIRECTORY, DEX));
        let name = path
            .strip_prefix("/data/local/tmp/uc-adb-helper-")
            .and_then(|rest| rest.strip_suffix(".dex"))
            .expect("the directory and the name of the design");
        assert_eq!(name.len(), 16);
        assert!(
            name.bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        );
        assert_eq!(name, hash(DEX));
        // A path the crate's file write takes.
        assert_eq!(check_path(path), Ok(()));
        assert_eq!(FILE_MODE, 0o444);
    }

    #[test]
    fn another_dex_is_another_file() {
        let mut other = DEX.to_vec();
        *other.last_mut().expect("not empty") ^= 1;
        assert_ne!(path_in(DIRECTORY, &other), path());
    }

    #[test]
    fn the_command_lines_are_those_of_the_design() {
        let path = "/data/local/tmp/uc-adb-helper-0123456789abcdef.dex";
        assert_eq!(
            check_command(path),
            "test -s '/data/local/tmp/uc-adb-helper-0123456789abcdef.dex'"
        );
        assert_eq!(
            start_command(path),
            "CLASSPATH='/data/local/tmp/uc-adb-helper-0123456789abcdef.dex' exec app_process / \
             --nice-name=uc-adb-helper com.unfoldedcircle.adbhelper.Main"
        );
        assert_eq!(
            cleanup_command("/data/local/tmp", path),
            "for f in '/data/local/tmp'/uc-adb-helper-*; do \
             [ \"$f\" = '/data/local/tmp/uc-adb-helper-0123456789abcdef.dex' ] || \
             [ \"$f\" = '/data/local/tmp/uc-adb-helper-0123456789abcdef.dex.tmp' ] || \
             rm -f \"$f\"; done"
        );
        assert_eq!(
            remove_command("/data/local/tmp"),
            "rm -f '/data/local/tmp'/uc-adb-helper-*"
        );
    }

    #[test]
    fn the_command_lines_of_a_tv_name_the_embedded_dex() {
        let hash = hash(DEX);
        assert_eq!(
            check_command(path()),
            format!("test -s '/data/local/tmp/uc-adb-helper-{hash}.dex'")
        );
        assert!(start_command(path()).starts_with(&format!(
            "CLASSPATH='/data/local/tmp/uc-adb-helper-{hash}.dex' exec app_process / "
        )));
        assert!(cleanup_command(DIRECTORY, path()).contains(&format!("uc-adb-helper-{hash}.dex'")));
    }
}
