//! The entities of a TV (design D11 of the change media-player): the hooks of the registry that
//! add, redefine and remove them, and what each TV's entities share with its device task.
//!
//! A TV has one media-player entity ([`media_player`]), one remote entity ([`remote`]) and, when it
//! is stored as supporting voice, one voice-assistant entity ([`voice`]), kept in [`TvEntities`].
//!
//! The entities of a TV follow from its stored record alone (design D5 of the change
//! voice-by-support): the registry adds them from the record before the TV's task connects, so
//! they are offered whether the TV is on or off, and a change of the record adds, redefines or
//! removes them. Each entity of a feature of the TV is offered while the TV is stored as
//! supporting that feature: voice today; a later feature, such as a sensor, follows the same
//! rule.
//!
//! The command resolution ([`resolve`]), the planning of a
//! command into a run ([`plan`]), the reducer of the TV's reports ([`state`]) and what the media
//! player shows of the app in front ([`present`]) are pure and shared by them.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

pub mod cast;
pub mod media_player;
pub mod plan;
pub mod present;
pub mod remote;
pub mod resolve;
pub mod state;
pub mod voice;

use std::sync::Arc;

use tokio::sync::watch;
use tokio::task::JoinHandle;
use tracing::{error, info};
use ucr_integration::artwork::ArtworkStore;
use ucr_integration::entity::{EntityHandle, MediaPlayer, Remote, VoiceAssistant};
use ucr_integration::i18n::{Args, Catalog};
use ucr_integration::{DeviceHandle, Text};

use self::media_player::{
    EntityConfig, MediaPlayerHandler, MediaPlayerView, Pictures, definition, updater,
};
use self::remote::RemoteHandler;
use self::state::PlayerState;
use self::voice::plan::Offered;
use self::voice::{Granted, VoiceSessions};
use crate::adb::shell::LastRefused;
use crate::apps::Apps;
use crate::device::commands::{DeviceCommands, EntityId};
use crate::device::view::DeviceHooks;
use crate::metadata::Lookups;
use crate::profiles::Profiles;
use crate::setup::texts::{self, keys};
use crate::store::Tv;

/// The hooks of the driver: a media-player entity for every TV, with the profiles and the app
/// tables read at start. Read-only and shared by every TV.
#[derive(Debug, Clone)]
pub struct MediaPlayers {
    profiles: Arc<Profiles>,
    apps: Arc<Apps>,
    /// The driver's texts, for the name of the remote entity; `None` if they cannot be read.
    texts: Option<Arc<Catalog>>,
    /// The artwork and the lookup service for the pictures and the found names (the change
    /// app-metadata); `None` without artwork: the entity then shows no picture.
    pictures: Option<Pictures>,
}

impl MediaPlayers {
    /// Hooks with these profiles and app tables.
    #[must_use]
    pub fn new(profiles: Profiles, apps: Apps) -> Self {
        // A unit test reads every catalog document, so that a release cannot carry a broken one.
        let texts = texts::catalog()
            .inspect_err(
                |failed| error!(error = %failed, "the texts cannot be read: English names"),
            )
            .ok()
            .map(Arc::new);
        Self {
            profiles: Arc::new(profiles),
            apps: Arc::new(apps),
            texts,
            pictures: None,
        }
    }

    /// The hooks with the artwork of the driver: each media player shows its picture through it
    /// (design D2 and D8 of the change app-metadata).
    #[must_use]
    pub fn with_artwork(mut self, artwork: ArtworkStore) -> Self {
        let lookups = self.pictures.take().and_then(|p| p.lookups);
        self.pictures = Some(Pictures { artwork, lookups });
        self
    }

    /// The hooks with the lookup service of the driver, for the TVs with the option "app names
    /// and icons from the internet". Needs [`with_artwork`](Self::with_artwork) to show icons.
    #[must_use]
    pub fn with_lookups(mut self, lookups: Lookups) -> Self {
        if let Some(pictures) = &mut self.pictures {
            pictures.lookups = Some(lookups);
        } else {
            error!("app names and icons need the artwork of the driver: they are not shown");
        }
        self
    }

    /// The name of the remote entity of a TV named `name`, in every language of the catalog
    /// (design D1 of the change remote-entity).
    fn remote_name(&self, name: &str) -> Text {
        match &self.texts {
            Some(texts) => texts.format(keys::ENTITY_REMOTE, &Args::new().with("name", name)),
            None => Text::en(format!("{name} Remote")),
        }
    }

    /// The name of the voice-assistant entity of a TV named `name`, in every language of the
    /// catalog (D-VA-7).
    fn voice_name(&self, name: &str) -> Text {
        match &self.texts {
            Some(texts) => texts.format(keys::ENTITY_VOICE, &Args::new().with("name", name)),
            None => Text::en(format!("{name} Voice Command")),
        }
    }

    /// The configuration of the entities of `tv`: its profile by its manufacturer and model.
    fn config(&self, tv: &Tv) -> EntityConfig {
        EntityConfig {
            name: tv.name().to_owned(),
            profile: self.profiles.select(tv.manufacturer(), tv.model()),
            options: *tv.options(),
            long_press: long_press(tv),
            adb: tv.adb().is_some(),
        }
    }
}

/// The long-press duration of `tv` (design D15 of the change remote-entity).
fn long_press(tv: &Tv) -> std::time::Duration {
    std::time::Duration::from_millis(u64::from(tv.options().long_press_ms()))
}

/// What the hooks keep for one TV.
pub struct TvEntities {
    id: String,
    /// The media player; `None` if the SDK refused it.
    player: Option<EntityHandle<MediaPlayer>>,
    /// The configuration the handler reads at each command.
    config: watch::Sender<Arc<EntityConfig>>,
    /// The state the view publishes, for the updater, the handler and M3d's remote entity.
    state: watch::Sender<PlayerState>,
    updater: Option<JoinHandle<()>>,
    /// The remote entity; `None` if the SDK refused it.
    remote: Option<EntityHandle<Remote>>,
    remote_updater: Option<JoinHandle<()>>,
    /// The voice-assistant entity, while the TV is stored as supporting voice and the SDK took it.
    voice: Option<Voice>,
    /// The commands of the TV, for a voice entity added later.
    commands: DeviceCommands,
    /// The voice profiles the entity offers, from the stored TV.
    offered: watch::Sender<Offered>,
    /// What the ready connection granted, as the view publishes it (design D6 of the change
    /// voice-assistant).
    granted: watch::Sender<Option<Granted>>,
}

/// The voice-assistant entity of a TV and its updater.
struct Voice {
    entity: EntityHandle<VoiceAssistant>,
    updater: JoinHandle<()>,
}

impl TvEntities {
    /// The state of the TV's media player as the view publishes it.
    #[must_use]
    pub fn state(&self) -> watch::Receiver<PlayerState> {
        self.state.subscribe()
    }

    /// The configuration of the TV's entities.
    #[must_use]
    pub fn config(&self) -> watch::Receiver<Arc<EntityConfig>> {
        self.config.subscribe()
    }
}

impl MediaPlayers {
    /// Adds the remote entity of a TV, with the state of its media player (the change
    /// remote-entity).
    async fn add_remote(
        &self,
        device: &DeviceHandle,
        id: &str,
        config: &watch::Sender<Arc<EntityConfig>>,
        state: &watch::Sender<PlayerState>,
        handler: RemoteHandler,
    ) -> (Option<EntityHandle<Remote>>, Option<JoinHandle<()>>) {
        let config = config.borrow().clone();
        let shown = remote::remote_state(state.borrow().state);
        let entity =
            remote::definition(id, self.remote_name(&config.name), &config).with_attributes(shown);
        match device.add_entity(entity, handler).await {
            Ok(entity) => {
                let updater = remote::updater(id.to_owned(), entity.clone(), state.subscribe());
                (Some(entity), Some(updater))
            }
            Err(failed) => {
                error!(tv = %id, error = %failed, "the remote entity of the TV cannot be added");
                (None, None)
            }
        }
    }

    /// Adds the voice-assistant entity of a TV, with the state of its media player (the change
    /// voice-assistant).
    async fn add_voice(
        &self,
        device: &DeviceHandle,
        entities: &TvEntities,
        tv: &Tv,
    ) -> Option<Voice> {
        let id = &entities.id;
        let shown = voice::voice_state(entities.state.borrow().state);
        let offered = *entities.offered.borrow();
        let entity =
            voice::definition(id, self.voice_name(tv.name()), offered).with_attributes(shown);
        let handler = VoiceSessions {
            id: id.clone(),
            commands: entities.commands.clone(),
            offered: entities.offered.subscribe(),
            connection: entities.granted.subscribe(),
            config: entities.config.subscribe(),
        };
        match device.add_voice_assistant(entity, handler).await {
            Ok(entity) => {
                let updater =
                    voice::updater(id.clone(), entity.clone(), entities.state.subscribe());
                Some(Voice { entity, updater })
            }
            Err(failed) => {
                error!(tv = %id, error = %failed, "the voice entity of the TV cannot be added");
                None
            }
        }
    }

    /// Adds, removes or redefines the voice-assistant entity of a TV after a change of the stored
    /// TV: the voice support (design D5 of the change voice-by-support), the name, or the
    /// push-to-talk support (design D16 of the change voice-assistant).
    async fn follow_voice(
        &self,
        entities: &mut TvEntities,
        device: &DeviceHandle,
        old: &Tv,
        new: &Tv,
    ) {
        let offered = Offered {
            push_to_talk: new.supports_push_to_talk(),
        };
        entities.offered.send_replace(offered);
        if !new.supports_voice() {
            if let Some(voice) = entities.voice.take() {
                voice.updater.abort();
                if let Err(failed) = voice.entity.remove().await {
                    error!(tv = %entities.id, error = %failed, "the voice entity of the TV cannot be removed");
                }
            }
            return;
        }
        let Some(voice) = &entities.voice else {
            entities.voice = self.add_voice(device, entities, new).await;
            return;
        };
        let before = Offered {
            push_to_talk: old.supports_push_to_talk(),
        };
        if offered == before && old.name() == new.name() {
            return;
        }
        if offered != before {
            info!(tv = %entities.id, push_to_talk = offered.push_to_talk, "the voice profiles of the TV change");
        }
        let redefine = voice::definition(&entities.id, self.voice_name(new.name()), offered);
        if let Err(failed) = voice.entity.redefine(redefine).await {
            error!(
                tv = %entities.id,
                error = %failed,
                "the voice entity of the TV cannot be redefined: the old definition stays"
            );
        }
    }

    /// Redefines the remote entity of a TV when its name or its profile changed.
    async fn redefine_remote(
        &self,
        entities: &TvEntities,
        before: &EntityConfig,
        config: &EntityConfig,
        tv: &Tv,
    ) {
        let Some(entity) = &entities.remote else {
            return;
        };
        let defined = |config: &EntityConfig| {
            remote::definition(&entities.id, self.remote_name(&config.name), config)
        };
        let redefine = defined(config);
        if redefine.definition() == defined(before).definition() {
            return;
        }
        if let Err(failed) = entity.redefine(redefine).await {
            error!(
                tv = %tv.id(),
                error = %failed,
                "the remote entity of the TV cannot be redefined: the old definition stays"
            );
        }
    }
}

impl DeviceHooks for MediaPlayers {
    type View = MediaPlayerView;
    type Entities = TvEntities;

    async fn added(&self, device: &DeviceHandle, tv: &Tv, commands: DeviceCommands) -> TvEntities {
        let id = tv.id().to_owned();
        let config = Arc::new(self.config(tv));
        info!(tv = %id, profile = config.profile.name(), "the device profile of the TV");
        let initial = PlayerState::new(self.apps.source_list());
        let entity = definition(&id, &config).with_attributes(initial.update());
        let (config, config_rx) = watch::channel(config);
        let (state, state_rx) = watch::channel(initial);
        let remote_handler = RemoteHandler {
            id: id.clone(),
            entity: EntityId(remote::entity_id(&id)),
            commands: commands.clone(),
            config: config_rx.clone(),
            state: state_rx.clone(),
            refused: LastRefused::default(),
        };
        let handler = MediaPlayerHandler {
            id: id.clone(),
            commands: commands.clone(),
            config: config_rx,
            state: state_rx,
            apps: self.apps.clone(),
        };
        let (player, updater) = match device.add_entity(entity, handler).await {
            Ok(player) => {
                let updater = updater(
                    id.clone(),
                    player.clone(),
                    state.subscribe(),
                    config.subscribe(),
                    self.pictures.clone(),
                );
                (Some(player), Some(updater))
            }
            Err(failed) => {
                error!(tv = %id, error = %failed, "the media player of the TV cannot be added");
                (None, None)
            }
        };
        let (remote, remote_updater) = self
            .add_remote(device, &id, &config, &state, remote_handler)
            .await;
        let offered = Offered {
            push_to_talk: tv.supports_push_to_talk(),
        };
        let mut entities = TvEntities {
            id,
            player,
            config,
            state,
            updater,
            remote,
            remote_updater,
            voice: None,
            commands,
            offered: watch::channel(offered).0,
            granted: watch::channel(None).0,
        };
        if tv.supports_voice() {
            entities.voice = self.add_voice(device, &entities, tv).await;
        }
        entities
    }

    async fn updated(&self, entities: &mut TvEntities, device: &DeviceHandle, old: &Tv, new: &Tv) {
        let changed = new.changed(old);
        if !changed.entities && !changed.device_info {
            return;
        }
        self.follow_voice(entities, device, old, new).await;
        let config = Arc::new(self.config(new));
        let before = entities.config.borrow().clone();
        if config.profile.name() != before.profile.name() {
            info!(tv = %entities.id, profile = config.profile.name(), "the device profile of the TV");
        }
        let redefine = definition(&entities.id, &config);
        let changed = redefine.definition() != definition(&entities.id, &before).definition();
        self.redefine_remote(entities, &before, &config, new).await;
        entities.config.send_replace(config);
        if !changed {
            return;
        }
        if let Some(player) = &entities.player
            && let Err(failed) = player.redefine(redefine).await
        {
            error!(
                tv = %entities.id,
                error = %failed,
                "the media player of the TV cannot be redefined: the old definition stays"
            );
        }
    }

    async fn removed(&self, entities: TvEntities, _: &DeviceHandle, _: &Tv) {
        if let Some(updater) = entities.updater {
            updater.abort();
        }
        if let Some(updater) = entities.remote_updater {
            updater.abort();
        }
        if let Some(voice) = entities.voice {
            voice.updater.abort();
        }
    }

    fn view(&self, entities: &TvEntities) -> MediaPlayerView {
        let mut state = entities.state.borrow().clone();
        // The task that starts gives the lists of ADB again, or none if ADB was turned off while no
        // task ran: nothing would take the old ones away then. What its helper told of the moment
        // the task before ended is not what the TV does now.
        state.set_adb_lists(Arc::default(), &self.apps);
        state.set_adb_now(Arc::default(), &self.apps, None);
        MediaPlayerView {
            id: entities.id.clone(),
            state,
            published: entities.state.clone(),
            apps: self.apps.clone(),
            config: entities.config.subscribe(),
            granted: entities.granted.clone(),
        }
    }

    fn profiles(&self) -> Arc<Profiles> {
        self.profiles.clone()
    }

    fn apps(&self) -> Option<Arc<Apps>> {
        Some(self.apps.clone())
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};
    use ucr_integration::Integration;
    use ucr_integration::entity::{CommandHandler, MediaPlayerCommand};
    use ucr_integration_testing::TestRemote;

    use super::*;
    use crate::adb::sources::{Input, Lists};
    use crate::device::commands;
    use crate::device::machine::Report;
    use crate::device::view::TvView;
    use crate::installed::list::InstalledApps;
    use crate::profiles::parse;
    use crate::store::testing::capture_async_log;

    fn shipped(file: &str) -> crate::profiles::Profile {
        let path = format!(
            "{}/../../config/profiles/{file}",
            env!("CARGO_MANIFEST_DIR")
        );
        let bytes = std::fs::read(&path).expect("a shipped profile");
        parse(file, &bytes).expect("a profile").profile
    }

    /// The media player of `id` as a Remote gets it.
    async fn available(remote: &mut TestRemote, id: &str) -> Value {
        let response = remote
            .request("get_available_entities", None)
            .await
            .expect("entities");
        response["msg_data"]["available_entities"]
            .as_array()
            .expect("a list")
            .iter()
            .find(|entity| entity["entity_id"] == id)
            .cloned()
            .unwrap_or(Value::Null)
    }

    #[tokio::test]
    async fn a_tv_whose_manufacturer_becomes_known_gets_the_features_of_its_profile() {
        let integration = Integration::builder(crate::metadata().expect("metadata"))
            .listen(([127, 0, 0, 1], 0))
            .mdns(false)
            .bind()
            .await
            .expect("bind");
        let addr = integration.local_addr();
        let handle = integration.handle();
        tokio::spawn(integration.run_until(std::future::pending::<()>()));
        let device = handle.add_device("0A1B2C3D4E01").await.expect("a device");
        let hooks = MediaPlayers::new(
            Profiles::new(vec![shipped("NVIDIA_SHIELD.json"), shipped("default.json")]),
            Apps::built_in(),
        );
        let mut tv = Tv::new("0A1B2C3D4E01");
        tv.set_name("Living room");
        let (commands, _queues) = commands::channel();
        let mut entities = hooks.added(&device, &tv, commands).await;
        let mut remote = TestRemote::connect(addr).await.expect("connect");
        let before = available(&mut remote, "0A1B2C3D4E01").await;
        assert_eq!(before["entity_type"], "media_player");
        assert_eq!(entities.config().borrow().profile.name(), "default.json");
        let has = |entity: &Value, feature: &str| {
            entity["features"]
                .as_array()
                .expect("features")
                .contains(&json!(feature))
        };
        // The default profile has a guide; the SHIELD's has none.
        assert!(has(&before, "guide"), "{before}");
        let old = tv.clone();
        tv.set_manufacturer("NVIDIA");
        tv.set_model("SHIELD Android TV");
        hooks.updated(&mut entities, &device, &old, &tv).await;
        assert_eq!(
            entities.config().borrow().profile.name(),
            "NVIDIA_SHIELD.json"
        );
        let after = available(&mut remote, "0A1B2C3D4E01").await;
        assert!(!has(&after, "guide"), "{after}");
        assert!(has(&after, "settings"), "{after}");
        assert_eq!(
            after["options"]["simple_commands"],
            json!(["APPS", "APP_SWITCHER"])
        );
        hooks.removed(entities, &device, &tv).await;
    }

    /// Lists of ADB with an input and an app.
    fn adb_lists() -> Arc<Lists> {
        let app = ("com.example.app".to_owned(), "Secretapp".to_owned());
        Arc::new(Lists {
            inputs: vec![Input::new("a/.S/HW1", "Secretinput", Some(1)).expect("an input")],
            apps: InstalledApps::of_names([app]),
            ..Lists::default()
        })
    }

    /// Design D14 of the change adb-features: what the media player logs of the lists and of a
    /// selected source holds no name. And a task that starts again on a TV whose ADB was turned off
    /// meanwhile, which is told nothing of ADB, does not show the old lists.
    #[tokio::test]
    async fn the_lists_of_adb_are_not_logged_and_end_with_the_task_that_got_them() {
        let integration = Integration::builder(crate::metadata().expect("metadata"))
            .listen(([127, 0, 0, 1], 0))
            .mdns(false)
            .bind()
            .await
            .expect("bind");
        let handle = integration.handle();
        tokio::spawn(integration.run_until(std::future::pending::<()>()));
        let device = handle.add_device("0A1B2C3D4E01").await.expect("a device");
        let hooks = MediaPlayers::new(Profiles::built_in(), Apps::built_in());
        let (commands, queues) = commands::channel();
        let tv = Tv::new("0A1B2C3D4E01");
        let entities = hooks.added(&device, &tv, commands.clone()).await;
        let handler = MediaPlayerHandler {
            id: "0A1B2C3D4E01".to_owned(),
            commands,
            config: entities.config(),
            state: entities.state(),
            apps: hooks.apps.clone(),
        };
        let mut rx = queues.open();
        tokio::spawn(async move {
            while let Some(queued) = rx.recv().await {
                let _ = queued.reply.send(Ok(()));
            }
        });

        let log = capture_async_log();
        let report = Report {
            power: Some(true),
            app: Some("com.example.app".to_owned()),
            volume: None,
        };
        let mut view = hooks.view(&entities);
        view.report(&report);
        view.adb_lists(&adb_lists());
        view.report(&report);
        let (entity, _) = EntityHandle::for_test("0A1B2C3D4E01");
        for source in ["Secretinput", "Secretapp"] {
            let select = MediaPlayerCommand::SelectSource(source.to_owned());
            assert_eq!(handler.command(&entity, select).await, Ok(()));
        }
        let text = log.text();
        assert!(text.contains("adb_inputs=1 adb_apps=1"), "{text}");
        assert!(text.contains("status=200"), "{text}");
        assert!(!text.contains("Secret"), "{text}");
        let shown = entities.state().borrow().source_list.to_vec();
        assert_eq!(shown, ["Secretinput", "Secretapp"]);

        // The task failed, and ADB was turned off.
        drop(view);
        let mut view = hooks.view(&entities);
        view.report(&report);
        let shown = entities.state().borrow().source_list.to_vec();
        assert_eq!(shown, Apps::built_in().source_list());
    }

    #[test]
    fn a_long_action_lasts_the_long_press_duration_of_the_tv() {
        use androidtv_remote::keycode::Direction;

        use crate::device::commands::{Command, Step};
        use crate::entities::plan::plan;
        use crate::entities::resolve::resolve;

        let hooks = MediaPlayers::new(
            Profiles::new(vec![shipped("Google_Chromecast.json")]),
            Apps::built_in(),
        );
        let mut tv = Tv::new("0A1B2C3D4E01");
        tv.set_manufacturer("Google");
        tv.set_model("Chromecast");
        let wait_of = |tv: &Tv| {
            let config = hooks.config(tv);
            let resolved = resolve(&config.profile, "context_menu").expect("resolved");
            let state = PlayerState::new(Vec::<String>::new());
            plan(resolved, &state, config.long_press).steps().to_vec()
        };
        let center = |direction| {
            Step::Send(Command::Key {
                key: "DPAD_CENTER".parse().expect("a key"),
                direction,
            })
        };
        assert_eq!(
            wait_of(&tv)[1],
            Step::Wait(std::time::Duration::from_millis(800))
        );
        tv.options_mut().set_long_press_ms(1500);
        assert_eq!(
            wait_of(&tv),
            [
                center(Direction::StartLong),
                Step::Wait(std::time::Duration::from_millis(1500)),
                center(Direction::EndLong)
            ]
        );
    }
}
