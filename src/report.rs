// SPDX-License-Identifier: MIT

//! The end-of-session summary.

#![forbid(unsafe_code)]

use core::{
    fmt,
    time::Duration, //
};
use std::io::{
    self,
    Write, //
};

use crate::metrics::{
    FramePacer,
    Quantile, //
};

/// Milliseconds in a second, for display.
const MILLIS_PER_SEC: f64 = 1000.0;

/// What one device presented over its lifetime.
#[derive(Debug, PartialEq)]
pub(crate) struct Summary {
    frames: u64,
    elapsed: Duration,
    p50: Duration,
    p99: Duration,
    p99_9: Duration,
    slowest: Duration,
}

impl Summary {
    /// Summarises `pacer`, or returns `None` if it measured no frame interval.
    pub(crate) fn of(pacer: &FramePacer) -> Option<Self> {
        let intervals = pacer.intervals();

        Some(Self {
            frames: intervals.count(),
            elapsed: intervals.total(),
            p50: intervals.quantile(Quantile::P50)?,
            p99: intervals.quantile(Quantile::P99)?,
            p99_9: intervals.quantile(Quantile::P99_9)?,
            slowest: intervals.max()?,
        })
    }
}

impl fmt::Display for Summary {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Precision loss only starts beyond 2^53 frames.
        let average_fps = self.frames as f64 / self.elapsed.as_secs_f64();

        write!(
            f,
            "{} frames in {:.1} s, avg {:.0} fps, \
             frame time p50 {:.2} ms, p99 {:.2} ms, p99.9 {:.2} ms, max {:.2} ms, \
             1% low {:.0} fps, 0.1% low {:.0} fps",
            self.frames,
            self.elapsed.as_secs_f64(),
            average_fps,
            millis(self.p50),
            millis(self.p99),
            millis(self.p99_9),
            millis(self.slowest),
            frames_per_second(self.p99),
            frames_per_second(self.p99_9),
        )
    }
}

/// Writes the summary of `pacer` to standard error, if it measured anything.
///
/// Must not be called from a presentation path: it allocates and performs blocking I/O.
pub(crate) fn print(pacer: &FramePacer) {
    if let Some(summary) = Summary::of(pacer) {
        // Formatted first and written with one call, so that output from other threads of the
        // game cannot land in the middle of the line.
        let line = format!("frametrace: {summary}\n");

        // A game may have closed standard error. There is nobody left to tell, so the error is
        // dropped. `eprintln!` would panic instead.
        let _ = io::stderr().write_all(line.as_bytes());
    }
}

/// Converts a duration to fractional milliseconds.
fn millis(duration: Duration) -> f64 {
    duration.as_secs_f64() * MILLIS_PER_SEC
}

/// Returns the frame rate that a steady stream of frames taking `frame_time` each amounts to.
///
/// The "1 % low" frame rate is this, applied to the 99th percentile frame time.
fn frames_per_second(frame_time: Duration) -> f64 {
    frame_time.as_secs_f64().recip()
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use super::*;

    #[test]
    fn given_a_steady_session_with_one_stutter_when_summarised_then_the_lows_show_it() {
        let start = Instant::now();
        let mut now = start;
        let mut pacer = FramePacer::new();
        pacer.record_present(now);

        for _ in 0..999 {
            now += Duration::from_millis(2);
            pacer.record_present(now);
        }
        now += Duration::from_millis(25);
        pacer.record_present(now);

        let summary = Summary::of(&pacer).map(|summary| summary.to_string());

        assert_eq!(
            summary.as_deref(),
            Some(
                "1000 frames in 2.0 s, avg 494 fps, \
                 frame time p50 2.00 ms, p99 2.00 ms, p99.9 2.00 ms, max 25.00 ms, \
                 1% low 500 fps, 0.1% low 500 fps"
            )
        );
    }
}
