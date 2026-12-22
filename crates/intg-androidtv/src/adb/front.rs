//! The app in front of a TV with ADB, and the input it shows (design D7 of the change
//! adb-features). Pure: the time is passed in.
//!
//! Two things tell the app in front: the Android TV Remote connection and the helper program.
//! - [`Told`] is the keeper's part: what the helper tells becomes what the keeper publishes
//!   ([`Front`]). A TV that is not in use names no app. A home screen is published only once it was
//!   in front for [`HOME_HOLD`]: around a wake-up and the end of the screensaver an activity of the
//!   launcher is in front for about a second. It also says when the TV is asked for the input it
//!   shows: when an app comes to the front, [`AFTER_SWITCH`] after the driver switched an input, and
//!   every [`INPUT_INTERVAL`] while an input is shown; never for a TV without inputs.
//! - [`Newest`] is the entity's part: the last change of either source is the app in front. A
//!   source that repeats what it told before changes nothing.
//!
//! [`Now`] is what the keeper publishes of the TV at this moment.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use std::time::{Duration, Instant};

use super::media::{Art, Media};
use crate::apps::Kind;

/// How long a home screen that the helper tells is held back.
pub const HOME_HOLD: Duration = Duration::from_secs(2);

/// How often the TV is asked for the input it shows, while it shows one.
pub const INPUT_INTERVAL: Duration = Duration::from_secs(10);

/// How long after the driver switched an input the TV is asked which one it shows: it needs a
/// moment to show it.
pub const AFTER_SWITCH: Duration = Duration::from_secs(1);

/// The app in front as the helper tells it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum Front {
    /// Not told: no helper runs, or the TV names no app.
    #[default]
    Unknown,
    /// The TV is not in use. It still names its last app, which is not shown.
    Standby,
    /// The package of the app in front of a TV in use.
    App(String),
}

/// What ADB tells of a TV at this moment: published by the keeper of the TV, empty while no helper
/// runs.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Now {
    /// The app in front.
    pub front: Front,
    /// The identifier of the input the TV shows: of the input of the port, where the TV names the
    /// input of a device connected to it. `None` while it shows none or does not tell.
    pub input: Option<String>,
    /// What the app in front plays; `None` while it plays nothing that is shown, and while an
    /// input is shown.
    pub media: Option<Media>,
    /// The artwork of `media`, once it was loaded.
    pub art: Option<Art>,
}

/// What the helper tells of the app in front, and what is asked about the input. See the
/// [module](self).
#[derive(Debug, Default)]
pub struct Told {
    front: Front,
    /// What the published app is; `None` without one.
    kind: Option<Kind>,
    /// A home screen that is held back: its package, and when it is published.
    held: Option<(String, Instant)>,
    /// Whether the TV has inputs in its list: only such a TV is asked.
    has_inputs: bool,
    /// The input the TV said it shows.
    shown: Option<String>,
    /// Whether `shown` was told while the app in front now was in front.
    confirmed: bool,
    /// Whether the TV is to be asked which input it shows.
    wanted: bool,
    /// Whether it is being asked.
    asking: bool,
    /// When it is asked the next time.
    next: Option<Instant>,
}

impl Told {
    /// What is published as the app in front.
    #[must_use]
    pub fn front(&self) -> &Front {
        &self.front
    }

    /// The input the TV shows, as far as it told.
    #[must_use]
    pub fn input(&self) -> Option<&str> {
        self.shown.as_deref()
    }

    /// The app whose media may be shown: one in front of a TV in use that is neither home screen
    /// nor screensaver, while no input is shown.
    #[must_use]
    pub fn playing(&self) -> Option<&str> {
        match &self.front {
            Front::App(app) if self.kind == Some(Kind::App) && self.shown.is_none() => Some(app),
            _ => None,
        }
    }

    /// The helper told the app in front, `None` if the TV names none, and whether the TV is in
    /// use. Whether what is published changed.
    pub fn foreground(&mut self, app: Option<(&str, Kind)>, in_use: bool, now: Instant) -> bool {
        if !in_use {
            return self.publish(Front::Standby, None);
        }
        let Some((package, kind)) = app else {
            return self.publish(Front::Unknown, None);
        };
        if matches!(&self.front, Front::App(front) if front == package) {
            // Back before a home screen in between was published.
            self.held = None;
            return false;
        }
        if kind == Kind::Home {
            if !matches!(&self.held, Some((held, _)) if held == package) {
                self.held = Some((package.to_owned(), now + HOME_HOLD));
            }
            return false;
        }
        self.publish(Front::App(package.to_owned()), Some(kind))
    }

    /// The helper ended: nothing is told any more.
    pub fn ended(&mut self) -> bool {
        self.asking = false;
        self.publish(Front::Unknown, None)
    }

    /// Whether the TV has inputs in its list. One that has none is never asked.
    pub fn set_inputs(&mut self, has_inputs: bool) {
        if self.has_inputs == has_inputs {
            return;
        }
        self.has_inputs = has_inputs;
        if has_inputs {
            self.wanted = self.kind == Some(Kind::App);
        } else {
            (self.shown, self.wanted, self.next) = (None, false, None);
        }
    }

    /// The next time [`tick`](Self::tick) has something to do.
    #[must_use]
    pub fn deadline(&self) -> Option<Instant> {
        let held = self.held.as_ref().map(|(_, at)| *at);
        match (held, self.next) {
            (Some(held), Some(next)) => Some(held.min(next)),
            (held, next) => held.or(next),
        }
    }

    /// The time passed. Whether what is published changed.
    pub fn tick(&mut self, now: Instant) -> bool {
        if self.next.is_some_and(|next| next <= now) {
            self.next = None;
            self.wanted = self.has_inputs;
        }
        match self.held.take_if(|(_, at)| *at <= now) {
            Some((package, _)) => self.publish(Front::App(package), Some(Kind::Home)),
            None => false,
        }
    }

    /// The driver asked the TV to show an input: which one it shows is asked in a moment.
    pub fn switched(&mut self, now: Instant) {
        if self.has_inputs {
            self.next = Some(now + AFTER_SWITCH);
        }
    }

    /// Whether the TV is to be asked now which input it shows: something asks for it, an app is in
    /// front, and it is not being asked.
    #[must_use]
    pub fn asks(&self) -> bool {
        self.has_inputs && self.wanted && !self.asking && self.kind == Some(Kind::App)
    }

    /// The TV is being asked.
    pub fn asked(&mut self) {
        self.asking = true;
        self.wanted = false;
    }

    /// The question was given up before the TV answered: it is asked again.
    pub fn unasked(&mut self) {
        if std::mem::take(&mut self.asking) {
            self.wanted = true;
        }
    }

    /// The TV answered: the input it shows, `None` for none. Whether what is published changed.
    pub fn answered(&mut self, shown: Option<String>, now: Instant) -> bool {
        self.asking = false;
        if self.kind != Some(Kind::App) || !self.has_inputs {
            return false;
        }
        self.confirmed = true;
        self.next = shown.is_some().then(|| now + INPUT_INTERVAL);
        let changed = self.shown != shown;
        self.shown = shown;
        changed
    }

    /// The TV did not answer. An input it told for this app stays, and it is asked again later;
    /// one of the app before is not shown any longer. Whether what is published changed.
    pub fn unanswered(&mut self, now: Instant) -> bool {
        self.asking = false;
        if self.shown.is_none() {
            return false;
        }
        if self.confirmed {
            self.next = Some(now + INPUT_INTERVAL);
            return false;
        }
        self.shown = None;
        true
    }

    /// Publishes the app in front. Another app that can show an input is asked about; an input
    /// that was shown stays until the TV answered, so that it does not disappear for a moment
    /// when the TV's input app comes to the front after the input. Whether something changed.
    fn publish(&mut self, front: Front, kind: Option<Kind>) -> bool {
        self.held = None;
        if self.front == front {
            return false;
        }
        self.front = front;
        self.kind = kind;
        self.next = None;
        self.confirmed = false;
        if kind == Some(Kind::App) {
            self.wanted = self.has_inputs;
        } else {
            (self.shown, self.wanted) = (None, false);
        }
        true
    }
}

/// The app in front by the newest report of either source. See the [module](self).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Newest {
    /// What the Android TV Remote connection told last; `None` for no app.
    remote: Option<String>,
    /// What the helper told last.
    adb: Front,
    app: Option<String>,
}

impl Newest {
    /// The package of the app in front; `None` for none.
    #[must_use]
    pub fn app(&self) -> Option<&str> {
        self.app.as_deref()
    }

    /// The Android TV Remote connection reported the app in front, `None` for none. Whether it
    /// counts: it is another one than it reported before, or ADB tells nothing. Without ADB every
    /// report counts, as it always did.
    pub fn remote(&mut self, app: Option<&str>) -> bool {
        let changed = self.remote.as_deref() != app;
        self.remote = app.map(str::to_owned);
        if !changed && self.adb != Front::Unknown {
            return false;
        }
        self.app.clone_from(&self.remote);
        true
    }

    /// The keeper published what the helper tells. Whether the app in front changed:
    /// - an app counts when the helper did not tell it just before; so the first one after a
    ///   connection and after a standby does;
    /// - a TV that is not in use changes nothing: the power is the remote connection's;
    /// - when the helper tells nothing any more, the app is the one of the remote connection.
    pub fn adb(&mut self, front: &Front) -> bool {
        if self.adb == *front {
            return false;
        }
        self.adb = front.clone();
        let app = match front {
            Front::App(app) => Some(app.as_str()),
            Front::Standby => return false,
            Front::Unknown => self.remote.as_deref(),
        };
        if self.app.as_deref() == app {
            return false;
        }
        self.app = app.map(str::to_owned);
        true
    }

    /// Whether the app in front is the one the helper tells: only then the input and the media it
    /// tells belong to what the entity shows.
    #[must_use]
    pub fn is_adbs(&self) -> bool {
        matches!(&self.adb, Front::App(app) if Some(app) == self.app.as_ref())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOME: &str = "com.google.android.apps.tv.launcherx";
    const SCREENSAVER: &str = "com.google.android.backdrop";
    const NETFLIX: &str = "com.netflix.ninja";
    const YOUTUBE: &str = "com.google.android.youtube.tv";
    const TV_APP: &str = "com.example.tvinput";
    const HDMI_1: &str = "com.example.tvinput/.Service/HW2";

    fn kind(package: &str) -> Kind {
        match package {
            HOME => Kind::Home,
            SCREENSAVER => Kind::Screensaver,
            _ => Kind::App,
        }
    }

    /// What the helper and the remote connection tell, at a time in milliseconds.
    #[derive(Debug, Clone, Copy)]
    enum Tells {
        /// The helper: an app in front of a TV in use.
        Helper(u64, &'static str),
        /// The helper: the TV is not in use, and names this app.
        NotInUse(u64, &'static str),
        /// The remote connection.
        Remote(u64, &'static str),
    }

    /// Plays `sequence` and returns each change of the app in front with its time in milliseconds,
    /// as the entity would show it.
    fn play(sequence: &[Tells], until: u64) -> Vec<(u64, String)> {
        let start = Instant::now();
        let at = |millis: u64| start + Duration::from_millis(millis);
        let mut told = Told::default();
        let mut newest = Newest::default();
        let mut shown = Vec::new();
        let mut steps = sequence.iter().peekable();
        // Every 100 ms, as a clock that is fine enough for the times of the tests.
        for millis in (0..=until).step_by(100) {
            let now = at(millis);
            let mut published = told.deadline().is_some_and(|d| d <= now) && told.tick(now);
            let mut changed = false;
            while let Some(step) = steps.next_if(|step| {
                let (Tells::Helper(t, _) | Tells::NotInUse(t, _) | Tells::Remote(t, _)) = step;
                *t <= millis
            }) {
                match *step {
                    Tells::Helper(_, app) => {
                        published |= told.foreground(Some((app, kind(app))), true, now);
                    }
                    Tells::NotInUse(_, app) => {
                        published |= told.foreground(Some((app, kind(app))), false, now);
                    }
                    Tells::Remote(_, app) => changed |= newest.remote(Some(app)),
                }
            }
            if published {
                changed |= newest.adb(told.front());
            }
            let app = newest.app().unwrap_or_default().to_owned();
            if changed && shown.last().is_none_or(|(_, last)| *last != app) {
                shown.push((millis, app));
            }
        }
        shown
    }

    fn apps(shown: &[(u64, String)]) -> Vec<(u64, &str)> {
        shown.iter().map(|(at, app)| (*at, app.as_str())).collect()
    }

    /// Seen on both devices: the remote connection tells the app first, the helper within the
    /// second it looks in. Neither is slower than the remote connection alone.
    #[test]
    fn a_start_of_an_app() {
        use Tells::{Helper, Remote};
        let shown = play(
            &[
                Remote(0, HOME),
                Helper(100, HOME),
                Remote(3000, NETFLIX),
                Helper(3700, NETFLIX),
            ],
            6000,
        );
        assert_eq!(apps(&shown), [(0, HOME), (3000, NETFLIX)]);
        // Spec "Only ADB tells": a TV whose remote service reports no app gets it from the helper.
        let shown = play(&[Helper(100, HOME), Helper(3700, NETFLIX)], 6000);
        assert_eq!(apps(&shown), [(2100, HOME), (3700, NETFLIX)]);
    }

    /// Spec "The remote connection tells first": the helper still tells the app before.
    #[test]
    fn a_source_that_repeats_an_old_app_changes_nothing() {
        let mut newest = Newest::default();
        assert!(newest.remote(Some(YOUTUBE)));
        assert!(!newest.adb(&Front::App(YOUTUBE.to_owned())), "the same app");
        assert!(newest.is_adbs());
        assert!(newest.remote(Some(NETFLIX)));
        assert!(!newest.adb(&Front::App(YOUTUBE.to_owned())), "told before");
        assert_eq!(newest.app(), Some(NETFLIX));
        assert!(!newest.is_adbs(), "its media is that of another app");
        // And the other way round: a new session of the remote connection repeats its app.
        assert!(newest.adb(&Front::App(HOME.to_owned())));
        assert!(!newest.remote(Some(NETFLIX)));
        assert_eq!(newest.app(), Some(HOME));
        assert!(newest.remote(None));
        assert_eq!(newest.app(), None);
    }

    /// Seen on both devices: at a wake-up an activity of the launcher is in front for about a
    /// second before the app that was in front. The home screen is not shown in between.
    #[test]
    fn a_wake_up_with_a_short_launcher_activity() {
        use Tells::{Helper, NotInUse, Remote};
        let shown = play(
            &[
                Remote(0, NETFLIX),
                Helper(100, NETFLIX),
                NotInUse(5000, NETFLIX),
                Helper(60_000, HOME),
                Helper(61_000, NETFLIX),
            ],
            65_000,
        );
        assert_eq!(apps(&shown), [(0, NETFLIX)]);
        // The user left the app before the standby: the home screen stays, and is shown after 2 s.
        let shown = play(
            &[
                Helper(100, NETFLIX),
                NotInUse(5000, NETFLIX),
                Helper(60_000, HOME),
            ],
            65_000,
        );
        assert_eq!(apps(&shown), [(100, NETFLIX), (62_000, HOME)]);
        // The remote connection tells the home screen too: at once.
        let shown = play(
            &[
                Helper(100, NETFLIX),
                NotInUse(5000, NETFLIX),
                Helper(60_000, HOME),
                Remote(60_300, HOME),
            ],
            65_000,
        );
        assert_eq!(apps(&shown), [(100, NETFLIX), (60_300, HOME)]);
    }

    /// Spec "End of the screensaver": the launcher for a second, then the app.
    #[test]
    fn the_screensaver_and_its_end() {
        use Tells::Helper;
        let shown = play(
            &[
                Helper(0, NETFLIX),
                Helper(10_000, SCREENSAVER),
                Helper(20_000, HOME),
                Helper(21_000, NETFLIX),
            ],
            25_000,
        );
        assert_eq!(
            apps(&shown),
            [(0, NETFLIX), (10_000, SCREENSAVER), (21_000, NETFLIX)]
        );
        // It ended at the home screen.
        let shown = play(
            &[
                Helper(0, HOME),
                Helper(10_000, SCREENSAVER),
                Helper(20_000, HOME),
            ],
            25_000,
        );
        assert_eq!(
            apps(&shown),
            [(2000, HOME), (10_000, SCREENSAVER), (22_000, HOME)]
        );
    }

    /// Spec "Standby": the TV still names its app, which changes nothing; nor does the app the
    /// helper names when the TV names another one in standby.
    #[test]
    fn standby() {
        let now = Instant::now();
        let mut told = Told::default();
        let app = |app: &'static str| Some((app, kind(app)));
        assert!(told.foreground(app(NETFLIX), true, now));
        assert_eq!(told.playing(), Some(NETFLIX));
        assert!(told.foreground(app(NETFLIX), false, now));
        assert_eq!(*told.front(), Front::Standby);
        assert_eq!(told.playing(), None, "no media of a TV in standby");
        assert!(!told.foreground(app(YOUTUBE), false, now));
        assert_eq!(told.deadline(), None);

        let mut newest = Newest::default();
        newest.remote(Some(NETFLIX));
        newest.adb(&Front::App(NETFLIX.to_owned()));
        assert!(!newest.adb(&Front::Standby));
        assert_eq!(newest.app(), Some(NETFLIX));
        assert!(!newest.is_adbs());
        // The same app after the standby counts as told anew.
        assert!(newest.remote(Some(HOME)));
        assert!(newest.adb(&Front::App(NETFLIX.to_owned())));
        assert_eq!(newest.app(), Some(NETFLIX));
    }

    /// Design "Risks": after two quick changes the helper can tell the first app after the remote
    /// connection told the second. It shows until the helper looks again.
    #[test]
    fn two_quick_changes() {
        use Tells::{Helper, Remote};
        let shown = play(
            &[
                Remote(0, HOME),
                Helper(0, HOME),
                Remote(1000, NETFLIX),
                Remote(1400, YOUTUBE),
                Helper(1500, NETFLIX),
                Helper(2500, YOUTUBE),
            ],
            5000,
        );
        assert_eq!(
            apps(&shown),
            [
                (0, HOME),
                (1000, NETFLIX),
                (1400, YOUTUBE),
                (1500, NETFLIX),
                (2500, YOUTUBE)
            ]
        );
    }

    /// The helper ended, or ADB was closed: the app is the one of the remote connection again.
    #[test]
    fn without_the_helper_the_app_is_the_one_of_the_remote_connection() {
        let mut newest = Newest::default();
        assert!(
            newest.adb(&Front::App(NETFLIX.to_owned())),
            "only ADB tells"
        );
        assert!(newest.adb(&Front::Unknown));
        assert_eq!(newest.app(), None);
        assert!(newest.remote(Some(YOUTUBE)));
        assert!(!newest.adb(&Front::App(YOUTUBE.to_owned())), "the same app");
        assert!(newest.is_adbs());
        assert!(!newest.adb(&Front::Unknown), "the same app");
        assert_eq!(newest.app(), Some(YOUTUBE));
        // Every report counts then, as without ADB.
        assert!(newest.remote(Some(YOUTUBE)));

        let now = Instant::now();
        let mut told = Told::default();
        told.foreground(Some((NETFLIX, Kind::App)), true, now);
        assert!(told.ended());
        assert_eq!(*told.front(), Front::Unknown);
        assert!(!told.ended());
        // A TV in use that names no app tells nothing.
        told.foreground(Some((NETFLIX, Kind::App)), true, now);
        assert!(told.foreground(None, true, now));
        assert_eq!(*told.front(), Front::Unknown);
    }

    /// A TV set with an app in front: the helper told it at `now`.
    fn tv_set(app: &'static str, now: Instant) -> Told {
        let mut told = Told::default();
        told.set_inputs(true);
        told.foreground(Some((app, kind(app))), true, now);
        told
    }

    /// Design D7: the TV is asked when an app comes to the front that is neither home screen nor
    /// screensaver, and every 10 s while an input is shown.
    #[test]
    fn the_shown_input_is_asked_for_when_an_app_comes_and_while_one_is_shown() {
        let start = Instant::now();
        let secs = |s: u64| start + Duration::from_secs(s);
        let mut told = tv_set(TV_APP, start);
        assert!(told.asks());
        told.asked();
        assert!(!told.asks(), "one question at a time");
        assert!(told.answered(Some(HDMI_1.to_owned()), start));
        assert_eq!(told.input(), Some(HDMI_1));
        assert_eq!(told.playing(), None, "no media while an input is shown");
        assert_eq!(told.deadline(), Some(secs(10)));
        assert!(!told.tick(secs(9)));
        assert!(!told.asks());
        assert!(!told.tick(secs(10)));
        assert!(told.asks());
        told.asked();
        // Switched on the TV: the next answer tells it.
        assert!(told.answered(Some("other".to_owned()), secs(10)));
        assert_eq!(told.deadline(), Some(secs(20)));
        // The same input changes nothing.
        told.tick(secs(20));
        told.asked();
        assert!(!told.answered(Some("other".to_owned()), secs(20)));

        // An app comes: the input is not shown any more once the TV said so, and it is not asked
        // again while none is shown.
        assert!(told.foreground(Some((NETFLIX, Kind::App)), true, secs(21)));
        assert_eq!(told.input(), Some("other"), "until the TV answered");
        assert!(told.asks());
        told.asked();
        assert!(told.answered(None, secs(21)));
        assert_eq!((told.input(), told.playing()), (None, Some(NETFLIX)));
        assert_eq!(told.deadline(), None);
        assert!(!told.asks());
    }

    #[test]
    fn the_home_screen_the_screensaver_and_a_standby_are_not_asked_about() {
        let start = Instant::now();
        for app in [HOME, SCREENSAVER] {
            let mut told = tv_set(TV_APP, start);
            told.asked();
            told.answered(Some(HDMI_1.to_owned()), start);
            told.foreground(Some((app, kind(app))), true, start);
            told.tick(start + HOME_HOLD);
            assert_eq!(*told.front(), Front::App(app.to_owned()));
            assert_eq!(told.input(), None, "{app}");
            assert!(!told.asks(), "{app}");
            assert_eq!(told.deadline(), None, "{app}");
        }
        let mut told = tv_set(TV_APP, start);
        told.asked();
        told.answered(Some(HDMI_1.to_owned()), start);
        told.foreground(Some((TV_APP, Kind::App)), false, start);
        assert_eq!((told.input(), told.deadline()), (None, None));
        assert!(!told.asks());
        // An answer that arrives now is not used.
        assert!(!told.answered(Some(HDMI_1.to_owned()), start));
        assert_eq!(told.input(), None);
    }

    /// A streaming box has no inputs: it is never asked. Once the list has some, it is.
    #[test]
    fn a_tv_without_inputs_is_never_asked() {
        let start = Instant::now();
        let mut told = Told::default();
        told.foreground(Some((NETFLIX, Kind::App)), true, start);
        told.switched(start);
        assert!(!told.asks());
        assert_eq!(told.deadline(), None);
        told.set_inputs(true);
        assert!(told.asks());
        told.asked();
        told.answered(Some(HDMI_1.to_owned()), start);
        told.set_inputs(false);
        assert_eq!((told.input(), told.deadline()), (None, None));
        assert!(!told.asks());
    }

    /// Design D7: after the driver switched an input the TV is asked, also while the TV's input app
    /// stays in front, where nothing else tells the change.
    #[test]
    fn the_shown_input_is_asked_for_after_a_switch() {
        let start = Instant::now();
        let mut told = tv_set(TV_APP, start);
        told.asked();
        told.answered(Some(HDMI_1.to_owned()), start);
        told.switched(start + Duration::from_secs(3));
        assert_eq!(told.deadline(), Some(start + Duration::from_secs(4)));
        told.tick(start + Duration::from_secs(4));
        assert!(told.asks());
        // From the home screen: asked once the TV's input app is in front.
        let mut told = tv_set(HOME, start);
        told.tick(start + HOME_HOLD);
        told.switched(start + HOME_HOLD);
        told.tick(start + HOME_HOLD + AFTER_SWITCH);
        assert!(!told.asks(), "the home screen shows no input");
        told.foreground(Some((TV_APP, Kind::App)), true, start + HOME_HOLD * 2);
        assert!(told.asks());
    }

    /// A question without an answer: the input stays and is asked for again; the one of the app
    /// before goes. A question given up for a reading of the lists is asked again.
    #[test]
    fn a_question_without_an_answer() {
        let start = Instant::now();
        let mut told = tv_set(TV_APP, start);
        told.asked();
        assert!(!told.unanswered(start), "nothing was shown");
        assert_eq!(told.deadline(), None);
        assert!(!told.asks());

        told.switched(start);
        told.tick(start + AFTER_SWITCH);
        told.asked();
        told.answered(Some(HDMI_1.to_owned()), start);
        told.tick(start + INPUT_INTERVAL);
        told.asked();
        assert!(!told.unanswered(start + INPUT_INTERVAL));
        assert_eq!(told.input(), Some(HDMI_1));
        assert_eq!(told.deadline(), Some(start + INPUT_INTERVAL * 2));

        told.foreground(Some((NETFLIX, Kind::App)), true, start);
        told.asked();
        assert!(told.unanswered(start), "it was the input of another app");
        assert_eq!(told.input(), None);

        let mut told = tv_set(TV_APP, start);
        told.asked();
        told.unasked();
        assert!(told.asks());
        told.unasked();
        assert!(told.asks());
    }

    /// A home screen that is held back is published at its time, and not after another app came.
    #[test]
    fn a_home_screen_is_held_back_for_two_seconds() {
        let start = Instant::now();
        let mut told = Told::default();
        let home = Some((HOME, Kind::Home));
        assert!(!told.foreground(home, true, start));
        assert_eq!(*told.front(), Front::Unknown);
        assert_eq!(told.deadline(), Some(start + HOME_HOLD));
        // Told again: the time does not start again.
        assert!(!told.foreground(home, true, start + Duration::from_secs(1)));
        assert_eq!(told.deadline(), Some(start + HOME_HOLD));
        assert!(!told.tick(start + Duration::from_millis(1999)));
        assert!(told.tick(start + HOME_HOLD));
        assert_eq!(*told.front(), Front::App(HOME.to_owned()));
        assert_eq!((told.playing(), told.deadline()), (None, None));
        // Netflix, the home screen for a moment, Netflix: nothing changes.
        let mut told = Told::default();
        told.foreground(Some((NETFLIX, Kind::App)), true, start);
        assert!(!told.foreground(home, true, start));
        assert!(!told.foreground(Some((NETFLIX, Kind::App)), true, start));
        assert_eq!(told.deadline(), None);
        assert!(!told.tick(start + HOME_HOLD));
        assert_eq!(*told.front(), Front::App(NETFLIX.to_owned()));
    }
}
