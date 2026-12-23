//! Whether the probe itself ran all the time while it watched a TV.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use std::time::{Duration, SystemTime};

use tokio::time::{Interval, MissedTickBehavior};

/// How often a watch notes that it runs.
const AWAKE_TICK: Duration = Duration::from_secs(1);

/// How much later than that it has to be to be told: a busy computer is late by less.
const STANDSTILL: Duration = Duration::from_secs(5);

/// The ticks at which a watch calls [`Awake::check`], also when nothing else happens.
pub(super) fn awake_ticks() -> Interval {
    let mut ticks = tokio::time::interval(AWAKE_TICK);
    ticks.set_missed_tick_behavior(MissedTickBehavior::Delay);
    ticks
}

/// Notices that the probe itself did not run, for example because the computer slept or the
/// window it prints to was held. The TV hears nothing from it meanwhile, so the end of a helper
/// or of a connection after it says nothing about the TV.
///
/// By the time of day: the clock for durations stops in standby on some systems. A clock that is
/// set forward during a watch therefore looks the same, which is rare enough.
pub(super) struct Awake {
    seen: SystemTime,
}

impl Awake {
    pub(super) fn new(now: SystemTime) -> Self {
        Self { seen: now }
    }

    /// Notes that the probe runs at `now`; the line to print if it did not for a while.
    pub(super) fn check(&mut self, now: SystemTime) -> Option<String> {
        // A clock that was set back tells nothing.
        let passed = now.duration_since(self.seen).unwrap_or_default();
        self.seen = now;
        (passed >= AWAKE_TICK + STANDSTILL).then(|| {
            format!(
                "this program stood still for about {} s: did the computer sleep, or was this \
                 window held?",
                passed.as_secs()
            )
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_standstill_is_told_once_and_a_late_tick_is_not() {
        let mut now = SystemTime::now();
        let mut awake = Awake::new(now);
        for late in [0, 1, 4] {
            now += AWAKE_TICK + Duration::from_secs(late);
            assert_eq!(awake.check(now), None, "{late} s late");
        }
        now += Duration::from_secs(139);
        let told = awake.check(now).expect("told");
        assert!(
            told.starts_with("this program stood still for about 139 s"),
            "{told}"
        );
        assert_eq!(awake.check(now + AWAKE_TICK), None);
    }

    #[test]
    fn a_clock_that_is_set_back_tells_nothing() {
        let now = SystemTime::now();
        let mut awake = Awake::new(now);
        let earlier = now - Duration::from_secs(3600);
        assert_eq!(awake.check(earlier), None);
        assert_eq!(awake.check(earlier + AWAKE_TICK), None);
    }
}
