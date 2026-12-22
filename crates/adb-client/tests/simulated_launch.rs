//! Showing an input and opening an app against the simulated ADB device of `fake-tv` (task 2.3
//! of the change adb-helper), with the answers `am start` gives. Each module is a requirement of
//! the spec delta `adb-device-info`, each test in it a scenario; a few add what the requirement
//! says beyond its scenarios.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use std::time::Duration;

use adb_client::core::query::apps;
use adb_client::launch::{Category, InputMethod, LAUNCH_TIME, Launched, open_app, show_input};
use adb_client::query::QueryError;
use adb_client::{Client, CommandLimits, Error, ErrorKind, Key, Options, Requests};
use fake_tv::adb::{AdbConfig, Script, SimulatedAdb};

/// The test key; see `tests/data/README.md`.
const KEY: &str = include_str!("data/rsa-2048-test-key.pem");
/// More than every time a test skips, so a test that hangs fails instead.
const TEST_LIMIT: Duration = Duration::from_secs(120);

const INPUT: &str = "com.example.tvinput/.hdmi.HdmiInputService/HW3";
const SHOW_INPUT: &str = "am start -a android.intent.action.VIEW -d \
    'content://android.media.tv/passthrough/com.example.tvinput%2F.hdmi.HdmiInputService%2FHW3'";
const OPEN_ACTIVITY: &str = "am start -n 'com.example.tv/com.example.tv.MainActivity' \
    -a android.intent.action.MAIN -c android.intent.category.LEANBACK_LAUNCHER";
/// What the TV's launcher offers: the app is neither the first nor alone in its name.
const ACTIVITIES: &str = "4 activities found:
  Activity #0:
    priority=0 preferredOrder=0 match=0x108000 specificIndex=-1 isDefault=false
    com.example.tv.other/.Main
  Activity #1:
    priority=0 preferredOrder=0 match=0x108000 specificIndex=-1 isDefault=false
    com.example.tv/.MainActivity
  Activity #2:
    priority=0 preferredOrder=0 match=0x108000 specificIndex=-1 isDefault=false
    com.example.tv/.SecondActivity
  Activity #3:
    priority=0 preferredOrder=0 match=0x108000 specificIndex=-1 isDefault=true
    com.example.music/.Main
";

const STARTING: &str = "Starting: Intent { act=android.intent.action.VIEW \
    dat=content://android.media.tv/passthrough/... }\n";
const WARNING: &str =
    "Warning: Activity not started, its current task has been brought to the front\n";
const ERROR: &str = "Error: Activity not started, unable to resolve Intent { ... }\n";

/// The future's output, or the failure of a test that hangs.
async fn within<T>(future: impl Future<Output = T>) -> T {
    tokio::time::timeout(TEST_LIMIT, future)
        .await
        .expect("done in time")
}

/// A simulated TV with one command, and a connection to it. The client is kept with it: dropping
/// it ends the connection.
async fn tv(config: AdbConfig, command: &str, script: Script) -> (SimulatedAdb, Client, Requests) {
    let adb = SimulatedAdb::start(config).await;
    adb.set_command(command, script);
    let options = Options::new(Key::from_pem(KEY).expect("the test key"));
    let client = within(Client::connect(adb.address(), adb.port(), options))
        .await
        .expect("connects");
    let requests = client.requests();
    (adb, client, requests)
}

/// The commands the TV was given.
fn commands(adb: &SimulatedAdb) -> Vec<String> {
    let streams = adb.record().streams;
    streams.into_iter().map(|stream| stream.command).collect()
}

/// The connection still works: a short command runs.
async fn assert_open(requests: &Requests) {
    let output = within(requests.shell("echo hello", CommandLimits::default()))
        .await
        .expect("an output");
    assert_eq!(output.stdout, b"hello\n");
}

/// Requirement: An input is shown by its identifier.
mod an_input_is_shown_by_its_identifier {
    use super::*;

    async fn show(requests: &Requests) -> Result<Launched, Error> {
        within(show_input(requests, INPUT, InputMethod::Passthrough)).await
    }

    #[tokio::test]
    async fn an_hdmi_input() {
        let script = Script::output(STARTING);
        let (adb, _client, requests) = tv(AdbConfig::default(), SHOW_INPUT, script).await;
        assert_eq!(show(&requests).await, Ok(Launched::Started));
        assert_eq!(commands(&adb), [SHOW_INPUT]);
    }

    /// The input was shown before: the TV brings it to the front.
    #[tokio::test]
    async fn a_warning_is_a_success() {
        let script = Script::answer(STARTING, WARNING, 0);
        let (_adb, _client, requests) = tv(AdbConfig::default(), SHOW_INPUT, script).await;
        assert_eq!(show(&requests).await, Ok(Launched::Started));
    }

    #[tokio::test]
    async fn the_tv_reports_an_error() {
        let script = Script::answer(STARTING, ERROR, 1);
        let (_adb, _client, requests) = tv(AdbConfig::default(), SHOW_INPUT, script).await;
        let exit_code = Some(1);
        assert_eq!(
            show(&requests).await,
            Ok(Launched::NotStarted { exit_code })
        );
        assert_open(&requests).await;
    }

    /// Without `shell_v2` the error is a line of the output, and there is no exit code.
    #[tokio::test]
    async fn on_a_tv_without_shell_v2() {
        let config = || AdbConfig::default().without_shell_v2();
        let started = Script::answer(STARTING, WARNING, 0);
        let (_adb, _client, requests) = tv(config(), SHOW_INPUT, started).await;
        assert_eq!(show(&requests).await, Ok(Launched::Started));

        let failed = Script::answer(STARTING, ERROR, 1);
        let (_adb, _client, requests) = tv(config(), SHOW_INPUT, failed).await;
        let exit_code = None;
        assert_eq!(
            show(&requests).await,
            Ok(Launched::NotStarted { exit_code })
        );
    }

    #[tokio::test]
    async fn an_identifier_that_is_not_allowed() {
        let script = Script::output(STARTING);
        let (adb, _client, requests) = tv(AdbConfig::default(), SHOW_INPUT, script).await;
        let long = "x".repeat(256);
        for id in ["com.example.tvinput/.Hdmi/HW3\nreboot", "", &long, "é"] {
            let result = within(show_input(&requests, id, InputMethod::Passthrough)).await;
            assert!(matches!(result, Err(Error::InvalidRequest(_))), "{id:?}");
        }
        assert_open(&requests).await;
        // Nothing but the command of the check above was sent.
        assert_eq!(commands(&adb), ["echo hello"]);
    }

    #[tokio::test]
    async fn no_answer_in_10_seconds() {
        let (adb, _client, requests) = tv(AdbConfig::default(), SHOW_INPUT, Script::Endless).await;
        let asked = requests.clone();
        let result = tokio::spawn(async move { show(&asked).await });
        within(adb.wait_for(|record| record.stream_of(SHOW_INPUT).is_some())).await;
        tokio::time::pause();
        tokio::time::advance(LAUNCH_TIME).await;
        tokio::time::resume();
        let error = within(result).await.expect("runs").expect_err("no answer");
        assert_eq!(error.kind(), ErrorKind::NoAnswer);
        assert_open(&requests).await;
    }
}

/// Requirement: An app is opened by its package.
mod an_app_is_opened_by_its_package {
    use super::*;

    #[tokio::test]
    async fn package_and_activity() {
        let script = Script::output(STARTING);
        let (adb, _client, requests) = tv(AdbConfig::default(), OPEN_ACTIVITY, script).await;
        let activity = Some("com.example.tv.MainActivity");
        let result = open_app(
            &requests,
            "com.example.tv",
            activity,
            Category::LeanbackLauncher,
        );
        assert_eq!(within(result).await, Ok(Launched::Started));
        assert_eq!(commands(&adb), [OPEN_ACTIVITY]);
    }

    async fn open(requests: &Requests, category: Category) -> Result<Launched, QueryError> {
        within(open_app(requests, "com.example.tv", None, category)).await
    }

    /// The TV is asked for the activity: `am start` with a package alone does not find one
    /// without the category `DEFAULT` (seen on an onn 4K Pro).
    #[tokio::test]
    async fn the_package_alone() {
        let script = Script::output(STARTING);
        let (adb, _client, requests) = tv(AdbConfig::default(), OPEN_ACTIVITY, script).await;
        adb.set_command(apps::QUERY.command, Script::output(ACTIVITIES));
        let result = open(&requests, Category::LeanbackLauncher).await;
        assert_eq!(result, Ok(Launched::Started));
        assert_eq!(commands(&adb), [apps::QUERY.command, OPEN_ACTIVITY]);
    }

    #[tokio::test]
    async fn an_app_of_a_phones_launcher() {
        let command = OPEN_ACTIVITY.replace("LEANBACK_LAUNCHER", "LAUNCHER");
        let script = Script::output(STARTING);
        let (adb, _client, requests) = tv(AdbConfig::default(), &command, script).await;
        adb.set_command(apps::PHONE_QUERY.command, Script::output(ACTIVITIES));
        let result = open(&requests, Category::Launcher).await;
        assert_eq!(result, Ok(Launched::Started));
        assert_eq!(commands(&adb), [apps::PHONE_QUERY.command, &command]);
    }

    /// An app without an activity for a TV, or one that is not installed.
    #[tokio::test]
    async fn a_package_without_an_activity_for_the_launcher() {
        for output in [
            "No activities found\n",
            "1 activities found:\n  Activity #0:\n    com.example.tv.other/.Main\n",
        ] {
            let query = apps::QUERY.command;
            let script = Script::output(output);
            let (adb, _client, requests) = tv(AdbConfig::default(), query, script).await;
            let result = open(&requests, Category::LeanbackLauncher).await;
            assert_eq!(result, Ok(Launched::NoActivity));
            assert_eq!(commands(&adb), [query]);
            assert_open(&requests).await;
        }
    }

    #[tokio::test]
    async fn a_list_that_is_not_recognised_starts_nothing() {
        let query = apps::QUERY.command;
        let script = Script::output("Something else\n");
        let (adb, _client, requests) = tv(AdbConfig::default(), query, script).await;
        let result = open(&requests, Category::LeanbackLauncher).await;
        assert_eq!(result, Err(QueryError::Unrecognised { query: "apps" }));
        assert_eq!(commands(&adb), [query]);
        assert_open(&requests).await;
    }

    #[tokio::test]
    async fn the_tv_reports_an_error() {
        let script = Script::answer(STARTING, ERROR, 1);
        let (adb, _client, requests) = tv(AdbConfig::default(), OPEN_ACTIVITY, script).await;
        adb.set_command(apps::QUERY.command, Script::output(ACTIVITIES));
        let exit_code = Some(1);
        assert_eq!(
            open(&requests, Category::LeanbackLauncher).await,
            Ok(Launched::NotStarted { exit_code })
        );
        assert_open(&requests).await;
    }

    #[tokio::test]
    async fn a_package_that_is_not_a_name() {
        let script = Script::output(STARTING);
        let (adb, _client, requests) = tv(AdbConfig::default(), OPEN_ACTIVITY, script).await;
        let open = |package, activity| open_app(&requests, package, activity, Category::Launcher);
        let refused =
            |result: &_| matches!(result, Err(QueryError::Client(Error::InvalidRequest(_))));
        for name in ["com.example tv", "com.example'tv", "com.example\"tv", ""] {
            let result = within(open(name, None)).await;
            assert!(refused(&result), "{name:?}");
            let result = within(open("com.example.tv", Some(name))).await;
            assert!(refused(&result), "{name:?}");
        }
        assert_open(&requests).await;
        assert_eq!(commands(&adb), ["echo hello"]);
    }
}
