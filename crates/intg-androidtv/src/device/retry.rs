//! The retry policy of the connections of a TV is the SDK's `supervisor::RetryPolicy` (ADR 0003
//! item 4; design D4 of the change device-connection, D2 of the change sdk-update), which the
//! machine builds from the TV's reconnection settings (design D1 of the change reconnect-policy):
//! the initial delay, the maximum delay and the growth factor are the TV's, the jitter, the
//! stable uptime and the least gap between two attempts the SDK's. This module holds what the SDK
//! keeps private: the random source of the `sample` that shortens a delay. It does no I/O and
//! reads no clock.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher, Hasher};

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
    use std::time::Duration;

    use super::*;
    use crate::device::machine::Reconnect;
    use crate::store::Options;

    /// The numbers of the spec `connection-lifecycle` ("Failed attempts are retried with a
    /// growing delay", "A connection that ends soon counts as a failed attempt") are those of the
    /// policy of a TV with the default options: the TV's 500 ms, 5 s and factor 2.0 (design D3 of
    /// the change reconnect-policy), the SDK's 50 ms, 30 s stable and 0.2 jitter. A difference
    /// here is a change of the SDK or of the defaults to review against the spec, not a test to
    /// adjust.
    #[test]
    fn the_policy_of_the_default_options_has_the_numbers_of_the_spec() {
        let options = Options::default();
        let policy = Reconnect::from_millis(
            options.reconnect_initial_ms(),
            options.reconnect_max_ms(),
            options.reconnect_factor_tenths(),
        )
        .policy();
        assert_eq!(policy.initial(), Duration::from_millis(500));
        assert_eq!(policy.max(), Duration::from_secs(5));
        assert!((policy.factor() - 2.0).abs() < f64::EPSILON);
        assert_eq!(policy.min_gap(), Duration::from_millis(50));
        assert_eq!(policy.stable_after(), Duration::from_secs(30));
        assert!((policy.jitter() - 0.2).abs() < f64::EPSILON);
        let delays: Vec<_> = (1..=8)
            .map(|failed| policy.delay(failed, 0.0).as_millis())
            .collect();
        assert_eq!(delays, [500, 1000, 2000, 4000, 5000, 5000, 5000, 5000]);
        assert_eq!(policy.delay(1, 1.0), Duration::from_millis(400));
        assert!(!policy.is_stable(Duration::from_millis(29_999)));
        assert!(policy.is_stable(Duration::from_secs(30)));
    }

    #[test]
    fn the_jitter_is_a_fraction_that_varies() {
        let values: Vec<_> = (0..16).map(|_| jitter()).collect();
        assert!(values.iter().all(|value| (0.0..1.0).contains(value)));
        assert!(values.iter().any(|value| *value != values[0]));
    }
}
