//! AISO desktop dashboard backend.
//!
//! Runs a background observer loop, exposes read-only queries, and keeps a
//! tray icon so AISO can keep working after the window is closed or at login.
//! No command changes the operating system; optimization actions stay behind
//! the safety-gated engine.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use aiso_core::Config;
use aiso_hardware::HardwareProfile;
use aiso_memory::{MemoryDomain, Store};
use aiso_telemetry::{Snapshot, SysinfoSource, TelemetrySource};
use aiso_windows_adapter::power_status as read_power_status;
use tauri::{
    Manager, State,
    menu::{Menu, MenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
};
use tauri_plugin_autostart::{MacosLauncher, ManagerExt};

/// Default sampling interval. Matches `aiso_core::Config`.
const SAMPLING_INTERVAL: Duration = Duration::from_secs(5);
/// Preference key for the persisted pause state.
const PAUSE_PREFERENCE_KEY: &str = "monitoring_paused";
/// Command-line flag used when launched at login.
const BACKGROUND_FLAG: &str = "--background";

/// Shared state for commands and the sampling loop.
struct AppState {
    store: Store,
    source: Mutex<SysinfoSource>,
    monitoring_paused: AtomicBool,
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

fn sample_and_store(state: &AppState) -> Result<StoredSampleDto, String> {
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

/// Samples every `SAMPLING_INTERVAL` for the lifetime of the app.
///
/// Sleeps first: the CPU counter needs a baseline interval before its first
/// honest reading.
fn spawn_sampling_loop(handle: tauri::AppHandle) {
    std::thread::spawn(move || {
        loop {
            std::thread::sleep(SAMPLING_INTERVAL);
            let state = handle.state::<AppState>();
            if state.monitoring_paused.load(Ordering::Relaxed) {
                continue;
            }
            if let Err(error) = sample_and_store(state.inner()) {
                eprintln!("aiso: sampling failed: {error}");
            }
        }
    });
}

fn show_main_window(app: &tauri::AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}

/// Samples once on demand (the background loop runs independently).
#[tauri::command]
fn sample_now(state: State<'_, AppState>) -> Result<StoredSampleDto, String> {
    sample_and_store(state.inner())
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

/// Whether background monitoring is currently paused.
#[tauri::command]
fn monitoring_paused(state: State<'_, AppState>) -> bool {
    state.monitoring_paused.load(Ordering::Relaxed)
}

/// Pauses or resumes background monitoring and persists the choice.
#[tauri::command]
fn set_monitoring_paused(state: State<'_, AppState>, paused: bool) -> Result<(), String> {
    state.monitoring_paused.store(paused, Ordering::Relaxed);
    state
        .store
        .remember(
            MemoryDomain::Preference,
            Some(PAUSE_PREFERENCE_KEY),
            &serde_json::json!(paused),
            1.0,
        )
        .map_err(|err| err.to_string())?;
    Ok(())
}

/// Whether AISO is registered to start at login.
#[tauri::command]
fn get_start_at_login(app: tauri::AppHandle) -> Result<bool, String> {
    app.autolaunch().is_enabled().map_err(|err| err.to_string())
}

/// Enables or disables starting at login (per-user, no admin rights).
#[tauri::command]
fn set_start_at_login(app: tauri::AppHandle, enabled: bool) -> Result<(), String> {
    let manager = app.autolaunch();
    if enabled {
        manager.enable()
    } else {
        manager.disable()
    }
    .map_err(|err| err.to_string())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_process::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_autostart::init(
            MacosLauncher::LaunchAgent,
            Some(vec![BACKGROUND_FLAG]),
        ))
        .setup(|app| {
            let config = Config::default();
            let store = Store::open(&config.db_path)?;
            let paused = store
                .latest(MemoryDomain::Preference, PAUSE_PREFERENCE_KEY)?
                .map(|entry| entry.content == serde_json::json!(true))
                .unwrap_or(false);
            let source = SysinfoSource::new()?;
            app.manage(AppState {
                store,
                source: Mutex::new(source),
                monitoring_paused: AtomicBool::new(paused),
            });

            let open = MenuItem::with_id(app, "open", "Open AISO", true, None::<&str>)?;
            let quit = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;
            let menu = Menu::with_items(app, &[&open, &quit])?;
            let icon = app
                .default_window_icon()
                .cloned()
                .ok_or_else(|| "missing application icon".to_string())?;
            TrayIconBuilder::new()
                .icon(icon)
                .menu(&menu)
                .show_menu_on_left_click(false)
                .on_menu_event(|app, event| match event.id.as_ref() {
                    "quit" => app.exit(0),
                    "open" => show_main_window(app),
                    _ => {}
                })
                .on_tray_icon_event(|tray, event| {
                    if let TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    } = event
                    {
                        show_main_window(tray.app_handle());
                    }
                })
                .build(app)?;

            if std::env::args().any(|argument| argument == BACKGROUND_FLAG)
                && let Some(window) = app.get_webview_window("main")
            {
                let _ = window.hide();
            }

            spawn_sampling_loop(app.handle().clone());
            Ok(())
        })
        .on_window_event(|window, event| {
            // Closing the window keeps AISO running in the tray. Quit from the
            // tray menu to stop it.
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                api.prevent_close();
                let _ = window.hide();
            }
        })
        .invoke_handler(tauri::generate_handler![
            sample_now,
            recent_samples,
            hardware_profile,
            power_status,
            monitoring_paused,
            set_monitoring_paused,
            get_start_at_login,
            set_start_at_login
        ])
        .run(tauri::generate_context!())
        .expect("error while running AISO desktop");
}
