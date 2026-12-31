//! The Google Cast part of what the media-player entity shows (design D6 to D10 of the change
//! cast-media-info), and the requests of the Cast commands (its design D4). Pure: the view hands
//! in every Cast snapshot, the foreground app, the power and the end of Google Cast, each with the
//! time it read; nothing here reads a clock.
//!
//! - **Which session is shown** (D7): a session belongs to the app that was in the foreground
//!   when it was first seen, or to the app that comes to the foreground at most
//!   [`BINDING_GRACE`] later. It is shown while that app is in front and the TV is on.
//! - **The fields** (D6): title, artist, album, type, image, duration and the playback state of
//!   the shown session.
//! - **The position** (D8): reported at once when it does not follow from the last one reported,
//!   otherwise at most every [`POSITION_INTERVAL`].
//! - **The volume** (D9): while "Google Cast volume" is enabled and Google Cast can change it.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use std::time::{Duration, Instant, SystemTime};

use google_cast::api::{
    CastState, ControlType, Media, MediaStatus, Metadata, MetadataType, PlayerState as Player,
};
use tracing::debug;

use crate::adb::media::jumped;
use crate::apps::{Apps, Kind};
use crate::device::commands::{Command, VolumeChange};

/// How long after a Google Cast session was first seen an app that comes to the foreground
/// takes it over: a cast from a phone, where Google Cast reports before the TV reports the app.
pub const BINDING_GRACE: Duration = Duration::from_secs(3);

/// How far, in seconds, a position may be from the one that follows from the last report before
/// it is reported at once: the rule of the media of ADB as well (design D8 of the change
/// adb-features).
pub use crate::adb::media::POSITION_JUMP;

/// How often a position that follows is reported at most.
pub const POSITION_INTERVAL: Duration = Duration::from_secs(30);

/// A moment as the view reads it: the clock the Cast client stamps its status with, and the wall
/// clock of the driver's host.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Moment {
    /// The monotonic clock.
    pub instant: Instant,
    /// The wall clock.
    pub wall: SystemTime,
}

/// What the TV reports of its foreground, for the binding of a session.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Front {
    /// The package of the foreground app; `None` for none.
    pub app: Option<String>,
    /// Whether it is the home screen, the screensaver or another app.
    pub kind: Option<Kind>,
    /// The power the TV reported last.
    pub power: Option<bool>,
}

/// The playback state of a shown session (design D9).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Playback {
    /// `PLAYING`.
    Playing,
    /// `PAUSED`.
    Paused,
    /// `BUFFERING`.
    Buffering,
    /// `IDLE`, or a state the client does not know.
    On,
}

/// What Google Cast shows of its session, each field `None` when not reported.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Shown {
    /// The playback state; `None`: the state by app.
    pub state: Option<Playback>,
    /// The title, or the name of the Cast app; `None`: the name of the foreground app.
    pub title: Option<String>,
    /// The artist.
    pub artist: Option<String>,
    /// The album.
    pub album: Option<String>,
    /// The media type of the Integration API.
    pub media_type: Option<&'static str>,
    /// The address of the first image, as Google Cast reports it (design D11).
    pub image: Option<String>,
    /// The duration in whole seconds.
    pub duration: Option<u32>,
    /// The position in whole seconds and the time it was valid.
    pub position: Option<(u32, SystemTime)>,
}

/// A request to the Cast session (design D4).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum CastRequest {
    /// Seek to this position in seconds.
    Seek(f64),
    /// Set the volume to this level, from 0 to 1.
    SetVolume(f64),
    /// Mute or unmute.
    SetMuted(bool),
}

/// A session bound to an app (design D7).
#[derive(Debug, Clone, PartialEq)]
struct Binding {
    session: String,
    /// The package of the app it belongs to.
    app: Option<String>,
    first_seen: Instant,
}

/// The position reported last, with what it was reported with (design D8).
#[derive(Debug, Clone, PartialEq)]
struct Position {
    seconds: u32,
    /// The position as Google Cast reported it.
    exact: f64,
    taken: Instant,
    wall: SystemTime,
    state: Option<Player>,
    duration: Option<f64>,
    media_session: Option<i64>,
    metadata: Option<Metadata>,
}

/// The Google Cast part of the reducer. See the [module](self).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CastView {
    /// The last snapshot of the connected session; `None` without Google Cast.
    snapshot: Option<CastState>,
    binding: Option<Binding>,
    front: Front,
    position: Option<Position>,
    /// Whether "Google Cast volume" is enabled.
    volume_option: bool,
}

impl CastView {
    /// A view without Google Cast.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Whether "Google Cast volume" is enabled, from the entity configuration.
    pub fn set_volume_option(&mut self, enabled: bool) {
        self.volume_option = enabled;
    }

    /// A snapshot of the connected Cast session. A session first seen is bound to the app in the
    /// foreground; a new session id replaces the binding.
    pub fn cast(&mut self, state: &CastState, now: Moment) {
        self.snapshot = Some(state.clone());
        let session = state
            .receiver
            .as_ref()
            .and_then(|receiver| receiver.app.as_ref())
            .and_then(|app| app.session_id.clone());
        match (session, &self.binding) {
            (None, _) => self.binding = None,
            (Some(session), Some(binding)) if binding.session == session => {}
            (Some(session), _) => {
                debug!(session, app = ?self.front.app, "a Google Cast session is bound");
                self.binding = Some(Binding {
                    session,
                    app: self.front.app.clone(),
                    first_seen: now.instant,
                });
            }
        }
        self.follow(Some(now));
    }

    /// What the TV reports of its foreground and power, after every report. When another app
    /// comes to the foreground at most [`BINDING_GRACE`] after a session was first seen, the
    /// session belongs to that app. Without a time, the grace does not apply.
    pub fn front(&mut self, front: Front, now: Option<Moment>) {
        let changed = front.app != self.front.app;
        self.front = front;
        if changed
            && self.front.kind == Some(Kind::App)
            && let (Some(now), Some(binding)) = (now, self.binding.as_mut())
            && now.instant.saturating_duration_since(binding.first_seen) <= BINDING_GRACE
            && binding.app != self.front.app
        {
            debug!(
                session = binding.session,
                app = ?self.front.app,
                "a Google Cast session is bound to the app that came to the foreground"
            );
            binding.app.clone_from(&self.front.app);
        }
        self.follow(now);
    }

    /// Google Cast ended and is not re-opened at once (design D10): nothing of it is shown.
    pub fn lost(&mut self) {
        self.snapshot = None;
        self.binding = None;
        self.position = None;
    }

    /// Whether the session is shown: its app in front, the TV on (design D7).
    fn visible(&self) -> bool {
        let Some(binding) = &self.binding else {
            return false;
        };
        self.front.power == Some(true)
            && self.front.kind == Some(Kind::App)
            && self.front.app == binding.app
    }

    /// The media of the shown session, unless it is idle.
    fn media(&self) -> Option<&Media> {
        if !self.visible() {
            return None;
        }
        self.snapshot.as_ref()?.media.as_ref()
    }

    /// The media whose fields are shown: not idle (design D9).
    fn playing_media(&self) -> Option<&Media> {
        self.media()
            .filter(|media| media.status.player_state != Some(Player::Idle))
    }

    /// Takes the position of the snapshot when it does not follow from the one reported last,
    /// or the interval is over (design D8). A hidden or idle session forgets it, so that it is
    /// reported at once when it is shown again.
    fn follow(&mut self, now: Option<Moment>) {
        let Some(media) = self.playing_media().cloned() else {
            if self.position.take().is_some() {
                debug!("the Google Cast session is hidden");
            }
            return;
        };
        let (Some(now), Some(exact)) = (now, media.status.current_time) else {
            return;
        };
        if !exact.is_finite() || exact < 0.0 {
            return;
        }
        let status = &media.status;
        let state = player_state(status);
        let metadata = status.metadata.clone();
        let report = match &self.position {
            None => true,
            Some(last) => {
                let since = media.taken.saturating_duration_since(last.taken);
                let counts = last.state == Some(Player::Playing);
                last.state.as_ref() != state
                    || last.duration != status.duration
                    || last.media_session != status.media_session_id
                    || last.metadata != metadata
                    || jumped(last.exact, counts, since, exact)
                    || (since >= POSITION_INTERVAL && whole(exact) != last.seconds)
            }
        };
        if report {
            let age = now.instant.saturating_duration_since(media.taken);
            self.position = Some(Position {
                seconds: whole(exact),
                exact,
                taken: media.taken,
                wall: now.wall.checked_sub(age).unwrap_or(now.wall),
                state: state.cloned(),
                duration: status.duration,
                media_session: status.media_session_id,
                metadata,
            });
        }
    }

    /// What the shown session shows; `None` when nothing of Google Cast is shown. An idle session
    /// shows only the state `ON` (design D9).
    #[must_use]
    pub fn shown(&self, apps: &Apps) -> Option<Shown> {
        let media = self.media()?;
        let status = &media.status;
        let state = match player_state(status) {
            None => None,
            Some(Player::Playing) => Some(Playback::Playing),
            Some(Player::Paused) => Some(Playback::Paused),
            Some(Player::Buffering) => Some(Playback::Buffering),
            Some(Player::Idle | Player::Other(_)) => Some(Playback::On),
        };
        if status.player_state == Some(Player::Idle) {
            return Some(Shown {
                state,
                ..Shown::default()
            });
        }
        let metadata = status.metadata.as_ref();
        let title = metadata
            .and_then(|m| m.title.clone())
            .or_else(|| self.display_name(apps));
        Some(Shown {
            state,
            title,
            artist: metadata.and_then(|m| m.artist.clone()),
            album: metadata.and_then(|m| m.album_name.clone()),
            media_type: metadata.and_then(|m| m.metadata_type).map(media_type),
            image: metadata.and_then(|m| m.images.first().cloned()),
            duration: status
                .duration
                .filter(|d| d.is_finite() && *d >= 0.0)
                .map(whole),
            position: self.position.as_ref().map(|p| (p.seconds, p.wall)),
        })
    }

    /// Whether the shown session has a title of its own, and not only the name of its app: then
    /// it comes before what ADB tells of the app in front (design D8 of the change adb-features).
    #[must_use]
    pub fn has_title(&self) -> bool {
        let metadata = self
            .playing_media()
            .and_then(|m| m.status.metadata.as_ref());
        metadata.is_some_and(|metadata| metadata.title.is_some())
    }

    /// The name of the Cast app: the name of the package of that name in the app table, else as
    /// reported (`src/tv.py:380-382` of the Python driver).
    fn display_name(&self, apps: &Apps) -> Option<String> {
        let name = self
            .snapshot
            .as_ref()?
            .receiver
            .as_ref()?
            .app
            .as_ref()?
            .display_name
            .as_deref()?;
        Some(apps.package_name(name).unwrap_or(name).to_owned())
    }

    /// The volume in percent and the mute state while the Cast volume applies (design D9):
    /// "Google Cast volume" is enabled, Google Cast is connected and can change the volume.
    #[must_use]
    pub fn volume(&self) -> Option<(u8, Option<bool>)> {
        if !self.volume_option {
            return None;
        }
        let state = self.snapshot.as_ref()?;
        if !can_set_volume(state) {
            return None;
        }
        let volume = &state.receiver.as_ref()?.volume;
        let level = volume.level?;
        Some((percent(level), volume.muted))
    }
}

/// The state of the player as it is shown. One that plays at speed 0 loads: YouTube says so for a
/// second or two after a seek (#324), and the Remote would count on meanwhile. The rule of ADB as well
/// ([`crate::adb::media::Playing::of`]).
fn player_state(status: &MediaStatus) -> Option<&Player> {
    match &status.player_state {
        Some(Player::Playing) if status.playback_rate == Some(0.0) => Some(&Player::Buffering),
        state => state.as_ref(),
    }
}

/// Whether Google Cast can change the volume now: the receiver reports a level, and its control
/// type is not `fixed` (design D3, D9). The same condition decides where a volume command goes
/// and what the entity shows.
#[must_use]
pub fn can_set_volume(state: &CastState) -> bool {
    state.receiver.as_ref().is_some_and(|receiver| {
        receiver.volume.level.is_some_and(f64::is_finite)
            && receiver.volume.control_type != Some(ControlType::Fixed)
    })
}

/// The request of a Cast command, from the snapshot of the session at that moment (design D4):
/// a step from the level Google Cast reported last, kept within 0 and 100 percent; the mute
/// toggle from the mute state it reported, an unknown one counting as not muted. `None` for a
/// command that is not one of Google Cast, or a step without a reported level.
#[must_use]
pub fn request(command: &Command, state: &CastState) -> Option<CastRequest> {
    match command {
        Command::Seek(position) => Some(CastRequest::Seek(f64::from(*position))),
        Command::SetVolume(volume) => Some(CastRequest::SetVolume(f64::from(*volume) / 100.0)),
        Command::Volume { change, .. } => {
            let volume = &state.receiver.as_ref()?.volume;
            let step = match change {
                VolumeChange::MuteToggle => {
                    return Some(CastRequest::SetMuted(!volume.muted.unwrap_or(false)));
                }
                VolumeChange::Up(step) => i32::from(*step),
                VolumeChange::Down(step) => -i32::from(*step),
            };
            let level = volume.level.filter(|level| level.is_finite())?;
            let next = (i32::from(percent(level)) + step).clamp(0, 100);
            Some(CastRequest::SetVolume(f64::from(next) / 100.0))
        }
        Command::Key { .. }
        | Command::LaunchApp(_)
        | Command::LaunchShield { .. }
        | Command::Adb(_)
        | Command::Run(_)
        | Command::Hold(_)
        | Command::Release(_)
        | Command::Interrupted(_)
        | Command::Voice { .. } => None,
    }
}

/// A level from 0 to 1 in whole percent.
fn percent(level: f64) -> u8 {
    // Clamped to 0..=100 first: the cast cannot truncate.
    (level.clamp(0.0, 1.0) * 100.0).round() as u8
}

/// Whole seconds, rounded down.
fn whole(seconds: f64) -> u32 {
    // A float cast saturates; negative and not finite values are filtered before.
    seconds.floor() as u32
}

/// The media type of the Integration API for a Cast metadata type (design D6).
fn media_type(kind: MetadataType) -> &'static str {
    match kind {
        MetadataType::Movie => "movie",
        MetadataType::TvShow => "tv_show",
        MetadataType::MusicTrack => "music",
        MetadataType::Generic | MetadataType::Photo | MetadataType::Other(_) => "video",
    }
}

#[cfg(test)]
mod tests {
    use androidtv_remote::keycode::KeyCode;
    use google_cast::api::{App, MediaStatus, ReceiverStatus, Volume};

    use super::*;

    const YOUTUBE: &str = "com.google.android.youtube.tv";
    const SPOTIFY: &str = "com.spotify.tv.android";
    const HOME: &str = "com.google.android.apps.tv.launcherx";
    const SCREENSAVER: &str = "com.google.android.backdrop";

    /// A clock for the tests: starts at a fixed wall time.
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

        fn instant(&self) -> Instant {
            self.start + self.at
        }

        fn pass(&mut self, duration: Duration) {
            self.at += duration;
        }

        /// The wall time `ago` before now.
        fn wall_ago(&self, ago: Duration) -> SystemTime {
            self.wall + self.at - ago
        }
    }

    fn secs(s: u64) -> Duration {
        Duration::from_secs(s)
    }

    fn metadata(title: &str) -> Metadata {
        Metadata {
            metadata_type: Some(MetadataType::MusicTrack),
            title: Some(title.to_owned()),
            artist: Some("Artist".to_owned()),
            album_name: Some("Album".to_owned()),
            images: Vec::new(),
        }
    }

    fn status(state: Player, position: Option<f64>) -> MediaStatus {
        MediaStatus {
            player_state: Some(state),
            current_time: position,
            media_session_id: Some(1),
            duration: Some(215.4),
            metadata: Some(metadata("Song")),
            ..MediaStatus::default()
        }
    }

    /// A snapshot of session `session` with `media` taken at `taken`.
    fn snapshot(session: &str, media: Option<MediaStatus>, taken: Instant) -> CastState {
        CastState {
            receiver: Some(ReceiverStatus {
                app: Some(App {
                    app_id: Some("CC1AD845".to_owned()),
                    display_name: Some("Default Media Receiver".to_owned()),
                    session_id: Some(session.to_owned()),
                    transport_id: Some(format!("t-{session}")),
                    ..App::default()
                }),
                volume: Volume {
                    level: Some(0.4),
                    muted: Some(false),
                    control_type: Some(ControlType::Attenuation),
                    step_interval: Some(0.05),
                },
                ..ReceiverStatus::default()
            }),
            media: media.map(|status| Media {
                transport: format!("t-{session}"),
                session: session.to_owned(),
                taken,
                status,
            }),
        }
    }

    fn front(app: &str, apps: &Apps) -> Front {
        Front {
            app: Some(app.to_owned()),
            kind: Some(apps.kind(app)),
            power: Some(true),
        }
    }

    /// A view with `app` in front of a TV that is on.
    fn with_app(app: &str, clock: &Clock) -> (CastView, Apps) {
        let apps = Apps::built_in();
        let mut view = CastView::new();
        view.front(front(app, &apps), Some(clock.now()));
        (view, apps)
    }

    /// The view of a session `s1` of `app`, playing at `position`.
    fn playing(app: &str, position: f64, clock: &Clock) -> (CastView, Apps) {
        let (mut view, apps) = with_app(app, clock);
        let state = snapshot(
            "s1",
            Some(status(Player::Playing, Some(position))),
            clock.instant(),
        );
        view.cast(&state, clock.now());
        (view, apps)
    }

    // --- 2.1: the mapping -------------------------------------------------------------------

    /// "Song starts": 215.4 → 215.
    #[test]
    fn a_song_starts() {
        let clock = Clock::new();
        let (view, apps) = playing(SPOTIFY, 0.0, &clock);
        let shown = view.shown(&apps).expect("shown");
        assert_eq!(
            shown,
            Shown {
                state: Some(Playback::Playing),
                title: Some("Song".to_owned()),
                artist: Some("Artist".to_owned()),
                album: Some("Album".to_owned()),
                media_type: Some("music"),
                image: None,
                duration: Some(215),
                position: Some((0, clock.now().wall)),
            }
        );
    }

    /// #324: only a player that plays at speed 0 loads; a paused one stays paused, and one that tells no
    /// speed plays.
    #[test]
    fn playing_at_speed_0_is_buffering() {
        for (state, rate, expected) in [
            (Player::Playing, Some(0.0), Playback::Buffering),
            (Player::Playing, Some(1.0), Playback::Playing),
            (Player::Playing, None, Playback::Playing),
            (Player::Paused, Some(0.0), Playback::Paused),
        ] {
            let clock = Clock::new();
            let (mut view, apps) = with_app(SPOTIFY, &clock);
            let status = MediaStatus {
                playback_rate: rate,
                ..status(state, Some(1.0))
            };
            view.cast(&snapshot("s1", Some(status), clock.instant()), clock.now());
            let shown = view.shown(&apps).and_then(|shown| shown.state);
            assert_eq!(shown, Some(expected), "{rate:?}");
        }
    }

    /// "Next item without an album": the client replaced the metadata as a whole.
    #[test]
    fn the_next_item_without_an_album() {
        let mut clock = Clock::new();
        let (mut view, apps) = playing(SPOTIFY, 200.0, &clock);
        clock.pass(secs(20));
        let mut next = status(Player::Playing, Some(0.0));
        next.metadata = Some(Metadata {
            album_name: None,
            ..metadata("Next")
        });
        view.cast(&snapshot("s1", Some(next), clock.instant()), clock.now());
        let shown = view.shown(&apps).expect("shown");
        assert_eq!(shown.title.as_deref(), Some("Next"));
        assert_eq!(shown.album, None);
        assert_eq!(shown.artist.as_deref(), Some("Artist"));
    }

    /// "A report with the position only": the client kept the rest; no position without one.
    #[test]
    fn a_report_with_the_position_only_keeps_the_rest() {
        let mut clock = Clock::new();
        let (mut view, apps) = playing(SPOTIFY, 10.0, &clock);
        let before = view.shown(&apps).expect("shown");
        clock.pass(secs(1));
        // No current time: no position change.
        let mut without = status(Player::Playing, None);
        without.current_time = None;
        view.cast(&snapshot("s1", Some(without), clock.instant()), clock.now());
        assert_eq!(view.shown(&apps), Some(before));
    }

    /// "Music" and every metadata type, an absent one without a value.
    #[test]
    fn every_metadata_type_has_its_media_type() {
        let clock = Clock::new();
        for (kind, expected) in [
            (Some(MetadataType::Generic), Some("video")),
            (Some(MetadataType::Movie), Some("movie")),
            (Some(MetadataType::TvShow), Some("tv_show")),
            (Some(MetadataType::MusicTrack), Some("music")),
            (Some(MetadataType::Photo), Some("video")),
            (Some(MetadataType::Other(7)), Some("video")),
            (None, None),
        ] {
            let (mut view, apps) = with_app(YOUTUBE, &clock);
            let mut media = status(Player::Playing, Some(1.0));
            media.metadata = Some(Metadata {
                metadata_type: kind,
                ..metadata("x")
            });
            view.cast(&snapshot("s1", Some(media), clock.instant()), clock.now());
            let shown = view.shown(&apps).expect("shown");
            assert_eq!(shown.media_type, expected, "{kind:?}");
        }
    }

    #[test]
    fn a_duration_that_is_absent_or_not_finite_is_none() {
        let clock = Clock::new();
        for (duration, expected) in [
            (Some(215.4), Some(215)),
            (Some(59.99), Some(59)),
            (None, None),
            (Some(f64::NAN), None),
            (Some(f64::INFINITY), None),
            (Some(-1.0), None),
        ] {
            let (mut view, apps) = with_app(YOUTUBE, &clock);
            let mut media = status(Player::Playing, Some(1.0));
            media.duration = duration;
            view.cast(&snapshot("s1", Some(media), clock.instant()), clock.now());
            assert_eq!(view.shown(&apps).expect("shown").duration, expected);
        }
    }

    /// The title fallback: the Cast app's name, looked up exactly in the package names.
    #[test]
    fn a_title_falls_back_to_the_name_of_the_cast_app() {
        let clock = Clock::new();
        for (display, expected) in [
            (Some("com.netflix.ninja"), Some("Netflix")),
            (
                Some("Default Media Receiver"),
                Some("Default Media Receiver"),
            ),
            (None, None),
        ] {
            let (mut view, apps) = with_app(YOUTUBE, &clock);
            let mut media = status(Player::Playing, Some(1.0));
            media.metadata = Some(Metadata {
                title: None,
                ..metadata("x")
            });
            let mut state = snapshot("s1", Some(media), clock.instant());
            if let Some(app) = state.receiver.as_mut().and_then(|r| r.app.as_mut()) {
                app.display_name = display.map(str::to_owned);
            }
            view.cast(&state, clock.now());
            let shown = view.shown(&apps).expect("shown");
            assert_eq!(shown.title.as_deref(), expected, "{display:?}");
        }
    }

    // --- 2.2: the binding -------------------------------------------------------------------

    /// "Switched to another app" and "Back to the first app".
    #[test]
    fn a_session_is_shown_only_with_its_app() {
        let mut clock = Clock::new();
        let (mut view, apps) = playing(YOUTUBE, 10.0, &clock);
        assert!(view.shown(&apps).is_some());
        clock.pass(secs(10));
        view.front(front(SPOTIFY, &apps), Some(clock.now()));
        assert_eq!(view.shown(&apps), None, "hidden behind the other app");
        // The session still reports.
        clock.pass(secs(1));
        let state = snapshot(
            "s1",
            Some(status(Player::Playing, Some(21.0))),
            clock.instant(),
        );
        view.cast(&state, clock.now());
        assert_eq!(view.shown(&apps), None);
        clock.pass(secs(5));
        view.front(front(YOUTUBE, &apps), Some(clock.now()));
        let shown = view.shown(&apps).expect("shown again");
        assert_eq!(shown.title.as_deref(), Some("Song"));
    }

    /// "Cast from a phone": the session reported 1 s before the app.
    #[test]
    fn a_cast_from_a_phone_belongs_to_the_app_that_follows() {
        let mut clock = Clock::new();
        let (mut view, apps) = with_app(HOME, &clock);
        let state = snapshot(
            "s1",
            Some(status(Player::Playing, Some(0.0))),
            clock.instant(),
        );
        view.cast(&state, clock.now());
        assert_eq!(view.shown(&apps), None, "the home screen shows no media");
        clock.pass(secs(1));
        view.front(front(YOUTUBE, &apps), Some(clock.now()));
        assert!(view.shown(&apps).is_some());
    }

    #[test]
    fn a_session_seen_more_than_3_seconds_before_an_app_change_stays_with_the_app_before() {
        let mut clock = Clock::new();
        let (mut view, apps) = playing(YOUTUBE, 0.0, &clock);
        clock.pass(Duration::from_millis(3500));
        view.front(front(SPOTIFY, &apps), Some(clock.now()));
        assert_eq!(view.shown(&apps), None);
        view.front(front(YOUTUBE, &apps), Some(clock.now()));
        assert!(view.shown(&apps).is_some());
        // Within the grace it would have gone with the app.
        let clock = Clock::new();
        let (mut view, apps) = playing(YOUTUBE, 0.0, &clock);
        view.front(front(SPOTIFY, &apps), Some(clock.now()));
        assert!(view.shown(&apps).is_some());
    }

    #[test]
    fn a_new_session_id_replaces_the_binding() {
        let mut clock = Clock::new();
        let (mut view, apps) = playing(YOUTUBE, 0.0, &clock);
        clock.pass(secs(60));
        view.front(front(SPOTIFY, &apps), Some(clock.now()));
        assert_eq!(view.shown(&apps), None);
        let state = snapshot(
            "s2",
            Some(status(Player::Playing, Some(0.0))),
            clock.instant(),
        );
        view.cast(&state, clock.now());
        assert!(view.shown(&apps).is_some(), "the new session is Spotify's");
        clock.pass(secs(10));
        view.front(front(YOUTUBE, &apps), Some(clock.now()));
        assert_eq!(view.shown(&apps), None, "not YouTube's any more");
    }

    #[test]
    fn home_screen_screensaver_and_off_hide_the_session_until_it_returns() {
        let mut clock = Clock::new();
        let (mut view, apps) = playing(YOUTUBE, 0.0, &clock);
        clock.pass(secs(10));
        for hiding in [HOME, SCREENSAVER] {
            view.front(front(hiding, &apps), Some(clock.now()));
            assert_eq!(view.shown(&apps), None, "{hiding}");
            view.front(front(YOUTUBE, &apps), Some(clock.now()));
            assert!(view.shown(&apps).is_some(), "back from {hiding}");
        }
        let off = Front {
            power: Some(false),
            ..front(YOUTUBE, &apps)
        };
        view.front(off, Some(clock.now()));
        assert_eq!(view.shown(&apps), None, "the TV is off");
        view.front(front(YOUTUBE, &apps), Some(clock.now()));
        assert!(view.shown(&apps).is_some());
    }

    // --- 2.3: the position ------------------------------------------------------------------

    /// Feeds reports each second for `seconds`, playing on from `start`, and returns the times of
    /// the positions reported.
    fn reports_each_second(
        view: &mut CastView,
        clock: &mut Clock,
        start: f64,
        seconds: u64,
    ) -> Vec<u32> {
        let mut reported = Vec::new();
        let mut last = view.position.clone();
        for n in 1..=seconds {
            clock.pass(secs(1));
            let position = start + n as f64;
            let state = snapshot(
                "s1",
                Some(status(Player::Playing, Some(position))),
                clock.instant(),
            );
            view.cast(&state, clock.now());
            if view.position != last {
                reported.push(position as u32);
                last = view.position.clone();
            }
        }
        reported
    }

    /// "Continuous playback": a report every second, a position every 30 s.
    #[test]
    fn continuous_playback_reports_every_30_seconds() {
        let mut clock = Clock::new();
        let (mut view, _) = playing(YOUTUBE, 0.0, &clock);
        let reported = reports_each_second(&mut view, &mut clock, 0.0, 60);
        assert_eq!(reported, [30, 60]);
    }

    /// "Paused": the same position is never reported again.
    #[test]
    fn a_paused_position_is_reported_once() {
        let mut clock = Clock::new();
        let (mut view, apps) = playing(YOUTUBE, 100.0, &clock);
        clock.pass(secs(5));
        let paused = snapshot(
            "s1",
            Some(status(Player::Paused, Some(105.0))),
            clock.instant(),
        );
        view.cast(&paused, clock.now());
        let shown = view.shown(&apps).expect("shown");
        assert_eq!(shown.state, Some(Playback::Paused));
        assert_eq!(shown.position, Some((105, clock.now().wall)));
        let first = view.position.clone();
        for _ in 0..60 {
            clock.pass(secs(1));
            let state = snapshot(
                "s1",
                Some(status(Player::Paused, Some(105.0))),
                clock.instant(),
            );
            view.cast(&state, clock.now());
        }
        assert_eq!(view.position, first);
    }

    /// "Seek on the TV" and "Playback goes on".
    #[test]
    fn a_jump_is_reported_at_once_and_playback_that_goes_on_is_not() {
        let mut clock = Clock::new();
        let (mut view, apps) = playing(YOUTUBE, 600.0, &clock);
        clock.pass(secs(10));
        let on = snapshot(
            "s1",
            Some(status(Player::Playing, Some(610.0))),
            clock.instant(),
        );
        view.cast(&on, clock.now());
        let reported = clock.wall_ago(secs(10));
        assert_eq!(
            view.shown(&apps).expect("shown").position,
            Some((600, reported))
        );
        let jump = snapshot(
            "s1",
            Some(status(Player::Playing, Some(670.0))),
            clock.instant(),
        );
        view.cast(&jump, clock.now());
        assert_eq!(
            view.shown(&apps).expect("shown").position,
            Some((670, clock.now().wall))
        );
    }

    /// "Next item": position 0 with the next title.
    #[test]
    fn the_next_item_is_reported_at_once() {
        let mut clock = Clock::new();
        let (mut view, apps) = playing(SPOTIFY, 100.0, &clock);
        clock.pass(secs(5));
        let mut next = status(Player::Playing, Some(0.0));
        next.metadata = Some(metadata("Next"));
        view.cast(&snapshot("s1", Some(next), clock.instant()), clock.now());
        let shown = view.shown(&apps).expect("shown");
        assert_eq!(shown.position, Some((0, clock.now().wall)));
        assert_eq!(shown.title.as_deref(), Some("Next"));
    }

    #[test]
    fn a_change_of_state_duration_or_media_session_is_reported_at_once() {
        let changes: [fn(&mut MediaStatus); 3] = [
            |s| s.player_state = Some(Player::Buffering),
            |s| s.duration = Some(300.0),
            |s| s.media_session_id = Some(2),
        ];
        for change in changes {
            let mut clock = Clock::new();
            let (mut view, _) = playing(YOUTUBE, 100.0, &clock);
            clock.pass(secs(2));
            let mut changed = status(Player::Playing, Some(102.0));
            change(&mut changed);
            view.cast(&snapshot("s1", Some(changed), clock.instant()), clock.now());
            assert_eq!(view.position.as_ref().map(|p| p.seconds), Some(102));
        }
    }

    /// The time of a position is the wall time of `taken`, not of the call.
    #[test]
    fn the_time_of_a_position_is_when_it_was_taken() {
        let mut clock = Clock::new();
        let (mut view, apps) = with_app(YOUTUBE, &clock);
        let taken = clock.instant();
        let wall_taken = clock.now().wall;
        clock.pass(Duration::from_millis(750));
        let state = snapshot("s1", Some(status(Player::Playing, Some(42.9))), taken);
        view.cast(&state, clock.now());
        assert_eq!(
            view.shown(&apps).expect("shown").position,
            Some((42, wall_taken))
        );
    }

    #[test]
    fn a_session_shown_again_reports_its_position_at_once() {
        let mut clock = Clock::new();
        let (mut view, apps) = playing(YOUTUBE, 100.0, &clock);
        clock.pass(secs(10));
        view.front(front(SPOTIFY, &apps), Some(clock.now()));
        clock.pass(secs(5));
        let state = snapshot(
            "s1",
            Some(status(Player::Playing, Some(115.0))),
            clock.instant(),
        );
        view.cast(&state, clock.now());
        clock.pass(secs(2));
        view.front(front(YOUTUBE, &apps), Some(clock.now()));
        assert_eq!(
            view.shown(&apps).expect("shown").position,
            Some((115, clock.wall_ago(secs(2))))
        );
    }

    // --- 2.4: the playback state and the volume ---------------------------------------------

    /// "Playback ended": idle shows `ON` and no media; the next item shows again.
    #[test]
    fn idle_hides_the_media_until_the_session_reports_media_again() {
        let mut clock = Clock::new();
        let (mut view, apps) = playing(YOUTUBE, 100.0, &clock);
        clock.pass(secs(1));
        let idle = snapshot("s1", Some(status(Player::Idle, Some(0.0))), clock.instant());
        view.cast(&idle, clock.now());
        assert_eq!(
            view.shown(&apps),
            Some(Shown {
                state: Some(Playback::On),
                ..Shown::default()
            })
        );
        clock.pass(secs(1));
        let again = snapshot(
            "s1",
            Some(status(Player::Playing, Some(0.0))),
            clock.instant(),
        );
        view.cast(&again, clock.now());
        let shown = view.shown(&apps).expect("shown");
        assert_eq!(shown.title.as_deref(), Some("Song"));
        assert_eq!(shown.position, Some((0, clock.now().wall)));
    }

    #[test]
    fn each_player_state_has_its_playback_state() {
        let clock = Clock::new();
        for (state, expected) in [
            (Some(Player::Playing), Some(Playback::Playing)),
            (Some(Player::Paused), Some(Playback::Paused)),
            (Some(Player::Buffering), Some(Playback::Buffering)),
            (
                Some(Player::Other("LOADING".to_owned())),
                Some(Playback::On),
            ),
            (None, None),
        ] {
            let (mut view, apps) = with_app(YOUTUBE, &clock);
            let mut media = status(Player::Playing, Some(1.0));
            media.player_state = state.clone();
            view.cast(&snapshot("s1", Some(media), clock.instant()), clock.now());
            assert_eq!(
                view.shown(&apps).expect("shown").state,
                expected,
                "{state:?}"
            );
        }
    }

    /// "Set through Google Cast", "Changed with the TV's own remote".
    #[test]
    fn the_cast_volume_is_reported_while_it_applies() {
        let clock = Clock::new();
        let (mut view, _) = playing(YOUTUBE, 0.0, &clock);
        assert_eq!(view.volume(), None, "without the option");
        view.set_volume_option(true);
        assert_eq!(view.volume(), Some((40, Some(false))));
        for (level, expected) in [(0.3, 30), (0.55, 55), (0.554, 55), (1.0, 100)] {
            let mut state = snapshot("s1", None, clock.instant());
            if let Some(receiver) = state.receiver.as_mut() {
                receiver.volume.level = Some(level);
                receiver.volume.muted = Some(true);
            }
            view.cast(&state, clock.now());
            assert_eq!(view.volume(), Some((expected, Some(true))), "{level}");
        }
        // `fixed` and no level do not apply.
        let mut fixed = snapshot("s1", None, clock.instant());
        if let Some(receiver) = fixed.receiver.as_mut() {
            receiver.volume.control_type = Some(ControlType::Fixed);
        }
        assert!(!can_set_volume(&fixed));
        view.cast(&fixed, clock.now());
        assert_eq!(view.volume(), None);
        let mut none = snapshot("s1", None, clock.instant());
        if let Some(receiver) = none.receiver.as_mut() {
            receiver.volume.level = None;
        }
        assert!(!can_set_volume(&none));
        view.cast(&none, clock.now());
        assert_eq!(view.volume(), None);
        assert!(!can_set_volume(&CastState::default()));
    }

    /// "Google Cast cannot be re-established": after `lost()` nothing of Google Cast is shown.
    #[test]
    fn nothing_is_shown_after_google_cast_is_lost() {
        let clock = Clock::new();
        let (mut view, apps) = playing(SPOTIFY, 10.0, &clock);
        view.set_volume_option(true);
        assert!(view.volume().is_some());
        view.lost();
        assert_eq!(view.shown(&apps), None);
        assert_eq!(view.volume(), None);
    }

    // --- 2.5: the media image ---------------------------------------------------------------

    #[test]
    fn the_image_is_the_first_one_as_reported() {
        let clock = Clock::new();
        let plex = "https://192.0.2.5:32400/photo/:/transcode?width=1920&height=1080&url=%2Flibrary%2Fmetadata%2F1%2Fthumb&X-Plex-Token=abc";
        for (images, expected) in [
            (
                vec!["http://a/1.jpg", "http://a/2.jpg"],
                Some("http://a/1.jpg"),
            ),
            (vec![plex], Some(plex)),
            (Vec::new(), None),
        ] {
            let (mut view, apps) = with_app(YOUTUBE, &clock);
            let mut media = status(Player::Playing, Some(1.0));
            media.metadata = Some(Metadata {
                images: images.iter().map(|i| (*i).to_owned()).collect(),
                ..metadata("x")
            });
            view.cast(&snapshot("s1", Some(media), clock.instant()), clock.now());
            let shown = view.shown(&apps).expect("shown");
            assert_eq!(shown.image.as_deref(), expected);
        }
        // A hidden session has none.
        let mut clock = Clock::new();
        let (mut view, apps) = with_app(YOUTUBE, &clock);
        let mut media = status(Player::Playing, Some(1.0));
        media.metadata = Some(Metadata {
            images: vec!["http://a/1.jpg".to_owned()],
            ..metadata("x")
        });
        view.cast(&snapshot("s1", Some(media), clock.instant()), clock.now());
        assert!(view.shown(&apps).is_some_and(|shown| shown.image.is_some()));
        clock.pass(secs(10));
        view.front(front(SPOTIFY, &apps), Some(clock.now()));
        assert_eq!(view.shown(&apps), None);
    }

    // --- 2.6: the requests ------------------------------------------------------------------

    fn volume_state(level: Option<f64>, muted: Option<bool>) -> CastState {
        let mut state = snapshot("s1", None, Instant::now());
        if let Some(receiver) = state.receiver.as_mut() {
            receiver.volume.level = level;
            receiver.volume.muted = muted;
        }
        state
    }

    fn volume(change: VolumeChange) -> Command {
        Command::Volume {
            change,
            key: "VOLUME_UP".parse::<KeyCode>().expect("a key"),
        }
    }

    #[test]
    fn the_requests_of_the_cast_commands() {
        let state = volume_state(Some(0.4), Some(false));
        assert_eq!(
            request(&Command::Seek(600), &state),
            Some(CastRequest::Seek(600.0))
        );
        assert_eq!(
            request(&Command::SetVolume(30), &state),
            Some(CastRequest::SetVolume(0.3))
        );
        for (level, change, expected) in [
            (0.4, VolumeChange::Up(5), 0.45),
            (0.95, VolumeChange::Up(10), 1.0),
            (0.03, VolumeChange::Down(5), 0.0),
            (0.45, VolumeChange::Up(5), 0.5),
            (0.5, VolumeChange::Down(10), 0.4),
        ] {
            let state = volume_state(Some(level), Some(false));
            assert_eq!(
                request(&volume(change), &state),
                Some(CastRequest::SetVolume(expected)),
                "{level} {change:?}"
            );
        }
        // Mute toggle from the reported state; unknown counts as not muted (D-PV-3).
        for (muted, expected) in [(Some(true), false), (Some(false), true), (None, true)] {
            let state = volume_state(Some(0.4), muted);
            assert_eq!(
                request(&volume(VolumeChange::MuteToggle), &state),
                Some(CastRequest::SetMuted(expected)),
                "{muted:?}"
            );
        }
        // A step without a level; a command of the remote service.
        let without = volume_state(None, Some(false));
        assert_eq!(request(&volume(VolumeChange::Up(5)), &without), None);
        assert_eq!(request(&Command::LaunchApp("x".to_owned()), &state), None);
    }
}
