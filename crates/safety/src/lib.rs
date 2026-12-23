//! Deterministic safety controller for AISO.
//!
//! The controller depends on nothing but plain facts: it never imports the
//! learning engine, the registry or the executor. A learned policy can only
//! *propose* an action; [`evaluate`] decides whether it may run. The decision is
//! explainable: every blocker is reported with a reason.

use serde::{Deserialize, Serialize};

/// Operating modes, from most restrictive to most autonomous.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OperatingMode {
    /// Observe and recommend only; nothing is applied.
    ObserveOnly,
    /// Actions run only with explicit user approval.
    Assisted,
    /// Low-risk, reversible actions may run without approval, but only after
    /// the build has been separately authorized for autonomy.
    AutonomousSafe,
}

impl OperatingMode {
    /// Stable label used in the CLI and audit records.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::ObserveOnly => "observe_only",
            Self::Assisted => "assisted",
            Self::AutonomousSafe => "autonomous_safe",
        }
    }

    /// Parses a mode label; `None` for unknown values.
    pub fn from_label(label: &str) -> Option<Self> {
        match label {
            "observe_only" | "observe" => Some(Self::ObserveOnly),
            "assisted" => Some(Self::Assisted),
            "autonomous_safe" | "autonomous" => Some(Self::AutonomousSafe),
            _ => None,
        }
    }
}

/// How much damage an action could do if it went wrong.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RiskLevel {
    /// Reversible, self-scoped or otherwise harmless.
    Low,
    /// Reversible but user-visible.
    Medium,
    /// Can affect system stability or security.
    High,
}

/// OS privilege an action needs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Permission {
    /// Works as the logged-in user (AISO's default).
    StandardUser,
    /// Needs administrator rights. Never executed by this build.
    Administrator,
}

/// System surfaces an action can touch.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Capability {
    /// Reads state only.
    ReadOnly,
    /// Changes AISO's own behavior.
    SelfConfig,
    /// Selects an existing OS power profile.
    PowerProfile,
    /// Terminates or suspends processes.
    ProcessControl,
    /// Starts, stops or reconfigures Windows services.
    ServiceControl,
    /// Changes Defender, firewall or update settings.
    SecuritySettings,
    /// Drivers, kernel scheduler or boot settings.
    KernelSettings,
    /// Deletes or rewrites files.
    FileSystem,
    /// Talks to the network.
    Network,
    /// Runs generated code.
    CodeExecution,
}

impl Capability {
    /// Capabilities this build may ever execute.
    ///
    /// Everything else is denied in every mode, with or without approval,
    /// regardless of what a learned policy prefers.
    pub fn is_allowed(self) -> bool {
        matches!(self, Self::ReadOnly | Self::SelfConfig | Self::PowerProfile)
    }

    /// Stable label used in reasons and audit records.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::ReadOnly => "read_only",
            Self::SelfConfig => "self_config",
            Self::PowerProfile => "power_profile",
            Self::ProcessControl => "process_control",
            Self::ServiceControl => "service_control",
            Self::SecuritySettings => "security_settings",
            Self::KernelSettings => "kernel_settings",
            Self::FileSystem => "file_system",
            Self::Network => "network",
            Self::CodeExecution => "code_execution",
        }
    }
}

/// Windows versions an action supports.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OsSupport {
    /// Windows 10 and later.
    Windows10Plus,
}

/// Static description of an optimization action.
///
/// Every executable capability must be registered with one of these; nothing
/// runs without a descriptor.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ActionDescriptor {
    /// Stable unique id, e.g. `self.sampling_interval`.
    pub id: String,
    /// Human-readable name.
    pub name: String,
    /// What the action does.
    pub description: String,
    /// Worst-case damage.
    pub risk: RiskLevel,
    /// Whether the action can be undone.
    pub reversible: bool,
    /// Privilege required.
    pub permission: Permission,
    /// Surfaces touched.
    pub capabilities: Vec<Capability>,
    /// Supported OS range.
    pub supported_os: OsSupport,
    /// Minimum time between two executions.
    pub cooldown_ms: i64,
    /// Execution timeout.
    pub timeout_ms: i64,
    /// Actions sharing this group cannot run at the same time.
    pub conflict_group: Option<String>,
    /// Whether the action only simulates its effect in this build.
    pub simulated: bool,
}

/// Facts the controller needs to decide. No action code runs to build it.
#[derive(Debug, Clone)]
pub struct SafetyContext<'a> {
    /// Current operating mode.
    pub mode: OperatingMode,
    /// Whether the user explicitly approved this specific action.
    pub user_approved: bool,
    /// Whether this build was authorized for autonomous operation.
    pub autonomy_authorized: bool,
    /// Current time.
    pub now_ms: i64,
    /// Last successful execution of this action, if any.
    pub last_executed_ms: Option<i64>,
    /// Another action in the same conflict group that is cooling down.
    pub conflicting_action: Option<&'a str>,
    /// Whether the action's own preconditions hold.
    pub preconditions_ok: bool,
    /// Whether the OS is supported.
    pub os_supported: bool,
    /// Whether this is a dry run (validate and report, change nothing).
    pub dry_run: bool,
}

/// Why an action was allowed, blocked or flagged.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SafetyReason {
    /// The action touches a surface this build never allows.
    ForbiddenCapability(String),
    /// The action would need administrator rights.
    ElevationRequired,
    /// The OS is outside the supported range.
    UnsupportedOs,
    /// The action's own preconditions do not hold.
    PreconditionsNotMet,
    /// The action ran too recently.
    CooldownActive {
        /// Milliseconds left before it may run again.
        remaining_ms: i64,
    },
    /// Another action in the same conflict group is cooling down.
    ConflictWith(String),
    /// OBSERVE_ONLY mode: nothing is applied.
    ObserveOnly,
    /// ASSISTED mode needs explicit approval.
    UserApprovalRequired,
    /// AUTONOMOUS_SAFE was requested but this build is not authorized.
    AutonomousNotAuthorized,
    /// Even in autonomous mode, only low-risk actions run.
    RiskTooHighForAutonomy(RiskLevel),
    /// Even in autonomous mode, the action must be reversible.
    IrreversibleAction,
    /// Informational: this was a dry run.
    DryRun,
}

impl SafetyReason {
    /// One-line human-readable explanation.
    pub fn message(&self) -> String {
        match self {
            Self::ForbiddenCapability(capability) => {
                format!("forbidden capability: {capability}")
            }
            Self::ElevationRequired => "requires administrator rights (not supported)".to_string(),
            Self::UnsupportedOs => "unsupported operating system".to_string(),
            Self::PreconditionsNotMet => "preconditions are not met".to_string(),
            Self::CooldownActive { remaining_ms } => {
                format!("cooldown active for another {remaining_ms} ms")
            }
            Self::ConflictWith(action) => format!("conflicts with {action}"),
            Self::ObserveOnly => "observe-only mode: nothing is applied".to_string(),
            Self::UserApprovalRequired => "explicit user approval required".to_string(),
            Self::AutonomousNotAuthorized => {
                "autonomous mode is not authorized in this build".to_string()
            }
            Self::RiskTooHighForAutonomy(risk) => {
                format!("risk {risk:?} is too high for autonomous execution")
            }
            Self::IrreversibleAction => "irreversible actions need a human".to_string(),
            Self::DryRun => "dry run: no change applied".to_string(),
        }
    }
}

/// Verdict of the controller.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SafetyDecision {
    /// Whether the action may run (or, for a dry run, may be simulated).
    pub allowed: bool,
    /// Whether the user must approve before execution.
    pub requires_user_approval: bool,
    /// Every reason collected, blockers and notes alike.
    pub reasons: Vec<SafetyReason>,
}

impl SafetyDecision {
    /// Reasons that blocked the action.
    pub fn blockers(&self) -> Vec<&SafetyReason> {
        self.reasons
            .iter()
            .filter(|reason| !matches!(reason, SafetyReason::DryRun))
            .filter(|reason| {
                // Approval-required is a blocker for execution, not an error.
                !matches!(reason, SafetyReason::UserApprovalRequired)
                    || !self.requires_user_approval
            })
            .collect()
    }

    /// One-line summary for the UI and audit log.
    pub fn summary(&self) -> String {
        if self.reasons.is_empty() {
            return "allowed".to_string();
        }
        self.reasons
            .iter()
            .map(SafetyReason::message)
            .collect::<Vec<_>>()
            .join("; ")
    }
}

/// Decides whether a proposed action may proceed.
///
/// The evaluation order is deliberate: non-negotiable checks run first and
/// apply to dry runs too; mode, cooldown and conflict checks only gate real
/// execution.
pub fn evaluate(descriptor: &ActionDescriptor, context: &SafetyContext<'_>) -> SafetyDecision {
    let mut reasons = Vec::new();
    let mut allowed = true;
    let mut requires_user_approval = false;

    for capability in &descriptor.capabilities {
        if !capability.is_allowed() {
            allowed = false;
            reasons.push(SafetyReason::ForbiddenCapability(
                capability.as_str().to_string(),
            ));
        }
    }
    if descriptor.permission == Permission::Administrator {
        allowed = false;
        reasons.push(SafetyReason::ElevationRequired);
    }
    if !context.os_supported {
        allowed = false;
        reasons.push(SafetyReason::UnsupportedOs);
    }
    if !context.preconditions_ok {
        allowed = false;
        reasons.push(SafetyReason::PreconditionsNotMet);
    }

    if context.dry_run {
        reasons.push(SafetyReason::DryRun);
    } else {
        match context.mode {
            OperatingMode::ObserveOnly => {
                allowed = false;
                reasons.push(SafetyReason::ObserveOnly);
            }
            OperatingMode::Assisted => {
                if !context.user_approved {
                    allowed = false;
                    requires_user_approval = true;
                    reasons.push(SafetyReason::UserApprovalRequired);
                }
            }
            OperatingMode::AutonomousSafe => {
                if !context.autonomy_authorized {
                    allowed = false;
                    reasons.push(SafetyReason::AutonomousNotAuthorized);
                } else {
                    if descriptor.risk != RiskLevel::Low {
                        allowed = false;
                        reasons.push(SafetyReason::RiskTooHighForAutonomy(descriptor.risk));
                    }
                    if !descriptor.reversible {
                        allowed = false;
                        reasons.push(SafetyReason::IrreversibleAction);
                    }
                }
            }
        }

        if let Some(last_executed_ms) = context.last_executed_ms {
            let remaining_ms = descriptor.cooldown_ms - (context.now_ms - last_executed_ms);
            if remaining_ms > 0 {
                allowed = false;
                reasons.push(SafetyReason::CooldownActive { remaining_ms });
            }
        }
        if let Some(conflicting) = context.conflicting_action {
            allowed = false;
            reasons.push(SafetyReason::ConflictWith(conflicting.to_string()));
        }
    }

    SafetyDecision {
        allowed,
        requires_user_approval,
        reasons,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn descriptor() -> ActionDescriptor {
        ActionDescriptor {
            id: "self.test".to_string(),
            name: "Test action".to_string(),
            description: "does nothing".to_string(),
            risk: RiskLevel::Low,
            reversible: true,
            permission: Permission::StandardUser,
            capabilities: vec![Capability::SelfConfig],
            supported_os: OsSupport::Windows10Plus,
            cooldown_ms: 1_000,
            timeout_ms: 5_000,
            conflict_group: Some("self".to_string()),
            simulated: false,
        }
    }

    fn context(mode: OperatingMode) -> SafetyContext<'static> {
        SafetyContext {
            mode,
            user_approved: false,
            autonomy_authorized: false,
            now_ms: 10_000,
            last_executed_ms: None,
            conflicting_action: None,
            preconditions_ok: true,
            os_supported: true,
            dry_run: false,
        }
    }

    #[test]
    fn observe_only_blocks_execution() {
        let decision = evaluate(&descriptor(), &context(OperatingMode::ObserveOnly));
        assert!(!decision.allowed);
        assert!(decision.reasons.contains(&SafetyReason::ObserveOnly));
    }

    #[test]
    fn assisted_requires_approval() {
        let decision = evaluate(&descriptor(), &context(OperatingMode::Assisted));
        assert!(!decision.allowed);
        assert!(decision.requires_user_approval);
        assert!(
            decision
                .reasons
                .contains(&SafetyReason::UserApprovalRequired)
        );

        let mut approved = context(OperatingMode::Assisted);
        approved.user_approved = true;
        assert!(evaluate(&descriptor(), &approved).allowed);
    }

    #[test]
    fn autonomous_needs_authorization() {
        let decision = evaluate(&descriptor(), &context(OperatingMode::AutonomousSafe));
        assert!(!decision.allowed);
        assert!(
            decision
                .reasons
                .contains(&SafetyReason::AutonomousNotAuthorized)
        );

        let mut authorized = context(OperatingMode::AutonomousSafe);
        authorized.autonomy_authorized = true;
        assert!(evaluate(&descriptor(), &authorized).allowed);
    }

    #[test]
    fn autonomous_rejects_medium_risk_and_irreversible() {
        let mut authorized = context(OperatingMode::AutonomousSafe);
        authorized.autonomy_authorized = true;

        let mut risky = descriptor();
        risky.risk = RiskLevel::Medium;
        assert!(!evaluate(&risky, &authorized).allowed);

        let mut irreversible = descriptor();
        irreversible.reversible = false;
        assert!(!evaluate(&irreversible, &authorized).allowed);
    }

    #[test]
    fn forbidden_capabilities_are_blocked_even_with_approval_and_dry_run() {
        let mut dangerous = descriptor();
        dangerous.capabilities = vec![Capability::SecuritySettings];

        let mut approved = context(OperatingMode::Assisted);
        approved.user_approved = true;
        assert!(!evaluate(&dangerous, &approved).allowed);

        let mut dry_run = context(OperatingMode::AutonomousSafe);
        dry_run.autonomy_authorized = true;
        dry_run.dry_run = true;
        let decision = evaluate(&dangerous, &dry_run);
        assert!(!decision.allowed);
        assert!(
            decision
                .reasons
                .contains(&SafetyReason::ForbiddenCapability(
                    "security_settings".into()
                ))
        );
    }

    #[test]
    fn administrator_actions_are_blocked() {
        let mut admin = descriptor();
        admin.permission = Permission::Administrator;
        assert!(!evaluate(&admin, &context(OperatingMode::AutonomousSafe)).allowed);
    }

    #[test]
    fn unsupported_os_and_preconditions_block() {
        let mut ctx = context(OperatingMode::ObserveOnly);
        ctx.os_supported = false;
        ctx.preconditions_ok = false;
        let decision = evaluate(&descriptor(), &ctx);
        assert!(decision.reasons.contains(&SafetyReason::UnsupportedOs));
        assert!(
            decision
                .reasons
                .contains(&SafetyReason::PreconditionsNotMet)
        );
    }

    #[test]
    fn cooldown_reports_remaining_time() {
        let mut ctx = context(OperatingMode::Assisted);
        ctx.user_approved = true;
        ctx.last_executed_ms = Some(9_500);

        let decision = evaluate(&descriptor(), &ctx);

        assert!(!decision.allowed);
        assert!(
            decision
                .reasons
                .contains(&SafetyReason::CooldownActive { remaining_ms: 500 })
        );
    }

    #[test]
    fn expired_cooldown_allows_execution() {
        let mut ctx = context(OperatingMode::Assisted);
        ctx.user_approved = true;
        ctx.last_executed_ms = Some(8_000);
        assert!(evaluate(&descriptor(), &ctx).allowed);
    }

    #[test]
    fn conflict_blocks_execution() {
        let mut ctx = context(OperatingMode::Assisted);
        ctx.user_approved = true;
        ctx.conflicting_action = Some("self.other");
        let decision = evaluate(&descriptor(), &ctx);
        assert!(!decision.allowed);
        assert!(
            decision
                .reasons
                .contains(&SafetyReason::ConflictWith("self.other".into()))
        );
    }

    #[test]
    fn dry_run_is_allowed_in_observe_mode_without_approval() {
        let mut ctx = context(OperatingMode::ObserveOnly);
        ctx.dry_run = true;
        let decision = evaluate(&descriptor(), &ctx);
        assert!(decision.allowed);
        assert!(!decision.requires_user_approval);
        assert!(decision.reasons.contains(&SafetyReason::DryRun));
    }

    #[test]
    fn mode_labels_roundtrip() {
        for mode in [
            OperatingMode::ObserveOnly,
            OperatingMode::Assisted,
            OperatingMode::AutonomousSafe,
        ] {
            assert_eq!(OperatingMode::from_label(mode.as_str()), Some(mode));
        }
        assert_eq!(OperatingMode::from_label("root"), None);
    }
}
