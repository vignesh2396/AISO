//! AISO desktop dashboard backend.
//!
//! Runs a background observer loop, exposes read-only queries, and keeps a
//! tray icon so AISO can keep working after the window is closed or at login.
//! Automatic optimization is opt-in and only uses the low-risk, reversible
//! power-plan action through the same safety-gated engine as the CLI.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::time::Duration;

use aiso_core::Config;
use aiso_hardware::HardwareProfile;
use aiso_memory::{MemoryDomain, Store};
use aiso_optimizer::{Optimizer, SqliteAudit};
use aiso_platform::PlatformSnapshot;
use aiso_safety::OperatingMode;
use aiso_telemetry::{PowerSource, Snapshot, SysinfoSource, TelemetrySource, now_unix_ms};
use aiso_windows_adapter::{
    active_power_scheme, power_scheme_for, power_status as read_power_status,
};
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
/// Preference key for the explicit automatic-optimization opt-in.
const AUTO_OPTIMIZATION_PREFERENCE_KEY: &str = "automatic_optimization_enabled";
/// Automatic optimization is evaluated at most once per minute.
const AUTO_OPTIMIZATION_INTERVAL_MS: i64 = 60_000;
/// Command-line flag used when launched at login.
const BACKGROUND_FLAG: &str = "--background";

/// Shared state for commands and the sampling loop.
struct AppState {
    store: Store,
    source: Mutex<SysinfoSource>,
    monitoring_paused: AtomicBool,
    automatic_optimization_enabled: AtomicBool,
    automatic_optimization_last_run_ms: AtomicI64,
    automatic_optimization_status: Mutex<AutomaticOptimizationStatusDto>,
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

#[derive(Clone, serde::Serialize)]
struct AutomaticOptimizationStatusDto {
    enabled: bool,
    mode: &'static str,
    allowed_action: &'static str,
    last_action: Option<String>,
    last_status: Option<String>,
    last_summary: Option<String>,
    last_at_ms: Option<i64>,
}

fn initial_automatic_status(enabled: bool) -> AutomaticOptimizationStatusDto {
    AutomaticOptimizationStatusDto {
        enabled,
        mode: "autonomous_safe",
        allowed_action: "power.plan.switch",
        last_action: None,
        last_status: None,
        last_summary: None,
        last_at_ms: None,
    }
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

fn desired_power_plan(snapshot: &Snapshot) -> &'static str {
    let on_battery = snapshot.power_source == Some(PowerSource::Battery);
    if on_battery && snapshot.battery_percent.unwrap_or(100) <= 30 {
        return "power saver";
    }
    if snapshot.thermal_celsius.unwrap_or(0.0) >= 85.0 {
        return "balanced";
    }
    if !on_battery && snapshot.cpu_usage_pct.unwrap_or(0.0) >= 85.0 {
        return "high performance";
    }
    "balanced"
}

fn update_automatic_status(
    state: &AppState,
    action: Option<String>,
    status: Option<String>,
    summary: Option<String>,
    at_ms: i64,
) {
    if let Ok(mut current) = state.automatic_optimization_status.lock() {
        current.last_action = action;
        current.last_status = status;
        current.last_summary = summary;
        current.last_at_ms = Some(at_ms);
    }
}

fn maybe_automatically_optimize(state: &AppState, snapshot: &Snapshot) {
    if !state.automatic_optimization_enabled.load(Ordering::Relaxed) {
        return;
    }

    let now = now_unix_ms();
    let previous = state
        .automatic_optimization_last_run_ms
        .load(Ordering::Relaxed);
    if previous != 0 && now.saturating_sub(previous) < AUTO_OPTIMIZATION_INTERVAL_MS {
        return;
    }
    state
        .automatic_optimization_last_run_ms
        .store(now, Ordering::Relaxed);

    let target = desired_power_plan(snapshot);
    let Some(target_scheme) = power_scheme_for(target) else {
        return;
    };
    if active_power_scheme()
        .map(|current| current.guid == target_scheme.guid)
        .unwrap_or(false)
    {
        update_automatic_status(
            state,
            Some("power.plan.switch".to_string()),
            Some("already_target".to_string()),
            Some(format!("power plan is already {target}")),
            now,
        );
        return;
    }

    let audit = SqliteAudit::new(&state.store);
    let mut optimizer = Optimizer::new(aiso::app_registry(), OperatingMode::AutonomousSafe, &audit)
        .with_autonomy_authorized(true);
    let params = serde_json::json!({ "plan": target });
    let result = optimizer
        .propose("power.plan.switch", &params, false, false)
        .and_then(|proposal| optimizer.execute(&proposal, false));
    match result {
        Ok(report) => update_automatic_status(
            state,
            Some(report.entry.action_id),
            Some(format!("{:?}", report.entry.status)),
            Some(report.entry.summary),
            now,
        ),
        Err(error) => update_automatic_status(
            state,
            Some("power.plan.switch".to_string()),
            Some("error".to_string()),
            Some(error.to_string()),
            now,
        ),
    }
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
            match sample_and_store(state.inner()) {
                Ok(sample) => maybe_automatically_optimize(state.inner(), &sample.snapshot),
                Err(error) => eprintln!("aiso: sampling failed: {error}"),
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

/// Returns the automatic optimization state and the last audited decision.
#[tauri::command]
fn automatic_optimization_status(
    state: State<'_, AppState>,
) -> Result<AutomaticOptimizationStatusDto, String> {
    state
        .automatic_optimization_status
        .lock()
        .map(|status| status.clone())
        .map_err(|_| "automatic optimization state is unavailable".to_string())
}

/// Enables or disables automatic optimization. It remains disabled by default;
/// the dashboard asks for confirmation before calling this command.
#[tauri::command]
fn set_automatic_optimization(
    state: State<'_, AppState>,
    enabled: bool,
) -> Result<AutomaticOptimizationStatusDto, String> {
    state
        .store
        .remember(
            MemoryDomain::Preference,
            Some(AUTO_OPTIMIZATION_PREFERENCE_KEY),
            &serde_json::json!(enabled),
            1.0,
        )
        .map_err(|err| err.to_string())?;
    state
        .automatic_optimization_enabled
        .store(enabled, Ordering::Relaxed);
    let mut status = state
        .automatic_optimization_status
        .lock()
        .map_err(|_| "automatic optimization state is unavailable".to_string())?;
    status.enabled = enabled;
    Ok(status.clone())
}

/// Returns Argus-style process, network, service, GPU and SMART inventory
/// without blocking the UI thread.
#[tauri::command]
async fn platform_snapshot() -> Result<PlatformSnapshot, String> {
    tauri::async_runtime::spawn_blocking(aiso_platform::snapshot)
        .await
        .map_err(|err| err.to_string())
}

/// Terminates a process only after the UI has explicitly confirmed the action.
#[tauri::command]
fn terminate_process(pid: u32, confirmed: bool) -> Result<(), String> {
    if !confirmed {
        return Err("process termination requires explicit confirmation".to_string());
    }
    aiso_platform::terminate_process(pid).map_err(|err| err.to_string())
}

/// Changes a process priority only after explicit UI confirmation.
#[tauri::command]
fn set_process_priority(pid: u32, priority: String, confirmed: bool) -> Result<(), String> {
    if !confirmed {
        return Err("process priority changes require explicit confirmation".to_string());
    }
    aiso_platform::set_process_priority(pid, &priority).map_err(|err| err.to_string())
}

/// Starts, stops or restarts a service only after explicit UI confirmation.
#[tauri::command]
fn service_action(name: String, action: String, confirmed: bool) -> Result<(), String> {
    if !confirmed {
        return Err("service changes require explicit confirmation".to_string());
    }
    aiso_platform::service_action(&name, &action).map_err(|err| err.to_string())
}

/// Changes a service startup mode only after explicit UI confirmation.
#[tauri::command]
fn set_service_start_mode(name: String, start_mode: String, confirmed: bool) -> Result<(), String> {
    if !confirmed {
        return Err("service startup mode changes require explicit confirmation".to_string());
    }
    aiso_platform::set_service_start_mode(&name, &start_mode).map_err(|err| err.to_string())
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
            let automatic_enabled = store
                .latest(MemoryDomain::Preference, AUTO_OPTIMIZATION_PREFERENCE_KEY)?
                .map(|entry| entry.content == serde_json::json!(true))
                .unwrap_or(false);
            let source = SysinfoSource::new()?;
            app.manage(AppState {
                store,
                source: Mutex::new(source),
                monitoring_paused: AtomicBool::new(paused),
                automatic_optimization_enabled: AtomicBool::new(automatic_enabled),
                automatic_optimization_last_run_ms: AtomicI64::new(0),
                automatic_optimization_status: Mutex::new(initial_automatic_status(
                    automatic_enabled,
                )),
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
            automatic_optimization_status,
            set_automatic_optimization,
            platform_snapshot,
            terminate_process,
            set_process_priority,
            service_action,
            set_service_start_mode,
            get_start_at_login,
            set_start_at_login
        ])
        .run(tauri::generate_context!())
        .expect("error while running AISO desktop");
}

/// Runs the installed desktop binary as a local MCP stdio server.
pub fn run_mcp() -> Result<(), String> {
    aiso::mcp::serve_stdio()
}
