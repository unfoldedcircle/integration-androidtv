//! The TV's media sessions with state, position and title (design D4 of the change adb-helper).
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.
//!
//! The lines the parser knows, as Android 11 and 12 print them (Android 14 prints the state as
//! `state=PLAYING(3)`):
//!
//! ```text
//! uptime 5135.86 18020.44
//!   Media button session is com.example.1/tag (userId=0)
//!   Sessions Stack - have 1 sessions:
//!     tag com.example.1/tag (userId=0)
//!       package=com.example.1
//!       active=true
//!       state=PlaybackState {state=3, position=794, buffered position=0, speed=1.0, updated=5125864, actions=379, custom actions=[], active item id=-1, error=null}
//!       metadata: size=5, description=The title, The subtitle, null
//!       queueTitle=null, size=0
//! ```
//!
//! What the shell cannot tell: the TV joins title, subtitle and description with `, ` without
//! escaping them, and a description may go on over further lines, up to the line that starts
//! with `queueTitle=`. Where the three parts are cut is a guess ([`parse`]), so a title or a
//! subtitle with a `, ` in it can be read wrong; a playing video was seen without a title at all.

use std::fmt;
use std::time::Duration;

use super::{QUERY_OUTPUT_LIMIT, Query, identifier, text};
use crate::core::model::{Hidden, PlaybackState, Position};

/// Asks for the TV's clock and its media sessions. The clock is printed first, so that it is
/// never later than what the sessions say.
pub const QUERY: Query = Query {
    name: "media",
    command: "echo \"uptime $(cat /proc/uptime)\"; dumpsys media_session",
    output: QUERY_OUTPUT_LIMIT,
};

/// The most sessions kept.
pub const SESSIONS_MAX: usize = 16;

/// The longest heading of a session that is read; a longer one is that of a dropped session.
const HEADING_MAX: usize = 4096;

/// The media sessions of the TV.
#[derive(Debug, Clone, Default, PartialEq)]
#[non_exhaustive]
pub struct Media {
    /// The TV's time since its start when the query ran; `None` if the TV did not tell it. With
    /// it, [`MediaSession::position_at`] works out where a session is now.
    pub clock: Option<Duration>,
    /// The sessions in the TV's order, at most [`SESSIONS_MAX`]. The first is often not the one
    /// that plays, and inactive ones are among them: which one is "the media of the TV" is the
    /// caller's rule.
    pub sessions: Vec<MediaSession>,
    /// Whether a session was dropped or a text was cut.
    pub truncated: bool,
}

/// One media session, as the TV prints it.
#[derive(Clone, PartialEq)]
#[non_exhaustive]
pub struct MediaSession {
    /// The package of the app the session belongs to.
    pub package: String,
    /// The name the app gave the session. An app can have several.
    pub tag: String,
    /// Whether the app says that the session is active. The TV lists inactive ones too, for
    /// example of a streaming app that was closed.
    pub active: bool,
    /// The playback state; `None` if the session has none.
    pub state: Option<PlaybackState>,
    /// The position; `None` if it is unknown or out of its bounds ([`Position::from_millis`]).
    pub position: Option<Position>,
    /// The title of what plays, if the TV prints one.
    pub title: Option<String>,
    /// The subtitle, for example the artist or the channel, if the TV prints one.
    pub subtitle: Option<String>,
    /// Whether the TV sends its media keys to this session. The TV names one per user account
    /// that is running on it.
    pub button: bool,
}

impl MediaSession {
    /// The position at the TV's time `clock` ([`Media::clock`]): advanced while the session
    /// plays ([`Position::at`]), and as the app set it without a clock or a state.
    #[must_use]
    pub fn position_at(&self, clock: Option<Duration>) -> Option<Duration> {
        let position = self.position?;
        match (self.state, clock) {
            (Some(state), Some(clock)) => position.at(state, clock),
            _ => Some(position.as_set()),
        }
    }
}

/// Never prints the title and the subtitle (design D17).
impl fmt::Debug for MediaSession {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MediaSession")
            .field("package", &self.package)
            .field("tag", &self.tag)
            .field("active", &self.active)
            .field("state", &self.state)
            .field("position", &self.position)
            .field("title", &Hidden(&self.title))
            .field("subtitle", &Hidden(&self.subtitle))
            .field("button", &self.button)
            .finish()
    }
}

/// Reads the output of [`QUERY`]. `None` if it holds no list of sessions, or one that announces
/// sessions of which none can be read.
///
/// **Title and subtitle** are cut out of `description=<title>, <subtitle>, <description>`:
/// - when the text ends with its line, at its last two `, `: the description is short or `null`
///   then, and a title with a `, ` is more likely than a description with one;
/// - when the text goes on in the next line, at its first two `, `: a description of several
///   lines is a long one, with separators of its own in its first line.
///
/// **The lines of a description** are an app's text and are not read: everything after the
/// `metadata:` line up to the line that starts with `queueTitle=`, also a line in it that looks
/// like a field or like the heading of a session. A description that holds a line starting with
/// `queueTitle=` itself ends there for the parser; what follows of it is read as lines of the TV.
#[must_use]
pub fn parse(output: &str) -> Option<Media> {
    let mut reading = Reading::default();
    for line in output.lines() {
        // Spaces at the end belong to an app's text: `<title>, <subtitle>, ` has an empty
        // description.
        reading.line(line.trim_start().trim_end_matches('\r'));
    }
    reading.end_session();
    let Reading {
        clock,
        announced,
        media,
        found,
        ..
    } = reading;
    let recognised = found || announced == Some(false);
    recognised.then(|| Media {
        clock: clock.flatten(),
        ..media
    })
}

#[derive(Default)]
struct Reading<'a> {
    /// What the clock line said, once it was there.
    clock: Option<Option<Duration>>,
    /// Whether a list of sessions was announced, and whether with any session.
    announced: Option<bool>,
    /// The session of the media keys, `<package>/<tag> (userId=<n>)`, until it is found.
    button: Option<String>,
    /// Whether a heading of a session was found.
    found: bool,
    /// The session whose fields are read; `None` before the first and in a dropped one.
    session: Option<Session<'a>>,
    /// Whether the lines are those of an app's text, which may have line ends: from the line
    /// with a description to the line that starts with `queueTitle=`.
    in_text: bool,
    media: Media,
}

/// A session being read, and which of its lines were there: only the first of each counts.
struct Session<'a> {
    session: MediaSession,
    package: bool,
    active: bool,
    state: bool,
    metadata: bool,
    /// The first line of its description, until the next line tells whether the text goes on.
    description: Option<&'a str>,
}

impl<'a> Reading<'a> {
    fn line(&mut self, line: &'a str) {
        // First of all: a line of an app's text is none of the TV's, whatever it looks like.
        if self.in_text {
            let goes_on = !line.starts_with("queueTitle=");
            if let Some(session) = &mut self.session {
                session.describe(goes_on, &mut self.media.truncated);
            }
            self.in_text = goes_on;
        } else if self.clock.is_none()
            && let Some(uptime) = line.strip_prefix("uptime")
        {
            self.clock = Some(clock(uptime));
        } else if let Some(count) = line.strip_prefix("Sessions Stack - have ") {
            let some = !count.starts_with("0 ");
            self.announced = Some(some || self.announced.unwrap_or(false));
        } else if let Some(button) = line.strip_prefix("Media button session is ") {
            self.button = (button != "null").then(|| button.to_owned());
        } else if let Some(heading) = heading(line) {
            self.start_session(heading, line);
        } else {
            // Also in a session that is dropped: its text is skipped all the same.
            let description = description(line);
            self.in_text = description.is_some();
            if let Some(session) = &mut self.session {
                session.field(line, description, &mut self.media.truncated);
            }
        }
    }

    fn start_session(&mut self, heading: Heading<'_>, line: &str) {
        self.end_session();
        self.found = true;
        let truncated = &mut self.media.truncated;
        if self.media.sessions.len() == SESSIONS_MAX {
            *truncated = true;
            return;
        }
        let Heading::Session { package, tag } = heading else {
            *truncated = true;
            return;
        };
        let (Some(package), Some(tag)) =
            (identifier(package, truncated), identifier(tag, truncated))
        else {
            return;
        };
        // `<tag> <button session>`: the first of several with the same name, as apps have them.
        let button = self
            .button
            .take_if(|button| line.get(tag.len() + 1..) == Some(button.as_str()))
            .is_some();
        self.session = Some(Session {
            session: MediaSession {
                package,
                tag,
                active: false,
                state: None,
                position: None,
                title: None,
                subtitle: None,
                button,
            },
            package: false,
            active: false,
            state: false,
            metadata: false,
            description: None,
        });
    }

    fn end_session(&mut self) {
        if let Some(mut session) = self.session.take() {
            // The output ended with the line of the description: nothing says that it goes on.
            session.describe(false, &mut self.media.truncated);
            self.media.sessions.push(session.session);
        }
    }
}

/// The text after `description=` of a `metadata:` line: the first line of an app's text.
fn description(line: &str) -> Option<&str> {
    let (_, description) = line
        .strip_prefix("metadata: ")?
        .split_once("description=")?;
    Some(description)
}

impl<'a> Session<'a> {
    /// Reads a line of the session; `description` is what [`description`] found in it.
    fn field(&mut self, line: &str, description: Option<&'a str>, truncated: &mut bool) {
        let session = &mut self.session;
        if let Some(package) = line.strip_prefix("package=") {
            if !std::mem::replace(&mut self.package, true)
                && let Some(package) = identifier(package, truncated)
            {
                session.package = package;
            }
        } else if let Some(active) = line.strip_prefix("active=") {
            if !std::mem::replace(&mut self.active, true) {
                session.active = active == "true";
            }
        } else if let Some(state) = line.strip_prefix("state=") {
            if !std::mem::replace(&mut self.state, true) {
                (session.state, session.position) = playback_state(state);
            }
        } else if line.starts_with("metadata: ") && !std::mem::replace(&mut self.metadata, true) {
            // Cut when the next line is seen.
            self.description = description;
        }
    }

    /// Cuts the title and the subtitle out of the description that waits, if one does, now that
    /// it is known whether the text `goes_on` in a further line.
    fn describe(&mut self, goes_on: bool, truncated: &mut bool) {
        let Some(description) = self.description.take() else {
            return;
        };
        // `<title>, <subtitle>, <description>`.
        let [title, subtitle] = if goes_on {
            // A long description, with separators of its own: the first two parts.
            let mut parts = description.splitn(3, ", ");
            [parts.next(), parts.next()]
        } else {
            // A short one or `null`: the parts before the last two `, `, so a title may hold one.
            let mut parts = description.rsplitn(3, ", ");
            match [parts.next(), parts.next(), parts.next()] {
                [_, subtitle, Some(title)] => [Some(title), subtitle],
                // Another form.
                [Some(subtitle), title @ Some(_), None] => [title, Some(subtitle)],
                [title, ..] => [title, None],
            }
        };
        self.session.title = title.and_then(|title| text(title, truncated));
        self.session.subtitle = subtitle.and_then(|subtitle| text(subtitle, truncated));
    }
}

/// The heading of a session.
enum Heading<'a> {
    Session {
        package: &'a str,
        tag: &'a str,
    },
    /// One that is too long to be read.
    TooLong,
}

/// Reads `<tag> <package>/<tag> (userId=<n>)`. The tag is a text of the app: it may hold spaces
/// and a `/`, so the two copies of it are compared.
fn heading(line: &str) -> Option<Heading<'_>> {
    let (rest, user) = line.strip_suffix(')')?.rsplit_once(" (userId=")?;
    user.parse::<i32>().ok()?;
    if rest.len() > HEADING_MAX {
        return rest.contains('/').then_some(Heading::TooLong);
    }
    rest.match_indices('/').find_map(|(slash, _)| {
        let tag = &rest[slash + 1..];
        let package = rest[..slash].strip_prefix(tag)?.strip_prefix(' ')?;
        let is_package = !tag.is_empty() && !package.is_empty() && !package.contains([' ', '/']);
        is_package.then_some(Heading::Session { package, tag })
    })
}

/// The TV's time since its start from `/proc/uptime`: seconds with two decimals, then a second
/// number.
fn clock(uptime: &str) -> Option<Duration> {
    let seconds: f64 = uptime.split_ascii_whitespace().next()?.parse().ok()?;
    let clock = Duration::try_from_secs_f64(seconds).ok()?;
    // The decimals as they were printed, not as a binary fraction has them.
    Some(Duration::from_millis(
        u64::try_from((clock + Duration::from_micros(500)).as_millis()).ok()?,
    ))
}

/// Reads `PlaybackState {state=<n>, position=<ms>, buffered position=<ms>, speed=<f>,
/// updated=<ms>, actions=…}` or `null`. The fields are read in their order up to `actions=`:
/// what follows holds texts of the app.
fn playback_state(text: &str) -> (Option<PlaybackState>, Option<Position>) {
    let Some(fields) = text.strip_prefix("PlaybackState {") else {
        return (None, None);
    };
    let (mut state, mut position, mut speed, mut updated) = (None, None, None, None);
    for field in fields.split(", ") {
        match field.split_once('=') {
            Some(("state", value)) => state = state_number(value),
            Some(("position", value)) => position = value.parse().ok(),
            Some(("speed", value)) => speed = value.parse().ok(),
            Some(("updated", value)) => updated = value.parse().ok(),
            Some(("buffered position", _)) => {}
            // `actions=`, or something this form does not have before it.
            _ => break,
        }
    }
    let position = position
        .zip(speed)
        .and_then(|(ms, speed)| Position::from_millis(ms, updated.unwrap_or(0), speed, None));
    (state.map(PlaybackState::from_number), position)
}

/// `3`, or `PLAYING(3)`.
fn state_number(value: &str) -> Option<u32> {
    let number = match value.split_once('(') {
        Some((_, number)) => number.strip_suffix(')')?,
        None => value,
    };
    number.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::super::fixture;
    use super::*;

    fn read(output: &str) -> Media {
        parse(output).expect("recognised")
    }

    /// What a test expects of a session.
    #[derive(Debug, PartialEq)]
    struct Expected {
        package: &'static str,
        active: bool,
        state: Option<u32>,
        /// As the app set it, in ms.
        position: Option<u64>,
        title: Option<&'static str>,
        subtitle: Option<&'static str>,
        button: bool,
    }

    const fn session(package: &'static str, active: bool, state: Option<u32>) -> Expected {
        Expected {
            package,
            active,
            state,
            position: None,
            title: None,
            subtitle: None,
            button: false,
        }
    }

    impl Expected {
        const fn at(mut self, position: u64) -> Self {
            self.position = Some(position);
            self
        }

        const fn plays(mut self, title: &'static str, subtitle: Option<&'static str>) -> Self {
            self.title = Some(title);
            self.subtitle = subtitle;
            self
        }

        const fn button(mut self) -> Self {
            self.button = true;
            self
        }
    }

    fn assert_sessions(name: &str, media: &Media, expected: &[Expected]) {
        assert_eq!(media.sessions.len(), expected.len(), "{name}");
        for (session, expected) in media.sessions.iter().zip(expected) {
            // Compared one by one: the debug print of a session hides its texts.
            let name = format!("{name}, {}", expected.package);
            assert_eq!(session.package, expected.package, "{name}");
            assert_eq!(session.active, expected.active, "{name}");
            assert_eq!(
                session.state.map(PlaybackState::number),
                expected.state,
                "{name}"
            );
            let position = session.position.map(|position| position.as_set());
            assert_eq!(
                position,
                expected.position.map(Duration::from_millis),
                "{name}"
            );
            assert_eq!(session.title.as_deref(), expected.title, "{name}");
            assert_eq!(session.subtitle.as_deref(), expected.subtitle, "{name}");
            assert_eq!(session.button, expected.button, "{name}");
        }
        assert!(!media.truncated, "{name}");
    }

    /// A session as Android 11 prints it, with the lines `fields`.
    fn output(fields: &str) -> String {
        format!(
            "uptime 1030.00 2000.00\nMEDIA SESSION SERVICE (dumpsys media_session)\n\n  \
             Media button session is null\n  Sessions Stack - have 1 sessions:\n    \
             tag com.example.tv/tag (userId=0)\n      package=com.example.tv\n{fields}\n"
        )
    }

    fn one(fields: &str) -> MediaSession {
        let mut media = read(&output(fields));
        assert_eq!(media.sessions.len(), 1);
        media.sessions.remove(0)
    }

    #[test]
    fn the_command_is_that_of_the_design() {
        assert_eq!(
            QUERY.command,
            r#"echo "uptime $(cat /proc/uptime)"; dumpsys media_session"#
        );
        assert_eq!(QUERY.output, 256 * 1024);
    }

    #[test]
    fn the_sessions_of_a_shield() {
        let idle = || session("com.example.3", true, Some(0));
        let home = read(fixture!("media-shield-home"));
        assert_eq!(home.clock, Some(Duration::from_millis(52_310)));
        assert_sessions("home", &home, &[idle()]);
        // A title with `, ` in it.
        assert_sessions(
            "playing",
            &read(fixture!("media-shield-playing")),
            &[
                session("com.example.1", true, Some(3))
                    .at(794)
                    .plays(
                        "Regen, Wind und Schnee: Wie entsteht das Wetter? | 2020 | Wissen",
                        Some("Beispiel Berichte & Hintergründe"),
                    )
                    .button(),
                idle(),
            ],
        );
        assert_sessions(
            "paused",
            &read(fixture!("media-shield-paused")),
            &[
                session("com.example.1", true, Some(2))
                    .at(47_549)
                    .plays(
                        "Kitchen Scales – How exact are they? | Example",
                        Some("Example Science"),
                    )
                    .button(),
                session("com.example.3", true, Some(2))
                    .at(63_717)
                    .plays("A Quiet Example", Some("Nobody Known")),
            ],
        );
    }

    #[test]
    fn a_description_of_several_lines_is_not_read_as_fields() {
        // Its lines say `active=false` and name another package. The text goes on after its
        // first line, so it is a long one with separators of its own: the title and the
        // subtitle are its first two parts. (Review finding I2: cut at the last two `, `, the
        // title was "An Example Winter, One village" and the subtitle a part of the text.)
        assert_sessions(
            "lines",
            &read(fixture!("media-shield-lines")),
            &[
                session("com.example.6", true, Some(3))
                    .at(1053)
                    .plays("An Example Winter", Some("One village"))
                    .button(),
                session("com.example.3", true, Some(0)),
            ],
        );
    }

    /// Where the description is cut depends on whether its text goes on in the next line.
    #[test]
    fn a_description_is_cut_at_its_first_parts_when_it_goes_on_and_at_its_last_otherwise() {
        let read = |after: &str| {
            let session = one(&format!(
                "      metadata: size=3, description=A, B, C, D{after}"
            ));
            (session.title, session.subtitle)
        };
        let some = |text: &str| Some(text.to_owned());
        let last = (some("A, B"), some("C"));
        let first = (some("A"), some("B"));
        // The output ends, or the line of the TV that follows a description comes.
        assert_eq!(read(""), last);
        assert_eq!(read("\n      queueTitle=null, size=0"), last);
        // The text goes on: with a line of its own, an empty one, or one that looks like a
        // line of the TV.
        assert_eq!(read("\nmore text\n      queueTitle=null, size=0"), first);
        assert_eq!(read("\n\n      queueTitle=null, size=0"), first);
        assert_eq!(read("\nmore text"), first);
        assert_eq!(read("\n      active=false"), first);
        // Fewer parts than three are read as far as they go.
        let session = one("      metadata: size=1, description=Title\nmore, text, here");
        assert_eq!(
            (session.title.as_deref(), session.subtitle),
            (Some("Title"), None)
        );
    }

    /// Review finding M2: a line of an app's text that looks like the heading of a session, or
    /// like the line of the media keys, started a session or moved the mark.
    #[test]
    fn a_line_of_a_description_is_no_line_of_the_tv_whatever_it_looks_like() {
        let media = read(
            "uptime 1030.00 2000.00\n  Media button session is com.example.tv/tag (userId=0)\n  \
             Sessions Stack - have 2 sessions:\n    tag com.example.tv/tag (userId=0)\n      \
             package=com.example.tv\n      active=true\n      metadata: size=3, \
             description=Title, Sub, A text\nother com.example.other/other (userId=0)\n      \
             package=com.example.other\n  Media button session is null\n  Sessions Stack - have 0 \
             sessions:\nuptime 1.00 2.00\n      queueTitle=null, size=0\n    \
             last com.example.last/last (userId=0)\n      package=com.example.last\n      \
             active=false\n",
        );
        let packages: Vec<&str> = media
            .sessions
            .iter()
            .map(|session| session.package.as_str())
            .collect();
        assert_eq!(packages, ["com.example.tv", "com.example.last"]);
        assert_eq!(
            (media.sessions[0].button, media.sessions[0].active),
            (true, true)
        );
        assert_eq!(media.sessions[0].title.as_deref(), Some("Title"));
        assert_eq!(media.clock, Some(Duration::from_millis(1_030_000)));
    }

    /// What still gets through, and is recorded in design D4: the text of an app ends for the
    /// parser at its own line that starts with `queueTitle=`.
    #[test]
    fn a_description_with_a_line_that_starts_like_the_one_after_it_ends_there() {
        let session = one(
            "      active=true\n      metadata: size=3, description=Title, Sub, A text\n\
             queueTitle=mine\n      active=false\n      queueTitle=null, size=0",
        );
        assert_eq!(session.title.as_deref(), Some("Title"));
        // The first `active` line counts, so this one changes nothing here; a field the TV
        // prints after the description would be taken from the text.
        assert!(session.active);
    }

    #[test]
    fn the_sessions_of_a_philips_tv() {
        // A live app whose position is the time of day, the TV's own input app, and two sessions
        // without a state, one with spaces in its tag.
        let media = read(fixture!("media-philips-live"));
        assert_sessions(
            "live",
            &media,
            &[
                session("com.example.5", true, Some(3))
                    .plays("Night & Day: Harbour Police Unit", Some("7TH AVENUE"))
                    .button(),
                session("org.droidtv.playtv", false, Some(1)).plays("Port 4", None),
                session("org.droidtv.contentexplorer", false, None),
                session("com.example.4", false, None),
            ],
        );
        assert_eq!(media.sessions[3].tag, "Example media session");
    }

    #[test]
    fn the_sessions_of_a_sony_tv() {
        assert_sessions(
            "input",
            &read(fixture!("media-sony-input")),
            &[session("com.sony.dtv.tvx", true, Some(3))
                .plays("Receiver HDMI 7 (eARC/ARC)", None)
                .button()],
        );
        // The TV prints no title for a playing video.
        assert_sessions(
            "playing",
            &read(fixture!("media-sony-playing")),
            &[session("com.example.1", true, Some(3)).at(1870).button()],
        );
    }

    #[test]
    fn the_sessions_of_an_onn() {
        let bluetooth = || session("com.android.bluetooth", false, Some(7)).at(0);
        let video = |state, position| {
            session("com.example.1", true, Some(state))
                .at(position)
                .plays("This Bridge Is Too Long", Some("Zoë Exámple"))
                .button()
        };
        let idle = || session("com.example.3", true, Some(0));
        let closed = || session("com.example.4", false, None);
        assert_sessions(
            "home",
            &read(fixture!("media-onn-home")),
            &[bluetooth(), bluetooth(), idle(), closed()],
        );
        assert_sessions(
            "playing",
            &read(fixture!("media-onn-playing")),
            &[video(3, 23), bluetooth(), bluetooth(), idle(), closed()],
        );
        assert_sessions(
            "paused",
            &read(fixture!("media-onn-paused")),
            &[video(2, 82_242), bluetooth(), bluetooth(), idle(), closed()],
        );
    }

    #[test]
    fn the_sessions_of_a_hisense_tv() {
        let bluetooth = || session("com.android.bluetooth", false, Some(7)).at(0);
        let idle = || session("com.example.10", true, Some(0));
        let closed = || session("com.example.10", false, None);
        // The session of the media keys is the last one, and without a state.
        assert_sessions(
            "app",
            &read(fixture!("media-hisense-app")),
            &[bluetooth(), idle(), closed().button()],
        );
        // The TV's own input app.
        assert_sessions(
            "input",
            &read(fixture!("media-hisense-input")),
            &[
                session("com.vt.tv.tvcenter", true, Some(3)).at(0).button(),
                bluetooth(),
                idle(),
                closed(),
            ],
        );
        assert_sessions(
            "playing",
            &read(fixture!("media-hisense-playing")),
            &[
                session("com.example.1", true, Some(3))
                    .at(326)
                    .plays("Tuning - THE BAND live at Open Air 2020", Some("Mara Holt"))
                    .button(),
                bluetooth(),
                idle(),
                closed(),
            ],
        );
    }

    #[test]
    fn a_state_as_a_number() {
        let session = one(
            "      state=PlaybackState {state=3, position=1870, buffered position=0, speed=1.0, \
             updated=38677875, actions=334, custom actions=[], active item id=-1, error=null}",
        );
        assert_eq!(session.state, Some(PlaybackState::Playing));
        let position = session.position.expect("a position");
        assert_eq!(position.as_set(), Duration::from_millis(1870));
        assert_eq!(position.updated(), Some(Duration::from_millis(38_677_875)));
        assert_eq!(position.speed(), 1.0);
    }

    #[test]
    fn a_state_as_a_name() {
        let session = one("      state=PlaybackState {state=PAUSED(2), position=5, speed=0.0}");
        assert_eq!(session.state, Some(PlaybackState::Paused));
    }

    #[test]
    fn a_session_without_state_and_metadata() {
        let session = one("      active=true\n      state=null\n      metadata: null");
        assert!(session.active);
        assert_eq!(session.state, None);
        assert_eq!(session.position, None);
        assert_eq!(session.title, None);
        assert_eq!(session.subtitle, None);
        assert_eq!(session.position_at(Some(Duration::from_secs(1))), None);
    }

    #[test]
    fn the_session_of_the_media_keys_is_not_the_first() {
        let media = read(fixture!("media-hisense-app"));
        let marked: Vec<_> = media
            .sessions
            .iter()
            .map(|session| session.button)
            .collect();
        assert_eq!(marked, [false, false, true]);
    }

    #[test]
    fn only_one_of_two_sessions_with_the_same_name_is_marked() {
        let output = "Media button session is com.example.tv/tag (userId=0)\n\
                      Sessions Stack - have 3 sessions:\n\
                      other com.example.tv/other (userId=0)\n\
                      tag com.example.tv/tag (userId=0)\n\
                      tag com.example.tv/tag (userId=0)\n";
        let marked: Vec<_> = read(output)
            .sessions
            .iter()
            .map(|session| session.button)
            .collect();
        assert_eq!(marked, [false, true, false]);
    }

    #[test]
    fn text_of_an_app_in_the_state_line() {
        let session = one(
            "      state=PlaybackState {state=PLAYING(3), position=86, buffered position=0, \
             speed=1.0, updated=9556060, actions=3125242, custom actions=[Action:mName='Less, \
             state=1, position=99, speed=9.0], mIcon=1, mExtras=Bundle[EMPTY_PARCEL]], active \
             item id=0, error=Broken, updated=7, state=PlaybackState {state=1}",
        );
        assert_eq!(session.state, Some(PlaybackState::Playing));
        let position = session.position.expect("a position");
        assert_eq!(position.as_set(), Duration::from_millis(86));
        assert_eq!(position.updated(), Some(Duration::from_millis(9_556_060)));
        assert_eq!(position.speed(), 1.0);
    }

    #[test]
    fn a_playing_session() {
        let media = read(&output(
            "state=PlaybackState {state=3, position=60000, speed=1.0, updated=1000000, actions=0}",
        ));
        assert_eq!(media.clock, Some(Duration::from_millis(1_030_000)));
        assert_eq!(
            media.sessions[0].position_at(media.clock),
            Some(Duration::from_millis(90_000))
        );
    }

    #[test]
    fn a_position_that_is_the_time_of_day() {
        let session = one(
            "state=PlaybackState {state=3, position=1800000000000, speed=1.0, updated=5, actions=0}",
        );
        assert_eq!(session.state, Some(PlaybackState::Playing));
        assert_eq!(session.position, None);
    }

    #[test]
    fn the_clock_of_the_tv_cannot_be_read() {
        let state =
            "state=PlaybackState {state=3, position=60000, speed=1.0, updated=1000000, actions=0}";
        for clock in [
            "",
            "uptime \n",
            "uptime none 1.0\n",
            "uptime -1 2\n",
            "uptime NaN 2\n",
        ] {
            let output = output(state).replace("uptime 1030.00 2000.00\n", clock);
            let media = read(&output);
            assert_eq!(media.clock, None, "{clock:?}");
            assert_eq!(
                media.sessions[0].position_at(media.clock),
                Some(Duration::from_secs(60)),
                "{clock:?}"
            );
        }
        // A text of the TV is not taken for the clock once the clock line was there.
        let output = output("uptime 5.00 5.00").replace("uptime 1030.00 2000.00", "uptime ");
        assert_eq!(read(&output).clock, None);
    }

    #[test]
    fn no_session() {
        let media = read("  Media button session is null\n  Sessions Stack - have 0 sessions:\n");
        assert_eq!(media, Media::default());
    }

    #[test]
    fn unknown_lines_between_known_ones() {
        let session = one(
            "      vendorFlag=1\n      active=true\n      vendor state=9\n      \
             state=PlaybackState {state=2, position=5, speed=0.0, updated=9, actions=0}\n      \
             vendor: package=x\n      metadata: size=1, description=The title, null, null",
        );
        assert!(session.active);
        assert_eq!(session.state, Some(PlaybackState::Paused));
        assert_eq!(session.title.as_deref(), Some("The title"));
        assert_eq!(session.package, "com.example.tv");
    }

    #[test]
    fn a_description_of_another_form_is_read_as_far_as_it_goes() {
        let read = |description: &str| {
            let session = one(&format!("metadata: size=1, description={description}"));
            (session.title, session.subtitle)
        };
        let some = |text: &str| Some(text.to_owned());
        assert_eq!(read("Title, Sub, Text"), (some("Title"), some("Sub")));
        assert_eq!(read("A, B, Sub, Text"), (some("A, B"), some("Sub")));
        assert_eq!(read("Title, Sub"), (some("Title"), some("Sub")));
        assert_eq!(read("Title"), (some("Title"), None));
        assert_eq!(read("null, null, null"), (None, None));
        assert_eq!(read(", , "), (None, None));
        assert_eq!(read("Title, Sub, "), (some("Title"), some("Sub")));
        assert_eq!(one("metadata: size=0").title, None);
    }

    #[test]
    fn a_heading_is_told_by_its_tag_written_twice() {
        let read = |line| match heading(line) {
            Some(Heading::Session { package, tag }) => Some((package, tag)),
            _ => None,
        };
        assert_eq!(
            read("tag com.example.tv/tag (userId=0)"),
            Some(("com.example.tv", "tag"))
        );
        assert_eq!(
            read("a/b c com.example.tv/a/b c (userId=10)"),
            Some(("com.example.tv", "a/b c"))
        );
        for line in [
            "tag com.example.tv/other (userId=0)",
            "Global priority session is com.example.tv/tag (userId=0)",
            "tag com.example.tv/tag (userId=x)",
            "tag com.example.tv/tag",
            " /  (userId=0)",
            "/ (userId=0)",
        ] {
            assert_eq!(read(line), None, "{line}");
        }
    }

    #[test]
    fn a_long_title() {
        let title = "é".repeat(1000);
        let media = read(&output(&format!(
            "metadata: size=1, description={title}, Sub, null"
        )));
        assert_eq!(
            media.sessions[0].title.as_deref(),
            Some("é".repeat(200).as_str())
        );
        assert_eq!(media.sessions[0].subtitle.as_deref(), Some("Sub"));
        assert!(media.truncated);
    }

    #[test]
    fn a_session_over_a_bound_is_dropped_and_told() {
        // An identifier of 255 bytes is kept, of 256 dropped with its fields.
        for (tag_len, kept) in [(255, true), (256, false), (HEADING_MAX, false)] {
            let tag = "t".repeat(tag_len);
            let output = format!(
                "Sessions Stack - have 2 sessions:\nfirst com.example.tv/first (userId=0)\n\
                 active=true\n{tag} com.example.tv/{tag} (userId=0)\n\
                 metadata: size=1, description=Dropped, null, null\n"
            );
            let media = read(&output);
            assert_eq!(media.sessions.len(), if kept { 2 } else { 1 }, "{tag_len}");
            assert_eq!(media.truncated, !kept, "{tag_len}");
            assert_eq!(media.sessions[0].title, None, "{tag_len}");
        }
        // The 17th session.
        let headings: String = (0..17)
            .map(|n| format!("t{n} p{n}/t{n} (userId=0)\n"))
            .collect();
        let media = read(&format!("Sessions Stack - have 17 sessions:\n{headings}"));
        assert_eq!(media.sessions.len(), SESSIONS_MAX);
        assert_eq!(media.sessions[15].tag, "t15");
        assert!(media.truncated);
    }

    #[test]
    fn another_print_form() {
        for output in [
            "",
            "uptime 1030.00 2000.00\n",
            "uptime 1030.00 2000.00\nCan't find service: media_session\n",
            "MEDIA SESSION SERVICE (dumpsys media_session)\n2 sessions listeners.\n",
            // It announces sessions, and none has the known form.
            "Sessions Stack - have 1 sessions:\n  Session{tag, com.example.tv}\n    state=3\n",
        ] {
            assert_eq!(parse(output), None, "{output:?}");
        }
    }

    #[test]
    fn the_debug_output_shows_no_title() {
        let media = read(fixture!("media-hisense-playing"));
        let text = format!("{media:?}");
        assert!(!text.contains("Tuning") && !text.contains("Mara"), "{text}");
        assert!(text.contains("title: Some(39 characters)"), "{text}");
    }
}
