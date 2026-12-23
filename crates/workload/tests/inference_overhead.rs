//! Manual inference-overhead measurement.
//!
//! Run with:
//! `cargo test --release -p aiso-workload --test inference_overhead -- --ignored --nocapture`

use std::time::Instant;

use aiso_workload::{WorkloadClassifier, WorkloadFeatures, WorkloadModel};

#[test]
#[ignore = "manual performance measurement, run in release with --ignored"]
fn measure_inference_overhead() {
    let model = WorkloadModel::load_embedded().expect("embedded model");
    let classifier = WorkloadClassifier::new(model);
    let features = WorkloadFeatures {
        cpu_usage: 0.42,
        memory_pressure: 0.55,
        process_count: 0.9,
        top_process_cpu: 0.5,
        disk_activity: 0.2,
        on_battery: 0.0,
        battery_level: 0.9,
        thermal: 0.4,
    };

    let iterations: u32 = 100_000;
    let start = Instant::now();
    for _ in 0..iterations {
        let prediction = classifier.classify(&features).expect("classify");
        std::hint::black_box(prediction);
    }
    let elapsed = start.elapsed();
    let per_call_us = elapsed.as_secs_f64() * 1e6 / f64::from(iterations);

    println!("inference: {iterations} predictions in {elapsed:?} ({per_call_us:.2} µs/prediction)");
    assert!(per_call_us < 100.0, "inference is unexpectedly slow");
}
