//! Slice 9: hardware-class compatibility checks.
//!
//! These tests simulate the documented hardware classes (A-D). Real
//! measurements on each class are collected separately with
//! `scripts/collect-hardware-report.ps1` and recorded in
//! `docs/benchmarks/hardware-matrix.md`. Simulated and VM results are never
//! presented as physical-hardware results.

use aiso_automation::{HardwareClass, Observation, UserPreferences, choose_profile};
use aiso_core::Config;
use aiso_hardware::HardwareProfile;
use aiso_memory::Store;
use aiso_policy::OptimizationProfile;
use aiso_telemetry::{MAX_TRACKED_PROCESSES, Snapshot, SysinfoSource, TelemetrySource};
use aiso_workload::{
    FEATURE_NAMES, WorkloadCategory, WorkloadClassifier, WorkloadFeatures, WorkloadModel,
};

const GIB: u64 = 1024 * 1024 * 1024;

fn profile(ram_gib: u64, cores: usize) -> HardwareProfile {
    HardwareProfile {
        cpu_brand: format!("Simulated CPU ({cores} cores)"),
        physical_cores: Some(cores.div_ceil(2)),
        logical_cores: cores,
        total_memory_bytes: ram_gib * GIB,
        os_name: Some("Windows".to_string()),
        os_version: Some("11".to_string()),
        architecture: "x86_64".to_string(),
        disks: vec![],
    }
}

fn observation(hardware: HardwareClass, workload: WorkloadCategory) -> Observation {
    Observation {
        hardware,
        workload,
        battery_percent: Some(80),
        on_battery: false,
        thermal_celsius: Some(55.0),
    }
}

#[test]
fn documented_classes_map_as_expected() {
    let cases = [
        (profile(4, 2), HardwareClass::LowMemory),
        (profile(8, 4), HardwareClass::Mainstream),
        (profile(16, 8), HardwareClass::Mainstream),
        (profile(32, 16), HardwareClass::HighPerformance),
    ];
    for (simulated, expected) in cases {
        assert_eq!(
            HardwareClass::from_specs(simulated.total_memory_bytes, simulated.logical_cores),
            expected,
            "{}",
            simulated.cpu_brand
        );
    }
}

#[test]
fn low_memory_hardware_never_gets_the_aggressive_profile() {
    for workload in WorkloadCategory::ALL {
        let decision = choose_profile(
            &observation(HardwareClass::LowMemory, workload),
            &UserPreferences::default(),
        );
        assert_ne!(
            decision.profile,
            OptimizationProfile::Aggressive,
            "{workload:?} must degrade gracefully"
        );
    }
}

#[test]
fn high_performance_hardware_can_use_aggressive_for_gaming_on_ac() {
    let decision = choose_profile(
        &observation(HardwareClass::HighPerformance, WorkloadCategory::Gaming),
        &UserPreferences::default(),
    );
    assert_eq!(decision.profile, OptimizationProfile::Aggressive);
}

#[test]
fn thermal_limit_dominates_every_class() {
    for hardware in [
        HardwareClass::LowMemory,
        HardwareClass::Mainstream,
        HardwareClass::HighPerformance,
    ] {
        let hot = Observation {
            thermal_celsius: Some(95.0),
            ..observation(hardware, WorkloadCategory::Gaming)
        };
        assert_eq!(
            choose_profile(&hot, &UserPreferences::default()).profile,
            OptimizationProfile::Conservative,
            "{hardware:?} must back off when hot"
        );
    }
}

#[test]
fn missing_sensors_degrade_without_panics() {
    let snapshot = Snapshot::default();
    let features = WorkloadFeatures::extract(&snapshot);
    for name in FEATURE_NAMES {
        let value = features.get(name).expect("known feature");
        assert!((0.0..=1.0).contains(&value), "{name}={value}");
    }

    let classifier = WorkloadClassifier::new(WorkloadModel::load_embedded().expect("model"));
    let prediction = classifier.classify(&features).expect("classify");
    assert!(prediction.confidence.is_finite());
    assert!((0.0..=1.0).contains(&prediction.confidence));
}

#[test]
fn sub_second_sampling_is_rejected_on_every_class() {
    assert!(Config::from_toml_str("sampling_interval_secs = 0").is_err());
    assert!(Config::from_toml_str("sampling_interval_secs = 1").is_ok());
}

#[test]
fn low_memory_snapshot_still_persists_and_reloads() {
    let store = Store::open_in_memory().expect("store");
    let snapshot = Snapshot {
        captured_at_ms: 1,
        cpu_usage_pct: Some(50.0),
        memory_used_bytes: Some(3 * GIB),
        memory_total_bytes: Some(4 * GIB),
        process_count: Some(MAX_TRACKED_PROCESSES as u32),
        ..Snapshot::default()
    };

    store.insert_sample(&snapshot).expect("insert");
    let rows = store.recent_samples(1).expect("read back");

    assert_eq!(rows[0].snapshot, snapshot);
}

#[test]
fn process_tracking_is_bounded_regardless_of_class() {
    // The cap is a constant: a workstation stores the same bounded process
    // list as a 4 GB laptop. Verify it holds on a real sample.
    let mut source = SysinfoSource::new().expect("source");
    let snapshot = source.sample().expect("sample");
    assert!(snapshot.top_processes.len() <= MAX_TRACKED_PROCESSES);
}
