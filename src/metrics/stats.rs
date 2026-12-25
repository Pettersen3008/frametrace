// SPDX-License-Identifier: MIT

//! Everything measured about the frames of one device.

use core::time::Duration;
use std::time::Instant;

use super::{
    histogram::{
        self,
        Histogram,
        Quantile, //
    },
    timeline::Timeline,
};

/// How long the recent window collects into one histogram before it starts the next.
///
/// The window always spans the running epoch and the one before it, so it covers between one and
/// two epochs: recent enough to follow a change of scene, long enough for a stable 0.1 % low.
const EPOCH: Duration = Duration::from_secs(10);

/// A frame that takes more than this many times the typical frame time is a spike.
pub(crate) const SPIKE_FACTOR: u32 = 2;

/// A frame that took much longer than its neighbours.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Spike {
    /// When the frame was presented.
    pub(crate) at: Instant,
    /// How long the frame took.
    pub(crate) duration: Duration,
}

/// The pacing figures of the recent past, as the HUD shows them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Snapshot {
    /// The mean frame time since the previous snapshot.
    pub(crate) frame_time: Duration,
    /// The median frame time of the recent window.
    pub(crate) typical: Duration,
    /// The frame time 99 % of the recent frames did not exceed.
    pub(crate) p99: Duration,
    /// The frame time 99.9 % of the recent frames did not exceed.
    pub(crate) p99_9: Duration,
}

/// Frame pacing statistics of one device.
///
/// [`FrameStats::record_present`] is the only method meant for the presentation path. It takes
/// constant time, apart from clearing one histogram's occupied buckets every [`EPOCH`].
pub(crate) struct FrameStats {
    last_present: Option<Instant>,
    /// Every frame interval since the device was created.
    session: Histogram,
    /// The recent window: the running epoch and the previous one.
    epochs: [Histogram; 2],
    /// Which of `epochs` is running.
    running: usize,
    epoch_started: Option<Instant>,
    timeline: Timeline,
    /// The median frame time at the last snapshot, which spikes are judged against.
    typical: Option<Duration>,
    latest_spike: Option<Spike>,
    /// Frames presented since the last snapshot, and when that snapshot was taken.
    frames_since_snapshot: u32,
    snapshot_taken: Option<Instant>,
}

impl FrameStats {
    /// Creates statistics that have seen no presents.
    pub(crate) const fn new() -> Self {
        Self {
            last_present: None,
            session: Histogram::new(),
            epochs: [Histogram::new(), Histogram::new()],
            running: 0,
            epoch_started: None,
            timeline: Timeline::new(),
            typical: None,
            latest_spike: None,
            frames_since_snapshot: 0,
            snapshot_taken: None,
        }
    }

    /// Records that a frame was presented at `now`.
    ///
    /// The first present only starts the clock: an interval needs two presents.
    #[inline]
    pub(crate) fn record_present(&mut self, now: Instant) {
        let Some(previous) = self.last_present.replace(now) else {
            self.epoch_started.get_or_insert(now);
            self.snapshot_taken.get_or_insert(now);
            return;
        };
        let interval = now.saturating_duration_since(previous);

        if self
            .epoch_started
            .is_some_and(|started| now.saturating_duration_since(started) >= EPOCH)
        {
            self.start_epoch(now);
        }

        self.session.record(interval);
        self.epochs[self.running].record(interval);
        self.timeline.record(now, interval);
        self.frames_since_snapshot = self.frames_since_snapshot.saturating_add(1);

        if self
            .typical
            .is_some_and(|typical| interval > typical * SPIKE_FACTOR)
        {
            self.latest_spike = Some(Spike {
                at: now,
                duration: interval,
            });
        }
    }

    /// Leaves the time from the previous present to the next one unmeasured.
    ///
    /// For time the layer spent on itself inside a present, such as creating the HUD's
    /// resources. It is not the game's frame time and must not show up as a spike.
    pub(crate) fn discard_running_interval(&mut self) {
        self.last_present = None;
    }

    /// Makes the older epoch the running one and empties it.
    #[cold]
    fn start_epoch(&mut self, now: Instant) {
        self.running ^= 1;
        self.epochs[self.running].clear();
        self.epoch_started = Some(now);
    }

    /// Summarises the frames since the previous snapshot and the recent window.
    ///
    /// Returns `None` if no frame was presented since the previous snapshot. Scans the occupied
    /// histogram buckets, so call it a few times a second, not once a frame.
    pub(crate) fn snapshot(&mut self, now: Instant) -> Option<Snapshot> {
        let frames = self.frames_since_snapshot;
        let elapsed = now.saturating_duration_since(self.snapshot_taken?);
        if frames == 0 {
            return None;
        }

        let window = [&self.epochs[0], &self.epochs[1]];
        let snapshot = Snapshot {
            frame_time: elapsed / frames,
            typical: histogram::quantile_across(&window, Quantile::P50)?,
            p99: histogram::quantile_across(&window, Quantile::P99)?,
            p99_9: histogram::quantile_across(&window, Quantile::P99_9)?,
        };

        self.typical = Some(snapshot.typical);
        self.frames_since_snapshot = 0;
        self.snapshot_taken = Some(now);
        Some(snapshot)
    }

    /// Returns the distribution of every frame interval since the device was created.
    pub(crate) fn session(&self) -> &Histogram {
        &self.session
    }

    /// Returns the last two seconds of frame times.
    pub(crate) fn timeline(&self) -> &Timeline {
        &self.timeline
    }

    /// Returns the most recent spike, if there has been one.
    pub(crate) fn latest_spike(&self) -> Option<Spike> {
        self.latest_spike
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FRAME: Duration = Duration::from_millis(2);

    /// Presents `frames` frames of [`FRAME`] each and returns the time of the last one.
    fn present_steadily(stats: &mut FrameStats, mut now: Instant, frames: u32) -> Instant {
        for _ in 0..frames {
            now += FRAME;
            stats.record_present(now);
        }
        now
    }

    #[test]
    fn given_three_presents_when_recorded_then_two_intervals_are_measured() {
        let mut stats = FrameStats::new();

        present_steadily(&mut stats, Instant::now(), 3);

        assert_eq!(stats.session().count(), 2);
        assert_eq!(stats.session().total(), 2 * FRAME);
    }

    #[test]
    fn given_time_the_layer_spent_on_itself_when_discarded_then_it_is_not_measured() {
        let setup = 30 * FRAME;
        let mut stats = FrameStats::new();
        let now = present_steadily(&mut stats, Instant::now(), 3);

        stats.discard_running_interval();
        present_steadily(&mut stats, now + setup, 2);

        assert_eq!(
            stats.session().count(),
            3,
            "two intervals before, one after"
        );
        assert_eq!(stats.session().max(), Some(FRAME));
    }

    #[test]
    fn given_steady_frames_when_snapshotted_then_the_frame_time_is_their_mean() {
        let mut stats = FrameStats::new();
        let start = Instant::now();
        stats.record_present(start);

        let now = present_steadily(&mut stats, start, 100);
        let snapshot = stats.snapshot(now);

        assert_eq!(snapshot.map(|snapshot| snapshot.frame_time), Some(FRAME));
        assert_eq!(
            stats.snapshot(now),
            None,
            "no frames since the last snapshot"
        );
    }

    #[test]
    fn given_a_known_typical_frame_time_when_a_frame_takes_twice_as_long_then_it_is_a_spike() {
        let slow = 5 * FRAME;
        let mut stats = FrameStats::new();
        let start = Instant::now();
        stats.record_present(start);
        let now = present_steadily(&mut stats, start, 100);
        stats.snapshot(now);

        stats.record_present(now + slow);

        assert_eq!(
            stats.latest_spike(),
            Some(Spike {
                at: now + slow,
                duration: slow
            })
        );
    }

    #[test]
    fn given_frames_older_than_two_epochs_when_snapshotted_then_they_have_left_the_window() {
        let slow = 20 * FRAME;
        let mut stats = FrameStats::new();
        let start = Instant::now();
        stats.record_present(start);
        stats.record_present(start + slow);

        // Two full epochs of steady frames push the slow one out of the recent window.
        let frames = u32::try_from(2 * EPOCH.as_nanos() / FRAME.as_nanos()).unwrap_or(u32::MAX);
        let now = present_steadily(&mut stats, start + slow, frames + 1);
        let snapshot = stats.snapshot(now);

        assert!(snapshot.is_some_and(|snapshot| snapshot.p99_9 < slow));
        assert_eq!(stats.session().max(), Some(slow), "the session keeps it");
    }
}
