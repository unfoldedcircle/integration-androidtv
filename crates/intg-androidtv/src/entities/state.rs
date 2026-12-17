//! The reducer of what a TV reports, and the state its media-player entity shows (ADR 0003 item
//! 6; design D9 of the change media-player). Pure: the device task applies each report, and the
//! snapshot is published for the entity.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use std::sync::Arc;

use androidtv_remote::session::Volume;
use ucr_integration::entity::{MediaPlayerState, MediaPlayerUpdate};

use crate::apps::{Apps, Kind};
use crate::device::machine::Report;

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
    /// On, any other app in the foreground.
    Playing,
}

impl From<State> for MediaPlayerState {
    fn from(state: State) -> Self {
        match state {
            State::Unknown => MediaPlayerState::Unknown,
            State::On => MediaPlayerState::On,
            State::Off => MediaPlayerState::Off,
            State::Standby => MediaPlayerState::Standby,
            State::Playing => MediaPlayerState::Playing,
        }
    }
}

/// What a TV last reported, and what its entity shows of it.
///
/// The connection's events change nothing: the last known state stays while the TV is not
/// connected, and the SDK shows the entity unavailable from the device's link.
#[derive(Debug, Clone, PartialEq)]
pub struct PlayerState {
    /// The power last reported.
    power: Option<bool>,
    /// The package of the foreground app last reported; `None` for none.
    app: Option<String>,
    /// The volume last reported.
    volume: Option<Volume>,
    /// The state.
    pub state: State,
    /// The name of the foreground app.
    pub source: Option<String>,
    /// The title: the name of the foreground app, none for home screen and screensaver.
    pub title: Option<String>,
    /// The volume in percent of the TV's range.
    pub volume_percent: Option<u8>,
    /// Whether the TV is muted.
    pub muted: Option<bool>,
    /// The names of the sources, the same for every TV.
    pub source_list: Arc<[String]>,
}

impl PlayerState {
    /// The state before the TV reported anything: `UNKNOWN`, with the source list.
    #[must_use]
    pub fn new(source_list: impl Into<Arc<[String]>>) -> Self {
        Self {
            power: None,
            app: None,
            volume: None,
            state: State::Unknown,
            source: None,
            title: None,
            volume_percent: None,
            muted: None,
            source_list: source_list.into(),
        }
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
    pub fn report(&mut self, report: &Report, apps: &Apps) {
        if let Some(power) = report.power {
            self.power = Some(power);
        }
        if let Some(app) = &report.app {
            self.app = Some(app.clone()).filter(|app| !app.is_empty());
        }
        if let Some(volume) = report.volume {
            self.volume = Some(volume);
            if let Some(percent) = percent(volume) {
                self.volume_percent = Some(percent);
            }
            self.muted = Some(volume.muted);
        }
        let kind = self.app.as_deref().map(|app| apps.kind(app));
        self.state = match (self.power, kind) {
            (None, _) => self.state,
            (Some(false), _) => State::Off,
            (Some(true), None | Some(Kind::Home)) => State::On,
            (Some(true), Some(Kind::Screensaver)) => State::Standby,
            (Some(true), Some(Kind::App)) => State::Playing,
        };
        if report.app.is_some() {
            match &self.app {
                Some(app) => {
                    let name = apps.name(app);
                    self.title = (kind == Some(Kind::App)).then(|| name.clone());
                    self.source = Some(name);
                }
                None => self.title = None,
            }
        }
    }

    /// The whole state as an update of the entity. The SDK sends only what changed: the state,
    /// the media attributes cleared and then the title, the source, the source list, the volume
    /// and mute when known.
    #[must_use]
    pub fn update(&self) -> MediaPlayerUpdate {
        let mut update = MediaPlayerUpdate::new()
            .state(self.state.into())
            .clear_media();
        if let Some(title) = &self.title {
            update = update.title(title.clone());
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

/// The level in percent of the range, rounded, at most 100; `None` for a range of 0.
fn percent(volume: Volume) -> Option<u8> {
    if volume.max == 0 {
        return None;
    }
    let percent =
        (u64::from(volume.level) * 100 + u64::from(volume.max) / 2) / u64::from(volume.max);
    Some(u8::try_from(percent.min(100)).unwrap_or(100))
}

#[cfg(test)]
mod tests {
    use super::*;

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
            volume: Some(Volume { level, max, muted }),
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
