//! Keeping a damaged configuration file apart (design D7 of the change `device-store`).
//!
//! The file is renamed in its directory to `<name>.damaged-<UTC time>`, so that the driver can
//! start without it and a later setup does not overwrite it. At most [`MAX_KEPT`] such files are
//! kept.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use time::OffsetDateTime;

/// The most files kept apart; before another one, the oldest is removed.
pub(crate) const MAX_KEPT: usize = 3;

/// The most names tried for one second, with a counter after the first.
const MAX_COUNTER: u32 = 100;

/// The file could not be kept apart.
#[derive(Debug)]
pub(crate) struct AsideError {
    /// The damaged file.
    pub(crate) path: PathBuf,
    /// Why it could not be renamed.
    pub(crate) source: io::Error,
}

impl std::fmt::Display for AsideError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "cannot keep {} apart: {}",
            self.path.display(),
            self.source
        )
    }
}

impl std::error::Error for AsideError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(&self.source)
    }
}

/// What happened besides the rename, for the log.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct SetAside {
    /// The name the file has now.
    pub(crate) kept: PathBuf,
    /// The older files kept apart that were removed for it.
    pub(crate) removed: Vec<PathBuf>,
    /// The older files that should have been removed but could not be, with the kind of error.
    pub(crate) not_removed: Vec<(PathBuf, io::ErrorKind)>,
}

/// Renames the damaged file `path` to `<name>.damaged-<YYYYMMDDTHHMMSSZ>` in its directory, with
/// `-<counter>` if that name exists, after removing the oldest of the files kept apart before so
/// that at most [`MAX_KEPT`] remain. The rename keeps the file's content and mode.
///
/// # Errors
///
/// [`AsideError`] naming the file when it cannot be renamed.
pub(crate) fn set_aside(path: &Path, now: OffsetDateTime) -> Result<SetAside, AsideError> {
    let failed = |source: io::Error| AsideError {
        path: path.to_owned(),
        source,
    };
    let dir = path
        .parent()
        .filter(|dir| !dir.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| failed(io::Error::from(io::ErrorKind::InvalidInput)))?;
    let prefix = format!("{name}.damaged-");

    let mut result = SetAside::default();
    let mut kept = kept_apart(dir, &prefix).map_err(failed)?;
    while kept.len() >= MAX_KEPT {
        let oldest = dir.join(kept.remove(0).1);
        match fs::remove_file(&oldest) {
            Ok(()) => result.removed.push(oldest),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => result.not_removed.push((oldest, error.kind())),
        }
    }

    let stamp = stamp(now);
    for counter in 0..MAX_COUNTER {
        let target = match counter {
            0 => dir.join(format!("{prefix}{stamp}")),
            _ => dir.join(format!("{prefix}{stamp}-{counter}")),
        };
        if fs::symlink_metadata(&target).is_ok() {
            continue;
        }
        fs::rename(path, &target).map_err(failed)?;
        result.kept = target;
        return Ok(result);
    }
    Err(failed(io::Error::from(io::ErrorKind::AlreadyExists)))
}

/// The UTC time as `YYYYMMDDTHHMMSSZ`.
fn stamp(now: OffsetDateTime) -> String {
    let now = now.to_offset(time::UtcOffset::UTC);
    format!(
        "{:04}{:02}{:02}T{:02}{:02}{:02}Z",
        now.year(),
        u8::from(now.month()),
        now.day(),
        now.hour(),
        now.minute(),
        now.second()
    )
}

/// The files kept apart before, oldest first: by their time, then by their counter.
fn kept_apart(dir: &Path, prefix: &str) -> io::Result<Vec<((String, u32), String)>> {
    let mut kept = Vec::new();
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        let Some(suffix) = name.strip_prefix(prefix) else {
            continue;
        };
        let order = match suffix.split_once('-') {
            Some((stamp, counter)) => (stamp.to_owned(), counter.parse().unwrap_or(u32::MAX)),
            None => (suffix.to_owned(), 0),
        };
        kept.push((order, name));
    }
    kept.sort();
    Ok(kept)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::testing::TestDir;

    /// 2026-12-17 08:36:55 UTC.
    const NOW: i64 = 1_797_496_615;
    /// 2026-12-15, 2026-12-17 and 2026-12-18, 10:00:00 UTC.
    const DEC_15: i64 = 1_797_328_800;
    const DEC_17: i64 = 1_797_501_600;
    const DEC_18: i64 = 1_797_588_000;

    fn at(unix: i64) -> OffsetDateTime {
        OffsetDateTime::from_unix_timestamp(unix).expect("a time")
    }

    #[test]
    fn the_renamed_file_has_the_old_content_and_mode() {
        let dir = TestDir::new();
        dir.write("devices.json", "[{\"id\": ");
        let path = dir.path().join("devices.json");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).expect("mode");
        }
        let result = set_aside(&path, at(NOW)).expect("set aside");
        assert_eq!(
            result.kept,
            dir.path().join("devices.json.damaged-20261217T083655Z")
        );
        assert_eq!(
            fs::read_to_string(&result.kept).expect("kept"),
            "[{\"id\": "
        );
        assert!(!path.exists());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&result.kept)
                .expect("kept")
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o600);
        }
    }

    #[test]
    fn the_time_is_utc() {
        let offset = time::UtcOffset::from_hms(1, 0, 0).expect("an offset");
        let local = at(NOW).to_offset(offset);
        assert_eq!(local.hour(), 9);
        assert_eq!(stamp(local), "20261217T083655Z");
    }

    #[test]
    fn two_set_asides_in_one_second_get_two_names() {
        let dir = TestDir::new();
        let path = dir.path().join("devices.json");
        dir.write("devices.json", "first");
        let first = set_aside(&path, at(NOW)).expect("set aside").kept;
        dir.write("devices.json", "second");
        let second = set_aside(&path, at(NOW)).expect("set aside").kept;
        assert_ne!(first, second);
        assert_eq!(
            second,
            dir.path().join("devices.json.damaged-20261217T083655Z-1")
        );
        assert_eq!(fs::read_to_string(first).expect("first"), "first");
        assert_eq!(fs::read_to_string(second).expect("second"), "second");
    }

    #[test]
    fn a_fourth_removes_the_oldest_and_keeps_three() {
        let dir = TestDir::new();
        let path = dir.path().join("devices.json");
        // Out of order, and two in one second.
        for now in [at(DEC_17), at(DEC_15), at(DEC_15)] {
            dir.write("devices.json", "x");
            set_aside(&path, now).expect("set aside");
        }
        dir.write("devices.json", "x");
        // Another file of the directory is not touched.
        dir.write("devices.json.tmp", "x");
        let result = set_aside(&path, at(DEC_18)).expect("set aside");
        assert_eq!(
            result.removed,
            [dir.path().join("devices.json.damaged-20261215T100000Z")]
        );
        assert_eq!(
            dir.files(),
            [
                "devices.json.damaged-20261215T100000Z-1",
                "devices.json.damaged-20261217T100000Z",
                "devices.json.damaged-20261218T100000Z",
                "devices.json.tmp",
            ]
        );
    }

    #[test]
    fn a_rename_that_fails_names_the_file() {
        let dir = TestDir::new();
        let path = dir.path().join("devices.json");
        let error = set_aside(&path, at(NOW)).expect_err("nothing to rename");
        assert_eq!(error.path, path);
        assert_eq!(error.source.kind(), io::ErrorKind::NotFound);
        assert!(error.to_string().contains("devices.json"), "{error}");
    }
}
