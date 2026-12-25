// SPDX-License-Identifier: MIT

//! A fixed-size histogram of durations with bounded relative error.

use core::time::Duration;

/// Each power-of-two range of nanoseconds is split into `2^SUB_BUCKET_BITS` equal buckets.
///
/// A quantile is reported as the middle of its bucket, so this bounds its relative error to
/// `1 / (2 * SUB_BUCKET_COUNT)`, below 0.2 %. A 2 ms frame time is off by at most 0.004 ms.
const SUB_BUCKET_BITS: u32 = 8;

/// Number of buckets per power-of-two range.
const SUB_BUCKET_COUNT: usize = 1 << SUB_BUCKET_BITS;

/// Durations of `2^MAX_VALUE_BITS` nanoseconds (about 4.3 s) and longer share the last bucket.
///
/// A frame that long is a loading screen or a hang, not a pacing sample worth resolving.
const MAX_VALUE_BITS: u32 = 32;

/// The largest duration, in nanoseconds, that still gets a bucket of its own range.
const MAX_TRACKED_NANOS: u64 = (1 << MAX_VALUE_BITS) - 1;

/// Number of power-of-two ranges, counting the first one that holds every value below
/// [`SUB_BUCKET_COUNT`] exactly.
const RANGE_COUNT: usize = (MAX_VALUE_BITS - SUB_BUCKET_BITS + 1) as usize;

/// Total number of buckets: 6400, or 25 KiB of counters.
const BUCKET_COUNT: usize = RANGE_COUNT * SUB_BUCKET_COUNT;

/// A point in a distribution, in parts per thousand.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Quantile(u64);

impl Quantile {
    /// What a [`Quantile`] of one whole is divided into.
    const SCALE: u64 = 1000;

    /// The median.
    pub(crate) const P50: Self = Self(500);
    /// The value 99 % of samples do not exceed.
    pub(crate) const P99: Self = Self(990);
    /// The value 99.9 % of samples do not exceed.
    pub(crate) const P99_9: Self = Self(999);
}

/// A histogram of durations.
///
/// Recording takes constant time and never allocates. Quantile queries scan the buckets, so they
/// belong on a reporting path, not on the per-frame path.
///
/// # Invariants
///
/// - `count` is the number of recorded samples, and the sum of `buckets` unless a bucket has
///   saturated.
/// - `total_nanos` and `max_nanos` are the exact sum and maximum of the recorded samples.
pub(crate) struct Histogram {
    buckets: [u32; BUCKET_COUNT],
    count: u64,
    total_nanos: u64,
    max_nanos: u64,
}

impl Histogram {
    /// Creates an empty histogram.
    pub(crate) const fn new() -> Self {
        // INVARIANT: No samples, so every counter is zero.
        Self {
            buckets: [0; BUCKET_COUNT],
            count: 0,
            total_nanos: 0,
            max_nanos: 0,
        }
    }

    /// Records one sample.
    #[inline]
    pub(crate) fn record(&mut self, sample: Duration) {
        let nanos = u64::try_from(sample.as_nanos()).unwrap_or(u64::MAX);
        let bucket = &mut self.buckets[bucket_index(nanos)];

        // INVARIANT: One sample enters the bucket, the count, the sum and the maximum together.
        *bucket = bucket.saturating_add(1);
        self.count += 1;
        self.total_nanos = self.total_nanos.saturating_add(nanos);
        self.max_nanos = self.max_nanos.max(nanos);
    }

    /// Returns the number of recorded samples.
    pub(crate) fn count(&self) -> u64 {
        self.count
    }

    /// Returns the sum of all recorded samples.
    pub(crate) fn total(&self) -> Duration {
        Duration::from_nanos(self.total_nanos)
    }

    /// Returns the longest recorded sample, exactly, or `None` if there are no samples.
    pub(crate) fn max(&self) -> Option<Duration> {
        (self.count > 0).then(|| Duration::from_nanos(self.max_nanos))
    }

    /// Returns the duration that `quantile` of the samples do not exceed, or `None` if there are
    /// no samples.
    ///
    /// The result is within half a bucket width of the true quantile, and never exceeds
    /// [`Histogram::max`].
    pub(crate) fn quantile(&self, quantile: Quantile) -> Option<Duration> {
        if self.count == 0 {
            return None;
        }

        // The rank of the sample to report, counting from one and rounding up, so that P99 of
        // 1000 samples is the 990th and P99.9 of 10 samples is the 10th.
        let rank = (self.count.saturating_mul(quantile.0))
            .div_ceil(Quantile::SCALE)
            .max(1);

        let mut seen = 0;
        for (index, &bucket) in self.buckets.iter().enumerate() {
            seen += u64::from(bucket);
            if seen >= rank {
                let nanos = bucket_midpoint(index).min(self.max_nanos);
                return Some(Duration::from_nanos(nanos));
            }
        }

        // Only reachable if a bucket saturated, which makes `count` exceed the bucket sum.
        Some(Duration::from_nanos(self.max_nanos))
    }
}

/// Returns the bucket a sample of `nanos` nanoseconds belongs to.
///
/// The result is always below [`BUCKET_COUNT`].
#[inline]
const fn bucket_index(nanos: u64) -> usize {
    let nanos = if nanos > MAX_TRACKED_NANOS {
        MAX_TRACKED_NANOS
    } else {
        nanos
    };

    // The first range is linear: one bucket per nanosecond.
    if nanos < SUB_BUCKET_COUNT as u64 {
        return nanos as usize;
    }

    // Every later range starts at a power of two. The bits right below the leading one select the
    // bucket within the range.
    let shift = nanos.ilog2() - SUB_BUCKET_BITS;
    let sub_bucket = (nanos >> shift) as usize - SUB_BUCKET_COUNT;
    let range = shift as usize + 1;

    range * SUB_BUCKET_COUNT + sub_bucket
}

/// Returns the middle, in nanoseconds, of the bucket at `index`.
///
/// The last bucket is open-ended, because it also holds every sample beyond the tracked range.
const fn bucket_midpoint(index: usize) -> u64 {
    if index >= BUCKET_COUNT - 1 {
        return u64::MAX;
    }

    let range = index / SUB_BUCKET_COUNT;
    let sub_bucket = index % SUB_BUCKET_COUNT;

    if range == 0 {
        return sub_bucket as u64;
    }

    let shift = range - 1;
    let lower_bound = ((SUB_BUCKET_COUNT + sub_bucket) as u64) << shift;
    let width: u64 = 1 << shift;

    lower_bound + width / 2
}

#[cfg(test)]
mod tests {
    use core::ops::RangeInclusive;

    use super::*;

    const MILLISECOND: Duration = Duration::from_millis(1);

    /// How far a reported 2 ms quantile may be from the truth.
    const RESOLUTION: Duration = Duration::from_nanos(2_000_000 / (2 * SUB_BUCKET_COUNT as u64));

    #[test]
    fn given_any_duration_when_bucketed_then_the_bucket_midpoint_is_within_the_resolution() {
        let mut nanos: u64 = 0;
        let mut previous_index = 0;

        while nanos <= MAX_TRACKED_NANOS {
            let index = bucket_index(nanos);
            let error = bucket_midpoint(index).abs_diff(nanos);

            assert!(index < BUCKET_COUNT);
            assert!(index >= previous_index, "buckets must be ordered");
            if index < BUCKET_COUNT - 1 {
                assert!(error * 2 * SUB_BUCKET_COUNT as u64 <= nanos);
            }

            previous_index = index;
            // Grow by about 3 % a step so every range is visited many times.
            nanos += nanos / 32 + 1;
        }

        assert_eq!(bucket_index(MAX_TRACKED_NANOS), BUCKET_COUNT - 1);
    }

    #[test]
    fn given_ten_slow_frames_in_a_thousand_when_querying_then_only_p99_9_sees_them() {
        let mut histogram = Histogram::new();
        for _ in 0..990 {
            histogram.record(2 * MILLISECOND);
        }
        for _ in 0..10 {
            histogram.record(20 * MILLISECOND);
        }

        let fast = 2 * MILLISECOND - RESOLUTION..=2 * MILLISECOND + RESOLUTION;
        let slow = 20 * MILLISECOND - 10 * RESOLUTION..=20 * MILLISECOND;
        let quantile_in = |quantile, range: &RangeInclusive<Duration>| {
            histogram
                .quantile(quantile)
                .is_some_and(|value| range.contains(&value))
        };

        assert!(quantile_in(Quantile::P50, &fast));
        assert!(quantile_in(Quantile::P99, &fast));
        assert!(quantile_in(Quantile::P99_9, &slow));
        assert_eq!(histogram.total(), 2180 * MILLISECOND);
    }

    #[test]
    fn given_no_samples_when_querying_then_there_is_no_answer() {
        let histogram = Histogram::new();

        assert_eq!(histogram.quantile(Quantile::P99), None);
        assert_eq!(histogram.max(), None);
    }

    #[test]
    fn given_a_frame_beyond_the_tracked_range_when_recording_then_the_maximum_stays_exact() {
        let hang = Duration::from_secs(30);
        let mut histogram = Histogram::new();
        histogram.record(hang);

        assert_eq!(histogram.max(), Some(hang));
        assert_eq!(histogram.quantile(Quantile::P50), Some(hang));
    }
}
