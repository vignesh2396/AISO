//! Gated executor: proposal -> safety verdict -> (refuse | dry-run | apply).

use std::collections::HashMap;

use aiso_safety::{ActionDescriptor, OperatingMode, SafetyContext, SafetyDecision, evaluate};
use serde_json::Value;

use crate::actions::{DeferAnalysisAction, SamplingIntervalAction, SimulatedPowerPlanAction};
use crate::audit::{AuditEntry, AuditError, AuditSink, AuditStatus};
use crate::registry::{ActionError, ActionOutcome, ActionRegistry, OptimizationState};

/// Errors raised by the executor.
#[derive(Debug, thiserror::Error)]
pub enum OptimizerError {
    /// The action is not in the registry.
    #[error("unknown action: {0}")]
    UnknownAction(String),
    /// The action failed.
    #[error(transparent)]
    Action(#[from] ActionError),
    /// The audit sink failed.
    #[error(transparent)]
    Audit(#[from] AuditError),
    /// There is no executed outcome to roll back.
    #[error("nothing to roll back")]
    NothingToRollback,
}

/// A validated, safety-evaluated action request.
#[derive(Debug, Clone)]
pub struct Proposal {
    /// Action id.
    pub action_id: String,
    /// Descriptor copied from the registry.
    pub descriptor: ActionDescriptor,
    /// Validated parameters.
    pub params: Value,
    /// Mode at proposal time.
    pub mode: OperatingMode,
    /// Safety verdict.
    pub decision: SafetyDecision,
    /// Whether the user approved this action.
    pub user_approved: bool,
}

/// Result of one executor call.
#[derive(Debug, Clone)]
pub struct ExecutionReport {
    /// Audit row id.
    pub audit_id: i64,
    /// The written audit entry.
    pub entry: AuditEntry,
    /// Outcome kept for an explicit rollback, when a change was applied.
    pub outcome: Option<ActionOutcome>,
}

/// Builds the registry of approved actions shipped with this build.
pub fn default_registry() -> ActionRegistry {
    let mut registry = ActionRegistry::new();
    registry.register(Box::new(SamplingIntervalAction::new()));
    registry.register(Box::new(DeferAnalysisAction::new()));
    registry.register(Box::new(SimulatedPowerPlanAction::new()));
    registry
}

/// Executes proposals through the safety controller.
pub struct Optimizer<'a> {
    registry: ActionRegistry,
    mode: OperatingMode,
    autonomy_authorized: bool,
    state: OptimizationState,
    audit: &'a dyn AuditSink,
    last_executed: HashMap<String, i64>,
}

impl<'a> Optimizer<'a> {
    /// Creates an executor. Autonomy is never authorized by default.
    pub fn new(registry: ActionRegistry, mode: OperatingMode, audit: &'a dyn AuditSink) -> Self {
        Self {
            registry,
            mode,
            autonomy_authorized: false,
            state: OptimizationState::default(),
            audit,
            last_executed: HashMap::new(),
        }
    }

    /// Marks autonomy as authorized for this executor instance.
    ///
    /// Called only by tests or by an explicitly authorized CLI invocation
    /// (`--mode autonomous_safe --authorize-autonomy`). The safety controller
    /// still restricts autonomous execution to low-risk, reversible,
    /// registered actions with allowed capabilities.
    pub fn with_autonomy_authorized(mut self, authorized: bool) -> Self {
        self.autonomy_authorized = authorized;
        self
    }

    /// The registry in use.
    pub fn registry(&self) -> &ActionRegistry {
        &self.registry
    }

    /// A copy of the current optimizer state.
    pub fn state(&self) -> OptimizationState {
        self.state.clone()
    }

    /// Evaluates a request without executing it.
    ///
    /// `dry_run` relaxes mode/approval gating (nothing will be applied) but
    /// never relaxes the non-negotiable checks.
    pub fn propose(
        &self,
        action_id: &str,
        params: &Value,
        user_approved: bool,
        dry_run: bool,
    ) -> Result<Proposal, OptimizerError> {
        let action = self
            .registry
            .get(action_id)
            .ok_or_else(|| OptimizerError::UnknownAction(action_id.to_string()))?;
        let descriptor = action.descriptor().clone();
        action.validate_params(params)?;

        let preconditions_ok = action.check_preconditions(&self.state).is_ok();
        let now_ms = now_ms();
        let last_executed_ms = self.last_execution_ms(action_id)?;
        let conflicting_action = self.conflicting_action(&descriptor, now_ms)?;

        let context = SafetyContext {
            mode: self.mode,
            user_approved,
            autonomy_authorized: self.autonomy_authorized,
            now_ms,
            last_executed_ms,
            conflicting_action: conflicting_action.as_deref(),
            preconditions_ok,
            os_supported: cfg!(windows),
            dry_run,
        };
        let decision = evaluate(&descriptor, &context);

        Ok(Proposal {
            action_id: action_id.to_string(),
            descriptor,
            params: params.clone(),
            mode: self.mode,
            decision,
            user_approved,
        })
    }

    /// Most recent applied attempt for an action, from local state or audit.
    fn last_execution_ms(&self, action_id: &str) -> Result<Option<i64>, OptimizerError> {
        let local = self.last_executed.get(action_id).copied();
        let persisted = self.audit.last_executed_ms(action_id)?;
        Ok(match (local, persisted) {
            (Some(a), Some(b)) => Some(a.max(b)),
            (a, b) => a.or(b),
        })
    }

    /// Another action in the same conflict group that is still cooling down.
    fn conflicting_action(
        &self,
        descriptor: &ActionDescriptor,
        now_ms: i64,
    ) -> Result<Option<String>, OptimizerError> {
        let Some(group) = descriptor.conflict_group.as_deref() else {
            return Ok(None);
        };
        for other in self.registry.descriptors() {
            if other.id == descriptor.id || other.conflict_group.as_deref() != Some(group) {
                continue;
            }
            if let Some(last) = self.last_execution_ms(&other.id)?
                && now_ms.saturating_sub(last) < other.cooldown_ms
            {
                return Ok(Some(other.id.clone()));
            }
        }
        Ok(None)
    }

    fn make_entry(
        &self,
        proposal: &Proposal,
        status: AuditStatus,
        summary: String,
        before: Option<Value>,
        after: Option<Value>,
        error: Option<String>,
    ) -> AuditEntry {
        AuditEntry {
            recorded_at_ms: now_ms(),
            action_id: proposal.action_id.clone(),
            mode: proposal.mode,
            dry_run: status == AuditStatus::DryRun,
            user_approved: proposal.user_approved,
            status,
            summary,
            params: proposal.params.clone(),
            before,
            after,
            error,
            simulated: proposal.descriptor.simulated,
        }
    }

    /// Runs a proposal according to its safety verdict.
    ///
    /// Never applies anything in OBSERVE_ONLY, never applies without approval
    /// in ASSISTED, and never applies a rejected action. Every attempt is
    /// audited, including refusals.
    pub fn execute(
        &mut self,
        proposal: &Proposal,
        dry_run: bool,
    ) -> Result<ExecutionReport, OptimizerError> {
        if dry_run {
            let entry = self.make_entry(
                proposal,
                AuditStatus::DryRun,
                "dry run: no change applied".to_string(),
                None,
                None,
                None,
            );
            let audit_id = self.audit.record(&entry)?;
            return Ok(ExecutionReport {
                audit_id,
                entry,
                outcome: None,
            });
        }

        if !proposal.decision.allowed {
            let status = if proposal.decision.requires_user_approval {
                AuditStatus::PendingApproval
            } else if proposal.mode == OperatingMode::ObserveOnly {
                AuditStatus::ObserveOnly
            } else {
                AuditStatus::Rejected
            };
            let entry = self.make_entry(
                proposal,
                status,
                proposal.decision.summary(),
                None,
                None,
                None,
            );
            let audit_id = self.audit.record(&entry)?;
            return Ok(ExecutionReport {
                audit_id,
                entry,
                outcome: None,
            });
        }

        let executed_at_ms = now_ms();
        let (outcome, verification) = {
            let action = self
                .registry
                .get(&proposal.action_id)
                .ok_or_else(|| OptimizerError::UnknownAction(proposal.action_id.clone()))?;
            let outcome = action.execute(&proposal.params, &mut self.state, executed_at_ms)?;
            let verification = action.verify(&outcome, &self.state);
            (outcome, verification)
        };

        match verification {
            Ok(()) => {
                self.last_executed
                    .insert(proposal.action_id.clone(), executed_at_ms);
                let entry = self.make_entry(
                    proposal,
                    AuditStatus::Executed,
                    "executed and verified".to_string(),
                    Some(outcome.before.clone()),
                    Some(outcome.after.clone()),
                    None,
                );
                let audit_id = self.audit.record(&entry)?;
                Ok(ExecutionReport {
                    audit_id,
                    entry,
                    outcome: Some(outcome),
                })
            }
            Err(error) => {
                let rollback_result = match self.registry.get(&proposal.action_id) {
                    Some(action) => action.rollback(&outcome, &mut self.state),
                    None => Err(ActionError::Rollback(
                        "action disappeared from registry".to_string(),
                    )),
                };
                let (status, message) = match &rollback_result {
                    Ok(()) => (
                        AuditStatus::RolledBack,
                        format!("verification failed ({error}); rolled back"),
                    ),
                    Err(rollback_error) => (
                        AuditStatus::Failed,
                        format!("verification failed ({error}); rollback failed: {rollback_error}"),
                    ),
                };
                let entry = self.make_entry(
                    proposal,
                    status,
                    "automatic rollback".to_string(),
                    Some(outcome.before.clone()),
                    Some(outcome.after.clone()),
                    Some(message),
                );
                let audit_id = self.audit.record(&entry)?;
                Ok(ExecutionReport {
                    audit_id,
                    entry,
                    outcome: None,
                })
            }
        }
    }

    /// Undoes the change recorded in `report`, if it was applied.
    pub fn rollback(
        &mut self,
        report: &ExecutionReport,
    ) -> Result<ExecutionReport, OptimizerError> {
        let outcome = report
            .outcome
            .as_ref()
            .ok_or(OptimizerError::NothingToRollback)?;
        let action = self
            .registry
            .get(&report.entry.action_id)
            .ok_or_else(|| OptimizerError::UnknownAction(report.entry.action_id.clone()))?;
        action.rollback(outcome, &mut self.state)?;

        let entry = AuditEntry {
            recorded_at_ms: now_ms(),
            action_id: report.entry.action_id.clone(),
            mode: report.entry.mode,
            dry_run: false,
            user_approved: report.entry.user_approved,
            status: AuditStatus::RolledBack,
            summary: "manual rollback".to_string(),
            params: report.entry.params.clone(),
            before: Some(outcome.after.clone()),
            after: Some(outcome.before.clone()),
            error: None,
            simulated: report.entry.simulated,
        };
        let audit_id = self.audit.record(&entry)?;
        Ok(ExecutionReport {
            audit_id,
            entry,
            outcome: None,
        })
    }
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_millis() as i64)
        .unwrap_or(0)
}
