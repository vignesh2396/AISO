//! The end-to-end path: observe → persist → report.

use aiso_memory::{MemoryError, RetentionReport, Store, StoredSample};
use aiso_telemetry::{TelemetryError, TelemetrySource};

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
    let snapshot = source.sample()?;
    let id = store.insert_sample(&snapshot)?;
    Ok(StoredSample { id, snapshot })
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
