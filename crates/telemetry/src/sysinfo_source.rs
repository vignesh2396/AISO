//! Portable telemetry source backed by the `sysinfo` crate.
//!
//! Windows-specific counters (PDH disk latency, battery, thermals) arrive
//! through the `windows-adapter` crate in a later slice; this source already
//! samples what `sysinfo` exposes portably and degrades to `None` elsewhere.

use std::time::Instant;

use sysinfo::{Components, ProcessesToUpdate, System};

use crate::{ProcessInfo, Snapshot, TelemetryError, TelemetrySource, now_unix_ms};

/// Maximum number of processes recorded per sample.
///
/// Bounded on purpose: the optimizer must stay lightweight even on machines
/// with hundreds of processes.
pub const MAX_TRACKED_PROCESSES: usize = 10;

/// Samples CPU, memory, processes, disk throughput and thermals.
///
/// CPU utilization is a delta between two refreshes. The constructor primes
/// the first refresh; a sample taken before `sysinfo`'s minimum update
/// interval reports `cpu_usage_pct: None` instead of a bogus number.
pub struct SysinfoSource {
    system: System,
    components: Option<Components>,
    last_cpu_refresh: Instant,
    last_disk_totals: Option<(u64, u64, Instant)>,
}

impl SysinfoSource {
    /// Creates a source with a primed CPU counter.
    ///
    /// # Errors
    ///
    /// Returns [`TelemetryError::Unavailable`] if the platform refuses to
    /// initialize the system information backend.
    pub fn new() -> Result<Self, TelemetryError> {
        let mut system =
            System::new().map_err(|err| TelemetryError::Unavailable(err.to_string()))?;
        // Prime both CPU counters: usage is a delta and the first refresh has
        // no baseline. Without this the first sample would report 0% per
        // process even when the machine is busy.
        system.refresh_cpu_usage();
        system.refresh_processes(ProcessesToUpdate::All, true);
        // Thermal sensors are optional: absence is normal on desktops and VMs.
        let components = Components::new_with_refreshed_list().ok();
        Ok(Self {
            system,
            components,
            last_cpu_refresh: Instant::now(),
            last_disk_totals: None,
        })
    }

    fn cpu_usage_pct(&mut self) -> Option<f32> {
        if self.last_cpu_refresh.elapsed() < sysinfo::MINIMUM_CPU_UPDATE_INTERVAL {
            return None;
        }
        self.system.refresh_cpu_usage();
        self.last_cpu_refresh = Instant::now();
        Some(self.system.global_cpu_usage())
    }

    /// Aggregate process-attributed disk throughput as bytes per second.
    ///
    /// This is an approximation: it sums per-process counters and diffs them
    /// between samples. Processes that exit between samples make the totals
    /// shrink, which is clamped to zero. Raw device counters (PDH) replace
    /// this in the Windows adapter slice.
    fn disk_throughput(&mut self) -> (Option<u64>, Option<u64>) {
        let (read, written) = self
            .system
            .processes()
            .values()
            .fold((0u64, 0u64), |acc, p| {
                let usage = p.disk_usage();
                (
                    acc.0.saturating_add(usage.read_bytes),
                    acc.1.saturating_add(usage.written_bytes),
                )
            });

        let rates = match self.last_disk_totals {
            Some((last_read, last_written, at)) => {
                let elapsed = at.elapsed().as_secs_f64();
                if elapsed > 0.0 {
                    (
                        Some((read.saturating_sub(last_read) as f64 / elapsed) as u64),
                        Some((written.saturating_sub(last_written) as f64 / elapsed) as u64),
                    )
                } else {
                    (None, None)
                }
            }
            None => (None, None),
        };

        self.last_disk_totals = Some((read, written, Instant::now()));
        rates
    }

    fn thermal_celsius(&mut self) -> Option<f32> {
        let components = self.components.as_mut()?;
        components.refresh(false);
        components
            .iter()
            .filter_map(|component| component.temperature())
            .fold(None, |max: Option<f32>, temperature| {
                Some(max.map_or(temperature, |max| max.max(temperature)))
            })
    }

    fn top_processes(&self) -> Vec<ProcessInfo> {
        let mut processes: Vec<ProcessInfo> = self
            .system
            .processes()
            .values()
            .map(|process| ProcessInfo {
                pid: process.pid().as_u32(),
                name: process.name().to_string_lossy().into_owned(),
                cpu_usage_pct: Some(process.cpu_usage()),
                memory_bytes: process.memory(),
            })
            .collect();

        processes.sort_by(|a, b| {
            b.memory_bytes
                .cmp(&a.memory_bytes)
                .then_with(|| a.pid.cmp(&b.pid))
        });
        processes.truncate(MAX_TRACKED_PROCESSES);
        processes
    }
}

impl TelemetrySource for SysinfoSource {
    fn sample(&mut self) -> Result<Snapshot, TelemetryError> {
        let cpu_usage_pct = self.cpu_usage_pct();

        self.system.refresh_memory();
        self.system.refresh_processes(ProcessesToUpdate::All, true);

        let (disk_read_bytes_per_sec, disk_write_bytes_per_sec) = self.disk_throughput();
        let thermal_celsius = self.thermal_celsius();
        let top_processes = self.top_processes();
        let max_process_cpu = self
            .system
            .processes()
            .values()
            .map(|process| process.cpu_usage())
            .fold(0.0f32, f32::max);

        let total_memory = self.system.total_memory();
        Ok(Snapshot {
            captured_at_ms: now_unix_ms(),
            cpu_usage_pct,
            memory_used_bytes: Some(self.system.used_memory()),
            memory_total_bytes: if total_memory == 0 {
                None
            } else {
                Some(total_memory)
            },
            disk_read_bytes_per_sec,
            disk_write_bytes_per_sec,
            battery_percent: None,
            power_source: None,
            thermal_celsius,
            process_count: u32::try_from(self.system.processes().len()).ok(),
            max_process_cpu_pct: Some(max_process_cpu),
            top_processes,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn samples_cpu_and_memory_within_bounds() {
        let mut source = SysinfoSource::new().expect("sysinfo source");
        std::thread::sleep(sysinfo::MINIMUM_CPU_UPDATE_INTERVAL);
        let snapshot = source.sample().expect("sysinfo sampling must not fail");

        assert!(snapshot.captured_at_ms > 0);
        let cpu = snapshot.cpu_usage_pct.expect("cpu after priming interval");
        assert!((0.0..=100.0).contains(&cpu), "cpu out of range: {cpu}");
        assert!(snapshot.memory_used_bytes.is_some());
    }

    #[test]
    fn first_immediate_sample_does_not_report_bogus_cpu() {
        let mut source = SysinfoSource::new().expect("sysinfo source");
        let snapshot = source.sample().expect("sample");

        assert_eq!(snapshot.cpu_usage_pct, None, "no invented CPU number");
        assert!(snapshot.memory_used_bytes.is_some(), "memory still sampled");
    }

    #[test]
    fn repeated_samples_are_stable() {
        let mut source = SysinfoSource::new().expect("sysinfo source");
        let first = source.sample().expect("first sample");
        std::thread::sleep(sysinfo::MINIMUM_CPU_UPDATE_INTERVAL);
        let second = source.sample().expect("second sample");
        assert!(second.captured_at_ms >= first.captured_at_ms);
        assert!(second.cpu_usage_pct.is_some());
    }

    #[test]
    fn process_list_is_bounded_and_sorted_by_memory() {
        let mut source = SysinfoSource::new().expect("sysinfo source");
        let snapshot = source.sample().expect("sample");

        assert!(snapshot.top_processes.len() <= MAX_TRACKED_PROCESSES);
        assert!(
            snapshot
                .top_processes
                .windows(2)
                .all(|pair| pair[0].memory_bytes >= pair[1].memory_bytes),
            "processes must be ordered by memory usage"
        );
        for process in &snapshot.top_processes {
            assert!(!process.name.is_empty());
        }
    }

    #[test]
    fn second_sample_reports_disk_throughput() {
        let mut source = SysinfoSource::new().expect("sysinfo source");
        let first = source.sample().expect("first sample");
        assert_eq!(first.disk_read_bytes_per_sec, None, "no delta yet");

        let second = source.sample().expect("second sample");
        assert!(second.disk_read_bytes_per_sec.is_some());
        assert!(second.disk_write_bytes_per_sec.is_some());
    }
}
