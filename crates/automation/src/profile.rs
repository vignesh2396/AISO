//! Hardware/workload/battery/thermal-aware profile selection.

use aiso_policy::OptimizationProfile;
use aiso_workload::WorkloadCategory;
use serde::{Deserialize, Serialize};

/// Coarse hardware class used to scale ambition.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HardwareClass {
    /// 4-8 GB or very few cores: be gentle.
    LowMemory,
    /// Typical 8-16 GB machine.
    Mainstream,
    /// 24 GB+ and 8+ cores.
    HighPerformance,
}

impl HardwareClass {
    /// Classifies a machine from installed memory and logical cores.
    pub fn from_specs(total_memory_bytes: u64, logical_cores: usize) -> Self {
        const GIB: u64 = 1024 * 1024 * 1024;
        if total_memory_bytes < 6 * GIB || logical_cores <= 2 {
            Self::LowMemory
        } else if total_memory_bytes >= 24 * GIB && logical_cores >= 8 {
            Self::HighPerformance
        } else {
            Self::Mainstream
        }
    }

    /// Stable label.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::LowMemory => "low_memory",
            Self::Mainstream => "mainstream",
            Self::HighPerformance => "high_performance",
        }
    }
}

/// Everything the automation engine may look at when choosing a profile.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Observation {
    /// Hardware capability class.
    pub hardware: HardwareClass,
    /// Currently detected workload.
    pub workload: WorkloadCategory,
    /// Battery charge, when known.
    pub battery_percent: Option<u8>,
    /// Whether the machine is on battery.
    pub on_battery: bool,
    /// Hottest sensor reading, when known.
    pub thermal_celsius: Option<f32>,
}

/// User-controlled constraints.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UserPreferences {
    /// Explicit profile request, if any.
    pub preferred_profile: Option<OptimizationProfile>,
    /// Whether the aggressive profile may run on battery.
    pub allow_aggressive_on_battery: bool,
    /// Temperature at which AISO always backs off.
    pub thermal_limit_c: f32,
}

impl Default for UserPreferences {
    fn default() -> Self {
        Self {
            preferred_profile: None,
            allow_aggressive_on_battery: false,
            thermal_limit_c: 80.0,
        }
    }
}

/// Chosen profile plus the reasons for it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProfileDecision {
    /// Profile to run.
    pub profile: OptimizationProfile,
    /// Why, in plain language.
    pub reasons: Vec<String>,
}

/// Chooses a profile from context and preferences.
///
/// Hard limits (thermal, low battery) always win, even over an explicit user
/// preference. Preferences shape the choice inside those limits.
pub fn choose_profile(observation: &Observation, preferences: &UserPreferences) -> ProfileDecision {
    let mut reasons = Vec::new();

    if let Some(thermal) = observation.thermal_celsius
        && thermal >= preferences.thermal_limit_c
    {
        return ProfileDecision {
            profile: OptimizationProfile::Conservative,
            reasons: vec![format!(
                "thermal {thermal:.1} C is at/above the {:.1} C limit",
                preferences.thermal_limit_c
            )],
        };
    }

    let mut profile = if let Some(preferred) = preferences.preferred_profile {
        reasons.push(format!("user preference: {}", preferred.as_str()));
        preferred
    } else {
        let chosen = match observation.workload {
            WorkloadCategory::Gaming | WorkloadCategory::Development
                if observation.hardware == HardwareClass::HighPerformance
                    && (!observation.on_battery || preferences.allow_aggressive_on_battery) =>
            {
                OptimizationProfile::Aggressive
            }
            WorkloadCategory::Idle | WorkloadCategory::Unknown | WorkloadCategory::Background => {
                OptimizationProfile::Conservative
            }
            _ => OptimizationProfile::Balanced,
        };
        reasons.push(format!(
            "workload {} on {} hardware",
            observation.workload.as_str(),
            observation.hardware.as_str()
        ));
        chosen
    };

    if observation.on_battery {
        let low_battery = observation
            .battery_percent
            .map(|percent| percent < 30)
            .unwrap_or(false);

        if profile == OptimizationProfile::Aggressive && !preferences.allow_aggressive_on_battery {
            profile = OptimizationProfile::Balanced;
            reasons.push("battery: aggressive profile not allowed".to_string());
        }
        if low_battery && profile != OptimizationProfile::Conservative {
            profile = OptimizationProfile::Conservative;
            reasons.push("battery below 30%: conserving".to_string());
        }
    }

    ProfileDecision { profile, reasons }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn observation() -> Observation {
        Observation {
            hardware: HardwareClass::Mainstream,
            workload: WorkloadCategory::Browsing,
            battery_percent: Some(90),
            on_battery: false,
            thermal_celsius: Some(50.0),
        }
    }

    #[test]
    fn hardware_classes_follow_specs() {
        let gib = 1024 * 1024 * 1024;
        assert_eq!(
            HardwareClass::from_specs(4 * gib, 2),
            HardwareClass::LowMemory
        );
        assert_eq!(
            HardwareClass::from_specs(16 * gib, 8),
            HardwareClass::Mainstream
        );
        assert_eq!(
            HardwareClass::from_specs(32 * gib, 12),
            HardwareClass::HighPerformance
        );
    }

    #[test]
    fn thermal_limit_always_wins() {
        let hot = Observation {
            thermal_celsius: Some(85.0),
            ..observation()
        };
        let preferences = UserPreferences {
            preferred_profile: Some(OptimizationProfile::Aggressive),
            thermal_limit_c: 80.0,
            ..UserPreferences::default()
        };
        let decision = choose_profile(&hot, &preferences);
        assert_eq!(decision.profile, OptimizationProfile::Conservative);
        assert!(decision.reasons[0].contains("thermal"));
    }

    #[test]
    fn high_end_gaming_goes_aggressive_on_ac() {
        let gaming = Observation {
            hardware: HardwareClass::HighPerformance,
            workload: WorkloadCategory::Gaming,
            ..observation()
        };
        let decision = choose_profile(&gaming, &UserPreferences::default());
        assert_eq!(decision.profile, OptimizationProfile::Aggressive);
    }

    #[test]
    fn aggressive_is_downgraded_on_battery() {
        let gaming = Observation {
            hardware: HardwareClass::HighPerformance,
            workload: WorkloadCategory::Gaming,
            on_battery: true,
            battery_percent: Some(70),
            ..observation()
        };
        let decision = choose_profile(&gaming, &UserPreferences::default());
        assert_eq!(decision.profile, OptimizationProfile::Balanced);

        let allowed = UserPreferences {
            allow_aggressive_on_battery: true,
            ..UserPreferences::default()
        };
        assert_eq!(
            choose_profile(&gaming, &allowed).profile,
            OptimizationProfile::Aggressive
        );
    }

    #[test]
    fn low_battery_forces_conservative() {
        let low = Observation {
            on_battery: true,
            battery_percent: Some(15),
            ..observation()
        };
        let preferences = UserPreferences {
            preferred_profile: Some(OptimizationProfile::Aggressive),
            allow_aggressive_on_battery: true,
            ..UserPreferences::default()
        };
        assert_eq!(
            choose_profile(&low, &preferences).profile,
            OptimizationProfile::Conservative
        );
    }

    #[test]
    fn idle_and_unknown_stay_conservative() {
        for workload in [WorkloadCategory::Idle, WorkloadCategory::Unknown] {
            let idle = Observation {
                workload,
                ..observation()
            };
            assert_eq!(
                choose_profile(&idle, &UserPreferences::default()).profile,
                OptimizationProfile::Conservative
            );
        }
    }

    #[test]
    fn explicit_preference_is_respected_when_safe() {
        let preferences = UserPreferences {
            preferred_profile: Some(OptimizationProfile::Aggressive),
            ..UserPreferences::default()
        };
        let decision = choose_profile(&observation(), &preferences);
        assert_eq!(decision.profile, OptimizationProfile::Aggressive);
        assert!(decision.reasons[0].contains("user preference"));
    }
}
