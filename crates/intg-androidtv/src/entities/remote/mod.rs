//! The remote entity of a TV (`remote-entity`; design D1 to D11 of the change remote-entity): its
//! definition, its command handler, and its state, which follows the media-player entity.
//!
//! The handler plans each command completely ([`plan`]) and hands it to the device task as one
//! command: a run, a held button or a release. The task's sequencer carries it out, in order
//! with the commands of the media player (ADR 0009); the handler never sleeps.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

pub mod plan;
pub mod ui;

use std::sync::Arc;
use std::time::Duration;

use tokio::sync::watch;
use tokio::task::JoinHandle;
use tracing::{debug, info};
use ucr_integration::Text;
use ucr_integration::entity::{
    CommandError, CommandHandler, Entity, EntityHandle, ReleaseReason, Remote, RemoteCommand,
    RemoteFeature, RemoteState,
};

use self::plan::{Held, Refused, Request, Tv, plan_hold, plan_send};
use super::media_player::EntityConfig;
use super::plan::plan as plan_command;
use super::resolve::resolve;
use super::state::{PlayerState, State};
use crate::adb::shell::{self, LastRefused};
use crate::device::commands::{Command, DeviceCommands, EntityId, Step};

/// The identifier of the remote entity of the TV `tv` (design D1).
#[must_use]
pub fn entity_id(tv: &str) -> String {
    format!("remote.{tv}")
}

/// The definition of the remote entity of the TV `tv`, named `name`: the features `send_cmd`,
/// `on_off` and `toggle`, press-and-hold (`stop_send`), the simple commands of its profile, the
/// proposed button mapping and pages.
#[must_use]
pub fn definition(tv: &str, name: Text, config: &EntityConfig) -> Entity<Remote> {
    Remote::entity(entity_id(tv), name)
        .with_features([
            RemoteFeature::SendCmd,
            RemoteFeature::OnOff,
            RemoteFeature::Toggle,
        ])
        .with_press_and_hold()
        .with_simple_commands(ui::simple_commands(&config.profile, config.adb))
        .with_button_mapping(ui::button_mapping())
        .with_user_interface(ui::user_interface())
}

/// The state of the remote entity for a state of the media player (design D3).
#[must_use]
pub fn remote_state(state: State) -> RemoteState {
    match state {
        State::Unknown => RemoteState::Unknown,
        State::Off => RemoteState::Off,
        State::On | State::Standby | State::Playing | State::Paused | State::Buffering => {
            RemoteState::On
        }
    }
}

/// The state the remote entity shows, from the states of the media player: a change only when
/// the state of the remote entity changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Follower {
    shown: RemoteState,
}

impl Follower {
    /// Follows from `state` on, which the entity already shows.
    #[must_use]
    pub fn new(state: State) -> Self {
        Self {
            shown: remote_state(state),
        }
    }

    /// The state to send for a new state of the media player; `None` when it stays.
    pub fn next(&mut self, state: State) -> Option<RemoteState> {
        let next = remote_state(state);
        (next != self.shown).then(|| {
            self.shown = next;
            next
        })
    }
}

/// Starts the updater of the remote entity: each change of the media player's state that changes
/// the remote entity's becomes an update of the SDK. It ends when the state's sender is dropped
/// or the SDK stops.
pub fn updater(
    id: String,
    entity: EntityHandle<Remote>,
    mut state: watch::Receiver<PlayerState>,
) -> JoinHandle<()> {
    let mut follower = Follower::new(state.borrow_and_update().state);
    tokio::spawn(async move {
        while state.changed().await.is_ok() {
            let Some(next) = follower.next(state.borrow_and_update().state) else {
                continue;
            };
            if entity.update(next).await.is_err() {
                debug!(tv = %id, "the SDK has stopped: the updater of the remote ends");
                return;
            }
        }
    })
}

/// The command handler of the remote entity of one TV.
pub struct RemoteHandler {
    /// The TV's identifier, for the log.
    pub(crate) id: String,
    pub(crate) entity: EntityId,
    pub(crate) commands: DeviceCommands,
    pub(crate) config: watch::Receiver<Arc<EntityConfig>>,
    pub(crate) state: watch::Receiver<PlayerState>,
    pub(crate) refused: LastRefused,
}

impl RemoteHandler {
    /// The command for the device task, or why there is none.
    fn planned(&self, command: RemoteCommand) -> Result<Command, NotPlanned> {
        let config = self.config.borrow().clone();
        let state = self.state.borrow().clone();
        let tv = Tv {
            profile: &config.profile,
            state: &state,
            long_press: config.long_press,
            cast_volume: config
                .options
                .cast_volume
                .then(|| config.options.volume_step()),
            adb: config.adb,
        };
        let refused = |names: &[String], refused: Refused| {
            let texts: Vec<&str> = shell_commands(&config, names).collect();
            let again = !texts.is_empty() && self.refused.again(names);
            if again {
                debug!(tv = %self.id, commands = ?texts, %refused, "a remote command is refused again");
            } else {
                info!(tv = %self.id, %refused, "a remote command is refused");
                shell::log_not_run(&self.id, texts, &refused);
            }
            NotPlanned {
                error: CommandError::BadRequest(refused.to_string()),
                again,
            }
        };
        match command {
            RemoteCommand::On | RemoteCommand::Off | RemoteCommand::Toggle => {
                let name = command.name();
                let resolved = resolve(&config.profile, name)
                    .ok_or_else(|| CommandError::BadRequest(format!("unknown command {name}")))?;
                let run = plan_command(resolved, &state, config.long_press);
                Ok(Command::Run(run.of(self.entity.clone())))
            }
            RemoteCommand::Send {
                command,
                repeat,
                delay,
                hold,
                ..
            } => {
                let names = [command];
                let request = Request {
                    names: &names,
                    single: true,
                    repeat,
                    delay,
                    hold,
                };
                let run = plan_send(&request, tv, &self.entity)
                    .map_err(|reason| refused(&names, reason))?;
                log_planned(&self.id, &names, repeat, delay, hold, run.steps());
                Ok(Command::Run(run))
            }
            RemoteCommand::SendSequence {
                sequence,
                repeat,
                delay,
                hold,
                ..
            } => {
                let request = Request {
                    names: &sequence,
                    single: false,
                    repeat,
                    delay,
                    hold,
                };
                let run = plan_send(&request, tv, &self.entity)
                    .map_err(|reason| refused(&sequence, reason))?;
                log_planned(&self.id, &sequence, repeat, delay, hold, run.steps());
                Ok(Command::Run(run))
            }
            RemoteCommand::Hold { command, .. } => {
                let held = plan_hold(&command, tv, &self.entity)
                    .map_err(|reason| refused(std::slice::from_ref(&command), reason))?;
                match held {
                    Held::Key(run) => {
                        debug!(tv = %self.id, command = ?command, "a held button");
                        Ok(Command::Hold(run))
                    }
                    Held::Once(run) => {
                        debug!(tv = %self.id, command = ?command, "a held button, sent once");
                        Ok(Command::Run(run))
                    }
                }
            }
            RemoteCommand::Release {
                command, reason, ..
            } => {
                debug!(tv = %self.id, command = ?command, reason = reason_name(reason), "released");
                let entity = self.entity.clone();
                Ok(match reason {
                    // The button may still be held.
                    ReleaseReason::KeepAliveTimeout | ReleaseReason::Replaced => {
                        Command::Interrupted(entity)
                    }
                    _ => Command::Release(entity),
                })
            }
            RemoteCommand::Stop { command, .. } => {
                debug!(tv = %self.id, command = ?command, "stop");
                Ok(Command::Release(self.entity.clone()))
            }
            other => Err(CommandError::NotImplemented(other.name().to_owned()).into()),
        }
    }
}

/// Why there is no command for the device task.
struct NotPlanned {
    error: CommandError,
    /// The same shell command was refused just before: it is told in the log at debug only.
    again: bool,
}

impl From<CommandError> for NotPlanned {
    fn from(error: CommandError) -> Self {
        Self {
            error,
            again: false,
        }
    }
}

/// The shell commands of the user among the names of a command.
fn shell_commands<'a>(
    config: &'a EntityConfig,
    names: &'a [String],
) -> impl Iterator<Item = &'a str> {
    let text = |name: &'a String| shell::of_name(&config.profile, name);
    names.iter().filter_map(text)
}

/// The name of a release reason for the log.
fn reason_name(reason: ReleaseReason) -> &'static str {
    match reason {
        ReleaseReason::Released => "released",
        ReleaseReason::KeepAliveTimeout => "keep-alive timeout",
        ReleaseReason::RemoteGone => "Remote gone",
        ReleaseReason::Replaced => "replaced",
        ReleaseReason::Removed => "removed",
        ReleaseReason::Shutdown => "shutdown",
        _ => "other",
    }
}

/// Logs a planned run (design D14).
fn log_planned(
    tv: &str,
    names: &[String],
    repeat: u32,
    delay: Option<Duration>,
    hold: Duration,
    steps: &[Step],
) {
    let presses = steps
        .iter()
        .filter(|step| matches!(step, Step::Send(_)))
        .count();
    debug!(tv = %tv, commands = ?names, repeat, ?delay, ?hold, presses, "a remote command is planned");
}

impl CommandHandler<Remote> for RemoteHandler {
    async fn command(
        &self,
        _: &EntityHandle<Remote>,
        command: RemoteCommand,
    ) -> Result<(), CommandError> {
        let name = command.name();
        let result = match self.planned(command) {
            Ok(command) => shell::send(&self.id, &self.commands, command)
                .await
                .map_err(CommandError::from),
            Err(refused) if refused.again => {
                let status = refused.error.status();
                debug!(tv = %self.id, command = name, status, "remote command");
                return Err(refused.error);
            }
            Err(refused) => Err(refused.error),
        };
        let status = result.as_ref().map_or_else(CommandError::status, |()| 200);
        info!(tv = %self.id, command = name, status, "remote command");
        result
    }
}

#[cfg(test)]
mod tests {
    use androidtv_remote::ErrorKind;
    use androidtv_remote::keycode::Direction;
    use serde_json::{Value, json};
    use ucr_integration::Integration;

    use super::*;
    use crate::apps::Apps;
    use crate::device::commands::{self, CommandError as DeviceError, Run};
    use crate::entities::plan::LONG_PRESS_DEFAULT;
    use crate::profiles::{Profile, parse};
    use crate::store::Options;

    const TV: &str = "0123456789ab";

    /// Every profile in `config/profiles/`.
    fn shipped_profiles() -> Vec<Profile> {
        let dir = format!("{}/../../config/profiles", env!("CARGO_MANIFEST_DIR"));
        let mut files: Vec<_> = std::fs::read_dir(&dir)
            .expect("the profiles")
            .map(|entry| entry.expect("an entry").path())
            .filter(|path| path.extension().is_some_and(|ext| ext == "json"))
            .collect();
        files.sort();
        files
            .iter()
            .map(|path| {
                let name = path.file_name().expect("a name").to_string_lossy();
                let bytes = std::fs::read(path).expect("a profile");
                parse(&name, &bytes).expect("a profile").profile
            })
            .collect()
    }

    fn shipped(file: &str) -> Profile {
        shipped_profiles()
            .into_iter()
            .find(|profile| profile.name() == file)
            .expect("a shipped profile")
    }

    fn config(profile: Profile) -> EntityConfig {
        EntityConfig {
            name: "Living room".to_owned(),
            profile: Arc::new(profile),
            options: Options::default(),
            long_press: LONG_PRESS_DEFAULT,
            adb: false,
        }
    }

    fn defined(profile: Profile) -> Value {
        definition(TV, Text::en("Living room Remote"), &config(profile)).definition()
    }

    fn handler(profile: Profile) -> (RemoteHandler, commands::CommandQueues) {
        let (commands, queues) = commands::channel();
        let (_, config) = watch::channel(Arc::new(config(profile)));
        let (_, state) = watch::channel(PlayerState::new(Apps::built_in().source_list()));
        let handler = RemoteHandler {
            id: TV.to_owned(),
            entity: EntityId(entity_id(TV)),
            commands,
            config,
            state,
            refused: LastRefused::default(),
        };
        (handler, queues)
    }

    /// Sends `command` through the handler; the task answers `answer`, and the test gets what
    /// reached the queue.
    async fn command(
        command: RemoteCommand,
        answer: Result<(), DeviceError>,
    ) -> (Result<(), CommandError>, Vec<Command>) {
        let (handler, queues) = handler(shipped("NVIDIA_SHIELD.json"));
        let mut rx = queues.open();
        let task = tokio::spawn(async move {
            let mut received = Vec::new();
            while let Some(queued) = rx.recv().await {
                received.push(queued.command.clone());
                let _ = queued.reply.send(answer);
            }
            received
        });
        let (entity, _) = EntityHandle::for_test(&entity_id(TV));
        let result = handler.command(&entity, command).await;
        drop(handler);
        drop(queues);
        (result, task.await.expect("the queue"))
    }

    fn parsed(cmd_id: &str, params: Value) -> RemoteCommand {
        use ucr_integration::entity::EntityKind;
        Remote::parse_command(cmd_id, params.as_object().cloned().unwrap_or_default())
            .expect("a command")
    }

    #[tokio::test]
    async fn the_sdk_accepts_the_entity_of_every_shipped_profile_and_the_built_in_default() {
        let integration = Integration::builder(crate::metadata().expect("metadata"))
            .listen(([127, 0, 0, 1], 0))
            .mdns(false)
            .bind()
            .await
            .expect("bind");
        let handle = integration.handle();
        tokio::spawn(integration.run_until(std::future::pending::<()>()));
        let device = handle.add_device("tv").await.expect("a device");
        let mut profiles = shipped_profiles();
        assert!(profiles.len() >= 6, "{}", profiles.len());
        profiles.push(Profile::built_in_default());
        for (n, profile) in profiles.into_iter().enumerate() {
            let name = profile.name().to_owned();
            let entity = definition(
                &format!("tv{n}"),
                Text::en("TV Remote"),
                &config(profile.clone()),
            );
            let (handler, _queues) = handler(profile);
            let added = device.add_entity(entity, handler).await;
            assert!(added.is_ok(), "{name}: {added:?}");
        }
    }

    #[test]
    fn the_definition_has_the_identifier_name_features_and_press_and_hold() {
        let defined = defined(Profile::built_in_default());
        assert_eq!(defined["entity_id"], "remote.0123456789ab");
        assert_eq!(defined["entity_type"], "remote");
        assert_eq!(defined["name"]["en"], "Living room Remote");
        assert_eq!(
            defined["features"],
            json!(["send_cmd", "on_off", "toggle", "stop_send"])
        );
    }

    #[test]
    fn the_simple_commands_are_the_built_in_names_the_long_presses_and_the_profile() {
        let shield = defined(shipped("NVIDIA_SHIELD.json"));
        let simple = shield["options"]["simple_commands"]
            .as_array()
            .expect("simple commands");
        for name in [
            "CURSOR_UP",
            "PLAY_PAUSE",
            "VOLUME_UP",
            "DIGIT_5",
            "CURSOR_ENTER_LONG",
            "HOME_LONG",
            "BACK_LONG",
            "APPS",
            "APP_SWITCHER",
        ] {
            assert!(simple.contains(&json!(name)), "{name}");
        }
        for name in ["ON", "OFF", "TOGGLE", "on"] {
            assert!(!simple.contains(&json!(name)), "{name}");
        }
        let default = simple_commands_of(&shipped("default.json"));
        assert!(default.contains(&"HOME_LONG".to_owned()));
        assert!(default.contains(&"KEYCODE_A".to_owned()));
        assert_eq!(
            default.iter().filter(|name| *name == "HOME_LONG").count(),
            1,
            "no duplicates"
        );
    }

    fn simple_commands_of(profile: &Profile) -> Vec<String> {
        ui::simple_commands(profile, false)
    }

    /// Requirement "An ADB command of a profile needs ADB" of `command-mapping`.
    #[test]
    fn a_command_over_adb_is_offered_only_with_adb() {
        let json = br#"{"manufacturer": "Acme", "simple_commands": ["APPS", "AUDIO_TV"],
            "command_map": {"AUDIO_TV": {"adb": "settings put global example 0"},
                "MENU": {"adb": "input keyevent 82"}}}"#;
        let profile = parse("acme.json", json).expect("a profile").profile;
        let with = ui::simple_commands(&profile, true);
        let without = ui::simple_commands(&profile, false);
        for name in ["APPS", "AUDIO_TV", "MENU"] {
            assert!(with.contains(&name.to_owned()), "{name}");
        }
        assert!(without.contains(&"APPS".to_owned()));
        for name in ["AUDIO_TV", "MENU"] {
            assert!(!without.contains(&name.to_owned()), "{name}");
        }
    }

    #[test]
    fn the_button_mapping_proposes_the_long_presses_and_toggle() {
        let defined = defined(Profile::built_in_default());
        let mapping = defined["options"]["button_mapping"]
            .as_array()
            .expect("a mapping");
        let button = |name: &str| {
            mapping
                .iter()
                .find(|button| button["button"] == name)
                .cloned()
                .unwrap_or(Value::Null)
        };
        assert_eq!(button("HOME")["short_press"]["cmd_id"], "HOME");
        assert_eq!(button("HOME")["long_press"]["cmd_id"], "HOME_LONG");
        assert_eq!(
            button("DPAD_MIDDLE")["short_press"]["cmd_id"],
            "CURSOR_ENTER"
        );
        assert_eq!(
            button("DPAD_MIDDLE")["long_press"]["cmd_id"],
            "CURSOR_ENTER_LONG"
        );
        assert_eq!(button("PREV")["long_press"]["cmd_id"], "REWIND");
        assert_eq!(button("NEXT")["long_press"]["cmd_id"], "FAST_FORWARD");
        assert_eq!(button("MENU")["short_press"]["cmd_id"], "CONTEXT_MENU");
        assert_eq!(button("POWER")["short_press"]["cmd_id"], "remote.toggle");
        assert_eq!(button("VOICE"), Value::Null, "voice is not mapped");
        assert_eq!(mapping.len(), 23);
    }

    #[test]
    fn the_pages_have_no_word() {
        let defined = defined(shipped("NVIDIA_SHIELD.json"));
        let pages = defined["options"]["user_interface"]["pages"]
            .as_array()
            .expect("pages");
        assert_eq!(pages.len(), 2);
        let mut commands = Vec::new();
        for page in pages {
            for item in page["items"].as_array().expect("items") {
                match item["type"].as_str() {
                    Some("icon") => {
                        assert!(item["icon"].as_str().is_some_and(|i| i.starts_with("uc:")));
                    }
                    Some("text") => {
                        let text = item["text"].as_str().expect("a text");
                        assert!(text.chars().all(|c| c.is_ascii_digit()), "{text}");
                    }
                    other => panic!("an item of type {other:?}"),
                }
                commands.push(
                    item["command"]["cmd_id"]
                        .as_str()
                        .expect("a command")
                        .to_owned(),
                );
            }
        }
        for name in ["SETTINGS", "SEARCH", "INFO", "DIGIT_0", "DIGIT_7"] {
            assert!(commands.contains(&name.to_owned()), "{name}");
        }
        // The digits as a phone keypad: 7 at the start of the third row, 0 in the middle below.
        let numbers = &pages[1]["items"];
        let at = |cmd: &str| {
            numbers
                .as_array()
                .expect("items")
                .iter()
                .find(|item| item["command"]["cmd_id"] == cmd)
                .map(|item| (item["location"]["x"].clone(), item["location"]["y"].clone()))
        };
        assert_eq!(at("DIGIT_7"), Some((json!(0), json!(2))));
        assert_eq!(at("DIGIT_0"), Some((json!(1), json!(3))));
    }

    #[tokio::test]
    async fn each_error_of_the_task_has_its_status() {
        for (error, status) in [
            (DeviceError::NotConnected, 503),
            (DeviceError::Busy, 503),
            (DeviceError::Stopped, 503),
            (DeviceError::NeedsPairing, 409),
            (DeviceError::Failed(ErrorKind::InvalidRequest), 400),
        ] {
            let send = parsed("send_cmd", json!({ "command": "CURSOR_UP" }));
            let (result, _) = command(send, Err(error)).await;
            assert_eq!(result.expect_err("an error").status(), status, "{error:?}");
        }
    }

    #[tokio::test]
    async fn a_refused_command_is_a_bad_request_and_nothing_is_sent() {
        for (cmd_id, params) in [
            ("send_cmd", json!({ "command": "MAKE_COFFEE" })),
            (
                "send_cmd_sequence",
                json!({ "sequence": ["HOME", "MAKE_COFFEE"] }),
            ),
            (
                "send_cmd",
                json!({ "command": "VOLUME_DOWN", "repeat": 50 }),
            ),
        ] {
            let (result, sent) = command(parsed(cmd_id, params.clone()), Ok(())).await;
            assert_eq!(result.expect_err("refused").status(), 400, "{params}");
            assert!(sent.is_empty());
        }
    }

    #[test]
    fn with_google_cast_volume_the_volume_keys_go_through_google_cast() {
        use crate::device::commands::{Step, VolumeChange};

        let (mut handler, _queues) = handler(shipped("NVIDIA_SHIELD.json"));
        let mut cast = config(shipped("NVIDIA_SHIELD.json"));
        cast.options.cast_volume = true;
        let step = cast.options.volume_step();
        let (_, config) = watch::channel(Arc::new(cast));
        handler.config = config;
        let send = parsed("send_cmd", json!({ "command": "VOLUME_DOWN" }));
        let Ok(Command::Run(run)) = handler.planned(send) else {
            panic!("a run");
        };
        assert!(
            matches!(
                run.steps(),
                [Step::Send(Command::Volume { change: VolumeChange::Down(down), .. })] if *down == step
            ),
            "{:?}",
            run.steps()
        );
    }

    #[tokio::test]
    async fn a_send_is_one_planned_run() {
        let send = parsed(
            "send_cmd",
            json!({ "command": "VOLUME_DOWN", "repeat": 3, "delay": 100 }),
        );
        let (result, sent) = command(send, Ok(())).await;
        assert_eq!(result, Ok(()));
        let [Command::Run(run)] = &sent[..] else {
            panic!("{sent:?}");
        };
        assert_eq!(run.steps().len(), 5);
        assert_eq!(run.entity(), Some(&EntityId(entity_id(TV))));
    }

    #[tokio::test]
    async fn power_is_the_media_player_power() {
        let (result, sent) = command(RemoteCommand::Toggle, Ok(())).await;
        assert_eq!(result, Ok(()));
        let power = Step::Send(Command::Key {
            key: "POWER".parse().expect("a key"),
            direction: Direction::Short,
        });
        assert_eq!(
            sent,
            [Command::Run(
                Run::new(vec![power]).of(EntityId(entity_id(TV)))
            )]
        );
        // Off while the TV has not reported that it is on: nothing to send but the check.
        let (result, sent) = command(RemoteCommand::Off, Ok(())).await;
        assert_eq!(result, Ok(()));
        let [Command::Run(run)] = &sent[..] else {
            panic!("{sent:?}");
        };
        assert_eq!(run.steps(), [Step::Check]);
    }

    #[tokio::test]
    async fn a_held_key_is_a_hold_and_anything_else_a_run() {
        use ucr_integration::entity::EntityKind;
        let held = |name: &str| Remote::held(name.to_owned(), None).expect("a hold");
        let (result, sent) = command(held("CURSOR_ENTER"), Ok(())).await;
        assert_eq!(result, Ok(()));
        let start = Step::Send(Command::Key {
            key: "DPAD_CENTER".parse().expect("a key"),
            direction: Direction::StartLong,
        });
        assert_eq!(
            sent,
            [Command::Hold(
                Run::new(vec![start]).of(EntityId(entity_id(TV)))
            )]
        );
        let (_, sent) = command(held("APPS"), Ok(())).await;
        assert!(matches!(&sent[..], [Command::Run(_)]), "{sent:?}");
        let (result, sent) = command(held("MAKE_COFFEE"), Ok(())).await;
        assert_eq!(result.expect_err("refused").status(), 400);
        assert!(sent.is_empty());
    }

    #[tokio::test]
    async fn every_release_and_a_stop_end_the_entity_hold() {
        use ucr_integration::entity::EntityKind;
        let release = Command::Release(EntityId(entity_id(TV)));
        // The button may still be held.
        let interrupted = Command::Interrupted(EntityId(entity_id(TV)));
        for (reason, expected) in [
            (ReleaseReason::Released, &release),
            (ReleaseReason::KeepAliveTimeout, &interrupted),
            (ReleaseReason::RemoteGone, &release),
            (ReleaseReason::Replaced, &interrupted),
            (ReleaseReason::Removed, &release),
            (ReleaseReason::Shutdown, &release),
        ] {
            let released =
                Remote::held("CURSOR_ENTER".to_owned(), Some(reason)).expect("a release");
            let (result, sent) = command(released, Ok(())).await;
            assert_eq!(result, Ok(()), "{reason:?}");
            assert_eq!(sent, std::slice::from_ref(expected), "{reason:?}");
        }
        let (result, sent) = command(parsed("stop_send", json!({})), Ok(())).await;
        assert_eq!(result, Ok(()));
        assert_eq!(sent, [release]);
    }

    #[test]
    fn the_state_follows_the_media_player_and_changes_only_with_it() {
        assert_eq!(remote_state(State::Unknown), RemoteState::Unknown);
        assert_eq!(remote_state(State::Off), RemoteState::Off);
        for on in [
            State::On,
            State::Standby,
            State::Playing,
            State::Paused,
            State::Buffering,
        ] {
            assert_eq!(remote_state(on), RemoteState::On, "{on:?}");
        }
        let mut follower = Follower::new(State::Unknown);
        assert_eq!(follower.next(State::Unknown), None);
        assert_eq!(follower.next(State::Playing), Some(RemoteState::On));
        // The screensaver: still on, nothing sent.
        assert_eq!(follower.next(State::Standby), None);
        assert_eq!(follower.next(State::On), None);
        assert_eq!(follower.next(State::Off), Some(RemoteState::Off));
        assert_eq!(follower.next(State::Off), None);
        assert_eq!(follower.next(State::Unknown), Some(RemoteState::Unknown));
    }
}
