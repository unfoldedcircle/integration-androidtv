//! The app command: opens an app by a link or a package identifier with the fields of the TV's
//! "app link launch request" (the app to open it in, the Play Store page, the start of playback)
//! and an optional D-pad press before it, prints exactly what was sent, and then the app the TV
//! reports. It exists to find out on devices what the fields do before the driver uses them.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use std::io::Write;
use std::time::Duration;

use androidtv_remote::core::session::app_link;
use androidtv_remote::keycode::{Direction, KeyCode};
use androidtv_remote::proto::remote::RemoteKeyCode;
use androidtv_remote::session::{AppLaunch, Session, State};
use clap::Args;
use tokio::sync::watch;
use tokio::time::Instant;

use crate::Error;

/// The longest `--wait`, in seconds.
pub(crate) const MAX_WAIT: u64 = 600;

/// The options of the app command besides the host and the app.
#[derive(Debug, Args)]
pub(crate) struct Options {
    /// Open the link in this app (`package_name`). The TV ignores it when the app is not
    /// installed, unless `--play-store` is given.
    #[arg(long, value_name = "PACKAGE")]
    pub(crate) package: Option<String>,
    /// When the `--package` app is not installed, open its Play Store page instead
    /// (`redirect_to_play_store`).
    #[arg(long, requires = "package")]
    pub(crate) play_store: bool,
    /// Ask the app to start playback (`start_playback`, the intent extra
    /// `android.intent.extra.START_PLAYBACK`).
    #[arg(long)]
    pub(crate) start_playback: bool,
    /// Send a short DPAD_UP press right before the link, as Google's own client does.
    #[arg(long)]
    pub(crate) dpad_up: bool,
    /// Send as Google's own client does: `--package` (the app itself when APP is a package
    /// identifier; a link needs `--package`), `--play-store`, `--start-playback` and `--dpad-up`.
    #[arg(long)]
    pub(crate) as_google: bool,
    /// After sending, print the app the TV reports, and every change, for this many seconds (0
    /// to 600).
    #[arg(
        long,
        value_name = "S",
        default_value_t = 5,
        value_parser = clap::value_parser!(u64).range(0..=MAX_WAIT)
    )]
    pub(crate) wait: u64,
}

/// What the command does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Plan {
    /// The request.
    pub(crate) launch: AppLaunch,
    /// Whether a short DPAD_UP press goes right before the link.
    pub(crate) dpad_up: bool,
    /// How long to print the app the TV reports.
    pub(crate) wait: Duration,
}

impl Plan {
    /// The plan for `app` with `options`.
    ///
    /// # Errors
    ///
    /// [`Error::Input`] for `--as-google` with a link and without `--package`.
    pub(crate) fn new(app: &str, options: &Options) -> Result<Self, Error> {
        let mut plan = Self {
            launch: AppLaunch {
                link: app.to_owned(),
                package: options.package.clone(),
                redirect_to_play_store: options.play_store,
                start_playback: options.start_playback,
            },
            dpad_up: options.dpad_up,
            wait: Duration::from_secs(options.wait),
        };
        if options.as_google {
            if plan.launch.package.is_none() {
                if is_link(app) {
                    return Err(Error::Input(format!(
                        "--as-google with the link {app:?} needs --package: the app to open it in"
                    )));
                }
                plan.launch.package = Some(app.to_owned());
            }
            plan.launch.redirect_to_play_store = true;
            plan.launch.start_playback = true;
            plan.dpad_up = true;
        }
        Ok(plan)
    }
}

/// Whether `app` is a link (it has a URI scheme), not a package identifier: the crate sends it
/// unchanged (design D9).
fn is_link(app: &str) -> bool {
    app_link(app) == app
}

/// The lines that say exactly what the request carries: every field, sent or not.
pub(crate) fn request_lines(launch: &AppLaunch) -> Vec<String> {
    let flag = |set: bool| {
        if set {
            "true".to_owned()
        } else {
            "not sent".to_owned()
        }
    };
    vec![
        "→ app link launch request".to_owned(),
        format!("    app_link                {:?}", app_link(&launch.link)),
        format!(
            "    package_name            {}",
            launch
                .package
                .as_ref()
                .map_or_else(|| "not sent".to_owned(), |p| format!("{p:?}"))
        ),
        format!(
            "    redirect_to_play_store  {}",
            flag(launch.redirect_to_play_store)
        ),
        format!(
            "    start_playback          {}",
            flag(launch.start_playback)
        ),
    ]
}

/// The app as printed: its package, or that the TV reported none.
fn shown(app: &str) -> &str {
    if app.is_empty() { "not reported" } else { app }
}

/// The session ended while the command waited.
struct Ended;

/// Runs the plan on `session` and writes the report to `out`.
pub(crate) async fn run(session: &Session, plan: &Plan, mut out: impl Write) -> Result<(), Error> {
    let mut state = session.state();
    let mut last = state.borrow_and_update().current_app.clone();
    // A report that cannot be written has no one to tell.
    let _ = writeln!(out, "app before: {}", shown(&last));
    if plan.dpad_up {
        let up = KeyCode::from(RemoteKeyCode::KeycodeDpadUp);
        session.key(up, Direction::Short).await?;
        let _ = writeln!(out, "→ DPAD_UP (short press)");
    }
    session.launch_app_with(plan.launch.clone()).await?;
    let sent = Instant::now();
    for line in request_lines(&plan.launch) {
        let _ = writeln!(out, "{line}");
    }
    if plan.wait.is_zero() {
        return Ok(());
    }
    let seconds = plan.wait.as_secs_f64();
    let _ = writeln!(out, "waiting {seconds} s for the app the TV reports …");
    let mut changed = false;
    loop {
        match next_app(&mut state, &mut last, sent + plan.wait).await {
            Ok(Some(app)) => {
                changed = true;
                let elapsed = sent.elapsed().as_secs_f64();
                let _ = writeln!(out, "[{elapsed:>6.1} s] ← app {}", shown(&app));
            }
            Ok(None) => break,
            Err(Ended) => return Err(session.closed().await.into()),
        }
    }
    if changed {
        let _ = writeln!(out, "app after {seconds} s: {}", shown(&last));
    } else {
        let _ = writeln!(
            out,
            "no app change reported within {seconds} s; the app is still {}",
            shown(&last)
        );
    }
    Ok(())
}

/// Waits until the TV reports an app other than `last`, at most until `until`; `None` if it did
/// not. Keeps `last` up to date.
async fn next_app(
    state: &mut watch::Receiver<State>,
    last: &mut String,
    until: Instant,
) -> Result<Option<String>, Ended> {
    loop {
        match tokio::time::timeout_at(until, state.changed()).await {
            Err(_) => return Ok(None),
            Ok(Err(_)) => return Err(Ended),
            Ok(Ok(())) => {
                let now = state.borrow_and_update().current_app.clone();
                if now != *last {
                    last.clone_from(&now);
                    return Ok(Some(now));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use androidtv_remote::session::Options as SessionOptions;
    use fake_tv::{AppLaunchRequest, KeyPress, SimulatedTv, TvConfig};

    use super::*;

    fn options() -> Options {
        Options {
            package: None,
            play_store: false,
            start_playback: false,
            dpad_up: false,
            as_google: false,
            wait: 0,
        }
    }

    const YOUTUBE: &str = "com.google.android.youtube.tv";
    const VIDEO: &str = "https://www.youtube.com/watch?v=abc";

    #[test]
    fn the_options_become_the_fields_of_the_request() {
        let plan = Plan::new(VIDEO, &options()).expect("a plan");
        assert_eq!(plan.launch, AppLaunch::new(VIDEO));
        assert!(!plan.dpad_up);
        let plan = Plan::new(
            VIDEO,
            &Options {
                package: Some(YOUTUBE.into()),
                start_playback: true,
                dpad_up: true,
                wait: 7,
                ..options()
            },
        )
        .expect("a plan");
        assert_eq!(
            plan,
            Plan {
                launch: AppLaunch {
                    link: VIDEO.into(),
                    package: Some(YOUTUBE.into()),
                    redirect_to_play_store: false,
                    start_playback: true,
                },
                dpad_up: true,
                wait: Duration::from_secs(7),
            }
        );
    }

    #[test]
    fn as_google_takes_the_package_identifier_as_the_package() {
        let plan = Plan::new(
            YOUTUBE,
            &Options {
                as_google: true,
                ..options()
            },
        )
        .expect("a plan");
        assert_eq!(
            (plan.launch, plan.dpad_up),
            (
                AppLaunch {
                    link: YOUTUBE.into(),
                    package: Some(YOUTUBE.into()),
                    redirect_to_play_store: true,
                    start_playback: true,
                },
                true
            )
        );
    }

    #[test]
    fn as_google_with_a_link_needs_a_package() {
        let refused = Plan::new(
            VIDEO,
            &Options {
                as_google: true,
                ..options()
            },
        )
        .expect_err("refused");
        assert!(refused.to_string().contains("needs --package"), "{refused}");
        let plan = Plan::new(
            VIDEO,
            &Options {
                as_google: true,
                package: Some(YOUTUBE.into()),
                ..options()
            },
        )
        .expect("a plan");
        assert_eq!(plan.launch.package.as_deref(), Some(YOUTUBE));
        assert!(plan.launch.redirect_to_play_store && plan.launch.start_playback && plan.dpad_up);
    }

    #[test]
    fn the_request_lines_show_every_field_and_the_link_sent() {
        assert_eq!(
            request_lines(&AppLaunch::new("org.xbmc.kodi")),
            [
                "→ app link launch request",
                "    app_link                \"market://launch?id=org.xbmc.kodi\"",
                "    package_name            not sent",
                "    redirect_to_play_store  not sent",
                "    start_playback          not sent",
            ]
        );
        let all = AppLaunch {
            link: VIDEO.into(),
            package: Some(YOUTUBE.into()),
            redirect_to_play_store: true,
            start_playback: true,
        };
        assert_eq!(
            request_lines(&all)[1..],
            [
                format!("    app_link                {VIDEO:?}"),
                format!("    package_name            {YOUTUBE:?}"),
                "    redirect_to_play_store  true".to_owned(),
                "    start_playback          true".to_owned(),
            ]
        );
    }

    async fn session(tv: &SimulatedTv) -> Session {
        let identity = androidtv_remote::Identity::generate("atv-probe-test")
            .expect("an identity")
            .identity;
        let options = SessionOptions {
            timeout: Duration::from_secs(5),
            ..SessionOptions::default()
        };
        Session::connect(tv.address(), tv.remote_port(), &identity, options)
            .await
            .expect("connects")
    }

    /// Runs `plan` against `tv`; once the link arrived, the TV opens `opens` if given. Returns
    /// the report.
    async fn report(tv: &SimulatedTv, plan: &Plan, opens: Option<&str>) -> String {
        let session = session(tv).await;
        let mut out = Vec::new();
        let open = async {
            if let Some(app) = opens {
                tv.wait_for(|r| !r.app_launches.is_empty()).await;
                tv.set_app(app);
            }
        };
        let (result, ()) = tokio::join!(run(&session, plan, &mut out), open);
        result.expect("runs");
        session.close().await;
        let text = String::from_utf8(out).expect("text");
        // Shown with `--nocapture`: what a report looks like.
        println!("{text}");
        text
    }

    #[tokio::test]
    async fn as_google_sends_the_d_pad_up_then_the_full_request_and_prints_the_app() {
        let tv = SimulatedTv::start(TvConfig::default()).await;
        tv.set_app("com.google.android.apps.tv.launcherx");
        let plan = Plan::new(
            YOUTUBE,
            &Options {
                as_google: true,
                wait: 2,
                ..options()
            },
        )
        .expect("a plan");
        let text = report(&tv, &plan, Some(YOUTUBE)).await;
        assert!(
            text.contains("app before: com.google.android.apps.tv.launcherx"),
            "{text}"
        );
        assert!(text.contains("→ DPAD_UP (short press)"), "{text}");
        assert!(
            text.contains(&format!("    package_name            {YOUTUBE:?}")),
            "{text}"
        );
        assert!(text.contains(&format!("] ← app {YOUTUBE}")), "{text}");
        assert!(
            text.contains(&format!("app after 2 s: {YOUTUBE}")),
            "{text}"
        );
        // When the link was recorded, the key already was: it went first.
        let record = tv.wait_for(|r| !r.app_launches.is_empty()).await;
        assert_eq!(
            record.keys,
            [KeyPress {
                key_code: RemoteKeyCode::KeycodeDpadUp as i32,
                direction: Direction::Short as i32,
            }]
        );
        assert_eq!(
            record.app_launches,
            [AppLaunchRequest {
                app_link: Some(format!("market://launch?id={YOUTUBE}")),
                package_name: Some(YOUTUBE.into()),
                redirect_to_play_store: Some(true),
                start_playback: Some(true),
            }]
        );
    }

    #[tokio::test]
    async fn a_plain_link_is_sent_alone_and_no_change_is_said_so() {
        let tv = SimulatedTv::start(TvConfig::default()).await;
        let plan = Plan {
            wait: Duration::from_millis(1500),
            ..Plan::new(VIDEO, &options()).expect("a plan")
        };
        let text = report(&tv, &plan, None).await;
        assert!(text.contains("app before: not reported"), "{text}");
        assert!(!text.contains("DPAD_UP"), "{text}");
        assert!(
            text.contains("no app change reported within 1.5 s; the app is still not reported"),
            "{text}"
        );
        let record = tv.record();
        assert!(record.keys.is_empty(), "{record:?}");
        assert_eq!(
            record.app_launches,
            [AppLaunchRequest {
                app_link: Some(VIDEO.into()),
                ..AppLaunchRequest::default()
            }]
        );
    }

    #[tokio::test]
    async fn without_a_wait_the_command_ends_after_sending() {
        let tv = SimulatedTv::start(TvConfig::default()).await;
        let plan = Plan::new(VIDEO, &options()).expect("a plan");
        let text = report(&tv, &plan, None).await;
        assert!(
            text.ends_with("    start_playback          not sent\n"),
            "{text}"
        );
        let record = tokio::time::timeout(
            Duration::from_secs(5),
            tv.wait_for(|r| !r.app_launches.is_empty()),
        )
        .await
        .expect("the TV receives the link");
        assert_eq!(record.app_links, [VIDEO]);
    }
}
