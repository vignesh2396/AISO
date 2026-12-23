//! Windows power-scheme controller and the composed action registry.

use aiso_optimizer::{
    ActionError, ActionRegistry, PowerPlanAction, PowerSchemeController, PowerSchemeState,
    default_registry,
};
use aiso_windows_adapter as windows;

/// Real Windows power-scheme access (PowrProf, no shell commands).
pub struct WindowsPowerScheme;

impl PowerSchemeController for WindowsPowerScheme {
    fn active(&self) -> Result<PowerSchemeState, ActionError> {
        let scheme = windows::active_power_scheme().ok_or_else(|| {
            ActionError::Execution("could not read the active power scheme".to_string())
        })?;
        Ok(PowerSchemeState {
            name: scheme.name,
            guid: scheme.guid,
        })
    }

    fn resolve(&self, plan: &str) -> Option<PowerSchemeState> {
        windows::power_scheme_for(plan).map(|scheme| PowerSchemeState {
            name: scheme.name,
            guid: scheme.guid,
        })
    }

    fn apply(&self, scheme: &PowerSchemeState) -> Result<(), ActionError> {
        windows::set_power_scheme(&scheme.guid)
            .map_err(|err| ActionError::Execution(err.to_string()))
    }
}

/// Registry used by the CLI: the real Windows power action replaces the
/// simulated one. Every action still passes the safety controller first.
pub fn app_registry() -> ActionRegistry {
    let mut registry = default_registry();
    registry.register(Box::new(PowerPlanAction::with_controller(Box::new(
        WindowsPowerScheme,
    ))));
    registry
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn app_registry_exposes_the_real_power_action() {
        let registry = app_registry();
        let descriptor = registry
            .descriptors()
            .into_iter()
            .find(|descriptor| descriptor.id == "power.plan.switch")
            .expect("power action");
        assert!(
            !descriptor.simulated,
            "the app registry must use the real action"
        );
    }

    #[test]
    fn windows_controller_reads_and_resolves() {
        let controller = WindowsPowerScheme;
        #[cfg(windows)]
        {
            assert!(controller.active().is_ok());
            assert!(controller.resolve("balanced").is_some());
        }
        assert!(controller.resolve("turbo").is_none());
    }
}
