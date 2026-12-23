//! The end-to-end path: observe → persist → report.

use aiso_memory::{MemoryError, RetentionReport, Store, StoredSample};
use aiso_telemetry::{PowerSource, Snapshot, TelemetryError, TelemetrySource};
use aiso_windows_adapter::PowerStatus;

/// Errors raised by the application pipeline.
#[derive(Debug, thiserror::Error)]
pub enum AppError {
    /// Telemetry collection failed.
    #[error(transparent)]
    Telemetry(#[from] TelemetryError),
    /// Persistence failed.
    #[error(transparent)]
    Memory(#[from] MemoryError),
}

/// Captures one snapshot from `source` and stores it.
pub fn run_once(source: &mut dyn TelemetrySource, store: &Store) -> Result<StoredSample, AppError> {
    run_once_with_power(source, store, None)
}

/// Captures one snapshot, enriches it with power data, and stores it.
pub fn run_once_with_power(
    source: &mut dyn TelemetrySource,
    store: &Store,
    power: Option<PowerStatus>,
) -> Result<StoredSample, AppError> {
    let mut snapshot = source.sample()?;
    merge_power(&mut snapshot, power);
    let id = store.insert_sample(&snapshot)?;
    Ok(StoredSample { id, snapshot })
}

/// Copies power-source and battery readings into a snapshot.
///
/// Values the OS does not know (`None`) never overwrite a known value.
pub fn merge_power(snapshot: &mut Snapshot, power: Option<PowerStatus>) {
    let Some(power) = power else {
        return;
    };
    if let Some(on_ac) = power.on_ac {
        snapshot.power_source = Some(if on_ac {
            PowerSource::Ac
        } else {
            PowerSource::Battery
        });
    }
    if let Some(percent) = power.battery_percent {
        snapshot.battery_percent = Some(percent);
    }
}

/// Applies retention cleanup and returns what was removed.
pub fn purge_before(store: &Store, cutoff_ms: i64) -> Result<RetentionReport, AppError> {
    Ok(store.purge_before(cutoff_ms)?)
}

/// Renders stored samples as a human-readable report.
pub fn render_report(samples: &[StoredSample]) -> String {
    if samples.is_empty() {
        return "No telemetry samples recorded yet.\n".to_string();
    }

    let mut out = String::new();
    for sample in samples {
        let snapshot = &sample.snapshot;
        let cpu = snapshot
            .cpu_usage_pct
            .map(|value| format!("{value:5.1}%"))
            .unwrap_or_else(|| "  n/a".to_string());
        let memory = match (snapshot.memory_used_bytes, snapshot.memory_total_bytes) {
            (Some(used), Some(total)) => {
                format!("{} / {}", human_bytes(used), human_bytes(total))
            }
            _ => "n/a".to_string(),
        };
        out.push_str(&format!(
            "#{:<4} ts={:<14} cpu={} ram={}\n",
            sample.id, snapshot.captured_at_ms, cpu, memory
        ));
    }
    out
}

fn human_bytes(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["B", "KiB", "MiB", "GiB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    format!("{value:.1} {}", UNITS[unit])
}

#[cfg(test)]
mod tests {
    use super::*;
    use aiso_telemetry::{MockSource, Snapshot};

    fn snapshot(ts: i64) -> Snapshot {
        Snapshot {
            captured_at_ms: ts,
            cpu_usage_pct: Some(10.0),
            memory_used_bytes: Some(1024),
            memory_total_bytes: Some(2048),
            ..Snapshot::default()
        }
    }

    #[test]
    fn run_once_persists_the_sample() {
        let store = Store::open_in_memory().expect("store");
        let mut source = MockSource::new(vec![snapshot(42)]);

        let stored = run_once(&mut source, &store).expect("pipeline");

        assert_eq!(stored.snapshot.captured_at_ms, 42);
        assert_eq!(store.sample_count().expect("count"), 1);
    }

    #[test]
    fn run_once_propagates_source_errors() {
        let store = Store::open_in_memory().expect("store");
        let mut source = MockSource::new(vec![]);

        let err = run_once(&mut source, &store).expect_err("exhausted source");

        assert!(matches!(err, AppError::Telemetry(_)));
        assert_eq!(store.sample_count().expect("count"), 0);
    }

    #[test]
    fn merge_power_fills_source_and_battery() {
        let mut snapshot = Snapshot::default();
        merge_power(
            &mut snapshot,
            Some(PowerStatus {
                has_battery: true,
                on_ac: Some(false),
                battery_percent: Some(42),
                charging: Some(true),
            }),
        );
        assert_eq!(snapshot.power_source, Some(PowerSource::Battery));
        assert_eq!(snapshot.battery_percent, Some(42));
    }

    #[test]
    fn merge_power_keeps_known_values_when_os_is_unsure() {
        let mut snapshot = Snapshot {
            power_source: Some(PowerSource::Ac),
            battery_percent: Some(90),
            ..Snapshot::default()
        };
        merge_power(
            &mut snapshot,
            Some(PowerStatus {
                has_battery: true,
                on_ac: None,
                battery_percent: None,
                charging: None,
            }),
        );
        assert_eq!(snapshot.power_source, Some(PowerSource::Ac));
        assert_eq!(snapshot.battery_percent, Some(90));
    }

    #[test]
    fn merge_power_is_a_noop_without_platform_data() {
        let mut snapshot = Snapshot::default();
        merge_power(&mut snapshot, None);
        assert_eq!(snapshot, Snapshot::default());
    }

    #[test]
    fn run_once_with_power_persists_enriched_sample() {
        let store = Store::open_in_memory().expect("store");
        let mut source = MockSource::new(vec![snapshot(7)]);

        let stored = run_once_with_power(
            &mut source,
            &store,
            Some(PowerStatus {
                has_battery: true,
                on_ac: Some(true),
                battery_percent: Some(55),
                charging: Some(false),
            }),
        )
        .expect("pipeline");

        assert_eq!(stored.snapshot.power_source, Some(PowerSource::Ac));
        assert_eq!(stored.snapshot.battery_percent, Some(55));
        let rows = store.recent_samples(1).expect("read back");
        assert_eq!(rows[0].snapshot.battery_percent, Some(55));
    }

    #[test]
    fn render_report_handles_empty_history() {
        assert_eq!(render_report(&[]), "No telemetry samples recorded yet.\n");
    }

    #[test]
    fn render_report_includes_metrics() {
        let report = render_report(&[StoredSample {
            id: 7,
            snapshot: snapshot(1),
        }]);
        assert!(report.contains("#7"));
        assert!(report.contains("cpu= 10.0%"));
        assert!(report.contains("1.0 KiB / 2.0 KiB"));
    }

    #[test]
    fn render_report_marks_missing_metrics() {
        let report = render_report(&[StoredSample {
            id: 1,
            snapshot: Snapshot {
                captured_at_ms: 0,
                ..Snapshot::default()
            },
        }]);
        assert!(report.contains("cpu=  n/a"));
        assert!(report.contains("ram=n/a"));
    }

    #[test]
    fn human_bytes_scales() {
        assert_eq!(human_bytes(512), "512.0 B");
        assert_eq!(human_bytes(1024), "1.0 KiB");
        assert_eq!(human_bytes(1024 * 1024), "1.0 MiB");
        assert_eq!(human_bytes(3 * 1024 * 1024 * 1024), "3.0 GiB");
    }
}
