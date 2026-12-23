//! Portable telemetry source backed by the `sysinfo` crate.
//!
//! This is the first implementation of [`TelemetrySource`](crate::TelemetrySource).
//! Windows-specific counters (PDH disk throughput, battery, thermals) arrive
//! through the `windows-adapter` crate in a later slice; until then those
//! fields stay `None`.

use std::time::Instant;

use sysinfo::System;

use crate::{Snapshot, TelemetryError, TelemetrySource, now_unix_ms};

/// Samples CPU and memory through `sysinfo`.
///
/// CPU utilization is a delta between two refreshes. The constructor primes
/// the first refresh; a sample taken before `sysinfo`'s minimum update
/// interval reports `cpu_usage_pct: None` instead of a bogus number.
pub struct SysinfoSource {
    system: System,
    last_cpu_refresh: Instant,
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
        system.refresh_cpu_usage();
        Ok(Self {
            system,
            last_cpu_refresh: Instant::now(),
        })
    }
}

impl TelemetrySource for SysinfoSource {
    fn sample(&mut self) -> Result<Snapshot, TelemetryError> {
        let cpu_usage_pct =
            if self.last_cpu_refresh.elapsed() >= sysinfo::MINIMUM_CPU_UPDATE_INTERVAL {
                self.system.refresh_cpu_usage();
                self.last_cpu_refresh = Instant::now();
                Some(self.system.global_cpu_usage())
            } else {
                None
            };

        self.system.refresh_memory();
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
            ..Snapshot::default()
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
}
