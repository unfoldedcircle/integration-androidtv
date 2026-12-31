//! The task of a TV with the SDK's test client `TestRemote` (design D10, D15 of the change
//! device-connection): against a network scripted in memory, with the clock paused only around
//! the waits, and against the simulated TV over TLS.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

mod support;

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use androidtv_remote::keycode::Direction;
use fake_tv::{Rejection, SimulatedTv, TvConfig};
use google_cast::api::{
    App, CastState, ControlType, Media, MediaStatus, Metadata, PlayerState, ReceiverStatus,
    Volume as CastVolume,
};
use intg_androidtv::device::commands::{
    self, Command, CommandError, CommandQueues, DeviceCommands, Run, Step, VolumeChange,
};
use intg_androidtv::device::network::{Network, TvNetwork};
use intg_androidtv::device::registry::{Devices, STOP_LIMIT};
use intg_androidtv::device::task::DeviceTask;
use intg_androidtv::device::view::DeviceHooks;
use intg_androidtv::profiles::{self, Profiles};
use intg_androidtv::store::{Tv, TvStore};
use support::TestDir;
use support::devices::{
    Answer, CastAnswer, CastReply, Driver, ScriptedNetwork, TestHooks, add_entities, current,
    identity, other_identity, pass, patient_remote, push, remote, states, tv,
};
use tokio::sync::watch;
use tokio::time::Instant;
use ucr_integration_testing::TestRemote;

const A: &str = "192.0.2.1";
const B: &str = "192.0.2.2";
const TV: &str = "0A1B2C3D4E01";
const OTHER: &str = "0A1B2C3D4E02";

/// The TVs of a test, each with its task, on a driver.
struct Tvs {
    driver: Driver,
    store: TvStore,
    hooks: TestHooks,
    targets: HashMap<String, watch::Sender<Tv>>,
    commands: HashMap<String, DeviceCommands>,
    _queues: Vec<CommandQueues>,
    _dir: TestDir,
}

impl Tvs {
    /// Stores the TVs and starts a task for each, on `network`, without jitter.
    async fn start<N: Network + Clone>(tvs: Vec<Tv>, network: &N) -> Self {
        Self::start_with(tvs, |_| network.clone()).await
    }

    /// As [`start`](Self::start), with the network made for the driver.
    async fn start_with<N: Network + Clone>(
        tvs: Vec<Tv>,
        network: impl FnOnce(&Driver) -> N,
    ) -> Self {
        Self::start_profiled(tvs, network, Profiles::built_in()).await
    }

    /// As [`start_with`](Self::start_with), with these device profiles.
    async fn start_profiled<N: Network + Clone>(
        tvs: Vec<Tv>,
        network: impl FnOnce(&Driver) -> N,
        profiles: Profiles,
    ) -> Self {
        let profiles = Arc::new(profiles);
        let dir = TestDir::new();
        let (store, _) = TvStore::open(dir.path()).await.expect("a store");
        store.devices().replace(tvs.clone()).await.expect("stored");
        let driver = Driver::start().await;
        let network = network(&driver);
        let hooks = TestHooks::default();
        let mut targets = HashMap::new();
        let mut all_commands = HashMap::new();
        let mut queues = Vec::new();
        for tv in tvs {
            let device = driver.handle.add_device(tv.id()).await.expect("a device");
            let (commands, queue) = commands::channel();
            all_commands.insert(tv.id().to_owned(), commands.clone());
            add_entities(&device, &tv, commands).await;
            let (target, target_rx) = watch::channel(tv.clone());
            let task = DeviceTask::new(
                device,
                target_rx,
                queue.open(),
                store.clone(),
                network.clone(),
                hooks.view(&tv.id().to_owned()),
            )
            .with_profiles(profiles.clone())
            .with_jitter(|| 0.0);
            tokio::spawn(task.run());
            targets.insert(tv.id().to_owned(), target);
            queues.push(queue);
        }
        Self {
            driver,
            store,
            hooks,
            targets,
            commands: all_commands,
            _queues: queues,
            _dir: dir,
        }
    }

    async fn remote(&self, ids: &[&str]) -> TestRemote {
        remote(&self.driver, ids).await
    }

    /// Sends a command to the task of a TV; the result says when it was answered.
    fn send(
        &self,
        id: &str,
        command: Command,
    ) -> tokio::task::JoinHandle<(Result<(), CommandError>, Instant)> {
        let commands = self.commands[id].clone();
        tokio::spawn(async move {
            let result = commands.send(command).await;
            (result, Instant::now())
        })
    }

    fn stored(&self, id: &str) -> Tv {
        self.store.get(id).expect("stored")
    }

    /// Waits until the views were told `count` things.
    async fn wait_viewed(&self, count: usize) {
        for _ in 0..250 {
            if self.hooks.viewed.lines().len() >= count {
                return;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!("viewed: {:?}", self.hooks.viewed.lines());
    }

    /// Waits until the task of `id` told the views `times` times that it connected: the session is
    /// ready, after the TV's "remote start" and the settle time of the protocol crate.
    async fn wait_connected(&self, id: &str, times: usize) {
        let line = format!("{id} connected");
        for _ in 0..250 {
            let lines = self.hooks.viewed.lines();
            if lines.iter().filter(|l| l.starts_with(&line)).count() >= times {
                return;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!("viewed: {:?}", self.hooks.viewed.lines());
    }

    /// Waits until the stored TV satisfies `condition`.
    async fn wait_stored(&self, id: &str, condition: impl Fn(&Tv) -> bool) -> Tv {
        for _ in 0..250 {
            let tv = self.stored(id);
            if condition(&tv) {
                return tv;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!("the stored TV: {:?}", self.stored(id));
    }
}

fn unavailable(states: &[(String, String)], id: &str) -> bool {
    states.contains(&(id.to_owned(), "UNAVAILABLE".to_owned()))
}

/// Whether `actual` is `expected` of paused time, give or take the milliseconds to which
/// Tokio's timers round up.
fn about(actual: Duration, expected: Duration) -> bool {
    actual.abs_diff(expected) <= Duration::from_millis(2)
}

#[tokio::test]
async fn a_remote_that_subscribes_makes_the_task_connect() {
    let net = ScriptedNetwork::default();
    net.answer(A, Answer::Accept);
    let tvs = Tvs::start(vec![tv(TV, A)], &net).await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(net.record().attempts.is_empty(), "nobody uses the TV yet");

    let mut remote = tvs.remote(&[TV]).await;
    net.wait_for(|r| r.attempts.len() == 1 && r.open == 1).await;
    // The entity kept its state while the TV connected.
    let states = states(&mut remote).await;
    assert!(!unavailable(&states, TV), "{states:?}");
    assert_eq!(push(&mut remote, TV).await, 200);
    assert_eq!(net.record().keys, [3]);
    let viewed = tvs.hooks.viewed.lines();
    assert_eq!(
        viewed,
        [
            format!("{TV} connected Acme"),
            format!("{TV} report Some(true)")
        ]
    );
    // The manufacturer the TV reported is stored.
    tvs.wait_stored(TV, |tv| tv.manufacturer() == "Acme").await;
    tvs.driver.stop().await;
}

#[tokio::test]
async fn a_stable_connection_that_ends_is_reconnected_at_once_without_unavailable() {
    let net = ScriptedNetwork::default();
    net.answer(A, Answer::Accept);
    let tvs = Tvs::start(vec![tv(TV, A)], &net).await;
    let mut remote = tvs.remote(&[TV]).await;
    net.wait_for(|r| r.open == 1).await;

    pass(Duration::from_secs(31)).await;
    net.session(0).end();
    net.wait_for(|r| r.attempts.len() == 2 && r.open == 1).await;
    let states = states(&mut remote).await;
    assert!(!unavailable(&states, TV), "{states:?}");
    assert_eq!(push(&mut remote, TV).await, 200);
    tvs.driver.stop().await;
}

#[tokio::test]
async fn a_connection_that_ends_soon_is_a_failure() {
    let net = ScriptedNetwork::default();
    net.answer(A, Answer::Accept);
    let tvs = Tvs::start(vec![tv(TV, A)], &net).await;
    let mut remote = tvs.remote(&[TV]).await;
    net.wait_for(|r| r.open == 1).await;

    tokio::time::pause();
    let lost = Instant::now();
    net.session(0).end();
    let attempts = net.attempts(2).await;
    tokio::time::resume();
    let delay = attempts[1].0 - lost;
    assert!(about(delay, Duration::from_millis(500)), "{delay:?}");
    net.wait_for(|r| r.open == 1).await;
    let states = states(&mut remote).await;
    assert_eq!(
        states,
        [
            (TV.to_owned(), "UNAVAILABLE".to_owned()),
            (TV.to_owned(), "ON".to_owned())
        ]
    );
    tvs.driver.stop().await;
}

/// The delays between the attempts to `address`, in order.
fn delays_to(attempts: &[(Instant, String)], address: &str) -> Vec<Duration> {
    let times: Vec<Instant> = attempts
        .iter()
        .filter(|(_, to)| to == address)
        .map(|(at, _)| *at)
        .collect();
    times.windows(2).map(|pair| pair[1] - pair[0]).collect()
}

/// Whether each delay after the first is `expected`, give or take Tokio's rounding; the first
/// counts from a moment before the clock was paused (see
/// [`an_unreachable_tv_is_tried_with_growing_delays`]).
fn delays_are(delays: &[Duration], first: u64, expected: &[u64]) -> bool {
    let first = Duration::from_millis(first);
    delays.len() > expected.len()
        && delays[0] <= first + Duration::from_millis(2)
        && delays[0] > first.mul_f64(0.8)
        && delays[1..]
            .iter()
            .zip(expected)
            .all(|(delay, expected)| about(*delay, Duration::from_millis(*expected)))
}

/// A TV with these reconnection settings.
fn tv_reconnecting(id: &str, address: &str, initial: u16, max: u32, factor_tenths: u8) -> Tv {
    let mut tv = tv(id, address);
    tv.options_mut().set_reconnect(initial, max, factor_tenths);
    tv
}

/// Spec `connection-lifecycle` "The TV is switched off at the mains": with the default
/// reconnection settings at once, then after 0.5, 1, 2 and 4 s, then every 5 s; the search
/// after 30 s and every 30 s.
#[tokio::test]
async fn an_unreachable_tv_is_tried_with_growing_delays() {
    let net = ScriptedNetwork::default();
    let tvs = Tvs::start(vec![tv(TV, A)], &net).await;
    let mut remote = tvs.remote(&[TV]).await;
    net.attempts(1).await;

    tokio::time::pause();
    let record = net
        .wait_within(Duration::from_secs(300), |r| {
            r.attempts.len() >= 16 && r.searches.len() >= 2
        })
        .await;
    tokio::time::resume();
    let delays: Vec<Duration> = record
        .attempts
        .windows(2)
        .map(|pair| pair[1].0 - pair[0].0)
        .collect();
    // The first attempt was made before the clock was paused: its delay counts from its start
    // in the task, a moment before the network saw it. Each later one is exact up to the
    // millisecond to which Tokio's timers round up.
    let first = delays[0];
    assert!(
        first <= Duration::from_millis(502) && first > Duration::from_millis(400),
        "{delays:?}"
    );
    let expected = [
        1_000, 2_000, 4_000, 5_000, 5_000, 5_000, 5_000, 5_000, 5_000, 5_000, 5_000, 5_000,
    ];
    assert!(delays.len() > expected.len(), "{delays:?}");
    for (delay, expected) in delays[1..].iter().zip(expected) {
        assert!(about(*delay, Duration::from_millis(expected)), "{delays:?}");
    }
    // The search starts 30 s after the first failed attempt, and every 30 s after.
    let since = record.searches[0] - record.attempts[0].0;
    assert!(
        since.abs_diff(Duration::from_secs(30)) < Duration::from_millis(100),
        "{since:?}"
    );
    let searches: Vec<Duration> = record
        .searches
        .windows(2)
        .map(|pair| pair[1] - pair[0])
        .collect();
    assert!(about(searches[0], Duration::from_secs(30)), "{searches:?}");
    assert_eq!(current(&mut remote, TV).await, "UNAVAILABLE");
    assert_eq!(push(&mut remote, TV).await, 503);
    tvs.driver.stop().await;
}

/// Spec `connection-lifecycle` "Other reconnection settings": a TV stored with 2000 ms, 60000 ms
/// and 1.5 is tried after 2, 3, 4.5 and 6.75 s, and so on.
#[tokio::test]
async fn a_tv_with_other_reconnection_settings_is_tried_with_its_delays() {
    let net = ScriptedNetwork::default();
    let tvs = Tvs::start(vec![tv_reconnecting(TV, A, 2000, 60_000, 15)], &net).await;
    let _remote = tvs.remote(&[TV]).await;
    net.attempts(1).await;

    tokio::time::pause();
    let record = net
        .wait_within(Duration::from_secs(600), |r| r.attempts.len() >= 12)
        .await;
    tokio::time::resume();
    let delays = delays_to(&record.attempts, A);
    assert!(
        delays_are(
            &delays,
            2_000,
            &[
                3_000, 4_500, 6_750, 10_125, 15_187, 22_781, 34_171, 51_257, 60_000, 60_000
            ]
        ),
        "{delays:?}"
    );
    tvs.driver.stop().await;
}

/// Spec `driver-setup` "A longer maximum": the maximum of a TV that cannot be reached changes from
/// 5000 to 60000 while it waits; the wait keeps its end, no attempt of its own follows, and the
/// delays after the next failed attempt grow up to 60 s, without a restart.
#[tokio::test]
async fn a_longer_maximum_applies_from_the_next_delay_without_a_restart() {
    let net = ScriptedNetwork::default();
    let tvs = Tvs::start(vec![tv(TV, A)], &net).await;
    let _remote = tvs.remote(&[TV]).await;
    net.attempts(1).await;

    tokio::time::pause();
    // Attempts at 0, 0.5, 1.5, 3.5, 7.5 and 12.5 s; the next is due at 17.5 s.
    let record = net
        .wait_within(Duration::from_secs(60), |r| r.attempts.len() >= 6)
        .await;
    let sixth = record.attempts[5].0;
    tokio::time::advance(Duration::from_secs(1)).await;
    let longer = tv_reconnecting(TV, A, 500, 60_000, 20);
    tvs.targets[TV].send_replace(longer);
    let record = net
        .wait_within(Duration::from_secs(200), |r| r.attempts.len() >= 9)
        .await;
    tokio::time::resume();
    let after: Vec<Duration> = record.attempts[5..]
        .windows(2)
        .map(|pair| pair[1].0 - pair[0].0)
        .collect();
    // The running wait of 5 s ends as planned: no attempt of its own for the change.
    assert!(
        about(record.attempts[6].0 - sixth, Duration::from_secs(5)),
        "{after:?}"
    );
    // Then 0.5 s × 2⁶ = 32 s, and 64 s capped at 60 s.
    assert!(about(after[1], Duration::from_secs(32)), "{after:?}");
    assert!(about(after[2], Duration::from_secs(60)), "{after:?}");
    tvs.driver.stop().await;
}

/// Spec `driver-setup` "Only that TV": two TVs that cannot be reached, one with a maximum of
/// 60000 ms and one with the default, each tried with its own delays.
#[tokio::test]
async fn each_tv_is_tried_with_its_own_delays() {
    let net = ScriptedNetwork::default();
    let tvs = Tvs::start(
        vec![tv_reconnecting(TV, A, 500, 60_000, 20), tv(OTHER, B)],
        &net,
    )
    .await;
    let _remote = tvs.remote(&[TV, OTHER]).await;
    net.wait_for(|r| r.attempts.len() >= 2).await;

    tokio::time::pause();
    // A minute of the second TV: 0, 0.5, 1.5, 3.5, 7.5, then every 5 s up to 57.5 s.
    let record = net
        .wait_within(Duration::from_secs(120), |r| {
            r.attempts.iter().filter(|(_, to)| to == B).count() >= 15
        })
        .await;
    tokio::time::resume();
    let default = delays_to(&record.attempts, B);
    assert!(
        delays_are(
            &default,
            500,
            &[1_000, 2_000, 4_000, 5_000, 5_000, 5_000, 5_000]
        ),
        "{default:?}"
    );
    // The first TV meanwhile waited 8 s, 16 s and 32 s.
    let longer = delays_to(&record.attempts, A);
    assert!(
        delays_are(&longer, 500, &[1_000, 2_000, 4_000, 8_000, 16_000]),
        "{longer:?}"
    );
    tvs.driver.stop().await;
}

#[tokio::test]
async fn standby_during_an_attempt_stops_the_attempts() {
    let net = ScriptedNetwork::default();
    net.answer(A, Answer::Hang);
    let tvs = Tvs::start(vec![tv(TV, A)], &net).await;
    let mut remote = tvs.remote(&[TV]).await;
    net.attempts(1).await;
    // A command while the TV connects is answered when the SDK's wait for the connection has run
    // out (`IntegrationBuilder::connect_wait`, 1.5 s).
    assert_eq!(push(&mut remote, TV).await, 503);

    remote
        .send_event("enter_standby", None)
        .await
        .expect("sent");
    net.wait_for(|r| r.dropped == 1).await;
    pass(Duration::from_secs(120)).await;
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(net.record().attempts.len(), 1);

    remote.send_event("exit_standby", None).await.expect("sent");
    net.attempts(2).await;
    tvs.driver.stop().await;
}

#[tokio::test]
async fn standby_while_connected_keeps_the_state() {
    let net = ScriptedNetwork::default();
    net.answer(A, Answer::Accept);
    let tvs = Tvs::start(vec![tv(TV, A)], &net).await;
    let mut remote = tvs.remote(&[TV]).await;
    net.wait_for(|r| r.open == 1).await;

    remote
        .send_event("enter_standby", None)
        .await
        .expect("sent");
    net.wait_for(|r| r.open == 0).await;
    remote.send_event("exit_standby", None).await.expect("sent");
    net.wait_for(|r| r.attempts.len() == 2 && r.open == 1).await;
    let states = states(&mut remote).await;
    assert!(!unavailable(&states, TV), "{states:?}");
    assert_eq!(current(&mut remote, TV).await, "ON");
    assert!(tvs.hooks.viewed.lines().contains(&format!("{TV} released")));
    tvs.driver.stop().await;
}

#[tokio::test]
async fn a_rejected_identity_is_marked_and_tried_once_after_a_wake() {
    let net = ScriptedNetwork::default();
    net.answer(A, Answer::Reject);
    net.certificate(A, TV);
    let tvs = Tvs::start(vec![tv(TV, A)], &net).await;
    let mut remote = tvs.remote(&[TV]).await;
    tvs.wait_stored(TV, Tv::needs_pairing).await;
    assert_eq!(net.record().identified, [A]);
    assert_eq!(current(&mut remote, TV).await, "UNAVAILABLE");
    assert_eq!(push(&mut remote, TV).await, 409);

    pass(Duration::from_secs(120)).await;
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(net.record().attempts.len(), 1);
    assert!(net.record().searches.is_empty());

    remote
        .send_event("enter_standby", None)
        .await
        .expect("sent");
    remote.send_event("exit_standby", None).await.expect("sent");
    net.attempts(2).await;
    pass(Duration::from_secs(120)).await;
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(net.record().attempts.len(), 2);
    assert!(tvs.stored(TV).needs_pairing());
    tvs.driver.stop().await;
}

#[tokio::test]
async fn another_device_at_the_address_is_not_marked_and_the_tv_is_found() {
    let net = ScriptedNetwork::default();
    net.answer(A, Answer::Reject);
    net.certificate(A, OTHER);
    net.find(&[A, B]);
    net.certificate(B, TV);
    net.answer(B, Answer::Accept);
    let tvs = Tvs::start(vec![tv(TV, A)], &net).await;
    let mut remote = tvs.remote(&[TV]).await;

    let record = net.wait_for(|r| r.open == 1).await;
    let addresses: Vec<&str> = record.attempts.iter().map(|(_, a)| a.as_str()).collect();
    assert_eq!(addresses, [A, B]);
    assert_eq!(record.searches.len(), 1);
    let stored = tvs.wait_stored(TV, |tv| tv.address() == B).await;
    assert!(!stored.needs_pairing());
    assert_eq!(push(&mut remote, TV).await, 200);
    tvs.driver.stop().await;
}

#[tokio::test]
async fn the_search_after_30_seconds_stores_the_new_address_and_connects_at_once() {
    let net = ScriptedNetwork::default();
    net.find(&[B]);
    net.certificate(B, TV);
    net.answer(B, Answer::Accept);
    let tvs = Tvs::start(vec![tv(TV, A)], &net).await;
    let mut remote = tvs.remote(&[TV]).await;
    net.attempts(1).await;

    tokio::time::pause();
    let record = net
        .wait_within(Duration::from_secs(60), |r| {
            r.attempts.iter().any(|(_, address)| address == B)
        })
        .await;
    tokio::time::resume();
    let first = record.attempts[0].0;
    let search = record.searches[0];
    let since = search - first;
    assert!(
        since.abs_diff(Duration::from_secs(30)) < Duration::from_millis(100),
        "{record:?}"
    );
    let (found, _) = record.attempts.last().expect("an attempt");
    assert!(*found - search < Duration::from_millis(100), "{record:?}");
    tvs.wait_stored(TV, |tv| tv.address() == B).await;
    net.wait_for(|r| r.open == 1).await;
    assert_eq!(push(&mut remote, TV).await, 200);
    tvs.driver.stop().await;
}

#[tokio::test]
async fn a_report_of_an_old_session_changes_nothing() {
    let net = ScriptedNetwork::default();
    net.answer(A, Answer::Accept);
    let tvs = Tvs::start(vec![tv(TV, A)], &net).await;
    let _remote = tvs.remote(&[TV]).await;
    net.wait_for(|r| r.open == 1).await;

    let old = net.session(0);
    old.end();
    net.wait_for(|r| r.attempts.len() == 2 && r.open == 1).await;
    // The new session is connected and its first report taken.
    tvs.wait_viewed(4).await;
    old.report(|state| state.is_on = false);
    tokio::time::sleep(Duration::from_millis(100)).await;
    let new = net.session(1);
    new.report(|state| state.current_app = "com.example".to_owned());
    tvs.wait_viewed(6).await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(
        tvs.hooks.viewed.lines(),
        [
            format!("{TV} connected Acme"),
            format!("{TV} report Some(true)"),
            format!("{TV} ended"),
            format!("{TV} connected Acme"),
            format!("{TV} report Some(true)"),
            // The app of the new session; nothing of the old one.
            format!("{TV} report None"),
        ]
    );
    tvs.driver.stop().await;
}

#[tokio::test]
async fn one_unreachable_tv_does_not_hold_the_other() {
    let net = ScriptedNetwork::default();
    net.answer(B, Answer::Accept);
    let tvs = Tvs::start(vec![tv(TV, A), tv(OTHER, B)], &net).await;
    let mut remote = tvs.remote(&[TV, OTHER]).await;
    net.wait_for(|r| r.open == 1 && r.attempts.len() >= 2).await;
    assert_eq!(push(&mut remote, OTHER).await, 200);
    assert_eq!(push(&mut remote, TV).await, 503);
    assert_eq!(net.record().keys, [3]);
    assert_eq!(current(&mut remote, TV).await, "UNAVAILABLE");
    assert_eq!(current(&mut remote, OTHER).await, "ON");
    tvs.driver.stop().await;
}

#[tokio::test]
async fn a_new_identity_in_the_record_is_tried_at_once() {
    let net = ScriptedNetwork::default();
    net.answer(A, Answer::Reject);
    net.certificate(A, TV);
    let tvs = Tvs::start(vec![tv(TV, A)], &net).await;
    let mut remote = tvs.remote(&[TV]).await;
    tvs.wait_stored(TV, Tv::needs_pairing).await;

    // Paired again: the TV takes the new identity.
    net.answer(A, Answer::Accept);
    tvs.store
        .devices()
        .update(TV, |tv| tv.set_identity(Some(other_identity())))
        .await
        .expect("stored");
    tvs.targets[TV].send_replace(tvs.stored(TV));
    net.wait_for(|r| r.attempts.len() == 2 && r.open == 1).await;
    tvs.wait_stored(TV, |tv| !tv.needs_pairing()).await;
    assert_eq!(push(&mut remote, TV).await, 200);
    tvs.driver.stop().await;
}

// The simulated TV over TLS, with the production network: real time, short waits.

/// A TV whose identifier is the MAC of the simulated TV, at its address.
fn simulated(tv: &SimulatedTv) -> Tv {
    let mut record = Tv::new(tv.device_id());
    record.set_address(tv.address());
    record.set_identity(Some(identity()));
    // Known, so that its first connection does not connect once more.
    record.set_supports_voice(true);
    record
}

/// Starts the task of the simulated TV with the production network.
async fn start_simulated(tv: &SimulatedTv) -> Tvs {
    let (remote, pairing) = (tv.remote_port(), tv.pairing_port());
    Tvs::start_with(vec![simulated(tv)], |driver| {
        TvNetwork::new(driver.handle.discovery()).with_ports(remote, pairing)
    })
    .await
}

#[tokio::test]
async fn the_simulated_tv_is_connected_gets_a_key_and_is_reconnected() {
    let tv = SimulatedTv::start(TvConfig::default()).await;
    let id = tv.device_id();
    let tvs = start_simulated(&tv).await;
    let mut remote = tvs.remote(&[&id]).await;
    let wait = Duration::from_secs(5);
    tvs.wait_connected(&id, 1).await;
    assert_eq!(push(&mut remote, &id).await, 200);
    tokio::time::timeout(wait, tv.wait_for(|r| r.keys.len() == 1))
        .await
        .expect("the key arrives");

    // The TV closes the connection soon after it started: the next attempt after about 0.5 s.
    tv.close_sessions();
    tokio::time::timeout(wait, tv.wait_for(|r| r.sessions == 2 && r.open == 1))
        .await
        .expect("connected again");
    tvs.wait_connected(&id, 2).await;
    let states = states(&mut remote).await;
    assert_eq!(
        states,
        [
            (id.clone(), "UNAVAILABLE".to_owned()),
            (id.clone(), "ON".to_owned())
        ]
    );
    tvs.wait_stored(&id, |stored| stored.manufacturer() == "Acme")
        .await;
    tvs.driver.stop().await;
}

#[tokio::test]
async fn the_simulated_tv_that_rejects_the_identity_is_marked() {
    let tv = SimulatedTv::start(TvConfig::default()).await;
    tv.reject(Some(Rejection::CertificateUnknown));
    let id = tv.device_id();
    let tvs = start_simulated(&tv).await;
    let mut remote = tvs.remote(&[&id]).await;
    tvs.wait_stored(&id, Tv::needs_pairing).await;
    let record = tv.record();
    assert_eq!(record.rejected, 1, "{record:?}");
    // The certificate was read on the pairing port, and no pairing was started.
    assert_eq!(record.pairing_requests, 0, "{record:?}");
    assert_eq!(push(&mut remote, &id).await, 409);
    assert_eq!(current(&mut remote, &id).await, "UNAVAILABLE");
    tvs.driver.stop().await;
}

// A key press that wakes the Remote (#108, `connection-lifecycle` "A key press that wakes the
// Remote reaches the TV"): the SDK holds the command while the TV connects, at most 1.5 s, the
// default of a TV's connection wait (design D2 of the change connect-wait). These tests add the
// devices without the registry, so the SDK's own default of the same 1.5 s applies; the waits of
// single TVs are tested with the registry in `tests/registry.rs`.

/// The SDK's wait for a connection, the default of a TV's connection wait.
const CONNECT_WAIT: Duration = Duration::from_millis(1500);

/// A test client that waits longer for an answer than the SDK holds a command.
async fn patient(tvs: &Tvs, ids: &[&str]) -> TestRemote {
    patient_remote(&tvs.driver, ids, Duration::from_secs(10)).await
}

/// The TV is ready 800 ms after the TV's "remote start": the key press that woke the Remote
/// reaches it once it is connected, and is answered "ok".
#[tokio::test]
async fn a_key_press_that_wakes_the_remote_reaches_the_tv_once_it_is_connected() {
    let tv = SimulatedTv::start(TvConfig::default()).await;
    let id = tv.device_id();
    let profile = br#"{"manufacturer": "Acme", "settle_ms": 800}"#;
    let profile = profiles::parse("acme.json", profile).expect("a profile");
    let mut record = simulated(&tv);
    record.set_manufacturer("Acme");
    let (remote_port, pairing) = (tv.remote_port(), tv.pairing_port());
    let tvs = Tvs::start_profiled(
        vec![record],
        |driver| TvNetwork::new(driver.handle.discovery()).with_ports(remote_port, pairing),
        Profiles::new(vec![profile.profile]),
    )
    .await;
    let mut remote = patient(&tvs, &[&id]).await;
    let wait = Duration::from_secs(5);
    tvs.wait_connected(&id, 1).await;
    remote
        .send_event("enter_standby", None)
        .await
        .expect("sent");
    tokio::time::timeout(wait, tv.wait_for(|r| r.open == 0))
        .await
        .expect("closed in standby");

    let started = std::time::Instant::now();
    assert_eq!(push(&mut remote, &id).await, 200);
    assert!(started.elapsed() >= Duration::from_millis(800));
    let record = tokio::time::timeout(wait, tv.wait_for(|r| r.keys.len() == 1))
        .await
        .expect("the key arrives");
    assert_eq!(record.sessions, 2, "{record:?}");
    tvs.driver.stop().await;
}

/// A TV that does not answer after the wake: the key press is answered "service unavailable"
/// when the SDK's wait has run out, and nothing is sent later.
#[tokio::test]
async fn a_key_press_that_wakes_the_remote_is_unavailable_after_the_wait_for_a_tv_that_hangs() {
    let net = ScriptedNetwork::default();
    net.answer(A, Answer::Accept);
    let tvs = Tvs::start(vec![tv(TV, A)], &net).await;
    let mut remote = patient(&tvs, &[TV]).await;
    net.wait_for(|r| r.open == 1).await;
    remote
        .send_event("enter_standby", None)
        .await
        .expect("sent");
    net.wait_for(|r| r.open == 0).await;

    net.answer(A, Answer::Hang);
    let started = std::time::Instant::now();
    assert_eq!(push(&mut remote, TV).await, 503);
    let waited = started.elapsed();
    assert!(
        waited >= CONNECT_WAIT - Duration::from_millis(100) && waited < Duration::from_secs(4),
        "{waited:?}"
    );
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(net.record().keys.is_empty());
    tvs.driver.stop().await;
}

/// A TV that refuses the connection after the wake: the failed attempt ends the SDK's wait, and
/// the key press is answered "service unavailable" before the wait has run out.
#[tokio::test]
async fn a_key_press_that_wakes_the_remote_is_unavailable_when_the_attempt_fails() {
    let net = ScriptedNetwork::default();
    net.answer(A, Answer::Accept);
    let tvs = Tvs::start(vec![tv(TV, A)], &net).await;
    let mut remote = patient(&tvs, &[TV]).await;
    net.wait_for(|r| r.open == 1).await;
    remote
        .send_event("enter_standby", None)
        .await
        .expect("sent");
    net.wait_for(|r| r.open == 0).await;

    net.answer(A, Answer::Refuse);
    let started = std::time::Instant::now();
    assert_eq!(push(&mut remote, TV).await, 503);
    assert!(started.elapsed() < CONNECT_WAIT, "{:?}", started.elapsed());
    assert!(net.record().keys.is_empty());
    tvs.driver.stop().await;
}

// The sequencer in the task (ADR 0009, design D7 of the change media-player).

const LONG_PRESS: Duration = Duration::from_millis(800);

fn press(key: &str, direction: Direction) -> Step {
    Step::Send(Command::Key {
        key: key.parse().expect("a key"),
        direction,
    })
}

/// A long press of `key` held for `hold`, as the planning makes it.
fn long(key: &str, hold: Duration) -> Command {
    Command::Run(Run::new(vec![
        press(key, Direction::StartLong),
        Step::Wait(hold),
        press(key, Direction::EndLong),
    ]))
}

fn one(key: &str, direction: Direction) -> Command {
    Command::Run(Run::new(vec![press(key, direction)]))
}

const START_CENTER: &str = "key 23 START_LONG";
const END_CENTER: &str = "key 23 END_LONG";
const START_FF: &str = "key 90 START_LONG";
const END_FF: &str = "key 90 END_LONG";

/// A connected TV of the scripted network, used by a Remote.
async fn connected(net: &ScriptedNetwork) -> (Tvs, TestRemote) {
    net.answer(A, Answer::Accept);
    let tvs = Tvs::start(vec![tv(TV, A)], net).await;
    let remote = tvs.remote(&[TV]).await;
    net.wait_for(|r| r.open == 1).await;
    (tvs, remote)
}

#[tokio::test]
async fn a_long_press_is_its_start_and_its_end_800_ms_later_and_is_answered_after_the_end() {
    let net = ScriptedNetwork::default();
    let (tvs, _remote) = connected(&net).await;
    tokio::time::pause();
    let sent = tvs.send(TV, long("DPAD_CENTER", LONG_PRESS));
    let record = net.wait_for(|r| r.at(END_CENTER).is_some()).await;
    let (result, answered) = sent.await.expect("answered");
    tokio::time::resume();
    assert_eq!(result, Ok(()));
    let (start, end) = (record.at(START_CENTER), record.at(END_CENTER));
    let (Some(start), Some(end)) = (start, end) else {
        panic!("{:?}", record.lines());
    };
    assert!(about(end - start, LONG_PRESS), "{:?}", end - start);
    assert!(answered >= end);
    tvs.driver.stop().await;
}

#[tokio::test]
async fn a_second_command_waits_for_the_end_of_the_first() {
    let net = ScriptedNetwork::default();
    let (tvs, _remote) = connected(&net).await;
    tokio::time::pause();
    let first = tvs.send(TV, long("DPAD_CENTER", LONG_PRESS));
    tokio::task::yield_now().await;
    let second = tvs.send(TV, one("HOME", Direction::Short));
    assert_eq!(second.await.expect("answered").0, Ok(()));
    assert_eq!(first.await.expect("answered").0, Ok(()));
    tokio::time::resume();
    assert_eq!(
        net.record().lines(),
        [START_CENTER, END_CENTER, "key 3 SHORT"]
    );
    tvs.driver.stop().await;
}

#[tokio::test]
async fn standby_during_a_long_press_ends_it_before_the_session_is_closed() {
    let net = ScriptedNetwork::default();
    let (tvs, mut remote) = connected(&net).await;
    let sent = tvs.send(TV, long("DPAD_CENTER", Duration::from_secs(5)));
    net.wait_for(|r| r.at(START_CENTER).is_some()).await;
    remote
        .send_event("enter_standby", None)
        .await
        .expect("sent");
    net.wait_for(|r| r.open == 0).await;
    assert_eq!(net.record().lines(), [START_CENTER, END_CENTER, "closed"]);
    assert_eq!(
        sent.await.expect("answered").0,
        Err(CommandError::NotConnected)
    );
    tvs.driver.stop().await;
}

#[tokio::test]
async fn standby_after_a_begin_ends_it_before_the_session_is_closed() {
    let net = ScriptedNetwork::default();
    let (tvs, mut remote) = connected(&net).await;
    let begin = tvs.send(TV, one("MEDIA_FAST_FORWARD", Direction::StartLong));
    assert_eq!(begin.await.expect("answered").0, Ok(()));
    // Other commands pass while it is held.
    let home = tvs.send(TV, one("HOME", Direction::Short));
    assert_eq!(home.await.expect("answered").0, Ok(()));
    remote
        .send_event("enter_standby", None)
        .await
        .expect("sent");
    net.wait_for(|r| r.open == 0).await;
    assert_eq!(
        net.record().lines(),
        [START_FF, "key 3 SHORT", END_FF, "closed"]
    );
    tvs.driver.stop().await;
}

#[tokio::test]
async fn a_removed_tv_ends_its_long_press_before_the_close_in_time() {
    let net = ScriptedNetwork::default();
    let (mut tvs, _remote) = connected(&net).await;
    let _sent = tvs.send(TV, long("DPAD_CENTER", Duration::from_secs(5)));
    net.wait_for(|r| r.at(START_CENTER).is_some()).await;
    let removed = Instant::now();
    // The registry drops the record of a removed TV: its task ends.
    tvs.targets.remove(TV);
    net.wait_within(STOP_LIMIT, |r| r.open == 0).await;
    assert!(removed.elapsed() < STOP_LIMIT);
    assert_eq!(net.record().lines(), [START_CENTER, END_CENTER, "closed"]);
    tvs.driver.stop().await;
}

#[tokio::test]
async fn stop_ends_a_begun_press_before_the_close_in_time() {
    let net = ScriptedNetwork::default();
    net.answer(A, Answer::Accept);
    let dir = TestDir::new();
    let (store, _) = TvStore::open(dir.path()).await.expect("a store");
    store
        .devices()
        .replace(vec![tv(TV, A)])
        .await
        .expect("stored");
    let driver = Driver::start().await;
    let hooks = TestHooks::default();
    let devices = Devices::start(driver.handle.clone(), store, hooks.clone(), net.clone());
    let _remote = remote(&driver, &[TV]).await;
    net.wait_for(|r| r.open == 1).await;
    let begun = hooks
        .commands(TV)
        .send(one("MEDIA_FAST_FORWARD", Direction::StartLong))
        .await;
    assert_eq!(begun, Ok(()));

    let stopped = Instant::now();
    devices.stop().await;
    assert!(stopped.elapsed() < STOP_LIMIT);
    assert_eq!(net.record().lines(), [START_FF, END_FF, "closed"]);
    driver.stop().await;
}

#[tokio::test]
async fn a_lost_connection_during_a_long_press_sends_nothing_more() {
    let net = ScriptedNetwork::default();
    let (tvs, _remote) = connected(&net).await;
    let sent = tvs.send(TV, long("DPAD_CENTER", LONG_PRESS));
    net.wait_for(|r| r.at(START_CENTER).is_some()).await;
    net.session(0).end();
    assert_eq!(
        sent.await.expect("answered").0,
        Err(CommandError::NotConnected)
    );
    net.wait_for(|r| r.attempts.len() == 2 && r.open == 1).await;
    pass(Duration::from_secs(2)).await;
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(net.record().lines(), [START_CENTER, "closed"]);
    // A command on the new session is sent.
    let home = tvs.send(TV, one("HOME", Direction::Short));
    assert_eq!(home.await.expect("answered").0, Ok(()));
    tvs.driver.stop().await;
}

#[tokio::test]
async fn a_waiting_command_nobody_waits_for_is_not_sent() {
    let net = ScriptedNetwork::default();
    let (tvs, _remote) = connected(&net).await;
    tokio::time::pause();
    let first = tvs.send(TV, long("DPAD_CENTER", LONG_PRESS));
    tokio::task::yield_now().await;
    // The handler of the second stops waiting while the first is held, as after the SDK's
    // deadline.
    let commands = tvs.commands[TV].clone();
    let dropped = tokio::time::timeout(
        Duration::from_millis(100),
        commands.send(one("HOME", Direction::Short)),
    )
    .await;
    assert!(dropped.is_err());
    assert_eq!(first.await.expect("answered").0, Ok(()));
    tokio::time::advance(Duration::from_secs(1)).await;
    tokio::time::resume();
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(net.record().lines(), [START_CENTER, END_CENTER]);
    tvs.driver.stop().await;
}

// The sequencer against the simulated TV over TLS.

/// The keys the simulated TV received, as `(code, direction)`.
fn received(tv: &SimulatedTv) -> Vec<(i32, i32)> {
    tv.record()
        .keys
        .iter()
        .map(|press| (press.key_code, press.direction))
        .collect()
}

#[tokio::test]
async fn the_directions_of_the_key_press_actions_reach_the_simulated_tv() {
    let tv = SimulatedTv::start(TvConfig::default()).await;
    let id = tv.device_id();
    let tvs = start_simulated(&tv).await;
    let _remote = tvs.remote(&[&id]).await;
    let wait = Duration::from_secs(5);
    tvs.wait_connected(&id, 1).await;
    let (short, start, end) = (
        Direction::Short as i32,
        Direction::StartLong as i32,
        Direction::EndLong as i32,
    );

    let held = tvs.send(&id, long("DPAD_CENTER", Duration::from_millis(300)));
    assert_eq!(held.await.expect("answered").0, Ok(()));
    let double = Command::Run(Run::new(vec![
        press("HOME", Direction::Short),
        press("HOME", Direction::Short),
    ]));
    assert_eq!(tvs.send(&id, double).await.expect("answered").0, Ok(()));
    for direction in [Direction::StartLong, Direction::EndLong] {
        let command = one("MEDIA_FAST_FORWARD", direction);
        assert_eq!(tvs.send(&id, command).await.expect("answered").0, Ok(()));
    }
    let link = Command::LaunchApp("netflix://".to_owned());
    assert_eq!(tvs.send(&id, link).await.expect("answered").0, Ok(()));
    let record = tokio::time::timeout(wait, tv.wait_for(|r| r.app_links.len() == 1))
        .await
        .expect("all arrived");
    assert_eq!(
        received(&tv),
        [
            (23, start),
            (23, end),
            (3, short),
            (3, short),
            (90, start),
            (90, end)
        ]
    );
    assert_eq!(record.app_links, ["netflix://"]);
    tvs.driver.stop().await;
}

#[tokio::test]
async fn the_simulated_tv_gets_the_end_of_a_begun_press_before_the_close() {
    let tv = SimulatedTv::start(TvConfig::default()).await;
    let id = tv.device_id();
    let tvs = start_simulated(&tv).await;
    let mut remote = tvs.remote(&[&id]).await;
    let wait = Duration::from_secs(5);
    tvs.wait_connected(&id, 1).await;
    let begin = one("MEDIA_FAST_FORWARD", Direction::StartLong);
    assert_eq!(tvs.send(&id, begin).await.expect("answered").0, Ok(()));
    remote
        .send_event("enter_standby", None)
        .await
        .expect("sent");
    tokio::time::timeout(wait, tv.wait_for(|r| r.open == 0))
        .await
        .expect("closed");
    // What the TV received before the connection closed.
    let (start, end) = (Direction::StartLong as i32, Direction::EndLong as i32);
    assert_eq!(received(&tv), [(90, start), (90, end)]);
    tvs.driver.stop().await;
}

// Google Cast in the task (design D2 to D4 of the change cast-media-info), with a fake connector.

const VOLUME_UP: &str = "key 24 SHORT";

/// A paired TV with the option "Google Cast media information".
fn cast_tv() -> Tv {
    let mut record = tv(TV, A);
    record.options_mut().cast_media_info = true;
    record
}

/// What the fake receiver reports: a song in session `s1`, the volume at 40 percent.
fn song(control: ControlType) -> CastState {
    CastState {
        receiver: Some(ReceiverStatus {
            app: Some(App {
                display_name: Some("Music".to_owned()),
                session_id: Some("s1".to_owned()),
                transport_id: Some("t1".to_owned()),
                ..App::default()
            }),
            volume: CastVolume {
                level: Some(0.4),
                muted: Some(false),
                control_type: Some(control),
                step_interval: Some(0.05),
            },
            ..ReceiverStatus::default()
        }),
        media: Some(Media {
            transport: "t1".to_owned(),
            session: "s1".to_owned(),
            taken: Instant::now().into_std(),
            status: MediaStatus {
                player_state: Some(PlayerState::Playing),
                current_time: Some(10.0),
                media_session_id: Some(1),
                metadata: Some(Metadata {
                    title: Some("Song".to_owned()),
                    ..Metadata::default()
                }),
                ..MediaStatus::default()
            },
        }),
    }
}

/// A TV with the option, connected and used by a Remote, with Google Cast answering as `cast`
/// says and starting with `state`.
async fn connected_cast(
    net: &ScriptedNetwork,
    cast: CastAnswer,
    state: CastState,
) -> (Tvs, TestRemote) {
    net.answer(A, Answer::Accept);
    net.google_cast().answer(cast);
    net.google_cast().start_with(state);
    let tvs = Tvs::start(vec![cast_tv()], net).await;
    let remote = tvs.remote(&[TV]).await;
    net.wait_for(|r| r.open == 1).await;
    if cast == CastAnswer::Accept {
        net.google_cast().wait_for(|r| r.open == 1).await;
        tvs.wait_viewed_line(&format!("{TV} cast Song")).await;
    }
    (tvs, remote)
}

fn seek(position: u32) -> Command {
    Command::Run(Run::new(vec![Step::Send(Command::Seek(position))]))
}

fn volume_up(step: u8) -> Command {
    Command::Run(Run::new(vec![Step::Send(Command::Volume {
        change: VolumeChange::Up(step),
        key: "VOLUME_UP".parse().expect("a key"),
    })]))
}

impl Tvs {
    /// Waits until the views were told `line`.
    async fn wait_viewed_line(&self, line: &str) {
        for _ in 0..250 {
            if self.hooks.viewed.lines().iter().any(|l| l == line) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!("{line} not in {:?}", self.hooks.viewed.lines());
    }

    fn viewed_count(&self, line: &str) -> usize {
        self.hooks
            .viewed
            .lines()
            .iter()
            .filter(|l| *l == line)
            .count()
    }
}

#[tokio::test]
async fn google_cast_follows_the_option_and_the_remote_connection() {
    let net = ScriptedNetwork::default();
    let (tvs, _remote) =
        connected_cast(&net, CastAnswer::Accept, song(ControlType::Attenuation)).await;
    let record = net.google_cast().record();
    assert_eq!(record.attempts.len(), 1);
    assert_eq!(
        record.attempts[0].1.to_string(),
        A,
        "the address of the remote connection"
    );
    // The option turned off: closed, and what it showed is cleared.
    let mut off = cast_tv();
    off.options_mut().cast_media_info = false;
    tvs.targets[TV].send_replace(off);
    net.google_cast().wait_for(|r| r.open == 0).await;
    tvs.wait_viewed_line(&format!("{TV} cast lost")).await;
    tvs.driver.stop().await;
}

#[tokio::test]
async fn a_seek_reaches_the_session_and_a_refused_one_is_an_error() {
    let net = ScriptedNetwork::default();
    let (tvs, _remote) =
        connected_cast(&net, CastAnswer::Accept, song(ControlType::Attenuation)).await;
    let sent = tvs.send(TV, seek(600));
    assert_eq!(sent.await.expect("answered").0, Ok(()));
    assert_eq!(net.google_cast().record().lines(), ["seek 600"]);
    net.google_cast().reply(CastReply::Refuse);
    let refused = tvs.send(TV, seek(30));
    assert_eq!(
        refused.await.expect("answered").0,
        Err(CommandError::Cast(google_cast::ErrorKind::Refused))
    );
    tvs.driver.stop().await;
}

#[tokio::test]
async fn a_request_without_an_answer_fails_after_5_seconds_and_the_next_key_waits_for_it() {
    let net = ScriptedNetwork::default();
    let (tvs, _remote) =
        connected_cast(&net, CastAnswer::Accept, song(ControlType::Attenuation)).await;
    net.google_cast().reply(CastReply::Hang);
    tokio::time::pause();
    let started = Instant::now();
    let sought = tvs.send(TV, seek(600));
    tokio::task::yield_now().await;
    let home = tvs.send(TV, one("HOME", Direction::Short));
    let (result, answered) = sought.await.expect("answered");
    assert_eq!(
        result,
        Err(CommandError::Cast(google_cast::ErrorKind::Timeout))
    );
    assert!(
        about(answered - started, Duration::from_secs(5)),
        "{:?}",
        answered - started
    );
    assert_eq!(home.await.expect("answered").0, Ok(()));
    tokio::time::resume();
    let record = net.record();
    let sent = record.at("key 3 SHORT").expect("the key was sent");
    assert!(sent >= answered, "the key waited for the request");
    tvs.driver.stop().await;
}

#[tokio::test]
async fn two_volume_steps_in_a_row_add_up() {
    let net = ScriptedNetwork::default();
    let (tvs, _remote) =
        connected_cast(&net, CastAnswer::Accept, song(ControlType::Attenuation)).await;
    let first = tvs.send(TV, volume_up(5));
    tokio::task::yield_now().await;
    let second = tvs.send(TV, volume_up(5));
    assert_eq!(first.await.expect("answered").0, Ok(()));
    assert_eq!(second.await.expect("answered").0, Ok(()));
    assert_eq!(
        net.google_cast().record().lines(),
        ["volume 0.45", "volume 0.5"]
    );
    assert!(net.record().keys.is_empty(), "no key");
    tvs.driver.stop().await;
}

#[tokio::test]
async fn a_volume_step_with_a_fixed_volume_or_without_google_cast_presses_the_key() {
    // Fixed.
    let net = ScriptedNetwork::default();
    let (tvs, _remote) = connected_cast(&net, CastAnswer::Accept, song(ControlType::Fixed)).await;
    assert_eq!(
        tvs.send(TV, volume_up(5)).await.expect("answered").0,
        Ok(())
    );
    assert_eq!(net.record().lines(), [VOLUME_UP]);
    assert!(net.google_cast().record().requests.is_empty());
    tvs.driver.stop().await;
    // Google Cast down.
    let net = ScriptedNetwork::default();
    let (tvs, _remote) = connected_cast(&net, CastAnswer::Refuse, CastState::default()).await;
    net.google_cast().wait_for(|r| !r.attempts.is_empty()).await;
    assert_eq!(
        tvs.send(TV, volume_up(5)).await.expect("answered").0,
        Ok(())
    );
    assert_eq!(net.record().lines(), [VOLUME_UP]);
    tvs.driver.stop().await;
}

#[tokio::test]
async fn a_google_cast_attempt_that_never_returns_holds_nothing_and_ends_after_10_seconds() {
    let net = ScriptedNetwork::default();
    let (tvs, _remote) = connected_cast(&net, CastAnswer::Hang, CastState::default()).await;
    net.google_cast().wait_for(|r| r.attempts.len() == 1).await;
    // The remote connection is up and a key is sent meanwhile.
    assert_eq!(
        tvs.send(TV, one("HOME", Direction::Short))
            .await
            .expect("answered")
            .0,
        Ok(())
    );
    let attempted = net.google_cast().record().attempts[0].0;
    pass(Duration::from_secs(9)).await;
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(net.google_cast().record().abandoned, 0, "still running");
    pass(Duration::from_secs(2)).await;
    let record = net.google_cast().wait_for(|r| r.abandoned == 1).await;
    assert_eq!(record.attempts.len(), 1);
    let stopped = Instant::now() - attempted;
    assert!(stopped >= Duration::from_secs(10), "{stopped:?}");
    tvs.driver.stop().await;
}

#[tokio::test]
async fn a_lost_session_after_5_minutes_is_opened_again_at_once_without_clearing() {
    let net = ScriptedNetwork::default();
    let (tvs, _remote) =
        connected_cast(&net, CastAnswer::Accept, song(ControlType::Attenuation)).await;
    pass(Duration::from_secs(300)).await;
    net.google_cast().session(0).end();
    net.google_cast()
        .wait_for(|r| r.attempts.len() == 2 && r.open == 1)
        .await;
    tvs.wait_viewed(4).await;
    assert_eq!(tvs.viewed_count(&format!("{TV} cast lost")), 0);
    assert_eq!(tvs.viewed_count(&format!("{TV} cast Song")), 2);
    tvs.driver.stop().await;
}

#[tokio::test]
async fn a_lost_session_whose_reopening_fails_is_cleared_once() {
    let net = ScriptedNetwork::default();
    let (tvs, _remote) =
        connected_cast(&net, CastAnswer::Accept, song(ControlType::Attenuation)).await;
    pass(Duration::from_secs(300)).await;
    net.google_cast().answer(CastAnswer::Refuse);
    net.google_cast().session(0).end();
    tvs.wait_viewed_line(&format!("{TV} cast lost")).await;
    // Further attempts fail: no second clearing.
    for _ in 0..3 {
        let attempts = net.google_cast().record().attempts.len();
        pass(Duration::from_secs(20)).await;
        net.google_cast()
            .wait_for(|r| r.attempts.len() > attempts)
            .await;
    }
    assert_eq!(tvs.viewed_count(&format!("{TV} cast lost")), 1);
    tvs.driver.stop().await;
}

#[tokio::test]
async fn standby_of_the_remote_closes_google_cast_and_the_remote_session() {
    let net = ScriptedNetwork::default();
    let (tvs, mut remote) =
        connected_cast(&net, CastAnswer::Accept, song(ControlType::Attenuation)).await;
    remote
        .send_event("enter_standby", None)
        .await
        .expect("sent");
    net.wait_for(|r| r.open == 0).await;
    net.google_cast().wait_for(|r| r.open == 0).await;
    assert_eq!(net.google_cast().record().close_calls, 1);
    tvs.driver.stop().await;
}

#[tokio::test]
async fn stop_with_a_google_cast_session_that_does_not_close_ends_in_time() {
    let net = ScriptedNetwork::default();
    net.answer(A, Answer::Accept);
    net.google_cast().answer(CastAnswer::Accept);
    net.google_cast().start_with(song(ControlType::Attenuation));
    net.google_cast().close_hangs(true);
    let dir = TestDir::new();
    let (store, _) = TvStore::open(dir.path()).await.expect("a store");
    store
        .devices()
        .replace(vec![cast_tv()])
        .await
        .expect("stored");
    let driver = Driver::start().await;
    let hooks = TestHooks::default();
    let devices = Devices::start(driver.handle.clone(), store, hooks.clone(), net.clone());
    let _remote = remote(&driver, &[TV]).await;
    net.google_cast().wait_for(|r| r.open == 1).await;
    let stopped = Instant::now();
    devices.stop().await;
    assert!(stopped.elapsed() < STOP_LIMIT, "{:?}", stopped.elapsed());
    driver.stop().await;
}

#[tokio::test]
async fn a_snapshot_of_a_stopped_session_reaches_no_view() {
    let net = ScriptedNetwork::default();
    let (tvs, _remote) =
        connected_cast(&net, CastAnswer::Accept, song(ControlType::Attenuation)).await;
    let session = net.google_cast().session(0);
    let mut off = cast_tv();
    off.options_mut().cast_media_info = false;
    tvs.targets[TV].send_replace(off);
    tvs.wait_viewed_line(&format!("{TV} cast lost")).await;
    let before = tvs.hooks.viewed.lines();
    session.report(|state| {
        if let Some(media) = state.media.as_mut() {
            media.status.current_time = Some(99.0);
        }
    });
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert_eq!(tvs.hooks.viewed.lines(), before);
    tvs.driver.stop().await;
}

// The runs, holds and releases of the remote entity (design D7, D9 of the change remote-entity).
mod remote_runs {
    use intg_androidtv::device::commands::{AnswerWhen, EntityId, SameKey};

    use super::*;

    const START_DOWN: &str = "key 20 START_LONG";
    const END_DOWN: &str = "key 20 END_LONG";
    const DOWN: &str = "key 20 SHORT";
    const UP: &str = "key 19 SHORT";

    fn remote_entity() -> EntityId {
        EntityId(format!("remote.{TV}"))
    }

    /// `repeat` presses of `key`, `delay` apart, as the planner of the remote entity makes a
    /// `send_cmd`.
    fn repeated(key: &str, repeat: usize, delay: Duration) -> Command {
        let mut steps = Vec::new();
        for n in 0..repeat {
            if n > 0 {
                steps.push(Step::Wait(delay));
            }
            steps.push(press(key, Direction::Short));
        }
        let answer = if repeat > 2 {
            AnswerWhen::Started
        } else {
            AnswerWhen::Done
        };
        Command::Run(
            Run::new(steps)
                .answered(answer)
                .of(remote_entity())
                .replaced_by(SameKey {
                    command: key.to_owned(),
                    hold: Duration::ZERO,
                }),
        )
    }

    /// The hold of a button of the remote entity.
    fn hold(key: &str) -> Command {
        Command::Hold(Run::new(vec![press(key, Direction::StartLong)]).of(remote_entity()))
    }

    fn release() -> Command {
        Command::Release(remote_entity())
    }

    #[tokio::test]
    async fn the_steps_of_a_run_reach_the_session_at_the_planned_times() {
        let net = ScriptedNetwork::default();
        let (tvs, _remote) = connected(&net).await;
        tokio::time::pause();
        let started = Instant::now();
        let sent = tvs.send(TV, repeated("DPAD_DOWN", 4, Duration::from_millis(200)));
        let (result, answered) = sent.await.expect("answered");
        assert_eq!(result, Ok(()));
        let record = net
            .wait_for(|r| r.wire.iter().filter(|(_, l)| l == DOWN).count() == 4)
            .await;
        tokio::time::resume();
        let times: Vec<Duration> = record
            .wire
            .iter()
            .filter(|(_, line)| line == DOWN)
            .map(|(at, _)| *at - started)
            .collect();
        assert!(about(times[0], Duration::ZERO), "{times:?}");
        // Each wait from the hand-over of the press before.
        for pair in times.windows(2) {
            assert!(
                about(pair[1] - pair[0], Duration::from_millis(200)),
                "{times:?}"
            );
        }
        // Answered at the first press, before the second.
        assert!(answered - started < Duration::from_millis(200));
        tvs.driver.stop().await;
    }

    #[tokio::test]
    async fn a_media_player_key_during_a_remote_run_follows_its_last_step() {
        let net = ScriptedNetwork::default();
        let (tvs, _remote) = connected(&net).await;
        tokio::time::pause();
        let run = tvs.send(TV, repeated("DPAD_DOWN", 3, Duration::from_millis(200)));
        assert_eq!(run.await.expect("answered").0, Ok(()));
        let up = tvs.send(TV, one("DPAD_UP", Direction::Short));
        assert_eq!(up.await.expect("answered").0, Ok(()));
        tokio::time::resume();
        assert_eq!(net.record().lines(), [DOWN, DOWN, DOWN, UP]);
        tvs.driver.stop().await;
    }

    #[tokio::test]
    async fn a_media_player_key_during_a_hold_follows_its_end() {
        let net = ScriptedNetwork::default();
        let (tvs, _remote) = connected(&net).await;
        let held = tvs.send(TV, hold("DPAD_DOWN"));
        assert_eq!(held.await.expect("answered").0, Ok(()));
        let up = tvs.send(TV, one("DPAD_UP", Direction::Short));
        assert_eq!(up.await.expect("answered").0, Ok(()));
        // The release afterwards sends nothing more.
        let released = tvs.send(TV, release());
        assert_eq!(released.await.expect("answered").0, Ok(()));
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert_eq!(net.record().lines(), [START_DOWN, END_DOWN, UP]);
        tvs.driver.stop().await;
    }

    #[tokio::test]
    async fn a_release_ends_a_hold_and_a_release_without_one_stops_the_run() {
        let net = ScriptedNetwork::default();
        let (tvs, _remote) = connected(&net).await;
        let held = tvs.send(TV, hold("DPAD_DOWN"));
        assert_eq!(held.await.expect("answered").0, Ok(()));
        let released = tvs.send(TV, release());
        assert_eq!(released.await.expect("answered").0, Ok(()));
        net.wait_for(|r| r.at(END_DOWN).is_some()).await;
        // A long repetition, stopped after its second press.
        tokio::time::pause();
        let run = tvs.send(TV, repeated("DPAD_DOWN", 10, Duration::from_millis(200)));
        assert_eq!(run.await.expect("answered").0, Ok(()));
        tokio::time::advance(Duration::from_millis(250)).await;
        let stopped = tvs.send(TV, release());
        assert_eq!(stopped.await.expect("answered").0, Ok(()));
        tokio::time::advance(Duration::from_secs(3)).await;
        tokio::time::resume();
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert_eq!(net.record().lines(), [START_DOWN, END_DOWN, DOWN, DOWN]);
        tvs.driver.stop().await;
    }

    #[tokio::test]
    async fn standby_during_a_hold_ends_it_before_the_session_is_closed() {
        let net = ScriptedNetwork::default();
        let (tvs, mut remote) = connected(&net).await;
        let held = tvs.send(TV, hold("DPAD_CENTER"));
        assert_eq!(held.await.expect("answered").0, Ok(()));
        remote
            .send_event("enter_standby", None)
            .await
            .expect("sent");
        net.wait_for(|r| r.open == 0).await;
        assert_eq!(net.record().lines(), [START_CENTER, END_CENTER, "closed"]);
        tvs.driver.stop().await;
    }

    #[tokio::test]
    async fn a_removed_tv_ends_its_hold_before_the_close_in_time() {
        let net = ScriptedNetwork::default();
        let (mut tvs, _remote) = connected(&net).await;
        let held = tvs.send(TV, hold("DPAD_CENTER"));
        assert_eq!(held.await.expect("answered").0, Ok(()));
        let removed = Instant::now();
        tvs.targets.remove(TV);
        net.wait_within(STOP_LIMIT, |r| r.open == 0).await;
        assert!(removed.elapsed() < STOP_LIMIT);
        assert_eq!(net.record().lines(), [START_CENTER, END_CENTER, "closed"]);
        tvs.driver.stop().await;
    }

    #[tokio::test]
    async fn stop_ends_a_hold_before_the_close_in_time() {
        let net = ScriptedNetwork::default();
        net.answer(A, Answer::Accept);
        let dir = TestDir::new();
        let (store, _) = TvStore::open(dir.path()).await.expect("a store");
        store
            .devices()
            .replace(vec![tv(TV, A)])
            .await
            .expect("stored");
        let driver = Driver::start().await;
        let hooks = TestHooks::default();
        let devices = Devices::start(driver.handle.clone(), store, hooks.clone(), net.clone());
        let _remote = remote(&driver, &[TV]).await;
        net.wait_for(|r| r.open == 1).await;
        assert_eq!(hooks.commands(TV).send(hold("DPAD_CENTER")).await, Ok(()));
        let stopped = Instant::now();
        devices.stop().await;
        assert!(stopped.elapsed() < STOP_LIMIT);
        assert_eq!(net.record().lines(), [START_CENTER, END_CENTER, "closed"]);
        driver.stop().await;
    }

    #[tokio::test]
    async fn a_lost_connection_during_a_sequence_sends_nothing_more() {
        let net = ScriptedNetwork::default();
        let (tvs, _remote) = connected(&net).await;
        let run = tvs.send(TV, repeated("DPAD_DOWN", 5, Duration::from_millis(300)));
        assert_eq!(run.await.expect("answered").0, Ok(()));
        net.wait_for(|r| r.wire.iter().filter(|(_, l)| l == DOWN).count() == 2)
            .await;
        net.session(0).end();
        net.wait_for(|r| r.attempts.len() == 2 && r.open == 1).await;
        pass(Duration::from_secs(3)).await;
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert_eq!(net.record().lines(), [DOWN, DOWN, "closed"]);
        tvs.driver.stop().await;
    }

    #[tokio::test]
    async fn the_simulated_tv_gets_a_hold_as_its_start_and_its_end() {
        let tv = SimulatedTv::start(TvConfig::default()).await;
        let id = tv.device_id();
        let tvs = start_simulated(&tv).await;
        let _remote = tvs.remote(&[&id]).await;
        let wait = Duration::from_secs(5);
        tvs.wait_connected(&id, 1).await;
        let entity = EntityId(format!("remote.{id}"));
        let held = Command::Hold(
            Run::new(vec![press("DPAD_CENTER", Direction::StartLong)]).of(entity.clone()),
        );
        assert_eq!(tvs.send(&id, held).await.expect("answered").0, Ok(()));
        let released = Command::Release(entity);
        assert_eq!(tvs.send(&id, released).await.expect("answered").0, Ok(()));
        tokio::time::timeout(wait, tv.wait_for(|r| r.keys.len() == 2))
            .await
            .expect("both arrived");
        let (start, end) = (Direction::StartLong as i32, Direction::EndLong as i32);
        assert_eq!(received(&tv), [(23, start), (23, end)]);
        tvs.driver.stop().await;
    }

    #[tokio::test]
    async fn the_simulated_tv_gets_the_end_of_a_hold_before_the_close() {
        let tv = SimulatedTv::start(TvConfig::default()).await;
        let id = tv.device_id();
        let tvs = start_simulated(&tv).await;
        let mut remote = tvs.remote(&[&id]).await;
        let wait = Duration::from_secs(5);
        tvs.wait_connected(&id, 1).await;
        let entity = EntityId(format!("remote.{id}"));
        let held =
            Command::Hold(Run::new(vec![press("VOLUME_DOWN", Direction::StartLong)]).of(entity));
        assert_eq!(tvs.send(&id, held).await.expect("answered").0, Ok(()));
        remote
            .send_event("enter_standby", None)
            .await
            .expect("sent");
        tokio::time::timeout(wait, tv.wait_for(|r| r.open == 0))
            .await
            .expect("closed");
        let (start, end) = (Direction::StartLong as i32, Direction::EndLong as i32);
        assert_eq!(received(&tv), [(25, start), (25, end)]);
        tvs.driver.stop().await;
    }
}

// The voice start in the task (design D4, D5, D9, D11, D17 of the change voice-assistant).
mod voice_start {
    use androidtv_remote::session::{VoiceEvent, VoiceStart, VoiceTrigger};
    use intg_androidtv::device::commands::{EntityId, VoiceEnd, VoiceLink};
    use intg_androidtv::profiles;
    use proptest::prelude::*;

    use super::*;
    use crate::support::devices::SILENCE;

    /// The line of a start with the search key, the trigger of "Voice search".
    const START_KEY: &str = "voice start key 84";
    const START_PTT: &str = "voice start ptt";

    /// A paired TV stored as supporting voice (design D2 of the change voice-by-support).
    fn voice_tv() -> Tv {
        let mut tv = tv(TV, A);
        tv.set_supports_voice(true);
        tv
    }

    fn push_to_talk() -> VoiceStart {
        VoiceStart {
            trigger: VoiceTrigger::PushToTalk,
            ..VoiceStart::default()
        }
    }

    /// A connected TV with voice, used by a Remote.
    async fn connected_voice(net: &ScriptedNetwork) -> (Tvs, TestRemote) {
        net.answer(A, Answer::Accept);
        net.offer_voice(true);
        net.offer_push_to_talk(true);
        let tvs = Tvs::start(vec![voice_tv()], net).await;
        let remote = tvs.remote(&[TV]).await;
        tvs.wait_connected(TV, 1).await;
        (tvs, remote)
    }

    impl Tvs {
        /// Starts a voice session on the TV.
        fn voice(
            &self,
            start: VoiceStart,
        ) -> tokio::task::JoinHandle<Result<VoiceLink, CommandError>> {
            let commands = self.commands[TV].clone();
            tokio::spawn(async move { commands.voice(start).await })
        }
    }

    async fn link(tvs: &Tvs, start: VoiceStart) -> VoiceLink {
        tvs.voice(start)
            .await
            .expect("answered")
            .expect("a voice session")
    }

    // 5.1, 5.2: what a connection asks for and learns.

    #[tokio::test]
    async fn a_tv_with_voice_asks_for_voice_and_push_to_talk_and_learns_the_offer() {
        let net = ScriptedNetwork::default();
        let (tvs, _remote) = connected_voice(&net).await;
        let options = &net.record().options[0];
        assert!(options.voice && options.ptt, "{options:?}");
        assert_eq!(options.settle, Duration::from_millis(100));
        assert_eq!(
            tvs.hooks.viewed.lines()[0],
            format!("{TV} connected Acme voice ptt")
        );
        // Stored without push-to-talk, offered: stored with it at the connection.
        tvs.wait_stored(TV, Tv::supports_push_to_talk).await;

        // No longer offered: stored without it at the next connection.
        net.offer_push_to_talk(false);
        net.session(0).end();
        tvs.wait_connected(TV, 2).await;
        tvs.wait_stored(TV, |tv| !tv.supports_push_to_talk()).await;
        tvs.driver.stop().await;
    }

    /// A TV stored as not supporting voice, whose connection does not report voice either: asked
    /// for neither, and stored so (design D2 of the change voice-by-support).
    #[tokio::test]
    async fn a_tv_without_voice_asks_for_neither() {
        let net = ScriptedNetwork::default();
        net.offer_push_to_talk(true);
        let (tvs, _remote) = connected(&net).await;
        tvs.wait_connected(TV, 1).await;
        let options = &net.record().options[0];
        assert!(!options.voice && !options.ptt, "{options:?}");
        assert_eq!(tvs.hooks.viewed.lines()[0], format!("{TV} connected Acme"));
        // What the TV offers is stored all the same.
        tvs.wait_stored(TV, Tv::supports_push_to_talk).await;
        let refused = tvs.voice(VoiceStart::default()).await.expect("answered");
        assert_eq!(refused.err(), Some(CommandError::VoiceNotGranted));
        assert!(net.record().lines().is_empty(), "nothing at the TV");
        assert!(!tvs.stored(TV).supports_voice());
        assert_eq!(net.record().attempts.len(), 1, "{:?}", net.record());
        tvs.driver.stop().await;
    }

    /// Spec `device-pairing` "A connection adds it" and "Voice support added": a TV stored as not
    /// supporting voice whose connection reports voice is stored as supporting it, and connected
    /// once more, asking for voice (design D1, D2 of the change voice-by-support). The record
    /// reaches the task through its watch, as the registry passes it on after a change of the
    /// store.
    #[tokio::test]
    async fn a_connection_that_reports_voice_stores_it_and_connects_once_more() {
        let net = ScriptedNetwork::default();
        net.offer_voice(true);
        net.offer_push_to_talk(true);
        let (tvs, _remote) = connected(&net).await;
        tvs.wait_connected(TV, 1).await;
        let options = &net.record().options[0];
        assert!(!options.voice && !options.ptt, "{options:?}");
        let stored = tvs
            .wait_stored(TV, |tv| tv.supports_voice() && tv.supports_push_to_talk())
            .await;
        tvs.targets[TV].send_replace(stored);
        tvs.wait_connected(TV, 2).await;
        let record = net.record();
        assert_eq!(record.attempts.len(), 2, "{record:?}");
        assert!(record.options[1].voice && record.options[1].ptt);
        assert_eq!(record.open, 1);
        // Once: the next report of voice changes nothing.
        tokio::time::sleep(SILENCE).await;
        assert_eq!(net.record().attempts.len(), 2);
        let link = link(&tvs, VoiceStart::default()).await;
        link.finish().await.expect("ended");
        tvs.driver.stop().await;
    }

    /// Spec `device-pairing` "A connection does not remove it": a TV stored as supporting voice
    /// whose connection does not report voice stays stored so, and is not connected again.
    #[tokio::test]
    async fn a_connection_without_voice_does_not_remove_the_support() {
        let net = ScriptedNetwork::default();
        net.answer(A, Answer::Accept);
        let tvs = Tvs::start(vec![voice_tv()], &net).await;
        let _remote = tvs.remote(&[TV]).await;
        tvs.wait_connected(TV, 1).await;
        let options = &net.record().options[0];
        assert!(options.voice && options.ptt, "asked for: {options:?}");
        tokio::time::sleep(SILENCE).await;
        assert!(tvs.stored(TV).supports_voice());
        assert_eq!(net.record().attempts.len(), 1);
        let refused = tvs.voice(VoiceStart::default()).await.expect("answered");
        assert_eq!(refused.err(), Some(CommandError::VoiceNotGranted));
        tvs.driver.stop().await;
    }

    /// Spec `device-configuration` "An update of the TV": the versions the TV reports are stored
    /// at a connection when they differ, and nothing reconnects (design D9 of the change
    /// voice-by-support).
    #[tokio::test]
    async fn the_versions_are_stored_at_a_connection() {
        let net = ScriptedNetwork::default();
        net.report_versions("7.1.1035172387", "12");
        let (tvs, _remote) = connected(&net).await;
        tvs.wait_connected(TV, 1).await;
        tvs.wait_stored(TV, |tv| {
            tv.remote_service_version() == "7.1.1035172387" && tv.os_version() == "12"
        })
        .await;
        // An update of the TV, and a TV that no longer reports its Android version.
        tvs.targets[TV].send_replace(tvs.stored(TV));
        net.report_versions("7.2.1100000000", "");
        net.session(0).end();
        tvs.wait_connected(TV, 2).await;
        tvs.wait_stored(TV, |tv| tv.remote_service_version() == "7.2.1100000000")
            .await;
        assert_eq!(
            tvs.stored(TV).os_version(),
            "12",
            "an empty version leaves it"
        );
        // The record with the new versions reaches the task: nothing reconnects.
        tvs.targets[TV].send_replace(tvs.stored(TV));
        tokio::time::sleep(SILENCE).await;
        assert_eq!(net.record().attempts.len(), 2, "{:?}", net.record());
        tvs.driver.stop().await;
    }

    #[tokio::test]
    async fn the_settle_time_comes_from_the_device_profile() {
        let net = ScriptedNetwork::default();
        net.answer(A, Answer::Accept);
        let mut stored = voice_tv();
        stored.set_manufacturer("Acme");
        let profile = br#"{"manufacturer": "Acme", "settle_ms": 400}"#;
        let profile = profiles::parse("acme.json", profile).expect("a profile");
        let profiles = Profiles::new(vec![profile.profile]);
        let tvs = Tvs::start_profiled(vec![stored], |_| net.clone(), profiles).await;
        let _remote = tvs.remote(&[TV]).await;
        tvs.wait_connected(TV, 1).await;
        assert_eq!(net.record().options[0].settle, Duration::from_millis(400));
        tvs.driver.stop().await;
    }

    /// Other stored voice support connects again (design D2 of the change voice-by-support).
    #[tokio::test]
    async fn a_changed_voice_support_connects_again() {
        let net = ScriptedNetwork::default();
        let (tvs, _remote) = connected(&net).await;
        tvs.wait_connected(TV, 1).await;
        let mut changed = tvs.stored(TV);
        changed.set_supports_voice(true);
        tvs.targets[TV].send_replace(changed);
        tvs.wait_connected(TV, 2).await;
        let record = net.record();
        assert_eq!(record.attempts.len(), 2, "{record:?}");
        assert!(record.options[1].voice && record.options[1].ptt);
        assert_eq!(record.open, 1);
        tvs.driver.stop().await;
    }

    // 5.3: the start among the commands.

    #[tokio::test]
    async fn a_start_queued_behind_a_key_is_sent_after_it() {
        let net = ScriptedNetwork::default();
        let (tvs, _remote) = connected_voice(&net).await;
        net.ask_for_voice(false);
        let home = tvs.send(TV, one("HOME", Direction::Short));
        let started = tvs.voice(VoiceStart::default());
        net.wait_for(|r| r.at(START_KEY).is_some()).await;
        // A key queued behind the start waits for the TV's request.
        let back = tvs.send(TV, one("BACK", Direction::Short));
        tokio::time::sleep(SILENCE).await;
        assert_eq!(net.record().lines(), ["key 3 SHORT", START_KEY]);
        net.ask_for_voice(true);
        let link = started.await.expect("answered").expect("a voice session");
        assert_eq!(link.session(), 1);
        assert_eq!(home.await.expect("answered").0, Ok(()));
        assert_eq!(back.await.expect("answered").0, Ok(()));
        assert_eq!(
            net.record().lines(),
            ["key 3 SHORT", START_KEY, "key 4 SHORT"]
        );
        drop(link);
        tvs.driver.stop().await;
    }

    /// ADR 0009 item 3.
    #[tokio::test]
    async fn a_held_button_is_ended_before_the_start() {
        let net = ScriptedNetwork::default();
        let (tvs, _remote) = connected_voice(&net).await;
        let remote_entity = EntityId(format!("remote.{TV}"));
        let hold = Command::Hold(
            Run::new(vec![press("DPAD_CENTER", Direction::StartLong)]).of(remote_entity),
        );
        let held = tvs.send(TV, hold);
        assert_eq!(held.await.expect("answered").0, Ok(()));
        let link = link(&tvs, VoiceStart::default()).await;
        assert_eq!(net.record().lines(), [START_CENTER, END_CENTER, START_KEY]);
        link.finish().await.expect("ended");
        tvs.driver.stop().await;
    }

    #[tokio::test]
    async fn a_start_without_a_connection_is_answered_at_once() {
        let net = ScriptedNetwork::default();
        net.answer(A, Answer::Refuse);
        let tvs = Tvs::start(vec![voice_tv()], &net).await;
        let _remote = tvs.remote(&[TV]).await;
        net.attempts(1).await;
        let refused = tvs.voice(VoiceStart::default()).await.expect("answered");
        assert_eq!(refused.err(), Some(CommandError::NotConnected));
        assert!(net.record().lines().is_empty());
        tvs.driver.stop().await;
    }

    #[tokio::test]
    async fn a_start_for_a_tv_that_needs_pairing_is_answered_at_once() {
        let net = ScriptedNetwork::default();
        net.answer(A, Answer::Reject);
        net.certificate(A, TV);
        let tvs = Tvs::start(vec![voice_tv()], &net).await;
        let _remote = tvs.remote(&[TV]).await;
        tvs.wait_stored(TV, Tv::needs_pairing).await;
        let refused = tvs.voice(VoiceStart::default()).await.expect("answered");
        assert_eq!(refused.err(), Some(CommandError::NeedsPairing));
        assert!(net.record().lines().is_empty());
        tvs.driver.stop().await;
    }

    // 5.4: the open voice session.

    #[tokio::test]
    async fn a_finished_session_is_ended_once() {
        let net = ScriptedNetwork::default();
        let (tvs, _remote) = connected_voice(&net).await;
        let link = link(&tvs, VoiceStart::default()).await;
        link.send(vec![0; 400]).await.expect("sent");
        link.finish().await.expect("ended");
        tokio::time::sleep(SILENCE).await;
        assert_eq!(
            net.record().lines(),
            [START_KEY, "voice audio 400", "voice end 1"]
        );
        tvs.driver.stop().await;
    }

    #[tokio::test]
    async fn a_dropped_link_ends_the_session() {
        let net = ScriptedNetwork::default();
        let (tvs, _remote) = connected_voice(&net).await;
        let link = link(&tvs, push_to_talk()).await;
        assert_eq!(link.session(), -1);
        drop(link);
        net.wait_for(|r| r.voice_open.is_none()).await;
        assert_eq!(net.record().lines(), [START_PTT, "voice end -1"]);
        tvs.driver.stop().await;
    }

    #[tokio::test]
    async fn another_start_ends_the_open_session_first() {
        let net = ScriptedNetwork::default();
        let (tvs, _remote) = connected_voice(&net).await;
        let mut first = link(&tvs, VoiceStart::default()).await;
        let second = link(&tvs, VoiceStart::default()).await;
        assert_eq!(first.ended().await, VoiceEnd::Lost);
        assert_eq!(second.session(), 2);
        assert_eq!(net.record().lines(), [START_KEY, "voice end 1", START_KEY]);
        // The first link's finish ends nothing more.
        first.finish().await.expect("nothing to end");
        second.finish().await.expect("ended");
        assert_eq!(
            net.record().lines(),
            [START_KEY, "voice end 1", START_KEY, "voice end 2"]
        );
        tvs.driver.stop().await;
    }

    #[tokio::test]
    async fn standby_ends_the_session_before_the_close() {
        let net = ScriptedNetwork::default();
        let (tvs, mut remote) = connected_voice(&net).await;
        let mut link = link(&tvs, VoiceStart::default()).await;
        remote
            .send_event("enter_standby", None)
            .await
            .expect("sent");
        assert_eq!(link.ended().await, VoiceEnd::Lost);
        net.wait_for(|r| r.open == 0).await;
        assert_eq!(net.record().lines(), [START_KEY, "voice end 1", "closed"]);
        tvs.driver.stop().await;
    }

    #[tokio::test]
    async fn the_end_by_the_tv_and_of_the_connection_reach_the_link() {
        let net = ScriptedNetwork::default();
        let (tvs, _remote) = connected_voice(&net).await;
        let mut first = link(&tvs, VoiceStart::default()).await;
        net.session(0).voice(VoiceEvent::EndedByTv { session: 1 });
        assert_eq!(first.ended().await, VoiceEnd::ByTv);
        first.finish().await.expect("nothing to end");

        let mut second = link(&tvs, VoiceStart::default()).await;
        net.session(0).end();
        assert_eq!(second.ended().await, VoiceEnd::Lost);
        let record = net.record();
        assert_eq!(record.lines(), [START_KEY, START_KEY, "closed"]);
        tvs.driver.stop().await;
    }

    #[tokio::test]
    async fn a_rejected_push_to_talk_is_reported_and_remembered() {
        let net = ScriptedNetwork::default();
        let (tvs, _remote) = connected_voice(&net).await;
        let mut link = link(&tvs, push_to_talk()).await;
        net.session(0).voice(VoiceEvent::Rejected { session: -1 });
        assert_eq!(link.ended().await, VoiceEnd::Rejected);
        tvs.wait_viewed(2).await;
        assert!(
            tvs.hooks
                .viewed
                .lines()
                .contains(&format!("{TV} push-to-talk rejected")),
            "{:?}",
            tvs.hooks.viewed.lines()
        );
        // The connection stays.
        assert_eq!(net.record().open, 1);
        assert_eq!(net.record().attempts.len(), 1);
        tvs.driver.stop().await;
    }

    /// What a test does to a voice session.
    #[derive(Debug, Clone, Copy)]
    enum Act {
        /// Starts one with the key or push-to-talk; its link is kept.
        Start(bool),
        /// Drops the oldest link kept.
        Drop,
        /// Finishes the oldest link kept.
        Finish,
        /// The TV ends its open session.
        EndedByTv,
        /// A key.
        Key,
    }

    fn act() -> impl Strategy<Value = Act> {
        prop_oneof![
            any::<bool>().prop_map(Act::Start),
            Just(Act::Drop),
            Just(Act::Finish),
            Just(Act::EndedByTv),
            Just(Act::Key),
        ]
    }

    proptest! {
        #![proptest_config(ProptestConfig {
            cases: 12,
            failure_persistence: None,
            ..ProptestConfig::default()
        })]

        /// No voice session stays open on the TV once its link is gone, while the connection is
        /// open (design D5).
        #[test]
        fn no_session_stays_open_after_its_link_is_gone(
            acts in proptest::collection::vec(act(), 1..10)
        ) {
            let runtime = tokio::runtime::Runtime::new().expect("a runtime");
            runtime.block_on(async {
                let net = ScriptedNetwork::default();
                let (tvs, _remote) = connected_voice(&net).await;
                let mut links: Vec<VoiceLink> = Vec::new();
                for act in &acts {
                    match act {
                        Act::Start(ptt) => {
                            let start = if *ptt { push_to_talk() } else { VoiceStart::default() };
                            links.push(link(&tvs, start).await);
                        }
                        Act::Drop => {
                            if !links.is_empty() {
                                links.remove(0);
                            }
                        }
                        Act::Finish => {
                            if !links.is_empty() {
                                links.remove(0).finish().await.expect("ended");
                            }
                        }
                        Act::EndedByTv => {
                            if let Some(session) = net.record().voice_open {
                                net.session(0).voice(VoiceEvent::EndedByTv { session });
                            }
                        }
                        Act::Key => {
                            let home = tvs.send(TV, one("HOME", Direction::Short));
                            assert_eq!(home.await.expect("answered").0, Ok(()));
                        }
                    }
                }
                drop(links);
                net.wait_for(|r| r.voice_open.is_none()).await;
                let record = net.record();
                assert_eq!(record.open, 1, "the connection stays: {record:?}");
                tvs.driver.stop().await;
            });
        }
    }

    // The simulated TV over TLS.

    #[tokio::test]
    async fn the_simulated_tv_gets_voice_end_for_a_dropped_link_and_before_the_close() {
        let tv = SimulatedTv::start(TvConfig::default()).await;
        let id = tv.device_id();
        let mut stored = simulated(&tv);
        stored.set_supports_voice(true);
        let (remote_port, pairing) = (tv.remote_port(), tv.pairing_port());
        let tvs = Tvs::start_with(vec![stored], |driver| {
            TvNetwork::new(driver.handle.discovery()).with_ports(remote_port, pairing)
        })
        .await;
        let mut remote = tvs.remote(&[&id]).await;
        tvs.wait_connected(&id, 1).await;
        let wait = Duration::from_secs(5);
        let commands = tvs.commands[&id].clone();

        // A dropped link: "voice end".
        let link = commands.voice(push_to_talk()).await.expect("a session");
        let session = link.session();
        drop(link);
        tokio::time::timeout(wait, tv.wait_for(|r| r.voice_ends.contains(&session)))
            .await
            .expect("voice end");

        // Standby during a session: "voice end" before the close.
        let link = commands
            .voice(VoiceStart::default())
            .await
            .expect("a session");
        let session = link.session();
        remote
            .send_event("enter_standby", None)
            .await
            .expect("sent");
        let record = tokio::time::timeout(wait, tv.wait_for(|r| r.open == 0))
            .await
            .expect("closed");
        assert!(record.voice_ends.contains(&session), "{record:?}");
        drop(link);
        tvs.driver.stop().await;
    }
}
