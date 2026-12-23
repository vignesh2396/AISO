//! Hardware inventory and capability detection for AISO.
//!
//! The profile is captured once at startup and cached by the caller. It is a
//! *description* of the machine, never a set of assumptions: optional values
//! stay `None` when the platform does not expose them.

use serde::{Deserialize, Serialize};
use sysinfo::{Disks, System};

/// One mounted disk.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiskInventory {
    /// Device name as reported by the OS.
    pub name: String,
    /// Mount point (drive root on Windows).
    pub mount_point: String,
    /// Total capacity in bytes.
    pub total_bytes: u64,
    /// Currently available bytes.
    pub available_bytes: u64,
    /// Whether the device is removable.
    pub is_removable: bool,
}

/// Static description of the machine AISO runs on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HardwareProfile {
    /// CPU model string.
    pub cpu_brand: String,
    /// Physical core count when the platform reports it.
    pub physical_cores: Option<usize>,
    /// Logical processor count.
    pub logical_cores: usize,
    /// Installed memory in bytes.
    pub total_memory_bytes: u64,
    /// OS name (e.g. "Windows").
    pub os_name: Option<String>,
    /// OS version string.
    pub os_version: Option<String>,
    /// Target architecture (e.g. "x86_64").
    pub architecture: String,
    /// Mounted disks.
    pub disks: Vec<DiskInventory>,
}

/// Errors raised during hardware detection.
#[derive(Debug, thiserror::Error)]
pub enum HardwareError {
    /// The platform refused to provide system information.
    #[error("failed to initialize system information: {0}")]
    Unavailable(String),
}

/// Detects the hardware profile of the current machine.
///
/// # Errors
///
/// Returns [`HardwareError::Unavailable`] when the platform cannot be queried
/// at all. Individual missing metrics degrade to `None` instead of failing.
pub fn detect() -> Result<HardwareProfile, HardwareError> {
    let system = System::new_all().map_err(|err| HardwareError::Unavailable(err.to_string()))?;

    let cpu_brand = system
        .cpus()
        .first()
        .map(|cpu| cpu.brand().trim().to_string())
        .filter(|brand| !brand.is_empty())
        .unwrap_or_else(|| "unknown".to_string());

    let disks = Disks::new_with_refreshed_list()
        .map_err(|err| HardwareError::Unavailable(err.to_string()))?
        .iter()
        .map(|disk| {
            let mount_point = disk.mount_point().to_string_lossy().into_owned();
            let name = disk.name().to_string_lossy().trim().to_string();
            DiskInventory {
                name: if name.is_empty() {
                    mount_point.clone()
                } else {
                    name
                },
                mount_point,
                total_bytes: disk.total_space(),
                available_bytes: disk.available_space(),
                is_removable: disk.is_removable(),
            }
        })
        .collect();

    Ok(HardwareProfile {
        cpu_brand,
        physical_cores: System::physical_core_count().ok(),
        logical_cores: system.cpus().len(),
        total_memory_bytes: system.total_memory(),
        os_name: System::name().ok(),
        os_version: System::os_version().ok(),
        architecture: std::env::consts::ARCH.to_string(),
        disks,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_the_current_machine() {
        let profile = detect().expect("hardware detection must work");

        assert!(!profile.cpu_brand.is_empty());
        assert!(profile.logical_cores >= 1);
        assert!(profile.total_memory_bytes > 0);
        assert_eq!(profile.architecture, std::env::consts::ARCH);
    }

    #[test]
    fn disks_are_consistent() {
        let profile = detect().expect("hardware detection must work");
        for disk in &profile.disks {
            assert!(disk.available_bytes <= disk.total_bytes);
        }
    }

    #[test]
    fn profile_serializes_roundtrip() {
        let profile = detect().expect("hardware detection must work");
        let json = serde_json::to_string(&profile).expect("serialize");
        let back: HardwareProfile = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(profile, back);
    }
}
