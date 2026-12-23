//! Power and battery state, plus power-scheme control.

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

impl PowerStatus {
    /// `Some(true)` when running on battery, `None` when the source is unknown.
    pub fn on_battery(&self) -> Option<bool> {
        self.on_ac.map(|on_ac| !on_ac)
    }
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

// ---------------------------------------------------------------------------
// Power schemes
// ---------------------------------------------------------------------------

/// One OS power scheme (a "power plan").
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PowerScheme {
    /// Friendly name when it is one of the well-known schemes.
    pub name: Option<String>,
    /// Canonical lowercase GUID string.
    pub guid: String,
}

/// Errors raised by power-scheme control.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum PowerSchemeError {
    /// Running on a platform without Windows power management.
    #[error("power scheme control is unsupported on this platform")]
    Unsupported,
    /// The GUID string is malformed.
    #[error("invalid power scheme guid: {0}")]
    InvalidGuid(String),
    /// Windows refused the change.
    #[error("Windows rejected the power scheme change (error {0})")]
    Windows(u32),
}

/// Well-known scheme GUIDs (stable since Windows Vista).
const BALANCED: u128 = 0x381b_4222_f694_41f0_9685_ff5b_b260_df2e;
const HIGH_PERFORMANCE: u128 = 0x8c5e_7fda_e8bf_4a96_9a85_a6e2_3a8c_635c;
const POWER_SAVER: u128 = 0xa184_1308_3541_4fab_bc81_f715_56f2_0b4a;

fn plan_guid(plan: &str) -> Option<u128> {
    match plan {
        "balanced" => Some(BALANCED),
        "high performance" => Some(HIGH_PERFORMANCE),
        "power saver" => Some(POWER_SAVER),
        _ => None,
    }
}

fn plan_name(guid: u128) -> Option<&'static str> {
    match guid {
        BALANCED => Some("balanced"),
        HIGH_PERFORMANCE => Some("high performance"),
        POWER_SAVER => Some("power saver"),
        _ => None,
    }
}

/// Formats a GUID value in canonical lowercase form.
fn format_u128(value: u128) -> String {
    format!(
        "{:08x}-{:04x}-{:04x}-{:04x}-{:012x}",
        (value >> 96) as u32,
        (value >> 80) as u16,
        (value >> 64) as u16,
        (value >> 48) as u16,
        value & 0xffff_ffff_ffff
    )
}

/// Parses a canonical GUID string into its 128-bit value.
fn parse_guid_u128(text: &str) -> Option<u128> {
    let parts: Vec<&str> = text.trim().split('-').collect();
    if parts.len() != 5 {
        return None;
    }
    let expected = [8, 4, 4, 4, 12];
    if parts
        .iter()
        .zip(expected)
        .any(|(part, len)| part.len() != len)
    {
        return None;
    }
    let hex = parts.concat();
    if !hex.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    u128::from_str_radix(&hex, 16).ok()
}

#[cfg(windows)]
fn guid_to_u128(guid: &windows::core::GUID) -> u128 {
    (u128::from(guid.data1) << 96)
        | (u128::from(guid.data2) << 80)
        | (u128::from(guid.data3) << 64)
        | u128::from(u64::from_be_bytes(guid.data4))
}

/// Reads the active power scheme.
///
/// Returns `None` on non-Windows targets or when the API fails.
pub fn active_power_scheme() -> Option<PowerScheme> {
    #[cfg(windows)]
    {
        use windows::Win32::System::Power::PowerGetActiveScheme;

        let mut raw: *mut windows::core::GUID = std::ptr::null_mut();
        // SAFETY: `None` targets the current user's settings and `raw` is a
        // valid out-parameter; on success the API allocates one GUID.
        let result = unsafe { PowerGetActiveScheme(None, &mut raw) };
        if result.0 != 0 || raw.is_null() {
            return None;
        }
        // SAFETY: on success `raw` points to one initialized GUID.
        let guid = unsafe { *raw };
        // SAFETY: the buffer was allocated by the API with LocalAlloc.
        unsafe {
            windows::Win32::Foundation::LocalFree(Some(windows::Win32::Foundation::HLOCAL(
                raw.cast(),
            )));
        }
        let value = guid_to_u128(&guid);
        Some(PowerScheme {
            name: plan_name(value).map(str::to_string),
            guid: format_u128(value),
        })
    }
    #[cfg(not(windows))]
    {
        None
    }
}

/// Resolves a well-known plan name to its scheme.
pub fn power_scheme_for(plan: &str) -> Option<PowerScheme> {
    let value = plan_guid(plan)?;
    Some(PowerScheme {
        name: Some(plan.to_string()),
        guid: format_u128(value),
    })
}

/// Activates a power scheme by GUID string.
pub fn set_power_scheme(guid: &str) -> Result<(), PowerSchemeError> {
    #[cfg(windows)]
    {
        use windows::Win32::System::Power::PowerSetActiveScheme;

        let value =
            parse_guid_u128(guid).ok_or_else(|| PowerSchemeError::InvalidGuid(guid.to_string()))?;
        let parsed = windows::core::GUID::from_u128(value);
        // SAFETY: `parsed` is a valid GUID and `None` targets the current user.
        let result = unsafe { PowerSetActiveScheme(None, Some(&parsed)) };
        if result.0 == 0 {
            Ok(())
        } else {
            Err(PowerSchemeError::Windows(result.0))
        }
    }
    #[cfg(not(windows))]
    {
        let _ = guid;
        Err(PowerSchemeError::Unsupported)
    }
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

    #[test]
    fn known_plans_format_canonically() {
        assert_eq!(
            format_u128(BALANCED),
            "381b4222-f694-41f0-9685-ff5bb260df2e"
        );
        assert_eq!(
            format_u128(HIGH_PERFORMANCE),
            "8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c"
        );
        assert_eq!(
            format_u128(POWER_SAVER),
            "a1841308-3541-4fab-bc81-f71556f20b4a"
        );

        assert_eq!(
            power_scheme_for("balanced").expect("balanced").guid,
            "381b4222-f694-41f0-9685-ff5bb260df2e"
        );
        assert_eq!(power_scheme_for("turbo"), None);
    }

    #[test]
    fn guid_parsing_roundtrips_and_rejects_garbage() {
        for value in [
            BALANCED,
            HIGH_PERFORMANCE,
            POWER_SAVER,
            0x1234_5678_9abc_def0_1234_5678_9abc_def0,
        ] {
            let text = format_u128(value);
            assert_eq!(parse_guid_u128(&text), Some(value), "{text}");
        }
        for text in [
            "",
            "not-a-guid",
            "381b4222-f694-41f0-9685",
            "zzzzzzzz-f694-41f0-9685-ff5bb260df2e",
        ] {
            assert_eq!(parse_guid_u128(text), None, "{text}");
        }
    }

    #[test]
    fn active_scheme_is_readable() {
        #[cfg(windows)]
        {
            let scheme = active_power_scheme().expect("active scheme on Windows");
            assert!(parse_guid_u128(&scheme.guid).is_some());
        }
    }

    #[test]
    fn invalid_guid_is_rejected_without_touching_the_os() {
        assert_eq!(
            set_power_scheme("not-a-guid"),
            Err(PowerSchemeError::InvalidGuid("not-a-guid".to_string()))
        );
    }
}
