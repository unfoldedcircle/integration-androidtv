//! The activities the TV's launcher offers (design D6 of the change adb-helper).
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.
//!
//! ```text
//! 1 activities found:
//!   Activity #0:
//!     priority=0 preferredOrder=0 match=0x108000 specificIndex=-1 isDefault=true
//!     com.example.1/.MainActivity
//! ```
//!
//! The names of the apps are not in this output.

use super::{QUERY_OUTPUT_LIMIT, Query, component};
use crate::core::model::Component;

/// Asks for the activities of the launcher of a TV.
pub const QUERY: Query = Query {
    name: "apps",
    command: "cmd package query-activities --brief -a android.intent.action.MAIN \
              -c android.intent.category.LEANBACK_LAUNCHER",
    output: QUERY_OUTPUT_LIMIT,
};

/// Asks for the activities of the launcher of a phone, in the same form: for an app that has none
/// for a TV.
pub const PHONE_QUERY: Query = Query {
    name: "phone-apps",
    command: "cmd package query-activities --brief -a android.intent.action.MAIN \
              -c android.intent.category.LAUNCHER",
    output: QUERY_OUTPUT_LIMIT,
};

/// The most activities kept.
pub const APPS_MAX: usize = 512;

/// The activities the TV's launcher offers, or those of a phone's launcher.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct Apps {
    /// The activities in the TV's order, at most [`APPS_MAX`]. An app can have several.
    pub activities: Vec<Component>,
    /// Whether an activity was dropped.
    pub truncated: bool,
}

/// Reads the output of [`QUERY`] or [`PHONE_QUERY`]. `None` if it holds neither an activity nor the line that says
/// there is none.
#[must_use]
pub fn parse(output: &str) -> Option<Apps> {
    let mut apps = Apps::default();
    let mut none = false;
    for line in output.lines().map(str::trim) {
        none |= matches!(line, "No activities found" | "0 activities found:");
        let one_word = !line.contains(|c: char| c == '=' || c.is_whitespace());
        if !one_word || !line.contains('/') {
            continue;
        }
        if apps.activities.len() == APPS_MAX {
            apps.truncated = true;
            break;
        }
        apps.activities.extend(component(line, &mut apps.truncated));
    }
    (none || apps != Apps::default()).then_some(apps)
}

#[cfg(test)]
mod tests {
    use super::super::fixture;
    use super::*;

    fn read(output: &str) -> Vec<String> {
        let apps = parse(output).expect("recognised");
        assert!(!apps.truncated);
        apps.activities.iter().map(Component::to_string).collect()
    }

    /// The output for `activities`.
    fn output(activities: &[String]) -> String {
        let mut output = format!("{} activities found:\n", activities.len());
        for (n, activity) in activities.iter().enumerate() {
            output += &format!(
                "  Activity #{n}:\n    priority=0 preferredOrder=0 match=0x108000 \
                 specificIndex=-1 isDefault=true\n    {activity}\n"
            );
        }
        output
    }

    #[test]
    fn the_command_is_that_of_the_design() {
        assert_eq!(
            QUERY.command,
            "cmd package query-activities --brief -a android.intent.action.MAIN \
             -c android.intent.category.LEANBACK_LAUNCHER"
        );
        assert_eq!(QUERY.output, 256 * 1024);
        assert_eq!(
            PHONE_QUERY.command,
            "cmd package query-activities --brief -a android.intent.action.MAIN \
             -c android.intent.category.LAUNCHER"
        );
        assert_eq!(PHONE_QUERY.output, QUERY.output);
    }

    #[test]
    fn the_apps_of_a_shield() {
        assert_eq!(
            read(fixture!("apps-shield")),
            [
                "com.android.tv.settings/com.android.tv.settings.MainSettings",
                "com.android.vending/com.google.android.finsky.tvmainactivity.TvMainActivity",
                "com.example.1/com.example.1.app.activity.ShellActivity",
                "com.example.12/com.example.12.ui.MainActivity",
                "com.example.4/com.example.4.MainActivity",
                "com.example.3/com.example.3.app.MainActivity",
                "com.example.14/com.example.14.Splash",
            ]
        );
    }

    #[test]
    fn the_apps_of_a_philips_tv() {
        assert_eq!(
            read(fixture!("apps-philips")),
            [
                "org.droidtv.eum/org.droidtv.eum.onehelp.HowToTutorials.HowToVideosActivity",
                "com.android.vending/com.google.android.finsky.tvmainactivity.TvMainActivity",
                "com.example.1/com.example.1.app.activity.ShellActivity",
                "com.example.2/com.example.2.app.activity.MainActivity",
                "com.example.8/com.example.8.MainActivity",
                "org.droidtv.channels/org.droidtv.channels.ChannelsLauncherActivity",
                "org.droidtv.playtv/org.droidtv.playtv.PlayTvActivity",
                "com.example.14/com.example.14.Splash",
            ]
        );
    }

    #[test]
    fn the_apps_of_a_sony_tv() {
        // One package has two activities.
        assert_eq!(
            read(fixture!("apps-sony")),
            [
                "com.android.vending/com.google.android.finsky.tvmainactivity.TvMainActivity",
                "com.example.1/com.example.1.app.activity.ShellActivity",
                "com.sony.dtv.timers/com.sony.dtv.activity.TimersMainActivity",
                "com.sony.dtv.tvx/com.sony.dtv.tvx.MainActivity",
                "com.example.13/com.example.13.app.leanback.ui.LaunchActivity",
                "com.example.11/com.example.11.app.atv.features.home.HomeActivity",
                "com.sony.dtv.timers/com.sony.dtv.timers.activity.TimersMainActivity",
            ]
        );
    }

    #[test]
    fn the_apps_of_an_onn() {
        assert_eq!(
            read(fixture!("apps-onn")),
            [
                "com.android.tv.settings/com.android.tv.settings.MainSettings",
                "com.android.vending/com.google.android.finsky.tvmainactivity.TvMainActivity",
                "com.example.1/com.example.1.app.activity.ShellActivity",
                "com.example.16/com.example.16.app.ReactivateActivity",
                "com.example.17/com.example.17.MainActivityDefault",
                "com.example.15/a.a",
            ]
        );
    }

    #[test]
    fn a_tv_with_apps() {
        let activities: Vec<String> = (0..25).map(|n| format!("com.example.{n}/.Main")).collect();
        let apps = read(&output(&activities));
        assert_eq!(apps.len(), 25);
        assert_eq!(apps[24], "com.example.24/com.example.24.Main");
    }

    #[test]
    fn no_apps_is_a_value() {
        // The second is what Android 11 and 14 print for none (AOSP).
        for output in ["0 activities found:\n", "No activities found\r\n"] {
            assert_eq!(parse(output), Some(Apps::default()), "{output:?}");
        }
    }

    #[test]
    fn another_print_form_is_not_recognised() {
        for output in [
            "",
            "cmd: Can't find service: package\n",
            "/system/bin/sh: cmd: not found\n",
            "removed by the tester: list of installed apps\n",
            // It announces activities, and none has the known form.
            "2 activities found:\n  Activity #0:\n    name=com.example.tv/.Main\n",
        ] {
            assert_eq!(parse(output), None, "{output:?}");
        }
    }

    #[test]
    fn an_activity_over_a_bound_is_dropped_and_told() {
        let long = "x".repeat(256);
        let apps = parse(&output(&[
            format!("{long}/.Main"),
            "com.example.tv/.Main".into(),
        ]))
        .expect("recognised");
        assert_eq!(apps.activities.len(), 1);
        assert!(apps.truncated);

        let activities: Vec<String> = (0..513).map(|n| format!("com.example.{n}/.Main")).collect();
        let apps = parse(&output(&activities[..512])).expect("recognised");
        assert_eq!((apps.activities.len(), apps.truncated), (APPS_MAX, false));
        let apps = parse(&output(&activities)).expect("recognised");
        assert_eq!((apps.activities.len(), apps.truncated), (APPS_MAX, true));
    }
}
