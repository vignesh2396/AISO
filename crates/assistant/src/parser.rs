//! Deterministic command parser.
//!
//! No model, no fuzzy matching: lowercase tokens and fixed keyword groups.
//! Anything not recognized becomes [`Intent::Unknown`], which the responder
//! answers safely.

use aiso_workload::WorkloadCategory;

/// What the user is asking for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Intent {
    /// Why does the machine feel slow?
    WhySlow,
    /// How is memory doing?
    AnalyzeMemory,
    /// How is the CPU doing?
    AnalyzeCpu,
    /// Why is the battery draining?
    WhyBattery,
    /// Suggest a profile for a workload.
    OptimizeFor(WorkloadCategory),
    /// What was optimized recently?
    WhatOptimized,
    /// Undo the last change (never executed by the assistant).
    RestorePrevious,
    /// Pause optimization (never executed by the assistant).
    PauseOptimization,
    /// Describe the machine.
    HardwareInfo,
    /// What applications were observed?
    ActivityHistory,
    /// Explain a recent failure.
    ExplainError,
    /// What can the assistant do?
    Help,
    /// Not understood.
    Unknown,
}

impl Intent {
    /// Stable label used in responses and tests.
    pub fn label(&self) -> &'static str {
        match self {
            Self::WhySlow => "why_slow",
            Self::AnalyzeMemory => "analyze_memory",
            Self::AnalyzeCpu => "analyze_cpu",
            Self::WhyBattery => "why_battery",
            Self::OptimizeFor(_) => "optimize_for",
            Self::WhatOptimized => "what_optimized",
            Self::RestorePrevious => "restore_previous",
            Self::PauseOptimization => "pause_optimization",
            Self::HardwareInfo => "hardware_info",
            Self::ActivityHistory => "activity_history",
            Self::ExplainError => "explain_error",
            Self::Help => "help",
            Self::Unknown => "unknown",
        }
    }
}

/// Classifies a free-text request.
pub fn parse(input: &str) -> Intent {
    let text = input.to_lowercase();
    let words: Vec<&str> = text
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .collect();
    let has = |needles: &[&str]| words.iter().any(|word| needles.contains(word));
    let contains = |needle: &str| text.contains(needle);

    if contains("optimize for") || contains("optimise for") {
        return match workload_from(&words) {
            Some(workload) => Intent::OptimizeFor(workload),
            None => Intent::Unknown,
        };
    }
    if has(&["slow", "slowness", "laggy", "lag", "stutter", "sluggish"]) {
        return Intent::WhySlow;
    }
    if has(&["ram", "memory"]) {
        return Intent::AnalyzeMemory;
    }
    if has(&["cpu", "processor", "cores"]) {
        return Intent::AnalyzeCpu;
    }
    if has(&["battery", "drain", "draining", "charge", "charging"]) {
        return Intent::WhyBattery;
    }
    if has(&[
        "error", "errors", "fail", "fails", "failed", "failure", "crash", "crashed",
    ]) {
        return Intent::ExplainError;
    }
    if has(&["restore", "rollback", "revert", "undo"]) {
        return Intent::RestorePrevious;
    }
    if has(&["pause", "stop", "halt"]) {
        return Intent::PauseOptimization;
    }
    if contains("what did you optimize")
        || contains("what have you optimized")
        || contains("what did you do")
        || has(&["optimized", "optimizations", "optimization"])
    {
        return Intent::WhatOptimized;
    }
    if has(&["hardware", "specs", "spec", "computer", "machine"]) {
        return Intent::HardwareInfo;
    }
    if has(&["activity", "activities", "apps", "applications"]) {
        return Intent::ActivityHistory;
    }
    if has(&["help", "commands", "capabilities"]) || contains("what can you do") {
        return Intent::Help;
    }
    Intent::Unknown
}

fn workload_from(words: &[&str]) -> Option<WorkloadCategory> {
    let has = |needles: &[&str]| words.iter().any(|word| needles.contains(word));

    if has(&[
        "coding",
        "code",
        "develop",
        "development",
        "compile",
        "compiling",
        "programming",
        "build",
        "building",
    ]) {
        Some(WorkloadCategory::Development)
    } else if has(&["gaming", "game", "games"]) {
        Some(WorkloadCategory::Gaming)
    } else if has(&["office", "documents", "document", "excel", "word", "email"]) {
        Some(WorkloadCategory::Office)
    } else if has(&["meeting", "meetings", "call", "zoom", "teams"]) {
        Some(WorkloadCategory::Meeting)
    } else if has(&["browsing", "browser", "web"]) {
        Some(WorkloadCategory::Browsing)
    } else if has(&["media", "video", "music", "streaming"]) {
        Some(WorkloadCategory::Media)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognizes_the_documented_examples() {
        assert_eq!(parse("Why is my laptop slow?"), Intent::WhySlow);
        assert_eq!(parse("Analyze my RAM usage."), Intent::AnalyzeMemory);
        assert_eq!(
            parse("Optimize for coding."),
            Intent::OptimizeFor(WorkloadCategory::Development)
        );
        assert_eq!(parse("Show CPU bottlenecks."), Intent::AnalyzeCpu);
        assert_eq!(parse("Why is my battery draining?"), Intent::WhyBattery);
        assert_eq!(parse("What did you optimize today?"), Intent::WhatOptimized);
        assert_eq!(parse("Restore previous settings."), Intent::RestorePrevious);
        assert_eq!(parse("Pause optimization."), Intent::PauseOptimization);
    }

    #[test]
    fn is_case_and_punctuation_insensitive() {
        assert_eq!(parse("  WHY IS MY LAPTOP SLOW?! "), Intent::WhySlow);
        assert_eq!(parse("analyze my ram"), Intent::AnalyzeMemory);
    }

    #[test]
    fn maps_workload_keywords() {
        for (phrase, expected) in [
            ("optimize for gaming", WorkloadCategory::Gaming),
            ("optimize for meetings", WorkloadCategory::Meeting),
            ("optimize for browsing", WorkloadCategory::Browsing),
            ("optimize for video", WorkloadCategory::Media),
            ("optimize for office work", WorkloadCategory::Office),
        ] {
            assert_eq!(parse(phrase), Intent::OptimizeFor(expected), "{phrase}");
        }
    }

    #[test]
    fn unknown_workload_is_unknown_not_a_guess() {
        assert_eq!(
            parse("optimize for underwater basket weaving"),
            Intent::Unknown
        );
    }

    #[test]
    fn unsupported_text_fails_safely() {
        assert_eq!(parse("format my hard drive"), Intent::Unknown);
        assert_eq!(parse(""), Intent::Unknown);
        assert_eq!(parse("rm -rf /"), Intent::Unknown);
    }

    #[test]
    fn other_intents_are_recognized() {
        assert_eq!(parse("show hardware specs"), Intent::HardwareInfo);
        assert_eq!(parse("what apps did you see"), Intent::ActivityHistory);
        assert_eq!(
            parse("why did the last optimization fail"),
            Intent::ExplainError
        );
        assert_eq!(parse("help"), Intent::Help);
        assert_eq!(parse("what can you do"), Intent::Help);
    }

    #[test]
    fn labels_are_stable() {
        assert_eq!(Intent::WhySlow.label(), "why_slow");
        assert_eq!(Intent::Unknown.label(), "unknown");
    }
}
