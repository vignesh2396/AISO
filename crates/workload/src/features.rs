//! Feature extraction from a telemetry snapshot.
//!
//! The formulas are the contract between this crate and the Python trainer
//! (`intelligence/src/aiso_intelligence/features.py`). They are documented in
//! `docs/architecture/WORKLOAD_FEATURES.md`. Every value is normalized to
//! `[0, 1]`; missing sensor data maps to a neutral value instead of failing.

use aiso_telemetry::{PowerSource, Snapshot};

/// Canonical feature order shared with the Python trainer.
pub const FEATURE_NAMES: [&str; 8] = [
    "cpu_usage",
    "memory_pressure",
    "process_count",
    "top_process_cpu",
    "disk_activity",
    "on_battery",
    "battery_level",
    "thermal",
];

/// Upper bound used to normalize a process count.
pub const MAX_PROCESSES: f32 = 200.0;
/// Upper bound used to normalize aggregate disk throughput (bytes per second).
pub const MAX_DISK_BYTES_PER_SEC: f32 = 1_000_000_000.0;

/// Normalized, model-ready view of one snapshot.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WorkloadFeatures {
    /// Total CPU utilization / 100.
    pub cpu_usage: f32,
    /// Used physical memory / installed memory.
    pub memory_pressure: f32,
    /// Process count / 200.
    pub process_count: f32,
    /// Busiest process CPU / 100.
    pub top_process_cpu: f32,
    /// log1p(disk bytes/s) / log1p(1 GB/s).
    pub disk_activity: f32,
    /// 1 on battery, 0 on AC, 0.5 when unknown.
    pub on_battery: f32,
    /// Battery charge / 100, 0.5 when unknown.
    pub battery_level: f32,
    /// (celsius - 30) / 70, clamped; 0.5 when unknown.
    pub thermal: f32,
}

impl WorkloadFeatures {
    /// Extracts normalized features from a snapshot.
    pub fn extract(snapshot: &Snapshot) -> Self {
        let top_cpu = snapshot.max_process_cpu_pct.unwrap_or(0.0);
        let disk_bytes = snapshot
            .disk_read_bytes_per_sec
            .unwrap_or(0)
            .saturating_add(snapshot.disk_write_bytes_per_sec.unwrap_or(0))
            as f32;

        Self {
            cpu_usage: clamp01(snapshot.cpu_usage_pct.unwrap_or(0.0) / 100.0),
            memory_pressure: clamp01(snapshot.memory_pressure().unwrap_or(0.0)),
            process_count: clamp01(snapshot.process_count.unwrap_or(0) as f32 / MAX_PROCESSES),
            top_process_cpu: clamp01(top_cpu / 100.0),
            disk_activity: clamp01((1.0 + disk_bytes).ln() / (1.0 + MAX_DISK_BYTES_PER_SEC).ln()),
            on_battery: match snapshot.power_source {
                Some(PowerSource::Battery) => 1.0,
                Some(PowerSource::Ac) => 0.0,
                _ => 0.5,
            },
            battery_level: snapshot
                .battery_percent
                .map(|percent| f32::from(percent) / 100.0)
                .unwrap_or(0.5),
            thermal: snapshot
                .thermal_celsius
                .map(|celsius| clamp01((celsius - 30.0) / 70.0))
                .unwrap_or(0.5),
        }
    }

    /// Returns a feature by its canonical name, if known.
    pub fn get(&self, name: &str) -> Option<f32> {
        match name {
            "cpu_usage" => Some(self.cpu_usage),
            "memory_pressure" => Some(self.memory_pressure),
            "process_count" => Some(self.process_count),
            "top_process_cpu" => Some(self.top_process_cpu),
            "disk_activity" => Some(self.disk_activity),
            "on_battery" => Some(self.on_battery),
            "battery_level" => Some(self.battery_level),
            "thermal" => Some(self.thermal),
            _ => None,
        }
    }
}

fn clamp01(value: f32) -> f32 {
    if value.is_finite() {
        value.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use aiso_telemetry::ProcessInfo;

    #[test]
    fn missing_data_uses_neutral_values() {
        let features = WorkloadFeatures::extract(&Snapshot::default());
        assert_eq!(features.cpu_usage, 0.0);
        assert_eq!(features.memory_pressure, 0.0);
        assert_eq!(features.process_count, 0.0);
        assert_eq!(features.top_process_cpu, 0.0);
        assert_eq!(features.on_battery, 0.5);
        assert_eq!(features.battery_level, 0.5);
        assert_eq!(features.thermal, 0.5);
    }

    #[test]
    fn extraction_normalizes_to_unit_interval() {
        let snapshot = Snapshot {
            cpu_usage_pct: Some(50.0),
            memory_used_bytes: Some(4 << 30),
            memory_total_bytes: Some(16 << 30),
            disk_read_bytes_per_sec: Some(100_000_000),
            disk_write_bytes_per_sec: Some(50_000_000),
            battery_percent: Some(80),
            power_source: Some(PowerSource::Battery),
            thermal_celsius: Some(65.0),
            process_count: Some(150),
            max_process_cpu_pct: Some(40.0),
            top_processes: vec![ProcessInfo {
                pid: 1,
                name: "app.exe".into(),
                cpu_usage_pct: Some(40.0),
                memory_bytes: 1024,
            }],
            ..Snapshot::default()
        };
        let features = WorkloadFeatures::extract(&snapshot);

        for name in FEATURE_NAMES {
            let value = features.get(name).expect("known feature");
            assert!((0.0..=1.0).contains(&value), "{name} out of range: {value}");
        }
        assert!((features.cpu_usage - 0.5).abs() < 1e-6);
        assert!((features.memory_pressure - 0.25).abs() < 1e-6);
        assert!((features.process_count - 0.75).abs() < 1e-6);
        assert!((features.top_process_cpu - 0.4).abs() < 1e-6);
        assert_eq!(features.on_battery, 1.0);
        assert!((features.battery_level - 0.8).abs() < 1e-6);
    }

    #[test]
    fn out_of_range_inputs_are_clamped() {
        let snapshot = Snapshot {
            cpu_usage_pct: Some(500.0),
            memory_used_bytes: Some(1),
            memory_total_bytes: Some(1),
            battery_percent: Some(100),
            thermal_celsius: Some(500.0),
            ..Snapshot::default()
        };
        let features = WorkloadFeatures::extract(&snapshot);
        assert_eq!(features.cpu_usage, 1.0);
        assert_eq!(features.thermal, 1.0);
        assert_eq!(features.memory_pressure, 1.0);
    }

    #[test]
    fn unknown_feature_name_returns_none() {
        let features = WorkloadFeatures::extract(&Snapshot::default());
        assert_eq!(features.get("gpu_usage"), None);
    }
}
