//! The planner of the remote entity (`remote-entity`; design D4, D6, D15 of the change
//! remote-entity): a `send_cmd`, a `send_cmd_sequence` or a held button becomes a run of the
//! sequencer, checked completely before anything is sent. Pure.
//!
//! A name is resolved in the order of the spec: the profile's entry of exactly that name; a
//! media-player command of that name in any case, as that command; a name ending in `_LONG` whose
//! rest is one short key press, as a long press of the TV's long-press duration; a `KEYCODE_`
//! name; a key code number. The media player's resolution and planning ([`super::super::resolve`],
//! [`super::super::plan`]) do each step, so that both entities send the same for a command.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use std::fmt;
use std::time::Duration;

use androidtv_remote::keycode::{Direction, KeyCode};

use crate::device::commands::{AnswerWhen, Command, EntityId, Run, SameKey, Step};
use crate::entities::plan::{plan, plan_for};
use crate::entities::resolve::{BUILT_IN_NAMES, Resolved, resolve};
use crate::entities::state::PlayerState;
use crate::profiles::Profile;

/// The pause between two commands when the Remote gives none.
pub const DEFAULT_DELAY: Duration = Duration::from_millis(200);
/// The most names of a sequence.
pub const MOST_NAMES: usize = 50;
/// The most key presses of a command: the SDK's largest repeat count.
pub const MOST_PRESSES: usize = 100;
/// The longest a command waits in total, its holds and pauses, so that it and a command that
/// waits behind it stay within the SDK's command timeout of 10 s.
pub const MOST_WAITED: Duration = Duration::from_secs(8);
/// A `send_cmd` with more repeats than this is answered once its first press was handed over.
pub const ANSWERED_AT_START_OVER: u32 = 2;

/// What the planner needs of the TV.
#[derive(Debug, Clone, Copy)]
pub struct Tv<'a> {
    /// The profile of the TV.
    pub profile: &'a Profile,
    /// The state of its media player, for `on` and `off`.
    pub state: &'a PlayerState,
    /// The long-press duration of the TV.
    pub long_press: Duration,
    /// The TV's volume step in percent while "Google Cast volume" is enabled, `None` without it
    /// (design D5 of the change cast-media-info): a volume command then goes through Google Cast.
    pub cast_volume: Option<u8>,
}

/// What a command of the remote entity asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request<'a> {
    /// The names, in order: one for a `send_cmd`.
    pub names: &'a [String],
    /// Whether it is a `send_cmd`, not a `send_cmd_sequence`.
    pub single: bool,
    /// How many times the command, or the whole sequence, is sent; 1 for once.
    pub repeat: u32,
    /// The pause between two commands; `None` for [`DEFAULT_DELAY`].
    pub delay: Option<Duration>,
    /// How long a command that is one short key press is held; zero for a short press.
    pub hold: Duration,
}

/// Why a command is answered "bad request"; nothing of it is sent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refused {
    /// A name that does not resolve.
    Unknown(String),
    /// A sequence of more than [`MOST_NAMES`] names.
    TooManyNames(usize),
    /// More than [`MOST_PRESSES`] key presses.
    TooManyPresses(usize),
    /// Holds and pauses of more than [`MOST_WAITED`].
    TooLong(Duration),
}

impl fmt::Display for Refused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Refused::Unknown(name) => write!(f, "unknown command {name}"),
            Refused::TooManyNames(names) => write!(
                f,
                "a sequence has at most {MOST_NAMES} commands, not {names}; use a macro of the \
                 Remote for more"
            ),
            Refused::TooManyPresses(presses) => write!(
                f,
                "a command sends at most {MOST_PRESSES} key presses, not {presses}"
            ),
            Refused::TooLong(waited) => write!(
                f,
                "the holds and pauses of a command add up to at most {} s, not {:.1} s",
                MOST_WAITED.as_secs(),
                waited.as_secs_f64()
            ),
        }
    }
}

/// What a name of the remote entity resolves to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Named {
    /// A command, carried out as the media player carries it out.
    Command(Resolved),
    /// `<name>_LONG`: a long press of the key `<name>` presses, of the TV's long-press duration.
    Long(Resolved),
}

/// Resolves a name in the order of the spec; `None` when nothing resolves it.
#[must_use]
pub fn resolve_name(profile: &Profile, name: &str) -> Option<Named> {
    if profile.mapping(name).is_some() {
        return resolve(profile, name).map(Named::Command);
    }
    if BUILT_IN_NAMES
        .iter()
        .any(|command| command.eq_ignore_ascii_case(name))
    {
        return resolve(profile, &name.to_ascii_lowercase()).map(Named::Command);
    }
    if let Some(rest) = name.strip_suffix("_LONG")
        && let Some(Named::Command(resolved)) = resolve_name(profile, rest)
    {
        return Some(Named::Long(resolved));
    }
    resolve(profile, name).map(Named::Command)
}

/// The key of steps that are exactly one short press of it.
fn one_short_press(steps: &[Step]) -> Option<KeyCode> {
    match steps {
        [
            Step::Send(Command::Key {
                key,
                direction: Direction::Short,
            }),
        ] => Some(*key),
        _ => None,
    }
}

/// A long press of `key` that lasts `hold`.
fn long_press(key: KeyCode, hold: Duration) -> Vec<Step> {
    let press = |direction| Step::Send(Command::Key { key, direction });
    vec![
        press(Direction::StartLong),
        Step::Wait(hold),
        press(Direction::EndLong),
    ]
}

/// The key a resolved command presses once and briefly, which can be held: not a power
/// command, and not a command its planning sends otherwise (a profile action, Google Cast).
fn holdable(resolved: Resolved, steps: &[Step]) -> Option<KeyCode> {
    match resolved {
        Resolved::Power(..) => None,
        Resolved::Key(_) | Resolved::Volume(..) => one_short_press(steps),
    }
}

/// The steps of one name, held for `hold` if it is one short key press.
fn steps_of(name: &str, hold: Duration, tv: Tv<'_>) -> Result<Vec<Step>, Refused> {
    let unknown = || Refused::Unknown(name.to_owned());
    match resolve_name(tv.profile, name).ok_or_else(unknown)? {
        Named::Command(resolved) => {
            let steps = plan_for(resolved, tv.state, tv.long_press, tv.cast_volume)
                .steps()
                .to_vec();
            match holdable(resolved, &steps) {
                Some(key) if !hold.is_zero() => Ok(long_press(key, hold)),
                _ => Ok(steps),
            }
        }
        Named::Long(resolved) => {
            let steps = plan(resolved, tv.state, tv.long_press).steps().to_vec();
            let key = holdable(resolved, &steps).ok_or_else(unknown)?;
            Ok(long_press(key, tv.long_press))
        }
    }
}

/// The run of a `send_cmd` or a `send_cmd_sequence` of `entity`.
///
/// # Errors
///
/// [`Refused`] for a name that does not resolve and for a command over a bound.
pub fn plan_send(request: &Request<'_>, tv: Tv<'_>, entity: &EntityId) -> Result<Run, Refused> {
    if request.names.len() > MOST_NAMES {
        return Err(Refused::TooManyNames(request.names.len()));
    }
    let commands = request
        .names
        .iter()
        .map(|name| steps_of(name, request.hold, tv))
        .collect::<Result<Vec<_>, _>>()?;
    let delay = request.delay.unwrap_or(DEFAULT_DELAY);
    let mut steps = Vec::new();
    for _ in 0..request.repeat.max(1) {
        for command in &commands {
            if !steps.is_empty() && !delay.is_zero() {
                steps.push(Step::Wait(delay));
            }
            steps.extend(command.iter().cloned());
        }
    }
    check(&steps)?;
    let mut run = Run::new(steps).of(entity.clone());
    if request.single {
        if request.repeat > ANSWERED_AT_START_OVER {
            run = run.answered(AnswerWhen::Started);
        }
        if let Some(name) = request.names.first() {
            run = run.replaced_by(SameKey {
                command: name.clone(),
                hold: request.hold,
            });
        }
    }
    Ok(run)
}

/// The bounds of a run.
fn check(steps: &[Step]) -> Result<(), Refused> {
    let presses = steps
        .iter()
        .filter(|step| matches!(step, Step::Send(_)))
        .count();
    if presses > MOST_PRESSES {
        return Err(Refused::TooManyPresses(presses));
    }
    let waited: Duration = steps
        .iter()
        .map(|step| match step {
            Step::Wait(wait) => *wait,
            _ => Duration::ZERO,
        })
        .sum();
    if waited > MOST_WAITED {
        return Err(Refused::TooLong(waited));
    }
    Ok(())
}

/// What a held button becomes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Held {
    /// One short key press: the start of its long press, for `Command::Hold`.
    Key(Run),
    /// Anything else: carried out once, as a `send_cmd` would, for `Command::Run`. It is
    /// answered at its start, so that the SDK keeps the hold alive while it runs, and it belongs
    /// to no entity, so that the release of the button does not cut it short.
    Once(Run),
}

/// The plan of a held button of `entity` (design D9).
///
/// # Errors
///
/// [`Refused`] for a name that does not resolve.
pub fn plan_hold(name: &str, tv: Tv<'_>, entity: &EntityId) -> Result<Held, Refused> {
    let unknown = || Refused::Unknown(name.to_owned());
    let held = match resolve_name(tv.profile, name).ok_or_else(unknown)? {
        Named::Command(resolved) => holdable(
            resolved,
            plan_for(resolved, tv.state, tv.long_press, tv.cast_volume).steps(),
        ),
        Named::Long(_) => None,
    };
    if let Some(key) = held {
        let start = Step::Send(Command::Key {
            key,
            direction: Direction::StartLong,
        });
        return Ok(Held::Key(Run::new(vec![start]).of(entity.clone())));
    }
    let names = [name.to_owned()];
    let request = Request {
        names: &names,
        single: true,
        repeat: 1,
        delay: None,
        hold: Duration::ZERO,
    };
    let once = plan_send(&request, tv, entity)?;
    Ok(Held::Once(
        Run::new(once.steps().to_vec()).answered(AnswerWhen::Started),
    ))
}

#[cfg(test)]
mod tests {
    use androidtv_remote::keycode::KeyCode;

    use super::*;
    use crate::apps::Apps;
    use crate::entities::plan::LONG_PRESS_DEFAULT;
    use crate::profiles::{key_name, parse};

    const MS: fn(u64) -> Duration = Duration::from_millis;

    fn shipped(file: &str) -> Profile {
        let path = format!(
            "{}/../../config/profiles/{file}",
            env!("CARGO_MANIFEST_DIR")
        );
        let bytes = std::fs::read(&path).expect("a shipped profile");
        parse(file, &bytes).expect("a profile").profile
    }

    fn key(name: &str) -> KeyCode {
        key_name(name).expect("a key")
    }

    fn send(name: &str, direction: Direction) -> Step {
        Step::Send(Command::Key {
            key: key(name),
            direction,
        })
    }

    fn long(name: &str, hold: Duration) -> Vec<Step> {
        long_press(key(name), hold)
    }

    fn entity() -> EntityId {
        EntityId("remote.0123456789ab".to_owned())
    }

    fn state() -> PlayerState {
        PlayerState::new(Apps::built_in().source_list())
    }

    /// Plans `names` for a TV with `profile` and the long-press duration `long_press`.
    fn planned(
        profile: &Profile,
        long_press: Duration,
        names: &[&str],
        single: bool,
        repeat: u32,
        delay: Option<Duration>,
        hold: Duration,
    ) -> Result<Run, Refused> {
        let names: Vec<String> = names.iter().map(|name| (*name).to_owned()).collect();
        let state = state();
        let tv = Tv {
            profile,
            state: &state,
            long_press,
            cast_volume: None,
        };
        let request = Request {
            names: &names,
            single,
            repeat,
            delay,
            hold,
        };
        plan_send(&request, tv, &entity())
    }

    /// The steps of a `send_cmd` of `name`, once, without a hold.
    fn once(profile: &Profile, name: &str) -> Vec<Step> {
        planned(
            profile,
            LONG_PRESS_DEFAULT,
            &[name],
            true,
            1,
            None,
            Duration::ZERO,
        )
        .expect("planned")
        .steps()
        .to_vec()
    }

    #[test]
    fn a_media_player_command_takes_the_profile_entry_of_its_name() {
        let chromecast = shipped("Google_Chromecast.json");
        assert_eq!(
            once(&chromecast, "CONTEXT_MENU"),
            long("DPAD_CENTER", LONG_PRESS_DEFAULT)
        );
        // Without the profile entry, the built-in mapping in any case.
        let default = Profile::built_in_default();
        assert_eq!(
            once(&default, "CONTEXT_MENU"),
            [send("TV_MEDIA_CONTEXT_MENU", Direction::Short)]
        );
        assert_eq!(
            once(&default, "CURSOR_UP"),
            [send("DPAD_UP", Direction::Short)]
        );
        assert_eq!(
            once(&default, "cursor_up"),
            [send("DPAD_UP", Direction::Short)]
        );
        // A simple command of the profile, by its exact name.
        let shield = shipped("NVIDIA_SHIELD.json");
        assert_eq!(once(&shield, "APPS"), long("HOME", LONG_PRESS_DEFAULT));
    }

    #[test]
    fn key_codes_by_name_and_number() {
        let default = Profile::built_in_default();
        assert_eq!(
            once(&default, "KEYCODE_F12"),
            [send("F12", Direction::Short)]
        );
        let number = once(&default, "243");
        let [Step::Send(Command::Key { key, direction })] = number[..] else {
            panic!("{number:?}");
        };
        assert_eq!((key.value(), direction), (243, Direction::Short));
    }

    #[test]
    fn every_key_has_a_long_variant_of_the_long_press_duration() {
        let shield = shipped("NVIDIA_SHIELD.json");
        assert!(shield.mapping("CURSOR_ENTER_LONG").is_none());
        assert_eq!(
            once(&shield, "CURSOR_ENTER_LONG"),
            long("DPAD_CENTER", LONG_PRESS_DEFAULT)
        );
        let steps = planned(
            &shield,
            MS(1500),
            &["HOME_LONG"],
            true,
            1,
            None,
            Duration::ZERO,
        )
        .expect("planned");
        assert_eq!(steps.steps(), long("HOME", MS(1500)));
        assert_eq!(once(&shield, "DIGIT_5_LONG"), long("5", LONG_PRESS_DEFAULT));
        // A rest that is not one short key press is no long variant.
        let default = Profile::built_in_default();
        for name in [
            "APPS_LONG",
            "HOME_LONG_LONG",
            "TOGGLE_LONG",
            "MAKE_COFFEE_LONG",
        ] {
            let refused = planned(
                &shield,
                LONG_PRESS_DEFAULT,
                &[name],
                true,
                1,
                None,
                Duration::ZERO,
            );
            assert_eq!(refused, Err(Refused::Unknown(name.to_owned())), "{name}");
        }
        // The shipped default profile has its own entry: the same long press.
        let profile = shipped("default.json");
        assert_eq!(
            once(&profile, "HOME_LONG"),
            long("HOME", LONG_PRESS_DEFAULT)
        );
        assert_eq!(
            once(&default, "HOME_LONG"),
            long("HOME", LONG_PRESS_DEFAULT)
        );
    }

    #[test]
    fn a_hold_is_a_long_press_of_one_short_key_only() {
        let default = Profile::built_in_default();
        for duration in [LONG_PRESS_DEFAULT, MS(1500)] {
            // A profile action or a long variant keeps the duration.
            let home = planned(
                &shipped("default.json"),
                duration,
                &["HOME_LONG"],
                true,
                1,
                None,
                MS(3000),
            )
            .expect("planned");
            assert_eq!(home.steps(), long("HOME", duration));
            // One short key press is held as the Remote says.
            let enter = planned(
                &default,
                duration,
                &["CURSOR_ENTER"],
                true,
                1,
                None,
                MS(2000),
            )
            .expect("planned");
            assert_eq!(enter.steps(), long("DPAD_CENTER", MS(2000)));
        }
        // Power is not held.
        let toggle = planned(
            &default,
            LONG_PRESS_DEFAULT,
            &["TOGGLE"],
            true,
            1,
            None,
            MS(2000),
        )
        .expect("planned");
        assert_eq!(toggle.steps(), [send("POWER", Direction::Short)]);
    }

    #[test]
    fn repeats_and_sequences_keep_the_pause() {
        let default = Profile::built_in_default();
        let down = send("DPAD_DOWN", Direction::Short);
        let enter = send("DPAD_CENTER", Direction::Short);
        let sequence = planned(
            &default,
            LONG_PRESS_DEFAULT,
            &["CURSOR_DOWN", "CURSOR_ENTER"],
            false,
            2,
            Some(MS(500)),
            Duration::ZERO,
        )
        .expect("planned");
        let wait = Step::Wait(MS(500));
        assert_eq!(
            sequence.steps(),
            [
                down.clone(),
                wait.clone(),
                enter.clone(),
                wait.clone(),
                down.clone(),
                wait,
                enter
            ]
        );
        // The default pause, and an explicit 0.
        let volume = send("VOLUME_DOWN", Direction::Short);
        let three = planned(
            &default,
            LONG_PRESS_DEFAULT,
            &["VOLUME_DOWN"],
            true,
            3,
            None,
            Duration::ZERO,
        )
        .expect("planned");
        let pause = Step::Wait(DEFAULT_DELAY);
        assert_eq!(
            three.steps(),
            [
                volume.clone(),
                pause.clone(),
                volume.clone(),
                pause,
                volume.clone()
            ]
        );
        let at_once = planned(
            &default,
            LONG_PRESS_DEFAULT,
            &["VOLUME_DOWN"],
            true,
            2,
            Some(Duration::ZERO),
            Duration::ZERO,
        )
        .expect("planned");
        assert_eq!(at_once.steps(), [volume.clone(), volume]);
        // A repeated hold: the pause from the end of one long press to the start of the next.
        let held = planned(
            &default,
            LONG_PRESS_DEFAULT,
            &["CURSOR_RIGHT"],
            true,
            2,
            Some(MS(300)),
            MS(500),
        )
        .expect("planned");
        let mut expected = long("DPAD_RIGHT", MS(500));
        expected.push(Step::Wait(MS(300)));
        expected.extend(long("DPAD_RIGHT", MS(500)));
        assert_eq!(held.steps(), expected);
    }

    #[test]
    fn one_unknown_name_refuses_the_whole_sequence() {
        let refused = planned(
            &Profile::built_in_default(),
            LONG_PRESS_DEFAULT,
            &["HOME", "MAKE_COFFEE", "CURSOR_ENTER"],
            false,
            1,
            None,
            Duration::ZERO,
        );
        assert_eq!(refused, Err(Refused::Unknown("MAKE_COFFEE".to_owned())));
        assert_eq!(
            refused.expect_err("refused").to_string(),
            "unknown command MAKE_COFFEE"
        );
    }

    #[test]
    fn the_bounds_are_refused_with_the_bound() {
        let default = Profile::built_in_default();
        let plan = |names: &[&str], single, repeat, delay| {
            planned(
                &default,
                LONG_PRESS_DEFAULT,
                names,
                single,
                repeat,
                delay,
                Duration::ZERO,
            )
        };
        // 49 pauses of 200 ms.
        let too_long = plan(&["VOLUME_DOWN"], true, 50, None);
        assert_eq!(too_long, Err(Refused::TooLong(MS(9800))));
        assert!(
            too_long
                .expect_err("refused")
                .to_string()
                .contains("at most 8 s, not 9.8 s")
        );
        let shorter = plan(&["VOLUME_DOWN"], true, 50, Some(MS(100))).expect("accepted");
        let waited: Duration = shorter
            .steps()
            .iter()
            .map(|step| match step {
                Step::Wait(wait) => *wait,
                _ => Duration::ZERO,
            })
            .sum();
        assert_eq!(waited, MS(4900));
        // 30 names 4 times: 120 presses.
        let thirty = vec!["CURSOR_UP"; 30];
        assert_eq!(
            plan(&thirty, false, 4, Some(Duration::ZERO)),
            Err(Refused::TooManyPresses(120))
        );
        let fifty = vec!["DIGIT_1"; 50];
        assert!(plan(&fifty, false, 1, Some(Duration::ZERO)).is_ok());
        let fifty_one = vec!["DIGIT_1"; 51];
        assert_eq!(
            plan(&fifty_one, false, 1, Some(Duration::ZERO)),
            Err(Refused::TooManyNames(51))
        );
        // A hold counts as a wait: 9 s.
        let held = planned(
            &default,
            LONG_PRESS_DEFAULT,
            &["CURSOR_ENTER"],
            true,
            1,
            None,
            MS(9000),
        );
        assert_eq!(held, Err(Refused::TooLong(MS(9000))));
    }

    #[test]
    fn a_long_repetition_is_answered_at_its_start_and_replaced_by_the_same() {
        let default = Profile::built_in_default();
        let plan = |names: &[&str], single, repeat| {
            planned(
                &default,
                LONG_PRESS_DEFAULT,
                names,
                single,
                repeat,
                None,
                Duration::ZERO,
            )
            .expect("planned")
        };
        assert_eq!(
            plan(&["CURSOR_DOWN"], true, 3).answer(),
            AnswerWhen::Started
        );
        assert_eq!(plan(&["CURSOR_DOWN"], true, 2).answer(), AnswerWhen::Done);
        let sequence = plan(&["CURSOR_DOWN", "HOME"], false, 5);
        assert_eq!(sequence.answer(), AnswerWhen::Done);
        assert_eq!(sequence.same(), None);
        let single = plan(&["CURSOR_DOWN"], true, 4);
        assert_eq!(
            single.same(),
            Some(&SameKey {
                command: "CURSOR_DOWN".to_owned(),
                hold: Duration::ZERO
            })
        );
        assert_eq!(single.entity(), Some(&entity()));
    }

    #[test]
    fn a_held_button_is_the_start_of_a_long_press_or_its_command_once() {
        let shield = shipped("NVIDIA_SHIELD.json");
        let state = state();
        let tv = Tv {
            profile: &shield,
            state: &state,
            long_press: LONG_PRESS_DEFAULT,
            cast_volume: None,
        };
        assert_eq!(
            plan_hold("CURSOR_ENTER", tv, &entity()),
            Ok(Held::Key(
                Run::new(vec![send("DPAD_CENTER", Direction::StartLong)]).of(entity())
            ))
        );
        assert!(matches!(
            plan_hold("VOLUME_DOWN", tv, &entity()),
            Ok(Held::Key(_))
        ));
        // Power is carried out once.
        let Ok(Held::Once(toggle)) = plan_hold("TOGGLE", tv, &entity()) else {
            panic!("once");
        };
        assert_eq!(toggle.steps(), [send("POWER", Direction::Short)]);
        let Ok(Held::Once(run)) = plan_hold("HOME_LONG", tv, &entity()) else {
            panic!("once");
        };
        assert_eq!(run.steps(), long("HOME", LONG_PRESS_DEFAULT));
        assert_eq!(run.answer(), AnswerWhen::Started);
        assert_eq!(run.entity(), None, "not cut short by the release");
        assert_eq!(
            plan_hold("MAKE_COFFEE", tv, &entity()),
            Err(Refused::Unknown("MAKE_COFFEE".to_owned()))
        );
    }

    #[test]
    fn with_google_cast_volume_a_volume_command_is_a_cast_request_and_never_held() {
        use crate::device::commands::VolumeChange;

        let shield = shipped("NVIDIA_SHIELD.json");
        let state = state();
        let tv = Tv {
            profile: &shield,
            state: &state,
            long_press: LONG_PRESS_DEFAULT,
            cast_volume: Some(5),
        };
        let volume = |change, name| {
            Step::Send(Command::Volume {
                change,
                key: key(name),
            })
        };
        let up = volume(VolumeChange::Up(5), "VOLUME_UP");
        // Repeated, and with a `hold` that does not apply: each repetition is one request.
        let names = ["VOLUME_UP".to_owned()];
        let request = Request {
            names: &names,
            single: true,
            repeat: 3,
            delay: Some(MS(100)),
            hold: MS(500),
        };
        let run = plan_send(&request, tv, &entity()).expect("planned");
        let sent: Vec<&Step> = run
            .steps()
            .iter()
            .filter(|step| matches!(step, Step::Send(_)))
            .collect();
        assert_eq!(sent, [&up, &up, &up]);
        // A held volume button is carried out once.
        let Ok(Held::Once(held)) = plan_hold("VOLUME_UP", tv, &entity()) else {
            panic!("once");
        };
        assert_eq!(held.steps(), [up]);
        assert_eq!(held.answer(), AnswerWhen::Started);
        let Ok(Held::Once(mute)) = plan_hold("MUTE_TOGGLE", tv, &entity()) else {
            panic!("once");
        };
        assert_eq!(
            mute.steps(),
            [volume(VolumeChange::MuteToggle, "VOLUME_MUTE")]
        );
        // Without the option the key is held, as before.
        let keys = Tv {
            cast_volume: None,
            ..tv
        };
        assert!(matches!(
            plan_hold("VOLUME_UP", keys, &entity()),
            Ok(Held::Key(_))
        ));
    }
}
