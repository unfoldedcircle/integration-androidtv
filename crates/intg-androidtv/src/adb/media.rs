//! What a TV with ADB plays (design D8 of the change adb-features): the media sessions the helper
//! program reports, which of them is shown, and what it shows. Pure: the keeper hands in every
//! session with the moment its line arrived; nothing here reads a clock.
//!
//! - **Which session**: one of the app in front. Of several, the one that gets the media keys, then
//!   one that plays, then the first in the TV's order. So the paused session of a music app behind
//!   another app is not shown, without a list of names.
//! - **What it shows**: [`Playing`] says which playback states are shown at all. Title, artist,
//!   album, duration, position and artwork are shown only with a title; without one the session
//!   gives its state alone.
//! - **The position** is the one at the moment of the line. It is reported again when the media,
//!   the state or the duration changes, or when it does not follow from the one reported last
//!   ([`jumped`], the rule of Google Cast). A state an app repeats ends here.
//! - **The artwork** ([`Covers`]): the last image that was loaded, and what the TV did not give.
//! - **Between two titles** ([`Bridge`]) what was shown stays for a moment.
//!
//! Titles, artists and albums are never logged; the `Debug` output of [`Media`] leaves them out.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use std::fmt;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use adb_client::PlaybackState;
use adb_client::helper::{Artwork, Image, ImageHash, MediaSession, SessionId};

/// The most sessions that are kept: as many as the helper reports.
pub const MAX_SESSIONS: usize = 8;

/// How far, in seconds, a position may be from the one that follows from the last report before
/// it is reported at once.
pub const POSITION_JUMP: f64 = 5.0;

/// How long what is shown stays when its app tells no title any more. YouTube on a Sony TV ends its
/// session at the next video, and has the title of the new one 0.85 s later.
pub const TITLE_GAP: Duration = Duration::from_secs(2);

/// Whether the position `position` does not follow from the position `last` that was reported
/// `since` ago: it is more than [`POSITION_JUMP`] away from where the Remote is by now, which
/// counts on only while `counts` (the media plays). Positions in seconds.
#[must_use]
pub fn jumped(last: f64, counts: bool, since: Duration, position: f64) -> bool {
    let expected = if counts {
        last + since.as_secs_f64()
    } else {
        last
    };
    (position - expected).abs() > POSITION_JUMP
}

/// The playback state of a session that is shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Playing {
    /// `PLAYING`: playing, fast forwarding, rewinding.
    Playing,
    /// `PAUSED`.
    Paused,
    /// `BUFFERING`: buffering, connecting, skipping, and playing with speed 0, as an app says
    /// while it loads.
    Buffering,
}

impl Playing {
    /// How a session in the state `state` that moves on with `speed` is shown; `None` for one
    /// that is not shown: stopped, without a state, failed, or in a state that is not known.
    #[must_use]
    pub fn of(state: PlaybackState, speed: Option<f32>) -> Option<Self> {
        match state {
            PlaybackState::Playing if speed == Some(0.0) => Some(Self::Buffering),
            PlaybackState::Playing | PlaybackState::FastForwarding | PlaybackState::Rewinding => {
                Some(Self::Playing)
            }
            PlaybackState::Paused => Some(Self::Paused),
            PlaybackState::Buffering
            | PlaybackState::Connecting
            | PlaybackState::SkippingToPrevious
            | PlaybackState::SkippingToNext
            | PlaybackState::SkippingToQueueItem => Some(Self::Buffering),
            _ => None,
        }
    }
}

/// What the shown session shows.
#[derive(Clone, PartialEq)]
pub struct Media {
    /// The package of the app the session belongs to.
    pub package: String,
    /// The helper's number of the session, by which its artwork is asked for.
    pub session: SessionId,
    /// The playback state.
    pub state: Playing,
    /// The title; `None` for a session that gives only its state. Everything below is `None`
    /// then.
    pub title: Option<String>,
    /// The artist.
    pub artist: Option<String>,
    /// The album.
    pub album: Option<String>,
    /// The duration in whole seconds.
    pub duration: Option<u32>,
    /// The position in whole seconds and the time it was valid.
    pub position: Option<(u32, SystemTime)>,
    /// The artwork the helper holds for the session.
    pub artwork: Option<Artwork>,
}

/// Never prints the title, the artist and the album (design D14).
impl fmt::Debug for Media {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Media")
            .field("package", &self.package)
            .field("session", &self.session)
            .field("state", &self.state)
            .field("title", &self.title.is_some())
            .field("artist", &self.artist.is_some())
            .field("album", &self.album.is_some())
            .field("duration", &self.duration)
            .field("position", &self.position)
            .field("artwork", &self.artwork)
            .finish()
    }
}

/// The artwork of the shown session: an image of the TV, named by its hash. Two of one hash are
/// the same image.
#[derive(Clone)]
pub struct Art(Arc<Image>);

impl Art {
    /// The image `image` of the helper.
    #[must_use]
    pub fn new(image: Image) -> Self {
        Self(Arc::new(image))
    }

    /// The hash of the image.
    #[must_use]
    pub fn hash(&self) -> ImageHash {
        self.0.hash
    }

    /// The image.
    #[must_use]
    pub fn image(&self) -> &Image {
        &self.0
    }
}

impl PartialEq for Art {
    fn eq(&self, other: &Self) -> bool {
        self.0.hash == other.0.hash
    }
}

impl Eq for Art {}

impl fmt::Debug for Art {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Art({}, {} bytes)", self.0.hash, self.0.bytes.len())
    }
}

/// The artwork of the shown session (design D8): the last image that was loaded, and the one the TV
/// did not give. It says which image is asked of the TV next.
///
/// An image the TV did not give is not asked for again while its session names it: asking again
/// because it was not given would never end. It is asked for with another session that names it,
/// and when its session names it again after the TV gave another image.
#[derive(Debug, Default)]
pub struct Covers {
    held: Option<Art>,
    /// The app whose shown media had the held image last: only there it stays while the next one
    /// comes, also that of another session, as at the next video of an app that starts one for it.
    stays: Option<String>,
    /// The image the TV did not give last, and the session it was asked for.
    refused: Option<(SessionId, ImageHash)>,
}

impl Covers {
    /// The image to ask the TV for: the one `media` names, unless it is held or the TV did not
    /// give it for this session.
    #[must_use]
    pub fn missing(&self, media: Option<&Media>) -> Option<(SessionId, ImageHash)> {
        let media = media?;
        let hash = media.artwork?.hash;
        let is_held = self.held.as_ref().is_some_and(|art| art.hash() == hash);
        let is_refused = self.refused == Some((media.session, hash));
        (!is_held && !is_refused).then_some((media.session, hash))
    }

    /// The image that is shown for `media`: the one it names, or while that one is `coming` the
    /// one before of the same app, so that the image of the app does not show between two songs.
    #[must_use]
    pub fn of(&self, media: &Media, coming: bool) -> Option<Art> {
        let wanted = media.artwork?.hash;
        let art = self.held.as_ref()?;
        let stays = coming && self.stays.as_deref() == Some(media.package.as_str());
        (art.hash() == wanted || stays).then(|| art.clone())
    }

    /// `media` is shown now, with an image that is `coming` or not. The held image stays for the
    /// next song only while the app goes from one image to the next: not after a song without one.
    pub fn follow(&mut self, media: Option<&Media>, coming: bool) {
        self.stays = media
            .filter(|media| self.of(media, coming).is_some())
            .map(|media| media.package.clone());
    }

    /// The TV gave an image: it is held in place of the one before.
    pub fn loaded(&mut self, image: Image) {
        self.held = Some(Art::new(image));
        self.refused = None;
    }

    /// The TV did not give the image `hash` of `session`: too large, gone by the time it was
    /// asked for, or the request failed.
    pub fn refused(&mut self, session: SessionId, hash: ImageHash) {
        self.refused = Some((session, hash));
    }

    /// The session `session` is no longer active: what was not given for it is forgotten, for a
    /// session that gets its number later.
    pub fn gone(&mut self, session: SessionId) {
        self.refused.take_if(|(refused, _)| *refused == session);
    }

    /// Forgets everything: the helper ended.
    pub fn clear(&mut self) {
        *self = Self::default();
    }
}

/// Keeps what was shown last while the app in front has no title, or no playback that is shown, for a
/// moment, at most [`TITLE_GAP`]: the next video of an app that ends its session for it. Without it the name and
/// the image of the app would show between two videos.
///
/// It stays as it was, its state and position included. The price: when playback ends and the app
/// stays in front, the entity shows that so much later.
#[derive(Debug, Default)]
pub struct Bridge {
    /// What was shown last with a title.
    last: Option<Media>,
    /// Until when it stays, once the title is gone.
    until: Option<Instant>,
}

impl Bridge {
    /// What is shown at `now` while the app `app` is in front, whose sessions give `shown`
    /// ([`Sessions::shown`]). Another app, the home screen, an input and a standby (`app` is
    /// another one or `None`) end what stayed at once.
    pub fn over(&mut self, app: Option<&str>, shown: Option<Media>, now: Instant) -> Option<Media> {
        if shown.as_ref().is_some_and(|media| media.title.is_some()) {
            self.last.clone_from(&shown);
            self.until = None;
            return shown;
        }
        let of_app = self
            .last
            .as_ref()
            .filter(|last| Some(last.package.as_str()) == app);
        if let Some(last) = of_app
            && now < *self.until.get_or_insert(now + TITLE_GAP)
        {
            return Some(last.clone());
        }
        self.clear();
        shown
    }

    /// When what stays ends, if it does.
    #[must_use]
    pub fn deadline(&self) -> Option<Instant> {
        self.until
    }

    /// Forgets what was shown: the helper ended.
    pub fn clear(&mut self) {
        *self = Self::default();
    }
}

/// The moment a line of the helper arrived: the monotonic clock and the wall clock.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Arrived {
    /// The monotonic clock.
    pub instant: Instant,
    /// The wall clock.
    pub wall: SystemTime,
}

/// A session as the helper told it last.
#[derive(Debug, Clone)]
struct Held {
    session: MediaSession,
    arrived: Arrived,
}

/// The position reported last, with what it was reported with.
#[derive(Clone, PartialEq)]
struct Reported {
    session: SessionId,
    state: PlaybackState,
    title: String,
    artist: Option<String>,
    album: Option<String>,
    duration: Option<u32>,
    /// The position in seconds, as the session had it.
    exact: f64,
    /// Whether the Remote counts on from it.
    counts: bool,
    arrived: Arrived,
}

/// Never prints the title, the artist and the album (design D14).
impl fmt::Debug for Reported {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Reported")
            .field("session", &self.session)
            .field("state", &self.state)
            .field("duration", &self.duration)
            .field("exact", &self.exact)
            .field("arrived", &self.arrived)
            .finish_non_exhaustive()
    }
}

/// The media sessions of a TV, and what was reported of the shown one. See the [module](self).
#[derive(Debug, Default)]
pub struct Sessions {
    held: Vec<Held>,
    reported: Option<Reported>,
}

impl Sessions {
    /// The helper told the whole state of a session, in a line that arrived at `arrived`. A
    /// further session than [`MAX_SESSIONS`] replaces the last one in the TV's order, or is left
    /// out if it comes after them all. Whether the session is new or in another playback state
    /// than before, for the log.
    pub fn told(&mut self, session: MediaSession, arrived: Arrived) -> bool {
        let held = Held { session, arrived };
        if let Some(known) = self
            .held
            .iter_mut()
            .find(|h| h.session.id == held.session.id)
        {
            let changed = known.session.state != held.session.state;
            *known = held;
            return changed;
        }
        if self.held.len() < MAX_SESSIONS {
            self.held.push(held);
            return true;
        }
        let last = self.held.iter_mut().max_by_key(|h| h.session.rank);
        if let Some(last) = last.filter(|last| last.session.rank > held.session.rank) {
            *last = held;
        }
        true
    }

    /// The session is no longer active.
    pub fn gone(&mut self, session: SessionId) {
        self.held.retain(|held| held.session.id != session);
    }

    /// Forgets every session: the helper ended, or events of it were missed.
    pub fn clear(&mut self) {
        self.held.clear();
        self.reported = None;
    }

    /// How many sessions are kept.
    #[must_use]
    pub fn len(&self) -> usize {
        self.held.len()
    }

    /// Whether no session is kept.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.held.is_empty()
    }

    /// What is shown while the app `app` is in front; `None` for no app whose media may be shown
    /// (the home screen, the screensaver, an input, a TV that is not in use), without a session of
    /// the app, and for a session in a state that is not shown. The same sessions give the same
    /// answer: a position is taken anew only when it has to be reported.
    pub fn shown(&mut self, app: Option<&str>) -> Option<Media> {
        let shown = app.and_then(|app| self.of(app)).and_then(|held| {
            let session = &held.session;
            let speed = session.position.map(|position| position.speed());
            Some((held.clone(), Playing::of(session.state, speed)?))
        });
        let Some((held, state)) = shown else {
            self.reported = None;
            return None;
        };
        let Held { session, arrived } = held;
        let mut media = Media {
            package: session.package.clone(),
            session: session.id,
            state,
            title: None,
            artist: None,
            album: None,
            duration: None,
            position: None,
            artwork: None,
        };
        let Some(title) = text(session.title.as_deref()) else {
            // Only the state: the entity shows the name of the app.
            self.reported = None;
            return Some(media);
        };
        media.artist = text(session.artist.as_deref());
        media.album = text(session.album.as_deref());
        media.duration = session.duration.and_then(whole).filter(|secs| *secs > 0);
        media.artwork = session.artwork;
        let exact = session.position_now().map(|position| {
            let position = position.as_secs_f64();
            media.duration.map_or(position, |d| position.min(d.into()))
        });
        self.reported = exact.map(|exact| {
            let now = Reported {
                session: session.id,
                state: session.state,
                title: title.clone(),
                artist: media.artist.clone(),
                album: media.album.clone(),
                duration: media.duration,
                exact,
                counts: state == Playing::Playing,
                arrived,
            };
            match self.reported.take() {
                Some(last) if last.follows(&now) => last,
                _ => now,
            }
        });
        media.title = Some(title);
        media.position = self.reported.as_ref().map(|reported| {
            // A float cast saturates; a position is never negative.
            (reported.exact.floor() as u32, reported.arrived.wall)
        });
        Some(media)
    }

    /// The session of the app `app` that is shown, if it has one.
    fn of(&self, app: &str) -> Option<&Held> {
        let of_app = self.held.iter().filter(|held| held.session.package == app);
        of_app.min_by_key(|held| {
            let session = &held.session;
            (!session.button, !session.state.advances(), session.rank)
        })
    }
}

impl Reported {
    /// Whether the Remote, which was told this, shows what `now` says without another report. The
    /// Remote counts on by its wall clock from the time of the report, up to the duration: so a
    /// position that stays at the end follows, and one whose wall clock was set meanwhile, by
    /// more than [`POSITION_JUMP`], does not.
    fn follows(&self, now: &Self) -> bool {
        let since = now
            .arrived
            .instant
            .saturating_duration_since(self.arrived.instant);
        let by_wall_clock = match now.arrived.wall.duration_since(self.arrived.wall) {
            Ok(later) => later.as_secs_f64(),
            Err(earlier) => -earlier.duration().as_secs_f64(),
        };
        let clock_was_set =
            self.counts && (by_wall_clock - since.as_secs_f64()).abs() > POSITION_JUMP;
        // Where the Remote stops counting.
        let left = self
            .duration
            .map(|end| (f64::from(end) - self.exact).max(0.0));
        let since = left.map_or(since, |left| since.min(Duration::from_secs_f64(left)));
        !clock_was_set
            && self.session == now.session
            && self.state == now.state
            && self.title == now.title
            && self.artist == now.artist
            && self.album == now.album
            && self.duration == now.duration
            && self.counts == now.counts
            && !jumped(self.exact, self.counts, since, now.exact)
    }
}

/// A text of a session, if it says something.
fn text(text: Option<&str>) -> Option<String> {
    let text = text?.trim();
    (!text.is_empty()).then(|| text.to_owned())
}

/// Whole seconds, rounded down; `None` beyond what the Integration API can say.
fn whole(duration: Duration) -> Option<u32> {
    u32::try_from(duration.as_secs()).ok()
}

#[cfg(test)]
mod tests {
    use adb_client::Position;

    use super::*;

    const MUSIC: &str = "com.example.music";
    const YOUTUBE: &str = "com.google.android.youtube.tv";
    const TV_APP: &str = "com.example.tvinput";

    /// A clock for the tests: the TV started a day before the driver looked first.
    struct Clock {
        start: Instant,
        wall: SystemTime,
        at: Duration,
    }

    const UPTIME: Duration = Duration::from_secs(24 * 3600);

    impl Clock {
        fn new() -> Self {
            Self {
                start: Instant::now(),
                wall: SystemTime::UNIX_EPOCH + Duration::from_secs(1_800_000_000),
                at: Duration::ZERO,
            }
        }

        fn pass(&mut self, millis: u64) {
            self.at += Duration::from_millis(millis);
        }

        fn arrived(&self) -> Arrived {
            Arrived {
                instant: self.start + self.at,
                wall: self.wall + self.at,
            }
        }

        /// The TV's clock now, in milliseconds.
        fn tv(&self) -> i64 {
            i64::try_from((UPTIME + self.at).as_millis()).expect("a time")
        }
    }

    /// A session of `package` without a state and without texts.
    fn session(id: u32, package: &str) -> MediaSession {
        MediaSession {
            id: SessionId::new(id).expect("an id"),
            rank: id,
            button: false,
            package: package.to_owned(),
            state: PlaybackState::Idle,
            position: None,
            clock: UPTIME,
            duration: None,
            title: None,
            artist: None,
            album: None,
            subtitle: None,
            artwork: None,
            artwork_address: None,
        }
    }

    /// The session in `state` at `position` ms, set now with `speed`, in a line written now.
    fn at(
        mut session: MediaSession,
        state: PlaybackState,
        position: i64,
        speed: f32,
        clock: &Clock,
    ) -> MediaSession {
        session.state = state;
        session.position = Position::from_millis(position, clock.tv(), speed, session.duration);
        session.clock = UPTIME + clock.at;
        session
    }

    /// A song of three and a half minutes with every text.
    fn song(id: u32, package: &str) -> MediaSession {
        MediaSession {
            duration: Some(Duration::from_millis(215_400)),
            title: Some("Song".to_owned()),
            artist: Some("Artist".to_owned()),
            album: Some("Album".to_owned()),
            subtitle: Some("A subtitle".to_owned()),
            ..session(id, package)
        }
    }

    fn playing(session: MediaSession, position: i64, clock: &Clock) -> MediaSession {
        at(session, PlaybackState::Playing, position, 1.0, clock)
    }

    #[test]
    fn a_song_shows_its_texts_its_duration_and_the_position_of_its_line() {
        let clock = Clock::new();
        let mut sessions = Sessions::default();
        let mut told = playing(song(1, MUSIC), 42_500, &clock);
        told.artwork = Some(Artwork {
            hash: ImageHash::of(b"cover"),
            size: 5,
        });
        sessions.told(told, clock.arrived());
        let shown = sessions.shown(Some(MUSIC)).expect("shown");
        assert_eq!(shown.package, MUSIC);
        assert_eq!(shown.state, Playing::Playing);
        assert_eq!(shown.title.as_deref(), Some("Song"));
        assert_eq!(shown.artist.as_deref(), Some("Artist"));
        assert_eq!(shown.album.as_deref(), Some("Album"));
        assert_eq!(shown.duration, Some(215));
        assert_eq!(shown.position, Some((42, clock.arrived().wall)));
        assert_eq!(shown.artwork.map(|a| a.hash), Some(ImageHash::of(b"cover")));
        // Asked again, it is the same.
        assert_eq!(sessions.shown(Some(MUSIC)), Some(shown));
    }

    /// The app set the position 30 s before the helper wrote the line: it is counted to the line.
    #[test]
    fn the_position_is_the_one_at_the_moment_of_the_line() {
        let mut clock = Clock::new();
        let mut sessions = Sessions::default();
        let set = playing(song(1, MUSIC), 60_000, &clock);
        clock.pass(30_000);
        let told = MediaSession {
            clock: UPTIME + clock.at,
            ..set
        };
        sessions.told(told.clone(), clock.arrived());
        let shown = sessions.shown(Some(MUSIC)).expect("shown");
        assert_eq!(shown.position, Some((90, clock.arrived().wall)));
        // Paused there: as the app set it.
        let paused = MediaSession {
            state: PlaybackState::Paused,
            ..told
        };
        sessions.told(paused, clock.arrived());
        let shown = sessions.shown(Some(MUSIC)).expect("shown");
        assert_eq!(shown.state, Playing::Paused);
        assert_eq!(shown.position, Some((60, clock.arrived().wall)));
    }

    /// Android 11 tells no session that gets the media keys: the one that plays is shown, and of
    /// two the first in the TV's order.
    #[test]
    fn without_a_media_button_session_the_one_that_plays_is_shown() {
        let clock = Clock::new();
        let mut sessions = Sessions::default();
        let mut paused = at(song(1, YOUTUBE), PlaybackState::Paused, 0, 1.0, &clock);
        paused.title = Some("Paused".to_owned());
        paused.rank = 0;
        let mut plays = playing(song(2, YOUTUBE), 0, &clock);
        plays.title = Some("Plays".to_owned());
        plays.rank = 2;
        let mut also = playing(song(3, YOUTUBE), 0, &clock);
        also.title = Some("Plays as well".to_owned());
        also.rank = 1;
        sessions.told(paused.clone(), clock.arrived());
        sessions.told(plays.clone(), clock.arrived());
        let title = |sessions: &mut Sessions| sessions.shown(Some(YOUTUBE)).and_then(|m| m.title);
        assert_eq!(title(&mut sessions).as_deref(), Some("Plays"));
        sessions.told(also, clock.arrived());
        assert_eq!(title(&mut sessions).as_deref(), Some("Plays as well"));
        // Android 13 tells it: that one, whatever it does.
        paused.button = true;
        sessions.told(paused, clock.arrived());
        assert_eq!(title(&mut sessions).as_deref(), Some("Paused"));
        // Neither the keys nor playback: the TV's order.
        let mut sessions = Sessions::default();
        for (id, rank, name) in [(1, 1, "Second"), (2, 0, "First")] {
            let mut session = at(song(id, YOUTUBE), PlaybackState::Paused, 0, 1.0, &clock);
            session.rank = rank;
            session.title = Some(name.to_owned());
            sessions.told(session, clock.arrived());
        }
        assert_eq!(title(&mut sessions).as_deref(), Some("First"));
    }

    /// Spec "An old session of another app": a music app was paused and is behind YouTube, which
    /// plays. And nothing is shown while another app, the home screen or an input is in front.
    #[test]
    fn an_old_paused_session_of_another_app_is_not_shown() {
        let clock = Clock::new();
        let mut sessions = Sessions::default();
        let mut old = at(song(1, MUSIC), PlaybackState::Paused, 10_000, 1.0, &clock);
        // Android still sends the media keys to it.
        old.button = true;
        sessions.told(old, clock.arrived());
        let mut video = playing(song(2, YOUTUBE), 0, &clock);
        video.title = Some("Video".to_owned());
        sessions.told(video, clock.arrived());
        let shown = sessions.shown(Some(YOUTUBE)).expect("shown");
        assert_eq!(shown.title.as_deref(), Some("Video"));
        assert_eq!(shown.package, YOUTUBE);
        assert_eq!(sessions.shown(Some("com.netflix.ninja")), None);
        assert_eq!(sessions.shown(None), None);
        assert_eq!(sessions.len(), 2);
    }

    /// Seen on a Hisense TV: the session of its TV app says "playing" at 0:00:00 without a title.
    /// And with a title, as on a Sony TV. The keeper asks for neither while an input is shown.
    #[test]
    fn the_session_of_the_input_app_with_and_without_a_title() {
        let clock = Clock::new();
        let mut sessions = Sessions::default();
        sessions.told(playing(session(1, TV_APP), 0, &clock), clock.arrived());
        let shown = sessions.shown(Some(TV_APP)).expect("its state");
        assert_eq!(shown.state, Playing::Playing);
        assert_eq!(
            (shown.title, shown.position, shown.duration),
            (None, None, None)
        );
        let mut titled = playing(session(1, TV_APP), 0, &clock);
        titled.title = Some("HDMI".to_owned());
        titled.artist = Some("  ".to_owned());
        sessions.told(titled, clock.arrived());
        let shown = sessions.shown(Some(TV_APP)).expect("shown");
        assert_eq!(shown.title.as_deref(), Some("HDMI"));
        assert_eq!(shown.artist, None, "an empty text is none");
        assert_eq!(shown.position, Some((0, clock.arrived().wall)));
        // While the input is shown the keeper names no app.
        assert_eq!(sessions.shown(None), None);
    }

    /// A paused session without a title: the state alone (spec "No title").
    #[test]
    fn a_session_without_a_title_gives_its_state_alone() {
        let clock = Clock::new();
        let mut sessions = Sessions::default();
        let mut paused = at(song(1, MUSIC), PlaybackState::Paused, 5_000, 1.0, &clock);
        paused.title = None;
        sessions.told(paused, clock.arrived());
        let shown = sessions.shown(Some(MUSIC)).expect("its state");
        assert_eq!(shown.state, Playing::Paused);
        assert_eq!((shown.title, shown.artist, shown.album), (None, None, None));
        assert_eq!((shown.duration, shown.position), (None, None));
        assert_eq!(shown.artwork, None);
    }

    /// The table of design D8, with what was seen on devices: YouTube plays with speed 0 while it
    /// loads, Kodi rewinds with speed -2, a Philips TV had a session in the state "error".
    #[test]
    fn every_playback_state_is_shown_as_the_table_says() {
        use PlaybackState as S;
        for (state, speed, expected) in [
            (S::Playing, 1.0, Some(Playing::Playing)),
            (S::Playing, 0.0, Some(Playing::Buffering)),
            (S::Playing, 2.0, Some(Playing::Playing)),
            (S::FastForwarding, 2.0, Some(Playing::Playing)),
            (S::Rewinding, -2.0, Some(Playing::Playing)),
            (S::Paused, 0.0, Some(Playing::Paused)),
            (S::Paused, 1.0, Some(Playing::Paused)),
            (S::Buffering, 1.0, Some(Playing::Buffering)),
            (S::Connecting, 1.0, Some(Playing::Buffering)),
            (S::SkippingToNext, 1.0, Some(Playing::Buffering)),
            (S::SkippingToPrevious, 1.0, Some(Playing::Buffering)),
            (S::SkippingToQueueItem, 1.0, Some(Playing::Buffering)),
            (S::Stopped, 1.0, None),
            (S::Idle, 1.0, None),
            (S::Error, 1.0, None),
            (S::Other(42), 1.0, None),
        ] {
            let clock = Clock::new();
            let mut sessions = Sessions::default();
            sessions.told(
                at(song(1, MUSIC), state, 1_000, speed, &clock),
                clock.arrived(),
            );
            let shown = sessions.shown(Some(MUSIC));
            assert_eq!(shown.map(|m| m.state), expected, "{state:?} {speed}");
        }
        // A position the app did not tell has no speed: it plays.
        assert_eq!(Playing::of(S::Playing, None), Some(Playing::Playing));
    }

    /// Spec "Steady playback": an app repeats its state every second, and the position of each
    /// line follows from the one before. Nothing changes.
    #[test]
    fn repeated_states_of_steady_playback_change_nothing() {
        let mut clock = Clock::new();
        let mut sessions = Sessions::default();
        sessions.told(playing(song(1, MUSIC), 10_000, &clock), clock.arrived());
        let first = sessions.shown(Some(MUSIC)).expect("shown");
        for second in 1..=120 {
            clock.pass(1_000);
            // The line is late by up to 300 ms: that is no jump.
            let position = 10_000 + second * 1_000 - (second % 4) * 100;
            sessions.told(playing(song(1, MUSIC), position, &clock), clock.arrived());
            assert_eq!(
                sessions.shown(Some(MUSIC)).as_ref(),
                Some(&first),
                "{second}"
            );
        }
    }

    /// Spec "Skipped on the TV": a minute forward is reported at once, with the time of its line.
    /// A change of the state, the title or the duration is as well.
    #[test]
    fn a_skip_and_a_change_are_reported() {
        let mut clock = Clock::new();
        let mut sessions = Sessions::default();
        sessions.told(playing(song(1, MUSIC), 10_000, &clock), clock.arrived());
        clock.pass(2_000);
        sessions.told(playing(song(1, MUSIC), 72_000, &clock), clock.arrived());
        let position =
            |sessions: &mut Sessions| sessions.shown(Some(MUSIC)).and_then(|m| m.position);
        assert_eq!(position(&mut sessions), Some((72, clock.arrived().wall)));
        // 4 s back is within the tolerance, 6 s is not.
        clock.pass(1_000);
        let skipped = clock.arrived().wall;
        sessions.told(playing(song(1, MUSIC), 69_000, &clock), clock.arrived());
        assert_eq!(position(&mut sessions).map(|p| p.0), Some(72));
        sessions.told(playing(song(1, MUSIC), 67_000, &clock), clock.arrived());
        assert_eq!(position(&mut sessions), Some((67, skipped)));

        // Paused: the state changes, and the position is the one of the pause.
        clock.pass(10_000);
        let paused = at(song(1, MUSIC), PlaybackState::Paused, 77_000, 0.0, &clock);
        sessions.told(paused.clone(), clock.arrived());
        assert_eq!(position(&mut sessions), Some((77, clock.arrived().wall)));
        // A paused position does not move on: told again a minute later, it is the same.
        let at_the_pause = clock.arrived().wall;
        clock.pass(60_000);
        sessions.told(paused.clone(), clock.arrived());
        assert_eq!(position(&mut sessions), Some((77, at_the_pause)));

        // The next song at the same position, and a duration that becomes known.
        let mut next = paused.clone();
        next.title = Some("Next".to_owned());
        sessions.told(next.clone(), clock.arrived());
        assert_eq!(position(&mut sessions), Some((77, clock.arrived().wall)));
        clock.pass(1_000);
        next.duration = Some(Duration::from_secs(300));
        sessions.told(next, clock.arrived());
        assert_eq!(position(&mut sessions), Some((77, clock.arrived().wall)));
    }

    /// Fast forward moves on faster than the Remote counts: it is told again when it is 5 s ahead.
    #[test]
    fn a_position_that_runs_away_is_reported_again() {
        let mut clock = Clock::new();
        let mut sessions = Sessions::default();
        let forward = |position, clock: &Clock| {
            at(
                song(1, MUSIC),
                PlaybackState::FastForwarding,
                position,
                3.0,
                clock,
            )
        };
        sessions.told(forward(0, &clock), clock.arrived());
        assert!(sessions.shown(Some(MUSIC)).is_some());
        let mut reports = Vec::new();
        for second in 1..=10 {
            clock.pass(1_000);
            sessions.told(forward(second * 3_000, &clock), clock.arrived());
            let position = sessions.shown(Some(MUSIC)).and_then(|m| m.position);
            reports.push(position.expect("a position").0);
        }
        assert_eq!(reports, [0, 0, 9, 9, 9, 18, 18, 18, 27, 27]);
    }

    /// Review finding: an app that stays "playing" at the end of its media and repeats that. The
    /// Remote does not count beyond the duration, so nothing is reported again.
    #[test]
    fn a_position_that_stays_at_the_duration_is_not_reported_again() {
        let mut clock = Clock::new();
        let mut sessions = Sessions::default();
        let mut short = song(1, MUSIC);
        short.duration = Some(Duration::from_secs(60));
        sessions.told(playing(short.clone(), 58_000, &clock), clock.arrived());
        let first = sessions.shown(Some(MUSIC)).expect("shown");
        assert_eq!(first.position.map(|p| p.0), Some(58));
        for second in 1..=30 {
            clock.pass(1_000);
            let position = (58_000 + second * 1_000).min(60_000);
            sessions.told(playing(short.clone(), position, &clock), clock.arrived());
            let shown = sessions.shown(Some(MUSIC));
            assert_eq!(shown.as_ref(), Some(&first), "{second}");
        }
        // Started again from the beginning: that is a jump.
        clock.pass(1_000);
        sessions.told(playing(short, 0, &clock), clock.arrived());
        let again = sessions.shown(Some(MUSIC)).and_then(|m| m.position);
        assert_eq!(again, Some((0, clock.arrived().wall)));
    }

    /// Review finding: the Remote counts on by its wall clock from the time of the report. When
    /// that clock is set, by an hour here, the next line of a session that plays is reported with
    /// the new time; a paused one needs none.
    #[test]
    fn a_step_of_the_wall_clock_is_corrected_with_the_next_line() {
        for back in [false, true] {
            let mut clock = Clock::new();
            let mut sessions = Sessions::default();
            sessions.told(playing(song(1, MUSIC), 10_000, &clock), clock.arrived());
            let first = sessions.shown(Some(MUSIC)).expect("shown");
            clock.pass(1_000);
            // Three seconds off are within what a position may be off.
            clock.wall += Duration::from_secs(3);
            sessions.told(playing(song(1, MUSIC), 11_000, &clock), clock.arrived());
            assert_eq!(sessions.shown(Some(MUSIC)), Some(first));
            clock.pass(1_000);
            if back {
                clock.wall -= Duration::from_secs(3600);
            } else {
                clock.wall += Duration::from_secs(3600);
            }
            sessions.told(playing(song(1, MUSIC), 12_000, &clock), clock.arrived());
            let position = sessions.shown(Some(MUSIC)).and_then(|m| m.position);
            assert_eq!(position, Some((12, clock.arrived().wall)), "{back}");
        }
        let mut clock = Clock::new();
        let mut sessions = Sessions::default();
        let paused = at(song(1, MUSIC), PlaybackState::Paused, 10_000, 0.0, &clock);
        sessions.told(paused.clone(), clock.arrived());
        let first = sessions.shown(Some(MUSIC)).expect("shown");
        clock.pass(1_000);
        clock.wall += Duration::from_secs(3600);
        sessions.told(paused, clock.arrived());
        assert_eq!(sessions.shown(Some(MUSIC)), Some(first));
    }

    /// A position beyond the duration is the end; one the app does not tell is none; a duration of
    /// 0 is none.
    #[test]
    fn a_position_is_within_the_duration() {
        let mut clock = Clock::new();
        let mut sessions = Sessions::default();
        let mut short = song(1, MUSIC);
        short.duration = Some(Duration::from_secs(60));
        let set = playing(short.clone(), 50_000, &clock);
        clock.pass(30_000);
        let late = MediaSession {
            clock: UPTIME + clock.at,
            ..set
        };
        sessions.told(late, clock.arrived());
        let shown = sessions.shown(Some(MUSIC)).expect("shown");
        assert_eq!(shown.position.map(|p| p.0), Some(60));

        let mut unknown = short.clone();
        unknown.state = PlaybackState::Playing;
        sessions.told(unknown, clock.arrived());
        let shown = sessions.shown(Some(MUSIC)).expect("shown");
        assert_eq!(shown.position, None);
        assert_eq!(shown.title.as_deref(), Some("Song"));

        let mut live = playing(song(1, MUSIC), 0, &clock);
        live.duration = Some(Duration::ZERO);
        sessions.told(live, clock.arrived());
        assert_eq!(sessions.shown(Some(MUSIC)).expect("shown").duration, None);
    }

    /// A session that is hidden and shown again reports its position at once.
    #[test]
    fn a_session_that_is_shown_again_reports_its_position() {
        let mut clock = Clock::new();
        let mut sessions = Sessions::default();
        sessions.told(playing(song(1, MUSIC), 10_000, &clock), clock.arrived());
        let before = sessions.shown(Some(MUSIC)).expect("shown");
        assert_eq!(sessions.shown(Some(YOUTUBE)), None);
        clock.pass(1_000);
        sessions.told(playing(song(1, MUSIC), 11_000, &clock), clock.arrived());
        let after = sessions.shown(Some(MUSIC)).expect("shown");
        assert_ne!(after.position, before.position);
        assert_eq!(after.position, Some((11, clock.arrived().wall)));
    }

    #[test]
    fn a_session_that_is_gone_and_missed_events_show_nothing() {
        let clock = Clock::new();
        let mut sessions = Sessions::default();
        sessions.told(playing(song(1, MUSIC), 0, &clock), clock.arrived());
        sessions.told(playing(song(2, YOUTUBE), 0, &clock), clock.arrived());
        sessions.gone(SessionId::new(1).expect("an id"));
        assert_eq!(sessions.shown(Some(MUSIC)), None);
        assert!(sessions.shown(Some(YOUTUBE)).is_some());
        sessions.clear();
        assert!(sessions.is_empty());
        assert_eq!(sessions.shown(Some(YOUTUBE)), None);
    }

    /// The helper reports 8 sessions; a TV that tells more costs no memory.
    #[test]
    fn at_most_eight_sessions_are_kept() {
        let clock = Clock::new();
        let mut sessions = Sessions::default();
        for id in 0..20 {
            let package = format!("com.example.app{id}");
            sessions.told(playing(song(id, &package), 0, &clock), clock.arrived());
        }
        assert_eq!(sessions.len(), MAX_SESSIONS);
        assert!(sessions.shown(Some("com.example.app0")).is_some());
        assert_eq!(sessions.shown(Some("com.example.app19")), None);
        // One that comes before them in the TV's order takes the place of the last one.
        let mut first = playing(song(30, "com.example.first"), 0, &clock);
        first.rank = 0;
        sessions.told(first, clock.arrived());
        assert_eq!(sessions.len(), MAX_SESSIONS);
        assert!(sessions.shown(Some("com.example.first")).is_some());
        assert_eq!(sessions.shown(Some("com.example.app7")), None);
    }

    #[test]
    fn the_rule_of_the_position_is_the_one_of_google_cast() {
        let secs = Duration::from_secs;
        assert!(!jumped(10.0, true, secs(20), 30.0));
        assert!(!jumped(10.0, true, secs(20), 35.0));
        assert!(jumped(10.0, true, secs(20), 35.1));
        assert!(jumped(10.0, true, secs(20), 24.9));
        assert!(!jumped(10.0, false, secs(20), 10.0));
        assert!(jumped(10.0, false, secs(20), 30.0));
    }

    fn image(bytes: &'static [u8]) -> Image {
        Image {
            kind: adb_client::helper::ImageKind::Artwork,
            format: adb_client::helper::ImageFormat::Jpeg,
            width: 1,
            height: 1,
            hash: ImageHash::of(bytes),
            bytes: bytes.into(),
        }
    }

    /// The shown media of the session `id` with the cover `cover`.
    fn with_cover(id: u32, cover: &'static [u8]) -> Media {
        let clock = Clock::new();
        let mut sessions = Sessions::default();
        let mut told = playing(song(id, MUSIC), 0, &clock);
        told.artwork = Some(Artwork {
            hash: ImageHash::of(cover),
            size: cover.len(),
        });
        sessions.told(told, clock.arrived());
        sessions.shown(Some(MUSIC)).expect("shown")
    }

    /// Design D8: the image the shown session names is asked for once and held; the one before
    /// stays while the next one of the same app comes.
    #[test]
    fn the_cover_of_the_shown_session_is_asked_for_once_and_held() {
        let id = |id| SessionId::new(id).expect("an id");
        let mut covers = Covers::default();
        assert_eq!(covers.missing(None), None);
        let mut without = with_cover(1, b"one");
        without.artwork = None;
        assert_eq!(covers.missing(Some(&without)), None);
        let one = with_cover(1, b"one");
        assert_eq!(
            covers.missing(Some(&one)),
            Some((id(1), ImageHash::of(b"one")))
        );
        assert_eq!(covers.of(&one, true), None);
        covers.loaded(image(b"one"));
        assert_eq!(covers.missing(Some(&one)), None);
        assert_eq!(
            covers.of(&one, false).map(|art| art.hash()),
            Some(ImageHash::of(b"one"))
        );
        covers.follow(Some(&one), false);
        // The next song of the session: the cover before, until the new one is there or refused.
        let two = with_cover(1, b"two");
        assert_eq!(
            covers.missing(Some(&two)),
            Some((id(1), ImageHash::of(b"two")))
        );
        assert_eq!(
            covers.of(&two, true).map(|art| art.hash()),
            Some(ImageHash::of(b"one"))
        );
        assert_eq!(covers.of(&two, false), None);
        // The same with the next session of the app, but not of another app.
        let mut other = with_cover(2, b"two");
        assert_eq!(
            covers.of(&other, true).map(|art| art.hash()),
            Some(ImageHash::of(b"one"))
        );
        other.package = YOUTUBE.to_owned();
        assert_eq!(covers.of(&other, true), None);
        // Another session with the cover that is held needs nothing.
        assert_eq!(covers.missing(Some(&with_cover(2, b"one"))), None);
        covers.clear();
        assert_eq!(covers.of(&one, false), None);
    }

    /// #292, a Sony TV: at the next video YouTube ends its session, and the title of the new one
    /// comes 0.85 s after the old one went idle. What was shown stays until then.
    #[test]
    fn the_next_video_in_a_new_session_replaces_the_one_before() {
        let mut clock = Clock::new();
        let (mut sessions, mut bridge) = (Sessions::default(), Bridge::default());
        let mut shown = |sessions: &mut Sessions, clock: &Clock| {
            let shown = sessions.shown(Some(YOUTUBE));
            bridge.over(Some(YOUTUBE), shown, clock.arrived().instant)
        };
        let first = song(1, YOUTUBE);
        sessions.told(playing(first.clone(), 60_000, &clock), clock.arrived());
        let before = shown(&mut sessions, &clock);
        assert_eq!(before.as_ref().map(|m| m.session), Some(first.id));

        clock.pass(26_110);
        let idle = at(first.clone(), PlaybackState::Idle, 0, 0.0, &clock);
        sessions.told(idle, clock.arrived());
        assert_eq!(shown(&mut sessions, &clock), before, "idle");
        clock.pass(10);
        sessions.gone(first.id);
        assert_eq!(shown(&mut sessions, &clock), before, "gone");
        clock.pass(40);
        let mut next = session(2, YOUTUBE);
        let loads = at(next.clone(), PlaybackState::Playing, 0, 0.0, &clock);
        sessions.told(loads, clock.arrived());
        assert_eq!(shown(&mut sessions, &clock), before, "loading");
        clock.pass(540);
        next.duration = Some(Duration::from_secs(3000));
        sessions.told(playing(next.clone(), 0, &clock), clock.arrived());
        assert_eq!(shown(&mut sessions, &clock), before, "without a title");
        clock.pass(260);
        next.title = Some("Next".to_owned());
        sessions.told(playing(next, 0, &clock), clock.arrived());
        let after = shown(&mut sessions, &clock).expect("the next video");
        assert_eq!(after.title.as_deref(), Some("Next"));
        assert_eq!(after.position, Some((0, clock.arrived().wall)));
        assert_eq!(bridge.deadline(), None);
    }

    /// What was shown stays for [`TITLE_GAP`] from the moment the title is gone, whatever comes
    /// without a title meanwhile, and does not come back after it.
    #[test]
    fn what_was_shown_stays_for_two_seconds_at_most() {
        let start = Instant::now();
        let after = |millis| start + Duration::from_millis(millis);
        let titled = with_cover(1, b"one");
        let mut untitled = titled.clone();
        untitled.title = None;
        let mut bridge = Bridge::default();
        // Nothing was shown yet.
        assert_eq!(bridge.over(Some(MUSIC), None, start), None);
        assert_eq!(bridge.deadline(), None);
        let over = |bridge: &mut Bridge, shown: Option<&Media>, millis| {
            bridge.over(Some(MUSIC), shown.cloned(), after(millis))
        };
        over(&mut bridge, Some(&titled), 0);
        assert_eq!(over(&mut bridge, None, 5_000).as_ref(), Some(&titled));
        assert_eq!(bridge.deadline(), Some(after(7_000)));
        let still = over(&mut bridge, Some(&untitled), 6_999);
        assert_eq!(still.as_ref(), Some(&titled));
        let ended = over(&mut bridge, Some(&untitled), 7_000);
        assert_eq!(ended.as_ref(), Some(&untitled));
        assert_eq!(bridge.deadline(), None);
        assert_eq!(over(&mut bridge, None, 7_001), None);
    }

    /// Only within one app: another app, and no app whose media may be shown, end it at once.
    #[test]
    fn what_was_shown_does_not_stay_when_its_app_is_left() {
        let now = Instant::now();
        let titled = with_cover(1, b"one");
        for app in [Some(YOUTUBE), None] {
            let mut bridge = Bridge::default();
            bridge.over(Some(MUSIC), Some(titled.clone()), now);
            assert!(bridge.over(Some(MUSIC), None, now).is_some());
            assert_eq!(bridge.over(app, None, now), None, "{app:?}");
            assert_eq!(bridge.over(Some(MUSIC), None, now), None, "not again");
        }
    }

    /// Review finding: after a song whose cover the TV did not give, or that has none, the cover of
    /// the song before that one came back while the next one was loaded.
    #[test]
    fn a_cover_does_not_come_back_after_a_song_without_one() {
        let id = SessionId::new(1).expect("an id");
        let mut without = with_cover(1, b"two");
        without.artwork = None;
        for (between, refused) in [(without, false), (with_cover(1, b"two"), true)] {
            let mut covers = Covers::default();
            covers.loaded(image(b"one"));
            covers.follow(Some(&with_cover(1, b"one")), false);
            if refused {
                covers.follow(Some(&between), true);
                assert!(covers.of(&between, true).is_some(), "the one before stays");
                covers.refused(id, ImageHash::of(b"two"));
            }
            covers.follow(Some(&between), false);
            assert_eq!(covers.of(&between, false), None);
            assert_eq!(covers.of(&with_cover(1, b"three"), true), None);
            // The song that has the held image shows it again.
            assert!(covers.of(&with_cover(1, b"one"), false).is_some());
        }
    }

    /// Review finding: an image the TV did not give was never asked for again, also not for a new
    /// session with the same cover, nor when it was only gone at that moment. It is not asked for
    /// again while its session names it, which would be a loop; another session is asked about, and
    /// so is the same one when it names the image again after the TV gave another.
    #[test]
    fn a_cover_the_tv_did_not_give_is_not_asked_for_again_for_that_session() {
        let id = |id| SessionId::new(id).expect("an id");
        let hash = ImageHash::of(b"one");
        let one = with_cover(1, b"one");
        let mut covers = Covers::default();
        covers.refused(id(1), hash);
        assert_eq!(covers.missing(Some(&one)), None);
        assert_eq!(covers.of(&one, false), None);
        assert_eq!(
            covers.missing(Some(&with_cover(2, b"one"))),
            Some((id(2), hash)),
            "another session"
        );

        // The next song of the session has a cover the TV gives; the first song again.
        let two = with_cover(1, b"two");
        assert_eq!(
            covers.missing(Some(&two)),
            Some((id(1), ImageHash::of(b"two")))
        );
        assert_eq!(covers.missing(Some(&one)), None, "not before that");
        covers.loaded(image(b"two"));
        assert_eq!(covers.missing(Some(&one)), Some((id(1), hash)));
        // Refused again, while the cover of the song before is held: neither is asked for.
        covers.refused(id(1), hash);
        assert_eq!(covers.missing(Some(&one)), None);
        assert_eq!(covers.missing(Some(&two)), None);
        assert_eq!(
            covers.of(&one, false),
            None,
            "not the cover of another song"
        );
        // The session ended: one that gets its number is asked about.
        covers.gone(id(2));
        assert_eq!(covers.missing(Some(&one)), None, "another session ended");
        covers.gone(id(1));
        assert_eq!(covers.missing(Some(&one)), Some((id(1), hash)));
    }

    #[test]
    fn neither_a_title_nor_an_image_is_in_the_debug_form() {
        let clock = Clock::new();
        let mut sessions = Sessions::default();
        let mut told = playing(song(1, MUSIC), 0, &clock);
        told.title = Some("Secrettitle".to_owned());
        told.artist = Some("Secretartist".to_owned());
        told.album = Some("Secretalbum".to_owned());
        sessions.told(told, clock.arrived());
        let media = sessions.shown(Some(MUSIC)).expect("shown");
        let art = Art::new(Image {
            kind: adb_client::helper::ImageKind::Artwork,
            format: adb_client::helper::ImageFormat::Jpeg,
            width: 1,
            height: 1,
            hash: ImageHash::of(b"Secretimage"),
            bytes: b"Secretimage".as_slice().into(),
        });
        let text = format!("{media:?} {art:?} {sessions:?}");
        assert!(!text.contains("Secret"), "{text}");
        assert!(text.contains(MUSIC), "{text}");
        assert_eq!(art, art.clone());
    }
}
