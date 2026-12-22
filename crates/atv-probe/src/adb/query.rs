//! `adb foreground`, `media`, `inputs` and `apps`: what the TV's shell tells, with the queries of
//! `adb-client` (design D2 to D6 and D19 of the change adb-helper).
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.
//!
//! Each prints the time a query took and its result in words. An output the crate does not
//! recognise is an error that names the command and the file of `adb report` to attach.

use std::io::Write;
use std::time::Duration;

use adb_client::query::{self, InputLabels, Inputs, Media, MediaSession, QueryError};
use adb_client::{InputKind, InputState, PlaybackState, Requests, Wakefulness};
use tokio::time::Instant;

use super::{Files, Tv, connect, failed, header, one_line};
use crate::Error;

/// The files of `adb report` with what a query reads, and the command of the probe that asks it.
const SOURCES: &[(&str, &str, &str)] = &[
    (
        "foreground",
        "adb foreground",
        "02-activity.txt and 09-power.txt",
    ),
    ("media", "adb media", "04-media-session.txt"),
    ("inputs", "adb inputs", "06-tv-input.txt"),
    ("apps", "adb apps", "07-launcher-apps.txt"),
    ("input-labels", "adb inputs", "14-input-labels.txt"),
    ("product", "adb input", "01-properties.txt"),
];

/// The error of a query, in one line: what happened and what to do, with its kind.
pub(super) fn query_failed(tv: &Tv, files: &Files, error: &QueryError) -> Error {
    let (query, what, kind) = match error {
        QueryError::Client(error) => return failed(tv, files, error),
        QueryError::Unrecognised { query } => (
            *query,
            "is not recognised: this TV prints it in another form, or does not have the service"
                .to_owned(),
            "Unrecognised",
        ),
        QueryError::Cut { query, limit } => (
            *query,
            format!("is longer than {} KiB and was not read", limit / 1024),
            "Cut",
        ),
        // Of a later version: the error says it.
        other => return Error::Adb(other.to_string()),
    };
    let source = SOURCES.iter().find(|(name, ..)| *name == query);
    // The list of a phone's launcher is in no file of the report.
    let (command, file) = source.map_or(
        ("adb launch --launcher", "the files"),
        |(_, command, file)| (*command, *file),
    );
    Error::Adb(format!(
        "the TV's answer to the query \"{query}\" of `{command}` {what}. Run `{} --out report` \
         and attach {file} to your report (kind {kind})",
        tv.command("report", files)
    ))
}

/// Whether the connection ended with the query, so that nothing more can be asked.
pub(super) fn connection_ended(error: &QueryError) -> bool {
    matches!(error, QueryError::Client(error) if error.kind().ends_connection())
}

/// Says how long the query `name` took. Returns its result.
pub(super) async fn timed<T>(
    name: &str,
    query: impl Future<Output = Result<T, QueryError>>,
    out: &mut impl Write,
) -> Result<T, QueryError> {
    let started = Instant::now();
    let result = query.await;
    say!(
        out,
        "asked the TV's shell for {name}: {} ms",
        started.elapsed().as_millis()
    );
    result
}

/// A time in what plays: hours, minutes and seconds.
pub(super) fn clock_time(time: Duration) -> String {
    let seconds = time.as_secs();
    format!(
        "{}:{:02}:{:02}",
        seconds / 3600,
        seconds / 60 % 60,
        seconds % 60
    )
}

/// Prints a value of an entry on a line of its own.
pub(super) fn detail(out: &mut impl Write, what: &str, value: &str) {
    say!(out, "    {what:<16}{value}");
}

/// `adb foreground`.
pub(crate) async fn foreground(tv: &Tv, files: &Files, out: &mut impl Write) -> Result<(), Error> {
    header(out, "foreground", tv);
    let client = connect(tv, files, out).await?;
    let requests = client.requests();
    let result = timed("the app in front", query::foreground(&requests), out).await;
    client.close().await;
    let front = result.map_err(|e| query_failed(tv, files, &e))?;
    match &front.activity {
        Some(activity) => {
            say!(out, "in front       {}", activity.package());
            say!(out, "  activity     {}", activity.activity());
        }
        None if front.truncated => {
            say!(out, "in front       an activity whose name is too long");
        }
        None => {
            say!(out, "in front       no activity told");
        }
    }
    say!(out, "wakefulness    {}", wakefulness(front.wakefulness));
    if !front.wakefulness.in_use() && front.activity.is_some() {
        say!(
            out,
            "The TV names the last app also while it is not in use; the driver would show no app"
        );
    }
    Ok(())
}

fn wakefulness(wakefulness: Wakefulness) -> &'static str {
    match wakefulness {
        Wakefulness::Awake => "Awake: the TV is in use",
        Wakefulness::Dreaming => "Dreaming: the screensaver is shown; the TV counts as in use",
        Wakefulness::Dozing => "Dozing: the TV is going to standby or in it; not in use",
        Wakefulness::Asleep => "Asleep: the TV is in standby; not in use",
        Wakefulness::Unknown => "not told, or in a word the probe does not know",
    }
}

/// `adb media`.
pub(crate) async fn media(tv: &Tv, files: &Files, out: &mut impl Write) -> Result<(), Error> {
    header(out, "media sessions", tv);
    let client = connect(tv, files, out).await?;
    let requests = client.requests();
    let result = timed("the media sessions", query::media(&requests), out).await;
    client.close().await;
    let media = result.map_err(|e| query_failed(tv, files, &e))?;
    print_media(&media, out);
    Ok(())
}

fn print_media(media: &Media, out: &mut impl Write) {
    match media.clock {
        Some(clock) => {
            say!(
                out,
                "the TV's clock (/proc/uptime): {} since its start",
                clock_time(clock)
            );
        }
        None => {
            say!(
                out,
                "the TV did not tell its clock (/proc/uptime): positions are as the apps set them"
            );
        }
    }
    if media.sessions.is_empty() {
        say!(
            out,
            "no media session: nothing plays, and no app is ready to"
        );
        return;
    }
    say!(
        out,
        "{} media sessions in the TV's order; * marks the one the TV sends media keys to",
        media.sessions.len()
    );
    for session in &media.sessions {
        let mark = if session.button { '*' } else { ' ' };
        say!(out, "{mark} {}", session.package);
        detail(out, "session", &one_line(&session.tag));
        detail(out, "active", if session.active { "yes" } else { "no" });
        detail(out, "state", &session.state.map_or("none".into(), state));
        if let Some(position) = position(session, media.clock) {
            detail(out, "position", &position);
        }
        if let Some(title) = &session.title {
            detail(out, "title", title);
        }
        if let Some(subtitle) = &session.subtitle {
            detail(out, "subtitle", subtitle);
        }
    }
    if media.truncated {
        say!(
            out,
            "shortened: a session was left out or a long text was cut"
        );
    }
}

/// A playback state in words.
pub(super) fn state(state: PlaybackState) -> String {
    match state {
        PlaybackState::Idle => "idle",
        PlaybackState::Stopped => "stopped",
        PlaybackState::Paused => "paused",
        PlaybackState::Playing => "playing",
        PlaybackState::FastForwarding => "fast forwarding",
        PlaybackState::Rewinding => "rewinding",
        PlaybackState::Buffering => "buffering",
        PlaybackState::Error => "error",
        PlaybackState::Connecting => "connecting",
        PlaybackState::SkippingToPrevious => "skipping to the previous",
        PlaybackState::SkippingToNext => "skipping to the next",
        PlaybackState::SkippingToQueueItem => "skipping to another entry",
        other => return format!("unknown state {}", other.number()),
    }
    .to_owned()
}

/// Where a session is: worked out by the TV's clock, next to what the app set. `None` for a
/// session without a playback state.
fn position(session: &MediaSession, clock: Option<Duration>) -> Option<String> {
    let playback = session.state?;
    let Some(position) = session.position else {
        return Some("not told, or not a position in what plays".to_owned());
    };
    let set = clock_time(position.as_set());
    let (Some(clock), Some(updated), true) = (clock, position.updated(), playback.advances())
    else {
        return Some(format!("{set}, as the app set it"));
    };
    let now = position.at(playback, clock).map_or_else(
        || "over 24 hours".to_owned(),
        |now| format!("{} now", clock_time(now)),
    );
    let before = clock.saturating_sub(updated).as_secs_f64();
    Some(format!(
        "{now}; the app set {set} {before:.1} s before, at speed {}",
        position.speed()
    ))
}

/// `adb inputs`.
pub(crate) async fn inputs(tv: &Tv, files: &Files, out: &mut impl Write) -> Result<(), Error> {
    header(out, "inputs", tv);
    let client = connect(tv, files, out).await?;
    let requests = client.requests();
    let result = async {
        let inputs = timed("the inputs", query::inputs(&requests), out)
            .await
            .map_err(|e| query_failed(tv, files, &e))?;
        let labels = user_labels(&requests, tv, files, out).await?;
        print_inputs(&inputs, labels.as_ref(), out);
        Ok(())
    }
    .await;
    client.close().await;
    result
}

/// Asks for the user's labels of the inputs. A TV that does not tell them loses nothing else:
/// that is said, and only the end of the connection is an error.
pub(super) async fn user_labels(
    requests: &Requests,
    tv: &Tv,
    files: &Files,
    out: &mut impl Write,
) -> Result<Option<InputLabels>, Error> {
    match timed(
        "your labels of the inputs",
        query::input_labels(requests),
        out,
    )
    .await
    {
        Ok(labels) => {
            say!(
                out,
                "the TV's settings hold {} labels you gave and {} inputs you hid",
                labels.labels.len(),
                labels.hidden.len()
            );
            Ok(Some(labels))
        }
        Err(error) if connection_ended(&error) => Err(query_failed(tv, files, &error)),
        Err(error) => {
            say!(
                out,
                "your labels are left out: {}",
                query_failed(tv, files, &error)
            );
            Ok(None)
        }
    }
}

fn print_inputs(inputs: &Inputs, labels: Option<&InputLabels>, out: &mut impl Write) {
    say!(
        out,
        "{} inputs in the TV's order; * marks the one the TV shows",
        inputs.inputs.len()
    );
    for input in &inputs.inputs {
        input_line(
            &input.id,
            &kind(input.kind, input.port),
            input.state,
            inputs.shown.as_ref() == Some(&input.id),
            out,
        );
        if let Some(device) = &input.device {
            detail(out, "device", device);
        }
        user_label(&input.id, labels, out);
    }
    say!(out, "shown now: {}", shown(inputs));
    if inputs.truncated {
        say!(
            out,
            "shortened: an input was left out or a long text was cut"
        );
    }
}

/// The first line of an input: its mark, what it is, its state, and its identifier for
/// `adb input`.
pub(super) fn input_line(
    id: &str,
    kind: &str,
    state: Option<InputState>,
    shown: bool,
    out: &mut impl Write,
) {
    let mark = if shown { '*' } else { ' ' };
    say!(
        out,
        "{mark} {kind:<18}{:<30}{}",
        input_state(state),
        one_line(id)
    );
}

/// What the user set for an input, if anything.
pub(super) fn user_label(id: &str, labels: Option<&InputLabels>, out: &mut impl Write) {
    let Some(labels) = labels else {
        return;
    };
    if let Some(label) = labels.label(id) {
        detail(out, "your label", label);
    }
    if labels.is_hidden(id) {
        detail(out, "hidden", "yes, by you in the TV's settings");
    }
}

/// The input the TV shows, in words.
pub(super) fn shown(inputs: &Inputs) -> String {
    let Some(id) = &inputs.shown else {
        return "no input; an app or the home screen is in front, or the TV does not tell it"
            .to_owned();
    };
    let input = inputs.inputs.iter().find(|input| input.id == *id);
    let id = one_line(id);
    input.map_or_else(
        || id.clone(),
        |input| format!("{} ({id})", kind(input.kind, input.port)),
    )
}

/// What an input is, with its HDMI port.
pub(super) fn kind(kind: InputKind, port: Option<u8>) -> String {
    let name = match kind {
        InputKind::Tuner => "tuner",
        InputKind::Composite => "composite",
        InputKind::SVideo => "S-Video",
        InputKind::Scart => "SCART",
        InputKind::Component => "component",
        InputKind::Vga => "VGA",
        InputKind::Dvi => "DVI",
        InputKind::Hdmi => "HDMI",
        InputKind::DisplayPort => "DisplayPort",
        InputKind::HdmiDevice => "device on HDMI",
        InputKind::App => "input of an app",
        _ => "other input",
    };
    port.map_or_else(|| name.to_owned(), |port| format!("{name} {port}"))
}

fn input_state(state: Option<InputState>) -> &'static str {
    match state {
        Some(InputState::Connected) => "connected",
        // TVs use it for both (design D5).
        Some(InputState::Standby) => "standby or nothing plugged in",
        Some(InputState::Disconnected) => "disconnected",
        None => "state not told",
    }
}

/// `adb apps`.
pub(crate) async fn apps(tv: &Tv, files: &Files, out: &mut impl Write) -> Result<(), Error> {
    header(out, "apps", tv);
    let client = connect(tv, files, out).await?;
    let requests = client.requests();
    let result = timed("the launcher's apps", query::apps(&requests), out).await;
    client.close().await;
    let apps = result.map_err(|e| query_failed(tv, files, &e))?;
    say!(
        out,
        "{} activities in the TV's launcher; the shell does not tell their names: {}",
        apps.activities.len(),
        tv.command("helper apps", files)
    );
    let width = apps.activities.iter().map(|a| a.package().len()).max();
    let width = width.unwrap_or_default().min(60);
    for app in &apps.activities {
        say!(out, "  {:<width$}  {}", app.package(), app.activity());
    }
    if apps.truncated {
        say!(out, "shortened: an activity was left out");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use adb_client::core::query::{
        Query, apps::QUERY as APPS, foreground::QUERY as FOREGROUND, input_labels::QUERY as LABELS,
        inputs::QUERY as INPUTS, media::QUERY as MEDIA,
    };
    use fake_tv::adb::{AdbConfig, Script};

    use super::*;
    use crate::adb::tests::{Setup, assert_lines, fixture, text, within};

    /// A TV that answers each query with its output.
    async fn answering(answers: &[(Query, &str)]) -> Setup {
        let commands = answers
            .iter()
            .map(|(query, output)| (query.command.to_owned(), Script::output(*output)))
            .collect();
        Setup::with(AdbConfig {
            commands,
            ..AdbConfig::default()
        })
        .await
    }

    #[tokio::test]
    async fn foreground_prints_the_app_the_wakefulness_and_the_time() {
        let setup = answering(&[(FOREGROUND, fixture!("foreground-onn-app"))]).await;
        let mut out = Vec::new();
        within(foreground(&setup.tv, &setup.files, &mut out))
            .await
            .expect("a result");
        let printed = text(out);
        assert_lines(
            &printed,
            &[
                "— ADB foreground for 127.0.0.1 port ",
                "connected: not asked: the TV lets every client in",
                "asked the TV's shell for the app in front: ",
                "in front       com.example.1\n",
                "  activity     com.example.1.",
                "wakefulness    Awake: the TV is in use",
            ],
        );
        assert!(!printed.contains("names the last app"), "{printed}");
    }

    #[tokio::test]
    async fn foreground_in_standby_says_that_the_app_is_the_last_one() {
        let setup = answering(&[(FOREGROUND, fixture!("foreground-asleep"))]).await;
        let mut out = Vec::new();
        within(foreground(&setup.tv, &setup.files, &mut out))
            .await
            .expect("a result");
        assert_lines(
            &text(out),
            &[
                "in front       com.",
                "wakefulness    Asleep: the TV is in standby; not in use",
                "The TV names the last app also while it is not in use",
            ],
        );
    }

    #[tokio::test]
    async fn media_prints_the_sessions_with_the_position_now() {
        let setup = answering(&[(MEDIA, fixture!("media-onn-playing"))]).await;
        let mut out = Vec::new();
        within(media(&setup.tv, &setup.files, &mut out))
            .await
            .expect("a result");
        assert_lines(
            &text(out),
            &[
                "asked the TV's shell for the media sessions: ",
                "the TV's clock (/proc/uptime): 0:04:30 since its start",
                "5 media sessions in the TV's order",
                "* com.example.1\n",
                "    active          yes",
                "    state           playing",
                "    position        0:00:04 now; the app set 0:00:00 4.0 s before, at speed 1\n",
                "    title           This Bridge Is Too Long",
                "    subtitle        Zoë Exámple",
                "    state           none",
            ],
        );
    }

    #[tokio::test]
    async fn media_without_the_clock_prints_the_positions_as_set() {
        let output = fixture!("media-onn-playing");
        let (clock, sessions) = output.split_once('\n').expect("a clock line");
        assert!(clock.starts_with("uptime "));
        let setup = answering(&[(MEDIA, sessions)]).await;
        let mut out = Vec::new();
        within(media(&setup.tv, &setup.files, &mut out))
            .await
            .expect("a result");
        assert_lines(
            &text(out),
            &[
                "the TV did not tell its clock (/proc/uptime)",
                "    position        0:00:00, as the app set it",
            ],
        );
    }

    #[tokio::test]
    async fn media_without_a_session_and_with_a_position_that_is_none() {
        let setup = answering(&[(MEDIA, "Sessions Stack - have 0 sessions:\n")]).await;
        let mut out = Vec::new();
        within(media(&setup.tv, &setup.files, &mut out))
            .await
            .expect("a result");
        assert_lines(&text(out), &["no media session: nothing plays"]);

        let live = fixture!("media-philips-live");
        setup.adb.set_command(MEDIA.command, Script::output(live));
        let mut out = Vec::new();
        within(media(&setup.tv, &setup.files, &mut out))
            .await
            .expect("a result");
        assert_lines(
            &text(out),
            &["    position        not told, or not a position in what plays"],
        );
    }

    #[tokio::test]
    async fn inputs_prints_kind_port_state_device_and_what_the_user_set() {
        let setup = answering(&[
            (INPUTS, fixture!("inputs-sony-input")),
            (LABELS, fixture!("input-labels")),
        ])
        .await;
        let mut out = Vec::new();
        within(inputs(&setup.tv, &setup.files, &mut out))
            .await
            .expect("a result");
        let service = "com.sony.dtv.tvinput.external/.ExternalTvInputService";
        assert_lines(
            &text(out),
            &[
                "asked the TV's shell for the inputs: ",
                "asked the TV's shell for your labels of the inputs: ",
                "the TV's settings hold 3 labels you gave and 2 inputs you hid",
                "11 inputs in the TV's order; * marks the one the TV shows",
                &format!(
                    "* HDMI 3            connected                     {service}/HW4\n    \
                     device          Example Box\n    your label      Games console\n"
                ),
                &format!(
                    "  composite         disconnected                  {service}/HW6\n    \
                     hidden          yes, by you in the TV's settings\n"
                ),
                "  device on HDMI 3  ",
                "  tuner             connected ",
                &format!("shown now: HDMI 3 ({service}/HW4)"),
            ],
        );
    }

    #[tokio::test]
    async fn inputs_without_the_user_s_labels_are_still_listed() {
        // The simulated TV does not have the program `settings`.
        let setup = answering(&[(INPUTS, fixture!("inputs-hisense-app"))]).await;
        let mut out = Vec::new();
        within(inputs(&setup.tv, &setup.files, &mut out))
            .await
            .expect("the inputs");
        let printed = text(out);
        assert_lines(
            &printed,
            &[
                "your labels are left out: the TV's answer to the query \"input-labels\"",
                "attach 14-input-labels.txt",
                "HDMI 2            standby or nothing plugged in ",
                "shown now: no input; an app or the home screen is in front",
            ],
        );
        assert!(!printed.contains("your label  "), "{printed}");
    }

    #[tokio::test]
    async fn apps_prints_package_and_activity_and_where_the_names_are() {
        let setup = answering(&[(APPS, fixture!("apps-philips"))]).await;
        let mut out = Vec::new();
        within(apps(&setup.tv, &setup.files, &mut out))
            .await
            .expect("a result");
        assert_lines(
            &text(out),
            &[
                "asked the TV's shell for the launcher's apps: ",
                "8 activities in the TV's launcher; the shell does not tell their names: \
                 atv-probe adb helper apps 127.0.0.1 --port ",
                "  org.droidtv.playtv    org.droidtv.playtv.PlayTvActivity\n",
            ],
        );
    }

    /// The error of `command` on the TV of `setup`.
    async fn error_of(command: &str, setup: &Setup) -> String {
        let (tv, files) = (&setup.tv, &setup.files);
        let mut out = Vec::new();
        let result = match command {
            "foreground" => within(foreground(tv, files, &mut out)).await,
            "media" => within(media(tv, files, &mut out)).await,
            "inputs" => within(inputs(tv, files, &mut out)).await,
            _ => within(apps(tv, files, &mut out)).await,
        };
        result.expect_err(command).to_string()
    }

    #[tokio::test]
    async fn an_output_that_is_not_recognised_names_the_command_and_the_report_file() {
        let setup = Setup::new().await;
        for (query, command, file) in [
            (FOREGROUND, "foreground", "02-activity.txt and 09-power.txt"),
            (MEDIA, "media", "04-media-session.txt"),
            (INPUTS, "inputs", "06-tv-input.txt"),
            (APPS, "apps", "07-launcher-apps.txt"),
        ] {
            let output = Script::output("Something else\n  value=1\n");
            setup.adb.set_command(query.command, output);
            let error = error_of(command, &setup).await;
            assert_lines(
                &error,
                &[
                    &format!(
                        "the TV's answer to the query \"{command}\" of `adb {command}` is not"
                    ),
                    &format!("`atv-probe adb report 127.0.0.1 --port {} ", setup.tv.port),
                    &format!("--out report` and attach {file} to your report (kind Unrecognised)"),
                ],
            );
            assert!(!error.contains('\n'), "{error}");

            let known = "  mWakefulness=Awake\n";
            let long = known.repeat(query.output / known.len() + 1);
            setup.adb.set_command(query.command, Script::output(long));
            let error = error_of(command, &setup).await;
            assert!(error.contains(" KiB and was not read"), "{error}");
            assert!(error.ends_with("(kind Cut)"), "{error}");
        }
    }

    /// Every file that is named exists in `report`, and holds the command of its query.
    #[test]
    fn the_report_files_are_those_of_the_queries() {
        for (name, _, files) in SOURCES {
            for file in files.split(" and ") {
                let known = super::super::REPORT
                    .iter()
                    .enumerate()
                    .any(|(at, (name, _))| *file == format!("{:02}-{name}.txt", at + 1));
                assert!(known, "{file} of {name}");
            }
        }
    }

    #[tokio::test]
    async fn the_end_of_the_connection_during_the_labels_is_an_error() {
        let setup = answering(&[(INPUTS, fixture!("inputs-hisense-app"))]).await;
        setup.adb.set_command(LABELS.command, Script::Endless);
        let mut out = Vec::new();
        let (result, ()) = within(async {
            tokio::join!(inputs(&setup.tv, &setup.files, &mut out), async {
                let asked =
                    |record: &fake_tv::adb::AdbRecord| record.stream_of(LABELS.command).is_some();
                setup.adb.wait_for(asked).await;
                setup.adb.close_connections();
            })
        })
        .await;
        let error = result.expect_err("lost").to_string();
        assert!(error.ends_with("(kind Lost)"), "{error}");
    }

    #[test]
    fn times_and_states_in_words() {
        assert_eq!(clock_time(Duration::from_millis(3_723_900)), "1:02:03");
        assert_eq!(state(PlaybackState::Other(42)), "unknown state 42");
        assert_eq!(kind(InputKind::HdmiDevice, None), "device on HDMI");
    }
}
