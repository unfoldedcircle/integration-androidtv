//! The sequencer of the commands of a TV (ADR 0009; design D7 of the change media-player).
//!
//! Every command of a TV is a [`Run`] of steps: keys and links to send, waits between them, and
//! checks that send nothing. The [`Sequencer`] carries out one run at a time, in the order the
//! runs arrived, and one step at a time: a step is sent when the one before was handed to the TV
//! and the wait before it is over. It keeps the keys whose long press it started and did not end
//! yet, so that the task can end them before it closes the connection on purpose.
//!
//! It is pure, like the machine: the device task hands it the runs, the results of the steps it
//! sent and the current time, and executes the [`Effect`]s it returns in order; it sleeps until
//! [`Sequencer::deadline`] to hand it a [`tick`](Sequencer::tick). Each step to send still passes
//! the machine's gate, which decides "sent", "not connected" or "needs pairing" (ADR 0003 item 1).
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use std::collections::VecDeque;
use std::time::Instant;

use androidtv_remote::ErrorKind;
use androidtv_remote::keycode::{Direction, KeyCode};

use super::commands::{AnswerWhen, Command, CommandError, QUEUE, Run, Step};

/// The number the task gives the reply of a run; the reply itself stays in the task.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ReplyId(pub u64);

/// The number of a step the sequencer sends. Steps increase and are never reused within a
/// sequencer, so a late result of an ended step changes nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct StepId(u64);

/// What a step sends.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Payload {
    /// A key or a link, for the connection.
    Command(Command),
    /// Nothing: only the machine's answer whether a command could be sent now.
    Check,
}

/// What the task does, in the order returned.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Effect {
    /// Pass the step to the machine as a command, and send it if the machine says so. Its result
    /// comes back with [`Sequencer::sent`].
    Send {
        /// The step.
        step: StepId,
        /// What it sends.
        payload: Payload,
    },
    /// Answer the run.
    Answer {
        /// The reply of the run.
        reply: ReplyId,
        /// The result.
        result: Result<(), CommandError>,
    },
}

/// The run that is carried out.
#[derive(Debug)]
struct Active {
    reply: ReplyId,
    steps: VecDeque<Step>,
    /// The end of a wait the next step waits for.
    due: Option<Instant>,
}

/// The step that was handed over and has no result yet.
#[derive(Debug, Clone, Copy)]
struct InFlight {
    step: StepId,
    /// The key and its direction, for a key.
    key: Option<(KeyCode, Direction)>,
}

/// The sequencer of one TV. See the [module](self).
#[derive(Debug, Default)]
pub struct Sequencer {
    waiting: VecDeque<(ReplyId, Run)>,
    active: Option<Active>,
    in_flight: Option<InFlight>,
    /// The keys whose long press was started and not ended, one entry per key.
    held: Vec<KeyCode>,
    next_step: u64,
}

impl Sequencer {
    /// A sequencer without runs.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// A run arrived. It is carried out at once when no other run is, else it waits; with
    /// [`QUEUE`] runs waiting it is answered [`CommandError::Busy`].
    pub fn submit(&mut self, reply: ReplyId, run: Run, now: Instant) -> Vec<Effect> {
        let mut out = Vec::new();
        if self.active.is_none() && self.waiting.is_empty() {
            self.active = Some(Active::new(reply, run));
        } else if self.waiting.len() >= QUEUE {
            out.push(Effect::Answer {
                reply,
                result: Err(CommandError::Busy),
            });
        } else {
            self.waiting.push_back((reply, run));
        }
        self.advance(now, &mut out);
        out
    }

    /// The result of a step: handed to the TV, or why not. A failed step ends its run, which is
    /// answered with the error; the rest of the run is not sent. The result of a step that is
    /// not the one in flight changes nothing.
    pub fn sent(
        &mut self,
        step: StepId,
        result: Result<(), CommandError>,
        now: Instant,
    ) -> Vec<Effect> {
        let mut out = Vec::new();
        let Some(in_flight) = self.in_flight.filter(|in_flight| in_flight.step == step) else {
            return out;
        };
        self.in_flight = None;
        if let (Some((key, Direction::StartLong)), Err(_)) = (in_flight.key, &result) {
            // The long press did not start.
            self.held.retain(|held| *held != key);
        }
        if let Err(error) = result
            && let Some(active) = self.active.take()
        {
            out.push(Effect::Answer {
                reply: active.reply,
                result: Err(error),
            });
        }
        self.advance(now, &mut out);
        out
    }

    /// The time passed: a wait may be over.
    pub fn tick(&mut self, now: Instant) -> Vec<Effect> {
        let mut out = Vec::new();
        self.advance(now, &mut out);
        out
    }

    /// Nobody waits for the reply of the run anymore: a waiting run is dropped unsent. The
    /// active run goes on, so that a long press it started is ended.
    pub fn abandoned(&mut self, reply: ReplyId) {
        self.waiting.retain(|(waiting, _)| *waiting != reply);
    }

    /// The connection the steps were sent on ended. Nothing more of the active run is sent; it is
    /// answered [`CommandError::NotConnected`]. The keys it held are forgotten: there is nothing
    /// to send their end to. The next run starts.
    pub fn connection_ended(&mut self, now: Instant) -> Vec<Effect> {
        let mut out = Vec::new();
        self.in_flight = None;
        self.held.clear();
        if let Some(active) = self.active.take() {
            out.push(Effect::Answer {
                reply: active.reply,
                result: Err(CommandError::NotConnected),
            });
        }
        self.advance(now, &mut out);
        out
    }

    /// The ends of the long presses that were started and not ended, for the task to send before
    /// it closes the connection on purpose (ADR 0009 item 4). A key whose start is in flight is
    /// among them. Forgets them: call [`connection_ended`](Self::connection_ended) next.
    pub fn release(&mut self) -> Vec<Command> {
        self.held
            .drain(..)
            .map(|key| Command::Key {
                key,
                direction: Direction::EndLong,
            })
            .collect()
    }

    /// When the wait before the next step ends; `None` without a wait.
    #[must_use]
    pub fn deadline(&self) -> Option<Instant> {
        if self.in_flight.is_some() {
            return None;
        }
        self.active.as_ref().and_then(|active| active.due)
    }

    /// The keys held now, for tests and logs.
    #[must_use]
    pub fn held(&self) -> &[KeyCode] {
        &self.held
    }

    /// Hands over the next step, as far as the waits and the step in flight let it.
    fn advance(&mut self, now: Instant, out: &mut Vec<Effect>) {
        while self.in_flight.is_none() {
            let Some(active) = self.active.as_mut() else {
                match self.waiting.pop_front() {
                    Some((reply, run)) => {
                        self.active = Some(Active::new(reply, run));
                        continue;
                    }
                    None => return,
                }
            };
            if let Some(due) = active.due {
                if due > now {
                    return;
                }
                active.due = None;
            }
            match active.steps.pop_front() {
                None => {
                    out.push(Effect::Answer {
                        reply: active.reply,
                        result: Ok(()),
                    });
                    self.active = None;
                }
                Some(Step::Wait(wait)) => active.due = Some(now + wait),
                Some(Step::Check) => self.hand_over(Payload::Check, None, out),
                Some(Step::Send(command @ Command::Key { key, direction })) => {
                    match direction {
                        Direction::StartLong if !self.held.contains(&key) => self.held.push(key),
                        Direction::EndLong => self.held.retain(|held| *held != key),
                        _ => {}
                    }
                    self.hand_over(Payload::Command(command), Some((key, direction)), out);
                }
                Some(Step::Send(
                    command @ (Command::LaunchApp(_)
                    | Command::Seek(_)
                    | Command::SetVolume(_)
                    | Command::Volume { .. }),
                )) => {
                    self.hand_over(Payload::Command(command), None, out);
                }
                Some(Step::Send(Command::Run(_))) => {
                    // A run is not a step; the planning never makes one.
                    out.push(Effect::Answer {
                        reply: active.reply,
                        result: Err(CommandError::Failed(ErrorKind::InvalidRequest)),
                    });
                    self.active = None;
                }
            }
        }
    }

    fn hand_over(
        &mut self,
        payload: Payload,
        key: Option<(KeyCode, Direction)>,
        out: &mut Vec<Effect>,
    ) {
        self.next_step += 1;
        let step = StepId(self.next_step);
        self.in_flight = Some(InFlight { step, key });
        out.push(Effect::Send { step, payload });
    }
}

impl Active {
    fn new(reply: ReplyId, run: Run) -> Self {
        let Run { steps, answer } = run;
        match answer {
            AnswerWhen::Done => {}
        }
        Self {
            reply,
            steps: steps.into(),
            due: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::{HashMap, HashSet};
    use std::time::Duration;

    use super::*;

    fn key(name: &str) -> KeyCode {
        name.parse().expect("a key")
    }

    fn press(name: &str, direction: Direction) -> Step {
        Step::Send(Command::Key {
            key: key(name),
            direction,
        })
    }

    fn short(name: &str) -> Step {
        press(name, Direction::Short)
    }

    fn long(name: &str, wait: Duration) -> Run {
        Run::new(vec![
            press(name, Direction::StartLong),
            Step::Wait(wait),
            press(name, Direction::EndLong),
        ])
    }

    const MS: fn(u64) -> Duration = Duration::from_millis;

    /// A sequencer with a clock, that records what it sent and answered.
    struct Bench {
        seq: Sequencer,
        start: Instant,
        now: Instant,
        /// The step in flight and what it sends.
        sending: Option<(StepId, Payload)>,
        /// What was sent, with the time since the start.
        sent: Vec<(Duration, Payload)>,
        answers: Vec<(ReplyId, Result<(), CommandError>)>,
    }

    impl Bench {
        fn new() -> Self {
            let now = Instant::now();
            Self {
                seq: Sequencer::new(),
                start: now,
                now,
                sending: None,
                sent: Vec::new(),
                answers: Vec::new(),
            }
        }

        fn take(&mut self, effects: Vec<Effect>) {
            for effect in effects {
                match effect {
                    Effect::Send { step, payload } => {
                        assert!(self.sending.is_none(), "two steps in flight");
                        self.sent.push((self.now - self.start, payload.clone()));
                        self.sending = Some((step, payload));
                    }
                    Effect::Answer { reply, result } => self.answers.push((reply, result)),
                }
            }
        }

        fn submit(&mut self, reply: u64, run: Run) {
            let effects = self.seq.submit(ReplyId(reply), run, self.now);
            self.take(effects);
        }

        /// The step in flight gets this result.
        fn result(&mut self, result: Result<(), CommandError>) {
            let (step, _) = self.sending.take().expect("a step in flight");
            let effects = self.seq.sent(step, result, self.now);
            self.take(effects);
        }

        /// Lets time pass up to the deadline, or by `by` when there is none.
        fn pass(&mut self, by: Duration) {
            self.now += by;
            let effects = self.seq.tick(self.now);
            self.take(effects);
        }

        /// Every step in flight is handed over, and the waits pass, until nothing is left.
        fn settle(&mut self) {
            for _ in 0..100 {
                if self.sending.is_some() {
                    self.result(Ok(()));
                } else if let Some(deadline) = self.seq.deadline() {
                    let by = deadline - self.now;
                    self.pass(by);
                } else {
                    return;
                }
            }
            panic!("the runs do not end");
        }

        fn keys(&self) -> Vec<(Duration, i32, Direction)> {
            self.sent
                .iter()
                .filter_map(|(at, payload)| match payload {
                    Payload::Command(Command::Key { key, direction }) => {
                        Some((*at, key.value(), *direction))
                    }
                    _ => None,
                })
                .collect()
        }
    }

    #[test]
    fn runs_are_carried_out_in_arrival_order_one_step_at_a_time() {
        let mut bench = Bench::new();
        bench.submit(1, Run::new(vec![short("HOME"), short("BACK")]));
        bench.submit(2, Run::new(vec![short("DPAD_UP")]));
        assert_eq!(bench.sent.len(), 1);
        bench.result(Ok(()));
        assert_eq!(bench.sent.len(), 2);
        assert!(bench.answers.is_empty(), "answered after the last step");
        bench.result(Ok(()));
        assert_eq!(bench.answers, [(ReplyId(1), Ok(()))]);
        bench.result(Ok(()));
        assert_eq!(bench.answers[1], (ReplyId(2), Ok(())));
        let codes: Vec<i32> = bench.keys().iter().map(|(_, code, _)| *code).collect();
        assert_eq!(codes, [3, 4, 19]);
    }

    #[test]
    fn a_wait_delays_the_next_step_from_the_hand_over_of_the_one_before() {
        let mut bench = Bench::new();
        bench.submit(1, long("DPAD_CENTER", MS(800)));
        bench.pass(MS(30));
        bench.result(Ok(()));
        assert_eq!(bench.seq.deadline(), Some(bench.now + MS(800)));
        assert_eq!(bench.seq.held(), [key("DPAD_CENTER")]);
        bench.pass(MS(799));
        assert_eq!(bench.sent.len(), 1, "not before the wait is over");
        bench.pass(MS(1));
        bench.result(Ok(()));
        assert_eq!(
            bench.keys(),
            [
                (Duration::ZERO, 23, Direction::StartLong),
                (MS(830), 23, Direction::EndLong)
            ]
        );
        assert_eq!(bench.answers, [(ReplyId(1), Ok(()))]);
        assert!(bench.seq.held().is_empty());
        assert_eq!(bench.seq.deadline(), None);
    }

    #[test]
    fn a_wait_of_1500_ms_is_kept() {
        let mut bench = Bench::new();
        bench.submit(1, long("HOME", MS(1500)));
        bench.settle();
        let keys = bench.keys();
        assert_eq!(keys[1].0 - keys[0].0, MS(1500));
    }

    #[test]
    fn a_failed_step_ends_its_run_and_answers_it() {
        let mut bench = Bench::new();
        bench.submit(1, Run::new(vec![short("HOME"), short("BACK")]));
        bench.submit(2, Run::new(vec![short("DPAD_UP")]));
        bench.result(Err(CommandError::NeedsPairing));
        assert_eq!(
            bench.answers,
            [(ReplyId(1), Err(CommandError::NeedsPairing))]
        );
        // The rest of the first run is not sent; the second starts.
        bench.settle();
        let codes: Vec<i32> = bench.keys().iter().map(|(_, code, _)| *code).collect();
        assert_eq!(codes, [3, 19]);
    }

    #[test]
    fn a_failed_start_of_a_long_press_holds_no_key() {
        let mut bench = Bench::new();
        bench.submit(1, long("HOME", MS(800)));
        bench.result(Err(CommandError::NotConnected));
        assert!(bench.seq.held().is_empty());
        assert!(bench.seq.release().is_empty());
    }

    #[test]
    fn the_end_of_the_connection_sends_nothing_more_and_answers_the_active_run() {
        let mut bench = Bench::new();
        bench.submit(1, long("DPAD_CENTER", MS(800)));
        bench.result(Ok(()));
        bench.submit(2, Run::new(vec![short("HOME")]));
        let effects = bench.seq.connection_ended(bench.now);
        bench.take(effects);
        assert_eq!(
            bench.answers[0],
            (ReplyId(1), Err(CommandError::NotConnected))
        );
        assert!(bench.seq.held().is_empty());
        // The waiting run asks the gate, which knows the connection is gone.
        let (_, payload) = bench.sending.clone().expect("the next run");
        assert_eq!(
            payload,
            Payload::Command(Command::Key {
                key: key("HOME"),
                direction: Direction::Short
            })
        );
        bench.result(Err(CommandError::NotConnected));
        bench.pass(Duration::from_secs(5));
        // The end of the long press is never sent.
        assert!(
            !bench
                .keys()
                .iter()
                .any(|(_, _, direction)| *direction == Direction::EndLong)
        );
    }

    #[test]
    fn a_late_result_of_an_ended_step_changes_nothing() {
        let mut bench = Bench::new();
        bench.submit(1, Run::new(vec![short("HOME")]));
        let (old, _) = bench.sending.take().expect("in flight");
        let effects = bench.seq.connection_ended(bench.now);
        bench.take(effects);
        assert!(bench.seq.sent(old, Ok(()), bench.now).is_empty());
    }

    #[test]
    fn an_abandoned_waiting_run_is_never_sent() {
        let mut bench = Bench::new();
        bench.submit(1, Run::new(vec![short("HOME")]));
        bench.submit(2, Run::new(vec![short("BACK")]));
        bench.submit(3, Run::new(vec![short("DPAD_UP")]));
        bench.seq.abandoned(ReplyId(2));
        // The active run goes on.
        bench.seq.abandoned(ReplyId(1));
        bench.settle();
        let codes: Vec<i32> = bench.keys().iter().map(|(_, code, _)| *code).collect();
        assert_eq!(codes, [3, 19]);
        let replies: Vec<u64> = bench.answers.iter().map(|(reply, _)| reply.0).collect();
        assert_eq!(replies, [1, 3]);
    }

    #[test]
    fn the_ninth_waiting_run_is_busy() {
        let mut bench = Bench::new();
        bench.submit(0, Run::new(vec![short("HOME")]));
        for reply in 1..=8 {
            bench.submit(reply, Run::new(vec![short("HOME")]));
        }
        assert!(bench.answers.is_empty());
        bench.submit(9, Run::new(vec![short("HOME")]));
        assert_eq!(bench.answers, [(ReplyId(9), Err(CommandError::Busy))]);
        bench.settle();
        assert_eq!(bench.answers.len(), 10);
    }

    #[test]
    fn a_check_is_answered_by_the_gate() {
        let mut bench = Bench::new();
        bench.submit(1, Run::new(vec![Step::Check]));
        assert_eq!(bench.sent, [(Duration::ZERO, Payload::Check)]);
        bench.result(Ok(()));
        bench.submit(2, Run::new(vec![Step::Check]));
        bench.result(Err(CommandError::NotConnected));
        assert_eq!(
            bench.answers,
            [
                (ReplyId(1), Ok(())),
                (ReplyId(2), Err(CommandError::NotConnected))
            ]
        );
    }

    #[test]
    fn an_empty_run_is_answered_at_once() {
        let mut bench = Bench::new();
        bench.submit(1, Run::new(Vec::new()));
        assert_eq!(bench.answers, [(ReplyId(1), Ok(()))]);
        assert!(bench.sent.is_empty());
    }

    #[test]
    fn a_run_inside_a_run_is_refused() {
        let mut bench = Bench::new();
        let inner = Command::Run(Run::new(vec![short("HOME")]));
        bench.submit(1, Run::new(vec![Step::Send(inner)]));
        assert_eq!(
            bench.answers,
            [(
                ReplyId(1),
                Err(CommandError::Failed(ErrorKind::InvalidRequest))
            )]
        );
    }

    #[test]
    fn release_ends_a_long_press_within_its_wait() {
        let mut bench = Bench::new();
        bench.submit(1, long("DPAD_CENTER", MS(800)));
        // In flight already counts.
        assert_eq!(bench.seq.held(), [key("DPAD_CENTER")]);
        bench.result(Ok(()));
        bench.pass(MS(300));
        assert_eq!(
            bench.seq.release(),
            [Command::Key {
                key: key("DPAD_CENTER"),
                direction: Direction::EndLong
            }]
        );
        assert!(bench.seq.release().is_empty(), "once");
    }

    #[test]
    fn a_begun_press_is_held_until_its_end() {
        let mut bench = Bench::new();
        let begin = Run::new(vec![press("MEDIA_FAST_FORWARD", Direction::StartLong)]);
        bench.submit(1, begin);
        bench.result(Ok(()));
        assert_eq!(bench.answers, [(ReplyId(1), Ok(()))]);
        // Other commands pass while it is held.
        bench.submit(2, Run::new(vec![short("DPAD_UP")]));
        bench.result(Ok(()));
        assert_eq!(bench.seq.held(), [key("MEDIA_FAST_FORWARD")]);
        let end = Run::new(vec![press("MEDIA_FAST_FORWARD", Direction::EndLong)]);
        bench.submit(3, end);
        bench.result(Ok(()));
        assert!(bench.seq.release().is_empty());
    }

    #[test]
    fn release_after_a_begin_ends_it() {
        let mut bench = Bench::new();
        bench.submit(
            1,
            Run::new(vec![press("MEDIA_FAST_FORWARD", Direction::StartLong)]),
        );
        bench.result(Ok(()));
        assert_eq!(
            bench.seq.release(),
            [Command::Key {
                key: key("MEDIA_FAST_FORWARD"),
                direction: Direction::EndLong
            }]
        );
    }

    #[test]
    fn a_link_is_one_step() {
        let mut bench = Bench::new();
        let run = Run::from(Command::LaunchApp("netflix://".to_owned()));
        bench.submit(1, run);
        assert_eq!(
            bench.sent,
            [(
                Duration::ZERO,
                Payload::Command(Command::LaunchApp("netflix://".to_owned()))
            )]
        );
        bench.result(Ok(()));
        assert_eq!(bench.answers, [(ReplyId(1), Ok(()))]);
    }

    mod properties {
        use proptest::prelude::*;

        use super::*;

        /// A key per run, so that a step tells its run: `KEYCODE_A` and on.
        fn run_key(run: usize) -> KeyCode {
            let letter = char::from(b'A' + u8::try_from(run % 26).expect("a letter"));
            key(&letter.to_string())
        }

        #[derive(Debug, Clone)]
        enum Kind {
            Short,
            Long(u64),
            Begin,
            End,
            Check,
            Wait(u64),
        }

        #[derive(Debug, Clone)]
        enum Event {
            Submit(Vec<Kind>),
            Result(bool),
            Pass(u64),
            Abandon(usize),
            End,
            Release,
        }

        fn kind() -> impl Strategy<Value = Kind> {
            prop_oneof![
                3 => Just(Kind::Short),
                2 => (0..2000u64).prop_map(Kind::Long),
                1 => Just(Kind::Begin),
                1 => Just(Kind::End),
                1 => Just(Kind::Check),
                1 => (0..500u64).prop_map(Kind::Wait),
            ]
        }

        fn event() -> impl Strategy<Value = Event> {
            prop_oneof![
                3 => proptest::collection::vec(kind(), 0..4).prop_map(Event::Submit),
                4 => any::<bool>().prop_map(Event::Result),
                3 => (0..1200u64).prop_map(Event::Pass),
                1 => (0..26usize).prop_map(Event::Abandon),
                1 => Just(Event::End),
                1 => Just(Event::Release),
            ]
        }

        fn steps(run: usize, kinds: &[Kind]) -> Vec<Step> {
            let key = run_key(run);
            let send = |direction| Step::Send(Command::Key { key, direction });
            kinds
                .iter()
                .flat_map(|kind| match kind {
                    Kind::Short => vec![send(Direction::Short)],
                    Kind::Long(ms) => vec![
                        send(Direction::StartLong),
                        Step::Wait(MS(*ms)),
                        send(Direction::EndLong),
                    ],
                    Kind::Begin => vec![send(Direction::StartLong)],
                    Kind::End => vec![send(Direction::EndLong)],
                    Kind::Check => vec![Step::Check],
                    Kind::Wait(ms) => vec![Step::Wait(MS(*ms))],
                })
                .collect()
        }

        /// What the harness checks while it plays the events.
        #[derive(Default)]
        struct Model {
            in_flight: Option<(StepId, Option<(KeyCode, Direction)>)>,
            /// Keys whose start was handed over without an end, a release or a connection end.
            open: HashSet<i32>,
            /// The runs answered "not connected" by the end of a connection: nothing of them
            /// may be sent later.
            cut: HashSet<i32>,
            answered: HashMap<u64, usize>,
        }

        impl Model {
            fn take(&mut self, effects: Vec<Effect>) -> Result<(), TestCaseError> {
                for effect in effects {
                    match effect {
                        Effect::Send { step, payload } => {
                            prop_assert!(self.in_flight.is_none(), "two steps in flight");
                            let key = match payload {
                                Payload::Command(Command::Key { key, direction }) => {
                                    prop_assert!(
                                        !self.cut.contains(&key.value()),
                                        "a step of a run whose connection ended"
                                    );
                                    Some((key, direction))
                                }
                                _ => None,
                            };
                            match key {
                                Some((key, Direction::StartLong)) => {
                                    self.open.insert(key.value());
                                }
                                Some((key, Direction::EndLong)) => {
                                    self.open.remove(&key.value());
                                }
                                _ => {}
                            }
                            self.in_flight = Some((step, key));
                        }
                        Effect::Answer { reply, .. } => {
                            *self.answered.entry(reply.0).or_default() += 1;
                        }
                    }
                }
                Ok(())
            }
        }

        proptest! {
            #![proptest_config(ProptestConfig {
                cases: 512,
                failure_persistence: None,
                ..ProptestConfig::default()
            })]

            #[test]
            fn no_key_stays_held_and_nothing_is_sent_twice_at_once(
                events in proptest::collection::vec(event(), 0..60)
            ) {
                let mut seq = Sequencer::new();
                let mut model = Model::default();
                let mut now = Instant::now();
                let mut runs = 0usize;
                let mut abandoned = HashSet::new();
                for event in events {
                    match event {
                        Event::Submit(kinds) if runs < 26 => {
                            let run = Run::new(steps(runs, &kinds));
                            let effects = seq.submit(ReplyId(runs as u64), run, now);
                            model.take(effects)?;
                            runs += 1;
                        }
                        Event::Submit(_) => {}
                        Event::Result(ok) => {
                            if let Some((step, key)) = model.in_flight.take() {
                                let result = if ok { Ok(()) } else { Err(CommandError::NotConnected) };
                                if let (false, Some((key, Direction::StartLong))) = (ok, key) {
                                    model.open.remove(&key.value());
                                }
                                let effects = seq.sent(step, result, now);
                                model.take(effects)?;
                            }
                        }
                        Event::Pass(ms) => {
                            now += MS(ms);
                            let effects = seq.tick(now);
                            model.take(effects)?;
                        }
                        Event::Abandon(run) => {
                            seq.abandoned(ReplyId(run as u64));
                            abandoned.insert(run as u64);
                        }
                        Event::End => {
                            let before: HashSet<u64> = model.answered.keys().copied().collect();
                            model.in_flight = None;
                            model.open.clear();
                            let effects = seq.connection_ended(now);
                            for effect in &effects {
                                if let Effect::Answer { reply, .. } = effect
                                    && !before.contains(&reply.0)
                                {
                                    model.cut.insert(run_key(usize::try_from(reply.0).expect("small")).value());
                                }
                            }
                            // The answer of the cut run comes first, before the next run starts.
                            model.take(effects)?;
                        }
                        Event::Release => {
                            let released = seq.release();
                            for command in released {
                                let Command::Key { key, direction: Direction::EndLong } = command else {
                                    return Err(TestCaseError::fail("a release is an end"));
                                };
                                model.open.remove(&key.value());
                            }
                        }
                    }
                    if let Some(deadline) = seq.deadline() {
                        prop_assert!(deadline > now, "a deadline in the past");
                    }
                }
                // Every key still open is ended by a release.
                for command in seq.release() {
                    if let Command::Key { key, .. } = command {
                        model.open.remove(&key.value());
                    }
                }
                prop_assert!(model.open.is_empty(), "held without an end: {:?}", model.open);
                // No run is answered twice; after the connection ends, every run not abandoned
                // has been answered or is being carried out.
                prop_assert!(model.answered.values().all(|count| *count == 1));
                model.in_flight = None;
                let effects = seq.connection_ended(now);
                model.take(effects)?;
                // The rest runs out against the gate, which knows the connection is gone.
                for _ in 0..200 {
                    if let Some((step, _)) = model.in_flight.take() {
                        let effects = seq.sent(step, Err(CommandError::NotConnected), now);
                        model.take(effects)?;
                    } else if let Some(deadline) = seq.deadline() {
                        now = deadline;
                        let effects = seq.tick(now);
                        model.take(effects)?;
                    } else {
                        break;
                    }
                }
                for run in 0..runs as u64 {
                    let count = model.answered.get(&run).copied().unwrap_or_default();
                    if abandoned.contains(&run) {
                        prop_assert!(count <= 1);
                    } else {
                        prop_assert_eq!(count, 1, "run {} answered {} times", run, count);
                    }
                }
            }
        }
    }
}
