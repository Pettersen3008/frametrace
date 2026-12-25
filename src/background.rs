// SPDX-License-Identifier: MIT

//! The layer's background thread: everything that reads a file while a game runs.
//!
//! Four times a second the thread checks whether the settings changed, and once a second it
//! samples the hardware.
//! The presentation path never waits for it. It copies the latest result, under a lock the
//! thread only ever holds for a copy of its own.

#![forbid(unsafe_code)]

use std::{
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{
            AtomicBool,
            AtomicU32,
            Ordering, //
        },
    },
    thread::{
        self,
        JoinHandle, //
    },
    time::Duration,
};

use crate::{
    config::{
        Config,
        Source, //
    },
    telemetry::{
        GpuId,
        Reading,
        Sources, //
    },
};

/// How often the thread looks at the settings. A change to them, or the hotkey that hides the
/// HUD, shows up in the game within this time, so it is short enough to feel immediate.
const POLL_PERIOD: Duration = Duration::from_millis(250);

/// The hardware is sampled on every this many polls: once a second. Load figures are averages
/// over that time, and reading them more often would only cost more.
const POLLS_PER_SAMPLE: u32 = 4;

/// What the thread last found.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Latest {
    /// The settings in force.
    pub(crate) config: Config,
    /// The latest hardware sample.
    pub(crate) hardware: Reading,
}

/// What the thread and the rest of the layer share.
struct Shared {
    stop: AtomicBool,
    /// A copy of `latest.config.frame_limit`, which the presentation path reads every frame and
    /// so must not need the lock for.
    frame_limit: AtomicU32,
    latest: Mutex<Latest>,
}

impl Shared {
    fn publish(&self, latest: Latest) {
        self.frame_limit
            .store(latest.config.frame_limit, Ordering::Relaxed);
        *self.latest.lock().unwrap_or_else(PoisonError::into_inner) = latest;
    }
}

/// The background thread of one device.
pub(crate) struct Background {
    shared: Arc<Shared>,
    /// The thread, until it has been stopped. `None` from the start if it could not be created,
    /// in which case the first settings stay in force and there are no hardware figures.
    thread: Mutex<Option<JoinHandle<()>>>,
}

impl Background {
    /// Loads the settings from `source` and starts the thread that keeps them, and the hardware
    /// figures of `gpu`, up to date.
    ///
    /// Performs file I/O, so it belongs to start-up.
    pub(crate) fn start(source: Source, gpu: Option<GpuId>) -> Self {
        let mut stamp = source.stamp();
        let mut latest = Latest {
            config: source.load(),
            hardware: Reading::default(),
        };
        let shared = Arc::new(Shared {
            stop: AtomicBool::new(false),
            frame_limit: AtomicU32::new(latest.config.frame_limit),
            latest: Mutex::new(latest),
        });

        let thread = thread::Builder::new()
            .name("frametrace".into())
            .spawn({
                let shared = Arc::clone(&shared);
                let mut sources = Sources::of_system(gpu);

                move || {
                    let mut polls = 0_u32;
                    // A load figure is the change between two samples. Taking the first one now
                    // lets the second, a quarter of a second on, already show a CPU load.
                    latest.hardware = sources.sample();

                    while !shared.stop.load(Ordering::Acquire) {
                        // Parking, unlike sleeping, ends early when the owner wants to stop.
                        thread::park_timeout(POLL_PERIOD);
                        polls = polls.wrapping_add(1);

                        let now_stamp = source.stamp();
                        let settings_changed = now_stamp != stamp;
                        if settings_changed {
                            stamp = now_stamp;
                            latest.config = source.load();
                        }
                        // Nobody looks at the hardware figures while the HUD is off.
                        let sample_due = (polls == 1 || polls.is_multiple_of(POLLS_PER_SAMPLE))
                            && latest.config.overlay;
                        if sample_due {
                            latest.hardware = sources.sample();
                        }
                        if settings_changed || sample_due {
                            shared.publish(latest);
                        }
                    }
                }
            })
            .ok();

        Self {
            shared,
            thread: Mutex::new(thread),
        }
    }

    /// Returns the settings in force and the latest hardware sample.
    ///
    /// Never waits on I/O: the lock only ever guards a copy.
    pub(crate) fn latest(&self) -> Latest {
        *self
            .shared
            .latest
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// Returns the frame rate the limiter should hold, or zero for no limit, without locking.
    #[inline]
    pub(crate) fn frame_limit(&self) -> u32 {
        self.shared.frame_limit.load(Ordering::Relaxed)
    }

    /// Stops the thread and waits until it is gone. Does nothing the second time.
    ///
    /// The thread runs code of this library, so it must be gone before the Vulkan loader can
    /// unload the library, which it may do once the device and the instance are destroyed.
    pub(crate) fn stop(&self) {
        self.shared.stop.store(true, Ordering::Release);

        let thread = self
            .thread
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        if let Some(thread) = thread {
            thread.thread().unpark();
            // A thread that panicked has nothing more to say.
            let _ = thread.join();
        }
    }
}

impl Drop for Background {
    fn drop(&mut self) {
        self.stop();
    }
}
