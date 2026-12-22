//! The app in front and the TV's wakefulness (design D3 of the change adb-helper).
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.
//!
//! ```text
//!     mResumedActivity: ActivityRecord{a00001 u0 com.example.1/.MainActivity t319}
//!   ResumedActivity: ActivityRecord{a00001 u0 com.example.1/.MainActivity t319}
//!   mWakefulness=Awake
//! ```
//!
//! Android 14 prints `topResumedActivity=` in place of `mResumedActivity:`.

use super::{FOREGROUND_OUTPUT_LIMIT, Query, component};
use crate::core::model::{Component, Wakefulness};

/// Asks for the resumed activity and the wakefulness.
pub const QUERY: Query = Query {
    name: "foreground",
    command: "dumpsys activity activities | grep -E 'mResumedActivity|topResumedActivity|ResumedActivity'; \
              dumpsys power | grep mWakefulness=",
    output: FOREGROUND_OUTPUT_LIMIT,
};

/// The lines that name the resumed activity, the preferred one first: the first is printed by
/// Android 11, 12 and 14, the second by Android 14, the third by Android 11 and 12.
const RESUMED: [&str; 3] = [
    "ResumedActivity:",
    "topResumedActivity=",
    "mResumedActivity:",
];

/// The app in front and the wakefulness of the TV.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Foreground {
    /// The activity the TV names as resumed; `None` if it names none.
    ///
    /// It is reported as the TV prints it: a TV in standby still names the last app. Show an app
    /// only while [`Wakefulness::in_use`] is true.
    pub activity: Option<Component>,
    /// Whether the TV is awake.
    pub wakefulness: Wakefulness,
    /// Whether the activity was dropped because its name is over the bound of an identifier.
    pub truncated: bool,
}

/// Reads the output of [`QUERY`]. `None` if it holds neither a line that names the resumed
/// activity nor the one with the wakefulness.
#[must_use]
pub fn parse(output: &str) -> Option<Foreground> {
    let mut known = false;
    let mut truncated = false;
    let mut activities: [Option<Component>; RESUMED.len()] = [const { None }; RESUMED.len()];
    let mut wakefulness = None;
    for line in output.lines().map(str::trim) {
        if let Some(word) = line.strip_prefix("mWakefulness=") {
            known = true;
            wakefulness.get_or_insert(Wakefulness::from_word(word.trim_end()));
            continue;
        }
        for (prefix, activity) in RESUMED.iter().zip(&mut activities) {
            if let Some(rest) = line.strip_prefix(prefix) {
                known = true;
                if activity.is_none() {
                    *activity = record(rest, &mut truncated);
                }
            }
        }
    }
    let activity = activities.into_iter().flatten().next();
    known.then(|| Foreground {
        // Another line of the same activity may have been read.
        truncated: truncated && activity.is_none(),
        activity,
        wakefulness: wakefulness.unwrap_or(Wakefulness::Unknown),
    })
}

/// The activity of `ActivityRecord{<hash> u<user> <package>/<activity> t<task>}`: the first word
/// with a `/` after the user.
fn record(text: &str, truncated: &mut bool) -> Option<Component> {
    let (_, inside) = text.split_once("ActivityRecord{")?;
    let word = inside
        .split_ascii_whitespace()
        .skip_while(|word| !is_user(word))
        .skip(1)
        .find(|word| word.contains('/'))?;
    component(word.trim_end_matches('}'), truncated)
}

/// Whether `word` is `u<number>`.
fn is_user(word: &str) -> bool {
    word.strip_prefix('u')
        .is_some_and(|user| !user.is_empty() && user.bytes().all(|b| b.is_ascii_digit()))
}

#[cfg(test)]
mod tests {
    use super::super::fixture;
    use super::*;

    fn read(output: &str) -> Foreground {
        parse(output).expect("recognised")
    }

    fn activity(output: &str) -> String {
        read(output).activity.expect("an activity").to_string()
    }

    #[test]
    fn the_command_is_that_of_the_design() {
        assert_eq!(
            QUERY.command,
            "dumpsys activity activities | grep -E \
             'mResumedActivity|topResumedActivity|ResumedActivity'; \
             dumpsys power | grep mWakefulness="
        );
        assert_eq!(QUERY.output, 16 * 1024);
    }

    #[test]
    fn each_fixture_names_its_activity() {
        const APP: &str = "com.example.1/com.example.1.app.activity.MainActivity";
        for (name, output, expected) in [
            (
                "shield-home",
                fixture!("foreground-shield-home"),
                "com.google.android.tvlauncher/com.google.android.tvlauncher.MainActivity",
            ),
            ("shield-app", fixture!("foreground-shield-app"), APP),
            (
                "philips-app",
                fixture!("foreground-philips-app"),
                "com.example.5/com.example.5.app.ApplicationMainActivity",
            ),
            (
                "sony-input",
                fixture!("foreground-sony-input"),
                "com.sony.dtv.tvx/com.sony.dtv.tvx.MainActivity",
            ),
            ("sony-app", fixture!("foreground-sony-app"), APP),
            (
                "onn-home",
                fixture!("foreground-onn-home"),
                "com.google.android.apps.tv.launcherx/\
                 com.google.android.apps.tv.launcherx.home.HomeActivity",
            ),
            ("onn-app", fixture!("foreground-onn-app"), APP),
            (
                "hisense-app",
                fixture!("foreground-hisense-app"),
                "com.example.10/com.example.10.MainActivity",
            ),
            (
                "hisense-input",
                fixture!("foreground-hisense-input"),
                "com.vt.tv.tvcenter/com.vt.tv.tvcenter.LiveTVMainActivity",
            ),
            (
                "hisense-playing",
                fixture!("foreground-hisense-playing"),
                APP,
            ),
        ] {
            let foreground = read(output);
            assert_eq!(activity(output), expected, "{name}");
            assert_eq!(foreground.wakefulness, Wakefulness::Awake, "{name}");
            assert!(!foreground.truncated, "{name}");
        }
    }

    #[test]
    fn the_form_of_android_11_and_12() {
        let output = "    mResumedActivity: ActivityRecord{a1 u0 com.example.tv/.Main t1}\n  \
                      ResumedActivity: ActivityRecord{a1 u0 com.example.tv/.Main t1}\n";
        assert_eq!(activity(output), "com.example.tv/com.example.tv.Main");
        // The first line alone is enough.
        let first = output.lines().next().expect("a line");
        assert_eq!(activity(first), "com.example.tv/com.example.tv.Main");
    }

    #[test]
    fn the_form_of_android_14() {
        let output = "      topResumedActivity=ActivityRecord{a1 u0 com.example.tv/.Main t1}\n";
        assert_eq!(activity(output), "com.example.tv/com.example.tv.Main");
    }

    #[test]
    fn a_short_activity_name() {
        let output = "ResumedActivity: ActivityRecord{a1 u0 com.example.tv/.MainActivity t1}";
        let component = read(output).activity.expect("an activity");
        assert_eq!(component.package(), "com.example.tv");
        assert_eq!(component.activity(), "com.example.tv.MainActivity");
    }

    #[test]
    fn the_tv_is_in_standby() {
        let foreground = read(fixture!("foreground-asleep"));
        assert_eq!(foreground.wakefulness, Wakefulness::Asleep);
        assert!(!foreground.wakefulness.in_use());
        assert_eq!(
            foreground.activity.expect("still named").package(),
            "com.example.1"
        );
    }

    #[test]
    fn the_other_words_of_the_wakefulness() {
        let dreaming = read(fixture!("foreground-dreaming"));
        assert_eq!(dreaming.wakefulness, Wakefulness::Dreaming);
        assert!(dreaming.wakefulness.in_use());
        let dozing = read(fixture!("foreground-dozing"));
        assert_eq!(dozing.wakefulness, Wakefulness::Dozing);
        assert_eq!(dozing.activity, None);
        assert_eq!(
            read("mWakefulness=Resting").wakefulness,
            Wakefulness::Unknown
        );
    }

    #[test]
    fn the_lines_are_preferred_in_their_order() {
        let line = |prefix: &str, name: &str| {
            format!("{prefix} ActivityRecord{{a1 u0 com.example.{name}/.Main t1}}\n")
        };
        let old = line("mResumedActivity:", "old");
        let top = line("topResumedActivity=", "top");
        let resumed = line("ResumedActivity:", "resumed");
        let second = line("ResumedActivity:", "second");
        let package = |output: String| read(&output).activity.expect("one").package().to_owned();
        assert_eq!(
            package(format!("{old}{top}{resumed}{second}")),
            "com.example.resumed"
        );
        assert_eq!(package(format!("{old}{top}")), "com.example.top");
        // A line that names none does not hide the next one.
        assert_eq!(
            package(format!("{top}ResumedActivity: null\n")),
            "com.example.top"
        );
    }

    #[test]
    fn nothing_in_front_is_a_value() {
        let foreground = read("  ResumedActivity: null\n  mWakefulness=Awake\n");
        assert_eq!(foreground.activity, None);
        assert_eq!(foreground.wakefulness, Wakefulness::Awake);
        // One of the two is enough.
        assert_eq!(read("  mWakefulness=Awake\n").activity, None);
        assert_eq!(
            read("ResumedActivity: null").wakefulness,
            Wakefulness::Unknown
        );
    }

    #[test]
    fn a_record_that_cannot_be_read_names_no_activity() {
        for record in [
            "",
            "ActivityRecord{",
            "ActivityRecord{a1 u0}",
            "ActivityRecord{a1 u0 t12}",
            "ActivityRecord{a/b com.example.tv/.Main t1}",
            "ActivityRecord{a1 u0 / t1}",
        ] {
            let output = format!("ResumedActivity: {record}");
            assert_eq!(read(&output).activity, None, "{record}");
        }
        // A finishing activity has a further word (AOSP).
        assert_eq!(
            activity("ResumedActivity: ActivityRecord{a1 u10 com.example.tv/.Main t1 f}}"),
            "com.example.tv/com.example.tv.Main"
        );
        assert_eq!(
            activity("ResumedActivity: ActivityRecord{a1 u0 com.example.tv/.Main}"),
            "com.example.tv/com.example.tv.Main"
        );
    }

    #[test]
    fn a_name_over_the_bound_is_dropped_and_told() {
        let long = "a".repeat(256);
        let output = format!("ResumedActivity: ActivityRecord{{a1 u0 {long}/.Main t1}}");
        let foreground = read(&output);
        assert_eq!(foreground.activity, None);
        assert!(foreground.truncated);
    }

    #[test]
    fn another_print_form_is_not_recognised() {
        for output in [
            "",
            "\n",
            "Can't find service: activity",
            "mFocusedApp=ActivityRecord{a1 u0 com.example.tv/.Main t1}",
            "mWakefulnessChanging=false",
        ] {
            assert_eq!(parse(output), None, "{output:?}");
        }
    }
}
