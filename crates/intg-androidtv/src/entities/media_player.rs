//! The media-player entity of a TV (`media-player-entity`; design D2, D8, D10 of the change
//! media-player): its definition, its command handler, and the view of the TV's reports with the
//! updater that brings them to the SDK.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use std::sync::Arc;
use std::time::Duration;

use tokio::sync::watch;
use tokio::task::JoinHandle;
use tracing::{debug, info};
use ucr_integration::entity::{
    CommandError, CommandHandler, Entity, EntityHandle, MediaPlayer, MediaPlayerCommand,
    MediaPlayerDeviceClass, MediaPlayerFeature,
};

use super::plan::{plan, select_source};
use super::resolve::resolve;
use super::state::PlayerState;
use crate::apps::Apps;
use crate::device::commands::{Command, DeviceCommands};
use crate::device::machine::{Report, TvInfo};
use crate::device::view::TvView;
use crate::profiles::Profile;
use crate::store::Options;

/// The features the option "Google Cast media information" adds (`media-player-entity`).
pub const CAST_FEATURES: [MediaPlayerFeature; 7] = [
    MediaPlayerFeature::MediaAlbum,
    MediaPlayerFeature::MediaArtist,
    MediaPlayerFeature::MediaImageUrl,
    MediaPlayerFeature::MediaPosition,
    MediaPlayerFeature::MediaDuration,
    MediaPlayerFeature::MediaType,
    MediaPlayerFeature::Seek,
];

/// What the entities of a TV are made of, from its record and its profile. The handler reads the
/// current one at each command.
#[derive(Debug, Clone, PartialEq)]
pub struct EntityConfig {
    /// The TV's name.
    pub name: String,
    /// The profile selected for the TV.
    pub profile: Arc<Profile>,
    /// The TV's options.
    pub options: Options,
    /// How long a `LONG` action holds its key: the TV's long-press duration.
    pub long_press: Duration,
}

/// The features of the entity: the profile's, the seven of "Google Cast media information" when
/// that option is on, and `volume` exactly when "Google Cast volume" is on; computed per TV,
/// never by changing the profile (D-MP-1, D-PV-4).
#[must_use]
pub fn features(profile: &Profile, options: &Options) -> Vec<MediaPlayerFeature> {
    let mut features: Vec<MediaPlayerFeature> = profile.features().to_vec();
    if options.cast_media_info {
        for feature in CAST_FEATURES {
            if !features.contains(&feature) {
                features.push(feature);
            }
        }
    }
    features.retain(|feature| *feature != MediaPlayerFeature::Volume);
    if options.cast_volume {
        features.push(MediaPlayerFeature::Volume);
    }
    features
}

/// The definition of the media-player entity of the TV `id`: identifier without a prefix, the
/// TV's name, device class `tv`, the features, and the profile's simple commands if it has any.
#[must_use]
pub fn definition(id: &str, config: &EntityConfig) -> Entity<MediaPlayer> {
    let entity = MediaPlayer::entity(id, config.name.clone())
        .with_device_class(MediaPlayerDeviceClass::Tv)
        .with_features(features(&config.profile, &config.options));
    let simple = config.profile.simple_commands();
    if simple.is_empty() {
        entity
    } else {
        entity.with_simple_commands(simple.iter().cloned())
    }
}

/// The command handler of the media-player entity of one TV. It plans and hands over; the run,
/// its waits and its answer are the device task's (ADR 0009 item 5).
pub struct MediaPlayerHandler {
    /// The TV's identifier, for the log.
    pub(crate) id: String,
    pub(crate) commands: DeviceCommands,
    pub(crate) config: watch::Receiver<Arc<EntityConfig>>,
    pub(crate) state: watch::Receiver<PlayerState>,
    pub(crate) apps: Arc<Apps>,
}

impl MediaPlayerHandler {
    /// The run of a command, or why there is none.
    fn run(&self, command: MediaPlayerCommand) -> Result<Command, CommandError> {
        let name = command.name();
        let run = match command {
            MediaPlayerCommand::SelectSource(source) => select_source(self.apps.select(&source)),
            // M6b routes them through Google Cast.
            MediaPlayerCommand::Volume(_) | MediaPlayerCommand::Seek { .. } => {
                return Err(CommandError::ServiceUnavailable(format!(
                    "{name} needs a Google Cast connection"
                )));
            }
            _ => {
                let config = self.config.borrow().clone();
                let resolved = resolve(&config.profile, &name)
                    .ok_or_else(|| CommandError::BadRequest(format!("unknown command {name}")))?;
                let state = self.state.borrow().clone();
                let run = plan(resolved, &state, config.long_press);
                debug!(tv = %self.id, command = ?name, steps = ?run.steps(), "planned");
                run
            }
        };
        Ok(Command::Run(run))
    }
}

impl CommandHandler<MediaPlayer> for MediaPlayerHandler {
    async fn command(
        &self,
        _: &EntityHandle<MediaPlayer>,
        command: MediaPlayerCommand,
    ) -> Result<(), CommandError> {
        let name = command.name();
        let result = match self.run(command) {
            Ok(run) => self.commands.send(run).await.map_err(CommandError::from),
            Err(refused) => Err(refused),
        };
        let status = result.as_ref().map_or_else(CommandError::status, |()| 200);
        info!(tv = %self.id, command = ?name, status, "media player command");
        result
    }
}

/// The view of the TV's reports for its media player: the reducer, and the snapshot it publishes.
/// Synchronous and without I/O, as the device task asks.
pub struct MediaPlayerView {
    pub(crate) id: String,
    pub(crate) state: PlayerState,
    pub(crate) published: watch::Sender<PlayerState>,
    pub(crate) apps: Arc<Apps>,
}

impl TvView for MediaPlayerView {
    fn connected(&mut self, _: &TvInfo) {}

    fn report(&mut self, report: &Report) {
        self.state.report(report, &self.apps);
        debug!(tv = %self.id, ?report, state = ?self.state.state, "a report is applied");
        self.published.send_replace(self.state.clone());
    }

    // The last known state stays (`connection-lifecycle`); the SDK shows the device's link.
    fn ended(&mut self) {}

    fn released(&mut self) {}
}

/// Starts the updater of the entity: each new snapshot becomes an update of the SDK, in order and
/// coalesced. It ends when the snapshot's sender is dropped or the SDK stops.
pub fn updater(
    id: String,
    entity: EntityHandle<MediaPlayer>,
    mut state: watch::Receiver<PlayerState>,
) -> JoinHandle<()> {
    tokio::spawn(async move {
        while state.changed().await.is_ok() {
            let update = state.borrow_and_update().update();
            if entity.update(update).await.is_err() {
                debug!(tv = %id, "the SDK has stopped: the updater ends");
                return;
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use androidtv_remote::ErrorKind;
    use androidtv_remote::keycode::Direction;
    use ucr_integration::Integration;

    use super::*;
    use crate::device::commands::{self, CommandError as DeviceError, Run, Step};
    use crate::entities::plan::LONG_PRESS_DEFAULT;
    use crate::profiles::parse;

    fn shipped(file: &str) -> Profile {
        let path = format!(
            "{}/../../config/profiles/{file}",
            env!("CARGO_MANIFEST_DIR")
        );
        let bytes = std::fs::read(&path).expect("a shipped profile");
        parse(file, &bytes).expect("a profile").profile
    }

    const SHIPPED: [&str; 6] = [
        "default.json",
        "DUNE HD HOMATICS.json",
        "Google_Chromecast.json",
        "NVIDIA_SHIELD.json",
        "onn_Streaming_Device.json",
        "TPV.json",
    ];

    fn options(cast_media_info: bool, cast_volume: bool) -> Options {
        let mut options = Options::default();
        options.cast_media_info = cast_media_info;
        options.cast_volume = cast_volume;
        options
    }

    fn config(profile: Profile, options: Options) -> EntityConfig {
        EntityConfig {
            name: "Living room".to_owned(),
            profile: Arc::new(profile),
            options,
            long_press: LONG_PRESS_DEFAULT,
        }
    }

    fn names(features: &[MediaPlayerFeature]) -> Vec<String> {
        let entity = MediaPlayer::entity("x", "x").with_features(features.iter().copied());
        serde_json::from_value(entity.definition()["features"].clone()).expect("names")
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
        let mut profiles: Vec<Profile> = SHIPPED.iter().map(|file| shipped(file)).collect();
        profiles.push(Profile::built_in_default());
        let all_options = options(true, true);
        for (n, profile) in profiles.into_iter().enumerate() {
            for (m, options) in [Options::default(), all_options].into_iter().enumerate() {
                let entity = definition(&format!("tv{n}{m}"), &config(profile.clone(), options));
                let (commands, _queues) = commands::channel();
                let (_, config_rx) = watch::channel(Arc::new(config(profile.clone(), options)));
                let (_, state) = watch::channel(PlayerState::new(Vec::<String>::new()));
                let handler = MediaPlayerHandler {
                    id: "tv".to_owned(),
                    commands,
                    config: config_rx,
                    state,
                    apps: Arc::new(Apps::built_in()),
                };
                let added = device.add_entity(entity, handler).await;
                assert!(added.is_ok(), "{}: {added:?}", profile.name());
            }
        }
    }

    #[test]
    fn the_definition_has_the_identifier_name_class_and_simple_commands() {
        let defined = definition(
            "0123456789ab",
            &config(shipped("NVIDIA_SHIELD.json"), Options::default()),
        )
        .definition();
        assert_eq!(defined["entity_id"], "0123456789ab");
        assert_eq!(defined["entity_type"], "media_player");
        assert_eq!(defined["device_class"], "tv");
        assert_eq!(defined["name"]["en"], "Living room");
        assert_eq!(
            defined["options"]["simple_commands"],
            serde_json::json!(["APPS", "APP_SWITCHER"])
        );
        // No simple commands: no option.
        let onn = definition(
            "x",
            &config(shipped("onn_Streaming_Device.json"), Options::default()),
        )
        .definition();
        assert!(onn["options"].get("simple_commands").is_none(), "{onn}");
    }

    #[test]
    fn the_google_cast_options_add_features_per_tv() {
        let chromecast = shipped("Google_Chromecast.json");
        let plain = features(&chromecast, &Options::default());
        assert_eq!(names(&plain), names(chromecast.features()));
        let cast = options(true, false);
        let with_cast = features(&chromecast, &cast);
        for feature in CAST_FEATURES {
            assert!(with_cast.contains(&feature), "{feature:?}");
            assert_eq!(
                with_cast.iter().filter(|f| **f == feature).count(),
                1,
                "no duplicates"
            );
        }
        // Two TVs with one profile, the option for one only (D-MP-1).
        assert!(!plain.contains(&MediaPlayerFeature::Seek));
        assert!(!chromecast.features().contains(&MediaPlayerFeature::Seek));
    }

    #[test]
    fn volume_is_a_feature_exactly_with_google_cast_volume() {
        let default = Profile::built_in_default();
        assert!(default.features().contains(&MediaPlayerFeature::Volume));
        assert!(!features(&default, &Options::default()).contains(&MediaPlayerFeature::Volume));
        let volume = options(false, true);
        assert!(features(&default, &volume).contains(&MediaPlayerFeature::Volume));
        let shield = shipped("NVIDIA_SHIELD.json");
        assert!(features(&shield, &volume).contains(&MediaPlayerFeature::Volume));
        // The volume keys follow the profile.
        assert!(features(&shield, &Options::default()).contains(&MediaPlayerFeature::VolumeUpDown));
    }

    /// A handler on a queue the test answers.
    fn handler(
        profile: Profile,
        power: Option<bool>,
    ) -> (MediaPlayerHandler, commands::CommandQueues) {
        let (commands, queues) = commands::channel();
        let (_, config) = watch::channel(Arc::new(config(profile, Options::default())));
        let apps = Apps::built_in();
        let mut state = PlayerState::new(apps.source_list());
        if let Some(power) = power {
            let report = Report {
                power: Some(power),
                ..Report::default()
            };
            state.report(&report, &apps);
        }
        let (_, state) = watch::channel(state);
        let handler = MediaPlayerHandler {
            id: "tv".to_owned(),
            commands,
            config,
            state,
            apps: Arc::new(apps),
        };
        (handler, queues)
    }

    /// Sends `command` through the handler; the task answers `answer` and the test gets what
    /// reached the queue.
    async fn command(
        profile: Profile,
        command: MediaPlayerCommand,
        answer: Result<(), DeviceError>,
    ) -> (Result<(), CommandError>, Vec<Command>) {
        let (handler, queues) = handler(profile, Some(true));
        let mut rx = queues.open();
        let task = tokio::spawn(async move {
            let mut received = Vec::new();
            while let Some(queued) = rx.recv().await {
                received.push(queued.command.clone());
                let _ = queued.reply.send(answer);
            }
            received
        });
        let (entity, _) = EntityHandle::for_test("tv");
        let result = handler.command(&entity, command).await;
        drop(handler);
        drop(queues);
        (result, task.await.expect("the queue"))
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
            let (result, _) = command(
                Profile::built_in_default(),
                MediaPlayerCommand::CursorUp,
                Err(error),
            )
            .await;
            assert_eq!(result.expect_err("an error").status(), status, "{error:?}");
        }
    }

    #[tokio::test]
    async fn a_key_is_a_run_of_its_planned_steps() {
        let (result, sent) = command(
            shipped("Google_Chromecast.json"),
            MediaPlayerCommand::ContextMenu,
            Ok(()),
        )
        .await;
        assert_eq!(result, Ok(()));
        let center = |direction| {
            Step::Send(Command::Key {
                key: "DPAD_CENTER".parse().expect("a key"),
                direction,
            })
        };
        assert_eq!(
            sent,
            [Command::Run(Run::new(vec![
                center(Direction::StartLong),
                Step::Wait(LONG_PRESS_DEFAULT),
                center(Direction::EndLong)
            ]))]
        );
    }

    #[tokio::test]
    async fn volume_and_seek_need_google_cast() {
        let seek = MediaPlayerCommand::from_name(
            "seek",
            serde_json::json!({"media_position": 10})
                .as_object()
                .cloned()
                .unwrap_or_default(),
        )
        .expect("a seek");
        for cmd in [MediaPlayerCommand::Volume(30), seek] {
            let (result, sent) = command(Profile::built_in_default(), cmd, Ok(())).await;
            assert_eq!(result.expect_err("refused").status(), 503);
            assert!(sent.is_empty());
        }
    }

    #[tokio::test]
    async fn an_unknown_command_is_a_bad_request_and_nothing_is_sent() {
        for cmd in [
            MediaPlayerCommand::Simple("make_coffee".to_owned()),
            MediaPlayerCommand::Mute,
            MediaPlayerCommand::Shuffle(true),
        ] {
            let (result, sent) = command(Profile::built_in_default(), cmd, Ok(())).await;
            assert_eq!(result.expect_err("refused").status(), 400);
            assert!(sent.is_empty());
        }
    }

    #[tokio::test]
    async fn on_while_on_is_a_check() {
        let (result, sent) =
            command(Profile::built_in_default(), MediaPlayerCommand::On, Ok(())).await;
        assert_eq!(result, Ok(()));
        assert_eq!(sent, [Command::Run(Run::new(vec![Step::Check]))]);
    }

    #[tokio::test]
    async fn a_source_is_its_link() {
        let (result, sent) = command(
            Profile::built_in_default(),
            MediaPlayerCommand::SelectSource("Netflix".to_owned()),
            Ok(()),
        )
        .await;
        assert_eq!(result, Ok(()));
        assert_eq!(
            sent,
            [Command::Run(Run::new(vec![Step::Send(
                Command::LaunchApp("netflix://".to_owned())
            )]))]
        );
    }

    #[tokio::test]
    async fn the_view_publishes_each_report_and_keeps_the_state_through_the_connection() {
        let apps = Arc::new(Apps::built_in());
        let initial = PlayerState::new(apps.source_list());
        let (published, mut snapshot) = watch::channel(initial.clone());
        let mut view = MediaPlayerView {
            id: "tv".to_owned(),
            state: initial,
            published,
            apps,
        };
        view.connected(&TvInfo::default());
        view.report(&Report {
            power: Some(true),
            app: Some("com.netflix.ninja".to_owned()),
            volume: None,
        });
        assert!(snapshot.has_changed().expect("open"));
        let state = snapshot.borrow_and_update().clone();
        assert_eq!(state.source.as_deref(), Some("Netflix"));
        view.ended();
        view.released();
        assert!(!snapshot.has_changed().expect("open"));
    }
}
