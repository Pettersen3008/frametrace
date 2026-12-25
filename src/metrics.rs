// SPDX-License-Identifier: MIT

//! Frame-time statistics.
//!
//! Everything here is plain computation over preallocated memory: no allocation, no I/O and no
//! system calls. That keeps it safe to call from a game's presentation thread.

#![forbid(unsafe_code)]

mod histogram;
mod stats;
mod timeline;

pub(crate) use histogram::{
    Histogram,
    Quantile, //
};
pub(crate) use stats::{
    FrameStats,
    SPIKE_FACTOR,
    Snapshot, //
};
pub(crate) use timeline::Timeline;
