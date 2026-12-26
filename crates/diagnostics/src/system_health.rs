//! Built-in local system health diagnostic.

use std::time::{Duration, Instant};

use aiso_telemetry::{PowerSource, Snapshot, SysinfoSource, TelemetrySource, now_unix_ms};
use aiso_windows_adapter::power_status;
use serde_json::{Value, json};

use crate::{
    DiagnosticDescriptor, DiagnosticError, DiagnosticModule, DiagnosticResult, DiagnosticStatus,
};

/// Read-only system snapshot implementation.
pub struct SystemHealthDiagnostic {
    descriptor: DiagnosticDescriptor,
}

impl SystemHealthDiagnostic {
    /// Creates the module from its catalog descriptor.
    pub fn new(descriptor: DiagnosticDescriptor) -> Self {
        Self { descriptor }
    }

    fn enrich_power(snapshot: &mut Snapshot) {
        let Some(power) = power_status() else {
            return;
        };
        if let Some(on_ac) = power.on_ac {
            snapshot.power_source = Some(if on_ac {
                PowerSource::Ac
            } else {
                PowerSource::Battery
            });
        }
        if let Some(percent) = power.battery_percent {
            snapshot.battery_percent = Some(percent);
        }
    }
}

impl DiagnosticModule for SystemHealthDiagnostic {
    fn descriptor(&self) -> &DiagnosticDescriptor {
        &self.descriptor
    }

    fn implementation_key(&self) -> &'static str {
        "system_health"
    }

    fn run(&self, _options: &Value) -> Result<DiagnosticResult, DiagnosticError> {
        let started = Instant::now();
        let mut source =
            SysinfoSource::new().map_err(|error| DiagnosticError::Execution(error.to_string()))?;

        // sysinfo reports CPU as a delta. Give it the same short baseline used
        // by the existing one-shot observer command.
        std::thread::sleep(Duration::from_millis(250));
        let mut snapshot = source
            .sample()
            .map_err(|error| DiagnosticError::Execution(error.to_string()))?;
        Self::enrich_power(&mut snapshot);
        let observed_at_ms = snapshot.captured_at_ms;
        let memory_pressure = snapshot.memory_pressure();

        Ok(DiagnosticResult {
            diagnostic_id: self.descriptor.id.clone(),
            status: DiagnosticStatus::Ok,
            summary: "Captured a read-only system health snapshot".to_string(),
            observed_at_ms: if observed_at_ms == 0 {
                now_unix_ms()
            } else {
                observed_at_ms
            },
            duration_ms: started.elapsed().as_millis().try_into().unwrap_or(u64::MAX),
            details: json!({
                "snapshot": snapshot,
                "memory_pressure": memory_pressure,
            }),
        })
    }
}
