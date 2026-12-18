//! The volume command: prints the volume and the output device the TV reports, sets the level or
//! mute, or steps the volume through the remote protocol, and prints what the TV reports after
//! each action. It exists to find out on devices what a TV takes before the driver uses it.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use std::io::Write;
use std::time::Duration;

use androidtv_remote::session::{
    Features, Session, State, Volume, VolumeAdjustment, VolumeControl,
};
use clap::ValueEnum;
use tokio::sync::watch;
use tokio::time::Instant;

use crate::Error;

/// How long the TV may take to report a change after an action, or its volume after the start.
pub(crate) const REPORT_WAIT: Duration = Duration::from_secs(3);

/// The pause between two steps of `--adjust up|down --times <n>`.
pub(crate) const STEP_PAUSE: Duration = Duration::from_millis(300);

/// The most steps of one `--adjust`.
pub(crate) const MAX_TIMES: u32 = 50;

/// One step of `--adjust`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub(crate) enum Adjust {
    /// One step up (`RAISE`).
    Up,
    /// One step down (`LOWER`).
    Down,
    /// Toggles mute (`TOGGLE_MUTE`).
    Mute,
}

impl From<Adjust> for VolumeAdjustment {
    fn from(adjust: Adjust) -> Self {
        match adjust {
            Adjust::Up => Self::Raise,
            Adjust::Down => Self::Lower,
            Adjust::Mute => Self::ToggleMute,
        }
    }
}

/// What the command does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Plan {
    /// The level to set, in the TV's units.
    pub(crate) set: Option<u32>,
    /// The mute state to set.
    pub(crate) mute: Option<bool>,
    /// The step to send.
    pub(crate) adjust: Option<Adjust>,
    /// How often the step is sent.
    pub(crate) times: u32,
    /// How long changes are printed after the actions.
    pub(crate) watch: Duration,
    /// How long the TV may take to report a change ([`REPORT_WAIT`]).
    pub(crate) report_wait: Duration,
    /// The pause between two steps ([`STEP_PAUSE`]).
    pub(crate) step_pause: Duration,
}

/// One request of the plan.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Action {
    Set {
        level: Option<u32>,
        muted: Option<bool>,
    },
    Adjust {
        adjustment: VolumeAdjustment,
        step: u32,
        of: u32,
    },
}

impl Action {
    fn describe(self) -> String {
        match self {
            Self::Set { level, muted } => {
                let mut parts = Vec::new();
                if let Some(level) = level {
                    parts.push(format!("level {level}"));
                }
                if let Some(muted) = muted {
                    parts.push(format!("muted {}", yes_no(muted)));
                }
                format!("set volume: {}", parts.join(", "))
            }
            Self::Adjust {
                adjustment,
                step,
                of,
            } => {
                let name = match adjustment {
                    VolumeAdjustment::Raise => "RAISE",
                    VolumeAdjustment::Lower => "LOWER",
                    VolumeAdjustment::ToggleMute => "TOGGLE_MUTE",
                };
                if of > 1 {
                    format!("adjust volume: {name} ({step} of {of})")
                } else {
                    format!("adjust volume: {name}")
                }
            }
        }
    }
}

impl Plan {
    /// Refuses a combination clap does not catch: several mute toggles.
    pub(crate) fn check(&self) -> Result<(), Error> {
        let steps = matches!(self.adjust, Some(Adjust::Up | Adjust::Down));
        if self.times > 1 && !steps {
            return Err(Error::Input(
                "--times is for --adjust up or --adjust down".to_owned(),
            ));
        }
        Ok(())
    }

    fn actions(&self) -> Vec<Action> {
        if self.set.is_some() || self.mute.is_some() {
            return vec![Action::Set {
                level: self.set,
                muted: self.mute,
            }];
        }
        let Some(adjust) = self.adjust else {
            return Vec::new();
        };
        (1..=self.times)
            .map(|step| Action::Adjust {
                adjustment: adjust.into(),
                step,
                of: self.times,
            })
            .collect()
    }
}

/// Lines of the report, each with the time since the start.
struct Lines<W> {
    out: W,
    started: Instant,
}

impl<W: Write> Lines<W> {
    fn line(&mut self, text: &str) {
        let elapsed = self.started.elapsed().as_secs_f64();
        // A report that cannot be written has no one to tell.
        let _ = writeln!(self.out, "[{elapsed:>6.1} s] {text}");
    }
}

/// The session ended while the command waited.
struct Ended;

/// Runs the plan on `session` and writes the report to `out`.
pub(crate) async fn run(session: &Session, plan: &Plan, out: impl Write) -> Result<(), Error> {
    plan.check()?;
    let mut lines = Lines {
        out,
        started: Instant::now(),
    };
    let actions = plan.actions();
    if !session.info().active.contains(Features::VOLUME) {
        lines.line("the TV did not grant volume: it reports no volume and takes no volume request");
        if !actions.is_empty() {
            return Err(androidtv_remote::Error::VolumeNotGranted.into());
        }
    }
    let mut state = session.state();
    let mut last = state.borrow_and_update().volume.clone();
    match &last {
        Some(volume) => lines.line(&describe(volume)),
        None => {
            let wait = Instant::now() + plan.report_wait;
            match next_volume(&mut state, &mut last, wait).await {
                Ok(Some(volume)) => lines.line(&describe(&volume)),
                Ok(None) => lines.line(&format!(
                    "no volume reported within {} s",
                    plan.report_wait.as_secs_f64()
                )),
                Err(Ended) => return Err(session.closed().await.into()),
            }
        }
    }

    for (i, action) in actions.into_iter().enumerate() {
        if i > 0 {
            // A late report of the step before is still printed.
            let until = Instant::now() + plan.step_pause;
            if print_changes(&mut state, &mut last, until, &mut lines)
                .await
                .is_err()
            {
                return Err(session.closed().await.into());
            }
        }
        if let Action::Set {
            level: Some(level), ..
        } = action
        {
            for note in level_notes(level, last.as_ref()) {
                lines.line(&note);
            }
        }
        let sent = match action {
            Action::Set { level, muted } => session.set_volume(level, muted).await,
            Action::Adjust { adjustment, .. } => session.adjust_volume(adjustment).await,
        };
        if let Err(error) = sent {
            lines.line(&format!("{}: refused: {error}", action.describe()));
            return Err(error.into());
        }
        lines.line(&format!("sent {}", action.describe()));
        let until = Instant::now() + plan.report_wait;
        match next_volume(&mut state, &mut last, until).await {
            Ok(Some(volume)) => lines.line(&describe(&volume)),
            Ok(None) => lines.line(&format!(
                "no change reported within {} s: the TV may ignore it",
                plan.report_wait.as_secs_f64()
            )),
            Err(Ended) => return Err(session.closed().await.into()),
        }
    }

    if !plan.watch.is_zero() {
        let seconds = plan.watch.as_secs();
        lines.line(&format!(
            "watching for {seconds} s; use the TV's own remote to change the volume …"
        ));
        let until = Instant::now() + plan.watch;
        if print_changes(&mut state, &mut last, until, &mut lines)
            .await
            .is_err()
        {
            return Err(session.closed().await.into());
        }
        lines.line(&format!("still connected after {seconds} s"));
    }
    Ok(())
}

/// Prints every change of the volume until `until`.
async fn print_changes<W: Write>(
    state: &mut watch::Receiver<State>,
    last: &mut Option<Volume>,
    until: Instant,
    lines: &mut Lines<W>,
) -> Result<(), Ended> {
    while let Some(volume) = next_volume(state, last, until).await? {
        lines.line(&describe(&volume));
    }
    Ok(())
}

/// Waits until the TV reports a volume other than `last`, at most until `until`; `None` if it
/// did not. Keeps `last` up to date.
async fn next_volume(
    state: &mut watch::Receiver<State>,
    last: &mut Option<Volume>,
    until: Instant,
) -> Result<Option<Volume>, Ended> {
    loop {
        match tokio::time::timeout_at(until, state.changed()).await {
            Err(_) => return Ok(None),
            Ok(Err(_)) => return Err(Ended),
            Ok(Ok(())) => {
                let now = state.borrow_and_update().volume.clone();
                if now != *last {
                    last.clone_from(&now);
                    if let Some(volume) = now {
                        return Ok(Some(volume));
                    }
                }
            }
        }
    }
}

/// One line with everything the TV reports about its volume.
fn describe(volume: &Volume) -> String {
    let device = volume
        .device_id
        .map_or_else(|| "not reported".to_owned(), |id| id.to_string());
    format!(
        "volume {} (range {} to {}), muted {}, control {}; output device {device}, type {} ({}), \
         name {:?}",
        reported(volume.level),
        reported(volume.min),
        reported(volume.max),
        volume.muted.map_or("not reported", yes_no),
        volume.control,
        volume.device_type,
        device_type_name(volume.device_type),
        volume.device_name,
    )
}

/// What is unusual about setting `level` on a TV that reported `volume`. The level is sent
/// anyway: what the TV does with it is what the command is for.
fn level_notes(level: u32, volume: Option<&Volume>) -> Vec<String> {
    let Some(volume) = volume else {
        return Vec::new();
    };
    let mut notes = Vec::new();
    if let (Some(min), Some(max)) = (volume.min, volume.max)
        && (level < min || level > max)
    {
        notes.push(format!(
            "note: {level} is outside the range the TV reports, {min} to {max}; sent anyway"
        ));
    }
    if volume.control != VolumeControl::Variable {
        notes.push(format!(
            "note: the TV reports the volume control as {}, not variable; it may not take a level",
            volume.control
        ));
    }
    notes
}

fn yes_no(value: bool) -> &'static str {
    if value { "yes" } else { "no" }
}

/// A level as the TV reported it, or "not reported": the TV sends levels only for an output
/// device with a variable volume.
fn reported(level: Option<u32>) -> String {
    level.map_or_else(|| "not reported".to_owned(), |level| level.to_string())
}

/// The name of an output device type: Android's `AudioDeviceInfo.TYPE_*`.
fn device_type_name(device_type: i32) -> &'static str {
    match device_type {
        0 => "unknown",
        1 => "built-in earpiece",
        2 => "built-in speaker",
        3 => "wired headset",
        4 => "wired headphones",
        5 => "analog line",
        6 => "digital line",
        7 => "Bluetooth SCO",
        8 => "Bluetooth A2DP",
        9 => "HDMI",
        10 => "HDMI ARC",
        11 => "USB device",
        12 => "USB accessory",
        13 => "dock",
        14 => "FM",
        15 => "built-in microphone",
        16 => "FM tuner",
        17 => "TV tuner",
        18 => "telephony",
        19 => "aux line",
        20 => "IP",
        21 => "bus",
        22 => "USB headset",
        23 => "hearing aid",
        24 => "built-in speaker (safe)",
        25 => "remote submix",
        26 => "BLE headset",
        27 => "BLE speaker",
        28 => "echo reference",
        29 => "HDMI eARC",
        30 => "BLE broadcast",
        31 => "analog dock",
        _ => "a type the probe does not know",
    }
}

#[cfg(test)]
mod tests {
    use androidtv_remote::session::Options;
    use fake_tv::{SimulatedTv, TvConfig, VolumeRequest};

    use super::*;

    fn plan() -> Plan {
        Plan {
            set: None,
            mute: None,
            adjust: None,
            times: 1,
            watch: Duration::ZERO,
            report_wait: Duration::from_millis(500),
            step_pause: Duration::from_millis(10),
        }
    }

    /// A receiver over HDMI ARC at 20 of 0 to 50.
    fn receiver() -> Volume {
        Volume {
            level: Some(20),
            max: Some(50),
            muted: Some(false),
            min: Some(0),
            control: VolumeControl::Variable,
            device_id: Some(7),
            device_type: 10,
            device_name: "AV receiver".to_owned(),
        }
    }

    async fn session(tv: &SimulatedTv) -> Session {
        let identity = androidtv_remote::Identity::generate("atv-probe-test")
            .expect("an identity")
            .identity;
        let options = Options {
            timeout: Duration::from_secs(5),
            ..Options::default()
        };
        Session::connect(tv.address(), tv.remote_port(), &identity, options)
            .await
            .expect("connects")
    }

    /// Runs `plan` against a TV that reports `volume`; returns the report and the result.
    async fn report(
        volume: Option<Volume>,
        plan: &Plan,
    ) -> (String, Result<(), Error>, SimulatedTv) {
        let tv = SimulatedTv::start(TvConfig::default()).await;
        if let Some(volume) = volume {
            tv.set_volume(volume);
        }
        let session = session(&tv).await;
        let mut out = Vec::new();
        let result = run(&session, plan, &mut out).await;
        session.close().await;
        let text = String::from_utf8(out).expect("text");
        // Shown with `--nocapture`: what a report looks like.
        println!("{text}");
        (text, result, tv)
    }

    #[test]
    fn a_volume_line_names_everything_the_tv_reports() {
        assert_eq!(
            describe(&receiver()),
            "volume 20 (range 0 to 50), muted no, control variable; output device 7, type 10 \
             (HDMI ARC), name \"AV receiver\""
        );
        let bare = Volume::default();
        assert_eq!(
            describe(&bare),
            "volume not reported (range not reported to not reported), muted not reported, \
             control none; output device not reported, type 0 (unknown), name \"\""
        );
    }

    #[test]
    fn a_level_outside_the_range_or_without_variable_control_gets_a_note() {
        assert!(level_notes(30, Some(&receiver())).is_empty());
        assert!(level_notes(30, None).is_empty());
        let above = level_notes(51, Some(&receiver()));
        assert_eq!(
            above,
            ["note: 51 is outside the range the TV reports, 0 to 50; sent anyway"]
        );
        let raised_floor = Volume {
            min: Some(5),
            ..receiver()
        };
        assert_eq!(level_notes(4, Some(&raised_floor)).len(), 1);
        let incremental = Volume {
            control: VolumeControl::Incremental,
            level: None,
            max: None,
            min: None,
            muted: None,
            ..receiver()
        };
        // Without a reported range only the control is worth a note.
        let notes = level_notes(10, Some(&incremental));
        assert_eq!(notes.len(), 1, "{notes:?}");
        assert!(notes[0].contains("as incremental"), "{notes:?}");
    }

    #[test]
    fn device_types_are_named_as_android_names_them() {
        for (number, name) in [
            (2, "built-in speaker"),
            (9, "HDMI"),
            (10, "HDMI ARC"),
            (29, "HDMI eARC"),
        ] {
            assert_eq!(device_type_name(number), name);
        }
        assert_eq!(device_type_name(99), "a type the probe does not know");
    }

    #[test]
    fn the_plan_becomes_one_request_or_the_steps() {
        let set = Plan {
            set: Some(10),
            mute: Some(false),
            ..plan()
        };
        assert_eq!(
            set.actions(),
            [Action::Set {
                level: Some(10),
                muted: Some(false)
            }]
        );
        let steps = Plan {
            adjust: Some(Adjust::Down),
            times: 3,
            ..plan()
        };
        let actions = steps.actions();
        assert_eq!(actions.len(), 3);
        assert_eq!(actions[2].describe(), "adjust volume: LOWER (3 of 3)");
        assert!(plan().actions().is_empty());
        let toggles = Plan {
            adjust: Some(Adjust::Mute),
            times: 2,
            ..plan()
        };
        assert!(toggles.check().is_err());
    }

    #[tokio::test]
    async fn the_report_shows_the_volume_and_ends_without_an_action() {
        let (text, result, tv) = report(Some(receiver()), &plan()).await;
        result.expect("runs");
        assert!(text.contains("volume 20 (range 0 to 50)"), "{text}");
        assert!(tv.record().volume_requests.is_empty());
    }

    #[tokio::test]
    async fn a_level_and_mute_are_set_and_the_new_volume_is_printed() {
        let plan = Plan {
            set: Some(35),
            mute: Some(true),
            ..plan()
        };
        let (text, result, tv) = report(Some(receiver()), &plan).await;
        result.expect("runs");
        assert!(
            text.contains("sent set volume: level 35, muted yes"),
            "{text}"
        );
        assert!(
            text.contains("volume 35 (range 0 to 50), muted yes"),
            "{text}"
        );
        assert_eq!(
            tv.record().volume_requests,
            [VolumeRequest::Set {
                device_id: Some(7),
                level: Some(35),
                muted: Some(true)
            }]
        );
    }

    #[tokio::test]
    async fn steps_are_sent_one_by_one_and_each_report_is_printed() {
        let plan = Plan {
            adjust: Some(Adjust::Up),
            times: 3,
            ..plan()
        };
        let (text, result, tv) = report(Some(receiver()), &plan).await;
        result.expect("runs");
        for level in 21..=23 {
            assert!(text.contains(&format!("volume {level} (range")), "{text}");
        }
        assert!(text.contains("RAISE (3 of 3)"), "{text}");
        assert_eq!(tv.record().volume_requests.len(), 3);
    }

    #[tokio::test]
    async fn a_request_without_an_effect_is_reported_as_such() {
        // The level the TV already has: the TV reports nothing.
        let plan = Plan {
            set: Some(20),
            ..plan()
        };
        let (text, result, _tv) = report(Some(receiver()), &plan).await;
        result.expect("runs");
        assert!(
            text.contains("no change reported within 0.5 s: the TV may ignore it"),
            "{text}"
        );
    }

    #[tokio::test]
    async fn a_level_out_of_range_is_noted_and_sent() {
        let plan = Plan {
            set: Some(80),
            ..plan()
        };
        let (text, result, tv) = report(Some(receiver()), &plan).await;
        result.expect("runs");
        assert!(text.contains("80 is outside the range"), "{text}");
        // The simulated TV takes its maximum.
        assert!(text.contains("volume 50 (range 0 to 50)"), "{text}");
        assert_eq!(tv.record().volume_requests.len(), 1);
    }

    #[tokio::test]
    async fn without_a_volume_report_nothing_is_sent_and_the_reason_is_printed() {
        let plan = Plan {
            adjust: Some(Adjust::Mute),
            ..plan()
        };
        let (text, result, tv) = report(None, &plan).await;
        assert!(text.contains("no volume reported within 0.5 s"), "{text}");
        assert!(text.contains("refused"), "{text}");
        assert!(
            matches!(
                result,
                Err(Error::Protocol(androidtv_remote::Error::NoVolumeState))
            ),
            "{result:?}"
        );
        assert!(tv.record().volume_requests.is_empty());
    }

    #[tokio::test]
    async fn watching_prints_the_changes_made_at_the_tv() {
        let tv = SimulatedTv::start(TvConfig::default()).await;
        tv.set_volume(receiver());
        let session = session(&tv).await;
        let plan = Plan {
            watch: Duration::from_secs(1),
            ..plan()
        };
        let mut out = Vec::new();
        let change = async {
            tokio::time::sleep(Duration::from_millis(200)).await;
            tv.set_volume(Volume {
                muted: Some(true),
                ..receiver()
            });
        };
        let (result, ()) = tokio::join!(run(&session, &plan, &mut out), change);
        result.expect("runs");
        let text = String::from_utf8(out).expect("text");
        assert!(text.contains("muted yes"), "{text}");
        assert!(text.contains("still connected after 1 s"), "{text}");
    }
}
