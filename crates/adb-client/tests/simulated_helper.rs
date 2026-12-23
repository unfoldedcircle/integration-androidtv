//! The helper end to end (task 5.3 of the change adb-helper): the client against the simulated
//! helper of `fake-tv`, which reads what the client writes and answers from the TV a test gives
//! it. A module per requirement of the capability `adb-helper`, a test per scenario, named after
//! it; and a module for what the scenarios leave out of the client's side.
//!
//! The simulated helper is not the program that runs on a TV. What only a TV can show is left to
//! the checks on devices, and the test of such a scenario says what it does show here: that a
//! process ends, that an image is a real PNG or JPEG of the size asked for, that the helper opens
//! nothing and changes nothing. "Titles, labels and images are not logged" is in `log.rs`, which
//! needs a process of its own.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use std::time::Duration;

use adb_client::client::REQUEST_QUEUE;
use adb_client::core::file;
use adb_client::core::helper::install::{
    DEX, DIRECTORY, FILE_MODE, check_command, cleanup_command, path, remove_command, start_command,
};
use adb_client::core::liveness::IDLE_LIMIT;
use adb_client::helper::{
    ANSWER_TIME, App, AppImage, CLOSE_TIME, Capability, Ended, Event, Events, Helper, HelperError,
    HelperErrorKind, HelperOptions, Image, ImageFormat, ImageKind, MediaSession, Missing,
    PING_AFTER, REQUESTS_MAX, RequestError, Unavailable, Violation, remove,
};
use adb_client::{
    Client, CommandEvent, CommandLimits, Error, InputKind, InputState, Key, Options, PlaybackState,
    Requests,
};
use fake_tv::adb::helper::{
    HelperApp, HelperCapability, HelperChange, HelperConfig, HelperFault, HelperForeground,
    HelperImage, HelperInput, HelperMissing, HelperPlayback, HelperSession, HelperStep,
};
use fake_tv::adb::{AdbConfig, AdbRecord, ClosedBy, SimulatedAdb};

/// The test key; see `tests/data/README.md`.
const KEY: &str = include_str!("data/rsa-2048-test-key.pem");
/// More than every time a test skips, so a test that hangs fails instead.
const TEST_LIMIT: Duration = Duration::from_secs(120);
/// The most bytes of an image.
const IMAGE_MAX: usize = 128 * 1024;
/// A file of an earlier version of the helper.
const EARLIER: &str = "/data/local/tmp/uc-adb-helper-0123456789abcdef.dex";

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

/// A simulated TV with a helper, and a connection to it. The client is kept: dropping it ends
/// the connection.
struct Tv {
    adb: SimulatedAdb,
    _client: Client,
    requests: Requests,
}

impl Tv {
    async fn new(config: AdbConfig, helper: HelperConfig) -> Self {
        let adb = SimulatedAdb::start(config).await;
        adb.set_helper(helper);
        let (client, requests) = connect(&adb).await;
        Self {
            adb,
            _client: client,
            requests,
        }
    }

    async fn with(helper: HelperConfig) -> Self {
        Self::new(AdbConfig::default(), helper).await
    }

    async fn start(&self) -> Result<(Helper, Events), HelperError> {
        within(Helper::start(&self.requests, HelperOptions::default())).await
    }

    async fn started(&self) -> (Helper, Events) {
        self.start().await.expect("the helper starts")
    }

    async fn record(&self, condition: impl FnMut(&AdbRecord) -> bool) -> AdbRecord {
        within(self.adb.wait_for(condition)).await
    }

    /// Waits until the helper read `count` lines.
    async fn read(&self, count: usize) -> Vec<String> {
        let record = self.record(|record| record.helper_lines.len() >= count);
        record.await.helper_lines
    }

    /// Waits until the last run of the helper has ended, and returns who ended its stream and
    /// its exit code.
    async fn ended(&self) -> (Option<ClosedBy>, Option<u8>) {
        let last = |record: &AdbRecord| {
            let run = record.helper_runs().last()?;
            Some((run.closed_by, run.exit_code))
        };
        let ended = |record: &AdbRecord| matches!(last(record), Some((Some(_), _)));
        let record = self.record(ended).await;
        assert_eq!(record.helpers_running(), 0);
        last(&record).expect("a run")
    }

    /// The connection still works: a short command runs. And the client did nothing the
    /// protocols do not allow.
    async fn assert_open(&self) {
        let output = within(self.requests.shell("echo hello", CommandLimits::default()))
            .await
            .expect("an output");
        assert_eq!(output.stdout, b"hello\n");
        let violations = self.adb.record().violations;
        assert!(violations.is_empty(), "{violations:?}");
    }

    /// The commands the TV was given, in order.
    fn commands(&self) -> Vec<String> {
        let streams = self.adb.record().streams;
        streams.into_iter().map(|stream| stream.command).collect()
    }
}

async fn connect(adb: &SimulatedAdb) -> (Client, Requests) {
    let options = Options::new(Key::from_pem(KEY).expect("the test key"));
    let client = within(Client::connect(adb.address(), adb.port(), options))
        .await
        .expect("connects");
    let requests = client.requests();
    (client, requests)
}

/// The command line the crate writes the helper's file with.
fn write_command() -> String {
    file::command_line(path(), FILE_MODE, DEX.len())
}

/// A helper that lacks `missing`.
fn lacking(missing: &[(HelperCapability, HelperMissing)]) -> HelperConfig {
    HelperConfig {
        missing: missing.to_vec(),
        ..HelperConfig::default()
    }
}

fn broken(fault: HelperFault) -> HelperConfig {
    HelperConfig {
        fault: Some(fault),
        ..HelperConfig::default()
    }
}

/// Bytes of an image that compress to nothing and hold every value.
fn image_bytes(len: usize) -> Vec<u8> {
    (0..len).map(|n| (n * 31 % 251) as u8).collect()
}

/// An app with a banner and an icon.
fn video() -> HelperApp {
    HelperApp {
        banner: Some(HelperImage::png(320, 180, image_bytes(20_000))),
        icon: Some(HelperImage::png(192, 192, image_bytes(5000))),
        ..HelperApp::new(
            "com.example.video",
            "com.example.video.Main",
            "Example Video",
        )
    }
}

/// A session of the music app that shows `title`.
fn song(title: &str) -> HelperSession {
    HelperSession {
        title: Some(title.to_owned()),
        ..HelperSession::playing("music", "com.example.music")
    }
}

async fn event(events: &mut Events) -> Event {
    within(events.recv()).await.expect("an event")
}

/// The next event, which is one of a session.
async fn media(events: &mut Events) -> MediaSession {
    match event(events).await {
        Event::Media(session) => *session,
        other => panic!("no session: {other:?}"),
    }
}

/// The next event, which is one of the app in front: its activity and whether the TV is in use.
async fn front(events: &mut Events) -> (String, bool) {
    match event(events).await {
        Event::Foreground(front) => {
            let activity = front.activity.map(|activity| activity.to_string());
            (activity.unwrap_or_default(), front.in_use)
        }
        other => panic!("not the app in front: {other:?}"),
    }
}

fn request_error<T: std::fmt::Debug>(result: Result<T, HelperError>) -> RequestError {
    match result {
        Err(HelperError::Request(error)) => error,
        other => panic!("not an error of the request alone: {other:?}"),
    }
}

/// Requirement: The helper is one file on the TV, written when it is missing.
mod the_helper_is_one_file_on_the_tv_written_when_it_is_missing {
    use super::*;

    #[tokio::test]
    async fn the_first_start_on_a_tv() {
        let tv = Tv::with(HelperConfig::default()).await;
        let (helper, _events) = tv.started().await;
        assert!(helper.started().written && !helper.started().repaired);

        let files = tv.adb.files();
        assert_eq!(files.len(), 1, "{files:?}");
        let file = &files[path()];
        assert_eq!((file.content.as_slice(), file.mode), (DEX, 0o444));
        // The simulated helper runs only from that file.
        assert_eq!(tv.adb.record().helpers_running(), 1);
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
    async fn a_later_start() {
        let tv = Tv::with(HelperConfig::default()).await;
        let (helper, _events) = tv.started().await;
        within(helper.close()).await;
        // On another connection, as after a restart of the client.
        let (_client, requests) = connect(&tv.adb).await;
        let (helper, _events) = within(Helper::start(&requests, HelperOptions::default()))
            .await
            .expect("starts");
        assert!(!helper.started().written);
        let writes = tv.commands();
        let writes = writes.iter().filter(|line| **line == write_command());
        assert_eq!(writes.count(), 1);
    }

    #[tokio::test]
    async fn a_new_version() {
        let tv = Tv::with(HelperConfig::default()).await;
        tv.adb.put_file(EARLIER, "the earlier version", 0o444);
        tv.adb.put_file("/data/local/tmp/other", "", 0o644);
        let (_helper, _events) = tv.started().await;
        let files: Vec<String> = tv.adb.files().into_keys().collect();
        assert_eq!(files, ["/data/local/tmp/other", path()]);
    }

    #[tokio::test]
    async fn the_helper_is_removed() {
        let tv = Tv::with(HelperConfig::default()).await;
        let (helper, _events) = tv.started().await;
        within(helper.close()).await;
        tv.adb.put_file(EARLIER, "the earlier version", 0o444);
        assert_eq!(within(remove(&tv.requests)).await, Ok(()));
        assert!(tv.adb.files().is_empty(), "{:?}", tv.adb.files());
        assert_eq!(tv.commands().pop(), Some(remove_command(DIRECTORY)));
    }

    /// A file of the helper's name that does not hold the helper: the process ends before its
    /// greeting, and the file is written again.
    #[tokio::test]
    async fn a_damaged_file() {
        let tv = Tv::with(HelperConfig::default()).await;
        tv.adb.put_file(path(), &DEX[..1000], 0o444);
        let (helper, _events) = tv.started().await;
        assert!(helper.started().written && helper.started().repaired);
        assert!(tv.adb.has_helper_file());
        assert_eq!(tv.adb.record().helper_runs().count(), 2);
    }
}

/// Requirement: The helper is started as one command and greets.
mod the_helper_is_started_as_one_command_and_greets {
    use super::*;

    #[tokio::test]
    async fn the_helper_starts() {
        let tv = Tv::with(HelperConfig {
            version: "0.2.0-beta.1".to_owned(),
            sdk: 31,
            ..HelperConfig::default()
        })
        .await;
        let (helper, _events) = tv.started().await;
        let info = helper.info();
        assert_eq!(
            (info.protocol, info.helper.as_str(), info.sdk),
            (1, "0.2.0-beta.1", 31)
        );
        assert!(Capability::ALL.iter().all(|&one| info.has(one)));
        let record = tv.adb.record();
        let run = record.helper_runs().next().expect("a run");
        assert!(run.separated && run.stdin.is_empty());
        assert_eq!(record.helper_runs().count(), 1);
    }

    #[tokio::test]
    async fn another_protocol_version() {
        let tv = Tv::with(HelperConfig {
            protocol: 2,
            ..HelperConfig::default()
        })
        .await;
        let error = tv.start().await.expect_err("another version");
        assert_eq!(
            error,
            HelperError::Unavailable(Unavailable::OtherVersion { helper: 2 })
        );
        assert_eq!(tv.ended().await, (Some(ClosedBy::Client), None));
        tv.assert_open().await;
    }

    /// The same, when the process says with its exit code that it is the helper: the file is
    /// what it should be, and is not written again.
    #[tokio::test]
    async fn the_helper_cannot_start_and_says_so_itself() {
        let tv = Tv::with(broken(HelperFault::ExitBeforeGreeting {
            exit_code: 71,
            error_text: "uc-adb-helper: no context as the shell user\n".to_owned(),
        }))
        .await;
        tv.adb.put_file(path(), DEX, 0o444);
        let error = tv.start().await.expect_err("it cannot start");
        assert_eq!(error.kind(), HelperErrorKind::Unavailable);
        assert_eq!(error.exit_code(), Some(71));
        assert_eq!(
            tv.commands(),
            [check_command(path()), start_command(path())]
        );
        tv.assert_open().await;
        assert_eq!(tv.adb.record().helper_runs().count(), 1);
    }

    #[tokio::test]
    async fn the_helper_cannot_start() {
        let tv = Tv::with(broken(HelperFault::ExitBeforeGreeting {
            exit_code: 1,
            error_text: "Error: java.lang.ClassNotFoundException\n".to_owned(),
        }))
        .await;
        tv.adb.put_file(path(), DEX, 0o444);
        let error = tv.start().await.expect_err("it cannot start");
        assert_eq!(error.kind(), HelperErrorKind::Unavailable);
        assert_eq!(error.exit_code(), Some(1));
        // The file was written again once, and nothing further is tried.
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
        assert_eq!(tv.adb.record().helper_runs().count(), 2);
    }

    #[tokio::test]
    async fn a_tv_without_separated_output() {
        let config = AdbConfig::default().without_shell_v2();
        let tv = Tv::new(config, HelperConfig::default()).await;
        let error = tv.start().await.expect_err("not supported");
        assert_eq!(error, HelperError::Unavailable(Unavailable::NotSupported));
        assert!(tv.commands().is_empty(), "{:?}", tv.commands());
        assert!(tv.adb.files().is_empty());
    }
}

/// Requirement: The helper only reads.
mod the_helper_only_reads {
    use super::*;

    /// That the program on the TV asks for no right and changes nothing is a matter of its code
    /// and of the checks on devices. Here: the client is told of the missing capability, and
    /// neither sends a command nor writes a file to get it.
    #[tokio::test]
    async fn a_capability_the_shell_user_lacks() {
        let tv = Tv::with(lacking(&[
            (HelperCapability::Media, HelperMissing::NoPermission),
            (HelperCapability::Artwork, HelperMissing::NoPermission),
        ]))
        .await;
        let (helper, _events) = tv.started().await;
        let missing = helper.info().missing(Capability::Media);
        assert_eq!(missing, Some(Missing::NoPermission));
        let refused = within(helper.watch(true, true)).await;
        assert_eq!(request_error(refused), RequestError::Unsupported);
        assert_eq!(tv.commands().len(), 4, "the start alone");
        assert_eq!(tv.adb.files().len(), 1);
        assert!(tv.adb.record().helper_lines.is_empty());
    }
}

/// Requirement: The helper ends with its connection. That no process stays on a TV is seen on a
/// TV only; the simulated one counts as running until it exited or its stream ended.
mod the_helper_ends_with_its_connection {
    use super::*;

    #[tokio::test]
    async fn the_client_closes_the_helper() {
        let tv = Tv::with(HelperConfig::default()).await;
        let (helper, mut events) = tv.started().await;
        assert!(!helper.has_ended());
        within(helper.close()).await;
        // It was asked to exit, and did.
        assert_eq!(tv.ended().await.1, Some(0));
        assert_eq!(tv.adb.record().helper_lines, ["1 bye"]);
        assert!(helper.has_ended());
        assert_eq!(within(helper.closed()).await, HelperError::Closed);
        // A request to it fails at once, and nothing is written.
        let refused = within(helper.apps()).await.err();
        assert_eq!(refused, Some(HelperError::Closed));
        assert_eq!(tv.adb.record().helper_lines, ["1 bye"]);
        assert_eq!(within(events.recv()).await, Err(HelperError::Closed));

        // An owner that drops the helper ends it too, by its stream.
        let (helper, _events) = tv.started().await;
        drop(helper);
        assert_eq!(tv.ended().await, (Some(ClosedBy::Client), None));
        tv.assert_open().await;
    }

    /// The TV's ADB service ends the process when it sees the end of the connection. Where it
    /// does not see it, no line comes any more, and the helper exits by itself: here a command
    /// without the client that writes the lines.
    #[tokio::test]
    async fn the_connection_is_lost() {
        let tv = Tv::with(HelperConfig::default()).await;
        let (helper, _events) = tv.started().await;
        tv.adb.close_connections();
        let reason = within(helper.closed()).await;
        assert_eq!(reason.kind(), HelperErrorKind::Connection);
        assert_eq!(tv.ended().await, (Some(ClosedBy::Connection), None));

        let (_client, requests) = connect(&tv.adb).await;
        let mut silent = within(requests.start(&start_command(path())))
            .await
            .expect("starts");
        let greeting = within(silent.recv()).await;
        assert!(matches!(greeting, Ok(Some(CommandEvent::Output { .. }))));
        skip(Duration::from_secs(85)).await;
        assert_eq!(tv.adb.record().helpers_running(), 1);
        skip(Duration::from_secs(5)).await;
        let exit = within(silent.recv()).await;
        assert_eq!(exit, Ok(Some(CommandEvent::Exit(0))));
    }

    #[tokio::test]
    async fn a_quiet_helper() {
        let tv = Tv::with(HelperConfig::default()).await;
        let (helper, _events) = tv.started().await;
        skip(Duration::from_secs(300)).await;
        let lines = tv.read(9).await;
        assert!(lines.len() <= 10, "{lines:?}");
        assert!(lines.iter().all(|line| line.ends_with(" ping")));
        assert_eq!(tv.adb.record().helpers_running(), 1);
        assert_eq!(within(helper.apps()).await, Ok(Vec::new()));
    }
}

/// Requirement: The helper says what it can do, and a caller falls back.
mod the_helper_says_what_it_can_do_and_a_caller_falls_back {
    use super::*;

    #[tokio::test]
    async fn media_sessions_are_refused_on_a_vendor_s_build() {
        let mut config = lacking(&[
            (HelperCapability::Media, HelperMissing::NoPermission),
            (HelperCapability::Artwork, HelperMissing::NoPermission),
        ]);
        config.apps = vec![video()];
        config.inputs = vec![HelperInput::hdmi("com.example/.Input/HW1", "HDMI 1")];
        let tv = Tv::with(config).await;
        let (helper, mut events) = tv.started().await;
        let missing = helper.info().missing(Capability::Media);
        assert_eq!(missing, Some(Missing::NoPermission));
        let refused = within(helper.watch(true, false)).await;
        assert_eq!(request_error(refused), RequestError::Unsupported);

        assert_eq!(within(helper.apps()).await.expect("apps").len(), 1);
        assert_eq!(within(helper.inputs()).await.expect("inputs").len(), 1);
        let banner = helper.image("com.example.video", None, AppImage::Banner);
        assert!(within(banner).await.is_ok());
        assert!(within(helper.foreground()).await.is_ok());
        assert_eq!(within(helper.watch(false, true)).await, Ok(()));
        assert!(front(&mut events).await.1);
    }

    #[tokio::test]
    async fn a_tv_without_tv_inputs() {
        let tv = Tv::with(lacking(&[(
            HelperCapability::Inputs,
            HelperMissing::NoService,
        )]))
        .await;
        let (helper, _events) = tv.started().await;
        let info = helper.info();
        assert_eq!(info.missing(Capability::Inputs), Some(Missing::NoService));
        assert!(info.has(Capability::Media));
        let refused = within(helper.inputs()).await;
        assert_eq!(request_error(refused), RequestError::Unsupported);
        assert!(within(helper.foreground()).await.is_ok(), "it runs on");
    }
}

/// Requirement: Installed TV apps are listed with their names.
mod installed_tv_apps_are_listed_with_their_names {
    use super::*;

    #[tokio::test]
    async fn the_list_of_apps() {
        let apps = (1..=25).map(|n| HelperApp {
            banner: (n % 2 == 0).then(|| HelperImage::png(320, 180, image_bytes(n))),
            ..HelperApp::new(
                &format!("com.example.app{n}"),
                &format!("com.example.app{n}.Main"),
                &format!("App number {n}"),
            )
        });
        let tv = Tv::with(HelperConfig {
            apps: apps.collect(),
            ..HelperConfig::default()
        })
        .await;
        let (helper, _events) = tv.started().await;
        let apps: Vec<App> = within(helper.apps()).await.expect("the apps");
        assert_eq!(apps.len(), 25);
        for (n, app) in (1..).zip(&apps) {
            let component = format!("com.example.app{n}/com.example.app{n}.Main");
            assert_eq!(app.component.to_string(), component);
            assert_eq!(app.label, format!("App number {n}"));
            assert_eq!(app.banner, n % 2 == 0);
        }
    }

    #[tokio::test]
    async fn a_name_with_characters_outside_ascii() {
        let names = ["Zürich Café", "動画プレーヤー", "Music 🎵", "50% = a b", ""];
        let apps = names.map(|name| HelperApp::new("com.example.tv", "com.example.tv.Main", name));
        let tv = Tv::with(HelperConfig {
            apps: apps.to_vec(),
            ..HelperConfig::default()
        })
        .await;
        let (helper, _events) = tv.started().await;
        let apps = within(helper.apps()).await.expect("the apps");
        let labels: Vec<&str> = apps.iter().map(|app| app.label.as_str()).collect();
        assert_eq!(labels, names);
    }
}

/// Requirement: The banner or icon of an app is delivered as a bounded image. That the bytes are
/// a PNG of what the TV's launcher shows, scaled to fit and never enlarged, is seen on a TV only:
/// here the client gets exactly the bytes and the size the helper announced.
mod the_banner_or_icon_of_an_app_is_delivered_as_a_bounded_image {
    use super::*;

    #[tokio::test]
    async fn a_banner() {
        let app = video();
        let expected = app.banner.clone().expect("a banner");
        let tv = Tv::with(HelperConfig {
            apps: vec![app],
            ..HelperConfig::default()
        })
        .await;
        let (helper, _events) = tv.started().await;
        let activity = Some("com.example.video.Main");
        let banner = helper.image("com.example.video", activity, AppImage::Banner);
        let banner: Image = within(banner).await.expect("a banner");
        assert_eq!(
            (banner.kind, banner.format),
            (ImageKind::Banner, ImageFormat::Png)
        );
        assert_eq!((banner.width, banner.height), (320, 180));
        assert_eq!(banner.bytes, expected.bytes);
        assert_eq!(banner.hash.to_string(), expected.hash());
        assert_eq!(
            tv.adb.record().helper_lines,
            ["1 image package=com.example.video activity=com.example.video.Main kind=banner"]
        );

        // The largest one there is.
        let mut large = video();
        large.banner = Some(HelperImage::png(320, 180, image_bytes(IMAGE_MAX)));
        tv.adb.set_helper(HelperConfig {
            apps: vec![large],
            ..HelperConfig::default()
        });
        let banner = helper.image("com.example.video", None, AppImage::Banner);
        let banner = within(banner).await.expect("a banner");
        assert_eq!(banner.bytes, image_bytes(IMAGE_MAX));
    }

    #[tokio::test]
    async fn an_app_without_a_banner() {
        let mut app = video();
        app.banner = None;
        let icon = app.icon.clone().expect("an icon");
        let tv = Tv::with(HelperConfig {
            apps: vec![app],
            ..HelperConfig::default()
        })
        .await;
        let (helper, _events) = tv.started().await;
        let banner = within(helper.image("com.example.video", None, AppImage::Banner)).await;
        assert_eq!(request_error(banner), RequestError::NotFound);
        let image = within(helper.image("com.example.video", None, AppImage::Icon))
            .await
            .expect("an icon");
        assert_eq!((image.kind, image.width), (ImageKind::Icon, 192));
        assert_eq!(image.bytes, icon.bytes);
    }

    #[tokio::test]
    async fn an_image_that_stays_too_large() {
        let mut app = video();
        app.banner = Some(HelperImage::png(160, 90, image_bytes(IMAGE_MAX + 1)));
        let tv = Tv::with(HelperConfig {
            apps: vec![app],
            ..HelperConfig::default()
        })
        .await;
        let (helper, _events) = tv.started().await;
        let banner = within(helper.image("com.example.video", None, AppImage::Banner)).await;
        assert_eq!(request_error(banner), RequestError::TooLarge);
        assert!(within(helper.foreground()).await.is_ok(), "it runs on");
    }
}

/// Requirement: Inputs are listed with their labels.
mod inputs_are_listed_with_their_labels {
    use super::*;

    const HDMI: &str = "com.example.tvinput/.HdmiInputService/HW4";

    #[tokio::test]
    async fn an_input_the_user_named() {
        let named = HelperInput {
            custom_label: Some("Spielkonsole Küche".to_owned()),
            hidden: Some(false),
            ..HelperInput::hdmi(HDMI, "HDMI 1")
        };
        let device = HelperInput {
            parent: Some(HDMI.to_owned()),
            hidden: Some(true),
            state: 1,
            ..HelperInput::hdmi("com.example.tvinput/.HdmiInputService/HDMI100004", "Player")
        };
        let tv = Tv::with(HelperConfig {
            inputs: vec![named, device],
            ..HelperConfig::default()
        })
        .await;
        let (helper, _events) = tv.started().await;
        let inputs = within(helper.inputs()).await.expect("the inputs");
        let [named, device] = inputs.as_slice() else {
            panic!("not two inputs: {inputs:?}");
        };
        assert_eq!((named.id.as_str(), named.kind), (HDMI, InputKind::Hdmi));
        assert_eq!(named.label, "HDMI 1");
        assert_eq!(named.custom_label.as_deref(), Some("Spielkonsole Küche"));
        assert_eq!(named.state, Some(InputState::Connected));
        assert_eq!((named.passthrough, named.hidden), (true, Some(false)));
        assert_eq!(device.kind, InputKind::HdmiDevice);
        assert_eq!(device.parent.as_deref(), Some(HDMI));
        assert_eq!(device.label, "Player");
        assert_eq!(device.custom_label, None);
        assert_eq!(device.hidden, Some(true));
        assert_eq!(device.state, Some(InputState::Standby));
    }

    #[tokio::test]
    async fn the_user_s_labels_cannot_be_read() {
        let tv = Tv::with(HelperConfig {
            inputs: vec![HelperInput::hdmi(HDMI, "HDMI 1")],
            ..HelperConfig::default()
        })
        .await;
        let (helper, _events) = tv.started().await;
        let inputs = within(helper.inputs()).await.expect("the inputs");
        assert_eq!(inputs.len(), 1);
        assert_eq!(inputs[0].label, "HDMI 1");
        assert_eq!((&inputs[0].custom_label, inputs[0].hidden), (&None, None));
    }
}

/// Requirement: The app in front is reported and its changes are pushed.
mod the_app_in_front_is_reported_and_its_changes_are_pushed {
    use super::*;

    const HOME: &str = "com.example.launcher/com.example.launcher.MainActivity";

    #[tokio::test]
    async fn another_app_is_opened() {
        let tv = Tv::with(HelperConfig::default()).await;
        let (helper, mut events) = tv.started().await;
        within(helper.watch(false, true)).await.expect("watched");
        assert_eq!(front(&mut events).await, (HOME.to_owned(), true));

        let video = HelperForeground::app("com.example.video", "com.example.video.Main");
        tv.adb.change_helper(video);
        let activity = "com.example.video/com.example.video.Main";
        assert_eq!(front(&mut events).await, (activity.to_owned(), true));
        // One line, and none while nothing changes: the next event is the next change.
        tokio::time::sleep(Duration::from_millis(1100)).await;
        tv.adb.change_helper(HelperForeground::app("", ""));
        assert_eq!(front(&mut events).await, (String::new(), true));
        // The request tells the same.
        let now = within(helper.foreground()).await.expect("answered");
        assert_eq!((now.activity, now.in_use), (None, true));
    }

    #[tokio::test]
    async fn the_tv_goes_to_standby() {
        let home = HelperConfig::default().foreground;
        let tv = Tv::with(HelperConfig::default()).await;
        let (helper, mut events) = tv.started().await;
        within(helper.watch(false, true)).await.expect("watched");
        assert!(front(&mut events).await.1);
        tv.adb.change_helper(home.in_standby());
        assert_eq!(front(&mut events).await, (HOME.to_owned(), false));
    }

    #[tokio::test]
    async fn nothing_was_asked_to_be_watched() {
        let tv = Tv::with(HelperConfig {
            apps: vec![video()],
            sessions: vec![song("A Title")],
            ..HelperConfig::default()
        })
        .await;
        let (helper, mut events) = tv.started().await;
        within(helper.apps()).await.expect("the apps");
        tv.adb.change_helper(HelperForeground::app("", ""));
        tv.adb.change_helper(song("Another Title"));
        let pushed = tokio::time::timeout(Duration::from_millis(1200), events.recv()).await;
        assert!(pushed.is_err(), "{pushed:?}");
    }
}

/// Requirement: Active media sessions are pushed with their metadata.
mod active_media_sessions_are_pushed_with_their_metadata {
    use super::*;

    /// The clock of the simulated TV at its start.
    const DAY: Duration = Duration::from_secs(24 * 3600);

    /// The session of a video, set at the start of the TV's clock.
    fn film(state: i32, position: i64, speed: f32) -> HelperSession {
        HelperSession {
            button: true,
            playback: Some(HelperPlayback {
                state,
                position,
                updated: 24 * 3600 * 1000,
                speed,
            }),
            duration: Some(5_400_000),
            title: Some("Der Film & 映画".to_owned()),
            artist: Some("Zoë".to_owned()),
            album: Some("100% Hits".to_owned()),
            subtitle: Some("Season 1 = Episode 3".to_owned()),
            artwork_address: Some("https://images.example.com/a.jpg?size=480&v=2".to_owned()),
            ..HelperSession::new("film", "com.example.video")
        }
    }

    /// Review finding M6: a caller that counts a position on needs the moment the line
    /// arrived, and had only the moment it took the event from the queue.
    #[tokio::test]
    async fn an_event_tells_when_its_line_arrived_and_not_when_the_caller_took_it() {
        let tv = Tv::with(HelperConfig {
            sessions: vec![film(3, 60_000, 1.0)],
            ..HelperConfig::default()
        })
        .await;
        let (helper, mut events) = tv.started().await;
        let before = tokio::time::Instant::now();
        within(helper.watch(true, false)).await.expect("watched");
        // The answer to a later request is behind the session's line: the task has read it.
        within(helper.foreground()).await.expect("answered");
        let read = tokio::time::Instant::now();
        // The caller comes 8 s later.
        let late = Duration::from_secs(8);
        skip(late).await;
        let (event, at) = within(events.recv_with_time()).await.expect("an event");
        assert!(matches!(event, Event::Media(_)), "{event:?}");
        assert!(before <= at && at <= read, "the time the line was read");
        assert!(at.elapsed() >= late);
    }

    #[tokio::test]
    async fn playback_starts() {
        let tv = Tv::with(HelperConfig {
            sessions: vec![HelperSession::new("idle", "com.example.idle")],
            ..HelperConfig::default()
        })
        .await;
        let (helper, mut events) = tv.started().await;
        within(helper.watch(true, false)).await.expect("watched");
        // What was active before comes first, with nothing its app did not set.
        let idle = media(&mut events).await;
        assert_eq!((idle.package.as_str(), idle.rank), ("com.example.idle", 0));
        assert_eq!(
            (idle.state, idle.position, idle.duration),
            (PlaybackState::Idle, None, None)
        );
        assert_eq!(
            (&idle.title, &idle.artwork, idle.button),
            (&None, &None, false)
        );
        tv.adb.change_helper(film(3, 1000, 1.0));

        let film = loop {
            // The new session comes before the other in the TV's order, whose rank changes.
            let session = media(&mut events).await;
            if session.package == "com.example.video" {
                break session;
            }
            assert_eq!((session.id, session.rank), (idle.id, 1));
        };
        assert_eq!((film.rank, film.button), (0, true));
        assert_eq!(film.state, PlaybackState::Playing);
        assert_eq!(film.title.as_deref(), Some("Der Film & 映画"));
        assert_eq!(film.artist.as_deref(), Some("Zoë"));
        assert_eq!(film.album.as_deref(), Some("100% Hits"));
        assert_eq!(film.subtitle.as_deref(), Some("Season 1 = Episode 3"));
        assert_eq!(film.duration, Some(Duration::from_secs(5400)));
        assert_eq!(
            film.artwork_address.as_deref(),
            Some("https://images.example.com/a.jpg?size=480&v=2")
        );
        let position = film.position.expect("a position");
        assert_eq!(position.as_set(), Duration::from_secs(1));
        assert_eq!(position.updated(), Some(DAY));
        // It went on since the app set it, by the TV's clock.
        let since = film.clock - DAY;
        assert!(since > Duration::ZERO);
        assert_eq!(film.position_now(), Some(Duration::from_secs(1) + since));
    }

    #[tokio::test]
    async fn playback_is_paused() {
        let tv = Tv::with(HelperConfig {
            sessions: vec![film(3, 1000, 1.0)],
            ..HelperConfig::default()
        })
        .await;
        let (helper, mut events) = tv.started().await;
        within(helper.watch(true, false)).await.expect("watched");
        let playing = media(&mut events).await;
        tv.adb.change_helper(film(2, 61_000, 0.0));
        let paused = media(&mut events).await;
        assert_eq!(paused.id, playing.id);
        assert_eq!(paused.state, PlaybackState::Paused);
        assert_eq!(paused.position_now(), Some(Duration::from_secs(61)));
        assert_eq!(paused.title, playing.title);
    }

    #[tokio::test]
    async fn the_app_is_closed() {
        let tv = Tv::with(HelperConfig {
            sessions: vec![film(3, 0, 1.0)],
            ..HelperConfig::default()
        })
        .await;
        let (helper, mut events) = tv.started().await;
        within(helper.watch(true, false)).await.expect("watched");
        let session = media(&mut events).await;
        let ended = HelperChange::SessionEnded("film".to_owned());
        tv.adb.change_helper(ended);
        assert_eq!(event(&mut events).await, Event::MediaGone(session.id));
        // The app is opened again: another session.
        tv.adb.change_helper(film(3, 0, 1.0));
        assert_ne!(media(&mut events).await.id, session.id);
    }

    #[tokio::test]
    async fn an_app_that_sets_its_state_very_often() {
        const CHANGES: i64 = 100;
        let tv = Tv::with(HelperConfig {
            sessions: vec![film(3, 0, 1.0)],
            // 50 times a second, for 2 seconds.
            steps: (1..=CHANGES)
                .map(|n| {
                    let after = Duration::from_millis(20) * u32::try_from(n).expect("a few");
                    HelperStep::new(after, film(3, n, 1.0))
                })
                .collect(),
            ..HelperConfig::default()
        })
        .await;
        let (helper, mut events) = tv.started().await;
        within(helper.watch(true, false)).await.expect("watched");
        let mut last = media(&mut events).await;
        let position = |session: &MediaSession| session.position.expect("a position").as_set();
        while position(&last) < Duration::from_millis(100) {
            let session = media(&mut events).await;
            // By the TV's clock, so a slow test machine does not matter: 4 lines a second.
            assert!(session.clock - last.clock >= Duration::from_millis(250));
            // With the state at that time, which is not one that is long over.
            assert!(position(&session) > position(&last));
            last = session;
        }
    }
}

/// Requirement: Events the caller does not take are bounded.
mod events_the_caller_does_not_take_are_bounded {
    use super::*;

    const SESSIONS: u32 = 8;
    /// 8 sessions change 5 times: 40 events.
    const ROUNDS: u32 = 5;

    /// The session `n` in the round `round`; every one has a line of the same length.
    fn session(n: u32, round: u32) -> HelperSession {
        HelperSession {
            title: Some(format!("round-{round}")),
            ..HelperSession::playing(&n.to_string(), &format!("com.example.app{n}"))
        }
    }

    /// The least a line of a session takes in the helper's output.
    fn line_len() -> usize {
        "- media id=1 rank=0 package=com.example.app1 state=3 position=0 updated=86400000 \
         now=86400000 speed=1 title=round-1\n"
            .len()
    }

    fn sessions(round: u32) -> impl Iterator<Item = HelperSession> {
        (1..=SESSIONS).map(move |n| session(n, round))
    }

    /// The bytes the helper wrote.
    fn written(record: &AdbRecord) -> usize {
        let run = record.helper_runs().last().expect("a run");
        record.writes_on(run.local).map(|sent| sent.len).sum()
    }

    /// Every session changes once, and the helper has written all of it if `wait`.
    async fn change_all(tv: &Tv, round: u32, wait: bool) {
        let before = written(&tv.adb.record());
        for session in sessions(round) {
            tv.adb.change_helper(session);
        }
        if wait {
            // The headers of up to 8 packets take less than a line.
            let all = before + line_len() * SESSIONS as usize;
            tv.record(|record| written(record) >= all).await;
        }
    }

    /// A TV whose 8 sessions are watched and known to the caller.
    async fn watched() -> (Tv, Helper, Events) {
        let tv = Tv::with(HelperConfig {
            sessions: sessions(0).collect(),
            ..HelperConfig::default()
        })
        .await;
        let (helper, mut events) = tv.started().await;
        within(helper.watch(true, false)).await.expect("watched");
        assert_round(&mut events, 0).await;
        (tv, helper, events)
    }

    /// The next 8 events are those of the round `round`, in the order of the sessions.
    async fn assert_round(events: &mut Events, round: u32) {
        for n in 1..=SESSIONS {
            let session = media(events).await;
            assert_eq!(session.id.number(), n, "in the round {round}");
            assert_eq!(session.title, Some(format!("round-{round}")));
        }
    }

    #[tokio::test]
    async fn the_caller_takes_no_events_while_nothing_is_asked() {
        let (tv, helper, mut events) = watched().await;
        for round in 1..=ROUNDS {
            // Those of the last round find the queue full: the TV holds the helper back.
            change_all(&tv, round, round < ROUNDS).await;
        }
        tokio::time::sleep(Duration::from_millis(300)).await;
        for round in 1..=ROUNDS {
            assert_round(&mut events, round).await;
        }
        assert!(within(helper.foreground()).await.is_ok());
        tv.assert_open().await;
    }

    #[tokio::test]
    async fn the_caller_takes_no_events_while_a_request_waits() {
        let (tv, helper, mut events) = watched().await;
        tv.adb.set_helper_fault(Some(HelperFault::NoAnswers));
        let changes = async {
            tv.read(2).await;
            for round in 1..=ROUNDS {
                change_all(&tv, round, true).await;
            }
            tv.adb.set_helper_fault(None);
        };
        let (front, ()) = within(async { tokio::join!(helper.foreground(), changes) }).await;
        assert!(front.expect("answered").in_use);
        for round in 1..=4 {
            assert_round(&mut events, round).await;
        }
        assert_eq!(event(&mut events).await, Event::Missed(SESSIONS));

        // A caller that asks to watch again receives the current state.
        within(helper.watch(true, false)).await.expect("watched");
        assert_round(&mut events, ROUNDS).await;
        tv.assert_open().await;
    }
}

/// Requirement: Artwork is named by a hash and delivered on request. That the image is a JPEG of
/// the cover, scaled to fit, is seen on a TV only.
mod artwork_is_named_by_a_hash_and_delivered_on_request {
    use super::*;

    fn track(title: &str, cover: &[u8]) -> HelperSession {
        HelperSession {
            artwork: Some(HelperImage::jpeg(480, 480, cover)),
            ..song(title)
        }
    }

    async fn watched(session: HelperSession) -> (Tv, Helper, Events, MediaSession) {
        let tv = Tv::with(HelperConfig {
            sessions: vec![session],
            ..HelperConfig::default()
        })
        .await;
        let (helper, mut events) = tv.started().await;
        within(helper.watch(true, false)).await.expect("watched");
        let session = media(&mut events).await;
        (tv, helper, events, session)
    }

    #[tokio::test]
    async fn a_new_track() {
        let cover = image_bytes(40_000);
        let (tv, helper, _events, session) = watched(track("One", &cover)).await;
        let artwork = session.artwork.expect("artwork");
        assert_eq!(artwork.size, cover.len());
        let image = within(helper.artwork(session.id, artwork.hash))
            .await
            .expect("the image");
        assert_eq!(
            (image.kind, image.format),
            (ImageKind::Artwork, ImageFormat::Jpeg)
        );
        assert_eq!((image.hash, image.bytes), (artwork.hash, cover.into()));
        let line = format!("2 artwork id={} hash={}", session.id, artwork.hash);
        assert_eq!(tv.adb.record().helper_lines[1..], [line]);
    }

    #[tokio::test]
    async fn the_same_artwork_again() {
        let cover = image_bytes(3000);
        let (tv, _helper, mut events, first) = watched(track("One", &cover)).await;
        tv.adb.change_helper(track("Two", &cover));
        let second = media(&mut events).await;
        assert_eq!(second.title.as_deref(), Some("Two"));
        assert!(second.artwork.is_some());
        assert_eq!(second.artwork, first.artwork);
        // The client asks for no image by itself.
        assert_eq!(tv.adb.record().helper_lines.len(), 1);
    }

    #[tokio::test]
    async fn the_artwork_changed_meanwhile() {
        let (tv, helper, mut events, first) = watched(track("One", &image_bytes(3000))).await;
        tv.adb.change_helper(track("Two", &image_bytes(4000)));
        let second = media(&mut events).await;
        let old = first.artwork.expect("artwork").hash;
        let new = second.artwork.expect("artwork").hash;
        assert_ne!(old, new);
        let gone = within(helper.artwork(first.id, old)).await;
        assert_eq!(request_error(gone), RequestError::Gone);
        assert!(within(helper.artwork(first.id, new)).await.is_ok());
    }
}

/// Requirement: The helper's lines and images are bounded and checked.
mod the_helper_s_lines_and_images_are_bounded_and_checked {
    use super::*;

    /// What a request for a banner ends the helper with under `fault`, with the connection open.
    async fn violation(fault: HelperFault) -> Violation {
        let tv = Tv::with(HelperConfig {
            apps: vec![video()],
            ..broken(fault)
        })
        .await;
        let (helper, mut events) = tv.started().await;
        let error = within(helper.image("com.example.video", None, AppImage::Banner))
            .await
            .expect_err("a protocol error");
        assert_eq!(within(helper.closed()).await, error);
        assert_eq!(within(events.recv()).await, Err(error.clone()));
        assert_eq!(tv.ended().await, (Some(ClosedBy::Client), None));
        tv.assert_open().await;
        match error {
            HelperError::Ended(Ended::Protocol(violation)) => violation,
            other => panic!("no protocol error: {other:?}"),
        }
    }

    #[tokio::test]
    async fn a_line_that_does_not_end() {
        let violation = violation(HelperFault::LineTooLong).await;
        assert_eq!(violation, Violation::LineTooLong);
    }

    #[tokio::test]
    async fn lines_in_pieces() {
        // The bytes of one message: a part of a line, or many lines.
        for size in [Some(1), Some(7), Some(100), None] {
            let mut app = video();
            app.banner = Some(HelperImage::png(320, 180, image_bytes(700)));
            let tv = Tv::with(HelperConfig {
                apps: vec![app.clone(), HelperApp::new("com.example.b", "b.Main", "Ü")],
                sessions: vec![song("Ein Lied")],
                message_size: size,
                ..HelperConfig::default()
            })
            .await;
            let (helper, mut events) = tv.started().await;
            let apps = within(helper.apps()).await.expect("the apps");
            let labels: Vec<&str> = apps.iter().map(|app| app.label.as_str()).collect();
            assert_eq!(labels, ["Example Video", "Ü"], "in {size:?}");
            let image = within(helper.image("com.example.video", None, AppImage::Banner))
                .await
                .expect("a banner");
            assert_eq!(image.bytes, image_bytes(700), "in {size:?}");
            within(helper.watch(true, true)).await.expect("watched");
            let session = media(&mut events).await;
            assert_eq!(session.title.as_deref(), Some("Ein Lied"));
            assert!(front(&mut events).await.1);
            tv.assert_open().await;
        }
    }

    #[tokio::test]
    async fn an_image_larger_than_announced() {
        let larger = violation(HelperFault::ImageLargerThanAnnounced).await;
        assert_eq!(larger, Violation::Image("more bytes than announced"));
        // Over the limit it is not taken at all, and one with another hash is not delivered.
        let over = violation(HelperFault::ImageOverLimit).await;
        assert_eq!(over, Violation::Malformed("image"));
        let other = violation(HelperFault::ImageWrongHash).await;
        assert!(matches!(other, Violation::Image(what) if what.contains("hash")));
    }

    #[tokio::test]
    async fn too_many_requests() {
        let tv = Tv::with(HelperConfig {
            apps: vec![video()],
            ..broken(HelperFault::NoAnswers)
        })
        .await;
        let (helper, _events) = tv.started().await;
        assert_eq!(REQUESTS_MAX, 4);
        let four = async {
            tokio::join!(
                helper.apps(),
                helper.inputs(),
                helper.foreground(),
                helper.watch(false, false)
            )
        };
        let fifth = async {
            tv.read(4).await;
            let fifth = helper.apps().await;
            assert_eq!(request_error(fifth), RequestError::Busy);
            tv.adb.set_helper_fault(None);
        };
        let ((apps, inputs, front, watch), ()) = within(async { tokio::join!(four, fifth) }).await;
        // The four are answered, each with its own answer.
        assert_eq!(apps.expect("apps").len(), 1);
        assert_eq!(inputs, Ok(Vec::new()));
        assert!(front.expect("the app in front").in_use);
        assert_eq!(watch, Ok(()));
        // Nothing was sent for the fifth.
        assert_eq!(
            tv.adb.record().helper_lines,
            [
                "1 apps",
                "2 inputs",
                "3 foreground",
                "4 watch media=0 foreground=0"
            ]
        );
    }

    #[tokio::test]
    async fn other_lines_that_break_the_protocol() {
        let violated = violation(HelperFault::NotPrintable).await;
        assert_eq!(violated, Violation::NotPrintable);
        let violated = violation(HelperFault::UnknownAnswer).await;
        assert_eq!(violated, Violation::NotOpen("ok"));
    }
}

/// Requirement: Names and texts of the TV are checked and do not end the helper. The helper, and
/// so the simulated one, writes no name its client would not take; the scenarios in which a
/// client reads such a line all the same are played by a script, in `helper_client.rs` (its
/// module of the same name).
mod names_and_texts_of_the_tv_are_checked_and_do_not_end_the_helper {
    use super::*;

    #[tokio::test]
    async fn a_title_with_control_characters() {
        let mut song = HelperSession::playing("song", "com.example.music");
        song.title = Some("Two\nLines \u{1b}[2J\u{7}".to_owned());
        song.artist = Some("Tab\tbed".to_owned());
        let mut app = HelperApp::new("com.example.tv", "com.example.tv.Main", "Two\r\nLines");
        app.banner = None;
        let mut input = HelperInput::hdmi("com.example/.Hdmi/HW1", "HDMI\u{0}1");
        input.custom_label = Some("My\u{9b}Box".to_owned());
        let tv = Tv::with(HelperConfig {
            apps: vec![app],
            inputs: vec![input],
            sessions: vec![song],
            ..HelperConfig::default()
        })
        .await;
        let (helper, mut events) = tv.started().await;
        // The helper wrote them as the TV has them.
        let apps = within(helper.apps()).await.expect("the apps");
        assert_eq!(apps[0].label, "Two  Lines");
        let inputs = within(helper.inputs()).await.expect("the inputs");
        assert_eq!(inputs[0].label, "HDMI 1");
        assert_eq!(inputs[0].custom_label.as_deref(), Some("My Box"));
        within(helper.watch(true, false)).await.expect("watched");
        let Ok(Event::Media(session)) = within(events.recv()).await else {
            panic!("no session");
        };
        assert_eq!(session.title.as_deref(), Some("Two Lines  [2J "));
        assert_eq!(session.artist.as_deref(), Some("Tab bed"));
        assert_eq!(helper.unread(), 0);
    }

    /// What the scenarios "An app with a package that is no name" and "An app in front without
    /// an activity" are on a TV with this helper: nothing the client has to leave out.
    #[tokio::test]
    async fn the_helper_writes_no_name_its_client_would_not_take() {
        let odd = ["com.example tv", "com.example/tv", "com.example.tv\n", ""];
        let mut apps: Vec<HelperApp> = odd
            .iter()
            .map(|package| HelperApp::new(package, "com.example.Main", "odd"))
            .collect();
        apps.push(HelperApp::new(
            "com.example.tv",
            "com.example.tv.Main",
            "TV",
        ));
        let tv = Tv::with(HelperConfig {
            apps,
            inputs: vec![
                HelperInput::hdmi("com.example/.Hdmi/HW1\u{1b}", "odd"),
                HelperInput::hdmi("com.example/.Hdmi/HW2", "HDMI 2"),
            ],
            foreground: HelperForeground::app("com.example.tv", ""),
            sessions: vec![
                HelperSession::playing("odd", "com.example\n.music"),
                HelperSession::playing("song", "com.example.music"),
            ],
            ..HelperConfig::default()
        })
        .await;
        let (helper, mut events) = tv.started().await;
        let apps = within(helper.apps()).await.expect("the apps");
        assert_eq!(apps.len(), 1);
        assert_eq!(apps[0].component.package(), "com.example.tv");
        let inputs = within(helper.inputs()).await.expect("the inputs");
        assert_eq!(inputs.len(), 1);
        assert_eq!(inputs[0].id, "com.example/.Hdmi/HW2");
        let front = within(helper.foreground()).await.expect("the app in front");
        assert!(front.activity.is_none() && front.in_use);
        within(helper.watch(true, false)).await.expect("watched");
        let Ok(Event::Media(session)) = within(events.recv()).await else {
            panic!("no session");
        };
        assert_eq!(session.package, "com.example.music");
        // Left out by the helper, so the client had nothing to leave out.
        assert_eq!(helper.unread(), 0);
        tv.assert_open().await;
    }
}

/// Requirement: The end of the helper says what to do next.
mod the_end_of_the_helper_says_what_to_do_next {
    use super::*;

    #[tokio::test]
    async fn the_tv_kills_the_helper() {
        let tv = Tv::with(broken(HelperFault::ExitAfterLines {
            lines: 2,
            exit_code: 137,
            error_text: "Killed\n".to_owned(),
        }))
        .await;
        let (helper, mut events) = tv.started().await;
        within(helper.watch(false, true)).await.expect("watched");
        assert!(front(&mut events).await.1);

        let open = async { tokio::join!(helper.apps(), helper.inputs()) };
        let (apps, inputs) = within(open).await;
        let reason = apps.expect_err("ended");
        assert_eq!(reason.kind(), HelperErrorKind::Ended);
        assert_eq!(reason.exit_code(), Some(137));
        let text = reason.error_text().expect("an error text");
        assert_eq!(text.as_bytes(), b"Killed\n");
        assert_eq!(inputs, Err(reason.clone()));
        assert_eq!(within(events.recv()).await, Err(reason.clone()));
        assert_eq!(within(helper.closed()).await, reason);

        // The client starts nothing.
        let commands = tv.commands().len();
        skip(Duration::from_secs(60)).await;
        assert_eq!(tv.commands().len(), commands);
        assert_eq!(tv.adb.record().helper_runs().count(), 1);
        tv.assert_open().await;
    }

    /// Android's daemon sends the rest without waiting and closes the stream, while a line is
    /// still on its way: that line fails before the rest is read, and the code is told all the
    /// same.
    #[tokio::test]
    async fn the_exit_code_is_told_also_when_a_line_failed_before_it_was_read() {
        let config = HelperConfig {
            // The error text and the exit code come in many messages.
            message_size: Some(16),
            ..broken(HelperFault::ExitAfterLines {
                lines: 1,
                exit_code: 137,
                error_text: "Killed by the system\n".repeat(10),
            })
        };
        let tv = Tv::with(config).await;
        tv.adb.set_sends_the_rest_at_once(true);
        let (helper, mut events) = tv.started().await;
        let open = async { tokio::join!(helper.apps(), helper.inputs(), helper.foreground()) };
        let (apps, inputs, foreground) = within(open).await;
        let reason = apps.expect_err("ended");
        assert_eq!(reason.exit_code(), Some(137), "{reason:?}");
        let text = reason.error_text().expect("an error text");
        assert_eq!(text.as_bytes().len(), 210);
        assert_eq!(inputs, Err(reason.clone()));
        assert_eq!(foreground.expect_err("ended"), reason);
        assert_eq!(within(events.recv()).await, Err(reason));
        tv.assert_open().await;
    }

    #[tokio::test]
    async fn the_helper_stops_answering() {
        let tv = Tv::with(broken(HelperFault::NoAnswers)).await;
        let (helper, _events) = tv.started().await;
        let limit = async {
            tv.read(1).await;
            skip(ANSWER_TIME).await;
        };
        let (answer, ()) = within(async { tokio::join!(helper.apps(), limit) }).await;
        let expected = HelperError::Ended(Ended::NoAnswer {
            request: "apps",
            limit: ANSWER_TIME,
        });
        assert_eq!(answer, Err(expected.clone()));
        assert_eq!(within(helper.closed()).await, expected);
        assert_eq!(tv.ended().await, (Some(ClosedBy::Client), None));
        tv.assert_open().await;
    }

    /// A Philips TV in #292: what it wrote came up to 9 s late again and again, and one pause of
    /// more than 12 s ended the helper while the connection did not count as lost yet. How long a TV may be
    /// silent is the connection's to say.
    #[tokio::test]
    async fn a_tv_that_pauses_for_less_than_the_connection_allows_keeps_the_helper() {
        const PAUSE: Duration = Duration::from_secs(20);
        let config = HelperConfig {
            apps: vec![video()],
            ..HelperConfig::default()
        };
        let tv = Tv::with(config).await;
        let (helper, _events) = tv.started().await;
        assert_eq!(within(helper.apps()).await.expect("the apps").len(), 1);

        tv.adb.set_paused(true);
        let pause = async {
            tv.read(2).await;
            skip(PAUSE).await;
            tv.adb.set_paused(false);
        };
        let (apps, ()) = within(async { tokio::join!(helper.apps(), pause) }).await;
        assert_eq!(apps.expect("the answer after the pause").len(), 1);
        assert_eq!(tv.adb.record().helpers_running(), 1);
        assert_eq!(tv.adb.record().helper_runs().count(), 1);
        tv.assert_open().await;
    }

    /// The same for a pause that begins just before the client's `ping`.
    #[tokio::test]
    async fn a_pause_at_the_ping_keeps_the_helper() {
        let tv = Tv::with(HelperConfig::default()).await;
        let (helper, _events) = tv.started().await;
        // The last round trip before the ping, so the silence starts a few seconds before it.
        skip(PING_AFTER - Duration::from_secs(2)).await;
        tv.adb.set_paused(true);
        skip(Duration::from_secs(2)).await;
        let lines = tv.read(1).await;
        assert!(lines[0].ends_with(" ping"), "{lines:?}");
        skip(Duration::from_secs(12)).await;
        tv.adb.set_paused(false);
        assert_eq!(within(helper.apps()).await, Ok(Vec::new()));
        assert_eq!(tv.adb.record().helper_runs().count(), 1);
        tv.assert_open().await;
    }

    /// A TV that stays silent is a lost connection, and not a helper that hangs: the owner
    /// connects again, and does not start a helper on a connection that is gone.
    #[tokio::test]
    async fn a_tv_that_stays_silent_ends_the_connection_and_not_only_the_helper() {
        let tv = Tv::with(HelperConfig::default()).await;
        let (helper, _events) = tv.started().await;
        tv.adb.set_paused(true);
        let silence = async {
            tv.read(1).await;
            skip(IDLE_LIMIT).await;
        };
        let (apps, ()) = within(async { tokio::join!(helper.apps(), silence) }).await;
        let lost = HelperError::Connection(Error::Idle(IDLE_LIMIT));
        assert_eq!(apps, Err(lost.clone()));
        assert_eq!(within(helper.closed()).await, lost);
    }

    #[tokio::test]
    async fn the_owner_closes_the_helper() {
        let tv = Tv::with(broken(HelperFault::NoAnswers)).await;
        let (helper, _events) = tv.started().await;
        let close = async {
            tv.read(1).await;
            // The helper does not answer the `bye` either: it has 2 s.
            tokio::join!(helper.close(), async {
                tv.read(2).await;
                skip(CLOSE_TIME).await;
            });
        };
        let (answer, ()) = within(async { tokio::join!(helper.apps(), close) }).await;
        assert_eq!(answer, Err(HelperError::Closed));
        assert_eq!(HelperError::Closed.kind(), HelperErrorKind::Closed);
        assert_eq!(tv.adb.record().helper_lines, ["1 apps", "2 bye"]);
        assert_eq!(tv.ended().await, (Some(ClosedBy::Client), None));
        tv.assert_open().await;
    }
}

/// What the client promises beyond the scenarios (the module documentation of `helper`).
mod the_client {
    use super::*;

    #[tokio::test]
    async fn a_watch_that_is_changed() {
        let tv = Tv::with(HelperConfig {
            sessions: vec![song("One")],
            ..HelperConfig::default()
        })
        .await;
        let (helper, mut events) = tv.started().await;
        within(helper.watch(true, true)).await.expect("watched");
        let first = media(&mut events).await;
        assert!(front(&mut events).await.1);

        // Asked again, the current state comes again, though nothing changed.
        within(helper.watch(true, true)).await.expect("watched");
        let again = [event(&mut events).await, event(&mut events).await];
        let sessions = again.iter().filter_map(|event| match event {
            Event::Media(session) => Some((session.id, session.title.clone())),
            _ => None,
        });
        assert_eq!(
            sessions.collect::<Vec<_>>(),
            [(first.id, first.title.clone())]
        );
        assert!(again.iter().any(|e| matches!(e, Event::Foreground(_))));

        // Without the media: the change of the session is not told.
        within(helper.watch(false, true)).await.expect("watched");
        assert!(front(&mut events).await.1);
        tv.adb.change_helper(song("Two"));
        tv.adb
            .change_helper(HelperConfig::default().foreground.in_standby());
        assert!(!front(&mut events).await.1);

        within(helper.watch(false, false)).await.expect("watched");
        tv.adb.change_helper(HelperConfig::default().foreground);
        let pushed = tokio::time::timeout(Duration::from_millis(1200), events.recv()).await;
        assert!(pushed.is_err(), "{pushed:?}");
    }

    #[tokio::test]
    async fn the_place_of_a_request_that_was_given_up_is_free_after_its_answer() {
        let tv = Tv::with(HelperConfig {
            apps: vec![video()],
            ..broken(HelperFault::NoAnswers)
        })
        .await;
        let (helper, _events) = tv.started().await;
        let four = async {
            tokio::join!(
                helper.apps(),
                helper.apps(),
                helper.foreground(),
                helper.image("com.example.video", None, AppImage::Banner)
            )
        };
        tokio::select! {
            answers = four => panic!("answered: {answers:?}"),
            lines = tv.read(4) => assert_eq!(lines.len(), 4),
        }
        // Given up, and their places taken until the helper answered them.
        let refused = within(helper.inputs()).await;
        assert_eq!(request_error(refused), RequestError::Busy);
        tv.adb.set_helper_fault(None);
        let inputs = within(async {
            loop {
                match helper.inputs().await {
                    Err(HelperError::Request(RequestError::Busy)) => {
                        tokio::time::sleep(Duration::from_millis(5)).await;
                    }
                    other => break other,
                }
            }
        })
        .await;
        // It got its own answer, not one of those before.
        assert_eq!(inputs, Ok(Vec::new()));
        let four = async {
            tokio::join!(
                helper.apps(),
                helper.inputs(),
                helper.foreground(),
                helper.apps()
            )
        };
        let (apps, inputs, front, again) = within(four).await;
        assert!(apps.is_ok() && inputs.is_ok() && front.is_ok() && again.is_ok());
        tv.assert_open().await;
    }

    #[tokio::test]
    async fn a_request_that_is_dropped_while_it_is_queued_is_not_made() {
        let tv = Tv::with(HelperConfig::default()).await;
        let (helper, _events) = tv.started().await;
        // Asked and given up before the helper's task ran.
        tokio::select! {
            biased;
            answer = helper.apps() => panic!("answered: {answer:?}"),
            () = std::future::ready(()) => {}
        }
        assert!(within(helper.foreground()).await.is_ok());
        assert_eq!(tv.adb.record().helper_lines, ["1 foreground"]);
    }

    #[tokio::test]
    async fn a_line_is_written_again_when_the_connection_is_busy() {
        let tv = Tv::with(HelperConfig::default()).await;
        let (helper, _events) = tv.started().await;
        // The helper's task runs behind the callers of a burst, and finds the queue of the
        // connection full, unless the connection's task was about to run anyway: so more than
        // one attempt.
        let mut waited = Duration::ZERO;
        for _ in 0..20 {
            tokio::time::sleep(Duration::from_millis(5)).await;
            let shells = (0..REQUEST_QUEUE).map(|_| {
                let requests = tv.requests.clone();
                Box::pin(async move { requests.shell("echo x", CommandLimits::default()).await })
            });
            let started = tokio::time::Instant::now();
            let asked = async {
                let front = helper.foreground().await;
                (front, started.elapsed())
            };
            let ((front, time), _) =
                within(async { tokio::join!(asked, all(shells.collect())) }).await;
            assert!(front.is_ok(), "{front:?}");
            waited = waited.max(time);
            if waited >= Duration::from_millis(100) {
                break;
            }
        }
        assert!(
            waited >= Duration::from_millis(100),
            "the connection was never busy"
        );
        tv.assert_open().await;
    }

    /// Polls all of `futures` in one go, and returns their outputs.
    async fn all<F: Future + Unpin>(mut futures: Vec<F>) -> Vec<F::Output> {
        let mut outputs: Vec<Option<F::Output>> = futures.iter().map(|_| None).collect();
        std::future::poll_fn(move |context| {
            for (future, output) in futures.iter_mut().zip(&mut outputs) {
                if output.is_none()
                    && let std::task::Poll::Ready(value) = std::pin::Pin::new(future).poll(context)
                {
                    *output = Some(value);
                }
            }
            if outputs.iter().all(Option::is_some) {
                std::task::Poll::Ready(outputs.iter_mut().filter_map(Option::take).collect())
            } else {
                std::task::Poll::Pending
            }
        })
        .await
    }

    #[tokio::test]
    async fn a_line_the_tv_does_not_take_ends_the_helper_and_not_the_connection() {
        let tv = Tv::with(broken(HelperFault::NotReading)).await;
        let (helper, _events) = tv.started().await;
        let limit = async {
            let there = |record: &AdbRecord| {
                record
                    .helper_runs()
                    .any(|run| run.stdin.ends_with(b"foreground\n"))
            };
            tv.record(there).await;
            skip(ANSWER_TIME).await;
        };
        let (answer, ()) = within(async { tokio::join!(helper.foreground(), limit) }).await;
        // The limit of the answer runs as long as that of the line, and began before it.
        let expected = HelperError::Ended(Ended::NoAnswer {
            request: "foreground",
            limit: ANSWER_TIME,
        });
        assert_eq!(answer, Err(expected));
        assert_eq!(tv.ended().await, (Some(ClosedBy::Client), None));
        assert!(tv.adb.record().helper_lines.is_empty());
        tv.assert_open().await;
    }

    #[tokio::test]
    async fn an_image_and_events_at_the_same_time() {
        let tv = Tv::with(HelperConfig {
            apps: vec![HelperApp {
                banner: Some(HelperImage::png(320, 180, image_bytes(IMAGE_MAX))),
                ..video()
            }],
            sessions: vec![song("0")],
            ..HelperConfig::default()
        })
        .await;
        let (helper, mut events) = tv.started().await;
        within(helper.watch(true, false)).await.expect("watched");
        assert_eq!(media(&mut events).await.title.as_deref(), Some("0"));
        for n in 1..=3 {
            tv.adb.change_helper(song(&n.to_string()));
            let image = helper.image("com.example.video", None, AppImage::Banner);
            let (image, session) = within(async { tokio::join!(image, media(&mut events)) }).await;
            assert_eq!(image.expect("a banner").bytes.len(), IMAGE_MAX);
            assert_eq!(session.title, Some(n.to_string()));
        }
    }
}
