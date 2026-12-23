//! The helper's client against the simulated ADB device of `fake-tv` (task 4.5 of the change
//! adb-helper, design D15, D16), with what the device's scripts can do today: a command that
//! writes the greeting and further lines at set times, one that exits before its greeting, and
//! one that never writes.
//!
//! The scripts do not read what the client writes, so a request is "answered" by a line the
//! script writes a moment after the greeting, with the number the client gives its first request.
//! What needs a helper that answers what it is asked (lists, images, a watch that is changed, a
//! request whose place is free again) is the end-to-end test of task 5.3 with the simulated
//! helper.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use std::time::Duration;

use adb_client::core::file;
use adb_client::core::helper::install::{
    DEX, DIRECTORY, FILE_MODE, check_command, cleanup_command, path, remove_command, start_command,
};
use adb_client::helper::{
    ANSWER_TIME, CLOSE_TIME, Capability, EVENT_QUEUE, EXIT_ERROR, EXIT_NO_CONTEXT,
    EXIT_SYSTEM_GONE, Ended, Event, Events, GREETING_TIME, Helper, HelperError, HelperErrorKind,
    HelperOptions, Missing, PING_AFTER, REQUESTS_MAX, RemoveError, RequestError, SessionId,
    Unavailable, Violation, remove,
};
use adb_client::{Client, CommandLimits, Error, ErrorKind, Key, Options, Requests};
use fake_tv::adb::{AdbConfig, ClosedBy, Script, SimulatedAdb, StreamRecord};

/// The test key; see `tests/data/README.md`.
const KEY: &str = include_str!("data/rsa-2048-test-key.pem");
/// More than every time a test skips, so a test that hangs fails instead.
const TEST_LIMIT: Duration = Duration::from_secs(120);
/// Longer than a test runs.
const NEVER: Duration = Duration::from_secs(24 * 3600);
/// The time between the lines of a script that "answers": long enough for the client to write
/// its request before the answer comes.
const PAUSE: Duration = Duration::from_millis(250);

const GREETING: &str = "- hello v=1 helper=0.1.0 sdk=34 \
    caps=apps,images,inputs,foreground,media,artwork nocaps=\n";
const WITHOUT_MEDIA: &str = "- hello v=1 helper=0.1.0 sdk=30 caps=apps,images,inputs,foreground \
    nocaps=media:no-permission,artwork:no-permission\n";
const FOREGROUND: &str =
    "- foreground package=com.example.tv activity=com.example.tv.Main interactive=1\n";
const MEDIA: &str = "- media id=2 rank=0 package=com.example.music state=3 position=1000 \
    updated=5000 now=6000 speed=1 title=A%20Title\n";
const NO_CONTEXT: &str =
    "uc-adb-helper: no context as the shell user: java.lang.SecurityException\n";
const SYSTEM_GONE: &str = "uc-adb-helper: the system process of Android is gone: \
    java.lang.RuntimeException: android.os.DeadSystemException\n";
/// What `app_process` may say of a file that is not the helper's dex.
const NOT_A_DEX: &str = "Error: java.lang.ClassNotFoundException: Main\n";

/// The future's output, or the failure of a test that hangs.
async fn within<T>(future: impl Future<Output = T>) -> T {
    tokio::time::timeout(TEST_LIMIT, future)
        .await
        .expect("done in time")
}

/// Lets `time` pass at once, in steps the connection's own round trips keep up with: after 25 s
/// of silence a connection counts as lost, and its sign of life goes over a real socket to the
/// simulated TV and back, which takes real time. Each step of 4 s is therefore followed by 50 ms
/// of real time: a round trip has 6 steps, 300 ms, also on a machine that runs many tests at
/// once. (It was 20 ms; the review of the change found the margin small.)
async fn skip(time: Duration) {
    const STEP: Duration = Duration::from_secs(4);
    const REAL: Duration = Duration::from_millis(50);
    let mut left = time;
    while !left.is_zero() {
        let step = left.min(STEP);
        tokio::time::pause();
        tokio::time::advance(step).await;
        tokio::time::resume();
        left -= step;
        tokio::time::sleep(REAL).await;
    }
}

/// A command that writes `lines` with `pause` between them and exits with `exit_code` after the
/// last.
fn lines(lines: &[&str], pause: Duration, exit_code: u8) -> Script {
    Script::Lines {
        lines: lines.iter().map(|line| line.as_bytes().to_vec()).collect(),
        pause,
        exit_code,
    }
}

/// A helper that greets with `greeting` and then stays, silent.
fn staying(greeting: &str) -> Script {
    lines(&[greeting, ""], NEVER, 0)
}

/// A simulated TV and a connection to it. The client is kept: dropping it ends the connection.
struct Tv {
    adb: SimulatedAdb,
    _client: Client,
    requests: Requests,
}

impl Tv {
    /// A TV whose check for the helper's file says `there`, and whose helper is `helper`.
    async fn new(config: AdbConfig, there: bool, helper: Script) -> Self {
        let adb = SimulatedAdb::start(config).await;
        let exit_code = if there { 0 } else { 1 };
        adb.set_command(&check_command(path()), Script::answer("", "", exit_code));
        adb.set_command(&cleanup_command(DIRECTORY, path()), Script::output(""));
        adb.set_command(&start_command(path()), helper);
        let options = Options::new(Key::from_pem(KEY).expect("the test key"));
        let client = within(Client::connect(adb.address(), adb.port(), options))
            .await
            .expect("connects");
        let requests = client.requests();
        Self {
            adb,
            _client: client,
            requests,
        }
    }

    /// A TV that has the helper's file.
    async fn with(helper: Script) -> Self {
        Self::new(AdbConfig::default(), true, helper).await
    }

    async fn start(&self) -> Result<(Helper, Events), HelperError> {
        within(Helper::start(&self.requests, HelperOptions::default())).await
    }

    async fn started(&self) -> (Helper, Events) {
        self.start().await.expect("the helper starts")
    }

    /// The commands the TV was given, in order.
    fn commands(&self) -> Vec<String> {
        let streams = self.adb.record().streams;
        streams.into_iter().map(|stream| stream.command).collect()
    }

    /// Waits until the last run of the helper's command is as `condition` says.
    async fn helper_stream(
        &self,
        mut condition: impl FnMut(&StreamRecord) -> bool,
    ) -> StreamRecord {
        let start = start_command(path());
        let last = |streams: &[StreamRecord]| {
            let mut runs = streams.iter().filter(|stream| stream.command == start);
            runs.next_back().cloned()
        };
        let record = within(
            self.adb
                .wait_for(|record| last(&record.streams).is_some_and(|stream| condition(&stream))),
        )
        .await;
        last(&record.streams).expect("a run of the helper")
    }

    /// Waits until the helper's command got `text` on its standard input.
    async fn written(&self, text: &str) {
        self.helper_stream(|stream| stream.stdin == text.as_bytes())
            .await;
    }

    /// Waits until the client closed the stream of the helper's command.
    async fn closed_by_the_client(&self) -> StreamRecord {
        self.helper_stream(|stream| stream.closed_by == Some(ClosedBy::Client))
            .await
    }

    /// The connection still works: a short command runs.
    async fn assert_open(&self) {
        let output = within(self.requests.shell("echo hello", CommandLimits::default()))
            .await
            .expect("an output");
        assert_eq!(output.stdout, b"hello\n");
    }
}

/// The command line the crate writes the helper's file with.
fn write_command() -> String {
    file::command_line(path(), FILE_MODE, DEX.len())
}

fn session(number: u32) -> SessionId {
    SessionId::new(number).expect("a session")
}

/// The file on the TV, and the start of the command.
mod starting {
    use super::*;

    #[tokio::test]
    async fn the_helper_starts_from_the_file_that_is_there() {
        let tv = Tv::with(staying(WITHOUT_MEDIA)).await;
        let (helper, _events) = tv.started().await;

        let info = helper.info();
        assert_eq!(
            (info.protocol, info.helper.as_str(), info.sdk),
            (1, "0.1.0", 30)
        );
        assert!(info.has(Capability::Apps) && info.has(Capability::Foreground));
        assert!(!info.has(Capability::Media));
        assert_eq!(
            info.missing(Capability::Artwork),
            Some(Missing::NoPermission)
        );

        let started = helper.started();
        assert_eq!(started.path, path());
        assert!(!started.written && !started.repaired);
        assert!(started.greeting < TEST_LIMIT);

        // The check and the start, and no file written.
        assert_eq!(
            tv.commands(),
            [check_command(path()), start_command(path())]
        );
        assert!(tv.adb.files().is_empty());
        let stream = tv.helper_stream(|_| true).await;
        assert!(stream.separated);
        assert!(stream.stdin.is_empty() && stream.closed_by.is_none());
    }

    #[tokio::test]
    async fn a_file_that_is_missing_is_written_first() {
        let tv = Tv::new(AdbConfig::default(), false, staying(GREETING)).await;
        let (helper, _events) = tv.started().await;
        assert!(helper.started().written && !helper.started().repaired);

        let file = tv.adb.file(path()).expect("the helper's file");
        assert_eq!(file.content, DEX);
        assert_eq!(file.mode, 0o444);
        assert_eq!(tv.adb.files().len(), 1, "no temporary file is left");
        // Written, then the other files of the name removed, then started.
        assert_eq!(
            tv.commands(),
            [
                check_command(path()),
                write_command(),
                cleanup_command(DIRECTORY, path()),
                start_command(path()),
            ]
        );
    }

    #[tokio::test]
    async fn a_tv_without_separated_output_gets_no_helper_and_nothing_is_sent() {
        let config = AdbConfig::default().without_shell_v2();
        let tv = Tv::new(config, true, staying(GREETING)).await;
        let error = tv.start().await.expect_err("not supported");
        assert_eq!(error, HelperError::Unavailable(Unavailable::NotSupported));
        assert_eq!(error.kind(), HelperErrorKind::Unavailable);
        assert!(tv.commands().is_empty(), "{:?}", tv.commands());
        // Neither does the removal send anything: no file was ever written there.
        assert_eq!(within(remove(&tv.requests)).await, Ok(()));
        assert!(tv.commands().is_empty());
    }

    #[tokio::test]
    async fn another_protocol_version_is_unavailable_and_the_command_is_closed() {
        let greeting = "- hello v=2 helper=0.9.0 sdk=34 caps=apps,keys nocaps=\n";
        let tv = Tv::with(staying(greeting)).await;
        let error = tv.start().await.expect_err("another version");
        assert_eq!(
            error,
            HelperError::Unavailable(Unavailable::OtherVersion { helper: 2 })
        );
        tv.closed_by_the_client().await;
        // Not a reason to write the file again.
        assert_eq!(
            tv.commands(),
            [check_command(path()), start_command(path())]
        );
        tv.assert_open().await;
    }

    #[tokio::test]
    async fn a_first_line_that_is_no_greeting_ends_the_start() {
        let tv = Tv::with(staying("WARNING: linker: unsupported flags\n")).await;
        let error = tv.start().await.expect_err("no greeting");
        assert!(
            matches!(
                error,
                HelperError::Ended(Ended::Protocol(Violation::Malformed(_)))
            ),
            "{error:?}"
        );
        tv.closed_by_the_client().await;
        assert_eq!(tv.commands().len(), 2);
        tv.assert_open().await;
    }

    #[tokio::test]
    async fn no_greeting_within_20_seconds_is_unavailable() {
        let tv = Tv::with(Script::Endless).await;
        let requests = tv.requests.clone();
        let start =
            tokio::spawn(async move { Helper::start(&requests, HelperOptions::default()).await });
        tv.helper_stream(|_| true).await;
        // The TV has the command; a moment later the client knows that it runs, and waits.
        tokio::time::sleep(Duration::from_millis(50)).await;
        skip(GREETING_TIME).await;
        let error = within(start).await.expect("runs").expect_err("no greeting");
        assert_eq!(
            error,
            HelperError::Unavailable(Unavailable::NoGreeting(GREETING_TIME))
        );
        tv.closed_by_the_client().await;
        assert_eq!(tv.commands().len(), 2, "nothing further is tried");
        tv.assert_open().await;
    }

    #[tokio::test]
    async fn a_start_that_is_given_up_ends_the_command() {
        let tv = Tv::with(Script::Endless).await;
        let requests = tv.requests.clone();
        let start =
            tokio::spawn(async move { Helper::start(&requests, HelperOptions::default()).await });
        tv.helper_stream(|_| true).await;
        start.abort();
        tv.closed_by_the_client().await;
        tv.assert_open().await;
    }

    #[tokio::test]
    async fn a_tv_that_refuses_the_command_is_unavailable() {
        let adb = SimulatedAdb::start(AdbConfig::default()).await;
        // The check says the file is there, and the command of the helper is not known.
        adb.set_command(&check_command(path()), Script::output(""));
        let options = Options::new(Key::from_pem(KEY).expect("the test key"));
        let client = within(Client::connect(adb.address(), adb.port(), options))
            .await
            .expect("connects");
        let requests = client.requests();
        // The device answers a command it does not know as a shell does: exit code 127, also
        // after the file was written again.
        let error = within(Helper::start(&requests, HelperOptions::default()))
            .await
            .expect_err("not found");
        assert_eq!(error.kind(), HelperErrorKind::Unavailable);
        assert_eq!(error.exit_code(), Some(127));
    }
}

/// Review finding I3: an error of the client that passes, during the start, was "the helper
/// cannot run on this TV", which turns the helper off until the next connection.
mod a_start_that_fails_for_a_reason_that_passes {
    use adb_client::core::command::DEFAULT_COMMAND_TIME;
    use adb_client::core::stream::MAX_STREAMS;

    use super::*;

    #[tokio::test]
    async fn a_connection_that_has_no_room_is_not_a_tv_that_cannot_run_the_helper() {
        let tv = Tv::with(staying(GREETING)).await;
        tv.adb.set_command("sleep 1000", Script::Endless);
        let mut others = Vec::new();
        for _ in 0..MAX_STREAMS {
            others.push(within(tv.requests.start("sleep 1000")).await.expect("runs"));
        }
        let error = tv.start().await.expect_err("busy");
        assert!(
            matches!(error, HelperError::Ended(Ended::NotStarted(Error::Busy(_)))),
            "{error:?}"
        );
        assert_eq!(error.kind(), HelperErrorKind::Ended);
        // With room it starts.
        drop(others);
        let (helper, _events) = loop {
            match tv.start().await {
                Ok(started) => break started,
                // The streams of the other commands are closed a moment after their drop.
                Err(error) => assert_eq!(error.kind(), HelperErrorKind::Ended, "{error:?}"),
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        };
        assert!(helper.info().has(Capability::Apps));
    }

    #[tokio::test]
    async fn a_tv_that_does_not_answer_the_check_in_time_is_not_one_that_cannot_run_the_helper() {
        let tv = Tv::with(staying(GREETING)).await;
        tv.adb.set_command(&check_command(path()), Script::Endless);
        let requests = tv.requests.clone();
        let start =
            tokio::spawn(async move { Helper::start(&requests, HelperOptions::default()).await });
        within(tv.adb.wait_for(|record| !record.streams.is_empty())).await;
        tokio::time::sleep(Duration::from_millis(50)).await;
        skip(DEFAULT_COMMAND_TIME).await;
        let error = within(start).await.expect("runs").expect_err("no answer");
        assert!(
            matches!(
                error,
                HelperError::Ended(Ended::NotStarted(Error::NoAnswer(..)))
            ),
            "{error:?}"
        );
        assert_eq!(error.kind(), HelperErrorKind::Ended);
        assert_eq!((error.exit_code(), error.error_text()), (None, None));
        // The TV answers again: the next start works.
        tv.adb
            .set_command(&check_command(path()), Script::output(""));
        let (helper, _events) = tv.started().await;
        assert!(!helper.started().written);
    }

    /// What the TV refuses stays "cannot run": a second try would get the same answer.
    #[tokio::test]
    async fn a_file_the_tv_does_not_take_is_unavailable() {
        let tv = Tv::new(AdbConfig::default(), false, staying(GREETING)).await;
        let no_room = Script::answer("", "write error: No space left on device\n", 1);
        tv.adb.set_command(&write_command(), no_room);
        let error = tv.start().await.expect_err("not written");
        assert!(
            matches!(
                error,
                HelperError::Unavailable(Unavailable::Install(Error::FileNotWritten { .. }))
            ),
            "{error:?}"
        );
        assert_eq!(error.kind(), HelperErrorKind::Unavailable);
        tv.assert_open().await;
    }
}

/// A process that ends before its greeting.
mod the_one_repair {
    use super::*;

    #[tokio::test]
    async fn the_file_is_written_again_once_and_then_nothing_further_is_tried() {
        // No exit code of the helper's own: the file may be another one.
        let tv = Tv::with(Script::answer("", NOT_A_DEX, 1)).await;
        let error = tv.start().await.expect_err("it cannot start");
        assert_eq!(error.kind(), HelperErrorKind::Unavailable);
        assert_eq!(error.exit_code(), Some(1));
        let text = error.error_text().expect("the error text");
        assert_eq!(text.as_bytes(), NOT_A_DEX.as_bytes());
        // The text for a log names the exit code and nothing the process wrote.
        assert_eq!(
            error.to_string(),
            "the helper cannot run on this TV: its process ended before its greeting \
             (exit code Some(1))"
        );
        assert!(!format!("{error:?}").contains("ClassNotFoundException"));

        assert_eq!(tv.adb.file(path()).expect("written again").content, DEX);
        assert_eq!(
            tv.commands(),
            [
                check_command(path()),
                start_command(path()),
                write_command(),
                cleanup_command(DIRECTORY, path()),
                start_command(path()),
            ]
        );
        tv.assert_open().await;
    }

    #[tokio::test]
    async fn a_file_written_in_this_start_is_not_written_again() {
        let tv = Tv::new(AdbConfig::default(), false, Script::answer("", "", 1)).await;
        let error = tv.start().await.expect_err("it cannot start");
        assert!(matches!(
            &error,
            HelperError::Unavailable(Unavailable::Exited { exit_code: Some(1), error_text })
                if error_text.is_empty()
        ));
        assert_eq!(
            tv.commands(),
            [
                check_command(path()),
                write_command(),
                cleanup_command(DIRECTORY, path()),
                start_command(path()),
            ]
        );
    }

    /// Review finding M10: the file was written again also when the process that ended was the
    /// helper itself, which says so with its exit code. The same file would end the same way.
    #[tokio::test]
    async fn after_an_exit_code_of_the_helpers_own_the_file_is_not_written_again() {
        for (exit_code, text) in [
            (EXIT_NO_CONTEXT, NO_CONTEXT),
            (
                EXIT_ERROR,
                "uc-adb-helper: java.lang.IllegalStateException\n",
            ),
        ] {
            let tv = Tv::with(Script::answer("", text, exit_code)).await;
            let error = tv.start().await.expect_err("it cannot start");
            assert_eq!(error.kind(), HelperErrorKind::Unavailable);
            assert_eq!(error.exit_code(), Some(exit_code));
            let kept = error.error_text().expect("the error text");
            assert_eq!(kept.as_bytes(), text.as_bytes());
            assert!(!format!("{error:?}").contains("Exception"));
            // The check and one start: nothing written.
            assert_eq!(
                tv.commands(),
                [check_command(path()), start_command(path())]
            );
            assert!(tv.adb.files().is_empty());
            tv.assert_open().await;
        }
    }

    /// Android's system process is gone while the helper starts: that passes, so it is no TV
    /// that cannot run the helper, and nothing is written again.
    #[tokio::test]
    async fn a_helper_that_finds_the_system_process_gone_may_be_started_again() {
        let tv = Tv::with(Script::answer("", SYSTEM_GONE, EXIT_SYSTEM_GONE)).await;
        let error = tv.start().await.expect_err("it cannot start now");
        assert!(
            matches!(
                &error,
                HelperError::Ended(Ended::Exited {
                    exit_code: Some(69),
                    ..
                })
            ),
            "{error:?}"
        );
        assert_eq!(error.kind(), HelperErrorKind::Ended);
        let kept = error.error_text().expect("the error text");
        assert_eq!(kept.as_bytes(), SYSTEM_GONE.as_bytes());
        assert_eq!(
            tv.commands(),
            [check_command(path()), start_command(path())]
        );
        // Once Android is there again, the next start greets.
        tv.adb
            .set_command(&start_command(path()), staying(GREETING));
        let (helper, _events) = tv.started().await;
        assert!(!helper.started().written && !helper.started().repaired);
    }

    /// A damaged file of the helper's name: the first start fails, the second greets.
    #[tokio::test]
    async fn a_helper_that_greets_after_the_file_was_written_again_runs() {
        let tv = Tv::with(Script::answer("", "Error: no dex\n", 1)).await;
        let requests = tv.requests.clone();
        let start =
            tokio::spawn(async move { Helper::start(&requests, HelperOptions::default()).await });
        // While the file is written, the helper's command becomes one that greets.
        within(
            tv.adb
                .wait_for(|record| record.stream_of(&write_command()).is_some()),
        )
        .await;
        tv.adb
            .set_command(&start_command(path()), staying(GREETING));
        let (helper, _events) = within(start).await.expect("runs").expect("it starts");
        assert!(helper.started().written && helper.started().repaired);
        assert_eq!(tv.commands().len(), 5);
    }
}

/// Requests and events, as far as a script can play them.
mod running {
    use super::*;

    #[tokio::test]
    async fn a_watch_is_answered_and_its_events_come_until_the_process_ends() {
        let script = lines(
            &[GREETING, "1 ok\n", FOREGROUND, MEDIA, "- media-gone id=2\n"],
            PAUSE,
            0,
        );
        let tv = Tv::with(script).await;
        let (helper, mut events) = tv.started().await;

        assert_eq!(within(helper.watch(true, true)).await, Ok(()));
        tv.written("1 watch media=1 foreground=1\n").await;

        let Ok(Event::Foreground(front)) = within(events.recv()).await else {
            panic!("no foreground");
        };
        assert!(front.in_use);
        assert_eq!(
            front.activity.expect("an activity").package(),
            "com.example.tv"
        );
        let Ok(Event::Media(media)) = within(events.recv()).await else {
            panic!("no media");
        };
        assert_eq!(
            (media.id, media.title.as_deref()),
            (session(2), Some("A Title"))
        );
        assert_eq!(
            within(events.recv()).await,
            Ok(Event::MediaGone(session(2)))
        );

        // The process exits: the events end with the reason, and so does everything else.
        let reason = within(events.recv()).await.expect_err("ended");
        assert_eq!(reason.kind(), HelperErrorKind::Ended);
        assert_eq!(reason.exit_code(), Some(0));
        assert_eq!(
            within(events.recv()).await,
            Err(reason.clone()),
            "told again"
        );
        assert_eq!(within(helper.closed()).await, reason);
        assert_eq!(within(helper.apps()).await, Err(reason));
        tv.assert_open().await;
    }

    /// Android's system process ends while the helper runs: the helper exits with its code
    /// for it, which is an end the owner may follow with another start.
    #[tokio::test]
    async fn a_helper_that_exits_because_the_system_process_is_gone_has_ended() {
        let script = Script::Lines {
            lines: vec![GREETING.as_bytes().to_vec(), Vec::new()],
            pause: PAUSE,
            exit_code: EXIT_SYSTEM_GONE,
        };
        let tv = Tv::with(script).await;
        let (helper, mut events) = tv.started().await;
        let reason = within(events.recv()).await.expect_err("ended");
        assert_eq!(reason.kind(), HelperErrorKind::Ended);
        assert_eq!(reason.exit_code(), Some(EXIT_SYSTEM_GONE));
        assert_eq!(within(helper.closed()).await, reason);
        tv.assert_open().await;
    }

    #[tokio::test]
    async fn a_request_is_answered_with_its_value() {
        let answer = "1 ok package=com.example.tv activity=com.example.tv.Main interactive=1\n";
        let tv = Tv::with(lines(&[GREETING, answer, ""], PAUSE, 0)).await;
        let (helper, _events) = tv.started().await;
        let front = within(helper.foreground()).await.expect("the app in front");
        assert_eq!(
            front.activity.expect("an activity").to_string(),
            "com.example.tv/com.example.tv.Main"
        );
        tv.written("1 foreground\n").await;
    }

    #[tokio::test]
    async fn a_request_the_helper_fails_leaves_the_helper() {
        let tv = Tv::with(lines(&[GREETING, "1 error code=not-found\n", ""], PAUSE, 0)).await;
        let (helper, _events) = tv.started().await;
        let error =
            within(helper.image("com.example.tv", None, adb_client::helper::AppImage::Banner))
                .await
                .expect_err("not found");
        assert_eq!(error, HelperError::Request(RequestError::NotFound));
        tv.written("1 image package=com.example.tv kind=banner\n")
            .await;
    }

    #[tokio::test]
    async fn a_missing_capability_is_unsupported_and_nothing_is_written() {
        let tv = Tv::with(staying(WITHOUT_MEDIA)).await;
        let (helper, _events) = tv.started().await;
        let unsupported = Err(HelperError::Request(RequestError::Unsupported));
        assert_eq!(within(helper.watch(true, false)).await, unsupported);
        let not_allowed =
            within(helper.image("a b", None, adb_client::helper::AppImage::Icon)).await;
        assert!(matches!(
            not_allowed,
            Err(HelperError::Request(RequestError::NotAllowed(_)))
        ));
        let stream = tv.helper_stream(|_| true).await;
        assert!(stream.stdin.is_empty() && stream.closed_by.is_none());
    }

    #[tokio::test]
    async fn a_fifth_request_in_flight_is_busy() {
        let tv = Tv::with(staying(GREETING)).await;
        let (helper, _events) = tv.started().await;
        {
            let four = async {
                tokio::join!(
                    helper.apps(),
                    helper.inputs(),
                    helper.foreground(),
                    helper.watch(true, true)
                )
            };
            tokio::pin!(four);
            let fifth = async {
                tv.written("1 apps\n2 inputs\n3 foreground\n4 watch media=1 foreground=1\n")
                    .await;
                helper.apps().await
            };
            let fifth = tokio::select! {
                answers = &mut four => panic!("answered: {answers:?}"),
                fifth = within(fifth) => fifth,
            };
            assert_eq!(REQUESTS_MAX, 4);
            assert_eq!(fifth, Err(HelperError::Request(RequestError::Busy)));
        }
        // The four are given up. Their lines are written, so the helper answers them all the
        // same, and their places are taken until it does.
        assert_eq!(
            within(helper.inputs()).await,
            Err(HelperError::Request(RequestError::Busy))
        );
        let stream = tv.helper_stream(|_| true).await;
        assert_eq!(
            stream.stdin.iter().filter(|&&byte| byte == b'\n').count(),
            4
        );
    }

    #[tokio::test]
    async fn a_line_that_breaks_the_protocol_ends_the_helper_and_not_the_connection() {
        let tv = Tv::with(lines(&[GREETING, "7 ok\n", ""], PAUSE, 0)).await;
        let (helper, mut events) = tv.started().await;
        let reason = within(helper.closed()).await;
        assert_eq!(
            reason,
            HelperError::Ended(Ended::Protocol(Violation::NotOpen("ok")))
        );
        assert_eq!(within(events.recv()).await, Err(reason.clone()));
        assert_eq!(within(helper.foreground()).await, Err(reason));
        tv.closed_by_the_client().await;
        tv.assert_open().await;
    }

    #[tokio::test]
    async fn the_exit_of_the_process_ends_the_request_that_waits() {
        let script = Script::Lines {
            lines: vec![GREETING.as_bytes().to_vec(), Vec::new()],
            pause: PAUSE,
            exit_code: 70,
        };
        let tv = Tv::with(script).await;
        let (helper, _events) = tv.started().await;
        let error = within(helper.apps()).await.expect_err("ended");
        assert_eq!(error.kind(), HelperErrorKind::Ended);
        assert_eq!(error.exit_code(), Some(70));
        assert_eq!(within(helper.closed()).await, error);
    }

    #[tokio::test]
    async fn the_end_of_the_connection_ends_the_helper_with_the_connections_reason() {
        let tv = Tv::with(staying(GREETING)).await;
        let (helper, mut events) = tv.started().await;
        tv.adb.close_connections();
        let reason = within(helper.closed()).await;
        assert_eq!(reason.kind(), HelperErrorKind::Connection);
        let HelperError::Connection(error) = &reason else {
            panic!("no connection error: {reason:?}");
        };
        assert_eq!(error.kind(), ErrorKind::Lost);
        assert_eq!(within(events.recv()).await, Err(reason.clone()));
        assert_eq!(within(helper.inputs()).await, Err(reason));
    }
}

/// Requirement: Names and texts of the TV are checked and do not end the helper. The scenarios in
/// which a helper writes a name its client does not take: this version of the helper writes
/// none, so a script plays them. Before the review of the change each of these lines ended the
/// helper, at every start on a TV with one such app.
mod names_and_texts_of_the_tv_are_checked_and_do_not_end_the_helper {
    use super::*;

    #[tokio::test]
    async fn an_app_with_a_package_that_is_no_name() {
        let apps = "1 app package=com.example%20odd activity=com.example.Main label=Odd banner=0\n\
                    1 app package=com.example.tv activity=com.example.tv.Main label=TV banner=1\n\
                    1 app package=com.example.a activity=com.example/a%0AMain label=Odd banner=1\n\
                    1 ok count=3\n";
        let inputs = "2 input id=com.example/.S/HW1%1B%5B2J type=1007 state=0 label=x passthrough=1\n\
                      2 ok count=1\n";
        let odd = "- media id=3 rank=0 package=com.example%0A.music state=3 position=0 updated=0 \
                   now=1 speed=1\n";
        let script = lines(&[GREETING, apps, inputs, odd, MEDIA, ""], PAUSE, 0);
        let tv = Tv::with(script).await;
        let (helper, mut events) = tv.started().await;
        assert_eq!(helper.unread(), 0);

        let apps = within(helper.apps()).await.expect("the apps");
        assert_eq!(apps.len(), 1);
        assert_eq!(apps[0].component.package(), "com.example.tv");
        assert_eq!(helper.unread(), 2);
        assert_eq!(within(helper.inputs()).await, Ok(Vec::new()));
        assert_eq!(helper.unread(), 3);

        // The session with a package that is none is not told; the next one is.
        let Ok(Event::Media(media)) = within(events.recv()).await else {
            panic!("no media");
        };
        assert_eq!(media.id, session(2));
        assert_eq!(helper.unread(), 4);

        // The helper ends when its process does, and not before.
        let reason = within(events.recv()).await.expect_err("ended");
        assert_eq!(reason.exit_code(), Some(0));
        tv.assert_open().await;
    }

    #[tokio::test]
    async fn an_app_in_front_without_an_activity() {
        let event = "- foreground package=com.example.tv activity= interactive=1\n";
        let answer = "1 ok package=com.example.tv activity= interactive=0\n";
        let tv = Tv::with(lines(&[GREETING, event, answer, ""], PAUSE, 0)).await;
        let (helper, mut events) = tv.started().await;
        let Ok(Event::Foreground(front)) = within(events.recv()).await else {
            panic!("no foreground");
        };
        assert!(front.in_use && front.activity.is_none());
        let front = within(helper.foreground()).await.expect("the app in front");
        assert!(!front.in_use && front.activity.is_none());
        // No app in front is a value, and nothing that was left out.
        assert_eq!(helper.unread(), 0);
        let reason = within(events.recv()).await.expect_err("ended");
        assert_eq!(reason.exit_code(), Some(0));
    }
}

/// The client's sign of life.
mod liveness {
    use super::*;

    #[tokio::test]
    async fn a_ping_is_written_after_30_seconds_and_a_helper_that_does_not_answer_is_ended() {
        let tv = Tv::with(staying(GREETING)).await;
        let (helper, _events) = tv.started().await;
        skip(PING_AFTER).await;
        tv.written("1 ping\n").await;
        skip(ANSWER_TIME).await;
        let reason = within(helper.closed()).await;
        let expected = Ended::NoAnswer {
            request: "ping",
            limit: ANSWER_TIME,
        };
        assert_eq!(reason, HelperError::Ended(expected));
        tv.closed_by_the_client().await;
        tv.assert_open().await;
    }

    #[tokio::test]
    async fn a_request_without_an_answer_in_30_seconds_ends_the_helper() {
        let tv = Tv::with(staying(GREETING)).await;
        let (helper, _events) = tv.started().await;
        let asked = async {
            tv.written("1 apps\n").await;
            skip(ANSWER_TIME).await;
        };
        let (answer, ()) = within(async { tokio::join!(helper.apps(), asked) }).await;
        let expected = Ended::NoAnswer {
            request: "apps",
            limit: ANSWER_TIME,
        };
        assert_eq!(answer, Err(HelperError::Ended(expected)));
        tv.closed_by_the_client().await;
    }
}

/// A caller that does not take the events (the module doc of `helper`).
mod events_that_are_not_taken {
    use super::*;

    const EVENTS: u32 = 40;

    /// 40 events in one piece of output, then nothing for a while, then the exit.
    fn forty_events() -> Script {
        let events: String = (1..=EVENTS)
            .map(|id| format!("- media-gone id={id}\n"))
            .collect();
        lines(&[GREETING, &events, ""], PAUSE, 0)
    }

    /// Scenario: The caller takes no events while nothing is asked.
    #[tokio::test]
    async fn while_nothing_is_asked_the_helper_is_held_back_and_no_event_is_lost() {
        assert_eq!(EVENT_QUEUE, 32);
        let tv = Tv::with(forty_events()).await;
        let (helper, mut events) = tv.started().await;
        // The caller comes late: the queue is full, and the rest waits unread.
        tokio::time::sleep(PAUSE + PAUSE / 2).await;
        for id in 1..=EVENTS {
            assert_eq!(
                within(events.recv()).await,
                Ok(Event::MediaGone(session(id)))
            );
        }
        let reason = within(events.recv()).await.expect_err("the process exited");
        assert_eq!(reason.exit_code(), Some(0));
        drop(helper);
    }

    /// Review finding M4: while the events were not taken and nothing was asked, the end of
    /// the connection was seen with the next `ping` only, up to 30 s late.
    #[tokio::test]
    async fn the_end_of_the_connection_is_seen_while_the_helper_is_held_back() {
        let events: String = (1..=EVENTS)
            .map(|id| format!("- media-gone id={id}\n"))
            .collect();
        let tv = Tv::with(lines(&[GREETING, &events, ""], PAUSE, 0)).await;
        let (helper, mut events) = tv.started().await;
        // The queue is full and an event waits: the helper's output is not read.
        tokio::time::sleep(PAUSE * 2).await;
        tv.adb.close_connections();
        let soon = Duration::from_secs(5);
        assert!(soon < PING_AFTER);
        let reason = tokio::time::timeout(soon, helper.closed())
            .await
            .expect("seen without a ping");
        assert_eq!(reason.kind(), HelperErrorKind::Connection);
        // The events that were queued are still the caller's; then the one that waited for
        // room and is lost with the end, and then the reason.
        for id in 1..=u32::try_from(EVENT_QUEUE).expect("small") {
            assert_eq!(
                within(events.recv()).await,
                Ok(Event::MediaGone(session(id)))
            );
        }
        assert_eq!(within(events.recv()).await, Ok(Event::Missed(1)));
        assert_eq!(within(events.recv()).await, Err(reason));
    }

    /// Scenario: The caller takes no events while a request waits.
    #[tokio::test]
    async fn while_an_answer_is_awaited_events_are_dropped_and_counted() {
        // The answer to the first request comes behind the 40 events, in the same piece.
        let mut output: String = (1..=EVENTS)
            .map(|id| format!("- media-gone id={id}\n"))
            .collect();
        output.push_str("1 ok package= activity= interactive=1\n");
        let tv = Tv::with(lines(&[GREETING, &output, ""], PAUSE, 0)).await;
        let (helper, mut events) = tv.started().await;

        // The caller waits for its request and takes no event meanwhile.
        let front = within(helper.foreground()).await.expect("answered");
        assert!(front.in_use);

        // The first 32 are in the queue, and the count of the others follows them.
        for id in 1..=32 {
            assert_eq!(
                within(events.recv()).await,
                Ok(Event::MediaGone(session(id)))
            );
        }
        assert_eq!(within(events.recv()).await, Ok(Event::Missed(EVENTS - 32)));
        let reason = within(events.recv()).await.expect_err("the process exited");
        assert_eq!(reason.exit_code(), Some(0));
    }

    /// Review finding M12: the count of the dropped events was lost when the helper ended
    /// before there was room for it in the queue.
    #[tokio::test]
    async fn events_that_were_dropped_are_told_before_the_end_of_the_helper() {
        let mut output: String = (1..=EVENTS)
            .map(|id| format!("- media-gone id={id}\n"))
            .collect();
        output.push_str("1 ok package= activity= interactive=1\n");
        // The process exits with its last line: the queue is still full then.
        let tv = Tv::with(lines(&[GREETING, &output], PAUSE, 0)).await;
        let (helper, mut events) = tv.started().await;
        within(helper.foreground()).await.expect("answered");
        let reason = within(helper.closed()).await;
        assert_eq!(reason.exit_code(), Some(0));
        for id in 1..=32 {
            assert_eq!(
                within(events.recv()).await,
                Ok(Event::MediaGone(session(id)))
            );
        }
        assert_eq!(within(events.recv()).await, Ok(Event::Missed(EVENTS - 32)));
        assert_eq!(within(events.recv()).await, Err(reason.clone()));
        assert_eq!(within(events.recv()).await, Err(reason), "told once");
    }

    #[tokio::test]
    async fn dropped_events_are_discarded_and_the_requests_go_on() {
        let events: String = (1..=EVENTS)
            .map(|id| format!("- media-gone id={id}\n"))
            .collect();
        let answer = "1 ok package= activity= interactive=0\n";
        let tv = Tv::with(lines(&[GREETING, &events, answer, ""], PAUSE, 0)).await;
        let (helper, events) = tv.started().await;
        drop(events);
        // Asked after the events came: without a caller for them, nothing was held back.
        tokio::time::sleep(PAUSE + PAUSE / 2).await;
        let front = within(helper.foreground()).await.expect("answered");
        assert!(front.activity.is_none() && !front.in_use);
    }
}

/// The caller ends the helper.
mod closing {
    use super::*;

    #[tokio::test]
    async fn a_close_asks_the_helper_to_exit_and_then_closes_its_command() {
        let tv = Tv::with(staying(GREETING)).await;
        let (helper, mut events) = tv.started().await;
        let script_stays = async {
            tv.written("1 bye\n").await;
            // The script does not exit by itself.
            skip(CLOSE_TIME).await;
        };
        within(async { tokio::join!(helper.close(), script_stays) }).await;
        let stream = tv.closed_by_the_client().await;
        assert_eq!(stream.stdin, b"1 bye\n");
        assert_eq!(within(events.recv()).await, Err(HelperError::Closed));
        assert_eq!(within(helper.closed()).await, HelperError::Closed);
        assert_eq!(within(helper.apps()).await, Err(HelperError::Closed));
        // A second close has nothing to do.
        within(helper.close()).await;
        tv.assert_open().await;
    }

    #[tokio::test]
    async fn a_close_ends_the_requests_that_wait_as_closed() {
        let tv = Tv::with(staying(GREETING)).await;
        let (helper, _events) = tv.started().await;
        let closing = async {
            tv.written("1 apps\n").await;
            let script_stays = async {
                tv.written("1 apps\n2 bye\n").await;
                skip(CLOSE_TIME).await;
            };
            tokio::join!(helper.close(), script_stays);
        };
        let (apps, ()) = within(async { tokio::join!(helper.apps(), closing) }).await;
        assert_eq!(apps, Err(HelperError::Closed));
        tv.closed_by_the_client().await;
    }

    #[tokio::test]
    async fn a_dropped_helper_ends_its_command_and_writes_nothing() {
        let tv = Tv::with(staying(GREETING)).await;
        let (helper, mut events) = tv.started().await;
        drop(helper);
        let stream = tv.closed_by_the_client().await;
        assert!(stream.stdin.is_empty());
        assert_eq!(within(events.recv()).await, Err(HelperError::Closed));
        tv.assert_open().await;
    }
}

/// The removal of the helper's files.
mod removing {
    use super::*;

    async fn tv_with_removal(script: Script) -> Tv {
        let tv = Tv::with(staying(GREETING)).await;
        tv.adb.set_command(&remove_command(DIRECTORY), script);
        tv
    }

    #[tokio::test]
    async fn the_removal_is_one_command() {
        let tv = tv_with_removal(Script::output("")).await;
        assert_eq!(within(remove(&tv.requests)).await, Ok(()));
        assert_eq!(tv.commands(), ["rm -f '/data/local/tmp'/uc-adb-helper-*"]);
    }

    #[tokio::test]
    async fn a_removal_the_tv_fails_is_told() {
        let tv = tv_with_removal(Script::answer("", "rm: Read-only file system\n", 1)).await;
        let exit_code = Some(1);
        assert_eq!(
            within(remove(&tv.requests)).await,
            Err(RemoveError::Failed { exit_code })
        );
        tv.assert_open().await;
    }

    #[tokio::test]
    async fn a_removal_without_a_connection_is_the_clients_error() {
        let tv = tv_with_removal(Script::output("")).await;
        tv.adb.close_connections();
        // The connection is told lost a moment later; until then the command has no answer.
        let error = within(remove(&tv.requests))
            .await
            .expect_err("no connection");
        let RemoveError::Client(error) = error else {
            panic!("no client error: {error:?}");
        };
        assert!(error.kind().ends_connection(), "{error:?}");
        assert_ne!(error, Error::Closed);
    }
}
