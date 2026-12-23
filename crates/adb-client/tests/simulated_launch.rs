//! Showing an input and opening an app against the simulated ADB device of `fake-tv` (task 2.3
//! of the change adb-helper), with the answers `am start` gives. Each module is a requirement of
//! the spec delta `adb-device-info`, each test in it a scenario; a few add what the requirement
//! says beyond its scenarios.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use std::time::Duration;

use adb_client::core::query::apps;
use adb_client::launch::{
    Category, InputKey, InputMethod, InputShown, LAUNCH_TIME, Launched, TvApp, input_methods,
    open_app, show_input, show_input_by,
};
use adb_client::query::{Product, QueryError};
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

/// Requirements: An input is shown the way its TV needs; the next way is tried only when nothing
/// was started; an input can be shown with the TV's own TV app or by the key of its port.
mod an_input_is_shown_the_way_its_tv_needs {
    use super::*;

    const PHILIPS_APP: &str = " -n 'org.droidtv.playtv/.PlayTvActivity' -f 0x10000000";
    const SONY_APP: &str = " -n 'com.sony.dtv.tvx/.MainActivity' -f 0x10000000";
    const KEY_3: &str = "input keyevent KEYCODE_TV_INPUT_HDMI_3";
    const NO_ACTIVITY: &str = "Error type 3\nError: Activity class {org.droidtv.playtv/\
        org.droidtv.playtv.PlayTvActivity} does not exist.\n";

    fn philips() -> Product {
        Product::new("TPV", "2021/22 Philips UHD Android TV")
    }

    fn sony() -> Product {
        Product::new("Sony", "BRAVIA 4K VH2")
    }

    async fn show(
        requests: &Requests,
        product: &Product,
        port: Option<u8>,
    ) -> Result<InputShown, Error> {
        let methods = input_methods(product, port);
        within(show_input_by(requests, INPUT, &methods)).await
    }

    /// The method that was used and what the TV did, of a result that is one.
    fn of(shown: Result<InputShown, Error>) -> (InputMethod, Launched) {
        let shown = shown.expect("a result");
        (shown.method, shown.launched)
    }

    #[tokio::test]
    async fn a_philips_tv() {
        let command = format!("{SHOW_INPUT}{PHILIPS_APP}");
        let script = Script::output(STARTING);
        let (adb, _client, requests) = tv(AdbConfig::default(), &command, script).await;
        let shown = of(show(&requests, &philips(), Some(3)).await);
        assert_eq!(
            shown,
            (InputMethod::TvApp(TvApp::Philips), Launched::Started)
        );
        assert_eq!(commands(&adb), [command]);
    }

    /// With and without `shell_v2`, where the line alone tells it.
    #[tokio::test]
    async fn a_tv_without_the_activity_gets_the_address_alone() {
        let command = format!("{SHOW_INPUT}{PHILIPS_APP}");
        for config in [
            AdbConfig::default(),
            AdbConfig::default().without_shell_v2(),
        ] {
            let script = Script::answer(STARTING, NO_ACTIVITY, 1);
            let (adb, _client, requests) = tv(config, &command, script).await;
            adb.set_command(SHOW_INPUT, Script::output(STARTING));
            let shown = of(show(&requests, &philips(), Some(3)).await);
            assert_eq!(shown, (InputMethod::Passthrough, Launched::Started));
            assert_eq!(commands(&adb), [command.as_str(), SHOW_INPUT]);
        }
    }

    #[tokio::test]
    async fn no_method_of_the_tv_starts_anything() {
        let command = format!("{SHOW_INPUT}{SONY_APP}");
        let script = Script::answer(STARTING, ERROR, 1);
        let (adb, _client, requests) = tv(AdbConfig::default(), &command, script).await;
        adb.set_command(SHOW_INPUT, Script::answer(STARTING, ERROR, 2));
        // An input without a key.
        let shown = of(show(&requests, &sony(), None).await);
        let exit_code = Some(2);
        assert_eq!(
            shown,
            (InputMethod::Passthrough, Launched::NotStarted { exit_code })
        );
        assert_eq!(commands(&adb), [command.as_str(), SHOW_INPUT]);
        assert_open(&requests).await;
    }

    #[tokio::test]
    async fn a_sony_tv() {
        let command = format!("{SHOW_INPUT}{SONY_APP}");
        let script = Script::output(STARTING);
        let (adb, _client, requests) = tv(AdbConfig::default(), &command, script).await;
        let shown = of(show(&requests, &sony(), Some(3)).await);
        assert_eq!(shown, (InputMethod::TvApp(TvApp::Sony), Launched::Started));
        assert_eq!(commands(&adb), [command]);
    }

    #[tokio::test]
    async fn a_sony_tv_without_the_activity_gets_the_key() {
        let command = format!("{SHOW_INPUT}{SONY_APP}");
        let key = InputMethod::Key(InputKey::hdmi(3).expect("a key"));
        // Whatever the TV answers, nothing follows a key.
        for (script, launched) in [
            (Script::output(""), Launched::Started),
            (
                Script::answer("", "Error: no\n", 1),
                Launched::NotStarted { exit_code: Some(1) },
            ),
        ] {
            let missing = Script::answer(STARTING, NO_ACTIVITY, 1);
            let (adb, _client, requests) = tv(AdbConfig::default(), &command, missing).await;
            adb.set_command(KEY_3, script);
            let shown = of(show(&requests, &sony(), Some(3)).await);
            assert_eq!(shown, (key, launched));
            assert_eq!(commands(&adb), [command.as_str(), KEY_3]);
        }
    }

    #[tokio::test]
    async fn another_tv_gets_the_address_alone() {
        let script = Script::answer(STARTING, ERROR, 1);
        let (adb, _client, requests) = tv(AdbConfig::default(), SHOW_INPUT, script).await;
        let other = Product::new("Hisense", "Smart TV");
        let (method, launched) = of(show(&requests, &other, Some(3)).await);
        assert_eq!(method, InputMethod::Passthrough);
        assert_eq!(launched, Launched::NotStarted { exit_code: Some(1) });
        assert_eq!(commands(&adb), [SHOW_INPUT]);
    }

    /// The TV may have shown the input.
    #[tokio::test]
    async fn no_answer_or_a_lost_connection_is_not_followed_by_the_next_method() {
        let command = format!("{SHOW_INPUT}{PHILIPS_APP}");
        for lost in [false, true] {
            let config = AdbConfig::default();
            let (adb, _client, requests) = tv(config, &command, Script::Endless).await;
            adb.set_command(SHOW_INPUT, Script::output(STARTING));
            let asked = requests.clone();
            let result = tokio::spawn(async move { show(&asked, &philips(), Some(3)).await });
            within(adb.wait_for(|record| record.stream_of(&command).is_some())).await;
            if lost {
                adb.close_connections();
            } else {
                tokio::time::pause();
                tokio::time::advance(LAUNCH_TIME).await;
                tokio::time::resume();
            }
            let error = within(result).await.expect("runs").expect_err("no result");
            let kind = if lost {
                ErrorKind::Lost
            } else {
                ErrorKind::NoAnswer
            };
            assert_eq!(error.kind(), kind);
            assert_eq!(commands(&adb), [command.as_str()]);
        }
    }

    #[tokio::test]
    async fn a_refused_identifier_or_no_method_sends_nothing() {
        let script = Script::output("");
        let (adb, _client, requests) = tv(AdbConfig::default(), KEY_3, script).await;
        // The key would need no identifier, but the other methods do.
        let methods = input_methods(&sony(), Some(3));
        let refused = within(show_input_by(&requests, "a\nb", &methods)).await;
        assert!(matches!(refused, Err(Error::InvalidRequest(_))));
        let refused = within(show_input_by(&requests, INPUT, &[])).await;
        assert!(matches!(refused, Err(Error::InvalidRequest(_))));
        assert_open(&requests).await;
        assert_eq!(commands(&adb), ["echo hello"]);
        // The key alone.
        let key = InputMethod::Key(InputKey::hdmi(3).expect("a key"));
        let result = within(show_input(&requests, "", key)).await;
        assert_eq!(result, Ok(Launched::Started));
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
