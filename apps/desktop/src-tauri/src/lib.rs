//! AISO desktop dashboard backend.
//!
//! The UI is a thin consumer: it samples through the same observer and stores
//! into the same Second Brain database as the CLI. No command changes the
//! operating system; everything here is observe-only.

use std::sync::Mutex;

use aiso_hardware::HardwareProfile;
use aiso_memory::Store;
use aiso_telemetry::{Snapshot, SysinfoSource, TelemetrySource};
use aiso_windows_adapter::power_status as read_power_status;
use tauri::{Manager, State};

/// Shared state for the dashboard commands.
struct AppState {
    store: Store,
    source: Mutex<SysinfoSource>,
}

#[derive(serde::Serialize)]
struct StoredSampleDto {
    id: i64,
    snapshot: Snapshot,
}

#[derive(serde::Serialize)]
struct PowerDto {
    has_battery: bool,
    on_ac: Option<bool>,
    battery_percent: Option<u8>,
    charging: Option<bool>,
}

/// Samples the machine once, enriches it with power data, and persists it.
#[tauri::command]
fn sample_now(state: State<'_, AppState>) -> Result<StoredSampleDto, String> {
    let mut source = state
        .source
        .lock()
        .map_err(|_| "telemetry source is unavailable".to_string())?;
    let mut snapshot = source.sample().map_err(|err| err.to_string())?;
    aiso::pipeline::merge_power(&mut snapshot, read_power_status());
    let id = state
        .store
        .insert_sample(&snapshot)
        .map_err(|err| err.to_string())?;
    Ok(StoredSampleDto { id, snapshot })
}

/// Returns recent stored samples, newest first.
#[tauri::command]
fn recent_samples(state: State<'_, AppState>, limit: u32) -> Result<Vec<StoredSampleDto>, String> {
    let rows = state
        .store
        .recent_samples(limit)
        .map_err(|err| err.to_string())?;
    Ok(rows
        .into_iter()
        .map(|row| StoredSampleDto {
            id: row.id,
            snapshot: row.snapshot,
        })
        .collect())
}

/// Static hardware inventory of this machine.
#[tauri::command]
fn hardware_profile() -> Result<HardwareProfile, String> {
    aiso_hardware::detect().map_err(|err| err.to_string())
}

/// Current battery / power-source state.
#[tauri::command]
fn power_status() -> Option<PowerDto> {
    read_power_status().map(|status| PowerDto {
        has_battery: status.has_battery,
        on_ac: status.on_ac,
        battery_percent: status.battery_percent,
        charging: status.charging,
    })
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .setup(|app| {
            let store = Store::open(aiso_core::default_db_path())?;
            let source = SysinfoSource::new()?;
            app.manage(AppState {
                store,
                source: Mutex::new(source),
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            sample_now,
            recent_samples,
            hardware_profile,
            power_status
        ])
        .run(tauri::generate_context!())
        .expect("error while running AISO desktop");
}
