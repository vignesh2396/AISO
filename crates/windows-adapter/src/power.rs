//! Power and battery state.

/// Battery and power-source state as reported by the operating system.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PowerStatus {
    /// Whether the machine has a battery.
    pub has_battery: bool,
    /// `Some(true)` on AC, `Some(false)` on battery, `None` if unknown.
    pub on_ac: Option<bool>,
    /// Battery charge 0-100 when known.
    pub battery_percent: Option<u8>,
    /// Whether the battery is charging, when known.
    pub charging: Option<bool>,
}

/// Reads the current power status.
///
/// Returns `None` on non-Windows targets or when Windows rejects the call.
#[cfg(windows)]
pub fn power_status() -> Option<PowerStatus> {
    use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};

    let mut raw = SYSTEM_POWER_STATUS::default();
    // SAFETY: `raw` is a valid, aligned out-parameter and the API only writes
    // into it. The call is read-only with respect to system state.
    unsafe { GetSystemPowerStatus(&mut raw) }.ok()?;

    // BatteryFlag: 128 = no battery, 255 = unknown, bit 8 = charging.
    let battery_flag_known = raw.BatteryFlag != 255;
    let has_battery = battery_flag_known && (raw.BatteryFlag & 128) == 0;
    let on_ac = match raw.ACLineStatus {
        0 => Some(false),
        1 => Some(true),
        _ => None,
    };
    let battery_percent = (raw.BatteryLifePercent != 255).then(|| raw.BatteryLifePercent.min(100));
    let charging = if has_battery {
        Some(raw.BatteryFlag & 8 != 0)
    } else {
        None
    };

    Some(PowerStatus {
        has_battery,
        on_ac,
        battery_percent,
        charging,
    })
}

/// Non-Windows stub: power state is not observable.
#[cfg(not(windows))]
pub fn power_status() -> Option<PowerStatus> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn power_status_is_sane_on_this_machine() {
        // Read-only probe: must never panic, whatever the hardware.
        if let Some(status) = power_status() {
            if let Some(percent) = status.battery_percent {
                assert!(percent <= 100);
            }
            if !status.has_battery {
                assert_eq!(status.battery_percent, None);
            }
        }
    }
}
