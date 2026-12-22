//! `adb input` and `adb launch`: shows an input or opens an app with the command of `adb-client`,
//! and asks the TV 2 seconds later what it shows (design D7 and D19 of the change adb-helper).
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.
//!
//! The command and its reading are those of `launch::show_input` and `launch::open_app`. The
//! probe runs the command itself, because the TV's own answer is what a report needs and those
//! functions do not return it.

use std::io::Write;
use std::time::Duration;

use adb_client::core::launch::{app_command, check_package, input_command, read_answer};
use adb_client::launch::{Category, InputMethod, LAUNCH_TIME, Launched, find_activity};
use adb_client::{CommandLimits, Requests, query};
use clap::ValueEnum;
use tokio::time::Instant;

use super::query::{connection_ended, query_failed, shown, timed};
use super::{Files, Tv, connect, failed, header, notes, write_block};
use crate::Error;

/// How long after its answer the TV is asked what it shows.
const SETTLE: Duration = Duration::from_secs(2);

/// How an input is shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub(crate) enum Method {
    /// View the input's address in Android's TV input framework.
    Passthrough,
}

impl From<Method> for InputMethod {
    fn from(method: Method) -> Self {
        match method {
            Method::Passthrough => Self::Passthrough,
        }
    }
}

/// Runs `command` and prints it, the TV's answer and the time. `hint` says what to do when the
/// TV started nothing, which is an error.
async fn start(
    requests: &Requests,
    command: &str,
    hint: &str,
    tv: &Tv,
    files: &Files,
    out: &mut impl Write,
) -> Result<(), Error> {
    let limits = CommandLimits {
        time: LAUNCH_TIME,
        ..CommandLimits::default()
    };
    say!(out, "$ {command}");
    let started = Instant::now();
    let result = requests.shell(command, limits).await;
    let took = started.elapsed().as_millis();
    let output = result.map_err(|e| failed(tv, files, &e))?;
    write_block(out, &output.stdout);
    write_block(out, &output.stderr);
    say!(out, "---");
    notes(out, &output, limits);
    let exit = output.exit_code.map_or_else(
        || "no exit code".to_owned(),
        |code| format!("exit code {code}"),
    );
    match read_answer(&output) {
        Launched::Started => {
            say!(out, "the TV took the command after {took} ms ({exit})");
            Ok(())
        }
        // Also an answer a later version of the client tells apart.
        _ => Err(Error::Adb(format!(
            "the TV started nothing ({exit}, after {took} ms); its answer is above. {hint} (kind \
             NotStarted)"
        ))),
    }
}

/// `adb input`.
pub(crate) async fn input(
    tv: &Tv,
    id: &str,
    method: Method,
    files: &Files,
    out: &mut impl Write,
) -> Result<(), Error> {
    header(out, "input", tv);
    // Refused before the TV is connected to.
    let command = input_command(id, method.into()).map_err(|e| failed(tv, files, &e))?;
    let client = connect(tv, files, out).await?;
    let requests = client.requests();
    let result = async {
        let hint = format!(
            "Check the identifier with `{}`. If it is right, this TV needs another command to show \
             an input: report the TV's model with this output",
            tv.command("inputs", files)
        );
        start(&requests, &command, &hint, tv, files, out).await?;
        tokio::time::sleep(SETTLE).await;
        let after = SETTLE.as_secs();
        match query::inputs(&requests).await {
            Ok(inputs) => {
                let verdict = match &inputs.shown {
                    Some(shown) if shown == id => "the input you asked for",
                    Some(_) => "NOT the input you asked for",
                    None => "look at the TV, and report whether it shows the input",
                };
                say!(
                    out,
                    "after {after} s the TV shows: {}: {verdict}",
                    shown(&inputs)
                );
                Ok(())
            }
            Err(error) => unknown(&error, tv, files, out),
        }
    }
    .await;
    client.close().await;
    result
}

/// `adb launch`.
pub(crate) async fn launch(
    tv: &Tv,
    package: &str,
    activity: Option<&str>,
    launcher: bool,
    files: &Files,
    out: &mut impl Write,
) -> Result<(), Error> {
    header(out, "launch", tv);
    let category = if launcher {
        Category::Launcher
    } else {
        Category::LeanbackLauncher
    };
    // Refused before the TV is connected to.
    let allowed = match activity {
        Some(activity) => app_command(package, activity, category).map(drop),
        None => check_package(package),
    };
    allowed.map_err(|e| failed(tv, files, &e))?;
    let client = connect(tv, files, out).await?;
    let requests = client.requests();
    let result = async {
        let hint = format!(
            "Check the package and activity with `{}`; for an app that is not in the TV's launcher \
             try --launcher",
            tv.command("apps", files)
        );
        let found;
        let activity = match activity {
            Some(activity) => activity,
            None => {
                let query = find_activity(&requests, package, category);
                let Some(component) = timed("the app's activity", query, out)
                    .await
                    .map_err(|e| query_failed(tv, files, &e))?
                else {
                    let whose = if launcher { "a phone's" } else { "the TV's" };
                    return Err(Error::Adb(format!(
                        "{package} has no activity for {whose} launcher, or is not installed; \
                         nothing was started. {hint} (kind NoActivity)"
                    )));
                };
                found = component;
                found.activity()
            }
        };
        let command =
            app_command(package, activity, category).map_err(|e| failed(tv, files, &e))?;
        start(&requests, &command, &hint, tv, files, out).await?;
        tokio::time::sleep(SETTLE).await;
        let after = SETTLE.as_secs();
        match query::foreground(&requests).await {
            Ok(front) => {
                let (name, verdict) = match &front.activity {
                    Some(front) if front.package() == package => {
                        (front.to_string(), "the app you asked for")
                    }
                    Some(front) => (front.to_string(), "NOT the app you asked for"),
                    None => ("no activity told".to_owned(), "look at the TV"),
                };
                let standby = if front.wakefulness.in_use() {
                    ""
                } else {
                    "; the TV says that it is not in use"
                };
                say!(out, "after {after} s in front: {name}: {verdict}{standby}");
                Ok(())
            }
            Err(error) => unknown(&error, tv, files, out),
        }
    }
    .await;
    client.close().await;
    result
}

/// The TV took the command, and does not tell what it shows: said, and no error, unless the
/// connection ended.
fn unknown(
    error: &query::QueryError,
    tv: &Tv,
    files: &Files,
    out: &mut impl Write,
) -> Result<(), Error> {
    let error_line = query_failed(tv, files, error);
    if connection_ended(error) {
        return Err(error_line);
    }
    say!(
        out,
        "what the TV shows now is not known, look at the TV: {error_line}"
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use adb_client::core::query::{
        apps::PHONE_QUERY, apps::QUERY as APPS, foreground::QUERY as FOREGROUND,
        inputs::QUERY as INPUTS,
    };
    use fake_tv::adb::{AdbConfig, Script};

    use super::*;
    use crate::adb::tests::{Setup, assert_lines, fixture, text, within};

    /// The input the TV of the fixture shows.
    const SHOWN: &str = "com.sony.dtv.tvinput.external/.ExternalTvInputService/HW4";

    async fn input_of(setup: &Setup, id: &str) -> (Result<(), String>, String) {
        let mut out = Vec::new();
        let run = input(&setup.tv, id, Method::Passthrough, &setup.files, &mut out);
        let result = within(run).await.map_err(|e| e.to_string());
        (result, text(out))
    }

    #[tokio::test]
    async fn input_prints_the_command_the_answer_and_the_input_shown_after_it() {
        let command = "am start -a android.intent.action.VIEW -d 'content://android.media.tv/\
                       passthrough/com.sony.dtv.tvinput.external%2F.ExternalTvInputService%2FHW4'";
        let setup = Setup::with(AdbConfig {
            commands: vec![
                (
                    command.to_owned(),
                    Script::output("Starting: Intent { act=android.intent.action.VIEW }\n"),
                ),
                (
                    INPUTS.command.to_owned(),
                    Script::output(fixture!("inputs-sony-input")),
                ),
            ],
            ..AdbConfig::default()
        })
        .await;
        let started = Instant::now();
        let (result, printed) = input_of(&setup, SHOWN).await;
        result.expect("shown");
        assert!(started.elapsed() >= SETTLE);
        assert_lines(
            &printed,
            &[
                "— ADB input for 127.0.0.1",
                &format!(
                    "$ {command}\nStarting: Intent {{ act=android.intent.action.VIEW }}\n---\n"
                ),
                "the TV took the command after ",
                " ms (exit code 0)",
                &format!("after 2 s the TV shows: HDMI 3 ({SHOWN}): the input you asked for"),
            ],
        );

        // The TV stays at an app, or does not tell.
        for (output, line) in [
            (
                fixture!("inputs-sony-app"),
                "look at the TV, and report whether it shows the input",
            ),
            ("another form\n", "what the TV shows now is not known"),
        ] {
            setup
                .adb
                .set_command(INPUTS.command, Script::output(output));
            let (result, printed) = input_of(&setup, SHOWN).await;
            result.expect("the TV took the command");
            assert_lines(&printed, &[line]);
        }
    }

    #[tokio::test]
    async fn input_the_tv_does_not_start_is_an_error_with_its_answer() {
        let setup = Setup::new().await;
        let id = "com.example.1/.Hdmi/HW9";
        let command = input_command(id, InputMethod::Passthrough).expect("a command");
        let answer = "Error: Activity not started, unable to resolve Intent\n";
        setup.adb.set_command(
            &command,
            Script::answer("Starting: Intent { }\n", answer, 1),
        );
        let (result, printed) = input_of(&setup, id).await;
        let error = result.expect_err("not started");
        assert_lines(&printed, &["$ am start ", "Starting: Intent { }\n", answer]);
        assert!(!printed.contains("the TV shows"), "{printed}");
        assert_lines(
            &error,
            &[
                "the TV started nothing (exit code 1, after ",
                "Check the identifier with `atv-probe adb inputs 127.0.0.1 --port ",
                "(kind NotStarted)",
            ],
        );
        // Nothing more was asked.
        assert_eq!(setup.adb.record().streams.len(), 1);
    }

    #[tokio::test]
    async fn an_identifier_or_a_package_that_is_none_is_refused_before_the_connection() {
        let setup = Setup::new().await;
        let (result, _) = input_of(&setup, "a\nb").await;
        let error = result.expect_err("refused");
        assert!(
            error.ends_with("nothing was sent (kind RefusedLocally)"),
            "{error}"
        );
        let mut out = Vec::new();
        let launched = launch(
            &setup.tv,
            "com.example; reboot",
            None,
            false,
            &setup.files,
            &mut out,
        );
        let error = within(launched).await.expect_err("refused").to_string();
        assert!(
            error.ends_with("nothing was sent (kind RefusedLocally)"),
            "{error}"
        );
        assert_eq!(setup.adb.record().connections, 0);
    }

    #[tokio::test]
    async fn launch_prints_the_command_the_answer_and_the_app_in_front_after_it() {
        let setup = Setup::new().await;
        let started = Script::output("Starting: Intent { }\n");
        // The activity the TV's launcher has for the package.
        let package = "am start -n 'com.example.1/com.example.1.app.activity.ShellActivity' -a \
                       android.intent.action.MAIN -c android.intent.category.LEANBACK_LAUNCHER";
        setup
            .adb
            .set_command(APPS.command, Script::output(fixture!("apps-onn")));
        let activity = "am start -n 'com.example.1/com.example.1.Main$Tv' -a \
                        android.intent.action.MAIN -c android.intent.category.LAUNCHER";
        setup.adb.set_command(package, started.clone());
        setup.adb.set_command(activity, started);
        for (activity, launcher, command, front, line) in [
            (
                None,
                false,
                package,
                fixture!("foreground-onn-app"),
                ": the app you asked for\n",
            ),
            (
                Some("com.example.1.Main$Tv"),
                true,
                activity,
                fixture!("foreground-shield-home"),
                ": NOT the app you asked for\n",
            ),
        ] {
            setup
                .adb
                .set_command(FOREGROUND.command, Script::output(front));
            let mut out = Vec::new();
            within(launch(
                &setup.tv,
                "com.example.1",
                activity,
                launcher,
                &setup.files,
                &mut out,
            ))
            .await
            .expect("started");
            assert_lines(
                &text(out),
                &[
                    &format!("$ {command}\nStarting: "),
                    "the TV took the command after ",
                    "after 2 s in front: com.",
                    line,
                ],
            );
        }
    }

    #[tokio::test]
    async fn launch_the_tv_does_not_start_is_an_error() {
        // A TV without `shell_v2`: only the line decides.
        let setup = Setup::with(AdbConfig::default().without_shell_v2()).await;
        let activity = "com.example.9.Main";
        let command = app_command("com.example.9", activity, Category::LeanbackLauncher);
        setup.adb.set_command(
            &command.expect("a command"),
            Script::output("Error: Activity not started, unable to resolve Intent\n"),
        );
        let mut out = Vec::new();
        let run = launch(
            &setup.tv,
            "com.example.9",
            Some(activity),
            false,
            &setup.files,
            &mut out,
        );
        let error = within(run).await.expect_err("not started").to_string();
        assert_lines(
            &error,
            &[
                "the TV started nothing (no exit code, after ",
                "try --launcher (kind NotStarted)",
            ],
        );
        assert_lines(&text(out), &["Error: Activity not started", "no shell_v2"]);
    }

    #[tokio::test]
    async fn launch_of_a_package_without_an_activity_starts_nothing() {
        let setup = Setup::new().await;
        for (query, launcher, whose) in
            [(APPS, false, "the TV's"), (PHONE_QUERY, true, "a phone's")]
        {
            let list = Script::output(fixture!("apps-onn"));
            setup.adb.set_command(query.command, list);
            let mut out = Vec::new();
            let run = launch(
                &setup.tv,
                "com.example.9",
                None,
                launcher,
                &setup.files,
                &mut out,
            );
            let error = within(run).await.expect_err("no activity").to_string();
            assert_lines(
                &error,
                &[
                    &format!("com.example.9 has no activity for {whose} launcher"),
                    "(kind NoActivity)",
                ],
            );
            assert_lines(
                &text(out),
                &["asked the TV's shell for the app's activity: "],
            );
        }
        let commands: Vec<_> = setup.adb.record().streams;
        assert!(commands.iter().all(|s| !s.command.starts_with("am start")));
    }
}
