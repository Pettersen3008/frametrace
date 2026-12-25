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
    Histogram,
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
    /// Summarises the frame `intervals` of a session, or returns `None` if there are none.
    pub(crate) fn of(intervals: &Histogram) -> Option<Self> {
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

/// Writes the summary of a session's frame `intervals` to standard error, if there are any.
///
/// Must not be called from a presentation path: it allocates and performs blocking I/O.
pub(crate) fn print(intervals: &Histogram) {
    if let Some(summary) = Summary::of(intervals) {
        // Formatted first and written with one call, so that output from other threads of the
        // game cannot land in the middle of the line.
        let line = format!("frametrace: {summary}\n");

        // A game may have closed standard error. There is nobody left to tell, so the error is
        // dropped. `eprintln!` would panic instead.
        let _ = io::stderr().write_all(line.as_bytes());
    }
}

/// Writes the names a settings file may call the running game to standard error.
///
/// Under Wine a game's own executable is Wine's loader, so the name to put in a
/// `[game.<name>]` section is not obvious. This is how to find it out.
pub(crate) fn print_game_names<'a>(names: impl Iterator<Item = &'a str>) {
    let names: Vec<&str> = names.collect();
    let line = format!(
        "frametrace: this game answers to the profile names: {}\n",
        names.join(", ")
    );
    // See `print` for why the error is dropped.
    let _ = io::stderr().write_all(line.as_bytes());
}

/// Microseconds in a second, for display.
const MICROS_PER_SEC: f64 = 1_000_000.0;

/// Writes how long the layer's own work took per present to standard error.
///
/// `own_time` holds one sample per present: the time from entering the hook to handing the
/// present on, which covers measuring and drawing the HUD. Like [`print`], this is not for a
/// presentation path.
pub(crate) fn print_own_time(own_time: &Histogram) {
    let micros = |duration: Duration| duration.as_secs_f64() * MICROS_PER_SEC;
    let figures = (
        own_time.quantile(Quantile::P50),
        own_time.quantile(Quantile::P99),
        own_time.quantile(Quantile::P99_9),
        own_time.max(),
    );

    if let (Some(p50), Some(p99), Some(p99_9), Some(max)) = figures {
        let line = format!(
            "frametrace: own time per present p50 {:.2} \u{b5}s, p99 {:.2} \u{b5}s, \
             p99.9 {:.2} \u{b5}s, max {:.2} \u{b5}s, over {} presents\n",
            micros(p50),
            micros(p99),
            micros(p99_9),
            micros(max),
            own_time.count(),
        );
        // See `print` for why the error is dropped.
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
    use super::*;

    #[test]
    fn given_a_steady_session_with_one_stutter_when_summarised_then_the_lows_show_it() {
        let mut intervals = Histogram::new();
        for _ in 0..999 {
            intervals.record(Duration::from_millis(2));
        }
        intervals.record(Duration::from_millis(25));

        let summary = Summary::of(&intervals).map(|summary| summary.to_string());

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
