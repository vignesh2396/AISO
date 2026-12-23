//! Evidence-backed answers.
//!
//! Every claim about the machine comes from [`AssistantContext`] data that was
//! actually recorded. When data is missing the assistant says so instead of
//! guessing. Requests that would change the system are answered with
//! instructions, never executed.

use aiso_automation::{HardwareClass, Observation, UserPreferences, choose_profile};
use aiso_hardware::HardwareProfile;
use aiso_memory::{ActivityRecord, StoredSample};
use aiso_telemetry::PowerSource;
use aiso_workload::WorkloadCategory;

use crate::parser::{Intent, parse};

/// One optimization attempt as the assistant sees it.
#[derive(Debug, Clone, PartialEq)]
pub struct ActionHistoryEntry {
    /// Action id.
    pub action_id: String,
    /// Status label (e.g. `executed`, `rejected`, `rolled_back`).
    pub status: String,
    /// When it happened.
    pub recorded_at_ms: i64,
    /// One-line explanation.
    pub summary: String,
}

/// Everything the assistant may read.
///
/// Empty fields mean "no data", and the assistant says so.
#[derive(Debug, Clone, Default)]
pub struct AssistantContext {
    /// Machine description, when detection succeeded.
    pub hardware: Option<HardwareProfile>,
    /// Telemetry, newest first.
    pub recent_samples: Vec<StoredSample>,
    /// Optimization attempts, newest first.
    pub recent_actions: Vec<ActionHistoryEntry>,
    /// Raw activity observations, newest first.
    pub recent_activity: Vec<ActivityRecord>,
    /// Whether monitoring is paused according to stored preferences.
    pub paused: bool,
}

/// Answer to one question.
#[derive(Debug, Clone, PartialEq)]
pub struct AssistantResponse {
    /// Classified intent.
    pub intent: Intent,
    /// Human-readable answer.
    pub answer: String,
    /// The recorded values the answer is based on.
    pub evidence: Vec<String>,
    /// Follow-up commands the user could run.
    pub suggestions: Vec<String>,
}

/// The assistant. It has no side effects: every method only reads.
pub struct Assistant;

impl Assistant {
    /// Parses and answers a request.
    pub fn ask(input: &str, context: &AssistantContext) -> AssistantResponse {
        match parse(input) {
            Intent::WhySlow => why_slow(context),
            Intent::AnalyzeMemory => analyze_memory(context),
            Intent::AnalyzeCpu => analyze_cpu(context),
            Intent::WhyBattery => why_battery(context),
            Intent::OptimizeFor(workload) => optimize_for(context, workload),
            Intent::WhatOptimized => what_optimized(context),
            Intent::RestorePrevious => restore_previous(),
            Intent::PauseOptimization => pause(context),
            Intent::HardwareInfo => hardware_info(context),
            Intent::ActivityHistory => activity_history(context),
            Intent::ExplainError => explain_error(context),
            Intent::Help => help(),
            Intent::Unknown => unknown(),
        }
    }
}

/// Parses and answers a request (convenience wrapper).
pub fn explain(input: &str, context: &AssistantContext) -> AssistantResponse {
    Assistant::ask(input, context)
}

fn base(intent: Intent, answer: impl Into<String>) -> AssistantResponse {
    AssistantResponse {
        intent,
        answer: answer.into(),
        evidence: Vec::new(),
        suggestions: Vec::new(),
    }
}

fn no_data(intent: Intent, what: &str) -> AssistantResponse {
    let mut response = base(
        intent,
        format!(
            "I have no {what} recorded yet, so I won't guess. Collect a minute of telemetry and ask again."
        ),
    );
    response.suggestions = vec![
        "aiso watch --duration 60".to_string(),
        "aiso report".to_string(),
    ];
    response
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

fn gib(bytes: u64) -> f64 {
    bytes as f64 / (1024.0 * 1024.0 * 1024.0)
}

fn mib(bytes: u64) -> f64 {
    bytes as f64 / (1024.0 * 1024.0)
}

fn sample_evidence(sample: &StoredSample) -> String {
    let snapshot = &sample.snapshot;
    format!(
        "sample #{} @ {} ms: cpu={} memory={}/{} disk={}r/{}w thermal={} battery={}",
        sample.id,
        snapshot.captured_at_ms,
        snapshot
            .cpu_usage_pct
            .map(|value| format!("{value:.1}%"))
            .unwrap_or_else(|| "n/a".to_string()),
        snapshot
            .memory_used_bytes
            .map(human_bytes)
            .unwrap_or_else(|| "n/a".to_string()),
        snapshot
            .memory_total_bytes
            .map(human_bytes)
            .unwrap_or_else(|| "n/a".to_string()),
        snapshot
            .disk_read_bytes_per_sec
            .map(human_bytes)
            .unwrap_or_else(|| "n/a".to_string()),
        snapshot
            .disk_write_bytes_per_sec
            .map(human_bytes)
            .unwrap_or_else(|| "n/a".to_string()),
        snapshot
            .thermal_celsius
            .map(|value| format!("{value:.1} C"))
            .unwrap_or_else(|| "n/a".to_string()),
        snapshot
            .battery_percent
            .map(|value| format!("{value}%"))
            .unwrap_or_else(|| "n/a".to_string()),
    )
}

fn why_slow(context: &AssistantContext) -> AssistantResponse {
    let Some(sample) = context.recent_samples.first() else {
        return no_data(Intent::WhySlow, "telemetry");
    };
    let snapshot = &sample.snapshot;
    let mut causes = Vec::new();

    if let Some(cpu) = snapshot.cpu_usage_pct
        && cpu >= 85.0
    {
        causes.push(format!("CPU is saturated ({cpu:.1}%)"));
    }
    if let Some(pressure) = snapshot.memory_pressure()
        && pressure >= 0.85
    {
        causes.push(format!(
            "memory pressure is high ({:.0}%)",
            pressure * 100.0
        ));
    }
    if let (Some(read), Some(write)) = (
        snapshot.disk_read_bytes_per_sec,
        snapshot.disk_write_bytes_per_sec,
    ) {
        let total = read.saturating_add(write);
        if total >= 50_000_000 {
            causes.push(format!("disk activity is heavy ({}/s)", human_bytes(total)));
        }
    }
    if let Some(thermal) = snapshot.thermal_celsius
        && thermal >= 80.0
    {
        causes.push(format!(
            "thermals are high ({thermal:.1} C): the CPU may be throttling"
        ));
    }
    if snapshot.power_source == Some(PowerSource::Battery)
        && let Some(percent) = snapshot.battery_percent
        && percent < 20
    {
        causes.push(format!(
            "battery is low ({percent}%): Windows may reduce performance"
        ));
    }

    let answer = if causes.is_empty() {
        format!(
            "I don't see an obvious bottleneck in the latest sample (#{}). One sample is weak evidence, so collect a few minutes with `aiso watch` and ask again.",
            sample.id
        )
    } else {
        format!(
            "From the latest sample (#{}): {}. This is one sample, not a diagnosis.",
            sample.id,
            causes.join("; ")
        )
    };

    let mut response = base(Intent::WhySlow, answer);
    response.evidence.push(sample_evidence(sample));
    if let Some(process) = snapshot.top_processes.first() {
        response.evidence.push(format!(
            "largest process: {} (pid {}) using {:.1} MiB",
            process.name,
            process.pid,
            mib(process.memory_bytes)
        ));
    }
    response.suggestions = vec![
        "run `aiso watch --duration 120` for a longer picture".to_string(),
        "check `aiso report` for history".to_string(),
    ];
    response
}

fn analyze_memory(context: &AssistantContext) -> AssistantResponse {
    let Some(sample) = context.recent_samples.first() else {
        return no_data(Intent::AnalyzeMemory, "telemetry");
    };
    let snapshot = &sample.snapshot;

    let answer = match (snapshot.memory_used_bytes, snapshot.memory_total_bytes) {
        (Some(used), Some(total)) if total > 0 => {
            let pressure = used as f64 / total as f64 * 100.0;
            let largest = snapshot
                .top_processes
                .first()
                .map(|process| {
                    format!(
                        " The largest process is {} (pid {}) at {:.1} MiB.",
                        process.name,
                        process.pid,
                        mib(process.memory_bytes)
                    )
                })
                .unwrap_or_default();
            if pressure >= 85.0 {
                format!(
                    "Memory is under pressure: {:.1} GiB of {:.1} GiB used ({pressure:.0}%).{largest}",
                    gib(used),
                    gib(total)
                )
            } else {
                format!(
                    "Memory looks healthy: {:.1} GiB of {:.1} GiB used ({pressure:.0}%).{largest}",
                    gib(used),
                    gib(total)
                )
            }
        }
        _ => "The latest sample has no memory reading.".to_string(),
    };

    let mut response = base(Intent::AnalyzeMemory, answer);
    response.evidence.push(sample_evidence(sample));
    response
}

fn analyze_cpu(context: &AssistantContext) -> AssistantResponse {
    let Some(sample) = context.recent_samples.first() else {
        return no_data(Intent::AnalyzeCpu, "telemetry");
    };
    let snapshot = &sample.snapshot;

    let mut parts = Vec::new();
    if let Some(cpu) = snapshot.cpu_usage_pct {
        parts.push(format!("total CPU is {cpu:.1}%"));
    }
    if let Some(count) = snapshot.process_count {
        parts.push(format!("{count} processes are running"));
    }
    if let Some(max) = snapshot.max_process_cpu_pct {
        parts.push(format!("the busiest process uses {max:.1}% CPU"));
    }
    if let Some(thermal) = snapshot.thermal_celsius {
        parts.push(format!("the hottest sensor reads {thermal:.1} C"));
    }

    let answer = if parts.is_empty() {
        "The latest sample has no CPU reading.".to_string()
    } else {
        let verdict = if snapshot.cpu_usage_pct.unwrap_or(0.0) >= 85.0 {
            " CPU is saturated."
        } else {
            ""
        };
        format!(
            "From the latest sample (#{}): {}.{verdict}",
            sample.id,
            parts.join(", ")
        )
    };

    let mut response = base(Intent::AnalyzeCpu, answer);
    response.evidence.push(sample_evidence(sample));
    response
}

fn why_battery(context: &AssistantContext) -> AssistantResponse {
    let Some(sample) = context.recent_samples.first() else {
        return no_data(Intent::WhyBattery, "telemetry");
    };
    let snapshot = &sample.snapshot;

    let mut answer = match (snapshot.battery_percent, snapshot.power_source) {
        (Some(percent), Some(PowerSource::Ac)) => format!(
            "The battery is at {percent}% and the machine is on AC power, so it is not draining right now."
        ),
        (Some(percent), Some(PowerSource::Battery)) => {
            format!("The battery is at {percent}% and the machine is running on battery.")
        }
        (Some(percent), _) => format!("The battery is at {percent}%."),
        _ => "No battery reading is recorded (desktop, or the sensor is unavailable).".to_string(),
    };
    answer.push_str(
        " Per-application energy attribution is not implemented yet, so I cannot name a culprit.",
    );

    let mut response = base(Intent::WhyBattery, answer);
    response.evidence.push(sample_evidence(sample));
    response
}

fn optimize_for(context: &AssistantContext, workload: WorkloadCategory) -> AssistantResponse {
    let hardware_class = match &context.hardware {
        Some(profile) => {
            HardwareClass::from_specs(profile.total_memory_bytes, profile.logical_cores)
        }
        None => HardwareClass::Mainstream,
    };
    let latest = context.recent_samples.first();
    let observation = Observation {
        hardware: hardware_class,
        workload,
        battery_percent: latest.and_then(|sample| sample.snapshot.battery_percent),
        on_battery: latest
            .map(|sample| sample.snapshot.power_source == Some(PowerSource::Battery))
            .unwrap_or(false),
        thermal_celsius: latest.and_then(|sample| sample.snapshot.thermal_celsius),
    };
    let decision = choose_profile(&observation, &UserPreferences::default());

    let mut response = base(
        Intent::OptimizeFor(workload),
        format!(
            "For a {} workload on this machine I would use the {} profile: {}. This is a recommendation only: apply it through the safety-gated optimizer or the dashboard. I never change settings from chat.",
            workload.as_str(),
            decision.profile.as_str(),
            decision.reasons.join("; ")
        ),
    );
    response
        .evidence
        .push(format!("hardware class: {}", hardware_class.as_str()));
    if let Some(sample) = latest {
        response.evidence.push(sample_evidence(sample));
    }
    response.suggestions = vec!["aiso optimize --list".to_string()];
    response
}

fn what_optimized(context: &AssistantContext) -> AssistantResponse {
    if context.recent_actions.is_empty() {
        return base(
            Intent::WhatOptimized,
            "No optimization attempts are recorded yet.",
        );
    }
    let lines: Vec<String> = context
        .recent_actions
        .iter()
        .take(5)
        .map(|entry| {
            format!(
                "- {} {} at {} ms: {}",
                entry.action_id, entry.status, entry.recorded_at_ms, entry.summary
            )
        })
        .collect();
    let mut response = base(
        Intent::WhatOptimized,
        format!("Recent optimization attempts:\n{}", lines.join("\n")),
    );
    response.evidence = context
        .recent_actions
        .iter()
        .take(5)
        .map(|entry| {
            format!(
                "{} status={} @{} ms",
                entry.action_id, entry.status, entry.recorded_at_ms
            )
        })
        .collect();
    response
}

fn restore_previous() -> AssistantResponse {
    base(
        Intent::RestorePrevious,
        "I cannot roll back from chat: rollback is a safety-gated action. Review `aiso report` and use the dashboard or the gated optimizer. Nothing was changed by this request.",
    )
}

fn pause(context: &AssistantContext) -> AssistantResponse {
    if context.paused {
        base(Intent::PauseOptimization, "Optimization is already paused.")
    } else {
        base(
            Intent::PauseOptimization,
            "I cannot pause monitoring from chat. Use the Pause button in the dashboard. Nothing was changed by this request.",
        )
    }
}

fn hardware_info(context: &AssistantContext) -> AssistantResponse {
    let Some(profile) = &context.hardware else {
        return base(
            Intent::HardwareInfo,
            "Hardware detection is unavailable in this context.",
        );
    };
    let disks: Vec<String> = profile
        .disks
        .iter()
        .map(|disk| {
            format!(
                "{} ({} free of {})",
                disk.mount_point,
                human_bytes(disk.available_bytes),
                human_bytes(disk.total_bytes)
            )
        })
        .collect();
    let answer = format!(
        "CPU: {} ({} logical, {} physical). Memory: {:.1} GiB. OS: {} {}. Architecture: {}. Disks: {}.",
        profile.cpu_brand,
        profile.logical_cores,
        profile
            .physical_cores
            .map(|cores| cores.to_string())
            .unwrap_or_else(|| "?".to_string()),
        gib(profile.total_memory_bytes),
        profile.os_name.as_deref().unwrap_or("unknown"),
        profile.os_version.as_deref().unwrap_or(""),
        profile.architecture,
        if disks.is_empty() {
            "none detected".to_string()
        } else {
            disks.join(", ")
        }
    );
    let mut response = base(Intent::HardwareInfo, answer);
    response.evidence.push(format!(
        "total_memory_bytes={} logical_cores={} architecture={}",
        profile.total_memory_bytes, profile.logical_cores, profile.architecture
    ));
    response
}

fn activity_history(context: &AssistantContext) -> AssistantResponse {
    if context.recent_activity.is_empty() {
        return base(
            Intent::ActivityHistory,
            "No activity has been recorded. AISO stores only executable identity, resource use and duration - never content, keystrokes, screenshots or URLs.",
        );
    }
    let lines: Vec<String> = context
        .recent_activity
        .iter()
        .take(5)
        .map(|activity| {
            format!(
                "- {} foreground={} category={} duration={} ms at {}",
                activity.executable_name,
                activity.is_foreground,
                activity
                    .workload_category
                    .as_deref()
                    .unwrap_or("unclassified"),
                activity.duration_ms.unwrap_or(0),
                activity.observed_at_ms
            )
        })
        .collect();
    let mut response = base(
        Intent::ActivityHistory,
        format!(
            "Recent activity (identity and resources only):\n{}",
            lines.join("\n")
        ),
    );
    response.evidence = lines;
    response
}

fn explain_error(context: &AssistantContext) -> AssistantResponse {
    let failed: Vec<&ActionHistoryEntry> = context
        .recent_actions
        .iter()
        .filter(|entry| {
            let status = entry.status.to_lowercase();
            status.contains("fail") || status.contains("reject") || status.contains("rolled")
        })
        .take(3)
        .collect();

    if failed.is_empty() {
        return base(
            Intent::ExplainError,
            "No failed optimization attempts are recorded.",
        );
    }

    let lines: Vec<String> = failed
        .iter()
        .map(|entry| {
            format!(
                "- {} ({}): {}",
                entry.action_id, entry.status, entry.summary
            )
        })
        .collect();
    let mut response = base(
        Intent::ExplainError,
        format!(
            "Most recent unsuccessful attempts:\n{}\nA rollback means the change was undone automatically; a rejection means the safety controller refused it.",
            lines.join("\n")
        ),
    );
    response.evidence = lines;
    response
}

fn help() -> AssistantResponse {
    base(
        Intent::Help,
        "I can explain:\n- why the machine feels slow, CPU, memory or battery\n- hardware specs\n- recent optimizations and their errors\n- recorded activity\n- a suggested profile for a workload (\"optimize for coding\")\n\nI never execute commands or change settings; optimization actions go through the safety-gated optimizer.",
    )
}

fn unknown() -> AssistantResponse {
    let mut response = base(
        Intent::Unknown,
        "I don't understand that request, and I won't guess or run anything. I can explain system health (slow, CPU, memory, battery), hardware, recent optimizations, activity, or suggest a profile (\"optimize for coding\").",
    );
    response.suggestions = vec![
        "why is my laptop slow".to_string(),
        "analyze my ram usage".to_string(),
        "what did you optimize today".to_string(),
    ];
    response
}

#[cfg(test)]
mod tests {
    use super::*;
    use aiso_memory::NewActivity;
    use aiso_telemetry::{ProcessInfo, Snapshot};

    fn sample(id: i64, cpu: f32, used: u64, total: u64) -> StoredSample {
        StoredSample {
            id,
            snapshot: Snapshot {
                captured_at_ms: 1_000 * id,
                cpu_usage_pct: Some(cpu),
                memory_used_bytes: Some(used),
                memory_total_bytes: Some(total),
                disk_read_bytes_per_sec: Some(1_000),
                disk_write_bytes_per_sec: Some(2_000),
                battery_percent: Some(80),
                power_source: Some(PowerSource::Ac),
                thermal_celsius: Some(55.0),
                process_count: Some(120),
                max_process_cpu_pct: Some(45.0),
                top_processes: vec![ProcessInfo {
                    pid: 7,
                    name: "heavy.exe".to_string(),
                    cpu_usage_pct: Some(45.0),
                    memory_bytes: 512 * 1024 * 1024,
                }],
            },
        }
    }

    fn context() -> AssistantContext {
        AssistantContext {
            hardware: Some(HardwareProfile {
                cpu_brand: "Test CPU".to_string(),
                physical_cores: Some(4),
                logical_cores: 8,
                total_memory_bytes: 16 * 1024 * 1024 * 1024,
                os_name: Some("Windows".to_string()),
                os_version: Some("11".to_string()),
                architecture: "x86_64".to_string(),
                disks: vec![],
            }),
            recent_samples: vec![sample(
                2,
                92.0,
                14 * 1024 * 1024 * 1024,
                16 * 1024 * 1024 * 1024,
            )],
            recent_actions: vec![ActionHistoryEntry {
                action_id: "self.sampling_interval".to_string(),
                status: "rolled_back".to_string(),
                recorded_at_ms: 5_000,
                summary: "verification failed; rolled back".to_string(),
            }],
            recent_activity: vec![],
            paused: false,
        }
    }

    #[test]
    fn why_slow_cites_recorded_metrics() {
        let response = Assistant::ask("why is my laptop slow", &context());
        assert_eq!(response.intent, Intent::WhySlow);
        assert!(response.answer.contains("CPU is saturated"));
        assert!(response.answer.contains("#2"));
        assert!(response.evidence[0].contains("sample #2"));
        assert!(response.evidence[0].contains("cpu=92.0%"));
    }

    #[test]
    fn missing_data_is_admitted_not_invented() {
        let empty = AssistantContext::default();
        for question in [
            "why is my laptop slow",
            "analyze my ram",
            "show cpu",
            "why is my battery draining",
        ] {
            let response = Assistant::ask(question, &empty);
            assert!(
                response.answer.contains("no") && response.answer.contains("recorded"),
                "{}",
                response.answer
            );
            assert!(response.evidence.is_empty());
        }
    }

    #[test]
    fn memory_answer_includes_usage() {
        let response = Assistant::ask("analyze my ram usage", &context());
        assert_eq!(response.intent, Intent::AnalyzeMemory);
        assert!(response.answer.contains("14.0 GiB of 16.0 GiB"));
        assert!(response.answer.contains("pressure"));
        assert!(response.evidence[0].contains("memory="));
    }

    #[test]
    fn cpu_answer_includes_process_information() {
        let response = Assistant::ask("show cpu bottlenecks", &context());
        assert_eq!(response.intent, Intent::AnalyzeCpu);
        assert!(response.answer.contains("92.0%"));
        assert!(response.answer.contains("120 processes"));
        assert!(response.answer.contains("saturated"));
    }

    #[test]
    fn battery_answer_distinguishes_ac_from_battery() {
        let response = Assistant::ask("why is my battery draining", &context());
        assert_eq!(response.intent, Intent::WhyBattery);
        assert!(response.answer.contains("AC power"));
        assert!(response.answer.contains("cannot name a culprit"));
    }

    #[test]
    fn optimize_for_recommends_without_acting() {
        let response = Assistant::ask("optimize for coding", &context());
        assert_eq!(
            response.intent,
            Intent::OptimizeFor(WorkloadCategory::Development)
        );
        assert!(response.answer.contains("recommendation only"));
        assert!(response.answer.contains("never change settings"));
        assert!(
            response
                .evidence
                .iter()
                .any(|line| line.contains("hardware class"))
        );
    }

    #[test]
    fn optimization_history_is_listed() {
        let response = Assistant::ask("what did you optimize today", &context());
        assert_eq!(response.intent, Intent::WhatOptimized);
        assert!(response.answer.contains("self.sampling_interval"));
        assert!(response.answer.contains("rolled_back"));

        let empty = Assistant::ask("what did you optimize today", &AssistantContext::default());
        assert!(empty.answer.contains("No optimization attempts"));
    }

    #[test]
    fn error_explanation_uses_failed_entries() {
        let response = Assistant::ask("why did the last optimization fail", &context());
        assert_eq!(response.intent, Intent::ExplainError);
        assert!(response.answer.contains("self.sampling_interval"));
        assert!(response.answer.contains("rolled_back"));

        let clean = Assistant::ask("any errors", &AssistantContext::default());
        assert!(clean.answer.contains("No failed optimization attempts"));
    }

    #[doc = "Restore and pause must refuse to act."]
    #[test]
    fn acting_intents_refuse_and_explain() {
        let restore = Assistant::ask("restore previous settings", &context());
        assert!(restore.answer.contains("Nothing was changed"));
        assert!(restore.answer.contains("cannot roll back"));

        let pause = Assistant::ask("pause optimization", &context());
        assert!(pause.answer.contains("Nothing was changed"));

        let paused = Assistant::ask(
            "pause optimization",
            &AssistantContext {
                paused: true,
                ..AssistantContext::default()
            },
        );
        assert!(paused.answer.contains("already paused"));
    }

    #[test]
    fn hardware_info_describes_the_machine() {
        let response = Assistant::ask("show hardware specs", &context());
        assert_eq!(response.intent, Intent::HardwareInfo);
        assert!(response.answer.contains("Test CPU"));
        assert!(response.answer.contains("16.0 GiB"));

        let missing = Assistant::ask("show hardware specs", &AssistantContext::default());
        assert!(missing.answer.contains("unavailable"));
    }

    #[test]
    fn activity_history_is_privacy_scoped() {
        let empty = Assistant::ask("what apps did you see", &AssistantContext::default());
        assert!(empty.answer.contains("never content"));

        let mut with_activity = AssistantContext::default();
        with_activity.recent_activity.push(ActivityRecord {
            id: 1,
            observed_at_ms: 10,
            executable_name: "code.exe".to_string(),
            is_foreground: true,
            workload_category: Some("development".to_string()),
            duration_ms: Some(5_000),
            cpu_usage_pct: Some(3.0),
            memory_used_bytes: Some(1024),
        });
        let response = Assistant::ask("activity", &with_activity);
        assert!(response.answer.contains("code.exe"));
        assert!(response.answer.contains("development"));
    }

    #[test]
    fn help_and_unknown_are_safe() {
        let help = Assistant::ask("what can you do", &context());
        assert_eq!(help.intent, Intent::Help);
        assert!(help.answer.contains("never execute commands"));

        let unknown = Assistant::ask("format my hard drive", &context());
        assert_eq!(unknown.intent, Intent::Unknown);
        assert!(unknown.answer.contains("won't guess or run anything"));
        assert!(!unknown.suggestions.is_empty());
    }

    #[test]
    fn new_activity_type_is_available_to_callers() {
        // The context uses the memory crate's activity type; construct one.
        let activity = NewActivity {
            observed_at_ms: 1,
            executable_name: "app.exe".to_string(),
            ..NewActivity::default()
        };
        assert_eq!(activity.executable_name, "app.exe");
    }
}
