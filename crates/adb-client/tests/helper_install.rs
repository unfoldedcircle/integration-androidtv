//! The command lines around the ADB helper's file (task 4.3 of the change adb-helper, design D8,
//! D15), run by the shell of the build host: what they promise is a property of the shell text,
//! so they are tried with a shell.
//!
//! The promises: the check tells a file that is there and not empty; the removal of the other
//! files keeps the one file and everything that is not the helper's; the removal leaves no file
//! of the helper and does not fail when there is none; and the start gives the path to the
//! program as its `CLASSPATH` and replaces the shell with it.
//!
//! This is `sh` of the build host with its `test`, `rm` and `[`. The shell of a TV is mksh with
//! toybox: that the same lines do the same there is device check 8.12 of the change, not this
//! test.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

#![cfg(unix)]

use std::fs;
use std::os::unix::fs::PermissionsExt as _;
use std::path::PathBuf;
use std::process::{Command, Output};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use adb_client::core::file::check_path;
use adb_client::core::helper::install::{
    DEX, FILE_MODE, FILE_PREFIX, check_command, cleanup_command, path_in, remove_command,
    start_command,
};

/// The directory of the helper's file, relative to the directory the commands run in: the
/// temporary directory of the host may hold characters the rule of a path does not allow.
const DIRECTORY: &str = "tmp";

/// A directory of its own for one test, removed when the test ends.
struct Dir(PathBuf);

impl Dir {
    fn new() -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |since| since.subsec_nanos());
        let name = format!(
            "adb-client-helper-install-{}-{}-{nanos}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        );
        let dir = std::env::temp_dir().join(name);
        fs::create_dir_all(dir.join(DIRECTORY)).expect("a directory for the test");
        Self(dir)
    }

    /// Puts a file into the directory, read-only as the helper's file is.
    fn put(&self, name: &str, content: &[u8]) {
        let path = self.0.join(DIRECTORY).join(name);
        fs::write(&path, content).expect("written");
        fs::set_permissions(&path, fs::Permissions::from_mode(FILE_MODE)).expect("set");
    }

    /// The names in the directory.
    fn names(&self) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(self.0.join(DIRECTORY))
            .expect("readable")
            .map(|entry| {
                entry
                    .expect("entry")
                    .file_name()
                    .into_string()
                    .expect("text")
            })
            .collect();
        names.sort();
        names
    }

    /// Runs a command line with the shell of the build host.
    fn run(&self, command: &str) -> Output {
        self.shell(command)
            .output()
            .expect("the shell of the build host")
    }

    fn shell(&self, command: &str) -> Command {
        let mut shell = Command::new("sh");
        shell.arg("-c").arg(command).current_dir(&self.0);
        shell
    }

    fn exit_code(&self, command: &str) -> i32 {
        self.run(command).status.code().expect("an exit code")
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// The path of the embedded helper in the directory of the test, and its name.
fn helper() -> (String, String) {
    let path = path_in(DIRECTORY, DEX);
    check_path(&path).expect("a path the rule of the file write allows");
    let name = path
        .strip_prefix("tmp/")
        .expect("in the directory")
        .to_owned();
    assert!(name.starts_with(FILE_PREFIX));
    (path, name)
}

#[test]
fn the_check_tells_a_file_that_is_there() {
    let dir = Dir::new();
    let (path, name) = helper();
    let check = check_command(&path);
    assert_eq!(dir.exit_code(&check), 1, "no file");
    dir.put(&name, DEX);
    assert_eq!(dir.exit_code(&check), 0);
}

/// A write that broke before its first byte can leave an empty file: it counts as missing, and
/// the file is written again.
#[test]
fn the_check_takes_an_empty_file_as_missing() {
    let dir = Dir::new();
    let (path, name) = helper();
    dir.put(&name, b"");
    assert_eq!(dir.exit_code(&check_command(&path)), 1);
}

#[test]
fn the_check_is_not_misled_by_the_file_of_another_version() {
    let dir = Dir::new();
    let (path, _) = helper();
    dir.put("uc-adb-helper-0123456789abcdef.dex", DEX);
    assert_eq!(dir.exit_code(&check_command(&path)), 1);
}

#[test]
fn the_other_files_of_the_helper_are_removed_and_nothing_else() {
    let dir = Dir::new();
    let (path, name) = helper();
    dir.put(&name, DEX);
    // An earlier version, and the temporary file a write of it left.
    dir.put("uc-adb-helper-0123456789abcdef.dex", b"an earlier version");
    dir.put("uc-adb-helper-0123456789abcdef.dex.tmp", b"a part");
    // Review finding M13: the temporary file of this version may be that of another client
    // which writes it right now; removing it failed that client's write.
    let being_written = format!("{name}.tmp");
    dir.put(&being_written, b"a part of this version");
    // Not the helper's.
    dir.put("uc-adb-helper", b"no file of the helper: no dash");
    dir.put("other.dex", b"another program");
    dir.put("a file with spaces", b"x");

    let output = dir.run(&cleanup_command(DIRECTORY, &path));
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert!(
        output.stdout.is_empty() && output.stderr.is_empty(),
        "{output:?}"
    );
    assert_eq!(
        dir.names(),
        [
            "a file with spaces",
            "other.dex",
            "uc-adb-helper",
            name.as_str(),
            being_written.as_str()
        ]
    );
    let kept = fs::read(dir.0.join(&path)).expect("the helper's file");
    assert_eq!(kept, DEX);
}

#[test]
fn removing_the_other_files_does_not_fail_when_there_are_none() {
    let dir = Dir::new();
    let (path, name) = helper();
    let cleanup = cleanup_command(DIRECTORY, &path);
    // Not even the file itself: the pattern matches nothing.
    let output = dir.run(&cleanup);
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert!(output.stderr.is_empty(), "{output:?}");
    assert!(dir.names().is_empty());

    dir.put(&name, DEX);
    assert_eq!(dir.exit_code(&cleanup), 0);
    assert_eq!(dir.names(), [name.as_str()]);
}

#[test]
fn the_removal_leaves_no_file_of_the_helper() {
    let dir = Dir::new();
    let (_, name) = helper();
    dir.put(&name, DEX);
    dir.put("uc-adb-helper-0123456789abcdef.dex", b"an earlier version");
    dir.put(&format!("{name}.tmp"), b"a part");
    dir.put("other.dex", b"another program");

    let remove = remove_command(DIRECTORY);
    let output = dir.run(&remove);
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert!(
        output.stdout.is_empty() && output.stderr.is_empty(),
        "{output:?}"
    );
    assert_eq!(dir.names(), ["other.dex"]);

    // Again, with nothing to remove.
    let output = dir.run(&remove);
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert!(output.stderr.is_empty(), "{output:?}");
    assert_eq!(dir.names(), ["other.dex"]);
}

/// The start line with a program named `app_process` that prints what it was given: the path
/// reaches it in its environment, the arguments are those of the design, and `exec` replaced the
/// shell, so the program's exit code is the command's.
#[test]
fn the_start_gives_the_path_to_app_process_as_its_class_path() {
    let dir = Dir::new();
    let (path, _) = helper();
    let bin = dir.0.join("bin");
    fs::create_dir(&bin).expect("a directory for the program");
    let program = bin.join("app_process");
    fs::write(
        &program,
        "#!/bin/sh\necho \"CLASSPATH=$CLASSPATH\"\nfor a in \"$@\"; do echo \"arg=$a\"; done\nexit 71\n",
    )
    .expect("written");
    fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).expect("set");

    let search = match std::env::var_os("PATH") {
        Some(rest) => {
            let mut search = bin.clone().into_os_string();
            search.push(":");
            search.push(rest);
            search
        }
        None => bin.clone().into_os_string(),
    };
    // A line after the start line would run if the shell were still there.
    let command = format!("{}\necho still-the-shell", start_command(&path));
    let output = dir
        .shell(&command)
        .env("PATH", search)
        .env_remove("CLASSPATH")
        .output()
        .expect("the shell of the build host");
    let stdout = String::from_utf8(output.stdout).expect("text");
    assert_eq!(
        stdout,
        format!(
            "CLASSPATH={path}\narg=/\narg=--nice-name=uc-adb-helper\n\
             arg=com.unfoldedcircle.adbhelper.Main\n"
        )
    );
    assert_eq!(output.status.code(), Some(71));
}
