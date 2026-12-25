// SPDX-License-Identifier: MIT

//! Turns a stream of presentation timestamps into frame intervals.

use std::time::Instant;

use super::histogram::Histogram;

/// Tracks the time between consecutive presents of one device.
pub(crate) struct FramePacer {
    last_present: Option<Instant>,
    intervals: Histogram,
}

impl FramePacer {
    /// Creates a pacer that has seen no presents.
    pub(crate) const fn new() -> Self {
        Self {
            last_present: None,
            intervals: Histogram::new(),
        }
    }

    /// Records that a frame was presented at `now`.
    ///
    /// The first present only starts the clock: an interval needs two presents.
    #[inline]
    pub(crate) fn record_present(&mut self, now: Instant) {
        if let Some(previous) = self.last_present.replace(now) {
            self.intervals
                .record(now.saturating_duration_since(previous));
        }
    }

    /// Returns the distribution of the intervals between presents.
    pub(crate) fn intervals(&self) -> &Histogram {
        &self.intervals
    }
}

#[cfg(test)]
mod tests {
    use core::time::Duration;

    use super::*;

    #[test]
    fn given_three_presents_when_recorded_then_two_intervals_are_measured() {
        let frame_time = Duration::from_millis(2);
        let start = Instant::now();
        let mut pacer = FramePacer::new();

        for frame in 0..3 {
            pacer.record_present(start + frame * frame_time);
        }

        assert_eq!(pacer.intervals().count(), 2);
        assert_eq!(pacer.intervals().total(), 2 * frame_time);
    }
}
