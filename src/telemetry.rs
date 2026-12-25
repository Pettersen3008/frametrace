// SPDX-License-Identifier: MIT

//! Hardware telemetry: how busy and how warm the GPU and the CPU are.
//!
//! The figures come from files the Linux kernel exposes under `/sys` and `/proc`. Reading them
//! blocks, sometimes for a while, so a background thread does it once a second and the
//! presentation path only ever copies the latest reading.
//!
//! GPU figures need the `amdgpu` driver. On other drivers and other systems the files are
//! missing, the affected figures stay empty, and the HUD leaves their rows out.

#![forbid(unsafe_code)]

use std::{
    env, fs,
    path::{
        Path,
        PathBuf, //
    },
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{
            AtomicBool,
            Ordering, //
        },
    },
    thread::{
        self,
        JoinHandle, //
    },
    time::Duration,
};

/// How often the hardware is sampled. Load figures are averages over this period.
const SAMPLE_PERIOD: Duration = Duration::from_secs(1);

/// Points the reader at another root than `/`, for tests and for trying the HUD without the
/// hardware.
const ROOT_VARIABLE: &str = "FRAMETRACE_SYSFS_ROOT";

/// The hwmon driver names that report a CPU temperature: AMD, then Intel.
const CPU_SENSORS: [&str; 2] = ["k10temp", "coretemp"];

/// Thousandths of a degree in a degree, the unit hwmon reports temperatures in.
const MILLIDEGREES: u64 = 1000;

/// Which GPU a device runs on, as PCI identifies it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct GpuId {
    /// The PCI vendor ID.
    pub(crate) vendor: u32,
    /// The PCI device ID.
    pub(crate) device: u32,
}

/// One sample of the hardware. A figure is `None` if the system does not provide it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Reading {
    /// GPU load in percent.
    pub(crate) gpu_load: Option<u8>,
    /// GPU temperature in degrees Celsius.
    pub(crate) gpu_temperature: Option<u16>,
    /// CPU load across all cores in percent, averaged since the previous sample.
    pub(crate) cpu_load: Option<u8>,
    /// CPU temperature in degrees Celsius.
    pub(crate) cpu_temperature: Option<u16>,
    /// Video memory in use, in bytes.
    pub(crate) vram_used: Option<u64>,
    /// Video memory in total, in bytes.
    pub(crate) vram_total: Option<u64>,
}

/// What the sampling thread and its owner share.
struct Shared {
    stop: AtomicBool,
    latest: Mutex<Reading>,
}

/// A running sampler. Dropping it stops and joins the thread.
pub(crate) struct Telemetry {
    shared: Arc<Shared>,
    /// Always `Some` until the value is dropped.
    sampler: Option<JoinHandle<()>>,
}

impl Telemetry {
    /// Starts sampling the hardware behind `gpu`.
    ///
    /// Returns `None` if the system provides no figure at all, or the thread cannot be started.
    pub(crate) fn start(gpu: GpuId) -> Option<Self> {
        let root = env::var_os(ROOT_VARIABLE).map_or_else(|| PathBuf::from("/"), PathBuf::from);
        let mut sources = Sources::discover(&root, gpu);
        let first = sources.sample();
        if first == Reading::default() && sources.cpu_times.is_none() {
            return None;
        }

        let shared = Arc::new(Shared {
            stop: AtomicBool::new(false),
            latest: Mutex::new(first),
        });
        let sampler = thread::Builder::new()
            .name("frametrace-telemetry".into())
            .spawn({
                let shared = Arc::clone(&shared);
                move || {
                    while !shared.stop.load(Ordering::Acquire) {
                        // Parking, unlike sleeping, ends early when the owner wants to stop.
                        thread::park_timeout(SAMPLE_PERIOD);
                        let reading = sources.sample();
                        *shared.latest.lock().unwrap_or_else(PoisonError::into_inner) = reading;
                    }
                }
            })
            .ok()?;

        Some(Self {
            shared,
            sampler: Some(sampler),
        })
    }

    /// Returns the latest sample. Never blocks on I/O: the lock only ever guards a copy.
    pub(crate) fn latest(&self) -> Reading {
        *self
            .shared
            .latest
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }
}

impl Drop for Telemetry {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Release);
        if let Some(sampler) = self.sampler.take() {
            sampler.thread().unpark();
            // The thread must be gone before the Vulkan loader can unload this library. A
            // sampler that panicked has nothing more to say.
            let _ = sampler.join();
        }
    }
}

/// The files the figures are read from. A missing file is `None`.
struct Sources {
    gpu_load: Option<PathBuf>,
    gpu_temperature: Option<PathBuf>,
    vram_used: Option<PathBuf>,
    vram_total: Option<PathBuf>,
    cpu_temperature: Option<PathBuf>,
    processor_times: PathBuf,
    /// The idle and the total CPU time at the previous sample, in kernel ticks.
    cpu_times: Option<(u64, u64)>,
}

impl Sources {
    /// Finds the files for `gpu` and the CPU under `root`.
    fn discover(root: &Path, gpu: GpuId) -> Self {
        let card = entries(&root.join("sys/class/drm"))
            .map(|card| card.join("device"))
            .find(|device| {
                read_hex(&device.join("vendor")) == Some(gpu.vendor)
                    && read_hex(&device.join("device")) == Some(gpu.device)
            });
        let existing = |file: &str| {
            card.as_ref()
                .map(|card| card.join(file))
                .filter(|path| path.exists())
        };
        let gpu_temperature = card
            .as_ref()
            .and_then(|card| entries(&card.join("hwmon")).next())
            .map(|sensor| sensor.join("temp1_input"))
            .filter(|path| path.exists());
        let cpu_temperature = entries(&root.join("sys/class/hwmon"))
            .find(|sensor| {
                fs::read_to_string(sensor.join("name"))
                    .is_ok_and(|name| CPU_SENSORS.contains(&name.trim()))
            })
            .map(|sensor| sensor.join("temp1_input"));

        Self {
            gpu_load: existing("gpu_busy_percent"),
            gpu_temperature,
            vram_used: existing("mem_info_vram_used"),
            vram_total: existing("mem_info_vram_total"),
            cpu_temperature,
            processor_times: root.join("proc/stat"),
            cpu_times: None,
        }
    }

    /// Reads every figure once.
    fn sample(&mut self) -> Reading {
        let times = fs::read_to_string(&self.processor_times)
            .ok()
            .and_then(|text| parse_cpu_times(&text));
        let cpu_load = match (self.cpu_times, times) {
            (Some((idle_before, total_before)), Some((idle, total))) => {
                let total_spent = total.saturating_sub(total_before);
                let idle_spent = idle.saturating_sub(idle_before).min(total_spent);
                (total_spent > 0).then(|| percent(total_spent - idle_spent, total_spent))
            }
            _ => None,
        };
        self.cpu_times = times.or(self.cpu_times);

        Reading {
            gpu_load: read_number(self.gpu_load.as_deref()).map(|load| percent(load, 100)),
            gpu_temperature: read_degrees(self.gpu_temperature.as_deref()),
            cpu_load,
            cpu_temperature: read_degrees(self.cpu_temperature.as_deref()),
            vram_used: read_number(self.vram_used.as_deref()),
            vram_total: read_number(self.vram_total.as_deref()),
        }
    }
}

/// Returns `part` of `whole` in percent, at most 100.
fn percent(part: u64, whole: u64) -> u8 {
    let percent = part.saturating_mul(100) / whole.max(1);
    u8::try_from(percent.min(100)).unwrap_or(100)
}

/// Returns the paths in `directory`, in name order, or nothing if it cannot be read.
fn entries(directory: &Path) -> impl Iterator<Item = PathBuf> + use<> {
    let mut paths: Vec<PathBuf> = fs::read_dir(directory)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .collect();
    paths.sort();
    paths.into_iter()
}

/// Reads a file that holds one decimal number.
fn read_number(path: Option<&Path>) -> Option<u64> {
    fs::read_to_string(path?).ok()?.trim().parse().ok()
}

/// Reads a file that holds one hexadecimal number, such as a PCI ID written as `0x1002`.
fn read_hex(path: &Path) -> Option<u32> {
    let text = fs::read_to_string(path).ok()?;
    u32::from_str_radix(text.trim().trim_start_matches("0x"), 16).ok()
}

/// Reads an hwmon temperature file and returns whole degrees Celsius.
fn read_degrees(path: Option<&Path>) -> Option<u16> {
    u16::try_from(read_number(path)? / MILLIDEGREES).ok()
}

/// Returns the idle and the total CPU time, in kernel ticks, from the text of `/proc/stat`.
///
/// The first line sums all cores: `cpu  user nice system idle iowait irq softirq steal ...`.
/// Time spent waiting for I/O counts as idle.
fn parse_cpu_times(stat: &str) -> Option<(u64, u64)> {
    /// Positions of the idle and the I/O wait time among the fields after the `cpu` label.
    const IDLE_FIELDS: [usize; 2] = [3, 4];
    /// The fields up to `steal`. The ones after it are already part of `user` and `nice`.
    const TIME_FIELDS: usize = 8;

    let mut fields = stat.lines().next()?.split_ascii_whitespace();
    if fields.next()? != "cpu" {
        return None;
    }

    let (mut idle, mut total) = (0_u64, 0_u64);
    for (position, field) in fields.take(TIME_FIELDS).enumerate() {
        let ticks: u64 = field.parse().ok()?;
        total = total.saturating_add(ticks);
        if IDLE_FIELDS.contains(&position) {
            idle = idle.saturating_add(ticks);
        }
    }
    (total > 0).then_some((idle, total))
}

#[cfg(test)]
mod tests {
    use super::*;

    const GPU: GpuId = GpuId {
        vendor: 0x1002,
        device: 0x7550,
    };

    /// Writes `text` to `path`, creating the directories above it.
    fn write(path: &Path, text: &str) {
        if let Some(directory) = path.parent() {
            fs::create_dir_all(directory).unwrap_or_default();
        }
        fs::write(path, text).unwrap_or_default();
    }

    /// Builds a directory that looks like the system of a Ryzen CPU with a Radeon GPU.
    fn fake_system(name: &str) -> PathBuf {
        let root = env::temp_dir().join(format!("frametrace-{name}-{}", std::process::id()));
        let card = root.join("sys/class/drm/card1/device");
        write(&root.join("sys/class/drm/card0/device/vendor"), "0x8086\n");
        write(&root.join("sys/class/drm/card0/device/device"), "0x7550\n");
        write(&card.join("vendor"), "0x1002\n");
        write(&card.join("device"), "0x7550\n");
        write(&card.join("gpu_busy_percent"), "74\n");
        write(&card.join("mem_info_vram_used"), "4080218931\n");
        write(&card.join("mem_info_vram_total"), "17163091968\n");
        write(&card.join("hwmon/hwmon3/temp1_input"), "58000\n");
        write(&root.join("sys/class/hwmon/hwmon0/name"), "nvme\n");
        write(&root.join("sys/class/hwmon/hwmon2/name"), "k10temp\n");
        write(&root.join("sys/class/hwmon/hwmon2/temp1_input"), "62375\n");
        write(
            &root.join("proc/stat"),
            "cpu  100 0 100 800 0 0 0 0 0 0\ncpu0 1 2 3\n",
        );
        root
    }

    #[test]
    #[cfg_attr(miri, ignore = "needs the file system")]
    fn given_a_radeon_system_when_sampled_twice_then_every_figure_is_read() {
        let root = fake_system("radeon");
        let mut sources = Sources::discover(&root, GPU);
        let first = sources.sample();

        // Between the samples the CPU spends 32 of 100 ticks working.
        write(&root.join("proc/stat"), "cpu  120 0 112 868 0 0 0 0 0 0\n");
        let second = sources.sample();
        fs::remove_dir_all(&root).unwrap_or_default();

        assert_eq!(first.cpu_load, None, "a load needs two samples");
        assert_eq!(
            second,
            Reading {
                gpu_load: Some(74),
                gpu_temperature: Some(58),
                cpu_load: Some(32),
                cpu_temperature: Some(62),
                vram_used: Some(4_080_218_931),
                vram_total: Some(17_163_091_968),
            }
        );
    }

    #[test]
    #[cfg_attr(miri, ignore = "needs the file system")]
    fn given_a_gpu_that_is_not_in_the_system_when_sampled_then_its_figures_stay_empty() {
        let root = fake_system("other-gpu");
        let other = GpuId {
            vendor: 0x10de,
            device: 0x2684,
        };

        let reading = Sources::discover(&root, other).sample();
        fs::remove_dir_all(&root).unwrap_or_default();

        assert_eq!(reading.gpu_load, None);
        assert_eq!(reading.vram_total, None);
        assert_eq!(reading.cpu_temperature, Some(62), "the CPU is still read");
    }

    #[test]
    fn given_the_text_of_proc_stat_when_parsed_then_io_wait_counts_as_idle() {
        let stat = "cpu  10 20 30 400 50 6 7 8 9 9\ncpu0 1 1 1 1 1 1 1 1 1 1\n";

        assert_eq!(parse_cpu_times(stat), Some((450, 531)));
        assert_eq!(parse_cpu_times("intr 1 2 3\n"), None);
    }
}
