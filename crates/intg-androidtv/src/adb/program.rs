//! The helper program on one ADB connection of a TV: its start, its events, and when it is started
//! again after it ended (design D3 of the change adb-features). The crate starts it once and never
//! again; how often and after which delay is decided here.
//!
//! | The helper ended as | Then |
//! |---|---|
//! | ended | it is started again after [`RESTART_DELAY`]; after exit code 69, when Android's system process is gone, after [`SYSTEM_DELAY`] |
//! | the fourth end in a row ([`RESTARTS`]) | it is off for the rest of the connection; a helper that ran for [`STEADY`] starts a new count |
//! | unavailable, or exit code 71 | it is off for the rest of the connection |
//! | connection | nothing: the machine of the TV decides ([`News::ConnectionLost`]) |
//!
//! A connection that ends while the helper is being started, again and again, is the keeper's: it
//! makes a [`Program::left_out`] then.
//!
//! Everything runs in [`Program::next`], in the caller's task: a [`Program`] that is dropped leaves
//! no start, no timer and no helper behind.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use adb_client::Requests;
use adb_client::helper::{
    EXIT_NO_CONTEXT, EXIT_SYSTEM_GONE, Event, Events, Helper, HelperError, HelperErrorKind,
    HelperOptions,
};
use tokio::time::Instant;
use tracing::{debug, info};

/// How long after its end the helper is started again.
pub const RESTART_DELAY: Duration = Duration::from_secs(5);

/// How long after exit code 69 it is started again: Android takes a while to start its system
/// process again. Assumed: no device showed how long.
pub const SYSTEM_DELAY: Duration = Duration::from_secs(30);

/// How often in a row it is started again.
pub const RESTARTS: u32 = 3;

/// A helper that ran this long did not end in a row with the ones before it.
pub const STEADY: Duration = Duration::from_secs(10 * 60);

type Start = Pin<Box<dyn Future<Output = Result<(Helper, Events), HelperError>> + Send>>;

/// The helper program of a TV on one connection.
pub struct Program {
    /// The TV, for the log.
    tv: String,
    requests: Requests,
    state: State,
    /// Whether it is being started, or was when the connection ended.
    starting: bool,
    /// The ends in a row.
    ends: u32,
}

enum State {
    /// It is being started. The crate bounds each step of it.
    Starting(Start),
    /// It runs, since the time it greeted.
    Running {
        helper: Arc<Helper>,
        events: Events,
        since: Instant,
    },
    /// It ended, and is started again at this time.
    Waiting(Instant),
    /// It is not started again on this connection.
    Off,
}

/// What happened to the helper.
pub enum News {
    /// It runs. Nothing is watched yet.
    Started(Arc<Helper>),
    /// It told something, in a line that arrived at this time.
    Event(Event, Instant),
    /// It ended or did not start. [`Program::is_expected`] says whether another one comes at once.
    Ended,
    /// The ADB connection ended, and the helper with it.
    ConnectionLost,
}

impl Program {
    /// The helper of the TV `tv` on the connection of `requests`, started with the first
    /// [`next`](Self::next).
    pub fn new(tv: String, requests: Requests) -> Self {
        Self {
            tv,
            state: State::Starting(start(&requests)),
            requests,
            starting: true,
            ends: 0,
        }
    }

    /// No helper on the connection of `requests`: it is off from the beginning.
    pub fn left_out(tv: String, requests: Requests) -> Self {
        Self {
            tv,
            state: State::Off,
            requests,
            starting: false,
            ends: 0,
        }
    }

    /// The helper while it runs and can be asked. Not one that has ended, also before its end was
    /// taken with [`next`](Self::next): each request to it fails at once, so an owner that asks
    /// again when a request failed would never come to take the end.
    pub fn helper(&self) -> Option<&Arc<Helper>> {
        match &self.state {
            State::Running { helper, .. } if !helper.has_ended() => Some(helper),
            _ => None,
        }
    }

    /// Whether the helper runs or is being started: what is asked of it is answered soon, or it
    /// ends. False while it waits to be started again, and once it is off.
    pub fn is_expected(&self) -> bool {
        matches!(self.state, State::Starting(_) | State::Running { .. })
    }

    /// Whether the helper is being started, or was when the connection ended.
    pub fn is_starting(&self) -> bool {
        self.starting
    }

    /// Waits for what happens next; forever once the helper is off. Cancel-safe: what was started
    /// goes on with the next call.
    pub async fn next(&mut self) -> News {
        loop {
            match &mut self.state {
                State::Starting(start) => {
                    let started = start.await;
                    return match started {
                        Ok((helper, events)) => self.started(helper, events),
                        Err(error) => self.ended(&error, None),
                    };
                }
                State::Running {
                    helper,
                    events,
                    since,
                } => {
                    let error = match events.recv_with_time().await {
                        Ok((event, arrived)) => return News::Event(event, arrived),
                        Err(error) => error,
                    };
                    let run = Run {
                        time: since.elapsed(),
                        unread: helper.unread(),
                    };
                    return self.ended(&error, Some(run));
                }
                State::Waiting(until) => {
                    tokio::time::sleep_until(*until).await;
                    self.state = State::Starting(start(&self.requests));
                    self.starting = true;
                }
                State::Off => std::future::pending().await,
            }
        }
    }

    fn started(&mut self, helper: Helper, events: Events) -> News {
        let info = helper.info();
        debug!(
            tv = self.tv,
            version = info.helper,
            sdk = info.sdk,
            written = helper.started().written,
            "the helper program runs on the TV"
        );
        let helper = Arc::new(helper);
        self.starting = false;
        self.state = State::Running {
            helper: helper.clone(),
            events,
            since: Instant::now(),
        };
        News::Started(helper)
    }

    /// The helper ended after `run`, or did not start: the table of the [module](self).
    fn ended(&mut self, error: &HelperError, run: Option<Run>) -> News {
        let tv = &self.tv;
        let exit_code = error.exit_code();
        debug!(
            tv,
            exit_code,
            ran = ?run.as_ref().map(|run| run.time),
            // Entries and events the crate left out: a name of the TV that is none.
            left_out = run.as_ref().map(|run| run.unread),
            // The kind and the exit code; never the helper's error text (design D14).
            %error,
            "the helper program of the TV ended"
        );
        if error.kind() == HelperErrorKind::Connection {
            self.state = State::Off;
            return News::ConnectionLost;
        }
        self.starting = false;
        match error.kind() {
            HelperErrorKind::Ended if exit_code != Some(EXIT_NO_CONTEXT) => {
                if run.is_some_and(|run| run.time >= STEADY) {
                    self.ends = 0;
                }
                self.ends += 1;
                self.state = if self.ends > RESTARTS {
                    info!(
                        tv,
                        ends = self.ends,
                        exit_code,
                        "the helper program of the TV ended too often: it is off until ADB is connected again"
                    );
                    State::Off
                } else if exit_code == Some(EXIT_SYSTEM_GONE) {
                    State::Waiting(Instant::now() + SYSTEM_DELAY)
                } else {
                    State::Waiting(Instant::now() + RESTART_DELAY)
                };
            }
            _ => {
                info!(
                    tv,
                    %error,
                    "the helper program does not run on the TV: it is off until ADB is connected again"
                );
                self.state = State::Off;
            }
        }
        News::Ended
    }
}

/// How a helper that greeted ran.
struct Run {
    time: Duration,
    /// [`Helper::unread`].
    unread: u64,
}

fn start(requests: &Requests) -> Start {
    let requests = requests.clone();
    Box::pin(async move { Helper::start(&requests, HelperOptions::default()).await })
}
