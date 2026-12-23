//! The user's own shell commands (design D10 of the change adb-features): the text after `ADB:` in a
//! command name of the remote entity, or the entry `adb` of a device profile. A command is run by
//! the shell of the TV as it was written, and only from these two places (ADR 0011 item 5).
//!
//! The text of a command is in the log, because support is almost impossible without it. What the TV
//! wrote is logged only for a command that failed, at most [`SHOWN`] characters.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use std::fmt;
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use adb_client::core::command::{CommandLimits, CommandOutput};
use adb_client::{ErrorKind, Requests};
use tokio::time::Instant;
use tracing::{debug, info};

use crate::device::commands::{AdbCommand, Command, CommandError, DeviceCommands, Step};
use crate::device::task::ADB_COMMAND_LIMIT;
use crate::profiles::Profile;

/// What a command name of the remote entity starts with, in any case, if the rest of it is a shell
/// command.
pub const PREFIX: &str = "ADB:";

/// The most characters of a shell command.
pub const MAX_CHARS: usize = 1000;

/// The most bytes a shell command may write; it is ended when it writes more.
pub const MAX_OUTPUT: usize = 256 * 1024;

/// The most characters of what the TV wrote that are logged for a command that failed.
pub const SHOWN: usize = 200;

/// The same shell command refused again within this time is told in the log at debug.
pub const IN_A_ROW: Duration = Duration::from_secs(2);

/// Why a shell command is answered "bad request"; nothing is sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refused {
    /// The TV has no ADB.
    NoAdb,
    /// No text.
    Empty,
    /// More than [`MAX_CHARS`] characters: how many.
    TooLong(usize),
    /// A NUL character, which would end the command for the TV.
    Nul,
}

impl fmt::Display for Refused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Refused::NoAdb => f.write_str("a shell command needs ADB, which is not set up"),
            Refused::Empty => f.write_str("a shell command without a text"),
            Refused::TooLong(chars) => write!(
                f,
                "a shell command has at most {MAX_CHARS} characters, not {chars}"
            ),
            Refused::Nul => f.write_str("a shell command with a NUL character"),
        }
    }
}

/// The shell command in a command name of the remote entity: what follows [`PREFIX`], as written.
#[must_use]
pub fn in_name(name: &str) -> Option<&str> {
    let (prefix, text) = name.split_at_checked(PREFIX.len())?;
    prefix.eq_ignore_ascii_case(PREFIX).then_some(text)
}

/// The shell command a command name of the remote entity stands for: its own text, or that of the
/// profile's entry of exactly this name.
#[must_use]
pub fn of_name<'a>(profile: &'a Profile, name: &'a str) -> Option<&'a str> {
    in_name(name).or_else(|| profile.adb_command(name))
}

/// Checks the text of a shell command.
///
/// # Errors
///
/// [`Refused`] for a command without a text, with too many characters, or with a NUL character.
pub fn check(text: &str) -> Result<(), Refused> {
    let chars = text.chars().count();
    if text.trim().is_empty() {
        Err(Refused::Empty)
    } else if chars > MAX_CHARS {
        Err(Refused::TooLong(chars))
    } else if text.contains('\0') {
        Err(Refused::Nul)
    } else {
        Ok(())
    }
}

/// The step that runs a shell command on a TV that has ADB if `adb` says so.
///
/// # Errors
///
/// [`Refused`] for a TV without ADB, and that of [`check`].
pub fn step(text: &str, adb: bool) -> Result<Step, Refused> {
    if !adb {
        return Err(Refused::NoAdb);
    }
    check(text)?;
    let command = AdbCommand::Shell(text.to_owned());
    Ok(Step::Send(Command::Adb(command)))
}

/// Logs that the shell commands `texts` were not run, and why. A text over the bound is cut there.
pub fn log_not_run<'a>(
    tv: &str,
    texts: impl IntoIterator<Item = &'a str>,
    reason: &dyn fmt::Display,
) {
    for text in texts {
        let command: String = text.chars().take(MAX_CHARS).collect();
        info!(tv, ?command, %reason, "a shell command of the user is not run");
    }
}

/// The last refused shell command of an entity, to tell a stream of the same one from a new one: on
/// the activity screen the Remote sends the command of a held button again and again, and each one is
/// refused.
#[derive(Debug, Default)]
pub(crate) struct LastRefused(Mutex<Option<(Vec<String>, Instant)>>);

impl LastRefused {
    /// Whether the command `names` was the last one refused, less than [`IN_A_ROW`] ago. It is the
    /// last one from now on.
    pub(crate) fn again(&self, names: &[String]) -> bool {
        let now = Instant::now();
        let mut last = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((refused, at)) = last.as_mut()
            && refused == names
        {
            let again = now - *at < IN_A_ROW;
            *at = now;
            return again;
        }
        *last = Some((names.to_vec(), now));
        false
    }
}

/// Sends a command of an entity to the TV's task. A shell command that the task does not take is
/// logged here; what becomes of any other is logged by the task.
///
/// # Errors
///
/// Those of [`DeviceCommands::send`].
pub(crate) async fn send(
    tv: &str,
    commands: &DeviceCommands,
    command: Command,
) -> Result<(), CommandError> {
    let texts: Vec<String> = match &command {
        Command::Run(run) => run.steps().iter().filter_map(Step::shell),
        _ => [].iter().filter_map(Step::shell),
    }
    .map(str::to_owned)
    .collect();
    let result = commands.send(command).await;
    if let Err(refused @ (CommandError::Busy | CommandError::Stopped)) = &result {
        log_not_run(tv, texts.iter().map(String::as_str), refused);
    }
    result
}

/// Runs a shell command on the TV, at most [`ADB_COMMAND_LIMIT`] and once, and logs it.
///
/// # Errors
///
/// [`CommandError::AdbExit`] for another exit code than 0, [`CommandError::AdbOutput`] for more than
/// [`MAX_OUTPUT`], and [`CommandError::Adb`] when it had no answer: the TV may have done it.
pub(crate) async fn run(tv: &str, requests: &Requests, text: &str) -> Result<(), CommandError> {
    let mut log = Log {
        tv,
        text,
        started: Instant::now(),
        ended: false,
    };
    let limits = CommandLimits {
        output: MAX_OUTPUT,
        time: ADB_COMMAND_LIMIT,
    };
    // The client counts from the moment it takes the request: this limit is the one that holds.
    let ran = tokio::time::timeout(ADB_COMMAND_LIMIT, requests.shell(text, limits)).await;
    let (result, output) = match ran {
        Ok(Ok(output)) => (result_of(&output), Some(output)),
        Ok(Err(failed)) => (Err(CommandError::Adb(failed.kind())), None),
        Err(_) => (Err(CommandError::Adb(ErrorKind::NoAnswer)), None),
    };
    log.end(&result, output.as_ref());
    result
}

/// The result of a shell command that ended. A TV without the protocol `shell_v2` tells no exit
/// code: its command counts as done.
fn result_of(output: &CommandOutput) -> Result<(), CommandError> {
    match output.exit_code {
        _ if output.cut => Err(CommandError::AdbOutput),
        Some(0) => Ok(()),
        None if !output.separated => Ok(()),
        exit_code => Err(CommandError::AdbExit(exit_code)),
    }
}

/// The first [`SHOWN`] characters of the error text, or of the output if there is no error text.
fn excerpt(output: &CommandOutput) -> String {
    let text = String::from_utf8_lossy(&output.stderr);
    let text = match text.trim() {
        "" => String::from_utf8_lossy(&output.stdout),
        _ => text,
    };
    text.trim().chars().take(SHOWN).collect()
}

/// The log of one shell command. One that is dropped before its end, because its connection is
/// closed, is logged as one without an answer.
struct Log<'a> {
    tv: &'a str,
    text: &'a str,
    started: Instant,
    ended: bool,
}

impl Log<'_> {
    fn end(&mut self, result: &Result<(), CommandError>, output: Option<&CommandOutput>) {
        self.ended = true;
        let (tv, command, time) = (self.tv, self.text, self.started.elapsed());
        match result {
            Ok(()) => {
                let exit_code = output.and_then(|output| output.exit_code);
                debug!(
                    tv,
                    ?command,
                    ?time,
                    ?exit_code,
                    "a shell command of the user ran"
                );
            }
            Err(reason) => {
                let wrote = output.map(excerpt).unwrap_or_default();
                info!(tv, ?command, %reason, ?time, ?wrote, "a shell command of the user failed");
            }
        }
    }
}

impl Drop for Log<'_> {
    fn drop(&mut self) {
        if !self.ended {
            let reason = CommandError::Adb(ErrorKind::Closed);
            self.end(&Err(reason), None);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_with_the_prefix_in_any_case_holds_the_command_as_written() {
        for (name, text) in [
            ("ADB:input keyevent 26", Some("input keyevent 26")),
            ("adb:input keyevent 26", Some("input keyevent 26")),
            ("Adb: echo  'A:B' ", Some(" echo  'A:B' ")),
            ("ADB:", Some("")),
            ("ADB", None),
            ("ADB_WIFI", None),
            ("XADB:reboot", None),
            (" ADB:reboot", None),
            ("", None),
            // Not cut within a character.
            ("AD\u{20AC}:x", None),
        ] {
            assert_eq!(in_name(name), text, "{name:?}");
        }
    }

    #[test]
    fn the_bounds_of_a_command() {
        assert_eq!(check("input keyevent 26"), Ok(()));
        for empty in ["", " ", "\n\t"] {
            assert_eq!(check(empty), Err(Refused::Empty), "{empty:?}");
        }
        // Characters, not bytes.
        assert_eq!(check(&"\u{E4}".repeat(MAX_CHARS)), Ok(()));
        let long = "a".repeat(MAX_CHARS + 1);
        assert_eq!(check(&long), Err(Refused::TooLong(1001)));
        assert_eq!(check("input\0text"), Err(Refused::Nul));
        assert_eq!(step("reboot", false), Err(Refused::NoAdb));
        assert_eq!(step("", true), Err(Refused::Empty));
        let sent = step(" ls ", true).expect("a step");
        assert_eq!(sent.shell(), Some(" ls "));
    }

    fn output(stdout: &str, stderr: &str, exit_code: Option<u8>) -> CommandOutput {
        CommandOutput {
            stdout: stdout.into(),
            stderr: stderr.into(),
            exit_code,
            cut: false,
            separated: true,
        }
    }

    #[test]
    fn the_result_of_a_command_that_ended() {
        assert_eq!(result_of(&output("", "warning", Some(0))), Ok(()));
        let failed = result_of(&output("", "", Some(127)));
        assert_eq!(failed, Err(CommandError::AdbExit(Some(127))));
        let without = result_of(&output("", "", None));
        assert_eq!(without, Err(CommandError::AdbExit(None)));
        // A TV without `shell_v2` never tells an exit code.
        let combined = CommandOutput {
            separated: false,
            ..output("", "", None)
        };
        assert_eq!(result_of(&combined), Ok(()));
        let cut = CommandOutput {
            cut: true,
            ..output("", "", None)
        };
        assert_eq!(result_of(&cut), Err(CommandError::AdbOutput));
    }

    #[test]
    fn the_log_shows_the_start_of_the_error_text_or_else_of_the_output() {
        let both = output("out", " not found\n", Some(1));
        assert_eq!(excerpt(&both), "not found");
        assert_eq!(excerpt(&output("out\n", " \n", Some(1))), "out");
        let long = output("", &"\u{E4}".repeat(SHOWN + 1), Some(1));
        assert_eq!(excerpt(&long), "\u{E4}".repeat(SHOWN));
    }
}
