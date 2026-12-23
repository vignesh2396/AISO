//! Slice 0 acceptance test: the full observe → persist → report path.

use aiso::pipeline::{purge_before, render_report, run_once};
use aiso_memory::Store;
use aiso_telemetry::{MockSource, PowerSource, Snapshot};

fn snapshot(ts: i64, cpu: f32) -> Snapshot {
    Snapshot {
        captured_at_ms: ts,
        cpu_usage_pct: Some(cpu),
        memory_used_bytes: Some(2048),
        memory_total_bytes: Some(8192),
        battery_percent: Some(90),
        power_source: Some(PowerSource::Battery),
        thermal_celsius: Some(45.5),
        ..Snapshot::default()
    }
}

#[test]
fn observes_persists_and_reports_end_to_end() {
    let dir = tempfile::tempdir().expect("tempdir");
    let db = dir.path().join("aiso.db");
    let store = Store::open(&db).expect("open store");
    let mut source = MockSource::new(vec![snapshot(1_000, 12.0), snapshot(2_000, 80.0)]);

    run_once(&mut source, &store).expect("first sample");
    run_once(&mut source, &store).expect("second sample");

    let samples = store.recent_samples(10).expect("read back");
    assert_eq!(samples.len(), 2);
    assert_eq!(samples[0].snapshot.captured_at_ms, 2_000);

    let report = render_report(&samples);
    assert!(report.contains("cpu= 80.0%"));
    assert!(report.contains("cpu= 12.0%"));

    drop(store);
    // Knowledge survives reopening the database.
    let reopened = Store::open(&db).expect("reopen");
    assert_eq!(reopened.sample_count().expect("count"), 2);
}

#[test]
fn retention_purges_old_history_end_to_end() {
    let store = Store::open_in_memory().expect("store");
    let mut source = MockSource::new(vec![
        snapshot(100, 1.0),
        snapshot(200, 2.0),
        snapshot(300, 3.0),
    ]);
    for _ in 0..3 {
        run_once(&mut source, &store).expect("sample");
    }

    let report = purge_before(&store, 250).expect("purge");

    assert_eq!(report.deleted_samples, 2);
    assert_eq!(store.sample_count().expect("count"), 1);
}

#[test]
fn empty_database_reports_cleanly() {
    let store = Store::open_in_memory().expect("store");
    let samples = store.recent_samples(5).expect("query");
    assert_eq!(
        render_report(&samples),
        "No telemetry samples recorded yet.\n"
    );
}
