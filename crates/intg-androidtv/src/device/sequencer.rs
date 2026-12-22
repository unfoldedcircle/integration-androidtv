//! The sequencer of the commands of a TV (ADR 0009; design D7 of the change media-player).
//!
//! Every command of a TV is a [`Run`] of steps: keys and links to send, waits between them, and
//! checks that send nothing. The [`Sequencer`] carries out one run at a time, in the order the
//! runs arrived, and one step at a time: a step is sent when the one before was handed to the TV
//! and the wait before it is over. It keeps the keys whose long press it started and did not end
//! yet, so that the task can end them before it closes the connection on purpose.
//!
//! The remote entity adds (design D7 of the change remote-entity): runs answered at their start,
//! a run that replaces one with its [`SameKey`], [held buttons](Sequencer::hold) that the next
//! command ends first, and [releases](Sequencer::release_entity); an early end ends long presses.
//! One press of a button runs a shell command of the user [once](Sequencer::has_run).
//!
//! It is pure, like the machine: the device task hands it the runs, the results of the steps it
//! sent and the current time, and executes the [`Effect`]s it returns in order; it sleeps until
//! [`Sequencer::deadline`] to hand it a [`tick`](Sequencer::tick). Each step to send still passes
//! the machine's gate, which decides "sent", "not connected" or "needs pairing" (ADR 0003 item 1).
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use androidtv_remote::ErrorKind;
use androidtv_remote::keycode::{Direction, KeyCode};

use super::commands::{
    AdbCommand, AnswerWhen, Command, CommandError, EntityId, QUEUE, Run, SameKey, Step,
};

/// A held button is the press that ran its shell command already if the command ended less than this
/// long ago, since the Remote sends a tap when a physical button is pressed and the hold about 600 ms
/// later; or if its hold was [interrupted](Sequencer::interrupt_entity) less than this long ago
/// (design D10 of the change adb-features).
pub const SAME_PRESS: Duration = Duration::from_secs(1);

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
    answer: AnswerWhen,
    /// Whether the run was answered: a run answered at its start goes on.
    answered: bool,
    entity: Option<EntityId>,
    same: Option<SameKey>,
    /// A held button: the run stays active after its last step until it is released.
    hold: bool,
    /// The keys whose long press this run started and did not end.
    started: Vec<KeyCode>,
}

/// A run that waits.
#[derive(Debug)]
struct Waiting {
    reply: ReplyId,
    run: Run,
    hold: bool,
    /// Whether the run was answered already: when it replaced another (see `enqueue`).
    answered: bool,
}

/// The step that was handed over and has no result yet.
#[derive(Debug, Clone, Copy)]
struct InFlight {
    step: StepId,
    /// The key and its direction, for a key.
    key: Option<(KeyCode, Direction)>,
}

/// The shell command of the user that was the last one to be handed over.
#[derive(Debug)]
struct Shell {
    text: String,
    step: StepId,
    /// Whether it went to the TV.
    sent: bool,
    ended: Option<Instant>,
}

/// The held button with a shell command, from its hold to its release.
#[derive(Debug)]
struct Press {
    text: String,
    /// When its hold was interrupted, if the button may still be held.
    interrupted: Option<Instant>,
    /// Commands of the TV arrived since then and are not done: the button can go on after them.
    waits: bool,
}

/// The sequencer of one TV. See the [module](self).
#[derive(Debug, Default)]
pub struct Sequencer {
    waiting: VecDeque<Waiting>,
    active: Option<Active>,
    in_flight: Option<InFlight>,
    /// The keys whose long press was started and not ended, one entry per key.
    held: Vec<KeyCode>,
    shell: Option<Shell>,
    press: Option<Press>,
    next_step: u64,
}

impl Sequencer {
    /// A sequencer without runs.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// A run arrived. It is carried out at once when no other run is, else it waits; with
    /// [`QUEUE`] runs waiting it is answered [`CommandError::Busy`]. A held button that is
    /// active is ended first. A run with the [`SameKey`] of a run of its entity, active or
    /// waiting, replaces what is left of that one and follows the active one at its pace; if it
    /// is answered at its start, it is answered at once, so that the SDK passes the next
    /// identical command on while this one waits for its turn.
    pub fn submit(&mut self, reply: ReplyId, run: Run, now: Instant) -> Vec<Effect> {
        self.enqueue(reply, run, false, now)
    }

    /// A held button (design D9 of the change remote-entity): `run` starts the long press of its
    /// key and is answered when the start was handed to the TV, or when that failed. The key stays
    /// held until [`release_entity`](Self::release_entity) of the run's entity, the next run of
    /// the TV, or the end of the connection.
    pub fn hold(&mut self, reply: ReplyId, run: Run, now: Instant) -> Vec<Effect> {
        let run = run.answered(AnswerWhen::Started);
        self.enqueue(reply, run, true, now)
    }

    /// The release of an entity's held button, or a stop of the entity (design D9 of the change
    /// remote-entity). A held button of the entity is ended: its long press ends, or, while it
    /// still waits, it is dropped unsent and answered. Without a held button, nothing more of the
    /// entity's active run, and of a run that replaced it, is sent but the ends of the long
    /// presses it started. The release is answered at once, also when nothing runs.
    pub fn release_entity(
        &mut self,
        reply: ReplyId,
        entity: &EntityId,
        now: Instant,
    ) -> Vec<Effect> {
        self.press = None;
        self.let_go(reply, entity, now)
    }

    fn let_go(&mut self, reply: ReplyId, entity: &EntityId, now: Instant) -> Vec<Effect> {
        let mut out = Vec::new();
        // A waiting hold of the entity, and a waiting run of it that was answered because it
        // replaced the active one: both belong to what the release ends.
        let of_entity = |waiting: &Waiting| {
            (waiting.hold || waiting.answered) && waiting.run.entity() == Some(entity)
        };
        while let Some(index) = self.waiting.iter().position(of_entity) {
            if let Some(dropped) = self.waiting.remove(index)
                && !dropped.answered
            {
                out.push(Effect::Answer {
                    reply: dropped.reply,
                    result: Ok(()),
                });
            }
        }
        if let Some(active) = self
            .active
            .as_mut()
            .filter(|active| active.entity.as_ref() == Some(entity))
        {
            if active.hold {
                active.end_hold();
            } else {
                active.cut(false);
            }
        }
        out.push(Effect::Answer {
            reply,
            result: Ok(()),
        });
        self.advance(now, &mut out);
        out
    }

    /// A [`release_entity`](Self::release_entity) of a hold that ended although its button may still be
    /// held. If the button goes on soon, its shell command [has run](Self::has_run).
    pub fn interrupt_entity(
        &mut self,
        reply: ReplyId,
        entity: &EntityId,
        now: Instant,
    ) -> Vec<Effect> {
        if let Some(press) = &mut self.press {
            // The end of another held button meanwhile says nothing about this one.
            press.interrupted.get_or_insert(now);
        }
        self.let_go(reply, entity, now)
    }

    fn enqueue(&mut self, reply: ReplyId, run: Run, hold: bool, now: Instant) -> Vec<Effect> {
        let mut out = Vec::new();
        if run.answer == AnswerWhen::Accepted {
            self.press = Press::of(&run);
        } else if let Some(press) = self.press.as_mut().filter(|_| !hold) {
            press.waits |= press.goes_on(now);
        }
        let replaces = !hold && self.replace(&run, &mut out);
        if self.active.is_none() && self.waiting.is_empty() {
            self.active = Some(Active::new(reply, run, hold, false));
        } else if self.waiting.len() >= QUEUE {
            if run.answer == AnswerWhen::Accepted {
                self.press = None;
            }
            out.push(Effect::Answer {
                reply,
                result: Err(CommandError::Busy),
            });
        } else {
            let answered = run.answer == AnswerWhen::Accepted
                || (replaces && run.answer == AnswerWhen::Started);
            if answered {
                out.push(Effect::Answer {
                    reply,
                    result: Ok(()),
                });
            }
            self.waiting.push_back(Waiting {
                reply,
                run,
                hold,
                answered,
            });
        }
        self.advance(now, &mut out);
        out
    }

    /// The API's repeat mode: the same command again resets its repetitions. What is left of the
    /// runs of the entity with the key of `run` is dropped: the active one keeps only the ends of
    /// its long presses, a waiting one is removed and answered if it was not. Whether `run`
    /// replaces one.
    fn replace(&mut self, run: &Run, out: &mut Vec<Effect>) -> bool {
        if run.same.is_none() {
            return false;
        }
        let same = |other: &Run| other.same == run.same && other.entity == run.entity;
        let mut replaced = false;
        while let Some(index) = self
            .waiting
            .iter()
            .position(|waiting| !waiting.hold && same(&waiting.run))
        {
            if let Some(dropped) = self.waiting.remove(index) {
                replaced = true;
                if !dropped.answered {
                    out.push(Effect::Answer {
                        reply: dropped.reply,
                        result: Ok(()),
                    });
                }
            }
        }
        if let Some(active) = self.active.as_mut()
            && !active.hold
            && active.same == run.same
            && active.entity == run.entity
        {
            active.cut(true);
            replaced = true;
        }
        replaced
    }

    /// The step is on its way to the TV, whose answer comes later with [`sent`](Self::sent). It
    /// answers a run that waits for no more than that.
    pub fn handed(&mut self, step: StepId) -> Vec<Effect> {
        let mut out = Vec::new();
        if self.in_flight.is_none_or(|flying| flying.step != step) {
            return out;
        }
        if let Some(shell) = self.shell.as_mut().filter(|shell| shell.step == step) {
            shell.sent = true;
        }
        if let Some(active) = self.active.as_mut()
            && active.answer == AnswerWhen::Accepted
            && !active.answered
        {
            active.answered = true;
            out.push(Effect::Answer {
                reply: active.reply,
                result: Ok(()),
            });
        }
        out
    }

    /// Whether `run` is a held button whose shell command this press of the button has run already
    /// or will run: it is waiting, it runs, it ended less than [`SAME_PRESS`] ago, or the hold was
    /// interrupted less than that ago. A command that never went to the TV does not count. The
    /// button is then held as if `run` was submitted.
    #[must_use]
    pub fn has_run(&mut self, run: &Run, now: Instant) -> bool {
        let (AnswerWhen::Accepted, Some(text)) =
            (run.answer, run.steps.iter().find_map(Step::shell))
        else {
            return false;
        };
        let last = self.shell.as_ref().is_some_and(|shell| {
            let ended = shell
                .ended
                .map(|ended| now.saturating_duration_since(ended));
            shell.sent && shell.text == text && ended.is_none_or(|ago| ago < SAME_PRESS)
        });
        let active = self.active.iter().flat_map(|active| &active.steps);
        let waiting = self.waiting.iter().flat_map(|waiting| &waiting.run.steps);
        let goes_on = |press: &Press| press.text == text && press.goes_on(now);
        let has_run = last
            || active.chain(waiting).any(|step| step.shell() == Some(text))
            || self.press.as_ref().is_some_and(goes_on);
        if has_run {
            self.press = Press::of(run);
        }
        has_run
    }

    /// The shell command of the step in flight if it did not go to the TV, for the log.
    #[must_use]
    pub fn unsent_shell(&self, step: StepId) -> Option<&str> {
        let shell = self.shell.as_ref()?;
        (shell.step == step && !shell.sent).then_some(shell.text.as_str())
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
        let held = |active: &Active| active.answer == AnswerWhen::Accepted;
        if self.unsent_shell(step).is_some() && self.active.as_ref().is_some_and(held) {
            // The held button ran nothing.
            self.press = None;
        }
        self.shell_ended(now);
        if let (Some((key, Direction::StartLong)), Err(_)) = (in_flight.key, &result) {
            // The long press did not start.
            self.held.retain(|held| *held != key);
        }
        match result {
            Err(error) => {
                if let Some(active) = self.active.take()
                    && !active.answered
                {
                    out.push(Effect::Answer {
                        reply: active.reply,
                        result: Err(error),
                    });
                }
            }
            Ok(()) => {
                if let Some(active) = self.active.as_mut()
                    && active.answer == AnswerWhen::Started
                    && !active.answered
                {
                    active.answered = true;
                    out.push(Effect::Answer {
                        reply: active.reply,
                        result: Ok(()),
                    });
                }
            }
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

    /// The last shell command ended, if it did not before.
    fn shell_ended(&mut self, now: Instant) {
        if let Some(shell) = &mut self.shell {
            shell.ended.get_or_insert(now);
        }
    }

    /// Nobody waits for the reply of the run anymore: a waiting run is dropped unsent, and
    /// returned for the log. The active run goes on, so that a long press it started is ended.
    pub fn abandoned(&mut self, reply: ReplyId) -> Option<Run> {
        let waiting = |waiting: &Waiting| waiting.reply == reply;
        let index = self.waiting.iter().position(waiting)?;
        self.waiting.remove(index).map(|dropped| dropped.run)
    }

    /// The connection the steps were sent on ended. Nothing more of the active run is sent; it is
    /// answered [`CommandError::NotConnected`] unless it was answered already. The keys it held
    /// are forgotten: there is nothing to send their end to. The next run starts.
    pub fn connection_ended(&mut self, now: Instant) -> Vec<Effect> {
        let mut out = Vec::new();
        self.in_flight = None;
        self.shell_ended(now);
        self.held.clear();
        if let Some(active) = self.active.take()
            && !active.answered
        {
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

    /// For the step in flight `step` of a run that was answered already: how many steps of the
    /// run are left after it. `None` for another step, or a run not answered yet. For the log of a
    /// failure the Remote is not told of.
    #[must_use]
    pub fn left_after_answer(&self, step: StepId) -> Option<usize> {
        self.in_flight.filter(|in_flight| in_flight.step == step)?;
        let active = self.active.as_ref().filter(|active| active.answered)?;
        Some(active.steps.len())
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
                    Some(Waiting {
                        reply,
                        run,
                        hold,
                        answered,
                    }) => {
                        self.active = Some(Active::new(reply, run, hold, answered));
                        continue;
                    }
                    None => {
                        if let Some(press) = self.press.as_mut().filter(|press| press.waits) {
                            press.waits = false;
                            press.interrupted = Some(now);
                        }
                        return;
                    }
                }
            };
            if active.hold && active.steps.is_empty() && !self.waiting.is_empty() {
                // A held button keeps no command waiting: its long press ends first.
                active.end_hold();
            }
            if let Some(due) = active.due {
                if due > now {
                    return;
                }
                active.due = None;
            }
            match active.steps.pop_front() {
                None if active.hold => return,
                None => {
                    if !active.answered {
                        out.push(Effect::Answer {
                            reply: active.reply,
                            result: Ok(()),
                        });
                    }
                    self.active = None;
                }
                Some(Step::Wait(wait)) => active.due = Some(now + wait),
                Some(Step::Check) => self.hand_over(Payload::Check, None, out),
                Some(Step::Send(command @ Command::Key { key, direction })) => {
                    match direction {
                        Direction::StartLong => {
                            if !active.started.contains(&key) {
                                active.started.push(key);
                            }
                            if !self.held.contains(&key) {
                                self.held.push(key);
                            }
                        }
                        Direction::EndLong => {
                            active.started.retain(|held| *held != key);
                            self.held.retain(|held| *held != key);
                        }
                        _ => {}
                    }
                    self.hand_over(Payload::Command(command), Some((key, direction)), out);
                }
                Some(Step::Send(
                    command @ (Command::LaunchApp(_)
                    | Command::LaunchShield { .. }
                    | Command::Adb(_)
                    | Command::Seek(_)
                    | Command::SetVolume(_)
                    | Command::Volume { .. }
                    | Command::Voice { .. }),
                )) => {
                    self.hand_over(Payload::Command(command), None, out);
                }
                Some(Step::Send(
                    Command::Run(_)
                    | Command::Hold(_)
                    | Command::Release(_)
                    | Command::Interrupted(_),
                )) => {
                    // Not a step; the planning never makes one.
                    if !active.answered {
                        out.push(Effect::Answer {
                            reply: active.reply,
                            result: Err(CommandError::Failed(ErrorKind::InvalidRequest)),
                        });
                    }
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
        if let Payload::Command(Command::Adb(AdbCommand::Shell(text))) = &payload {
            self.shell = Some(Shell {
                text: text.clone(),
                step,
                sent: false,
                ended: None,
            });
        }
        out.push(Effect::Send { step, payload });
    }
}

impl Press {
    /// The press of a held button with a shell command.
    fn of(run: &Run) -> Option<Self> {
        let text = run.steps.iter().find_map(Step::shell)?.to_owned();
        Some(Self {
            text,
            interrupted: None,
            waits: false,
        })
    }

    /// Whether a hold of the button at `now` is still this press.
    fn goes_on(&self, now: Instant) -> bool {
        let ago = self.interrupted.map(|at| now.saturating_duration_since(at));
        self.waits || ago.is_some_and(|ago| ago < SAME_PRESS)
    }
}

impl Active {
    fn new(reply: ReplyId, run: Run, hold: bool, answered: bool) -> Self {
        let Run {
            steps,
            answer,
            entity,
            same,
        } = run;
        Self {
            reply,
            steps: steps.into(),
            due: None,
            answer,
            answered,
            entity,
            same,
            hold,
            started: Vec::new(),
        }
    }

    /// The ends of the long presses the run started and did not end.
    fn ends(&self) -> impl Iterator<Item = Step> + '_ {
        self.started.iter().map(|key| {
            Step::Send(Command::Key {
                key: *key,
                direction: Direction::EndLong,
            })
        })
    }

    /// Nothing more of the run is sent but the ends of its long presses, which are sent at once.
    /// Without a long press to end and with `keep_pace`, the wait before its next step stays, the
    /// one it is in or the one that follows the step in flight, so that a run that replaces it
    /// keeps its pace.
    fn cut(&mut self, keep_pace: bool) {
        let pause: Vec<Step> = self
            .steps
            .iter()
            .take_while(|step| matches!(step, Step::Wait(_)))
            .cloned()
            .collect();
        if !self.started.is_empty() {
            self.steps = self.ends().collect();
            self.due = None;
        } else if keep_pace {
            self.steps = pause.into();
        } else {
            self.steps.clear();
            self.due = None;
        }
    }

    /// The held button ends: the end of its long press is its last step.
    fn end_hold(&mut self) {
        self.hold = false;
        let ends: Vec<Step> = self.ends().collect();
        self.steps.extend(ends);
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
        let back = Run::new(vec![short("BACK")]);
        assert_eq!(bench.seq.abandoned(ReplyId(2)), Some(back));
        // The active run goes on.
        assert_eq!(bench.seq.abandoned(ReplyId(1)), None);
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

    // The additions of the change remote-entity (its design D7, D9).

    fn entity(name: &str) -> EntityId {
        EntityId(name.to_owned())
    }

    /// `repeat` short presses of `name`, `delay` apart: a planned `send_cmd` of the remote entity.
    fn repeated(name: &str, repeat: usize, delay: Duration) -> Run {
        let mut steps = Vec::new();
        for n in 0..repeat {
            if n > 0 {
                steps.push(Step::Wait(delay));
            }
            steps.push(short(name));
        }
        let answer = if repeat > 2 {
            AnswerWhen::Started
        } else {
            AnswerWhen::Done
        };
        Run::new(steps)
            .answered(answer)
            .of(entity("remote"))
            .replaced_by(SameKey {
                command: name.to_owned(),
                hold: Duration::ZERO,
            })
    }

    fn held(name: &str) -> Run {
        Run::new(vec![press(name, Direction::StartLong)]).of(entity("remote"))
    }

    impl Bench {
        fn hold(&mut self, reply: u64, run: Run) {
            let effects = self.seq.hold(ReplyId(reply), run, self.now);
            self.take(effects);
        }

        fn release(&mut self, reply: u64, name: &str) {
            let effects = self
                .seq
                .release_entity(ReplyId(reply), &entity(name), self.now);
            self.take(effects);
        }

        /// Hands over the step in flight, if any.
        fn hand_over(&mut self) {
            if self.sending.is_some() {
                self.result(Ok(()));
            }
        }

        fn answer_of(&self, reply: u64) -> Option<Result<(), CommandError>> {
            self.answers
                .iter()
                .find(|(answered, _)| answered.0 == reply)
                .map(|(_, result)| *result)
        }
    }

    // The shell commands of the change adb-features (its design D10).

    fn shell(text: &str) -> Run {
        let command = Command::Adb(AdbCommand::Shell(text.to_owned()));
        Run::new(vec![Step::Send(command)])
    }

    /// A held button with a shell command, as the remote entity plans it.
    fn held_shell(text: &str) -> Run {
        shell(text).answered(AnswerWhen::Accepted)
    }

    impl Bench {
        /// The step in flight is on its way to the TV.
        fn on_its_way(&mut self) {
            let (step, _) = self.sending.clone().expect("a step in flight");
            let effects = self.seq.handed(step);
            self.take(effects);
        }
    }

    #[test]
    fn a_held_shell_command_is_answered_when_it_is_on_its_way() {
        let mut bench = Bench::new();
        bench.submit(1, held_shell("a"));
        assert!(bench.answers.is_empty(), "it may not be sent");
        bench.on_its_way();
        assert_eq!(bench.answers, [(ReplyId(1), Ok(()))]);
        bench.result(Err(CommandError::AdbExit(Some(1))));
        assert_eq!(bench.answers.len(), 1, "answered once");
        // One that is not sent is answered with the reason, and told for the log.
        bench.submit(2, held_shell("b"));
        let (step, _) = bench.sending.clone().expect("a step in flight");
        assert_eq!(bench.seq.unsent_shell(step), Some("b"));
        bench.result(Err(CommandError::AdbNotConnected));
        assert_eq!(bench.answer_of(2), Some(Err(CommandError::AdbNotConnected)));
        // Any other shell command is answered when the TV is done with it.
        bench.submit(3, shell("c"));
        bench.on_its_way();
        assert_eq!(bench.answer_of(3), None);
        let (step, _) = bench.sending.clone().expect("a step in flight");
        assert_eq!(bench.seq.unsent_shell(step), None);
        bench.result(Ok(()));
        assert_eq!(bench.answer_of(3), Some(Ok(())));
    }

    #[test]
    fn a_held_shell_command_that_has_to_wait_is_answered_at_once_and_kept() {
        let mut bench = Bench::new();
        bench.submit(1, shell("a"));
        bench.on_its_way();
        bench.submit(2, held_shell("b"));
        assert_eq!(bench.answers, [(ReplyId(2), Ok(()))]);
        // The release of the button does not take it back.
        bench.release(3, "remote");
        bench.settle();
        assert_eq!(bench.sent.len(), 2);
        // With a full queue it is busy.
        bench.submit(10, shell("a"));
        for reply in 11..=18 {
            bench.submit(reply, shell("a"));
        }
        bench.submit(19, held_shell("b"));
        assert_eq!(bench.answer_of(19), Some(Err(CommandError::Busy)));
    }

    #[test]
    fn a_held_button_whose_shell_command_ran_just_now_is_the_same_press() {
        let mut bench = Bench::new();
        let has_run =
            |bench: &mut Bench, text: &str| bench.seq.has_run(&held_shell(text), bench.now);
        assert!(!has_run(&mut bench, "a"));
        // Waiting, on its way, and until a second after its end.
        bench.submit(1, Run::new(vec![short("HOME")]));
        bench.submit(2, shell("a"));
        assert!(has_run(&mut bench, "a"), "it waits");
        bench.result(Ok(()));
        bench.on_its_way();
        bench.pass(Duration::from_secs(4));
        assert!(has_run(&mut bench, "a"), "it runs");
        assert!(!has_run(&mut bench, "b"), "another command");
        bench.result(Err(CommandError::Adb(adb_client::ErrorKind::NoAnswer)));
        bench.pass(MS(999));
        assert!(has_run(&mut bench, "a"), "just now, also without an answer");
        // Only a held button is asked about: a tap runs its command each time.
        assert!(!bench.seq.has_run(&shell("a"), bench.now));
        bench.pass(MS(1));
        assert!(!has_run(&mut bench, "a"), "another press");
        // One that never went to the TV has not run.
        bench.submit(3, shell("c"));
        bench.result(Err(CommandError::AdbNotConnected));
        assert!(!has_run(&mut bench, "c"));
    }

    /// The SDK ends a hold without a sign of the button in time, or for another command of the TV,
    /// although the button is still held.
    #[test]
    fn a_held_button_that_goes_on_after_its_hold_ended_is_the_same_press() {
        fn holds(bench: &mut Bench, reply: u64, text: &str) -> bool {
            let run = held_shell(text);
            if bench.seq.has_run(&run, bench.now) {
                return false;
            }
            bench.submit(reply, run);
            bench.on_its_way();
            bench.result(Ok(()));
            true
        }
        fn interrupt(bench: &mut Bench, reply: u64) {
            let effects = bench
                .seq
                .interrupt_entity(ReplyId(reply), &entity("remote"), bench.now);
            bench.take(effects);
        }
        let mut bench = Bench::new();
        let long = Duration::from_secs(3);
        assert!(holds(&mut bench, 1, "a"));
        // Again and again, however long it is held.
        for reply in 2..=4 {
            bench.pass(long);
            interrupt(&mut bench, reply);
            bench.pass(MS(999));
            assert!(!holds(&mut bench, 0, "a"));
        }
        // What the commands of the TV take meanwhile does not count.
        bench.pass(long);
        interrupt(&mut bench, 5);
        bench.submit(6, shell("b"));
        bench.on_its_way();
        bench.pass(long);
        bench.result(Ok(()));
        bench.pass(MS(999));
        assert!(!holds(&mut bench, 0, "a"));
        // Not soon enough, another button, and a real release: another press.
        bench.pass(long);
        interrupt(&mut bench, 7);
        assert!(holds(&mut bench, 8, "c"));
        bench.pass(long);
        interrupt(&mut bench, 9);
        bench.pass(MS(1000));
        assert!(holds(&mut bench, 10, "c"));
        bench.pass(long);
        interrupt(&mut bench, 11);
        bench.release(12, "remote");
        assert!(holds(&mut bench, 13, "c"));
        // A held button that sent nothing has not run.
        bench.pass(long);
        bench.submit(14, held_shell("d"));
        bench.result(Err(CommandError::AdbNotConnected));
        interrupt(&mut bench, 15);
        assert!(holds(&mut bench, 16, "d"));
    }

    #[test]
    fn a_started_run_is_answered_after_its_first_step_and_goes_on() {
        let mut bench = Bench::new();
        bench.submit(1, repeated("VOLUME_DOWN", 5, MS(200)));
        assert!(bench.answers.is_empty(), "not before the hand-over");
        bench.result(Ok(()));
        assert_eq!(bench.answers, [(ReplyId(1), Ok(()))]);
        bench.settle();
        assert_eq!(bench.keys().len(), 5);
        assert_eq!(bench.answers.len(), 1, "answered once");
        // A done run is answered after its last step.
        bench.submit(2, repeated("VOLUME_UP", 2, MS(200)));
        bench.result(Ok(()));
        assert_eq!(bench.answer_of(2), None);
        bench.settle();
        assert_eq!(bench.answer_of(2), Some(Ok(())));
    }

    #[test]
    fn a_later_failure_of_a_started_run_ends_it_without_a_second_answer() {
        let mut bench = Bench::new();
        bench.submit(1, repeated("VOLUME_DOWN", 5, MS(200)));
        bench.result(Ok(()));
        bench.pass(MS(200));
        bench.result(Err(CommandError::NotConnected));
        bench.settle();
        assert_eq!(bench.answers, [(ReplyId(1), Ok(()))]);
        assert_eq!(bench.keys().len(), 2, "nothing after the failure");
        // A first step that fails answers the run with the error.
        bench.submit(2, repeated("VOLUME_DOWN", 5, MS(200)));
        bench.result(Err(CommandError::NeedsPairing));
        assert_eq!(bench.answer_of(2), Some(Err(CommandError::NeedsPairing)));
    }

    #[test]
    fn another_command_waits_behind_a_started_run() {
        let mut bench = Bench::new();
        bench.submit(1, repeated("VOLUME_DOWN", 5, MS(200)));
        bench.result(Ok(()));
        bench.submit(2, Run::new(vec![short("DPAD_UP")]));
        bench.settle();
        let codes: Vec<i32> = bench.keys().iter().map(|(_, code, _)| *code).collect();
        assert_eq!(codes, [25, 25, 25, 25, 25, 19]);
        assert_eq!(bench.keys()[5].0, MS(800), "after the fifth press");
    }

    #[test]
    fn the_same_command_again_replaces_what_is_left_at_its_pace() {
        let mut bench = Bench::new();
        bench.submit(1, repeated("VOLUME_DOWN", 4, MS(200)));
        bench.result(Ok(()));
        bench.pass(MS(200));
        bench.result(Ok(()));
        bench.pass(MS(50));
        // The same command again, 250 ms after the first.
        bench.submit(2, repeated("VOLUME_DOWN", 4, MS(200)));
        assert_eq!(bench.sent.len(), 2, "no burst");
        bench.settle();
        let times: Vec<Duration> = bench.keys().iter().map(|(at, _, _)| *at).collect();
        // Two of the first, then the four of the second from the next due time on.
        assert_eq!(times, [MS(0), MS(200), MS(400), MS(600), MS(800), MS(1000)]);
        assert_eq!(bench.answer_of(1), Some(Ok(())));
        assert_eq!(bench.answer_of(2), Some(Ok(())));
    }

    #[test]
    fn identical_commands_faster_than_the_pace_end_soon_after_the_last() {
        let mut bench = Bench::new();
        // A held button of the activity screen: the same `send_cmd` every 100 ms; the SDK passes
        // the next one on when the one before is answered.
        for reply in 0..5 {
            bench.submit(reply, repeated("VOLUME_DOWN", 4, MS(200)));
            bench.hand_over();
            assert_eq!(bench.answer_of(reply), Some(Ok(())), "run {reply} answered");
            bench.pass(MS(100));
        }
        bench.settle();
        let times: Vec<Duration> = bench.keys().iter().map(|(at, _, _)| *at).collect();
        // The pace stays, and nothing comes later than 0.8 s after the last command (400 ms).
        for pair in times.windows(2) {
            assert!(pair[1] - pair[0] >= MS(200), "{times:?}");
        }
        assert!(
            times.last().is_some_and(|last| *last <= MS(1200)),
            "{times:?}"
        );
        assert_eq!(bench.answers.len(), 5, "each answered once");
    }

    #[test]
    fn a_replaced_run_releases_its_held_key_first() {
        let mut bench = Bench::new();
        let hold = |reply| {
            let run = Run::new(vec![
                press("DPAD_RIGHT", Direction::StartLong),
                Step::Wait(MS(500)),
                press("DPAD_RIGHT", Direction::EndLong),
                Step::Wait(MS(300)),
                press("DPAD_RIGHT", Direction::StartLong),
                Step::Wait(MS(500)),
                press("DPAD_RIGHT", Direction::EndLong),
            ])
            .of(entity("remote"))
            .replaced_by(SameKey {
                command: "CURSOR_RIGHT".to_owned(),
                hold: MS(500),
            });
            (reply, run)
        };
        let (reply, run) = hold(1);
        bench.submit(reply, run);
        bench.result(Ok(()));
        bench.pass(MS(100));
        let (reply, run) = hold(2);
        bench.submit(reply, run);
        // The end of the first long press goes out at once, before the next start.
        assert_eq!(
            bench.keys().last(),
            Some(&(MS(100), 22, Direction::EndLong))
        );
        bench.settle();
        let directions: Vec<Direction> = bench.keys().iter().map(|(_, _, d)| *d).collect();
        assert_eq!(
            directions,
            [
                Direction::StartLong,
                Direction::EndLong,
                Direction::StartLong,
                Direction::EndLong,
                Direction::StartLong,
                Direction::EndLong
            ]
        );
        assert!(bench.seq.held().is_empty());
    }

    #[test]
    fn another_command_or_hold_does_not_replace() {
        let mut bench = Bench::new();
        bench.submit(1, repeated("VOLUME_DOWN", 4, MS(200)));
        bench.result(Ok(()));
        bench.submit(2, repeated("VOLUME_UP", 1, MS(200)));
        // Another entity with the same command name.
        bench.submit(3, repeated("VOLUME_DOWN", 1, MS(200)).of(entity("other")));
        bench.settle();
        let codes: Vec<i32> = bench.keys().iter().map(|(_, code, _)| *code).collect();
        assert_eq!(codes, [25, 25, 25, 25, 24, 25]);
    }

    #[test]
    fn a_hold_lasts_until_its_release() {
        let mut bench = Bench::new();
        bench.hold(1, held("DPAD_CENTER"));
        assert!(bench.answers.is_empty());
        bench.result(Ok(()));
        assert_eq!(bench.answers, [(ReplyId(1), Ok(()))]);
        bench.pass(Duration::from_secs(20));
        bench.settle();
        assert_eq!(bench.keys().len(), 1, "held, no driver limit");
        assert_eq!(bench.seq.held(), [key("DPAD_CENTER")]);
        bench.release(2, "remote");
        assert_eq!(bench.answer_of(2), Some(Ok(())));
        bench.result(Ok(()));
        assert_eq!(
            bench.keys(),
            [
                (Duration::ZERO, 23, Direction::StartLong),
                (Duration::from_secs(20), 23, Direction::EndLong)
            ]
        );
        assert!(bench.seq.held().is_empty());
        assert_eq!(bench.answers.len(), 2);
    }

    #[test]
    fn another_command_during_a_hold_ends_it_first() {
        let mut bench = Bench::new();
        bench.hold(1, held("VOLUME_DOWN"));
        bench.result(Ok(()));
        bench.pass(MS(700));
        // A key of the media player.
        bench.submit(2, Run::new(vec![short("DPAD_UP")]));
        bench.settle();
        assert_eq!(
            bench.keys(),
            [
                (Duration::ZERO, 25, Direction::StartLong),
                (MS(700), 25, Direction::EndLong),
                (MS(700), 19, Direction::Short)
            ]
        );
        // Its release afterwards finds nothing held.
        bench.release(3, "remote");
        bench.settle();
        assert_eq!(bench.keys().len(), 3);
        assert_eq!(bench.answer_of(3), Some(Ok(())));
    }

    #[test]
    fn a_command_that_arrives_while_the_start_is_in_flight_follows_the_end() {
        let mut bench = Bench::new();
        bench.hold(1, held("VOLUME_DOWN"));
        bench.submit(2, Run::new(vec![short("DPAD_UP")]));
        bench.settle();
        let directions: Vec<(i32, Direction)> =
            bench.keys().iter().map(|(_, k, d)| (*k, *d)).collect();
        assert_eq!(
            directions,
            [
                (25, Direction::StartLong),
                (25, Direction::EndLong),
                (19, Direction::Short)
            ]
        );
    }

    #[test]
    fn a_release_before_the_start_was_sent_drops_the_hold() {
        let mut bench = Bench::new();
        bench.submit(1, Run::new(vec![short("HOME")]));
        bench.hold(2, held("DPAD_CENTER"));
        bench.release(3, "remote");
        assert_eq!(bench.answer_of(2), Some(Ok(())), "dropped, answered");
        bench.settle();
        let codes: Vec<i32> = bench.keys().iter().map(|(_, code, _)| *code).collect();
        assert_eq!(codes, [3], "the hold is never sent");
        assert_eq!(bench.answers.len(), 3);
    }

    #[test]
    fn a_failed_hold_holds_nothing_and_its_release_sends_nothing() {
        let mut bench = Bench::new();
        bench.hold(1, held("DPAD_CENTER"));
        bench.result(Err(CommandError::NotConnected));
        assert_eq!(bench.answer_of(1), Some(Err(CommandError::NotConnected)));
        bench.release(2, "remote");
        bench.settle();
        assert_eq!(bench.keys().len(), 1);
        assert!(bench.seq.held().is_empty());
    }

    #[test]
    fn a_release_without_a_hold_ends_the_rest_of_the_entity_run() {
        let mut bench = Bench::new();
        bench.submit(1, repeated("VOLUME_DOWN", 10, MS(200)));
        bench.result(Ok(()));
        bench.pass(MS(200));
        bench.result(Ok(()));
        bench.submit(2, Run::new(vec![short("DPAD_UP")]));
        bench.release(3, "remote");
        assert_eq!(bench.answer_of(3), Some(Ok(())));
        bench.settle();
        let keys = bench.keys();
        let codes: Vec<i32> = keys.iter().map(|(_, code, _)| *code).collect();
        assert_eq!(codes, [25, 25, 19], "nothing more of the run");
        assert_eq!(keys[2].0, MS(200), "the next command at once");
        // Of another entity, or with nothing running: nothing changes, and it is answered.
        bench.submit(4, repeated("VOLUME_DOWN", 3, MS(200)));
        bench.release(5, "other");
        bench.settle();
        assert_eq!(bench.keys().len(), 6);
        bench.release(6, "remote");
        assert_eq!(bench.answer_of(6), Some(Ok(())));
        assert_eq!(bench.keys().len(), 6);
    }

    #[test]
    fn a_release_also_ends_the_run_that_replaced_the_active_one() {
        let mut bench = Bench::new();
        bench.submit(1, repeated("VOLUME_DOWN", 4, MS(200)));
        bench.result(Ok(()));
        bench.pass(MS(100));
        bench.submit(2, repeated("VOLUME_DOWN", 4, MS(200)));
        assert_eq!(bench.answer_of(2), Some(Ok(())), "answered as it replaces");
        // A sequence of a macro waits, unanswered, behind them.
        bench.submit(3, Run::new(vec![short("HOME")]).of(entity("remote")));
        bench.release(4, "remote");
        bench.settle();
        let codes: Vec<i32> = bench.keys().iter().map(|(_, code, _)| *code).collect();
        assert_eq!(codes, [25, 3], "nothing more of the repetition");
        assert_eq!(bench.answers.len(), 4, "each answered once");
    }

    #[test]
    fn a_stopped_run_ends_its_long_press() {
        let mut bench = Bench::new();
        let run = Run::new(vec![
            press("DPAD_CENTER", Direction::StartLong),
            Step::Wait(Duration::from_secs(5)),
            press("DPAD_CENTER", Direction::EndLong),
        ])
        .of(entity("remote"));
        bench.submit(1, run);
        bench.result(Ok(()));
        bench.pass(Duration::from_secs(1));
        bench.release(2, "remote");
        bench.hand_over();
        assert_eq!(
            bench.keys(),
            [
                (Duration::ZERO, 23, Direction::StartLong),
                (Duration::from_secs(1), 23, Direction::EndLong)
            ]
        );
        bench.settle();
        assert_eq!(bench.answer_of(1), Some(Ok(())));
        assert!(bench.seq.held().is_empty());
    }

    #[test]
    fn a_failure_after_the_answer_is_known_for_the_log() {
        let mut bench = Bench::new();
        bench.submit(1, repeated("VOLUME_DOWN", 3, MS(200)));
        let (first, _) = bench.sending.clone().expect("in flight");
        assert_eq!(bench.seq.left_after_answer(first), None, "not answered yet");
        bench.result(Ok(()));
        bench.pass(MS(200));
        let (second, _) = bench.sending.clone().expect("in flight");
        assert_eq!(bench.seq.left_after_answer(second), Some(2));
        assert_eq!(bench.seq.left_after_answer(first), None, "not in flight");
    }

    #[test]
    fn the_end_of_the_connection_does_not_answer_a_started_run_twice() {
        let mut bench = Bench::new();
        bench.submit(1, repeated("VOLUME_DOWN", 5, MS(200)));
        bench.result(Ok(()));
        let effects = bench.seq.connection_ended(bench.now);
        bench.take(effects);
        bench.settle();
        assert_eq!(bench.answers, [(ReplyId(1), Ok(()))]);
        assert_eq!(bench.keys().len(), 1, "nothing after the end");
        // A hold too: nothing is sent at its release on the next connection.
        bench.hold(2, held("DPAD_CENTER"));
        bench.result(Ok(()));
        let effects = bench.seq.connection_ended(bench.now);
        bench.take(effects);
        bench.release(3, "remote");
        bench.settle();
        assert_eq!(bench.keys().len(), 2);
        assert_eq!(bench.answers.len(), 3);
    }

    #[test]
    fn release_at_stop_ends_a_hold() {
        let mut bench = Bench::new();
        bench.hold(1, held("DPAD_CENTER"));
        bench.result(Ok(()));
        assert_eq!(
            bench.seq.release(),
            [Command::Key {
                key: key("DPAD_CENTER"),
                direction: Direction::EndLong
            }]
        );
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

    /// The properties of the remote entity's runs (tasks 2.3 of the change remote-entity): holds,
    /// releases, replacements and runs answered at their start, among planned runs.
    mod remote_properties {
        use proptest::prelude::*;

        use super::*;

        /// The longest a planned run waits in total, as the planner of the remote entity bounds it.
        const MOST_WAITED: Duration = Duration::from_secs(8);
        /// The longest a time step of the harness lasts: the tick a wait may overrun.
        const TICK: u64 = 1000;

        fn run_key(run: usize) -> KeyCode {
            // `KEYCODE_A` and on, one key per run, so that a step tells its run.
            let letter = char::from(b'A' + u8::try_from(run % 26).expect("a letter"));
            key(&letter.to_string())
        }

        fn entity_of(second: bool) -> EntityId {
            entity(if second { "remote.b" } else { "remote.a" })
        }

        #[derive(Debug, Clone)]
        enum Kind {
            Short,
            Long(u64),
            Wait(u64),
            Check,
        }

        #[derive(Debug, Clone)]
        enum Event {
            /// A planned run: its steps, its entity, a same key, answered at the start.
            Submit(Vec<Kind>, bool, Option<u8>, bool),
            /// A held button of an entity.
            Hold(bool),
            /// The release of an entity, with or without a held button.
            Release(bool),
            /// The step in flight fails.
            Fail,
            Pass(u64),
            Abandon(usize),
            End,
        }

        fn kind() -> impl Strategy<Value = Kind> {
            prop_oneof![
                3 => Just(Kind::Short),
                2 => (0..2000u64).prop_map(Kind::Long),
                2 => (0..500u64).prop_map(Kind::Wait),
                1 => Just(Kind::Check),
            ]
        }

        fn event() -> impl Strategy<Value = Event> {
            prop_oneof![
                4 => (
                    proptest::collection::vec(kind(), 0..4),
                    any::<bool>(),
                    proptest::option::of(0..2u8),
                    any::<bool>(),
                )
                    .prop_map(|(kinds, second, same, started)| {
                        Event::Submit(kinds, second, same, started)
                    }),
                2 => any::<bool>().prop_map(Event::Hold),
                2 => any::<bool>().prop_map(Event::Release),
                1 => Just(Event::Fail),
                4 => (0..TICK).prop_map(Event::Pass),
                1 => (0..26usize).prop_map(Event::Abandon),
                1 => Just(Event::End),
            ]
        }

        fn steps(key: KeyCode, kinds: &[Kind]) -> Vec<Step> {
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
                    Kind::Wait(ms) => vec![Step::Wait(MS(*ms))],
                    Kind::Check => vec![Step::Check],
                })
                .collect()
        }

        /// The harness: hands every step over at once unless told that it fails, and checks
        /// what the sequencer sends.
        struct Harness {
            seq: Sequencer,
            now: Instant,
            in_flight: Option<StepId>,
            /// The runs by their key: whether a run is a held button.
            holds: HashSet<i32>,
            /// The long presses started and not ended, with when they started.
            open: HashMap<i32, Instant>,
            /// The keys of runs whose connection ended while they were active.
            cut: HashSet<i32>,
            answered: HashMap<u64, usize>,
            runs: usize,
            replies: u64,
        }

        impl Harness {
            fn new() -> Self {
                Self {
                    seq: Sequencer::new(),
                    now: Instant::now(),
                    in_flight: None,
                    holds: HashSet::new(),
                    open: HashMap::new(),
                    cut: HashSet::new(),
                    answered: HashMap::new(),
                    runs: 0,
                    replies: 1000,
                }
            }

            fn take(&mut self, effects: Vec<Effect>) -> Result<(), TestCaseError> {
                for effect in effects {
                    match effect {
                        Effect::Send { step, payload } => {
                            prop_assert!(self.in_flight.is_none(), "two steps in flight");
                            if let Payload::Command(Command::Key { key, direction }) = payload {
                                let code = key.value();
                                prop_assert!(
                                    !self.cut.contains(&code),
                                    "a step of a run whose connection ended"
                                );
                                match direction {
                                    Direction::StartLong => {
                                        self.open.insert(code, self.now);
                                    }
                                    Direction::EndLong => {
                                        if let Some(since) = self.open.remove(&code)
                                            && !self.holds.contains(&code)
                                        {
                                            let held = self.now - since;
                                            prop_assert!(
                                                held <= MOST_WAITED + MS(TICK),
                                                "a planned key held {:?}",
                                                held
                                            );
                                        }
                                    }
                                    _ => {}
                                }
                            }
                            self.in_flight = Some(step);
                        }
                        Effect::Answer { reply, .. } => {
                            *self.answered.entry(reply.0).or_default() += 1;
                        }
                    }
                }
                Ok(())
            }

            /// Hands the step in flight over, and every one that follows without a wait.
            fn hand_over(&mut self) -> Result<(), TestCaseError> {
                while let Some(step) = self.in_flight.take() {
                    let effects = self.seq.sent(step, Ok(()), self.now);
                    self.take(effects)?;
                }
                Ok(())
            }

            fn next_reply(&mut self) -> ReplyId {
                self.replies += 1;
                ReplyId(self.replies)
            }

            fn play(&mut self, event: Event) -> Result<(), TestCaseError> {
                match event {
                    Event::Submit(kinds, second, same, started) if self.runs < 26 => {
                        let key = run_key(self.runs);
                        let mut run = Run::new(steps(key, &kinds)).of(entity_of(second));
                        if let Some(same) = same {
                            run = run.replaced_by(SameKey {
                                command: format!("C{same}"),
                                hold: Duration::ZERO,
                            });
                        }
                        if started {
                            run = run.answered(AnswerWhen::Started);
                        }
                        let effects = self.seq.submit(ReplyId(self.runs as u64), run, self.now);
                        self.runs += 1;
                        self.take(effects)?;
                    }
                    Event::Hold(second) if self.runs < 26 => {
                        let key = run_key(self.runs);
                        self.holds.insert(key.value());
                        let run = Run::new(vec![Step::Send(Command::Key {
                            key,
                            direction: Direction::StartLong,
                        })])
                        .of(entity_of(second));
                        let effects = self.seq.hold(ReplyId(self.runs as u64), run, self.now);
                        self.runs += 1;
                        self.take(effects)?;
                    }
                    Event::Submit(..) | Event::Hold(_) => {}
                    Event::Release(second) => {
                        let reply = self.next_reply();
                        let effects = self.seq.release_entity(reply, &entity_of(second), self.now);
                        self.take(effects)?;
                    }
                    Event::Fail => {
                        if let Some(step) = self.in_flight.take() {
                            let effects =
                                self.seq
                                    .sent(step, Err(CommandError::NotConnected), self.now);
                            // A long press whose start failed did not start.
                            self.open.retain(|code, _| {
                                self.seq.held().iter().any(|k| k.value() == *code)
                            });
                            self.take(effects)?;
                        }
                    }
                    Event::Pass(ms) => {
                        self.hand_over()?;
                        // Not past the deadline by more than one tick.
                        self.now += MS(ms);
                        let effects = self.seq.tick(self.now);
                        self.take(effects)?;
                    }
                    Event::Abandon(run) => {
                        let _ = self.seq.abandoned(ReplyId(run as u64));
                    }
                    Event::End => {
                        if let Some(active) = &self.seq.active {
                            // The keys of the active run: the run's key, also for a cut run
                            // whose only step left is the end of its long press.
                            for code in active.started.iter().map(|key| key.value()) {
                                self.cut.insert(code);
                            }
                            if let Ok(run) = usize::try_from(active.reply.0)
                                && run < 26
                            {
                                self.cut.insert(run_key(run).value());
                            }
                        }
                        self.in_flight = None;
                        self.open.clear();
                        let effects = self.seq.connection_ended(self.now);
                        self.take(effects)?;
                    }
                }
                if let Some(deadline) = self.seq.deadline() {
                    prop_assert!(deadline > self.now, "a deadline in the past");
                }
                Ok(())
            }

            /// Releases both entities and lets everything run out.
            fn finish(&mut self) -> Result<(), TestCaseError> {
                for second in [false, true] {
                    self.play(Event::Release(second))?;
                }
                for _ in 0..500 {
                    self.hand_over()?;
                    let Some(deadline) = self.seq.deadline() else {
                        break;
                    };
                    self.now = deadline;
                    let effects = self.seq.tick(self.now);
                    self.take(effects)?;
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
            fn every_long_press_ends_and_every_run_is_answered_once(
                events in proptest::collection::vec(event(), 0..80)
            ) {
                let mut harness = Harness::new();
                let mut abandoned = HashSet::new();
                for event in events {
                    if let Event::Abandon(run) = &event {
                        abandoned.insert(*run as u64);
                    }
                    harness.play(event)?;
                }
                harness.finish()?;
                // Every long press and every hold was ended by its end, its release, another
                // command or the end of the connection: nothing is held.
                prop_assert!(harness.open.is_empty(), "held: {:?}", harness.open);
                prop_assert!(harness.seq.held().is_empty());
                prop_assert!(harness.seq.active.is_none() && harness.seq.waiting.is_empty());
                prop_assert!(harness.answered.values().all(|count| *count == 1), "{:?}", harness.answered);
                for run in 0..harness.runs as u64 {
                    let count = harness.answered.get(&run).copied().unwrap_or_default();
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
