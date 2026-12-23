//! The media-player entity of a TV (`media-player-entity`; design D2, D8, D10 of the change
//! media-player): its definition, its command handler, and the view of the TV's reports with the
//! updater that brings them to the SDK.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use std::sync::Arc;
use std::time::{Duration, SystemTime};

use google_cast::api::CastState;
use tokio::sync::watch;
use tokio::task::JoinHandle;
use tracing::{debug, info};
use ucr_integration::artwork::{ArtworkSource, ArtworkStore, ImageRequest, PlayerArtwork};
use ucr_integration::entity::{
    CommandError, CommandHandler, Entity, EntityHandle, MediaPlayer, MediaPlayerCommand,
    MediaPlayerDeviceClass, MediaPlayerFeature,
};

use super::cast::Moment;
use super::plan::{plan_for, select_source_with_adb};
use super::present::{ANDROID_TV, Picture, Presented, present};
use super::resolve::resolve;
use super::state::PlayerState;
use super::voice::Granted;
use crate::adb::front::Now;
use crate::adb::shell;
use crate::adb::sources::Lists;
use crate::apps::{Apps, Kind};
use crate::device::commands::{Command, DeviceCommands, Run, Step};
use crate::device::machine::{Report, TvInfo};
use crate::device::view::TvView;
use crate::installed::list::InstalledApps;
use crate::metadata::Lookups;
use crate::metadata::policy::Known;
use crate::profiles::Profile;
use crate::shield::banners;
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

/// The features a TV with ADB has in addition (`adb-mode` "ADB adds media features"): what its
/// helper tells of what plays. Neither `media_type`, which it does not tell, nor `seek`.
pub const ADB_FEATURES: [MediaPlayerFeature; 4] = [
    MediaPlayerFeature::MediaArtist,
    MediaPlayerFeature::MediaAlbum,
    MediaPlayerFeature::MediaPosition,
    MediaPlayerFeature::MediaDuration,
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
    /// Whether the TV has ADB: it then has more features (design D8 of the change adb-features) and
    /// can run shell commands (D10).
    pub adb: bool,
}

/// The features of the entity: the profile's, `media_image_url` always (the driver always
/// provides an image: the media's, the app icon or the Android TV image; design D8 of the change
/// app-metadata), the seven of "Google Cast media information" when that option is on, and
/// `volume` exactly when "Google Cast volume" is on; computed per TV, never by changing the
/// profile (D-MP-1, D-PV-4).
#[must_use]
pub fn features(profile: &Profile, options: &Options) -> Vec<MediaPlayerFeature> {
    let mut features: Vec<MediaPlayerFeature> = profile.features().to_vec();
    if !features.contains(&MediaPlayerFeature::MediaImageUrl) {
        features.push(MediaPlayerFeature::MediaImageUrl);
    }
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

/// The features of the entity of a TV with these settings: [`features`], and with ADB those of
/// [`ADB_FEATURES`] it does not have yet (design D8 of the change adb-features).
#[must_use]
pub fn features_of(config: &EntityConfig) -> Vec<MediaPlayerFeature> {
    let mut features = features(&config.profile, &config.options);
    if config.adb {
        for feature in ADB_FEATURES {
            if !features.contains(&feature) {
                features.push(feature);
            }
        }
    }
    features
}

/// The definition of the media-player entity of the TV `id`: identifier without a prefix, the
/// TV's name, device class `tv`, the features, and the profile's simple commands if it has any.
#[must_use]
pub fn definition(id: &str, config: &EntityConfig) -> Entity<MediaPlayer> {
    let entity = MediaPlayer::entity(id, config.name.clone())
        .with_device_class(MediaPlayerDeviceClass::Tv)
        .with_features(features_of(config));
    let simple: Vec<&String> = config.profile.offered_commands(config.adb).collect();
    if simple.is_empty() {
        entity
    } else {
        entity.with_simple_commands(simple.into_iter().cloned())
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
    /// The run of a command, or why there is none. `volume` and `seek` go through Google Cast
    /// and follow their option: without it they are answered "service unavailable" at once
    /// (design D5 of the change cast-media-info; the SDK checked their values). A source is
    /// looked up in the SHIELD's list first (design D5 of the change shield-apps), then in ADB's
    /// (design D6 of the change adb-features).
    ///
    /// On a TV with ADB a `seek` is also answered "service unavailable" while the session of Google
    /// Cast is not that of the app that is shown (design D8 of the change adb-features): it would
    /// act on something the user does not see, as the paused video of an app behind. A TV without
    /// ADB is not looked at: its seek goes to Google Cast as it always did.
    fn run(&self, command: MediaPlayerCommand) -> Result<Command, CommandError> {
        let name = command.name();
        let options = self.config.borrow().options;
        let run = match command {
            MediaPlayerCommand::SelectSource(source) => {
                let (shield, adb) = {
                    let state = self.state.borrow();
                    (state.shield_apps().clone(), state.adb_sources().clone())
                };
                let store_fallback = options.store_fallback;
                select_source_with_adb(&source, &self.apps, &shield, store_fallback, &adb)
            }
            MediaPlayerCommand::Volume(volume) if options.cast_volume => {
                Run::new(vec![Step::Send(Command::SetVolume(volume))])
            }
            MediaPlayerCommand::Seek { position, .. } if options.cast_media_info => {
                let adb = self.config.borrow().adb;
                if adb && !self.state.borrow().cast_in_front() {
                    return Err(CommandError::ServiceUnavailable(format!(
                        "{name} needs a session of Google Cast of the app that is shown"
                    )));
                }
                Run::new(vec![Step::Send(Command::Seek(position))])
            }
            MediaPlayerCommand::Volume(_) | MediaPlayerCommand::Seek { .. } => {
                return Err(CommandError::ServiceUnavailable(format!(
                    "{name} needs its Google Cast option"
                )));
            }
            _ => {
                let config = self.config.borrow().clone();
                if let Some(text) = config.profile.adb_command(&name) {
                    let step = shell::step(text, config.adb).map_err(|refused| {
                        shell::log_not_run(&self.id, [text], &refused);
                        CommandError::BadRequest(refused.to_string())
                    })?;
                    return Ok(Command::Run(Run::new(vec![step])));
                }
                let resolved = resolve(&config.profile, &name)
                    .ok_or_else(|| CommandError::BadRequest(format!("unknown command {name}")))?;
                let state = self.state.borrow().clone();
                let cast_volume = options.cast_volume.then(|| options.volume_step());
                let run = plan_for(resolved, &state, config.long_press, cast_volume);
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
            Ok(run) => shell::send(&self.id, &self.commands, run)
                .await
                .map_err(CommandError::from),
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
    /// The configuration of the entities: whether "Google Cast volume" applies, read at each
    /// report and snapshot (design D9 of the change cast-media-info).
    pub(crate) config: watch::Receiver<Arc<EntityConfig>>,
    /// What the ready connection granted, for the voice sessions (design D6 of the change
    /// voice-assistant); `None` without one.
    pub(crate) granted: watch::Sender<Option<Granted>>,
}

impl MediaPlayerView {
    /// The moment of a report or snapshot: the clock the Cast client stamps its status with, so
    /// that tests with paused time are exact, and the wall clock.
    pub(crate) fn now() -> Moment {
        Moment {
            instant: tokio::time::Instant::now().into_std(),
            wall: SystemTime::now(),
        }
    }

    fn follow_options(&mut self) {
        let cast_volume = self.config.borrow().options.cast_volume;
        self.state.set_cast_volume(cast_volume);
    }
}

impl TvView for MediaPlayerView {
    fn connected(&mut self, info: &TvInfo) {
        self.granted.send_replace(Some(Granted {
            voice: info.voice,
            push_to_talk: info.push_to_talk,
            rejected: false,
        }));
    }

    fn report(&mut self, report: &Report) {
        self.follow_options();
        self.state.report_at(report, &self.apps, Self::now());
        debug!(tv = %self.id, ?report, state = ?self.state.state, "a report is applied");
        self.published.send_replace(self.state.clone());
    }

    // The last known state stays (`connection-lifecycle`); the SDK shows the device's link.
    fn ended(&mut self) {
        self.granted.send_replace(None);
    }

    fn released(&mut self) {
        self.granted.send_replace(None);
    }

    fn cast(&mut self, state: &CastState) {
        self.follow_options();
        self.state.cast(state, &self.apps, Self::now());
        // The image is not logged: its address can carry a token. Nor is a title that ADB tells
        // (design D14 of the change adb-features).
        debug!(
            tv = %self.id,
            state = ?self.state.state,
            title = ?self.state.cast_title(),
            "a Google Cast snapshot is applied"
        );
        self.published.send_replace(self.state.clone());
    }

    fn cast_lost(&mut self) {
        self.state.cast_lost(&self.apps);
        debug!(tv = %self.id, state = ?self.state.state, "Google Cast is cleared");
        self.published.send_replace(self.state.clone());
    }

    fn push_to_talk_rejected(&mut self) {
        self.granted.send_if_modified(|granted| match granted {
            Some(granted) if !granted.rejected => {
                granted.rejected = true;
                true
            }
            _ => false,
        });
    }

    // The source list, the lookup of a selected source and the name of the app in front follow
    // the SHIELD's list (design D3 to D5 of the change shield-apps).
    fn shield_apps(&mut self, apps: &Arc<InstalledApps>) {
        if self.state.set_shield_apps(apps.clone(), &self.apps) {
            debug!(
                tv = %self.id,
                apps = apps.len(),
                shield = !apps.is_empty(),
                "the source list changes"
            );
        }
        self.published.send_replace(self.state.clone());
    }

    // The same with what ADB told (design D5 to D7 of the change adb-features). Only numbers are
    // logged: the names are the user's (design D14).
    fn adb_lists(&mut self, lists: &Arc<Lists>) {
        if self.state.set_adb_lists(lists.clone(), &self.apps) {
            debug!(
                tv = %self.id,
                adb_inputs = lists.inputs.len(),
                adb_apps = lists.apps.len(),
                "the source list changes"
            );
        }
        self.published.send_replace(self.state.clone());
    }

    // The app in front, the input the TV shows and what plays, as the helper program on the TV
    // tells them (design D7, D8 of the change adb-features). Neither a title nor a name is logged
    // (design D14).
    fn adb_now(&mut self, now: &Arc<Now>) {
        self.follow_options();
        self.state
            .set_adb_now(now.clone(), &self.apps, Some(Self::now()));
        debug!(
            tv = %self.id,
            state = ?self.state.state,
            input = self.state.input().is_some(),
            media = now.media.is_some(),
            "what ADB tells of the TV now is applied"
        );
        self.published.send_replace(self.state.clone());
    }
}

/// What the updater of a TV needs for the picture and the found names of its media player (design
/// D8 of the change app-metadata): the SDK's artwork, and the lookup service if the driver runs
/// one.
#[derive(Debug, Clone)]
pub struct Pictures {
    /// The artwork store of the driver.
    pub artwork: ArtworkStore,
    /// The lookup service; `None` without one.
    pub lookups: Option<Lookups>,
}

/// The source of the artwork of a picture, with the pictures after it in the order as its
/// fallbacks: the media image, the kept image of an app of a SHIELD's or ADB's list (design D6 of
/// the change shield-apps, D9 of the change adb-features), the app icon, the Android TV image.
/// Neither headers nor invalid certificates for an address of Google Cast (design D11 of the change
/// cast-media-info). The kept image is the one under its package in the TV's artwork scope, which
/// the media player shows through.
///
/// The artwork a TV with ADB gave is its bytes, named by their hash (design D8 of the change
/// adb-features), with the Android TV image alone after it: the bytes are there, and a source that
/// changed with the pictures after it would give the Remote a new address for the same image when
/// the image of the app is kept or its icon is found.
#[must_use]
pub fn artwork_source(presented: &Presented) -> ArtworkSource {
    if let Picture::Artwork(art) = &presented.picture {
        let bytes = ArtworkSource::from(art.image().bytes.clone());
        return bytes.with_key(art.hash().to_string()).or(ANDROID_TV);
    }
    // Built from the last picture of the order to the first one.
    let mut source = ArtworkSource::from(ANDROID_TV);
    if let Some(icon) = &presented.icon {
        source = ArtworkSource::from(ImageRequest::new(icon.as_str())).or(source);
    }
    if let Some(banner) = &presented.banner {
        source = banners::kept(banner).or(source);
    }
    if let Picture::Media(url) = &presented.picture {
        source = ArtworkSource::from(ImageRequest::new(url.as_str())).or(source);
    }
    source
}

/// The picture for the log: its kind, never its address, which can carry a token.
fn picture_kind(picture: &Picture) -> &'static str {
    match picture {
        Picture::Media(_) => "media",
        Picture::Artwork(_) => "artwork",
        Picture::Banner(_) => "banner",
        Picture::Icon(_) => "icon",
        Picture::AndroidTv => "Android TV",
    }
}

/// What the updater of one TV keeps between two updates.
struct Updater {
    id: String,
    entity: EntityHandle<MediaPlayer>,
    covers: Option<PlayerArtwork>,
    lookups: Option<Lookups>,
    /// The state as it was sent last, with the presented names.
    sent: PlayerState,
    /// The foreground package seen last, to ask for each app once when it comes to the front.
    front: Option<String>,
    /// Whether the option was on at the last update.
    option: bool,
    /// The kind of the picture shown last, for the log.
    picture: Option<&'static str>,
}

impl Updater {
    /// Asks for a lookup of the app in front when it just came to the front or the option was
    /// just switched on (design D3 of the change app-metadata).
    fn ask(&mut self, state: &PlayerState, option: bool, known: &Known) {
        let front = state.foreground.as_ref();
        let package = front.map(|app| app.package.clone());
        let new = package != self.front || (option && !self.option);
        self.front = package;
        self.option = option;
        let (Some(lookups), Some(app)) = (&self.lookups, front) else {
            return;
        };
        let moment = MediaPlayerView::now();
        if new && option && app.kind == Kind::App && known.wanted(&app.package, moment) {
            lookups.ask(&app.package);
        }
    }

    /// Sends what the entity shows now. `false` once the SDK has stopped.
    async fn present(&mut self, state: &PlayerState, option: bool, known: &Known) -> bool {
        self.ask(state, option, known);
        let presented = present(state, option, known);
        let shown = presented.apply(state);
        if shown != self.sent {
            if self
                .entity
                .update(shown.update_after(&self.sent))
                .await
                .is_err()
            {
                return false;
            }
            self.sent = shown;
        }
        if let Some(covers) = &self.covers {
            let kind = picture_kind(&presented.picture);
            if self.picture.replace(kind) != Some(kind) {
                debug!(tv = %self.id, picture = kind, "the picture of the media player");
            }
            covers.show(artwork_source(&presented));
        }
        true
    }
}

/// Starts the updater of the entity: each new snapshot becomes an update of the SDK, in order and
/// coalesced, with the name and the picture `present` gives (design D8 of the change
/// app-metadata). With `pictures` it shows the picture through the SDK's artwork and, while the
/// TV's option "app names and icons from the internet" is on, asks for the app in front and
/// follows what the lookup service finds. It ends when the snapshot's sender is dropped or the
/// SDK stops.
pub fn updater(
    id: String,
    entity: EntityHandle<MediaPlayer>,
    mut state: watch::Receiver<PlayerState>,
    mut config: watch::Receiver<Arc<EntityConfig>>,
    pictures: Option<Pictures>,
) -> JoinHandle<()> {
    // What the entity was added with: the state before its first change.
    let sent = state.borrow().clone();
    tokio::spawn(async move {
        let lookups = pictures.as_ref().and_then(|p| p.lookups.clone());
        let mut known = lookups.as_ref().map(Lookups::known);
        let mut updater = Updater {
            // In the TV's artwork scope, where the banners of a SHIELD's apps are kept (design D6
            // of the change shield-apps).
            covers: pictures.map(|p| p.artwork.scoped(id.as_str()).for_player(&entity)),
            id,
            entity,
            lookups,
            sent,
            front: None,
            option: false,
            picture: None,
        };
        let mut first = true;
        loop {
            let option = config.borrow_and_update().options.internet_metadata;
            if !first {
                let following = option && known.is_some();
                let changed = tokio::select! {
                    changed = state.changed() => changed.is_ok(),
                    changed = config.changed() => changed.is_ok(),
                    changed = async {
                        match known.as_mut() {
                            Some(known) => known.changed().await,
                            None => std::future::pending().await,
                        }
                    }, if following => changed.is_ok(),
                };
                if !changed {
                    return;
                }
            }
            first = false;
            let current = state.borrow_and_update().clone();
            let option = config.borrow_and_update().options.internet_metadata;
            let snapshot = known
                .as_mut()
                .map(|known| known.borrow_and_update().clone())
                .unwrap_or_default();
            if !updater.present(&current, option, &snapshot).await {
                debug!(tv = %updater.id, "the SDK has stopped: the updater ends");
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
    use crate::device::commands::{self, CommandError as DeviceError, VolumeChange};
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
            adb: false,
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
        // The profile has no image; the entity has it anyway (the driver always provides one).
        assert!(
            !chromecast
                .features()
                .contains(&MediaPlayerFeature::MediaImageUrl)
        );
        let mut expected = chromecast.features().to_vec();
        expected.push(MediaPlayerFeature::MediaImageUrl);
        assert_eq!(names(&plain), names(&expected));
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

    /// Spec "ADB adds media features": the four of what plays, each once, and no `seek`.
    #[test]
    fn adb_adds_four_features_and_no_seek() {
        let with_adb = |options| EntityConfig {
            adb: true,
            ..config(Profile::built_in_default(), options)
        };
        let plain = features_of(&config(Profile::built_in_default(), Options::default()));
        let adb = features_of(&with_adb(Options::default()));
        assert_eq!(adb[..plain.len()], plain[..]);
        assert_eq!(adb[plain.len()..], ADB_FEATURES);
        assert!(!adb.contains(&MediaPlayerFeature::Seek));
        assert!(!adb.contains(&MediaPlayerFeature::MediaType));
        // With Google Cast, which has them already: nothing twice, and its `seek`.
        let cast = features_of(&config(Profile::built_in_default(), options(true, false)));
        assert_eq!(features_of(&with_adb(options(true, false))), cast);
        assert!(cast.contains(&MediaPlayerFeature::Seek));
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

    /// A handler of a TV with these options on a queue the test answers.
    fn handler_with(
        profile: Profile,
        power: Option<bool>,
        options: Options,
    ) -> (MediaPlayerHandler, commands::CommandQueues) {
        let (commands, queues) = commands::channel();
        let (_, config) = watch::channel(Arc::new(config(profile, options)));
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
        command_with(profile, Options::default(), command, answer).await
    }

    /// As [`command`], for a TV with these options.
    async fn command_with(
        profile: Profile,
        options: Options,
        command: MediaPlayerCommand,
        answer: Result<(), DeviceError>,
    ) -> (Result<(), CommandError>, Vec<Command>) {
        let (handler, queues) = handler_with(profile, Some(true), options);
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

    fn seek(position: u32) -> MediaPlayerCommand {
        MediaPlayerCommand::from_name(
            "seek",
            serde_json::json!({ "media_position": position })
                .as_object()
                .cloned()
                .unwrap_or_default(),
        )
        .expect("a seek")
    }

    fn one(command: Command) -> Vec<Command> {
        vec![Command::Run(Run::new(vec![Step::Send(command)]))]
    }

    /// Each Google Cast command with each combination of the two options (design D5 of the
    /// change cast-media-info): `seek` and `volume` follow their option and answer 503 without
    /// it; the volume keys go through Google Cast with "Google Cast volume".
    #[tokio::test]
    async fn the_google_cast_commands_follow_their_options() {
        let key = |name: &str| {
            name.parse::<androidtv_remote::keycode::KeyCode>()
                .expect("a key")
        };
        let press = |name: &str| {
            one(Command::Key {
                key: key(name),
                direction: Direction::Short,
            })
        };
        let volume = |change, name: &str| {
            one(Command::Volume {
                change,
                key: key(name),
            })
        };
        for (media_info, cast_volume) in
            [(false, false), (true, false), (false, true), (true, true)]
        {
            let mut options = options(media_info, cast_volume);
            options.set_volume_step(5);
            let run = |cmd| async move {
                command_with(Profile::built_in_default(), options, cmd, Ok(())).await
            };
            let combination = format!("media info {media_info}, volume {cast_volume}");

            let (result, sent) = run(seek(600)).await;
            if media_info {
                assert_eq!(
                    (result, sent),
                    (Ok(()), one(Command::Seek(600))),
                    "{combination}"
                );
            } else {
                assert_eq!(result.expect_err("refused").status(), 503, "{combination}");
                assert!(sent.is_empty(), "{combination}");
            }

            let (result, sent) = run(MediaPlayerCommand::Volume(30)).await;
            if cast_volume {
                assert_eq!((result, sent), (Ok(()), one(Command::SetVolume(30))));
            } else {
                assert_eq!(result.expect_err("refused").status(), 503, "{combination}");
                assert!(sent.is_empty(), "{combination}");
            }

            for (cmd, change, name) in [
                (
                    MediaPlayerCommand::VolumeUp,
                    VolumeChange::Up(5),
                    "VOLUME_UP",
                ),
                (
                    MediaPlayerCommand::VolumeDown,
                    VolumeChange::Down(5),
                    "VOLUME_DOWN",
                ),
                (
                    MediaPlayerCommand::MuteToggle,
                    VolumeChange::MuteToggle,
                    "VOLUME_MUTE",
                ),
            ] {
                let (result, sent) = run(cmd).await;
                assert_eq!(result, Ok(()), "{combination}");
                let expected = if cast_volume {
                    volume(change, name)
                } else {
                    press(name)
                };
                assert_eq!(sent, expected, "{combination}");
            }
        }
    }

    /// Review of phase 6 of the change adb-features: on a TV with ADB and "Google Cast media
    /// information", a `seek` went to a session of Google Cast that was not shown and was answered
    /// 200. It is refused unless that session is of the app that is shown. A TV without ADB is as
    /// before: its seek is sent whatever is shown.
    #[tokio::test]
    async fn a_seek_of_a_tv_with_adb_needs_the_media_of_google_cast_to_be_shown() {
        for adb in [false, true] {
            let (mut handler, queues) = handler_with(
                Profile::built_in_default(),
                Some(true),
                options(true, false),
            );
            let with_adb = EntityConfig {
                adb,
                ..(**handler.config.borrow()).clone()
            };
            let (_keep, config) = watch::channel(Arc::new(with_adb));
            handler.config = config;
            assert!(!handler.state.borrow().cast_in_front(), "no Google Cast");
            let mut rx = queues.open();
            let task = tokio::spawn(async move {
                let mut received = Vec::new();
                while let Some(queued) = rx.recv().await {
                    received.push(queued.command.clone());
                    let _ = queued.reply.send(Ok(()));
                }
                received
            });
            let (entity, _) = EntityHandle::for_test("tv");
            let result = handler.command(&entity, seek(600)).await;
            drop(handler);
            drop(queues);
            let sent = task.await.expect("the queue");
            if adb {
                assert_eq!(result.expect_err("refused").status(), 503);
                assert!(sent.is_empty());
            } else {
                assert_eq!((result, sent), (Ok(()), one(Command::Seek(600))));
            }
        }
    }

    #[tokio::test]
    async fn a_failed_google_cast_command_has_its_status() {
        for (error, status) in [
            (DeviceError::Cast(google_cast::ErrorKind::Refused), 500),
            (DeviceError::Cast(google_cast::ErrorKind::Timeout), 500),
            (DeviceError::Cast(google_cast::ErrorKind::Lost), 503),
            (DeviceError::NotConnected, 503),
        ] {
            let (result, _) = command_with(
                Profile::built_in_default(),
                options(true, true),
                seek(10),
                Err(error),
            )
            .await;
            assert_eq!(result.expect_err("an error").status(), status, "{error:?}");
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
        let (_, config) = watch::channel(Arc::new(config(
            Profile::built_in_default(),
            Options::default(),
        )));
        let (granted, connection) = watch::channel(None);
        let mut view = MediaPlayerView {
            id: "tv".to_owned(),
            state: initial,
            published,
            apps,
            config,
            granted,
        };
        view.connected(&TvInfo {
            voice: true,
            push_to_talk: true,
            ..TvInfo::default()
        });
        let ready = Granted {
            voice: true,
            push_to_talk: true,
            rejected: false,
        };
        assert_eq!(*connection.borrow(), Some(ready));
        view.report(&Report {
            power: Some(true),
            app: Some("com.netflix.ninja".to_owned()),
            volume: None,
        });
        assert!(snapshot.has_changed().expect("open"));
        let state = snapshot.borrow_and_update().clone();
        assert_eq!(state.source.as_deref(), Some("Netflix"));
        // A rejected push-to-talk is kept for the connection (design D2 of the change
        // voice-assistant), and forgotten with it.
        view.push_to_talk_rejected();
        let rejected = Granted {
            rejected: true,
            ..ready
        };
        assert_eq!(*connection.borrow(), Some(rejected));
        view.ended();
        assert_eq!(*connection.borrow(), None);
        view.connected(&TvInfo::default());
        assert_eq!(*connection.borrow(), Some(Granted::default()));
        view.released();
        assert_eq!(*connection.borrow(), None);
        assert!(!snapshot.has_changed().expect("open"));
    }

    /// A change of "Google Cast volume" in the record changes what the view shows for `volume`
    /// at the next report (task 6.4 of the change cast-media-info).
    #[tokio::test]
    async fn the_view_follows_the_option_google_cast_volume() {
        use google_cast::api::{CastState, ControlType, ReceiverStatus, Volume as CastVolume};

        let apps = Arc::new(Apps::built_in());
        let initial = PlayerState::new(apps.source_list());
        let (published, snapshot) = watch::channel(initial.clone());
        let entity = |options| Arc::new(config(Profile::built_in_default(), options));
        let (record, config) = watch::channel(entity(Options::default()));
        let mut view = MediaPlayerView {
            id: "tv".to_owned(),
            state: initial,
            published,
            apps,
            config,
            granted: watch::channel(None).0,
        };
        let volume = |level, max| Report {
            volume: Some(androidtv_remote::session::Volume {
                level: Some(level),
                max: Some(max),
                muted: Some(false),
                ..androidtv_remote::session::Volume::default()
            }),
            ..Report::default()
        };
        view.report(&volume(10, 25));
        let cast = CastState {
            receiver: Some(ReceiverStatus {
                volume: CastVolume {
                    level: Some(0.3),
                    muted: Some(false),
                    control_type: Some(ControlType::Attenuation),
                    step_interval: None,
                },
                ..ReceiverStatus::default()
            }),
            media: None,
        };
        view.cast(&cast);
        assert_eq!(snapshot.borrow().volume_percent, Some(40));
        record.send_replace(entity(options(true, true)));
        view.report(&volume(10, 25));
        assert_eq!(snapshot.borrow().volume_percent, Some(30));
        record.send_replace(entity(options(true, false)));
        view.report(&volume(10, 25));
        assert_eq!(snapshot.borrow().volume_percent, Some(40));
        // Google Cast lost: the remote connection's volume.
        record.send_replace(entity(options(true, true)));
        view.cast_lost();
        assert_eq!(snapshot.borrow().volume_percent, Some(40));
    }

    /// Task 6.5 of the change cast-media-info and task 7.4 of the change shield-apps: the media
    /// image first, then the kept banner, then the app icon, then the Android TV image; each
    /// address as Google Cast or the store gave it, the banner by its key alone.
    #[test]
    fn the_artwork_source_follows_the_order_of_the_pictures() {
        const MEDIA: &str = "http://192.0.2.5/thumb.jpg?X-Plex-Token=secret";
        const ICON: &str = "https://play-lh.googleusercontent.com/icon";
        const NETFLIX: &str = "com.netflix.ninja";
        let presented = |picture, banner: Option<&str>, icon: Option<&str>| Presented {
            source: None,
            title: None,
            picture,
            banner: banner.map(str::to_owned),
            icon: icon.map(str::to_owned),
        };
        let describe = |source: ArtworkSource| format!("{source:?}");
        let request = |url: &str| ArtworkSource::from(ImageRequest::new(url));
        let kept = || banners::kept(NETFLIX);
        let media = || Picture::Media(MEDIA.to_owned());
        let cases = [
            (
                presented(media(), Some(NETFLIX), Some(ICON)),
                request(MEDIA).or(kept()).or(request(ICON)).or(ANDROID_TV),
            ),
            (
                presented(media(), Some(NETFLIX), None),
                request(MEDIA).or(kept()).or(ANDROID_TV),
            ),
            (
                presented(media(), None, Some(ICON)),
                request(MEDIA).or(request(ICON)).or(ANDROID_TV),
            ),
            (
                presented(media(), None, None),
                request(MEDIA).or(ANDROID_TV),
            ),
            (
                presented(
                    Picture::Banner(NETFLIX.to_owned()),
                    Some(NETFLIX),
                    Some(ICON),
                ),
                kept().or(request(ICON)).or(ANDROID_TV),
            ),
            (
                presented(Picture::Banner(NETFLIX.to_owned()), Some(NETFLIX), None),
                kept().or(ANDROID_TV),
            ),
            (
                presented(Picture::Icon(ICON.to_owned()), None, Some(ICON)),
                request(ICON).or(ANDROID_TV),
            ),
            (
                presented(Picture::AndroidTv, None, None),
                ArtworkSource::from(ANDROID_TV),
            ),
        ];
        for (presented, expected) in cases {
            let source = describe(artwork_source(&presented));
            assert_eq!(source, describe(expected), "{presented:?}");
            assert!(!source.contains("secret"), "{source}");
        }

        // Design D8 of the change adb-features: the artwork a TV with ADB gave is the same source
        // whatever comes after it, so that the Remote gets no new address for the same image.
        let cover = b"a cover".as_slice();
        let art = crate::adb::media::Art::new(adb_client::helper::Image {
            kind: adb_client::helper::ImageKind::Artwork,
            format: adb_client::helper::ImageFormat::Jpeg,
            width: 1,
            height: 1,
            hash: adb_client::helper::ImageHash::of(cover),
            bytes: cover.into(),
        });
        let expected = ArtworkSource::from(art.image().bytes.clone())
            .with_key(art.hash().to_string())
            .or(ANDROID_TV);
        for (banner, icon) in [(None, None), (Some(NETFLIX), Some(ICON))] {
            let presented = presented(Picture::Artwork(art.clone()), banner, icon);
            assert_eq!(
                describe(artwork_source(&presented)),
                describe(expected.clone())
            );
        }
    }
}
