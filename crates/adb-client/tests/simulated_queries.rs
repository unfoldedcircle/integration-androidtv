//! The queries of the TV's shell against the simulated ADB device of `fake-tv` (task 1.7 of the
//! change adb-helper): the outputs of five devices, each of the four results of a query, and the
//! scenarios of the spec delta `adb-device-info` that need the client. The other scenarios are
//! unit tests of the parsers in `src/core/query/`.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.
//!
//! The fixtures are described in `tests/data/query/README.md`.

use std::time::Duration;

use adb_client::core::query::{self, FOREGROUND_OUTPUT_LIMIT, QUERY_TIME, Query};
use adb_client::query::{
    Product, QueryError, apps, foreground, input_labels, inputs, media, product,
};
use adb_client::{
    Client, Error, ErrorKind, InputKind, Key, Options, PlaybackState, Requests, Wakefulness,
};
use fake_tv::adb::{AdbConfig, ClosedBy, Script, SimulatedAdb};

/// The test key; see `tests/data/README.md`.
const KEY: &str = include_str!("data/rsa-2048-test-key.pem");
/// More than every time a test skips, so a test that hangs fails instead.
const TEST_LIMIT: Duration = Duration::from_secs(120);

const FOREGROUND: Query = query::foreground::QUERY;
const MEDIA: Query = query::media::QUERY;
const INPUTS: Query = query::inputs::QUERY;
const APPS: Query = query::apps::QUERY;
const LABELS: Query = query::input_labels::QUERY;
const PRODUCT: Query = query::product::QUERY;

macro_rules! fixture {
    ($name:literal) => {
        include_str!(concat!("data/query/", $name, ".txt"))
    };
}

/// The future's output, or the failure of a test that hangs.
async fn within<T>(future: impl Future<Output = T>) -> T {
    tokio::time::timeout(TEST_LIMIT, future)
        .await
        .expect("done in time")
}

/// A simulated TV and a connection to it.
struct Tv {
    adb: SimulatedAdb,
    client: Client,
    requests: Requests,
}

impl Tv {
    async fn start(config: AdbConfig) -> Self {
        let adb = SimulatedAdb::start(config).await;
        let options = Options::new(Key::from_pem(KEY).expect("the test key"));
        let client = within(Client::connect(adb.address(), adb.port(), options))
            .await
            .expect("connects");
        let requests = client.requests();
        Self {
            adb,
            client,
            requests,
        }
    }

    /// A TV that answers `query` with `output`.
    async fn answering(query: Query, output: &str) -> Self {
        let tv = Self::start(AdbConfig::default()).await;
        tv.prints(query, output);
        tv
    }

    /// From now on it answers `query` with `output`.
    fn prints(&self, query: Query, output: &str) {
        self.adb.set_command(query.command, Script::output(output));
    }

    /// The connection still works: a short command runs.
    async fn assert_open(&self) {
        let output = within(self.requests.shell("echo hello", FOREGROUND.limits()))
            .await
            .expect("an output");
        assert_eq!(output.stdout, b"hello\n");
    }
}

/// The result of each query, without its value.
async fn each(requests: &Requests) -> [(Query, Result<(), QueryError>); 6] {
    [
        (FOREGROUND, within(foreground(requests)).await.map(drop)),
        (MEDIA, within(media(requests)).await.map(drop)),
        (INPUTS, within(inputs(requests)).await.map(drop)),
        (APPS, within(apps(requests)).await.map(drop)),
        (LABELS, within(input_labels(requests)).await.map(drop)),
        (PRODUCT, within(product(requests)).await.map(drop)),
    ]
}

mod the_value_of_a_query {
    use super::*;

    #[tokio::test]
    async fn the_app_in_front_and_the_wakefulness() {
        let tv = Tv::answering(FOREGROUND, fixture!("foreground-hisense-input")).await;
        let value = within(foreground(&tv.requests)).await.expect("a value");
        let activity = value.activity.expect("an activity");
        assert_eq!(activity.package(), "com.vt.tv.tvcenter");
        assert_eq!(activity.activity(), "com.vt.tv.tvcenter.LiveTVMainActivity");
        assert_eq!(value.wakefulness, Wakefulness::Awake);
    }

    /// Requirement: The app in front is read with the TV's wakefulness.
    #[tokio::test]
    async fn the_tv_is_in_standby() {
        let tv = Tv::answering(FOREGROUND, fixture!("foreground-asleep")).await;
        let value = within(foreground(&tv.requests)).await.expect("a value");
        assert!(value.activity.is_some());
        assert_eq!(value.wakefulness, Wakefulness::Asleep);
        assert!(!value.wakefulness.in_use());
    }

    #[tokio::test]
    async fn the_media_sessions_with_the_clock() {
        let tv = Tv::answering(MEDIA, fixture!("media-onn-playing")).await;
        let value = within(media(&tv.requests)).await.expect("a value");
        assert_eq!(value.sessions.len(), 5);
        let session = &value.sessions[0];
        assert!(session.button);
        assert_eq!(session.state, Some(PlaybackState::Playing));
        assert_eq!(session.title.as_deref(), Some("This Bridge Is Too Long"));
        // 23 ms at 266.441 s, and the clock is at 270.44 s.
        assert_eq!(
            session.position_at(value.clock),
            Some(Duration::from_millis(4022))
        );
    }

    #[tokio::test]
    async fn the_inputs_and_the_one_being_shown() {
        let tv = Tv::answering(INPUTS, fixture!("inputs-sony-input")).await;
        let value = within(inputs(&tv.requests)).await.expect("a value");
        let shown = value
            .inputs
            .iter()
            .find(|input| Some(&input.id) == value.shown.as_ref())
            .expect("an input is shown");
        assert_eq!((shown.kind, shown.port), (InputKind::Hdmi, Some(3)));
        assert_eq!(shown.device.as_deref(), Some("Example Box"));
    }

    #[tokio::test]
    async fn the_apps_of_the_launcher() {
        let tv = Tv::answering(APPS, fixture!("apps-philips")).await;
        let value = within(apps(&tv.requests)).await.expect("a value");
        assert_eq!(value.activities.len(), 8);
        assert_eq!(value.activities[7].package(), "com.example.14");
    }

    /// Requirement: The user's labels of the inputs and the hidden inputs are read. The labels
    /// are those of the inputs the query of the inputs lists.
    #[tokio::test]
    async fn an_input_the_user_named_and_one_the_user_hid() {
        let tv = Tv::answering(LABELS, fixture!("input-labels")).await;
        tv.prints(INPUTS, fixture!("inputs-sony-input"));
        let labels = within(input_labels(&tv.requests)).await.expect("a value");
        let inputs = within(inputs(&tv.requests)).await.expect("a value");
        let shown = inputs.shown.expect("an input is shown");
        assert_eq!(labels.label(&shown), Some("Games console"));
        let hidden = |id: &&str| labels.is_hidden(id);
        let ids = inputs.inputs.iter().map(|input| input.id.as_str());
        assert_eq!(ids.filter(hidden).count(), 2);
    }

    /// Requirement: The manufacturer and the model are read.
    #[tokio::test]
    async fn the_manufacturer_and_the_model() {
        let output = "manufacturer TPV\nmodel 2021/22 Philips UHD Android TV\n";
        let tv = Tv::answering(PRODUCT, output).await;
        let value = within(product(&tv.requests)).await.expect("a value");
        assert_eq!(value, Product::new("TPV", "2021/22 Philips UHD Android TV"));
    }

    /// A TV without `shell_v2` prints through a terminal: line ends are `\r\n`, and there is no
    /// exit code.
    #[tokio::test]
    async fn on_a_tv_without_shell_v2() {
        let tv = Tv::start(AdbConfig::default().without_shell_v2()).await;
        tv.prints(FOREGROUND, fixture!("foreground-shield-home"));
        tv.prints(MEDIA, fixture!("media-shield-playing"));
        tv.prints(INPUTS, fixture!("inputs-shield-home"));
        tv.prints(APPS, fixture!("apps-shield"));
        tv.prints(LABELS, "labels\nnull\nhidden\nnull\n");
        let front = within(foreground(&tv.requests)).await.expect("a value");
        assert_eq!(
            front.activity.expect("an activity").package(),
            "com.google.android.tvlauncher"
        );
        let sessions = within(media(&tv.requests)).await.expect("a value").sessions;
        assert_eq!(
            sessions[0].subtitle.as_deref(),
            Some("Beispiel Berichte & Hintergründe")
        );
        assert_eq!(
            within(inputs(&tv.requests))
                .await
                .expect("a value")
                .inputs
                .len(),
            2
        );
        let labels = within(input_labels(&tv.requests)).await.expect("a value");
        assert!(labels.labels.is_empty() && labels.hidden.is_empty());
        assert_eq!(
            within(apps(&tv.requests))
                .await
                .expect("a value")
                .activities
                .len(),
            7
        );
    }

    /// The exit code is not used: a `grep` without a match ends with 1.
    #[tokio::test]
    async fn with_another_exit_code() {
        let tv = Tv::start(AdbConfig::default()).await;
        tv.adb.set_command(
            FOREGROUND.command,
            Script::answer("  ResumedActivity: null\n", "an error text\n", 1),
        );
        let value = within(foreground(&tv.requests)).await.expect("a value");
        assert_eq!(value.activity, None);
        assert_eq!(value.wakefulness, Wakefulness::Unknown);
    }
}

/// Requirement: Output that is not recognised is told apart from nothing.
mod output_that_is_not_recognised_is_told_apart_from_nothing {
    use super::*;

    #[tokio::test]
    async fn another_print_form() {
        let tv = Tv::start(AdbConfig::default()).await;
        for query in [FOREGROUND, MEDIA, INPUTS, APPS, LABELS, PRODUCT] {
            tv.prints(query, "Something else\n  value=1\n");
        }
        for (query, result) in each(&tv.requests).await {
            assert_eq!(result, Err(QueryError::Unrecognised { query: query.name }));
        }
        tv.assert_open().await;
    }

    /// The simulated TV does not have the programs: its shell says so on the error output.
    #[tokio::test]
    async fn a_tv_without_the_service() {
        let tv = Tv::start(AdbConfig::default()).await;
        for (query, result) in each(&tv.requests).await {
            assert_eq!(
                result,
                Err(QueryError::Unrecognised { query: query.name }),
                "{}",
                query.name
            );
        }
    }

    #[tokio::test]
    async fn no_session() {
        let tv = Tv::answering(
            MEDIA,
            "uptime 5.00 9.00\n  Sessions Stack - have 0 sessions:\n",
        );
        let tv = tv.await;
        let value = within(media(&tv.requests)).await.expect("a value");
        assert!(value.sessions.is_empty());
        assert_eq!(value.clock, Some(Duration::from_secs(5)));
    }
}

/// Requirement: Queries are fixed, read-only and bounded.
mod queries_are_fixed_read_only_and_bounded {
    use super::*;

    #[tokio::test]
    async fn too_much_output() {
        let tv = Tv::start(AdbConfig::default()).await;
        for query in [FOREGROUND, MEDIA, INPUTS, APPS, LABELS, PRODUCT] {
            // Every line is a known one, so only the limit can fail the query.
            let line = "  mWakefulness=Awake\n";
            tv.prints(query, &line.repeat(query.output / line.len() + 1));
        }
        for (query, result) in each(&tv.requests).await {
            let limit = query.output;
            assert_eq!(
                result,
                Err(QueryError::Cut {
                    query: query.name,
                    limit
                })
            );
        }
        tv.assert_open().await;
    }

    #[tokio::test]
    async fn output_up_to_the_limit() {
        let line = "  mWakefulness=Awake\n";
        let mut output = line.repeat(FOREGROUND_OUTPUT_LIMIT / line.len());
        output += &" ".repeat(FOREGROUND_OUTPUT_LIMIT - output.len());
        let tv = Tv::answering(FOREGROUND, &output).await;
        let value = within(foreground(&tv.requests)).await.expect("a value");
        assert_eq!(value.wakefulness, Wakefulness::Awake);
    }

    #[tokio::test]
    async fn a_long_title() {
        let output = fixture!("media-hisense-playing").replace("Tuning", &"T".repeat(1000));
        let tv = Tv::answering(MEDIA, &output).await;
        let value = within(media(&tv.requests)).await.expect("a value");
        assert_eq!(value.sessions[0].title, Some("T".repeat(200)));
        assert!(value.truncated);
    }

    #[tokio::test]
    async fn each_is_one_fixed_command() {
        let tv = Tv::start(AdbConfig::default()).await;
        let _ = each(&tv.requests).await;
        let record = tv.adb.record();
        let commands: Vec<&str> = record
            .streams
            .iter()
            .map(|stream| stream.command.as_str())
            .collect();
        assert_eq!(
            commands,
            [
                FOREGROUND.command,
                MEDIA.command,
                INPUTS.command,
                APPS.command,
                LABELS.command,
                PRODUCT.command
            ]
        );
    }
}

mod the_error_of_the_client {
    use super::*;

    #[tokio::test]
    async fn no_answer_in_10_seconds() {
        let tv = Tv::start(AdbConfig::default()).await;
        tv.adb.set_command(MEDIA.command, Script::Endless);
        let requests = tv.requests.clone();
        let query = tokio::spawn(async move { media(&requests).await });
        within(
            tv.adb
                .wait_for(|record| record.stream_of(MEDIA.command).is_some()),
        )
        .await;
        tokio::time::pause();
        tokio::time::advance(QUERY_TIME).await;
        tokio::time::resume();
        let error = within(query).await.expect("runs").expect_err("no answer");
        let QueryError::Client(error) = error else {
            panic!("{error:?}");
        };
        assert_eq!(error.kind(), ErrorKind::NoAnswer);
        let record = within(tv.adb.wait_for(|record| {
            record
                .stream_of(MEDIA.command)
                .is_some_and(|stream| stream.closed_by.is_some())
        }))
        .await;
        let stream = record.stream_of(MEDIA.command).expect("started");
        assert_eq!(stream.closed_by, Some(ClosedBy::Client));
        tv.assert_open().await;
    }

    #[tokio::test]
    async fn the_connection_ended() {
        let tv = Tv::start(AdbConfig::default()).await;
        let Tv {
            adb,
            client,
            requests,
        } = tv;
        client.close().await;
        for (_, result) in each(&requests).await {
            assert_eq!(result, Err(QueryError::Client(Error::Closed)));
        }
        assert!(adb.record().streams.is_empty());
    }
}
