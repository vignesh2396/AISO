//! End-to-end safety flow: propose -> gate -> apply/refuse/rollback -> audit.

use aiso_memory::Store;
use aiso_optimizer::{
    ActionError, ActionOutcome, ActionRegistry, AuditStatus, InMemoryAudit, OptimizationAction,
    OptimizationState, Optimizer, OptimizerError, SqliteAudit, default_registry,
};
use aiso_safety::{ActionDescriptor, Capability, OperatingMode, OsSupport, Permission, RiskLevel};
use serde_json::{Value, json};

fn optimizer<'a>(audit: &'a InMemoryAudit, mode: OperatingMode) -> Optimizer<'a> {
    Optimizer::new(default_registry(), mode, audit)
}

#[test]
fn observe_only_refuses_and_audits() {
    let audit = InMemoryAudit::new();
    let mut opt = optimizer(&audit, OperatingMode::ObserveOnly);

    let proposal = opt
        .propose(
            "self.sampling_interval",
            &json!({ "seconds": 10 }),
            false,
            false,
        )
        .expect("propose");
    assert!(!proposal.decision.allowed);

    let report = opt.execute(&proposal, false).expect("execute");

    assert_eq!(report.entry.status, AuditStatus::ObserveOnly);
    assert_eq!(opt.state().sampling_interval_secs, 5, "nothing applied");
    assert_eq!(audit.entries().len(), 1, "refusal is audited too");
}

#[test]
fn assisted_needs_approval_then_applies() {
    let audit = InMemoryAudit::new();
    let mut opt = optimizer(&audit, OperatingMode::Assisted);

    let unapproved = opt
        .propose(
            "self.sampling_interval",
            &json!({ "seconds": 10 }),
            false,
            false,
        )
        .expect("propose");
    let report = opt.execute(&unapproved, false).expect("execute");
    assert_eq!(report.entry.status, AuditStatus::PendingApproval);
    assert_eq!(opt.state().sampling_interval_secs, 5);

    let approved = opt
        .propose(
            "self.sampling_interval",
            &json!({ "seconds": 10 }),
            true,
            false,
        )
        .expect("propose");
    let report = opt.execute(&approved, false).expect("execute");
    assert_eq!(report.entry.status, AuditStatus::Executed);
    assert_eq!(opt.state().sampling_interval_secs, 10);
}

#[test]
fn dry_run_validates_without_applying() {
    let audit = InMemoryAudit::new();
    let mut opt = optimizer(&audit, OperatingMode::ObserveOnly);

    let proposal = opt
        .propose(
            "self.sampling_interval",
            &json!({ "seconds": 30 }),
            false,
            true,
        )
        .expect("propose");
    assert!(
        proposal.decision.allowed,
        "dry run is allowed in observe mode"
    );

    let report = opt.execute(&proposal, true).expect("execute");

    assert_eq!(report.entry.status, AuditStatus::DryRun);
    assert_eq!(opt.state().sampling_interval_secs, 5);
}

#[test]
fn cooldown_blocks_a_second_execution() {
    let audit = InMemoryAudit::new();
    let mut opt = optimizer(&audit, OperatingMode::Assisted);

    let first = opt
        .propose(
            "self.sampling_interval",
            &json!({ "seconds": 10 }),
            true,
            false,
        )
        .expect("propose");
    assert_eq!(
        opt.execute(&first, false).expect("execute").entry.status,
        AuditStatus::Executed
    );

    let second = opt
        .propose(
            "self.sampling_interval",
            &json!({ "seconds": 20 }),
            true,
            false,
        )
        .expect("propose");
    assert!(!second.decision.allowed, "cooldown must block");
    assert!(second.decision.summary().contains("cooldown"));

    let report = opt.execute(&second, false).expect("execute");
    assert_eq!(report.entry.status, AuditStatus::Rejected);
    assert_eq!(opt.state().sampling_interval_secs, 10);
}

#[test]
fn conflict_blocks_actions_in_the_same_group() {
    let audit = InMemoryAudit::new();
    let mut opt = optimizer(&audit, OperatingMode::Assisted);

    let sampling = opt
        .propose(
            "self.sampling_interval",
            &json!({ "seconds": 10 }),
            true,
            false,
        )
        .expect("propose");
    opt.execute(&sampling, false).expect("execute");

    let defer = opt
        .propose("self.defer_analysis", &json!({ "minutes": 5 }), true, false)
        .expect("propose");

    assert!(!defer.decision.allowed);
    assert!(defer.decision.summary().contains("conflicts with"));
}

#[test]
fn unknown_action_is_rejected() {
    let audit = InMemoryAudit::new();
    let opt = optimizer(&audit, OperatingMode::Assisted);
    let err = opt
        .propose("system.disable_defender", &json!({}), true, false)
        .expect_err("not registered");
    assert!(matches!(err, OptimizerError::UnknownAction(_)));
}

#[test]
fn invalid_parameters_fail_before_safety() {
    let audit = InMemoryAudit::new();
    let opt = optimizer(&audit, OperatingMode::Assisted);
    let err = opt
        .propose(
            "self.sampling_interval",
            &json!({ "seconds": 0 }),
            true,
            false,
        )
        .expect_err("invalid");
    assert!(matches!(
        err,
        OptimizerError::Action(ActionError::InvalidParams(_))
    ));
}

#[test]
fn manual_rollback_restores_state_and_audits() {
    let audit = InMemoryAudit::new();
    let mut opt = optimizer(&audit, OperatingMode::Assisted);

    let proposal = opt
        .propose(
            "self.sampling_interval",
            &json!({ "seconds": 10 }),
            true,
            false,
        )
        .expect("propose");
    let executed = opt.execute(&proposal, false).expect("execute");
    assert_eq!(opt.state().sampling_interval_secs, 10);

    let rolled_back = opt.rollback(&executed).expect("rollback");

    assert_eq!(rolled_back.entry.status, AuditStatus::RolledBack);
    assert_eq!(opt.state().sampling_interval_secs, 5);
    assert_eq!(audit.entries().len(), 2);
}

#[test]
fn rollback_without_applied_outcome_fails() {
    let audit = InMemoryAudit::new();
    let mut opt = optimizer(&audit, OperatingMode::ObserveOnly);
    let proposal = opt
        .propose(
            "self.sampling_interval",
            &json!({ "seconds": 10 }),
            false,
            false,
        )
        .expect("propose");
    let report = opt.execute(&proposal, false).expect("execute");

    assert!(matches!(
        opt.rollback(&report),
        Err(OptimizerError::NothingToRollback)
    ));
}

#[test]
fn simulated_action_is_marked_in_the_audit() {
    let audit = InMemoryAudit::new();
    let mut opt = optimizer(&audit, OperatingMode::Assisted);

    let proposal = opt
        .propose(
            "power.plan.switch",
            &json!({ "plan": "balanced" }),
            true,
            false,
        )
        .expect("propose");
    let report = opt.execute(&proposal, false).expect("execute");

    assert_eq!(report.entry.status, AuditStatus::Executed);
    assert!(report.entry.simulated, "audit must say it was simulated");
    assert_eq!(opt.state().power_plan, "balanced");
}

#[test]
fn persisted_audit_enforces_cooldown_across_instances() {
    let store = Store::open_in_memory().expect("store");
    let audit = SqliteAudit::new(&store);

    {
        let mut opt = Optimizer::new(default_registry(), OperatingMode::Assisted, &audit);
        let proposal = opt
            .propose(
                "self.sampling_interval",
                &json!({ "seconds": 10 }),
                true,
                false,
            )
            .expect("propose");
        assert_eq!(
            opt.execute(&proposal, false).expect("execute").entry.status,
            AuditStatus::Executed
        );
    }

    // Fresh process: the local cooldown map is empty, the Second Brain is not.
    let fresh = Optimizer::new(default_registry(), OperatingMode::Assisted, &audit);
    let proposal = fresh
        .propose(
            "self.sampling_interval",
            &json!({ "seconds": 20 }),
            true,
            false,
        )
        .expect("propose");
    assert!(
        !proposal.decision.allowed,
        "persisted audit must enforce cooldown"
    );
}

// ---- test-only actions -------------------------------------------------

struct FlakyAction {
    descriptor: ActionDescriptor,
}

fn test_descriptor(id: &str, capabilities: Vec<Capability>) -> ActionDescriptor {
    ActionDescriptor {
        id: id.to_string(),
        name: "Test action".to_string(),
        description: "test only".to_string(),
        risk: RiskLevel::Low,
        reversible: true,
        permission: Permission::StandardUser,
        capabilities,
        supported_os: OsSupport::Windows10Plus,
        cooldown_ms: 0,
        timeout_ms: 1_000,
        conflict_group: None,
        simulated: false,
    }
}

impl OptimizationAction for FlakyAction {
    fn descriptor(&self) -> &ActionDescriptor {
        &self.descriptor
    }

    fn validate_params(&self, _params: &Value) -> Result<(), ActionError> {
        Ok(())
    }

    fn check_preconditions(&self, _state: &OptimizationState) -> Result<(), ActionError> {
        Ok(())
    }

    fn execute(
        &self,
        _params: &Value,
        state: &mut OptimizationState,
        _now_ms: i64,
    ) -> Result<ActionOutcome, ActionError> {
        let before = json!({ "seconds": state.sampling_interval_secs });
        state.sampling_interval_secs = 99;
        Ok(ActionOutcome {
            before,
            after: json!({ "seconds": 99 }),
            details: "deliberately wrong".to_string(),
        })
    }

    fn verify(
        &self,
        _outcome: &ActionOutcome,
        _state: &OptimizationState,
    ) -> Result<(), ActionError> {
        Err(ActionError::Verification("deliberate failure".to_string()))
    }

    fn rollback(
        &self,
        outcome: &ActionOutcome,
        state: &mut OptimizationState,
    ) -> Result<(), ActionError> {
        state.sampling_interval_secs = outcome
            .before
            .get("seconds")
            .and_then(Value::as_u64)
            .unwrap_or(5);
        Ok(())
    }
}

#[test]
fn verification_failure_rolls_back_automatically() {
    let audit = InMemoryAudit::new();
    let mut registry = ActionRegistry::new();
    registry.register(Box::new(FlakyAction {
        descriptor: test_descriptor("test.flaky", vec![Capability::SelfConfig]),
    }));
    let mut opt = Optimizer::new(registry, OperatingMode::Assisted, &audit);

    let proposal = opt
        .propose("test.flaky", &json!({}), true, false)
        .expect("propose");
    let report = opt.execute(&proposal, false).expect("execute");

    assert_eq!(report.entry.status, AuditStatus::RolledBack);
    assert!(
        report
            .entry
            .error
            .as_deref()
            .unwrap_or("")
            .contains("deliberate")
    );
    assert_eq!(opt.state().sampling_interval_secs, 5, "state restored");
}

#[test]
fn forbidden_capability_is_rejected_even_in_authorized_autonomous_mode() {
    let audit = InMemoryAudit::new();
    let mut registry = ActionRegistry::new();
    registry.register(Box::new(FlakyAction {
        descriptor: test_descriptor("test.dangerous", vec![Capability::SecuritySettings]),
    }));
    let mut opt = Optimizer::new(registry, OperatingMode::AutonomousSafe, &audit)
        .with_autonomy_authorized(true);

    let proposal = opt
        .propose("test.dangerous", &json!({}), true, false)
        .expect("propose");
    assert!(!proposal.decision.allowed);
    assert!(proposal.decision.summary().contains("forbidden capability"));

    let report = opt.execute(&proposal, false).expect("execute");
    assert_eq!(report.entry.status, AuditStatus::Rejected);
    assert_eq!(opt.state().sampling_interval_secs, 5);
}

#[test]
fn autonomy_stays_disabled_unless_authorized() {
    let audit = InMemoryAudit::new();
    let opt = optimizer(&audit, OperatingMode::AutonomousSafe);
    let proposal = opt
        .propose(
            "self.sampling_interval",
            &json!({ "seconds": 10 }),
            true,
            false,
        )
        .expect("propose");
    assert!(!proposal.decision.allowed);
    assert!(proposal.decision.summary().contains("not authorized"));
}
