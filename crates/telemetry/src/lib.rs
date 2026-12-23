//! System telemetry collection for AISO.
//!
//! Every metric is optional: on unsupported or restricted hardware the
//! observer degrades gracefully instead of failing the whole sample.

pub mod mock;
pub mod sysinfo_source;

pub use mock::MockSource;
pub use sysinfo_source::{MAX_TRACKED_PROCESSES, SysinfoSource};

use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

/// Where the machine currently draws power from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PowerSource {
    /// Mains power (desktop or plugged-in laptop).
    Ac,
    /// Battery power.
    Battery,
    /// The platform did not report a power source.
    Unknown,
}

impl PowerSource {
    /// Stable string representation used by the storage layer.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ac => "ac",
            Self::Battery => "battery",
            Self::Unknown => "unknown",
        }
    }

    /// Inverse of [`PowerSource::as_str`]; unknown labels map to [`PowerSource::Unknown`].
    pub fn from_label(value: &str) -> Self {
        match value {
            "ac" => Self::Ac,
            "battery" => Self::Battery,
            _ => Self::Unknown,
        }
    }
}

/// One process observed during a sample.
///
/// Only identity and resource consumption are recorded: no window titles,
/// command lines, document names or user content.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProcessInfo {
    /// Process id.
    pub pid: u32,
    /// Executable name.
    pub name: String,
    /// CPU usage in percent (may exceed 100 on multi-core systems).
    pub cpu_usage_pct: Option<f32>,
    /// Resident memory in bytes.
    pub memory_bytes: u64,
}

/// One point-in-time observation of the machine.
///
/// Fields are `Option` because sensors come and go: a desktop has no battery,
/// a VM has no thermal sensors, and counters can be denied by policy. A
/// missing metric is recorded as missing, never as zero.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Snapshot {
    /// Unix timestamp in milliseconds when the sample was captured.
    pub captured_at_ms: i64,
    /// Total CPU utilization, 0-100.
    pub cpu_usage_pct: Option<f32>,
    /// Physical memory in use, in bytes.
    pub memory_used_bytes: Option<u64>,
    /// Installed physical memory, in bytes.
    pub memory_total_bytes: Option<u64>,
    /// Aggregate disk read throughput, bytes per second.
    pub disk_read_bytes_per_sec: Option<u64>,
    /// Aggregate disk write throughput, bytes per second.
    pub disk_write_bytes_per_sec: Option<u64>,
    /// Battery charge, 0-100.
    pub battery_percent: Option<u8>,
    /// Current power source.
    pub power_source: Option<PowerSource>,
    /// Hottest available thermal reading, degrees Celsius.
    pub thermal_celsius: Option<f32>,
    /// Number of processes running when the sample was taken.
    pub process_count: Option<u32>,
    /// Highest CPU usage of any single process, in percent.
    pub max_process_cpu_pct: Option<f32>,
    /// Bounded list of the most memory-hungry processes.
    pub top_processes: Vec<ProcessInfo>,
}

impl Snapshot {
    /// Memory pressure in the range 0.0-1.0, when both values are known.
    pub fn memory_pressure(&self) -> Option<f32> {
        match (self.memory_used_bytes, self.memory_total_bytes) {
            (Some(used), Some(total)) if total > 0 => Some(used as f32 / total as f32),
            _ => None,
        }
    }
}

/// Current Unix time in milliseconds.
pub fn now_unix_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// A source of [`Snapshot`]s.
///
/// Implementations must be cheap to call repeatedly and must never panic on
/// missing hardware; they return [`TelemetryError`] instead.
pub trait TelemetrySource {
    /// Captures one snapshot.
    fn sample(&mut self) -> Result<Snapshot, TelemetryError>;
}

/// Errors raised by telemetry sources.
#[derive(Debug, thiserror::Error)]
pub enum TelemetryError {
    /// The backend could not provide data at all.
    #[error("telemetry backend unavailable: {0}")]
    Unavailable(String),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_pressure_is_ratio() {
        let snapshot = Snapshot {
            memory_used_bytes: Some(512),
            memory_total_bytes: Some(1024),
            ..Snapshot::default()
        };
        assert_eq!(snapshot.memory_pressure(), Some(0.5));
    }

    #[test]
    fn memory_pressure_needs_both_values() {
        let snapshot = Snapshot {
            memory_used_bytes: Some(512),
            ..Snapshot::default()
        };
        assert_eq!(snapshot.memory_pressure(), None);
    }

    #[test]
    fn memory_pressure_handles_zero_total() {
        let snapshot = Snapshot {
            memory_used_bytes: Some(0),
            memory_total_bytes: Some(0),
            ..Snapshot::default()
        };
        assert_eq!(snapshot.memory_pressure(), None);
    }

    #[test]
    fn power_source_roundtrips() {
        for source in [PowerSource::Ac, PowerSource::Battery, PowerSource::Unknown] {
            assert_eq!(PowerSource::from_label(source.as_str()), source);
        }
        assert_eq!(PowerSource::from_label("bogus"), PowerSource::Unknown);
    }
}
