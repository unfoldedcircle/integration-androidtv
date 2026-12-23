//! The reducer of what a TV reports, and the state its media-player entity shows (ADR 0003 item
//! 6; design D9 of the change media-player). Pure: the device task applies each report, and the
//! snapshot is published for the entity.
//!
//! What Google Cast reports is reduced by the [`CastView`] it owns (design D6 to D10 of the change
//! cast-media-info): while a Cast session is shown, its playback state, title, artist, album,
//! type, duration and position are the entity's, and with "Google Cast volume" its volume.
//!
//! What ADB tells of this moment ([`Now`], design D7 and D8 of the change adb-features) adds to it:
//! the app in front is the one either connection reported last ([`Newest`]); an input the TV shows
//! is the source and the title; and what the app in front plays is shown, after a Google Cast
//! session with a title of its own and before one without. The two are never mixed.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use std::sync::Arc;
use std::time::SystemTime;

use androidtv_remote::session::Volume;
use google_cast::api::CastState;
use ucr_integration::entity::{MediaPlayerState, MediaPlayerUpdate};

use super::cast::{CastView, Front, Moment, Playback, Shown};
use crate::adb::front::{Newest, Now};
use crate::adb::media::{Art, Playing};
use crate::adb::sources::{Lists, Sources};
use crate::apps::{Apps, Kind};
use crate::device::machine::Report;
use crate::installed::list::InstalledApps;

/// The state of the media-player entity (`media-player-entity` "The state follows the TV").
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    /// The TV has not reported its power yet.
    Unknown,
    /// On, the home screen or no app in the foreground.
    On,
    /// Off.
    Off,
    /// On, the screensaver in the foreground.
    Standby,
    /// On, any other app in the foreground; or Google Cast reports that it plays.
    Playing,
    /// Google Cast reports that the media is paused.
    Paused,
    /// Google Cast reports that the media is loading.
    Buffering,
}

impl From<State> for MediaPlayerState {
    fn from(state: State) -> Self {
        match state {
            State::Unknown => MediaPlayerState::Unknown,
            State::On => MediaPlayerState::On,
            State::Off => MediaPlayerState::Off,
            State::Standby => MediaPlayerState::Standby,
            State::Playing => MediaPlayerState::Playing,
            State::Paused => MediaPlayerState::Paused,
            State::Buffering => MediaPlayerState::Buffering,
        }
    }
}

/// How the foreground app got its name (design D8 of the change app-metadata).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Naming {
    /// The tables of the driver name it: by its package or by a name part.
    Table(String),
    /// The tables do not know it: it is named by its package.
    Package,
}

/// The foreground app as the entity shows it (design D8 of the change app-metadata).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Foreground {
    /// Its package.
    pub package: String,
    /// Whether it is the home screen, the screensaver or another app.
    pub kind: Kind,
    /// How it got its name.
    pub naming: Naming,
}

/// What a TV last reported, and what its entity shows of it.
///
/// The connection's events change nothing: the last known state stays while the TV is not
/// connected, and the SDK shows the entity unavailable from the device's link.
#[derive(Debug, Clone, PartialEq)]
pub struct PlayerState {
    /// The power last reported.
    power: Option<bool>,
    /// The app in front as the remote connection and ADB reported it, each last.
    newest: Newest,
    /// The package of the foreground app: the one reported last by either; `None` for none.
    app: Option<String>,
    /// The volume last reported.
    volume: Option<Volume>,
    /// The state by app, without Google Cast.
    app_state: State,
    /// The title by app, without Google Cast.
    app_title: Option<String>,
    /// The source by app: its name.
    app_source: Option<String>,
    /// The volume in percent the remote connection reported.
    remote_volume: Option<u8>,
    /// The mute state the remote connection reported.
    remote_muted: Option<bool>,
    /// What Google Cast reports.
    cast: CastView,
    /// Whether the title is the name of the foreground app, not one Google Cast or ADB reports.
    title_by_app: bool,
    /// Whether the title is one Google Cast reports.
    title_by_cast: bool,
    /// Whether the session of Google Cast is that of the app that is shown.
    cast_in_front: bool,
    /// What ADB tells of the TV at this moment; empty without ADB and while its helper does not
    /// run. Its titles are not for the log (design D14 of the change adb-features).
    adb_now: Arc<Now>,
    /// The name of the input the TV shows, as ADB tells; `None` while it shows none.
    input: Option<String>,
    /// The foreground app; `None` for none.
    pub foreground: Option<Foreground>,
    /// The state.
    pub state: State,
    /// The name of the foreground app, or of the input the TV shows.
    pub source: Option<String>,
    /// The title: the title Google Cast or ADB reports, the name of the input the TV shows, else
    /// the name of the foreground app, none for home screen and screensaver.
    pub title: Option<String>,
    /// The artist Google Cast or ADB reports.
    pub artist: Option<String>,
    /// The album Google Cast or ADB reports.
    pub album: Option<String>,
    /// The media type of what Google Cast reports.
    pub media_type: Option<&'static str>,
    /// The address of the media image Google Cast reports, as it reports it. Not published here:
    /// the SDK's artwork shows it (design D11 of the change cast-media-info, wired by M7).
    pub image: Option<String>,
    /// The artwork of what ADB reports, as bytes of the TV. Shown as the image is.
    pub artwork: Option<Art>,
    /// The duration in seconds Google Cast or ADB reports.
    pub duration: Option<u32>,
    /// The position in seconds Google Cast or ADB reports, and the time it was valid.
    pub position: Option<(u32, SystemTime)>,
    /// The volume in percent of the TV's range, or of Google Cast while its volume applies.
    pub volume_percent: Option<u8>,
    /// Whether the TV is muted.
    pub muted: Option<bool>,
    /// The names of the sources: the built-in apps, or the installed apps of a SHIELD paired
    /// for them once its list was read (`shield-apps`), or the inputs and apps of a TV with ADB
    /// once they were read (`adb-mode`).
    pub source_list: Arc<[String]>,
    /// The installed apps of a SHIELD paired for them; empty for any other TV and until the
    /// SHIELD's list was read (design D3 and D4 of the change shield-apps).
    shield: Arc<InstalledApps>,
    /// What ADB told of the TV's inputs and apps; empty without ADB and until it was read.
    adb: Arc<Lists>,
    /// The source list made of `adb`; without an entry while `adb` is empty. Its names, as those
    /// of `adb`, are not for the log (design D14 of the change adb-features).
    sources: Arc<Sources>,
}

impl PlayerState {
    /// The state before the TV reported anything: `UNKNOWN`, with the source list.
    #[must_use]
    pub fn new(source_list: impl Into<Arc<[String]>>) -> Self {
        Self {
            power: None,
            newest: Newest::default(),
            app: None,
            volume: None,
            app_state: State::Unknown,
            app_title: None,
            app_source: None,
            remote_volume: None,
            remote_muted: None,
            cast: CastView::new(),
            title_by_app: false,
            title_by_cast: false,
            cast_in_front: false,
            adb_now: Arc::default(),
            input: None,
            foreground: None,
            state: State::Unknown,
            source: None,
            title: None,
            artist: None,
            album: None,
            media_type: None,
            image: None,
            artwork: None,
            duration: None,
            position: None,
            volume_percent: None,
            muted: None,
            source_list: source_list.into(),
            shield: Arc::default(),
            adb: Arc::default(),
            sources: Arc::default(),
        }
    }

    /// The installed apps of the SHIELD; empty for any other TV and until the SHIELD's list was
    /// read.
    #[must_use]
    pub fn shield_apps(&self) -> &Arc<InstalledApps> {
        &self.shield
    }

    /// The keeper published the SHIELD's list `shield` (design D4 of the change shield-apps): the
    /// source list is its apps, or the built-in apps of `apps` while it is empty
    /// (`shield-apps` "A SHIELD's source list holds its installed TV apps"); with ADB, the inputs
    /// of the TV come before them. Whether the source list changed.
    pub fn set_shield_apps(&mut self, shield: Arc<InstalledApps>, apps: &Apps) -> bool {
        self.shield = shield;
        self.follow_lists(apps)
    }

    /// The source list of a TV with ADB, by which a selected source and the app in front are
    /// looked up; without an entry for any other TV and until ADB told something.
    #[must_use]
    pub fn adb_sources(&self) -> &Arc<Sources> {
        &self.sources
    }

    /// The keeper published what ADB told of the TV (design D5 of the change adb-features): the
    /// source list is the TV's inputs and apps. While `lists` is empty, it is that of a TV
    /// without ADB. Whether the source list changed.
    pub fn set_adb_lists(&mut self, lists: Arc<Lists>, apps: &Apps) -> bool {
        self.adb = lists;
        let changed = self.follow_lists(apps);
        // The name of the input the TV shows is one of the list.
        self.derive(apps);
        changed
    }

    /// The installed apps of a TV with ADB, with those whose image is kept; empty for any other TV
    /// and until ADB told them.
    #[must_use]
    pub fn adb_apps(&self) -> &InstalledApps {
        &self.adb.apps
    }

    /// The keeper published what ADB tells of the TV at this moment (design D7, D8 of the change
    /// adb-features), read by the view at `at`: the app in front, if the helper did not tell it
    /// just before; the input the TV shows; what the app in front plays. Empty when the helper
    /// does not run: the app is then the one of the remote connection.
    pub fn set_adb_now(&mut self, now: Arc<Now>, apps: &Apps, at: Option<Moment>) {
        let told = self.newest.adb(&now.front);
        self.adb_now = now;
        self.follow_front(told, apps, at);
    }

    /// The name of the input the TV shows, as ADB tells: the source and the title then.
    #[must_use]
    pub fn input(&self) -> Option<&str> {
        self.input.as_deref()
    }

    /// The title, if it is one Google Cast reports: no other one is for the log.
    #[must_use]
    pub fn cast_title(&self) -> Option<&str> {
        self.title.as_deref().filter(|_| self.title_by_cast)
    }

    /// Whether the session of Google Cast is that of the app that is shown: the app in front of a TV
    /// that is on, while no input is shown (design D8 of the change adb-features). Only then a
    /// `seek` acts on what the user sees, also when ADB tells the title and the position of it.
    #[must_use]
    pub fn cast_in_front(&self) -> bool {
        self.cast_in_front
    }

    /// Makes the source list of what the SHIELD and ADB told. Whether it changed.
    fn follow_lists(&mut self, apps: &Apps) -> bool {
        // A paired SHIELD without a list yet needs no case of its own: the keeper of ADB gives no
        // apps for it, and the built-in apps are shown either way.
        let shield = Some(&*self.shield).filter(|shield| !shield.is_empty());
        let has_adb = !self.adb.inputs.is_empty() || !self.adb.apps.is_empty();
        self.sources = if has_adb {
            Arc::new(Sources::new(&self.adb, shield, apps))
        } else {
            Arc::default()
        };
        let source_list: Arc<[String]> = match shield {
            _ if has_adb => self.sources.source_list(),
            Some(shield) => shield.source_list(),
            None => apps.source_list(),
        }
        .into();
        let changed = source_list != self.source_list;
        self.source_list = source_list;
        changed
    }

    /// The power the TV reported last; `None` before its first report.
    #[must_use]
    pub fn power(&self) -> Option<bool> {
        self.power
    }

    /// Applies a report: the fields it carries replace the ones before, and what the entity
    /// shows is derived from all of them, so that a TV switched on with an app in front is
    /// `PLAYING` at once.
    ///
    /// Known limitation: the Integration API has no value for "no volume", so a TV that reports a
    /// range of 0 after one with a range keeps its last percentage; one that never reported a
    /// range has none.
    ///
    /// Without a time, an app that comes to the foreground does not take over a Google Cast
    /// session seen just before; the view of the entity uses [`report_at`](Self::report_at).
    pub fn report(&mut self, report: &Report, apps: &Apps) {
        self.apply(report, apps, None);
    }

    /// Applies a report the view read at `now` (design D7 of the change cast-media-info).
    pub fn report_at(&mut self, report: &Report, apps: &Apps, now: Moment) {
        self.apply(report, apps, Some(now));
    }

    fn apply(&mut self, report: &Report, apps: &Apps, now: Option<Moment>) {
        if let Some(power) = report.power {
            self.power = Some(power);
        }
        // Without ADB every report of an app counts; with it, one that tells another app than
        // the remote connection told before (design D7 of the change adb-features).
        let told = report.app.as_ref().is_some_and(|app| {
            let app = Some(app.as_str()).filter(|app| !app.is_empty());
            self.newest.remote(app)
        });
        if let Some(volume) = &report.volume {
            if let Some(percent) = percent(volume) {
                self.remote_volume = Some(percent);
            }
            if let Some(muted) = volume.muted {
                self.remote_muted = Some(muted);
            }
            self.volume = Some(volume.clone());
        }
        self.follow_front(told, apps, now);
    }

    /// Derives everything from the power and the app in front, which was `told` anew or not.
    fn follow_front(&mut self, told: bool, apps: &Apps, now: Option<Moment>) {
        if told {
            self.app = self.newest.app().map(str::to_owned);
        }
        let kind = self.app.as_deref().map(|app| apps.kind(app));
        self.app_state = match (self.power, kind) {
            (None, _) => self.app_state,
            (Some(false), _) => State::Off,
            (Some(true), None | Some(Kind::Home)) => State::On,
            (Some(true), Some(Kind::Screensaver)) => State::Standby,
            (Some(true), Some(Kind::App)) => State::Playing,
        };
        if told {
            match &self.app {
                Some(app) => {
                    let naming = apps.table_name(app).map_or(Naming::Package, Naming::Table);
                    let name = match &naming {
                        Naming::Table(name) => name.clone(),
                        Naming::Package => app.clone(),
                    };
                    self.app_title = (kind == Some(Kind::App)).then(|| name.clone());
                    self.app_source = Some(name);
                    self.foreground = Some(Foreground {
                        package: app.clone(),
                        kind: apps.kind(app),
                        naming,
                    });
                }
                None => {
                    self.app_title = None;
                    self.foreground = None;
                }
            }
        }
        let front = Front {
            app: self.app.clone(),
            kind,
            power: self.power,
        };
        self.cast.front(front, now);
        self.derive(apps);
    }

    /// Whether "Google Cast volume" is enabled for the TV; read at each report and snapshot.
    pub fn set_cast_volume(&mut self, enabled: bool) {
        self.cast.set_volume_option(enabled);
    }

    /// Applies a snapshot of Google Cast the view read at `now` (design D6 to D9 of the change
    /// cast-media-info).
    pub fn cast(&mut self, state: &CastState, apps: &Apps, now: Moment) {
        self.cast.cast(state, now);
        self.derive(apps);
    }

    /// Google Cast ended and is not re-opened at once: the entity shows the TV by its app again
    /// (design D10 of the change cast-media-info).
    pub fn cast_lost(&mut self, apps: &Apps) {
        self.cast.lost();
        self.derive(apps);
    }

    /// What the entity shows: the app's, with what Google Cast or ADB shows over it (design D8 of
    /// the change adb-features). The first that applies:
    /// 1. the input the TV shows: its name, and no media information;
    /// 2. the session of Google Cast, if it has a title of its own;
    /// 3. what ADB tells that the app in front plays;
    /// 4. what Google Cast shows otherwise: its state, and the name of its app.
    ///
    /// What ADB tells counts while its app is the one in front of a TV that is on.
    fn derive(&mut self, apps: &Apps) {
        let kind = self.app.as_deref().map(|app| apps.kind(app));
        let adbs = self.newest.is_adbs() && self.power == Some(true) && kind == Some(Kind::App);
        let told = adbs.then_some(&*self.adb_now);
        let input = told
            .and_then(|now| now.input.as_deref())
            .and_then(|id| self.sources.input_name(id));
        self.input = input.map(str::to_owned);
        self.source = self.input.clone().or_else(|| self.app_source.clone());
        let media = told
            .filter(|now| now.input.is_none())
            .and_then(|now| now.media.as_ref())
            .filter(|media| Some(media.package.as_str()) == self.app.as_deref());
        let mut artwork = None;
        self.title_by_cast = false;
        let cast = self.cast.shown(apps);
        self.cast_in_front = self.input.is_none() && cast.is_some();
        let shown = if let Some(input) = &self.input {
            Shown {
                title: Some(input.clone()),
                ..Shown::default()
            }
        } else if let Some(media) = media.filter(|_| !self.cast.has_title()) {
            artwork = self.adb_now.art.clone().filter(|_| media.title.is_some());
            Shown {
                state: Some(match media.state {
                    Playing::Playing => Playback::Playing,
                    Playing::Paused => Playback::Paused,
                    Playing::Buffering => Playback::Buffering,
                }),
                title: media.title.clone(),
                artist: media.artist.clone(),
                album: media.album.clone(),
                media_type: None,
                image: None,
                duration: media.duration,
                position: media.position,
            }
        } else {
            let shown = cast.unwrap_or_default();
            self.title_by_cast = shown.title.is_some();
            shown
        };
        self.artwork = artwork;
        self.state = match shown.state {
            Some(Playback::Playing) => State::Playing,
            Some(Playback::Paused) => State::Paused,
            Some(Playback::Buffering) => State::Buffering,
            Some(Playback::On) => State::On,
            None => self.app_state,
        };
        self.title_by_app = shown.title.is_none() && self.app_title.is_some();
        self.title = shown.title.or_else(|| self.app_title.clone());
        self.artist = shown.artist;
        self.album = shown.album;
        self.media_type = shown.media_type;
        self.image = shown.image;
        self.duration = shown.duration;
        self.position = shown.position;
        match self.cast.volume() {
            Some((volume, muted)) => {
                self.volume_percent = Some(volume);
                self.muted = muted.or(self.remote_muted);
            }
            None => {
                self.volume_percent = self.remote_volume;
                self.muted = self.remote_muted;
            }
        }
    }

    /// Whether the title is the name of the foreground app, not a title Google Cast reports.
    #[must_use]
    pub fn title_by_app(&self) -> bool {
        self.title_by_app
    }

    /// The whole state as an update of the entity. The SDK sends only what changed: the state,
    /// the media attributes cleared and then the title, what Google Cast shows (artist, album,
    /// type, duration, the position with its time), the source, the source list, the volume and
    /// mute when known. The media image is not set here: the SDK's artwork shows it (design D11
    /// of the change cast-media-info, D8 of the change app-metadata).
    #[must_use]
    pub fn update(&self) -> MediaPlayerUpdate {
        self.build(true)
    }

    /// The update after `before` was sent: as [`update`](Self::update), but the media
    /// attributes are cleared only if one that had a value in `before` has none now. So an update
    /// that changes the volume or the state does not clear the image that the SDK's artwork shows
    /// (design D8 of the change app-metadata).
    #[must_use]
    pub fn update_after(&self, before: &PlayerState) -> MediaPlayerUpdate {
        let lost = |had: bool, has: bool| had && !has;
        let clear = lost(before.title.is_some(), self.title.is_some())
            || lost(before.artist.is_some(), self.artist.is_some())
            || lost(before.album.is_some(), self.album.is_some())
            || lost(before.media_type.is_some(), self.media_type.is_some())
            || lost(before.duration.is_some(), self.duration.is_some())
            || lost(before.position.is_some(), self.position.is_some());
        self.build(clear)
    }

    fn build(&self, clear: bool) -> MediaPlayerUpdate {
        let mut update = MediaPlayerUpdate::new().state(self.state.into());
        if clear {
            update = update.clear_media();
        }
        if let Some(title) = &self.title {
            update = update.title(title.clone());
        }
        if let Some(artist) = &self.artist {
            update = update.artist(artist.clone());
        }
        if let Some(album) = &self.album {
            update = update.album(album.clone());
        }
        if let Some(media_type) = self.media_type {
            update = update.media_type(media_type);
        }
        if let Some(duration) = self.duration {
            update = update.duration(duration);
        }
        if let Some((position, at)) = self.position {
            update = update.position_at(position, at);
        }
        if let Some(source) = &self.source {
            update = update.source(source.clone());
        }
        update = update.source_list(self.source_list.iter().cloned());
        if let Some(volume) = self.volume_percent {
            update = update.volume(volume);
        }
        if let Some(muted) = self.muted {
            update = update.muted(muted);
        }
        update
    }
}

/// The level in percent of the range, rounded, at most 100; `None` for a range of 0 or a level
/// the TV did not report.
fn percent(volume: &Volume) -> Option<u8> {
    let (level, max) = (volume.level?, volume.max?);
    if max == 0 {
        return None;
    }
    let percent = (u64::from(level) * 100 + u64::from(max) / 2) / u64::from(max);
    Some(u8::try_from(percent.min(100)).unwrap_or(100))
}

#[cfg(test)]
mod tests {
    use adb_client::helper::SessionId;

    use super::*;
    use crate::adb::front::Front;
    use crate::adb::media::Media;
    use crate::adb::sources::Input;

    const HOME: &str = "com.google.android.apps.tv.launcherx";
    const SCREENSAVER: &str = "com.google.android.backdrop";
    const NETFLIX: &str = "com.netflix.ninja";

    fn power(on: bool) -> Report {
        Report {
            power: Some(on),
            ..Report::default()
        }
    }

    fn app(app: &str) -> Report {
        Report {
            app: Some(app.to_owned()),
            ..Report::default()
        }
    }

    fn volume(level: u32, max: u32, muted: bool) -> Report {
        Report {
            volume: Some(Volume {
                level: Some(level),
                max: Some(max),
                muted: Some(muted),
                ..Volume::default()
            }),
            ..Report::default()
        }
    }

    /// A volume report without level, range and mute state, as from an output device whose
    /// volume is not variable (a receiver over HDMI-CEC).
    fn unreported() -> Report {
        Report {
            volume: Some(Volume::default()),
            ..Report::default()
        }
    }

    fn player() -> (PlayerState, Apps) {
        let apps = Apps::built_in();
        (PlayerState::new(apps.source_list()), apps)
    }

    fn after(reports: &[Report]) -> PlayerState {
        let (mut state, apps) = player();
        for report in reports {
            state.report(report, &apps);
        }
        state
    }

    #[test]
    fn unknown_before_the_first_power_report() {
        let (state, _) = player();
        assert_eq!(state.state, State::Unknown);
        assert_eq!(state.power(), None);
        assert_eq!(after(&[app(NETFLIX)]).state, State::Unknown);
        assert_eq!(after(&[volume(3, 10, false)]).state, State::Unknown);
    }

    #[test]
    fn the_state_follows_the_tv() {
        assert_eq!(after(&[power(true), app(HOME)]).state, State::On);
        assert_eq!(after(&[power(true), app(NETFLIX)]).state, State::Playing);
        assert_eq!(
            after(&[power(true), app(SCREENSAVER)]).state,
            State::Standby
        );
        assert_eq!(
            after(&[power(true), app(NETFLIX), power(false)]).state,
            State::Off
        );
        assert_eq!(after(&[power(true)]).state, State::On);
        assert_eq!(
            after(&[power(true), app(NETFLIX), app("")]).state,
            State::On
        );
        assert_eq!(
            after(&[power(true), app("com.spocky.projengmenu")]).state,
            State::On
        );
        assert_eq!(after(&[power(false)]).power(), Some(false));
    }

    #[test]
    fn switched_on_with_an_app_in_front_is_playing_at_once() {
        // D-MP-4: the power report alone derives the state from the app in front.
        let state = after(&[power(true), app(NETFLIX), power(false), power(true)]);
        assert_eq!(state.state, State::Playing);
        // One report with both, as the first report of a session carries them.
        let both = Report {
            power: Some(true),
            app: Some(NETFLIX.to_owned()),
            volume: None,
        };
        assert_eq!(after(&[both]).state, State::Playing);
    }

    #[test]
    fn the_title_shows_the_app() {
        let state = after(&[power(true), app(NETFLIX)]);
        assert_eq!(state.source.as_deref(), Some("Netflix"));
        assert_eq!(state.title.as_deref(), Some("Netflix"));
        let unknown = after(&[power(true), app("com.example.unknown")]);
        assert_eq!(unknown.source.as_deref(), Some("com.example.unknown"));
        assert_eq!(unknown.title.as_deref(), Some("com.example.unknown"));
        let plex = after(&[power(true), app("com.plexapp.android")]);
        assert_eq!(plex.title.as_deref(), Some("Plex"));
    }

    #[test]
    fn media_information_does_not_outlive_what_it_describes() {
        let home = after(&[power(true), app(NETFLIX), app(HOME)]);
        assert_eq!(home.title, None);
        assert_eq!(home.source.as_deref(), Some("Android TV"));
        let screensaver = after(&[power(true), app(NETFLIX), app(SCREENSAVER)]);
        assert_eq!(screensaver.title, None);
        assert_eq!(screensaver.source.as_deref(), Some("Backdrop Daydream"));
        let other = after(&[power(true), app(NETFLIX), app("com.disney.disneyplus")]);
        assert_eq!(other.title.as_deref(), Some("Disney+"));
        // The update clears the media before it sets the title.
        assert_eq!(
            home.update(),
            MediaPlayerUpdate::new()
                .state(MediaPlayerState::On)
                .clear_media()
                .source("Android TV")
                .source_list(Apps::built_in().source_list())
        );
    }

    #[test]
    fn the_source_has_the_name_of_the_source_list() {
        let (_, apps) = player();
        let list = apps.source_list();
        for (package, name) in [
            ("com.google.android.youtube.tv", "YouTube"),
            ("com.ziggo.tv", "Ziggo"),
            ("tv.arte.plus7", "ARTE"),
            (NETFLIX, "Netflix"),
        ] {
            let state = after(&[power(true), app(package)]);
            assert_eq!(state.source.as_deref(), Some(name));
            assert!(list.iter().any(|source| source == name), "{name}");
        }
    }

    /// Task 5.1 of the change shield-apps: the SHIELD's list replaces the built-in apps while it
    /// holds apps, and the built-in apps return when it is empty.
    #[test]
    fn the_source_list_is_the_shields_while_it_has_apps() {
        let (mut state, apps) = player();
        let built_in: Arc<[String]> = apps.source_list().into();
        let listed = InstalledApps::of_names([
            ("org.xbmc.kodi".to_owned(), "Kodi".to_owned()),
            (NETFLIX.to_owned(), "Netflix".to_owned()),
        ]);
        assert!(state.set_shield_apps(Arc::new(listed.clone()), &apps));
        assert_eq!(&*state.source_list, ["Kodi", "Netflix"]);
        assert_eq!(**state.shield_apps(), listed);
        assert!(
            !state.set_shield_apps(Arc::new(listed), &apps),
            "the same list"
        );
        let update = state.update();
        assert_eq!(
            update,
            MediaPlayerUpdate::new()
                .state(MediaPlayerState::Unknown)
                .clear_media()
                .source_list(["Kodi".to_owned(), "Netflix".to_owned()])
        );
        assert!(state.set_shield_apps(Arc::default(), &apps));
        assert_eq!(state.source_list, built_in);
        assert!(state.shield_apps().is_empty());
    }

    /// What ADB told: an input and an app.
    fn adb_lists() -> Arc<Lists> {
        Arc::new(Lists {
            inputs: vec![Input::new("a/.S/HW1", "Console", Some(1)).expect("an input")],
            apps: InstalledApps::of_names([("org.xbmc.kodi".to_owned(), "Kodi".to_owned())]),
            ..Lists::default()
        })
    }

    /// Task 4.5 of the change adb-features: the lists of ADB are the source list while they hold
    /// something; with a SHIELD's list, only the inputs are ADB's, whichever came first.
    #[test]
    fn the_source_list_is_adbs_while_it_told_something() {
        let (before, apps) = player();
        let shield = Arc::new(InstalledApps::of_names([(
            NETFLIX.to_owned(),
            "Netflix".to_owned(),
        )]));
        let mut state = before.clone();
        assert!(!state.set_adb_lists(Arc::default(), &apps), "nothing told");
        assert_eq!(state, before);
        assert!(state.set_adb_lists(adb_lists(), &apps));
        assert_eq!(&*state.source_list, ["Console", "Kodi"]);
        assert!(!state.set_adb_lists(adb_lists(), &apps), "the same lists");
        assert!(state.set_shield_apps(shield.clone(), &apps));
        assert_eq!(&*state.source_list, ["Console", "Netflix"]);
        assert_eq!(state.adb_sources().app_name("org.xbmc.kodi"), None);

        let mut other_order = before.clone();
        other_order.set_shield_apps(shield, &apps);
        other_order.set_adb_lists(adb_lists(), &apps);
        assert_eq!(other_order, state);

        // The SHIELD's apps are turned off, then ADB.
        assert!(state.set_shield_apps(Arc::default(), &apps));
        assert_eq!(&*state.source_list, ["Console", "Kodi"]);
        assert!(state.set_adb_lists(Arc::default(), &apps));
        assert_eq!(state, before);
    }

    const KODI: &str = "org.xbmc.kodi";

    /// What ADB tells of this moment: the app `package` in front, and what plays.
    fn now(package: &str, media: Option<Media>) -> Arc<Now> {
        Arc::new(Now {
            front: Front::App(package.to_owned()),
            media,
            ..Now::default()
        })
    }

    /// A paused film of the app `package`.
    fn film(package: &str, title: Option<&str>) -> Media {
        Media {
            package: package.to_owned(),
            session: SessionId::new(1).expect("a session"),
            state: Playing::Paused,
            title: title.map(str::to_owned),
            artist: title.map(|_| "A director".to_owned()),
            album: None,
            duration: title.map(|_| 5400),
            position: title.map(|_| (60, SystemTime::UNIX_EPOCH)),
            artwork: None,
        }
    }

    /// Task 6.4 of the change adb-features: what the app in front plays, as ADB tells it; a session
    /// without a title gives its state alone, and one of another app nothing.
    #[test]
    fn adb_tells_the_app_in_front_and_what_it_plays() {
        let (mut state, apps) = player();
        state.report(&power(true), &apps);
        state.set_adb_now(now(KODI, Some(film(KODI, Some("A film")))), &apps, None);
        assert_eq!(
            state.foreground.as_ref().map(|app| app.package.as_str()),
            Some(KODI)
        );
        assert_eq!(
            (state.state, state.title.as_deref()),
            (State::Paused, Some("A film"))
        );
        assert_eq!(state.artist.as_deref(), Some("A director"));
        assert_eq!(
            (state.duration, state.position.map(|at| at.0)),
            (Some(5400), Some(60))
        );
        assert_eq!((state.media_type, state.cast_title()), (None, None));
        assert!(!state.title_by_app());
        let app_name = state.source.clone();

        state.set_adb_now(now(KODI, Some(film(KODI, None))), &apps, None);
        assert_eq!((state.state, &state.title), (State::Paused, &app_name));
        assert_eq!(
            (&state.artist, state.duration, state.position),
            (&None, None, None)
        );
        assert!(state.title_by_app());

        state.set_adb_now(
            now(KODI, Some(film(NETFLIX, Some("A series")))),
            &apps,
            None,
        );
        assert_eq!((state.state, &state.title), (State::Playing, &app_name));
        state.set_adb_now(now(KODI, None), &apps, None);
        assert_eq!((state.state, &state.title), (State::Playing, &app_name));
    }

    /// Design D7 of the change adb-features: the last change of either source is the app in front;
    /// what ADB tells of another app, of a TV that is off and of a home screen is not shown; and
    /// without the helper the app is the one of the remote connection.
    #[test]
    fn what_adb_tells_counts_for_its_app_in_front_of_a_tv_that_is_on() {
        let (mut state, apps) = player();
        let playing = now(KODI, Some(film(KODI, Some("A film"))));
        state.report(&power(true), &apps);
        state.report(&app(NETFLIX), &apps);
        state.set_adb_now(playing.clone(), &apps, None);
        assert_eq!(state.title.as_deref(), Some("A film"));

        // The remote connection tells another app; the same report again changes nothing.
        state.report(&app(NETFLIX), &apps);
        assert_eq!(state.title.as_deref(), Some("A film"), "a repeated report");
        state.report(&app(HOME), &apps);
        assert_eq!(
            (state.state, &state.title, &state.artist),
            (State::On, &None, &None)
        );
        state.report(&app(NETFLIX), &apps);
        assert_eq!(
            (state.state, state.title.as_deref()),
            (State::Playing, Some("Netflix"))
        );
        assert_eq!(state.artist, None);

        // ADB tells its app again only with a change.
        state.set_adb_now(now(KODI, None), &apps, None);
        assert_eq!(state.source.as_deref(), Some("Netflix"));
        state.set_adb_now(now(HOME, None), &apps, None);
        assert_eq!(state.state, State::On);
        state.set_adb_now(playing.clone(), &apps, None);
        assert_eq!(state.title.as_deref(), Some("A film"));

        // Off: the power is the remote connection's, and a TV that is not in use tells no app.
        state.report(&power(false), &apps);
        assert_eq!((state.state, &state.artist), (State::Off, &None));
        let standby = Now {
            front: Front::Standby,
            ..Now::default()
        };
        state.set_adb_now(Arc::new(standby), &apps, None);
        assert_eq!(state.state, State::Off);
        state.report(&power(true), &apps);
        assert_eq!(state.artist, None, "not what it told before the standby");
        state.set_adb_now(playing, &apps, None);
        assert_eq!(state.title.as_deref(), Some("A film"));

        // The helper ended.
        state.set_adb_now(Arc::default(), &apps, None);
        assert_eq!(
            (state.state, state.title.as_deref()),
            (State::Playing, Some("Netflix"))
        );
    }

    /// Spec "The input being shown is the source": its name as the source and the title, the state
    /// of an app, and nothing of what plays. An input that is not offered shows the app.
    #[test]
    fn an_input_the_tv_shows_is_the_source_and_the_title() {
        let (mut state, apps) = player();
        state.report(&power(true), &apps);
        state.set_adb_lists(adb_lists(), &apps);
        let showing = |input: &str| {
            Arc::new(Now {
                front: Front::App(KODI.to_owned()),
                input: Some(input.to_owned()),
                media: Some(film(KODI, Some("A film"))),
                art: None,
            })
        };
        state.set_adb_now(showing("a/.S/HW1"), &apps, None);
        assert_eq!(
            (state.source.as_deref(), state.title.as_deref()),
            (Some("Console"), Some("Console"))
        );
        assert_eq!(
            (state.state, state.input()),
            (State::Playing, Some("Console"))
        );
        assert_eq!(
            (&state.artist, state.duration, state.position),
            (&None, None, None)
        );
        assert!(!state.title_by_app());

        state.set_adb_now(showing("a/.S/HW9"), &apps, None);
        assert_eq!(state.input(), None);
        assert_eq!(
            state.foreground.as_ref().map(|app| app.package.as_str()),
            Some(KODI)
        );
        assert_eq!(
            (state.state, state.artist.as_deref()),
            (State::Playing, None)
        );
        assert!(state.title_by_app());

        // The list goes with ADB: so does the name.
        state.set_adb_now(showing("a/.S/HW1"), &apps, None);
        state.set_adb_lists(Arc::default(), &apps);
        assert_eq!(state.input(), None);
    }

    #[test]
    fn volume_and_mute_are_reported() {
        let state = after(&[volume(10, 25, false)]);
        assert_eq!(state.volume_percent, Some(40));
        assert_eq!(state.muted, Some(false));
        let muted = after(&[volume(10, 25, true)]);
        assert_eq!(muted.muted, Some(true));
        assert_eq!(after(&[volume(1, 3, false)]).volume_percent, Some(33));
        assert_eq!(after(&[volume(2, 3, false)]).volume_percent, Some(67));
        assert_eq!(after(&[volume(30, 25, false)]).volume_percent, Some(100));
        assert_eq!(after(&[volume(100, 100, false)]).volume_percent, Some(100));
    }

    #[test]
    fn a_tv_without_a_volume_range_reports_no_volume() {
        let state = after(&[power(true), volume(0, 0, false)]);
        assert_eq!(state.volume_percent, None);
        assert_eq!(state.muted, Some(false));
        assert_eq!(
            state.update(),
            MediaPlayerUpdate::new()
                .state(MediaPlayerState::On)
                .clear_media()
                .source_list(Apps::built_in().source_list())
                .muted(false)
        );
    }

    /// Known limitation (design D9 of the change media-player, decided on 2026-12-17): the
    /// Integration API defines no value for "no volume", so a volume once sent cannot be cleared.
    /// The SDK left it out on purpose: SDK change `media-clear-and-command-log`
    /// (`openspec/changes/archive/2026-12-14-media-clear-and-command-log/design.md`, Non-Goals:
    /// "`null` for volume and muted, which the Integration API does not define"). A TV whose range
    /// disappears keeps its last percentage; one that never reported a range has no volume.
    #[test]
    fn a_range_that_disappears_keeps_the_last_percentage() {
        let state = after(&[volume(10, 25, false), volume(0, 0, false)]);
        assert_eq!(state.volume_percent, Some(40));
        assert_eq!(state.update(), after(&[volume(10, 25, false)]).update());
        let never = after(&[volume(0, 0, false), volume(0, 0, true)]);
        assert_eq!(never.volume_percent, None);
        assert_eq!(never.muted, Some(true));
    }

    /// The TV sends level, range and mute state only for an output device with a variable
    /// volume. A report without them neither makes up "not muted" nor clears what was known.
    #[test]
    fn a_volume_without_level_and_mute_state_reports_neither() {
        let state = after(&[power(true), unreported()]);
        assert_eq!((state.volume_percent, state.muted), (None, None));
        assert_eq!(
            state.update(),
            MediaPlayerUpdate::new()
                .state(MediaPlayerState::On)
                .clear_media()
                .source_list(Apps::built_in().source_list())
        );
        let before = after(&[volume(10, 25, true), unreported()]);
        assert_eq!(
            (before.volume_percent, before.muted),
            (Some(40), Some(true))
        );
    }

    #[test]
    fn the_update_of_a_playing_tv() {
        let state = after(&[power(true), app(NETFLIX), volume(10, 25, true)]);
        assert_eq!(
            state.update(),
            MediaPlayerUpdate::new()
                .state(MediaPlayerState::Playing)
                .clear_media()
                .title("Netflix")
                .source("Netflix")
                .source_list(Apps::built_in().source_list())
                .volume(40)
                .muted(true)
        );
        let (fresh, apps) = player();
        assert_eq!(
            fresh.update(),
            MediaPlayerUpdate::new()
                .state(MediaPlayerState::Unknown)
                .clear_media()
                .source_list(apps.source_list())
        );
    }

    #[test]
    fn the_same_app_twice_gives_the_same_update() {
        let (mut state, apps) = player();
        state.report(&power(true), &apps);
        state.report(&app(NETFLIX), &apps);
        let first = state.update();
        state.report(&app(NETFLIX), &apps);
        assert_eq!(state.update(), first);
    }

    // --- cast-media-info 6.2: the Google Cast part --------------------------------------------

    mod cast {
        use std::time::{Duration, Instant, SystemTime};

        use google_cast::api::{
            App, CastState, ControlType, Media, MediaStatus, Metadata, MetadataType,
            PlayerState as Player, ReceiverStatus, Volume as CastVolume,
        };

        use super::*;

        const YOUTUBE: &str = "com.google.android.youtube.tv";

        struct Clock {
            start: Instant,
            wall: SystemTime,
            at: Duration,
        }

        impl Clock {
            fn new() -> Self {
                Self {
                    start: Instant::now(),
                    wall: SystemTime::UNIX_EPOCH + Duration::from_secs(1_800_000_000),
                    at: Duration::ZERO,
                }
            }

            fn now(&self) -> Moment {
                Moment {
                    instant: self.start + self.at,
                    wall: self.wall + self.at,
                }
            }

            fn pass(&mut self, secs: u64) {
                self.at += Duration::from_secs(secs);
            }
        }

        fn snapshot(state: Player, position: f64, clock: &Clock) -> CastState {
            CastState {
                receiver: Some(ReceiverStatus {
                    app: Some(App {
                        display_name: Some("YouTube".to_owned()),
                        session_id: Some("s1".to_owned()),
                        transport_id: Some("t1".to_owned()),
                        ..App::default()
                    }),
                    volume: CastVolume {
                        level: Some(0.3),
                        muted: Some(true),
                        control_type: Some(ControlType::Attenuation),
                        step_interval: None,
                    },
                    ..ReceiverStatus::default()
                }),
                media: Some(Media {
                    transport: "t1".to_owned(),
                    session: "s1".to_owned(),
                    taken: clock.now().instant,
                    status: MediaStatus {
                        player_state: Some(state),
                        current_time: Some(position),
                        media_session_id: Some(1),
                        duration: Some(600.5),
                        metadata: Some(Metadata {
                            metadata_type: Some(MetadataType::Movie),
                            title: Some("Video".to_owned()),
                            artist: Some("Channel".to_owned()),
                            album_name: None,
                            images: vec!["http://192.0.2.5/thumb.jpg".to_owned()],
                        }),
                        ..MediaStatus::default()
                    },
                }),
            }
        }

        /// A TV that plays a video of a Google Cast session in YouTube.
        fn casting(clock: &Clock) -> (PlayerState, Apps) {
            let (mut state, apps) = player();
            state.report_at(&power(true), &apps, clock.now());
            state.report_at(&app(YOUTUBE), &apps, clock.now());
            state.report_at(&volume(10, 25, false), &apps, clock.now());
            state.cast(&snapshot(Player::Playing, 42.0, clock), &apps, clock.now());
            (state, apps)
        }

        #[test]
        fn a_shown_session_is_the_media_of_the_entity() {
            let clock = Clock::new();
            let (state, apps) = casting(&clock);
            assert_eq!(state.state, State::Playing);
            assert_eq!(state.image.as_deref(), Some("http://192.0.2.5/thumb.jpg"));
            assert_eq!(
                state.update(),
                MediaPlayerUpdate::new()
                    .state(MediaPlayerState::Playing)
                    .clear_media()
                    .title("Video")
                    .artist("Channel")
                    .media_type("movie")
                    .duration(600)
                    .position_at(42, clock.now().wall)
                    .source("YouTube")
                    .source_list(apps.source_list())
                    .volume(40)
                    .muted(false)
            );
        }

        /// "Back to the home screen" and "From one app to another" with Google Cast.
        #[test]
        fn media_information_does_not_outlive_what_it_describes() {
            let mut clock = Clock::new();
            let (mut home, apps) = casting(&clock);
            clock.pass(10);
            home.report_at(&app(HOME), &apps, clock.now());
            assert_eq!(home.state, State::On);
            assert_eq!(
                home.update(),
                MediaPlayerUpdate::new()
                    .state(MediaPlayerState::On)
                    .clear_media()
                    .source("Android TV")
                    .source_list(apps.source_list())
                    .volume(40)
                    .muted(false)
            );
            let (mut other, apps) = casting(&clock);
            clock.pass(10);
            other.report_at(&app(NETFLIX), &apps, clock.now());
            // The session still reports: it stays hidden.
            other.cast(&snapshot(Player::Playing, 52.0, &clock), &apps, clock.now());
            assert_eq!(other.title.as_deref(), Some("Netflix"));
            assert_eq!((other.artist.as_ref(), other.image.as_ref()), (None, None));
            assert_eq!(other.position, None);
            assert_eq!(other.state, State::Playing);
        }

        /// "The state follows the TV" with a paused session, and the TV off with one that plays.
        #[test]
        fn the_state_follows_the_tv_and_google_cast() {
            let mut clock = Clock::new();
            let (mut state, apps) = casting(&clock);
            clock.pass(5);
            state.cast(&snapshot(Player::Paused, 47.0, &clock), &apps, clock.now());
            assert_eq!(state.state, State::Paused);
            assert_eq!(state.position, Some((47, clock.now().wall)));
            state.cast(
                &snapshot(Player::Buffering, 47.0, &clock),
                &apps,
                clock.now(),
            );
            assert_eq!(state.state, State::Buffering);
            state.cast(&snapshot(Player::Playing, 47.0, &clock), &apps, clock.now());
            state.report_at(&power(false), &apps, clock.now());
            assert_eq!(state.state, State::Off);
            assert_eq!(state.title.as_deref(), Some("YouTube"), "the title by app");
            assert_eq!(
                state.update(),
                MediaPlayerUpdate::new()
                    .state(MediaPlayerState::Off)
                    .clear_media()
                    .title("YouTube")
                    .source("YouTube")
                    .source_list(apps.source_list())
                    .volume(40)
                    .muted(false)
            );
        }

        #[test]
        fn the_cast_volume_is_shown_while_the_option_is_on() {
            let clock = Clock::new();
            let (mut state, apps) = casting(&clock);
            assert_eq!((state.volume_percent, state.muted), (Some(40), Some(false)));
            state.set_cast_volume(true);
            state.cast(&snapshot(Player::Playing, 42.0, &clock), &apps, clock.now());
            assert_eq!((state.volume_percent, state.muted), (Some(30), Some(true)));
            // The remote connection's reports are kept, not shown.
            state.report_at(&volume(5, 25, false), &apps, clock.now());
            assert_eq!(state.volume_percent, Some(30));
            state.set_cast_volume(false);
            state.report_at(&power(true), &apps, clock.now());
            assert_eq!((state.volume_percent, state.muted), (Some(20), Some(false)));
        }

        /// Review of phase 6 of the change adb-features: whether the session of Google Cast is that
        /// of the app that is shown, for a `seek`. Not while another app is in front of it, nor at
        /// the home screen; also when ADB tells what the same app plays.
        #[test]
        fn the_session_of_google_cast_is_of_the_shown_app_or_not() {
            let mut clock = Clock::new();
            let (mut state, apps) = casting(&clock);
            assert!(state.cast_in_front());
            // ADB tells the same app: Google Cast has a title and comes first.
            let video = now(YOUTUBE, Some(film(YOUTUBE, Some("A film"))));
            state.set_adb_now(video, &apps, Some(clock.now()));
            assert_eq!(state.title.as_deref(), Some("Video"));
            assert!(state.cast_in_front());

            // Another app comes to the front and plays: the session of Google Cast is behind it.
            clock.pass(60);
            let film_in_kodi = now(KODI, Some(film(KODI, Some("A film"))));
            state.set_adb_now(film_in_kodi, &apps, Some(clock.now()));
            assert_eq!(state.title.as_deref(), Some("A film"));
            assert!(!state.cast_in_front());
            // It plays nothing that is shown: the app alone.
            state.set_adb_now(now(KODI, None), &apps, Some(clock.now()));
            assert_eq!(state.cast_title(), None);
            assert!(!state.cast_in_front());
            state.set_adb_now(now(HOME, None), &apps, Some(clock.now()));
            assert!(!state.cast_in_front(), "the home screen");

            // Its app is back.
            state.set_adb_now(now(YOUTUBE, None), &apps, Some(clock.now()));
            assert_eq!(state.title.as_deref(), Some("Video"));
            assert!(state.cast_in_front());
            // A session without a title of its own behind what ADB tells of the same app.
            let mut untitled = snapshot(Player::Playing, 50.0, &clock);
            let media = untitled.media.as_mut().expect("media");
            media.status.metadata = None;
            state.cast(&untitled, &apps, clock.now());
            assert!(state.cast_in_front(), "the name of its app, and its state");
            let video = now(YOUTUBE, Some(film(YOUTUBE, Some("A film"))));
            state.set_adb_now(video, &apps, Some(clock.now()));
            assert_eq!(state.title.as_deref(), Some("A film"));
            assert!(state.cast_in_front(), "the same app, with the title of ADB");

            state.cast_lost(&apps);
            assert!(!state.cast_in_front());
            let (plain, _) = player();
            assert!(!plain.cast_in_front());
        }

        /// "Google Cast cannot be re-established".
        #[test]
        fn a_lost_google_cast_shows_the_app_again() {
            let mut clock = Clock::new();
            let (mut state, apps) = casting(&clock);
            clock.pass(5);
            state.cast(&snapshot(Player::Paused, 47.0, &clock), &apps, clock.now());
            state.cast_lost(&apps);
            assert_eq!(state.state, State::Playing);
            assert_eq!(state.title.as_deref(), Some("YouTube"));
            assert_eq!(state.artist, None);
            assert_eq!(state.update(), {
                let (mut plain, apps) = player();
                plain.report(&power(true), &apps);
                plain.report(&app(YOUTUBE), &apps);
                plain.report(&volume(10, 25, false), &apps);
                plain.update()
            });
        }
    }

    #[test]
    fn the_foreground_app_tells_how_it_got_its_name() {
        let plex = after(&[power(true), app("com.plexapp.android")]);
        let foreground = plex.foreground.expect("an app");
        assert_eq!(foreground.package, "com.plexapp.android");
        assert_eq!(foreground.kind, Kind::App);
        assert_eq!(foreground.naming, Naming::Table("Plex".to_owned()));
        let unknown = after(&[power(true), app("com.example.unknown")]);
        assert_eq!(unknown.foreground.map(|f| f.naming), Some(Naming::Package));
        let home = after(&[power(true), app(HOME)]);
        assert_eq!(home.foreground.map(|f| f.kind), Some(Kind::Home));
        assert_eq!(
            after(&[power(true), app(NETFLIX), app("")]).foreground,
            None
        );
        assert!(after(&[power(true), app(NETFLIX)]).title_by_app());
        assert!(!after(&[power(true), app(HOME)]).title_by_app());
    }

    #[test]
    fn an_update_after_another_clears_the_media_only_when_a_value_is_lost() {
        let playing = after(&[power(true), app(NETFLIX), volume(5, 10, false)]);
        let louder = after(&[power(true), app(NETFLIX), volume(6, 10, false)]);
        assert_eq!(
            louder.update_after(&playing),
            MediaPlayerUpdate::new()
                .state(MediaPlayerState::Playing)
                .title("Netflix")
                .source("Netflix")
                .source_list(Apps::built_in().source_list())
                .volume(60)
                .muted(false)
        );
        let home = after(&[power(true), app(NETFLIX), app(HOME)]);
        assert_eq!(home.update_after(&playing), home.update());
        // Nothing had a value before: nothing is cleared.
        let (fresh, _) = player();
        assert_eq!(
            playing.update_after(&fresh),
            MediaPlayerUpdate::new()
                .state(MediaPlayerState::Playing)
                .title("Netflix")
                .source("Netflix")
                .source_list(Apps::built_in().source_list())
                .volume(50)
                .muted(false)
        );
    }

    #[test]
    fn a_report_without_the_app_keeps_source_and_title() {
        let state = after(&[
            power(true),
            app(NETFLIX),
            volume(5, 10, false),
            power(false),
        ]);
        assert_eq!(state.state, State::Off);
        assert_eq!(state.source.as_deref(), Some("Netflix"));
        assert_eq!(state.title.as_deref(), Some("Netflix"));
    }
}
