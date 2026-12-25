// SPDX-License-Identifier: MIT

//! The last two seconds of frame times, for the HUD's graph.

use core::time::Duration;
use std::time::Instant;

/// Number of columns in the timeline, one per graph point.
pub(crate) const COLUMN_COUNT: usize = 132;

/// How much time the whole timeline covers.
const SPAN: Duration = Duration::from_secs(2);

/// How much time one column covers, in nanoseconds: about 15 ms.
const COLUMN_NANOS: u128 = SPAN.as_nanos() / COLUMN_COUNT as u128;

/// A ring of time slices that each remember the longest frame that ended in them.
///
/// Keeping the longest frame per slice, not every frame, means a single slow frame stays visible
/// at any frame rate, and the memory needed does not depend on the frame rate.
///
/// # Invariants
///
/// `head` is below [`COLUMN_COUNT`] and is the column for the slice that starts at `head_started`.
pub(crate) struct Timeline {
    /// The longest frame of each slice, in nanoseconds, saturated.
    columns: [u32; COLUMN_COUNT],
    head: usize,
    head_started: Option<Instant>,
}

impl Timeline {
    /// Creates an empty timeline.
    pub(crate) const fn new() -> Self {
        // INVARIANT: `head` is zero, which is below `COLUMN_COUNT`.
        Self {
            columns: [0; COLUMN_COUNT],
            head: 0,
            head_started: None,
        }
    }

    /// Records a frame of length `interval` that ended at `now`.
    #[inline]
    pub(crate) fn record(&mut self, now: Instant, interval: Duration) {
        let nanos = u32::try_from(interval.as_nanos()).unwrap_or(u32::MAX);
        let started = *self.head_started.get_or_insert(now);
        let elapsed = now.saturating_duration_since(started).as_nanos();

        if elapsed >= COLUMN_NANOS {
            self.advance(elapsed / COLUMN_NANOS, started, nanos);
        }
        self.columns[self.head] = self.columns[self.head].max(nanos);
    }

    /// Moves the head forward by `steps` slices.
    ///
    /// The slices passed over get `nanos`: the frame that just ended was in progress during all
    /// of them, so it is their longest frame.
    #[cold]
    fn advance(&mut self, steps: u128, started: Instant, nanos: u32) {
        let steps = usize::try_from(steps).unwrap_or(usize::MAX);

        if steps >= COLUMN_COUNT {
            self.columns.fill(nanos);
        } else {
            for _ in 0..steps {
                // INVARIANT: The remainder keeps `head` below `COLUMN_COUNT`.
                self.head = (self.head + 1) % COLUMN_COUNT;
                self.columns[self.head] = nanos;
            }
        }
        // INVARIANT: The head's slice now starts `steps` slices later. If the clock cannot
        // represent that, the timeline starts over at the next frame.
        self.head_started = started.checked_add(span_of(steps));
    }

    /// Returns the longest frame of each slice, oldest first.
    pub(crate) fn columns(&self) -> impl Iterator<Item = Duration> + '_ {
        let (newer, older) = self.columns.split_at(self.head + 1);
        older
            .iter()
            .chain(newer)
            .map(|&nanos| Duration::from_nanos(u64::from(nanos)))
    }
}

/// Returns how much time `steps` slices cover.
fn span_of(steps: usize) -> Duration {
    let nanos = COLUMN_NANOS.saturating_mul(steps as u128);
    Duration::from_nanos(u64::try_from(nanos).unwrap_or(u64::MAX))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn given_a_slow_frame_among_fast_ones_when_read_then_its_slice_reports_the_slow_frame() {
        let (fast, slow) = (Duration::from_millis(2), Duration::from_millis(9));
        let mut now = Instant::now();
        let mut timeline = Timeline::new();

        for interval in [fast, fast, slow, fast] {
            now += interval;
            timeline.record(now, interval);
        }

        assert_eq!(timeline.columns().last(), Some(slow));
    }

    #[test]
    fn given_a_frame_longer_than_a_slice_when_recorded_then_it_fills_the_slices_it_spans() {
        let hitch = Duration::from_millis(100);
        let mut now = Instant::now();
        let mut timeline = Timeline::new();
        timeline.record(now, Duration::from_millis(2));

        now += hitch;
        timeline.record(now, hitch);

        let spanned = timeline.columns().filter(|&column| column == hitch).count();
        assert_eq!(spanned as u128, hitch.as_nanos() / COLUMN_NANOS);
    }
}
