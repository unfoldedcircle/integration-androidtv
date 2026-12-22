//! The planning of a resolved command into a run for the sequencer (`command-mapping` "Key press
//! actions", `power-and-volume`; design D6 of the change media-player). Pure: every step and
//! every wait is planned before anything is sent, and the device task carries the run out (ADR
//! 0009 item 5: no handler sleeps between key presses).
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use std::time::Duration;

use androidtv_remote::keycode::Direction;

use super::resolve::{Power, Resolved, Volume};
use super::state::PlayerState;
use crate::adb::sources::Sources;
use crate::apps::{Apps, Target};
use crate::device::commands::{Command, Run, Step, VolumeChange};
use crate::installed::list::{self, InstalledApps};
use crate::profiles::{Action, Mapping};

/// The default long-press duration of a TV, the 0.8 s of the Python driver; each TV has its own
/// (design D15 of the change remote-entity).
pub const LONG_PRESS_DEFAULT: Duration = Duration::from_millis(800);

/// The run of a resolved command for a TV in `state`, with `long_press` for a `LONG` action.
///
/// `on` sends its key unless the TV last reported that it is on, `off` only when it did; `toggle`
/// and the volume commands always. A command with nothing to send is a run of one
/// [`Step::Check`], so that it is still answered "not connected" when the TV cannot be reached.
#[must_use]
pub fn plan(resolved: Resolved, state: &PlayerState, long_press: Duration) -> Run {
    let on = state.power() == Some(true);
    let steps = match resolved {
        Resolved::Power(Power::On, _) if on => vec![Step::Check],
        Resolved::Power(Power::Off, _) if !on => vec![Step::Check],
        resolved => presses(resolved.mapping(), long_press),
    };
    Run::new(steps)
}

/// The run of a resolved command for a TV with "Google Cast volume" (design D5 of the change
/// cast-media-info): `cast_volume` is the TV's volume step in percent while the option is
/// enabled, `None` without it. With it, a volume step or the mute toggle is one
/// [`Command::Volume`], which goes through Google Cast while Google Cast can change the volume and
/// is one short press of the command's key otherwise; the machine decides when it is sent.
/// Everything else is [`plan`].
#[must_use]
pub fn plan_for(
    resolved: Resolved,
    state: &PlayerState,
    long_press: Duration,
    cast_volume: Option<u8>,
) -> Run {
    if let (Resolved::Volume(volume, mapping), Some(step)) = (resolved, cast_volume) {
        let change = match volume {
            Volume::Up => VolumeChange::Up(step),
            Volume::Down => VolumeChange::Down(step),
            Volume::MuteToggle => VolumeChange::MuteToggle,
        };
        let command = Command::Volume {
            change,
            key: mapping.key,
        };
        return Run::new(vec![Step::Send(command)]);
    }
    plan(resolved, state, long_press)
}

/// The steps of a key and its action.
#[must_use]
pub fn presses(mapping: Mapping, long_press: Duration) -> Vec<Step> {
    let Mapping { key, action } = mapping;
    let press = |direction| Step::Send(Command::Key { key, direction });
    match action {
        Action::Short => vec![press(Direction::Short)],
        Action::DoubleClick => vec![press(Direction::Short), press(Direction::Short)],
        Action::Long => vec![
            press(Direction::StartLong),
            Step::Wait(long_press),
            press(Direction::EndLong),
        ],
        Action::Begin => vec![press(Direction::StartLong)],
        Action::End => vec![press(Direction::EndLong)],
    }
}

/// The run of `select_source` (`app-launching`): a link or package to open, or one short press of
/// the key of a TV input.
#[must_use]
pub fn select_source(target: Target) -> Run {
    let command = match target {
        Target::LaunchApp(link) => Command::LaunchApp(link),
        Target::Key(key) => Command::Key {
            key,
            direction: Direction::Short,
        },
    };
    Run::new(vec![Step::Send(command)])
}

/// The run of `select_source` on a TV whose SHIELD lists `shield` (`app-launching` "A selected
/// source is resolved in a fixed order", design D5 of the change shield-apps): a name of the
/// SHIELD's list, regardless of case, or a package of it is a launch through the SHIELD, with the
/// fallback of [`list::fallback`] for the TV's option `store_fallback`; any other source, and
/// every source while the list is empty, is resolved by the tables `apps` as on any TV.
#[must_use]
pub fn select_source_in(
    source: &str,
    apps: &Apps,
    shield: &InstalledApps,
    store_fallback: bool,
) -> Run {
    match shield.find(source) {
        Some(app) => Run::new(vec![Step::Send(Command::LaunchShield {
            package: app.package.clone(),
            fallback: list::fallback(&app.package, apps, store_fallback),
        })]),
        None => select_source(apps.select(source)),
    }
}

/// The run of `select_source` on a TV whose source list with ADB is `adb` (`app-launching` "A
/// selected source is resolved in a fixed order", design D6 of the change adb-features): after the
/// SHIELD's list, an input or an app of ADB's lists is asked for over ADB, with the way while ADB
/// is not connected. Any other source, and every source of a TV without ADB, whose `adb` has no
/// entry, is [`select_source_in`].
#[must_use]
pub fn select_source_with_adb(
    source: &str,
    apps: &Apps,
    shield: &InstalledApps,
    store_fallback: bool,
    adb: &Sources,
) -> Run {
    if shield.find(source).is_none()
        && let Some(command) = adb.select(source, apps)
    {
        return Run::new(vec![Step::Send(Command::Adb(command))]);
    }
    select_source_in(source, apps, shield, store_fallback)
}

#[cfg(test)]
mod tests {
    use androidtv_remote::keycode::KeyCode;

    use super::*;
    use crate::adb::sources::{Input, Lists};
    use crate::apps::Apps;
    use crate::device::commands::AdbCommand;
    use crate::device::machine::Report;
    use crate::entities::resolve::{Volume, resolve};
    use crate::profiles::{Profile, key_name};

    fn key(name: &str) -> KeyCode {
        key_name(name).expect("a key")
    }

    fn send(name: &str, direction: Direction) -> Step {
        Step::Send(Command::Key {
            key: key(name),
            direction,
        })
    }

    /// A state the TV reported: power on, off, or nothing yet.
    fn state(power: Option<bool>) -> PlayerState {
        let apps = Apps::built_in();
        let mut state = PlayerState::new(apps.source_list());
        if let Some(power) = power {
            let report = Report {
                power: Some(power),
                ..Report::default()
            };
            state.report(&report, &apps);
        }
        state
    }

    fn mapping(name: &str, action: Action) -> Mapping {
        Mapping {
            key: key(name),
            action,
        }
    }

    #[test]
    fn each_action_has_its_steps() {
        let long = |wait| {
            vec![
                send("DPAD_CENTER", Direction::StartLong),
                Step::Wait(wait),
                send("DPAD_CENTER", Direction::EndLong),
            ]
        };
        let center = |action| Resolved::Key(mapping("DPAD_CENTER", action));
        let on = state(Some(true));
        let steps = |resolved, long_press| plan(resolved, &on, long_press).steps().to_vec();
        assert_eq!(
            steps(center(Action::Short), LONG_PRESS_DEFAULT),
            [send("DPAD_CENTER", Direction::Short)]
        );
        assert_eq!(
            steps(center(Action::DoubleClick), LONG_PRESS_DEFAULT),
            [
                send("DPAD_CENTER", Direction::Short),
                send("DPAD_CENTER", Direction::Short)
            ]
        );
        assert_eq!(
            steps(center(Action::Long), LONG_PRESS_DEFAULT),
            long(Duration::from_millis(800))
        );
        assert_eq!(
            steps(center(Action::Long), Duration::from_millis(1500)),
            long(Duration::from_millis(1500))
        );
        assert_eq!(
            steps(center(Action::Begin), LONG_PRESS_DEFAULT),
            [send("DPAD_CENTER", Direction::StartLong)]
        );
        assert_eq!(
            steps(center(Action::End), LONG_PRESS_DEFAULT),
            [send("DPAD_CENTER", Direction::EndLong)]
        );
    }

    #[test]
    fn on_and_off_send_the_power_key_only_when_needed() {
        let profile = Profile::built_in_default();
        let power = [send("POWER", Direction::Short)];
        let check = [Step::Check];
        let rows: [(&str, Option<bool>, &[Step]); 9] = [
            ("on", Some(true), &check),
            ("on", Some(false), &power),
            // Not reported yet: `on` sends the key, `off` nothing (D-PV-1).
            ("on", None, &power),
            ("off", Some(true), &power),
            ("off", Some(false), &check),
            ("off", None, &check),
            ("toggle", Some(true), &power),
            ("toggle", Some(false), &power),
            ("toggle", None, &power),
        ];
        for (command, power, expected) in rows {
            let resolved = resolve(&profile, command).expect("resolved");
            let run = plan(resolved, &state(power), LONG_PRESS_DEFAULT);
            assert_eq!(run.steps(), expected, "{command} with {power:?}");
        }
    }

    #[test]
    fn volume_keys_are_one_press_each() {
        let profile = Profile::built_in_default();
        for (command, kind, code) in [
            ("volume_up", Volume::Up, "VOLUME_UP"),
            ("volume_down", Volume::Down, "VOLUME_DOWN"),
            ("mute_toggle", Volume::MuteToggle, "VOLUME_MUTE"),
        ] {
            let resolved = resolve(&profile, command).expect("resolved");
            assert!(matches!(resolved, Resolved::Volume(k, _) if k == kind));
            let run = plan(resolved, &state(Some(true)), LONG_PRESS_DEFAULT);
            assert_eq!(run.steps(), [send(code, Direction::Short)]);
        }
    }

    #[test]
    fn volume_commands_with_google_cast_volume_are_one_step_with_the_step_of_the_tv() {
        let profile = Profile::built_in_default();
        let on = state(Some(true));
        for (command, change, code) in [
            ("volume_up", VolumeChange::Up(5), "VOLUME_UP"),
            ("volume_down", VolumeChange::Down(5), "VOLUME_DOWN"),
            ("mute_toggle", VolumeChange::MuteToggle, "VOLUME_MUTE"),
        ] {
            let resolved = resolve(&profile, command).expect("resolved");
            let run = plan_for(resolved, &on, LONG_PRESS_DEFAULT, Some(5));
            let volume = Command::Volume {
                change,
                key: key(code),
            };
            assert_eq!(run.steps(), [Step::Send(volume)], "{command}");
            // Without the option: the key.
            let run = plan_for(resolved, &on, LONG_PRESS_DEFAULT, None);
            assert_eq!(run.steps(), [send(code, Direction::Short)], "{command}");
        }
        // Other commands are planned as without the option.
        let home = resolve(&profile, "home").expect("resolved");
        assert_eq!(
            plan_for(home, &on, LONG_PRESS_DEFAULT, Some(5)),
            plan(home, &on, LONG_PRESS_DEFAULT)
        );
    }

    #[test]
    fn sources_are_a_link_or_the_key_of_an_input() {
        let apps = Apps::built_in();
        assert_eq!(
            select_source(apps.select("HDMI 2")).steps(),
            [send("TV_INPUT_HDMI_2", Direction::Short)]
        );
        assert_eq!(
            select_source(apps.select("Netflix")).steps(),
            [Step::Send(Command::LaunchApp("netflix://".to_owned()))]
        );
        assert_eq!(
            select_source(apps.select("org.jellyfin.androidtv")).steps(),
            [Step::Send(Command::LaunchApp(
                "org.jellyfin.androidtv".to_owned()
            ))]
        );
    }

    /// Task 5.2 of the change shield-apps: the SHIELD's list first, by name regardless of case
    /// and by package, with the fallback of design D5; everything else as on any TV.
    #[test]
    fn a_source_of_a_shields_list_is_a_launch_through_the_shield() {
        let apps = Apps::built_in();
        let shield = InstalledApps::of_names([
            ("com.netflix.ninja".to_owned(), "Netflix".to_owned()),
            ("org.xbmc.kodi".to_owned(), "Kodi".to_owned()),
            ("com.example.app".to_owned(), "Example".to_owned()),
        ]);
        let launch = |package: &str, fallback: Option<&str>| {
            vec![Step::Send(Command::LaunchShield {
                package: package.to_owned(),
                fallback: fallback.map(str::to_owned),
            })]
        };
        for (source, store, expected) in [
            (
                "Netflix",
                true,
                launch("com.netflix.ninja", Some("netflix://")),
            ),
            (
                "netflix",
                false,
                launch("com.netflix.ninja", Some("netflix://")),
            ),
            ("kodi", true, launch("org.xbmc.kodi", Some("org.xbmc.kodi"))),
            ("Kodi", false, launch("org.xbmc.kodi", None)),
            (
                "org.xbmc.kodi",
                true,
                launch("org.xbmc.kodi", Some("org.xbmc.kodi")),
            ),
            (
                "EXAMPLE",
                true,
                launch("com.example.app", Some("com.example.app")),
            ),
            ("com.example.app", false, launch("com.example.app", None)),
            // Not in the list: as on any TV.
            (
                "HDMI 1",
                true,
                vec![send("TV_INPUT_HDMI_1", Direction::Short)],
            ),
            (
                "HBO Max",
                true,
                vec![Step::Send(Command::LaunchApp(
                    "https://play.hbomax.com".to_owned(),
                ))],
            ),
            (
                "com.example.other",
                true,
                vec![Step::Send(Command::LaunchApp(
                    "com.example.other".to_owned(),
                ))],
            ),
        ] {
            let run = select_source_in(source, &apps, &shield, store);
            assert_eq!(run.steps(), expected, "{source} {store}");
        }
        // An empty list: the built-in apps, also for a package.
        let empty = InstalledApps::default();
        for source in ["Kodi", "Netflix", "org.xbmc.kodi"] {
            assert_eq!(
                select_source_in(source, &apps, &empty, true),
                select_source(apps.select(source)),
                "{source}"
            );
        }
    }

    /// Task 4.5 of the change adb-features: the SHIELD's list, then ADB's, then as on any TV; and
    /// without lists of ADB, every source as without ADB.
    #[test]
    fn a_source_is_looked_up_in_the_lists_of_adb_after_the_shields() {
        let apps = Apps::built_in();
        let none = InstalledApps::default();
        let input = |id: &str, name: &str, port| Input::new(id, name, Some(port)).expect("one");
        let lists = Lists {
            inputs: vec![input("a/.S/HW1", "Console", 1), input("a/.S/HW2", "AV", 2)],
            apps: InstalledApps::of_names([("org.xbmc.kodi".to_owned(), "Kodi".to_owned())]),
            ..Lists::default()
        };
        let show = |id: &str, name: &str| {
            Command::Adb(AdbCommand::ShowInput {
                id: id.to_owned(),
                fallback: Some(key(name)),
            })
        };
        let open = Command::Adb(AdbCommand::OpenApp {
            package: "org.xbmc.kodi".to_owned(),
            activity: None,
            fallback: "org.xbmc.kodi".to_owned(),
        });
        let adb = Sources::new(&lists, None, &apps);
        // The option for the Play Store is the SHIELD's: it changes nothing here.
        for store in [true, false] {
            for (source, expected) in [
                ("console", show("a/.S/HW1", "TV_INPUT_HDMI_1")),
                ("HDMI 2", show("a/.S/HW2", "TV_INPUT_HDMI_2")),
                ("Kodi", open.clone()),
                ("org.xbmc.kodi", open.clone()),
            ] {
                let run = select_source_with_adb(source, &apps, &none, store, &adb);
                assert_eq!(run.steps(), [Step::Send(expected)], "{source}");
            }
        }
        // On a SHIELD: its own app first, and the inputs of ADB.
        let kodi = ("org.xbmc.kodi".to_owned(), "Kodi".to_owned());
        let shield = InstalledApps::of_names([kodi]);
        let both = Sources::new(&lists, Some(&shield), &apps);
        for source in ["Kodi", "org.xbmc.kodi", "Netflix", "HDMI 3"] {
            assert_eq!(
                select_source_with_adb(source, &apps, &shield, false, &both),
                select_source_in(source, &apps, &shield, false),
                "{source}"
            );
        }
        let run = select_source_with_adb("Console", &apps, &shield, false, &both);
        assert_eq!(
            run.steps(),
            [Step::Send(show("a/.S/HW1", "TV_INPUT_HDMI_1"))]
        );
        // Without ADB.
        for source in ["Console", "HDMI 1", "Kodi", "org.xbmc.kodi", "Netflix", ""] {
            for shield in [&none, &shield] {
                assert_eq!(
                    select_source_with_adb(source, &apps, shield, true, &Sources::default()),
                    select_source_in(source, &apps, shield, true),
                    "{source}"
                );
            }
        }
    }
}
