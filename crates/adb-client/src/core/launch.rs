//! Showing an input and opening an app: the command lines and how their answer is read, without
//! I/O (design D7 of the change adb-helper).
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.
//!
//! | What | Command |
//! |---|---|
//! | an input | `am start -a android.intent.action.VIEW -d 'content://android.media.tv/passthrough/<id>'` |
//! | an input, with the TV's own TV app | the same and `-n '<package>/<activity>' -f 0x10000000` |
//! | an input, by the key of its HDMI port | `input keyevent KEYCODE_TV_INPUT_HDMI_<port>` |
//! | an app | `am start -n '<package>/<activity>' -a android.intent.action.MAIN -c <category>` |
//!
//! An app is always started by its activity. `am start` with a package alone (`-p`) finds only an
//! activity that also declares the category `DEFAULT`, which an activity for a launcher need not:
//! on an onn 4K Pro (Android 14) it could not start Kodi. For a package alone, the TV is first
//! asked for the activities of its launcher ([`Category::activities`]).
//!
//! The rules for an identifier, a package and an activity leave nothing for the TV's shell to
//! interpret; they are quoted all the same.

use std::fmt::Write as _;

use super::command::CommandOutput;
use super::model::IDENTIFIER_MAX;
use super::query::{Query, apps};
use super::shell::quote;
use crate::Error;

pub use super::input_method::InputMethod;

/// The category an app is started with: which of its activities the package alone stands for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[non_exhaustive]
pub enum Category {
    /// The activity for the launcher of a TV.
    #[default]
    LeanbackLauncher,
    /// The activity for the launcher of a phone, for an app without one for a TV.
    Launcher,
}

impl Category {
    /// Android's name of the category.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::LeanbackLauncher => "android.intent.category.LEANBACK_LAUNCHER",
            Self::Launcher => "android.intent.category.LAUNCHER",
        }
    }

    /// The query that lists the activities with the category; [`apps::parse`] reads its output.
    #[must_use]
    pub fn activities(self) -> &'static Query {
        match self {
            Self::LeanbackLauncher => &apps::QUERY,
            Self::Launcher => &apps::PHONE_QUERY,
        }
    }
}

/// What the TV did with a request to show an input or to open an app.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[must_use]
#[non_exhaustive]
pub enum Launched {
    /// The TV started it. What it shows then is what a query tells.
    Started,
    /// The TV said that it could not start it.
    NotStarted {
        /// The exit code of the command; `None` on a TV without `shell_v2`.
        exit_code: Option<u8>,
    },
    /// The package has no activity with the category asked for, or is not installed. The TV was
    /// not asked to start anything.
    NoActivity,
}

/// The command line that shows the input with the identifier `id` in the way `method`. The key of
/// a port needs no identifier: with [`InputMethod::Key`], `id` is not looked at.
///
/// ```
/// use adb_client::core::launch::{InputMethod, input_command};
///
/// let command = input_command("com.example.tvinput/.HdmiService/HW3", InputMethod::Passthrough)?;
/// assert_eq!(
///     command,
///     "am start -a android.intent.action.VIEW \
///      -d 'content://android.media.tv/passthrough/com.example.tvinput%2F.HdmiService%2FHW3'"
/// );
/// # Ok::<(), adb_client::Error>(())
/// ```
///
/// # Errors
///
/// [`Error::InvalidRequest`] for an identifier that is empty, longer than [`IDENTIFIER_MAX`]
/// bytes, or not printable ASCII, unless the method is a key.
pub fn input_command(id: &str, method: InputMethod) -> Result<String, Error> {
    match method {
        InputMethod::Passthrough => address_command(id),
        // The flag is `FLAG_ACTIVITY_NEW_TASK`.
        InputMethod::TvApp(app) => Ok(format!(
            "{} -n {} -f 0x10000000",
            address_command(id)?,
            quote(app.component())
        )),
        InputMethod::Key(key) => Ok(format!(
            "input keyevent KEYCODE_TV_INPUT_HDMI_{}",
            key.port()
        )),
    }
}

/// The command line that views the address of the input `id`.
fn address_command(id: &str) -> Result<String, Error> {
    let printable = id.bytes().all(|b| matches!(b, b' '..=b'~'));
    if id.is_empty() || id.len() > IDENTIFIER_MAX || !printable {
        return Err(Error::InvalidRequest(
            "an identifier of an input other than 1 to 255 printable ASCII characters",
        ));
    }
    let address = format!("content://android.media.tv/passthrough/{}", encode(id));
    Ok(format!(
        "am start -a android.intent.action.VIEW -d {}",
        quote(&address)
    ))
}

/// Whether `package` is within the rule of a package.
///
/// # Errors
///
/// [`Error::InvalidRequest`] for a package that is empty, longer than [`IDENTIFIER_MAX`]
/// characters or holds others than ASCII letters, digits, `.` and `_`.
pub fn check_package(package: &str) -> Result<(), Error> {
    if is_name(package, false) {
        Ok(())
    } else {
        Err(Error::InvalidRequest(
            "a package other than 1 to 255 letters, digits, '.' and '_'",
        ))
    }
}

/// The command line that opens the activity `activity` of an app as the launcher would.
///
/// # Errors
///
/// Those of [`check_package`], and [`Error::InvalidRequest`] for an activity likewise, which may
/// also hold `$`.
pub fn app_command(package: &str, activity: &str, category: Category) -> Result<String, Error> {
    check_package(package)?;
    let category = category.name();
    if !is_name(activity, true) {
        return Err(Error::InvalidRequest(
            "an activity other than 1 to 255 letters, digits, '.', '_' and '$'",
        ));
    }
    let component = quote(&format!("{package}/{activity}"));
    Ok(format!(
        "am start -n {component} -a android.intent.action.MAIN -c {category}"
    ))
}

/// Reads the answer of `am start`, or of the key of an input, whose "started" says only that the
/// TV was given the key: started if no line of the output or the error text starts
/// with `Error:` and the exit code is 0. On a TV without `shell_v2` there is no exit code, and
/// only the lines decide. A line `Warning: Activity not started, its current task has been
/// brought to the front` is a success.
pub fn read_answer(output: &CommandOutput) -> Launched {
    if has_error_line(output) || (output.separated && output.exit_code != Some(0)) {
        Launched::NotStarted {
            exit_code: output.exit_code,
        }
    } else {
        Launched::Started
    }
}

/// Whether a line of the output or the error text starts with `Error:`, as `am start` says that it
/// started nothing.
pub(super) fn has_error_line(output: &CommandOutput) -> bool {
    [&output.stdout, &output.stderr]
        .into_iter()
        .flat_map(|text| text.split(|&b| b == b'\n'))
        .any(|line| line.starts_with(b"Error:"))
}

/// `text` as a part of an address: every byte other than letters, digits, `-`, `.`, `_` and `~`
/// as `%XX`.
fn encode(text: &str) -> String {
    let mut encoded = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            encoded.push(char::from(byte));
        } else {
            // Writing to a string does not fail.
            let _ = write!(encoded, "%{byte:02X}");
        }
    }
    encoded
}

/// Whether `text` is within the rule of a package, or with `dollar` of an activity.
fn is_name(text: &str, dollar: bool) -> bool {
    (1..=IDENTIFIER_MAX).contains(&text.len())
        && text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_') || (dollar && b == b'$'))
}

#[cfg(test)]
mod tests {
    use super::super::input_method::{InputKey, TvApp};
    use super::*;

    fn input(id: &str) -> Result<String, Error> {
        input_command(id, InputMethod::Passthrough)
    }

    fn output(stdout: &str, stderr: &str, exit_code: Option<u8>) -> CommandOutput {
        CommandOutput {
            stdout: stdout.into(),
            stderr: stderr.into(),
            exit_code,
            cut: false,
            separated: exit_code.is_some(),
        }
    }

    const STARTING: &str = "Starting: Intent { act=android.intent.action.VIEW dat=content://\
                            android.media.tv/passthrough/com.example.tvinput%2F.Hdmi%2FHW3 }\n";

    #[test]
    fn the_command_line_of_an_input_of_each_vendor() {
        for (id, encoded) in [
            (
                "com.sony.dtv.tvinput.external/.ExternalTvInputService/HW4",
                "com.sony.dtv.tvinput.external%2F.ExternalTvInputService%2FHW4",
            ),
            (
                "com.sony.dtv.tvinput.external/.ExternalTvInputService/HDMI34000B",
                "com.sony.dtv.tvinput.external%2F.ExternalTvInputService%2FHDMI34000B",
            ),
            (
                "com.mediatek.tvinput/.hdmi.HDMIInputService/HW5",
                "com.mediatek.tvinput%2F.hdmi.HDMIInputService%2FHW5",
            ),
            (
                "com.vt.source.external/.hdmi.HdmiTvInputService/HW3",
                "com.vt.source.external%2F.hdmi.HdmiTvInputService%2FHW3",
            ),
            (
                "com.example.7/com.example.7.app.VideoPreviewInputService",
                "com.example.7%2Fcom.example.7.app.VideoPreviewInputService",
            ),
        ] {
            assert_eq!(
                input(id),
                Ok(format!(
                    "am start -a android.intent.action.VIEW \
                     -d 'content://android.media.tv/passthrough/{encoded}'"
                ))
            );
        }
    }

    #[test]
    fn the_command_lines_with_the_tv_app() {
        let philips = InputMethod::TvApp(TvApp::Philips);
        assert_eq!(
            input_command("com.mediatek.tvinput/.hdmi.HDMIInputService/HW5", philips).as_deref(),
            Ok("am start -a android.intent.action.VIEW \
                -d 'content://android.media.tv/passthrough/\
                com.mediatek.tvinput%2F.hdmi.HDMIInputService%2FHW5' \
                -n 'org.droidtv.playtv/.PlayTvActivity' -f 0x10000000")
        );
        let sony = InputMethod::TvApp(TvApp::Sony);
        let id = "com.sony.dtv.tvinput.external/.ExternalTvInputService/HW2";
        assert_eq!(
            input_command(id, sony).as_deref(),
            Ok("am start -a android.intent.action.VIEW \
                -d 'content://android.media.tv/passthrough/\
                com.sony.dtv.tvinput.external%2F.ExternalTvInputService%2FHW2' \
                -n 'com.sony.dtv.tvx/.MainActivity' -f 0x10000000")
        );
        assert!(input_command("a/b\nHW3", philips).is_err());
    }

    #[test]
    fn the_command_line_of_a_key_needs_no_identifier() {
        for port in 1..=4 {
            let key = InputMethod::Key(InputKey::hdmi(port).expect("a key"));
            let command = format!("input keyevent KEYCODE_TV_INPUT_HDMI_{port}");
            for id in ["", "a/b\nHW3", "com.example/.Hdmi/HW3"] {
                assert_eq!(input_command(id, key).as_ref(), Ok(&command));
            }
        }
    }

    #[test]
    fn every_other_byte_of_an_identifier_is_encoded() {
        assert_eq!(encode("aZ09-._~"), "aZ09-._~");
        assert_eq!(encode("/ '\"$`%&;\\"), "%2F%20%27%22%24%60%25%26%3B%5C");
    }

    #[test]
    fn an_identifier_that_is_not_allowed_is_refused() {
        assert!(input(&"x".repeat(255)).is_ok());
        let long = "x".repeat(256);
        for id in [
            "",
            &long,
            "a/b\nHW3",
            "a/b\r",
            "a\tb",
            "a\0b",
            "a\u{7f}b",
            "a/b/Größe",
        ] {
            assert!(matches!(input(id), Err(Error::InvalidRequest(_))), "{id:?}");
        }
    }

    #[test]
    fn the_command_lines_of_an_app() {
        let tv = Category::default();
        assert_eq!(
            app_command("com.example.tv", "com.example.tv.Main$Inner", tv).as_deref(),
            Ok("am start -n 'com.example.tv/com.example.tv.Main$Inner' \
                -a android.intent.action.MAIN -c android.intent.category.LEANBACK_LAUNCHER")
        );
        assert_eq!(
            app_command("com.example_2.tv", ".Main", Category::Launcher).as_deref(),
            Ok("am start -n 'com.example_2.tv/.Main' \
                -a android.intent.action.MAIN -c android.intent.category.LAUNCHER")
        );
    }

    #[test]
    fn a_category_has_the_query_of_its_activities() {
        for category in [Category::LeanbackLauncher, Category::Launcher] {
            let command = category.activities().command;
            let asked = format!("-c {}", category.name());
            assert!(command.ends_with(&asked), "{command}");
        }
    }

    #[test]
    fn a_package_or_an_activity_that_is_not_a_name_is_refused() {
        let app = |package, activity| app_command(package, activity, Category::default());
        let longest = "x".repeat(255);
        assert!(app(&longest, &longest).is_ok());
        let long = "x".repeat(256);
        for name in [
            "",
            &long,
            "com example",
            "it's",
            "a\"b",
            "a;b",
            "a/b",
            "a-b",
            "a\nb",
            "$(id)",
            "a`b",
            "é",
        ] {
            assert!(check_package(name).is_err(), "{name:?}");
            let package = app(name, "Main");
            assert!(matches!(package, Err(Error::InvalidRequest(_))), "{name:?}");
            let activity = app("com.example.tv", name);
            assert!(
                matches!(activity, Err(Error::InvalidRequest(_))),
                "{name:?}"
            );
        }
        // Only an activity may hold it.
        assert!(app("com.example$tv", "Main").is_err());
        assert!(app("com.example.tv", "Main$1").is_ok());
    }

    #[test]
    fn an_answer_without_an_error_is_started() {
        assert_eq!(
            read_answer(&output(STARTING, "", Some(0))),
            Launched::Started
        );
        let warning = "Warning: Activity not started, its current task has been brought to the \
                       front\n";
        assert_eq!(
            read_answer(&output(STARTING, warning, Some(0))),
            Launched::Started
        );
        // `Error:` within a line is a part of a name.
        assert_eq!(
            read_answer(&output("Starting: Intent { cmp=a/.Error: }\n", "", Some(0))),
            Launched::Started
        );
    }

    #[test]
    fn an_answer_with_an_error_is_not_started() {
        let error = "Error: Activity not started, unable to resolve Intent { }\n";
        let not_started = |exit_code| Launched::NotStarted { exit_code };
        // On the error text or on the output, whatever the exit code.
        assert_eq!(
            read_answer(&output(STARTING, error, Some(1))),
            not_started(Some(1))
        );
        assert_eq!(
            read_answer(&output(STARTING, error, Some(0))),
            not_started(Some(0))
        );
        assert_eq!(
            read_answer(&output(&format!("{STARTING}{error}"), "", Some(0))),
            not_started(Some(0))
        );
        // The exit code alone.
        assert_eq!(
            read_answer(&output(STARTING, "", Some(255))),
            not_started(Some(255))
        );
    }

    #[test]
    fn without_shell_v2_only_the_lines_decide() {
        let started = format!("{STARTING}Warning: brought to the front\n").replace('\n', "\r\n");
        assert_eq!(read_answer(&output(&started, "", None)), Launched::Started);
        let error =
            format!("{STARTING}Error type 3\nError: Activity class {{a/b}} does not exist.\n")
                .replace('\n', "\r\n");
        assert_eq!(
            read_answer(&output(&error, "", None)),
            Launched::NotStarted { exit_code: None }
        );
    }

    #[test]
    fn with_shell_v2_an_answer_without_its_exit_code_is_not_started() {
        let mut ended = output(STARTING, "", Some(0));
        ended.exit_code = None;
        assert_eq!(
            read_answer(&ended),
            Launched::NotStarted { exit_code: None }
        );
    }
}
