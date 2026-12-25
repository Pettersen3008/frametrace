// SPDX-License-Identifier: MIT

//! The frame limiter: holds a game to a steady frame rate.
//!
//! The limiter waits after a frame has been handed to the driver, before the game starts on the
//! next one. Waiting there, and not before the present, means the game reads its input as late
//! as the frame rate allows.

#![forbid(unsafe_code)]

use core::{
    hint,
    time::Duration, //
};
use std::{
    thread,
    time::Instant, //
};

/// How long before a deadline the limiter stops sleeping and starts polling the clock.
///
/// A sleep wakes up late by an amount the scheduler decides, on Linux about 60 µs with default
/// settings. Polling for the last stretch buys a precise wake-up for a little CPU time.
// ponytail: fixed margin. Measure the oversleep and adapt if a kernel wakes later than this.
const POLL_WINDOW: Duration = Duration::from_micros(200);

/// Paces frames to one every `period`.
#[derive(Debug)]
pub(crate) struct Limiter {
    frames_per_second: u32,
    period: Duration,
    /// When the previous frame was allowed to start.
    previous_start: Option<Instant>,
}

impl Limiter {
    /// Creates a limiter for `frames_per_second`, or `None` if that is zero, which means no limit.
    pub(crate) fn new(frames_per_second: u32) -> Option<Self> {
        let period = Duration::from_secs(1).checked_div(frames_per_second)?;

        Some(Self {
            frames_per_second,
            period,
            previous_start: None,
        })
    }

    /// Returns the frame rate this limiter holds.
    pub(crate) fn frames_per_second(&self) -> u32 {
        self.frames_per_second
    }

    /// Returns when the next frame may start, given that the previous one was presented by `now`.
    ///
    /// A game that cannot keep up gets `now` back and starts a fresh schedule. Time lost to a
    /// slow frame is not made up for with a burst of fast ones.
    pub(crate) fn next_start(&mut self, now: Instant) -> Instant {
        let start = self
            .previous_start
            .and_then(|previous| previous.checked_add(self.period))
            .filter(|&scheduled| scheduled > now)
            .unwrap_or(now);

        self.previous_start = Some(start);
        start
    }
}

/// Blocks the calling thread until `deadline`.
pub(crate) fn wait_until(deadline: Instant) {
    while let Some(remaining) = deadline.checked_duration_since(Instant::now()) {
        match remaining.checked_sub(POLL_WINDOW) {
            Some(sleep) if !sleep.is_zero() => thread::sleep(sleep),
            _ => hint::spin_loop(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PERIOD: Duration = Duration::from_millis(2);

    fn limiter() -> Limiter {
        Limiter {
            frames_per_second: 500,
            period: PERIOD,
            previous_start: None,
        }
    }

    #[test]
    fn given_a_fast_game_when_pacing_then_frames_start_one_period_apart() {
        let mut limiter = limiter();
        let now = Instant::now();

        let first = limiter.next_start(now);
        let second = limiter.next_start(now + PERIOD / 4);
        let third = limiter.next_start(second + PERIOD / 4);

        assert_eq!(first, now);
        assert_eq!(second, now + PERIOD);
        assert_eq!(third, now + 2 * PERIOD);
    }

    #[test]
    fn given_a_frame_slower_than_the_period_when_pacing_then_the_schedule_restarts() {
        let mut limiter = limiter();
        let now = Instant::now();
        limiter.next_start(now);

        let late = now + 5 * PERIOD;
        let after_slow_frame = limiter.next_start(late);
        let next = limiter.next_start(late);

        assert_eq!(after_slow_frame, late, "no wait after a slow frame");
        assert_eq!(next, late + PERIOD, "and no burst to catch up");
    }

    #[test]
    fn given_no_frame_rate_when_created_then_there_is_no_limiter() {
        assert!(Limiter::new(0).is_none());
        assert!(Limiter::new(500).is_some_and(|limiter| limiter.period == PERIOD));
    }
}
