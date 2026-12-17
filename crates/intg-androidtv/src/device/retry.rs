//! The retry policy of the connections of a TV: the model of the SDK's supervisor, re-implemented
//! as plain functions (ADR 0003 item 4, design D4 of the change device-connection).
//!
//! The numbers are those of `ucr_integration::supervisor` at the pinned revision: the first
//! attempt at once, then half a second, doubled per further failure up to 30 seconds, each delay
//! shortened by a random part of up to a fifth; at least 50 ms between the end of an attempt and
//! the start of the next; a connection that was up for 30 seconds starts the delays over. The
//! machine applies them; this module only computes. It does no I/O and reads no clock.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher, Hasher};
use std::time::Duration;

/// The delay after the first failed attempt.
pub const INITIAL_DELAY: Duration = Duration::from_millis(500);

/// The longest delay.
pub const MAX_DELAY: Duration = Duration::from_secs(30);

/// The least time between the end of an attempt and the start of the next one, also after a
/// wake, a connection that was stable, or an address that was found.
pub const MIN_GAP: Duration = Duration::from_millis(50);

/// How long a connection is up before its end starts the delays over.
pub const STABLE_AFTER: Duration = Duration::from_secs(30);

/// The largest part by which a delay is shortened at random.
pub const JITTER: f64 = 0.2;

/// The delay before the attempt that follows `failed` attempts in a row: [`INITIAL_DELAY`],
/// doubled per further failure, at most [`MAX_DELAY`], shortened by `jitter` × [`JITTER`].
///
/// `jitter` is taken in `0.0..=1.0`; a value outside is limited to it, and one that is not a
/// number counts as `0.0`, so an injected source can never make the delay invalid. The result is
/// never below [`MIN_GAP`].
#[must_use]
pub fn delay(failed: u32, jitter: f64) -> Duration {
    let exponent = i32::try_from(failed.saturating_sub(1).min(32)).unwrap_or(32);
    let doubled = 2_f64.powi(exponent);
    let delay = (INITIAL_DELAY.as_secs_f64() * doubled).min(MAX_DELAY.as_secs_f64());
    let jitter = if jitter.is_nan() {
        0.0
    } else {
        jitter.clamp(0.0, 1.0)
    };
    Duration::from_secs_f64(delay * (1.0 - jitter * JITTER)).max(MIN_GAP)
}

/// A random number in `0.0..1.0`, the production source of the jitter. The standard library
/// seeds each `RandomState` anew, as the SDK's supervisor uses it; no dependency is needed.
#[must_use]
pub fn jitter() -> f64 {
    let random = RandomState::new().build_hasher().finish();
    // The upper 53 bits: what a float holds exactly.
    (random >> 11) as f64 / (1_u64 << 53) as f64
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    /// The documented numbers of the SDK's supervisor (`supervisor.rs`, constants and the tests
    /// of `delay()` at the pinned revision). A difference here is a change of the SDK to review,
    /// not a test to adjust.
    #[test]
    fn the_numbers_are_those_of_the_supervisor() {
        assert_eq!(INITIAL_DELAY, Duration::from_millis(500));
        assert_eq!(MIN_GAP, Duration::from_millis(50));
        assert_eq!(MAX_DELAY, Duration::from_secs(30));
        assert_eq!(STABLE_AFTER, Duration::from_secs(30));
        assert!((JITTER - 0.2).abs() < f64::EPSILON);
    }

    #[test]
    fn the_delay_doubles_up_to_the_maximum() {
        let delays: Vec<_> = (1..=8)
            .map(|failed| delay(failed, 0.0).as_millis())
            .collect();
        assert_eq!(delays, [500, 1000, 2000, 4000, 8000, 16000, 30000, 30000]);
        assert_eq!(delay(u32::MAX, 0.0), MAX_DELAY);
    }

    #[test]
    fn the_delay_is_shortened_by_up_to_a_fifth() {
        let table = [
            (1, 0.5, Duration::from_millis(450)),
            (1, 1.0, Duration::from_millis(400)),
            (1, 7.0, Duration::from_millis(400)),
            (9, 1.0, Duration::from_secs(24)),
            (1, -3.0, Duration::from_millis(500)),
            (1, f64::NAN, Duration::from_millis(500)),
        ];
        for (failed, jitter, expected) in table {
            assert_eq!(delay(failed, jitter), expected, "delay({failed}, {jitter})");
        }
    }

    #[test]
    fn the_jitter_is_a_fraction_that_varies() {
        let values: Vec<_> = (0..16).map(|_| jitter()).collect();
        assert!(values.iter().all(|value| (0.0..1.0).contains(value)));
        assert!(values.iter().any(|value| *value != values[0]));
    }

    proptest! {
        /// Every delay lies between four fifths of the undisturbed delay and that delay, and is
        /// never below the gap between two attempts.
        #[test]
        fn a_delay_stays_within_its_jitter(failed in 0..80u32, jitter in -1.0..2.0f64) {
            let full = delay(failed, 0.0);
            let shortened = delay(failed, jitter);
            prop_assert!(shortened <= full);
            prop_assert!(shortened >= full.mul_f64(0.8).saturating_sub(Duration::from_nanos(1)));
            prop_assert!(shortened >= MIN_GAP);
        }
    }
}
