//! Windows platform capabilities used by the dashboard and MCP server.
//!
//! Inventory methods are read-only and never fabricate values for unavailable
//! sensors. Mutating methods are deliberately small, validate their inputs,
//! enforce protected-process and protected-service guards, and are only called
//! after an explicit user confirmation from the desktop layer. Automatic
//! optimization and MCP tools never call mutating methods.

use std::collections::HashMap;
use std::process::Command;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::Value;
use sysinfo::{MINIMUM_CPU_UPDATE_INTERVAL, Pid, ProcessesToUpdate, System};

/// A process row suitable for the dashboard or an MCP response.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ManagedProcess {
    pub pid: u32,
    #[serde(default)]
    pub parent_pid: Option<u32>,
    pub name: String,
    pub executable: Option<String>,
    pub status: String,
    pub cpu_usage_pct: f32,
    pub memory_bytes: u64,
    #[serde(default)]
    pub disk_read_bytes: u64,
    #[serde(default)]
    pub disk_written_bytes: u64,
    #[serde(default)]
    pub run_time_secs: u64,
}

/// One local TCP or UDP endpoint.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NetworkEndpoint {
    pub protocol: String,
    pub local_address: String,
    pub local_port: u16,
    pub remote_address: Option<String>,
    pub remote_port: Option<u16>,
    pub state: Option<String>,
    pub pid: u32,
    #[serde(default)]
    pub process_name: Option<String>,
}

/// A Windows service inventory row.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ServiceInfo {
    pub name: String,
    pub display_name: String,
    pub state: String,
    pub start_mode: String,
    pub path: Option<String>,
    pub account: Option<String>,
}

/// A best-effort GPU inventory and live counter row.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GpuInfo {
    pub name: String,
    pub driver_version: Option<String>,
    pub adapter_ram_bytes: Option<u64>,
    pub video_processor: Option<String>,
    pub status: Option<String>,
    #[serde(default)]
    pub pnp_device_id: Option<String>,
    #[serde(default)]
    pub dedicated_vram_used_bytes: Option<u64>,
    #[serde(default)]
    pub shared_vram_used_bytes: Option<u64>,
    #[serde(default)]
    pub utilization_pct: Option<f64>,
    #[serde(default)]
    pub temperature_celsius: Option<f64>,
    #[serde(default)]
    pub power_watts: Option<f64>,
    #[serde(default)]
    pub is_virtual: bool,
    #[serde(default)]
    pub source: Option<String>,
}

/// A best-effort physical-disk / SMART reliability row.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SmartDiskInfo {
    pub name: String,
    pub serial: Option<String>,
    pub media_type: Option<String>,
    #[serde(default)]
    pub bus_type: Option<String>,
    #[serde(default)]
    pub firmware_version: Option<String>,
    pub health_status: Option<String>,
    pub operational_status: Option<String>,
    pub size_bytes: Option<u64>,
    pub temperature_celsius: Option<f64>,
    #[serde(default)]
    pub temperature_max_celsius: Option<f64>,
    #[serde(default)]
    pub power_on_hours: Option<u64>,
    pub read_errors_total: Option<u64>,
    #[serde(default)]
    pub write_errors_total: Option<u64>,
    #[serde(default)]
    pub read_errors_uncorrected: Option<u64>,
    #[serde(default)]
    pub write_errors_uncorrected: Option<u64>,
    #[serde(default)]
    pub read_latency_max_ms: Option<u64>,
    #[serde(default)]
    pub write_latency_max_ms: Option<u64>,
    #[serde(default)]
    pub flush_latency_max_ms: Option<u64>,
    pub wear: Option<f64>,
    #[serde(default)]
    pub source: Option<String>,
    #[serde(default)]
    pub counters_note: Option<String>,
}

/// A combined Argus-style local system inventory snapshot.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlatformSnapshot {
    pub processes: Vec<ManagedProcess>,
    pub network: Vec<NetworkEndpoint>,
    pub services: Vec<ServiceInfo>,
    pub gpus: Vec<GpuInfo>,
    pub smart_disks: Vec<SmartDiskInfo>,
    pub warnings: Vec<String>,
}

/// Errors returned by platform operations.
#[derive(Debug, thiserror::Error)]
pub enum PlatformError {
    #[error("platform capability is only available on Windows")]
    Unsupported,
    #[error("Windows command failed: {0}")]
    Command(String),
    #[error("Windows command returned invalid JSON: {0}")]
    Parse(String),
    #[error("process {0} was not found")]
    ProcessNotFound(u32),
    #[error("process {0} is protected and cannot be managed by AISO")]
    ProtectedProcess(String),
    #[error("service name is invalid")]
    InvalidServiceName,
    #[error("service {0} is protected and cannot be managed by AISO")]
    ProtectedService(String),
    #[error("service action is invalid")]
    InvalidServiceAction,
    #[error("service start mode is invalid (expected auto, demand or disabled)")]
    InvalidServiceStartMode,
    #[error("process priority is invalid")]
    InvalidPriority,
}

#[derive(Debug, Default, Deserialize)]
struct BatchedPayload {
    #[serde(default)]
    network: Option<Value>,
    #[serde(default)]
    services: Option<Value>,
    #[serde(default)]
    gpus: Option<Value>,
    #[serde(default)]
    smart_disks: Option<Value>,
    #[serde(default)]
    gpu_counters: Option<GpuCountersPayload>,
    #[serde(default)]
    warnings: Vec<String>,
}

#[derive(Debug, Default, Deserialize)]
struct GpuCountersPayload {
    #[serde(default)]
    dedicated_used_bytes: Option<u64>,
    #[serde(default)]
    shared_used_bytes: Option<u64>,
    #[serde(default)]
    utilization_pct: Option<f64>,
}

#[derive(Debug)]
struct NvidiaGpuMetrics {
    name: String,
    driver_version: Option<String>,
    total_bytes: Option<u64>,
    used_bytes: Option<u64>,
    utilization_pct: Option<f64>,
    temperature_celsius: Option<f64>,
    power_watts: Option<f64>,
}

/// Collects a bounded process inventory with a real CPU delta interval.
pub fn processes(limit: usize) -> Result<Vec<ManagedProcess>, PlatformError> {
    let (mut rows, _) = collect_processes_with_map(true)?;
    rows.truncate(limit);
    Ok(rows)
}

/// Filters and sorts a process list according to read-only query options.
pub fn filter_and_sort_processes(
    mut rows: Vec<ManagedProcess>,
    filter: Option<&str>,
    sort_by: Option<&str>,
    limit: usize,
) -> Vec<ManagedProcess> {
    if let Some(needle) = filter
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_ascii_lowercase)
    {
        rows.retain(|row| {
            row.name.to_ascii_lowercase().contains(&needle)
                || row
                    .executable
                    .as_deref()
                    .is_some_and(|exe| exe.to_ascii_lowercase().contains(&needle))
                || row.pid.to_string().contains(&needle)
        });
    }

    match sort_by.unwrap_or("memory") {
        "cpu" => rows.sort_by(|left, right| {
            right
                .cpu_usage_pct
                .total_cmp(&left.cpu_usage_pct)
                .then_with(|| right.memory_bytes.cmp(&left.memory_bytes))
                .then_with(|| left.pid.cmp(&right.pid))
        }),
        "pid" => rows.sort_by_key(|row| row.pid),
        "name" => rows.sort_by(|left, right| {
            left.name
                .to_ascii_lowercase()
                .cmp(&right.name.to_ascii_lowercase())
                .then_with(|| left.pid.cmp(&right.pid))
        }),
        _ => rows.sort_by(|left, right| {
            right
                .memory_bytes
                .cmp(&left.memory_bytes)
                .then_with(|| left.pid.cmp(&right.pid))
        }),
    }

    rows.truncate(limit);
    rows
}

/// Filters network endpoints by listening state, port, protocol or text query.
pub fn filter_network_endpoints(
    mut rows: Vec<NetworkEndpoint>,
    listening_only: bool,
    port: Option<u16>,
    protocol: Option<&str>,
    filter: Option<&str>,
    limit: usize,
) -> Vec<NetworkEndpoint> {
    if listening_only {
        rows.retain(|row| {
            row.state
                .as_deref()
                .is_some_and(|state| state.eq_ignore_ascii_case("listen"))
        });
    }
    if let Some(port) = port {
        rows.retain(|row| row.local_port == port || row.remote_port == Some(port));
    }
    if let Some(proto) = protocol.map(str::trim).filter(|s| !s.is_empty()) {
        rows.retain(|row| row.protocol.eq_ignore_ascii_case(proto));
    }
    if let Some(needle) = filter
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_ascii_lowercase)
    {
        rows.retain(|row| {
            row.local_address.to_ascii_lowercase().contains(&needle)
                || row.local_port.to_string().contains(&needle)
                || row
                    .remote_address
                    .as_deref()
                    .is_some_and(|addr| addr.to_ascii_lowercase().contains(&needle))
                || row
                    .remote_port
                    .is_some_and(|p| p.to_string().contains(&needle))
                || row
                    .process_name
                    .as_deref()
                    .is_some_and(|name| name.to_ascii_lowercase().contains(&needle))
                || row.pid.to_string().contains(&needle)
        });
    }
    rows.truncate(limit);
    rows
}

/// Filters Windows services by state and substring query.
pub fn filter_services(
    mut rows: Vec<ServiceInfo>,
    state: Option<&str>,
    filter: Option<&str>,
    limit: usize,
) -> Vec<ServiceInfo> {
    if let Some(expected) = state.map(str::trim).filter(|s| !s.is_empty()) {
        rows.retain(|row| row.state.eq_ignore_ascii_case(expected));
    }
    if let Some(needle) = filter
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_ascii_lowercase)
    {
        rows.retain(|row| {
            row.name.to_ascii_lowercase().contains(&needle)
                || row.display_name.to_ascii_lowercase().contains(&needle)
                || row
                    .path
                    .as_deref()
                    .is_some_and(|path| path.to_ascii_lowercase().contains(&needle))
        });
    }
    rows.truncate(limit);
    rows
}

fn collect_processes_with_map(
    measure_cpu: bool,
) -> Result<(Vec<ManagedProcess>, HashMap<u32, String>), PlatformError> {
    let mut system = System::new().map_err(|error| PlatformError::Command(error.to_string()))?;
    let _ = system.refresh_processes(ProcessesToUpdate::All, true);
    if measure_cpu {
        std::thread::sleep(MINIMUM_CPU_UPDATE_INTERVAL.max(Duration::from_millis(200)));
        let _ = system.refresh_processes(ProcessesToUpdate::All, true);
    }

    let mut pid_names = HashMap::with_capacity(system.processes().len());
    let mut rows = Vec::with_capacity(system.processes().len());
    for process in system.processes().values() {
        let pid = process.pid().as_u32();
        let name = process.name().to_string_lossy().into_owned();
        pid_names.insert(pid, name.clone());
        let disk = process.disk_usage();
        rows.push(ManagedProcess {
            pid,
            parent_pid: process.parent().map(Pid::as_u32),
            name,
            executable: process
                .exe()
                .map(|path| path.to_string_lossy().into_owned()),
            status: format!("{:?}", process.status()),
            cpu_usage_pct: process.cpu_usage(),
            memory_bytes: process.memory(),
            disk_read_bytes: disk.total_read_bytes,
            disk_written_bytes: disk.total_written_bytes,
            run_time_secs: process.run_time(),
        });
    }
    rows.sort_by(|left, right| {
        right
            .memory_bytes
            .cmp(&left.memory_bytes)
            .then_with(|| left.pid.cmp(&right.pid))
    });
    Ok((rows, pid_names))
}

fn pid_name_map() -> HashMap<u32, String> {
    collect_processes_with_map(false)
        .map(|(_, map)| map)
        .unwrap_or_default()
}

fn attach_process_names(endpoints: &mut [NetworkEndpoint], pid_names: &HashMap<u32, String>) {
    for endpoint in endpoints {
        endpoint.process_name = pid_names.get(&endpoint.pid).cloned();
    }
}

/// Requests termination of one process after validating that it is not a
/// Windows core process or AISO itself.
pub fn terminate_process(pid: u32) -> Result<(), PlatformError> {
    let mut system = System::new().map_err(|error| PlatformError::Command(error.to_string()))?;
    let _ = system.refresh_processes(ProcessesToUpdate::All, true);
    let process = system
        .process(Pid::from_u32(pid))
        .ok_or(PlatformError::ProcessNotFound(pid))?;
    let name = process.name().to_string_lossy().into_owned();
    if is_protected_process(pid, &name) {
        return Err(PlatformError::ProtectedProcess(name));
    }
    if !process.kill() {
        return Err(PlatformError::Command(format!(
            "Windows refused to terminate {name} (pid {pid})"
        )));
    }
    Ok(())
}

/// Changes a process priority after enforcing protected-process checks and a
/// validated priority class allow-list. Never called by automatic optimization
/// or MCP tools.
pub fn set_process_priority(pid: u32, priority: &str) -> Result<(), PlatformError> {
    let priority = match priority {
        "Idle" | "BelowNormal" | "Normal" | "AboveNormal" | "High" => priority,
        _ => return Err(PlatformError::InvalidPriority),
    };
    let mut system = System::new().map_err(|error| PlatformError::Command(error.to_string()))?;
    let _ = system.refresh_processes(ProcessesToUpdate::All, true);
    let process = system
        .process(Pid::from_u32(pid))
        .ok_or(PlatformError::ProcessNotFound(pid))?;
    let name = process.name().to_string_lossy().into_owned();
    if is_protected_process(pid, &name) {
        return Err(PlatformError::ProtectedProcess(name));
    }
    let script = format!(
        "$process = Get-Process -Id {pid} -ErrorAction Stop; $process.PriorityClass = '{priority}'"
    );
    run_powershell(&script).map(|_| ())
}

/// Returns local TCP and UDP endpoints enriched with owning process names.
pub fn network_endpoints() -> Result<Vec<NetworkEndpoint>, PlatformError> {
    let value = run_powershell(&network_ps_script())?;
    let mut endpoints: Vec<NetworkEndpoint> = deserialize_items(value)?;
    attach_process_names(&mut endpoints, &pid_name_map());
    Ok(endpoints)
}

/// Returns Windows service inventory without changing service state.
pub fn services() -> Result<Vec<ServiceInfo>, PlatformError> {
    let value = run_powershell(services_ps_script())?;
    let mut rows: Vec<ServiceInfo> = deserialize_items(value)?;
    rows.sort_by(|left, right| {
        left.name
            .to_ascii_lowercase()
            .cmp(&right.name.to_ascii_lowercase())
    });
    Ok(rows)
}

/// Starts, stops or restarts one explicitly named service. The desktop layer
/// requires a confirmation dialog before calling this function.
pub fn service_action(name: &str, action: &str) -> Result<(), PlatformError> {
    if !valid_service_name(name) {
        return Err(PlatformError::InvalidServiceName);
    }
    if is_protected_service(name) {
        return Err(PlatformError::ProtectedService(name.to_string()));
    }
    match action {
        "start" | "stop" => run_sc(&[action, name]),
        "restart" => {
            if let Err(error) = run_sc(&["stop", name]) {
                let message = error.to_string();
                let already_stopped = message.contains("1062")
                    || message
                        .to_ascii_lowercase()
                        .contains("has not been started");
                if !already_stopped {
                    return Err(error);
                }
            }
            wait_for_service_stopped(name, Duration::from_secs(10))?;
            run_sc(&["start", name])
        }
        _ => Err(PlatformError::InvalidServiceAction),
    }
}

/// Changes a Windows service startup mode (`auto`, `demand` or `disabled`).
/// Enforces name validation and protected-service guards.
pub fn set_service_start_mode(name: &str, start_mode: &str) -> Result<(), PlatformError> {
    if !valid_service_name(name) {
        return Err(PlatformError::InvalidServiceName);
    }
    if is_protected_service(name) {
        return Err(PlatformError::ProtectedService(name.to_string()));
    }
    let normalized = match start_mode.to_ascii_lowercase().as_str() {
        "auto" | "automatic" => "auto",
        "demand" | "manual" => "demand",
        "disabled" => "disabled",
        _ => return Err(PlatformError::InvalidServiceStartMode),
    };
    run_sc(&["config", name, "start=", normalized])
}

/// Returns GPU inventory enriched with 64-bit registry VRAM, Windows GPU
/// performance counters (when unambiguous), and `nvidia-smi` telemetry if installed.
pub fn gpus() -> Result<Vec<GpuInfo>, PlatformError> {
    let script = format!(
        r#"
$gpus = @({gpus})
$counters = $null
{counters}
[pscustomobject]@{{ gpus = $gpus; gpu_counters = $counters }} | ConvertTo-Json -Depth 6 -Compress
"#,
        gpus = gpus_ps_script(),
        counters = gpu_counters_ps_script(),
    );
    let value = run_powershell(&script)?;
    let payload: BatchedPayload =
        serde_json::from_value(value).map_err(|error| PlatformError::Parse(error.to_string()))?;
    let mut rows: Vec<GpuInfo> = match payload.gpus {
        Some(value) => deserialize_items(value)?,
        None => Vec::new(),
    };
    finalize_gpus(&mut rows, payload.gpu_counters.as_ref());
    Ok(rows)
}

/// Returns physical disks and best-effort Windows Storage Reliability Counter
/// (SMART) data, falling back to `smartctl --json` when installed.
pub fn smart_disks() -> Result<Vec<SmartDiskInfo>, PlatformError> {
    let value = run_powershell(smart_ps_script())?;
    let mut rows: Vec<SmartDiskInfo> = deserialize_items(value)?;
    finalize_smart_disks(&mut rows);
    Ok(rows)
}

/// Collects all Argus-style inventory sections in a single batched PowerShell
/// call plus `sysinfo` and optional `nvidia-smi`, preserving partial results
/// when an optional Windows provider is unavailable.
pub fn snapshot() -> PlatformSnapshot {
    let mut warnings = Vec::new();
    let (mut processes, pid_names) = match collect_processes_with_map(true) {
        Ok(result) => result,
        Err(error) => {
            warnings.push(format!("process inventory: {error}"));
            (Vec::new(), HashMap::new())
        }
    };
    processes.truncate(200);

    let mut network: Vec<NetworkEndpoint> = Vec::new();
    let mut services: Vec<ServiceInfo> = Vec::new();
    let mut gpus: Vec<GpuInfo> = Vec::new();
    let mut smart_disks: Vec<SmartDiskInfo> = Vec::new();

    match run_powershell(&batched_ps_script()) {
        Ok(value) => match serde_json::from_value::<BatchedPayload>(value) {
            Ok(payload) => {
                warnings.extend(payload.warnings);
                network = match payload.network {
                    Some(v) => {
                        collect_or_warn("network inventory", deserialize_items(v), &mut warnings)
                    }
                    None => Vec::new(),
                };
                attach_process_names(&mut network, &pid_names);

                services = match payload.services {
                    Some(v) => {
                        collect_or_warn("service inventory", deserialize_items(v), &mut warnings)
                    }
                    None => Vec::new(),
                };
                services.sort_by(|left, right| {
                    left.name
                        .to_ascii_lowercase()
                        .cmp(&right.name.to_ascii_lowercase())
                });

                gpus = match payload.gpus {
                    Some(v) => {
                        collect_or_warn("GPU inventory", deserialize_items(v), &mut warnings)
                    }
                    None => Vec::new(),
                };
                finalize_gpus(&mut gpus, payload.gpu_counters.as_ref());

                smart_disks = match payload.smart_disks {
                    Some(v) => {
                        collect_or_warn("SMART inventory", deserialize_items(v), &mut warnings)
                    }
                    None => Vec::new(),
                };
                finalize_smart_disks(&mut smart_disks);
            }
            Err(error) => warnings.push(format!("batched inventory parse: {error}")),
        },
        Err(error) => warnings.push(format!("platform inventory: {error}")),
    }

    PlatformSnapshot {
        processes,
        network,
        services,
        gpus,
        smart_disks,
        warnings,
    }
}

fn finalize_gpus(rows: &mut [GpuInfo], counters: Option<&GpuCountersPayload>) {
    for gpu in rows.iter_mut() {
        gpu.is_virtual = is_virtual_gpu(&gpu.name, gpu.pnp_device_id.as_deref());
        if gpu.source.is_none() {
            gpu.source = Some("windows-cim".to_string());
        }
    }

    if let Some(nvidia_rows) = query_nvidia_smi() {
        for nv in nvidia_rows {
            if let Some(gpu) = rows.iter_mut().find(|gpu| {
                !gpu.is_virtual
                    && (gpu.name.eq_ignore_ascii_case(&nv.name)
                        || gpu
                            .name
                            .to_ascii_lowercase()
                            .contains(&nv.name.to_ascii_lowercase())
                        || nv
                            .name
                            .to_ascii_lowercase()
                            .contains(&gpu.name.to_ascii_lowercase()))
            }) {
                if nv.driver_version.is_some() {
                    gpu.driver_version = nv.driver_version;
                }
                if nv.total_bytes.is_some() {
                    gpu.adapter_ram_bytes = nv.total_bytes;
                }
                gpu.dedicated_vram_used_bytes = nv.used_bytes;
                gpu.utilization_pct = nv.utilization_pct;
                gpu.temperature_celsius = nv.temperature_celsius;
                gpu.power_watts = nv.power_watts;
                gpu.source = Some("nvidia-smi".to_string());
            }
        }
    }

    // Only attribute aggregate Windows GPU performance counters when there is a
    // single physical GPU without vendor-specific telemetry, avoiding misattribution
    // across multi-GPU setups.
    let physical_indices: Vec<usize> = rows
        .iter()
        .enumerate()
        .filter(|(_, gpu)| !gpu.is_virtual)
        .map(|(index, _)| index)
        .collect();
    if physical_indices.len() == 1
        && let Some(counters) = counters
    {
        let gpu = &mut rows[physical_indices[0]];
        if gpu.source.as_deref() != Some("nvidia-smi") {
            let mut used_counter = false;
            if gpu.dedicated_vram_used_bytes.is_none() && counters.dedicated_used_bytes.is_some() {
                gpu.dedicated_vram_used_bytes = counters.dedicated_used_bytes;
                used_counter = true;
            }
            if gpu.shared_vram_used_bytes.is_none() && counters.shared_used_bytes.is_some() {
                gpu.shared_vram_used_bytes = counters.shared_used_bytes;
                used_counter = true;
            }
            if gpu.utilization_pct.is_none() && counters.utilization_pct.is_some() {
                gpu.utilization_pct = counters.utilization_pct;
                used_counter = true;
            }
            if used_counter {
                gpu.source = Some("windows-cim+counters".to_string());
            }
        }
    }

    rows.sort_by(|left, right| {
        left.is_virtual
            .cmp(&right.is_virtual)
            .then_with(|| left.name.cmp(&right.name))
    });
}

fn finalize_smart_disks(rows: &mut [SmartDiskInfo]) {
    let outcome = enrich_smart_with_smartctl(rows);
    annotate_smart_disks(rows, outcome);
}

#[derive(Debug, Default)]
struct SmartctlOutcome {
    installed: bool,
    access_denied: bool,
}

#[derive(Debug, Default)]
struct SmartctlDevice {
    model_name: Option<String>,
    serial_number: Option<String>,
    firmware_version: Option<String>,
    size_bytes: Option<u64>,
    health_status: Option<String>,
    temperature_celsius: Option<f64>,
    power_on_hours: Option<u64>,
    wear: Option<f64>,
    read_errors_uncorrected: Option<u64>,
    has_counters: bool,
}

fn has_smart_reliability(disk: &SmartDiskInfo) -> bool {
    disk.temperature_celsius.is_some()
        || disk.wear.is_some()
        || disk.power_on_hours.is_some()
        || disk.read_errors_total.is_some()
        || disk.write_errors_total.is_some()
        || disk.read_errors_uncorrected.is_some()
}

fn annotate_smart_disks(rows: &mut [SmartDiskInfo], smartctl: SmartctlOutcome) {
    for disk in rows {
        if has_smart_reliability(disk) {
            if disk.source.is_none() {
                disk.source = Some("storage-reliability".to_string());
            }
            disk.counters_note = None;
        } else {
            disk.source = Some("physical-disk".to_string());
            disk.counters_note = Some(if smartctl.access_denied {
                "smartctl is installed, but reading raw SMART counters requires running AISO as Administrator (access denied on PhysicalDrive)."
                    .to_string()
            } else if smartctl.installed {
                "Detailed SMART counters unavailable for this drive (unsupported bridge or requires administrator rights)."
                    .to_string()
            } else {
                "Detailed SMART counters unavailable (may require administrator rights, smartctl, or a supported storage controller)."
                    .to_string()
            });
        }
    }
}

fn find_smartctl() -> Option<std::path::PathBuf> {
    #[cfg(not(windows))]
    {
        return None;
    }

    #[cfg(windows)]
    {
        let mut probe = Command::new("smartctl");
        configure_hidden(&mut probe);
        if probe
            .arg("--version")
            .output()
            .is_ok_and(|o| o.status.success())
        {
            return Some(std::path::PathBuf::from("smartctl"));
        }
        for candidate in [
            r"C:\Program Files\smartmontools\bin\smartctl.exe",
            r"C:\Program Files (x86)\smartmontools\bin\smartctl.exe",
        ] {
            let path = std::path::PathBuf::from(candidate);
            if path.is_file() {
                return Some(path);
            }
        }
        None
    }
}

fn enrich_smart_with_smartctl(rows: &mut [SmartDiskInfo]) -> SmartctlOutcome {
    let mut outcome = SmartctlOutcome::default();
    if rows.is_empty() || rows.iter().all(has_smart_reliability) {
        return outcome;
    }
    let Some(exe) = find_smartctl() else {
        return outcome;
    };
    outcome.installed = true;

    let mut scan_cmd = Command::new(&exe);
    #[cfg(windows)]
    configure_hidden(&mut scan_cmd);
    let Ok(scan_out) = scan_cmd.args(["--scan", "--json"]).output() else {
        return outcome;
    };
    let Ok(scan_json) = serde_json::from_slice::<Value>(&scan_out.stdout) else {
        return outcome;
    };
    let Some(devices) = scan_json.get("devices").and_then(Value::as_array) else {
        return outcome;
    };

    for dev in devices {
        let Some(name) = dev.get("name").and_then(Value::as_str) else {
            continue;
        };
        let dev_type = dev.get("type").and_then(Value::as_str);
        let mut cmd = Command::new(&exe);
        #[cfg(windows)]
        configure_hidden(&mut cmd);
        cmd.args(["-i", "-H", "-A", "--json"]);
        if let Some(t) = dev_type.filter(|s| !s.is_empty()) {
            cmd.args(["-d", t]);
        }
        cmd.arg(name);
        let Ok(out) = cmd.output() else {
            continue;
        };
        let Ok(json) = serde_json::from_slice::<Value>(&out.stdout) else {
            continue;
        };
        if smartctl_reports_access_denied(&json) {
            outcome.access_denied = true;
            continue;
        }
        let parsed = parse_smartctl_device_json(&json);
        if !parsed.has_counters && parsed.health_status.is_none() {
            continue;
        }
        if let Some(target) = match_smart_disk_mut(rows, &parsed) {
            if parsed.firmware_version.is_some() && target.firmware_version.is_none() {
                target.firmware_version = parsed.firmware_version;
            }
            if parsed.size_bytes.is_some() && target.size_bytes.is_none() {
                target.size_bytes = parsed.size_bytes;
            }
            if parsed.health_status.is_some() && target.health_status.is_none() {
                target.health_status = parsed.health_status;
            }
            if parsed.temperature_celsius.is_some() && target.temperature_celsius.is_none() {
                target.temperature_celsius = parsed.temperature_celsius;
            }
            if parsed.power_on_hours.is_some() && target.power_on_hours.is_none() {
                target.power_on_hours = parsed.power_on_hours;
            }
            if parsed.wear.is_some() && target.wear.is_none() {
                target.wear = parsed.wear;
            }
            if parsed.read_errors_uncorrected.is_some() && target.read_errors_uncorrected.is_none()
            {
                target.read_errors_uncorrected = parsed.read_errors_uncorrected;
            }
            if parsed.has_counters {
                target.source = Some("smartctl".to_string());
            }
        }
    }
    outcome
}

fn match_smart_disk_mut<'a>(
    rows: &'a mut [SmartDiskInfo],
    dev: &SmartctlDevice,
) -> Option<&'a mut SmartDiskInfo> {
    if let Some(serial) = dev
        .serial_number
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        && let Some(idx) = rows.iter().position(|disk| {
            disk.serial
                .as_deref()
                .map(str::trim)
                .is_some_and(|s| s.eq_ignore_ascii_case(serial))
        })
    {
        return Some(&mut rows[idx]);
    }
    if let Some(model) = dev.model_name.as_deref().map(|s| s.to_ascii_lowercase()) {
        let model_tokens: Vec<&str> = model.split_whitespace().collect();
        if let Some(idx) = rows.iter().position(|disk| {
            let lower_name = disk.name.to_ascii_lowercase();
            lower_name.contains(&model)
                || model.contains(&lower_name)
                || (model_tokens.len() >= 2
                    && lower_name.contains(model_tokens[0])
                    && lower_name.contains(model_tokens[1]))
        }) {
            return Some(&mut rows[idx]);
        }
    }
    None
}

fn smartctl_reports_access_denied(value: &Value) -> bool {
    value
        .pointer("/smartctl/messages")
        .and_then(Value::as_array)
        .is_some_and(|messages| {
            messages.iter().any(|msg| {
                msg.get("string")
                    .and_then(Value::as_str)
                    .is_some_and(|text| {
                        text.contains("Error=5")
                            || text.to_ascii_lowercase().contains("access denied")
                    })
            })
        })
}

fn parse_smartctl_device_json(value: &Value) -> SmartctlDevice {
    let model_name = value
        .get("model_name")
        .and_then(Value::as_str)
        .map(str::to_string);
    let serial_number = value
        .get("serial_number")
        .and_then(Value::as_str)
        .map(str::to_string);
    let firmware_version = value
        .get("firmware_version")
        .and_then(Value::as_str)
        .map(str::to_string);
    let size_bytes = value
        .pointer("/user_capacity/bytes")
        .and_then(Value::as_u64);
    let health_status = value
        .pointer("/smart_status/passed")
        .and_then(Value::as_bool)
        .map(|passed| if passed { "Healthy" } else { "Warning" }.to_string());

    let nvme = value.get("nvme_smart_health_information_log");
    let temperature_celsius = value
        .pointer("/temperature/current")
        .and_then(Value::as_f64)
        .or_else(|| {
            nvme.and_then(|log| log.get("temperature"))
                .and_then(Value::as_f64)
        });
    let power_on_hours = value
        .pointer("/power_on_time/hours")
        .and_then(Value::as_u64)
        .or_else(|| {
            nvme.and_then(|log| log.get("power_on_hours"))
                .and_then(Value::as_u64)
        });

    let mut wear = nvme
        .and_then(|log| log.get("percentage_used"))
        .and_then(Value::as_f64);
    let mut read_errors_uncorrected = nvme
        .and_then(|log| log.get("media_errors"))
        .and_then(Value::as_u64);

    if let Some(table) = value
        .pointer("/ata_smart_attributes/table")
        .and_then(Value::as_array)
    {
        for attr in table {
            let id = attr.get("id").and_then(Value::as_u64);
            let raw = attr.pointer("/raw/value").and_then(Value::as_u64);
            let norm = attr.get("value").and_then(Value::as_f64);
            match id {
                // SSD life left (100 -> 0%) converted to wear % (0 -> 100%).
                Some(231 | 202 | 177) if wear.is_none() => {
                    if let Some(life_left) = norm.filter(|v| (0.0..=100.0).contains(v)) {
                        wear = Some(100.0 - life_left);
                    }
                }
                // Reported uncorrectable / offline uncorrectable sectors.
                Some(187 | 198) => {
                    if let Some(count) = raw {
                        read_errors_uncorrected =
                            Some(read_errors_uncorrected.unwrap_or(0).saturating_add(count));
                    }
                }
                _ => {}
            }
        }
    }

    let has_counters = temperature_celsius.is_some()
        || power_on_hours.is_some()
        || wear.is_some()
        || read_errors_uncorrected.is_some();

    SmartctlDevice {
        model_name,
        serial_number,
        firmware_version,
        size_bytes,
        health_status,
        temperature_celsius,
        power_on_hours,
        wear,
        read_errors_uncorrected,
        has_counters,
    }
}

fn is_virtual_gpu(name: &str, pnp_device_id: Option<&str>) -> bool {
    let lower_name = name.to_ascii_lowercase();
    if lower_name.contains("ms idd device")
        || lower_name.contains("indirect display")
        || lower_name.contains("microsoft basic display")
        || lower_name.contains("microsoft remote display")
        || lower_name.contains("parsec virtual")
        || lower_name.contains("virtual display")
    {
        return true;
    }
    if let Some(pnp) = pnp_device_id {
        let upper = pnp.to_ascii_uppercase();
        if upper.starts_with("MS\\IDDBUS") || upper.starts_with("ROOT\\") {
            return true;
        }
    }
    false
}

fn network_ps_script() -> String {
    r#"
$items = @()
if (Get-Command Get-NetTCPConnection -ErrorAction SilentlyContinue) {
  $items += Get-NetTCPConnection -ErrorAction SilentlyContinue | ForEach-Object {
    [pscustomobject]@{
      protocol = 'tcp'; local_address = [string]$_.LocalAddress; local_port = [uint16]$_.LocalPort;
      remote_address = [string]$_.RemoteAddress; remote_port = [uint16]$_.RemotePort;
      state = [string]$_.State; pid = [uint32]$_.OwningProcess
    }
  }
}
if (Get-Command Get-NetUDPEndpoint -ErrorAction SilentlyContinue) {
  $items += Get-NetUDPEndpoint -ErrorAction SilentlyContinue | ForEach-Object {
    [pscustomobject]@{
      protocol = 'udp'; local_address = [string]$_.LocalAddress; local_port = [uint16]$_.LocalPort;
      remote_address = $null; remote_port = $null; state = $null; pid = [uint32]$_.OwningProcess
    }
  }
}
$items | ConvertTo-Json -Compress
"#
    .to_string()
}

fn services_ps_script() -> &'static str {
    r#"
Get-CimInstance Win32_Service -ErrorAction Stop | ForEach-Object {
  [pscustomobject]@{
    name = [string]$_.Name; display_name = [string]$_.DisplayName;
    state = [string]$_.State; start_mode = [string]$_.StartMode;
    path = if ($_.PathName) { [string]$_.PathName } else { $null };
    account = if ($_.StartName) { [string]$_.StartName } else { $null }
  }
} | ConvertTo-Json -Compress
"#
}

fn gpus_ps_script() -> &'static str {
    r#"
$regVram = @{}
Get-ItemProperty 'HKLM:\SYSTEM\ControlSet001\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}\0*' -ErrorAction SilentlyContinue | ForEach-Object {
  $desc = $_.DriverDesc
  if (-not $desc) { return }
  $qw = $_.'HardwareInformation.qwMemorySize'
  if ($qw -and $qw -gt 0) {
    $regVram[[string]$desc] = [uint64]$qw
  } elseif ($_.'HardwareInformation.MemorySize' -is [byte[]] -and $_.'HardwareInformation.MemorySize'.Length -ge 4) {
    $val = [BitConverter]::ToUInt32($_.'HardwareInformation.MemorySize', 0)
    if ($val -gt 0) { $regVram[[string]$desc] = [uint64]$val }
  }
}
Get-CimInstance Win32_VideoController -ErrorAction Stop | ForEach-Object {
  $ram = if ($regVram.ContainsKey([string]$_.Name)) {
    $regVram[[string]$_.Name]
  } elseif ($_.AdapterRAM -and $_.AdapterRAM -ge 0) {
    [uint64]$_.AdapterRAM
  } else {
    $null
  }
  [pscustomobject]@{
    name = [string]$_.Name;
    driver_version = if ($_.DriverVersion) { [string]$_.DriverVersion } else { $null };
    adapter_ram_bytes = $ram;
    video_processor = if ($_.VideoProcessor) { [string]$_.VideoProcessor } else { $null };
    status = if ($_.Status) { [string]$_.Status } else { $null };
    pnp_device_id = if ($_.PNPDeviceID) { [string]$_.PNPDeviceID } else { $null }
  }
}
"#
}

fn gpu_counters_ps_script() -> &'static str {
    r#"
try {
  $ded = $null; $shr = $null; $util = $null
  $memSamples = Get-Counter '\GPU Adapter Memory(*)\Dedicated Usage','\GPU Adapter Memory(*)\Shared Usage' -ErrorAction SilentlyContinue
  if ($memSamples) {
    $dSum = 0; $sSum = 0; $hasD = $false; $hasS = $false
    foreach ($s in $memSamples.CounterSamples) {
      if ($s.Path -like '*\dedicated usage') { $dSum += [uint64][math]::Max(0, $s.CookedValue); $hasD = $true }
      elseif ($s.Path -like '*\shared usage') { $sSum += [uint64][math]::Max(0, $s.CookedValue); $hasS = $true }
    }
    if ($hasD) { $ded = [uint64]$dSum }
    if ($hasS) { $shr = [uint64]$sSum }
  }
  $engSamples = Get-Counter '\GPU Engine(*)\Utilization Percentage' -ErrorAction SilentlyContinue
  if ($engSamples) {
    $byType = @{}
    foreach ($s in $engSamples.CounterSamples) {
      if ($s.Path -match 'engtype_([^\\)]+)') {
        $t = $matches[1]
        if (-not $byType.ContainsKey($t)) { $byType[$t] = 0.0 }
        $byType[$t] += [double]$s.CookedValue
      }
    }
    if ($byType.Count -gt 0) {
      $maxUtil = ($byType.Values | Measure-Object -Maximum).Maximum
      $util = [math]::Round([math]::Min(100.0, [math]::Max(0.0, $maxUtil)), 1)
    }
  }
  if ($ded -ne $null -or $shr -ne $null -or $util -ne $null) {
    $counters = [pscustomobject]@{
      dedicated_used_bytes = $ded
      shared_used_bytes = $shr
      utilization_pct = $util
    }
  }
} catch {}
"#
}

fn smart_ps_script() -> &'static str {
    r#"
if (Get-Command Get-PhysicalDisk -ErrorAction SilentlyContinue) {
  Get-PhysicalDisk -ErrorAction Stop | ForEach-Object {
    $disk = $_
    $counter = $disk | Get-StorageReliabilityCounter -ErrorAction SilentlyContinue
    [pscustomobject]@{
      name = [string]$disk.FriendlyName;
      serial = if ($disk.SerialNumber) { [string]$disk.SerialNumber } else { $null };
      media_type = if ($disk.MediaType) { [string]$disk.MediaType } else { $null };
      bus_type = if ($disk.BusType) { [string]$disk.BusType } else { $null };
      firmware_version = if ($disk.FirmwareVersion) { [string]$disk.FirmwareVersion } else { $null };
      health_status = if ($disk.HealthStatus) { [string]$disk.HealthStatus } else { $null };
      operational_status = if ($disk.OperationalStatus) { ([string[]]$disk.OperationalStatus) -join ', ' } else { $null };
      size_bytes = if ($disk.Size -and $disk.Size -ge 0) { [uint64]$disk.Size } else { $null };
      temperature_celsius = if ($counter -and $counter.Temperature -ne $null) { [double]$counter.Temperature } else { $null };
      temperature_max_celsius = if ($counter -and $counter.TemperatureMax -ne $null) { [double]$counter.TemperatureMax } else { $null };
      power_on_hours = if ($counter -and $counter.PowerOnHours -ne $null) { [uint64]$counter.PowerOnHours } else { $null };
      read_errors_total = if ($counter -and $counter.ReadErrorsTotal -ne $null) { [uint64]$counter.ReadErrorsTotal } else { $null };
      write_errors_total = if ($counter -and $counter.WriteErrorsTotal -ne $null) { [uint64]$counter.WriteErrorsTotal } else { $null };
      read_errors_uncorrected = if ($counter -and $counter.ReadErrorsUncorrected -ne $null) { [uint64]$counter.ReadErrorsUncorrected } else { $null };
      write_errors_uncorrected = if ($counter -and $counter.WriteErrorsUncorrected -ne $null) { [uint64]$counter.WriteErrorsUncorrected } else { $null };
      read_latency_max_ms = if ($counter -and $counter.ReadLatencyMax -ne $null) { [uint64]$counter.ReadLatencyMax } else { $null };
      write_latency_max_ms = if ($counter -and $counter.WriteLatencyMax -ne $null) { [uint64]$counter.WriteLatencyMax } else { $null };
      flush_latency_max_ms = if ($counter -and $counter.FlushLatencyMax -ne $null) { [uint64]$counter.FlushLatencyMax } else { $null };
      wear = if ($counter -and $counter.Wear -ne $null) { [double]$counter.Wear } else { $null }
    }
  } | ConvertTo-Json -Compress
}
"#
}

fn batched_ps_script() -> String {
    format!(
        r#"
$warnings = @()
$network = @()
try {{
  if (Get-Command Get-NetTCPConnection -ErrorAction SilentlyContinue) {{
    $network += Get-NetTCPConnection -ErrorAction SilentlyContinue | ForEach-Object {{
      [pscustomobject]@{{
        protocol = 'tcp'; local_address = [string]$_.LocalAddress; local_port = [uint16]$_.LocalPort;
        remote_address = [string]$_.RemoteAddress; remote_port = [uint16]$_.RemotePort;
        state = [string]$_.State; pid = [uint32]$_.OwningProcess
      }}
    }}
  }}
  if (Get-Command Get-NetUDPEndpoint -ErrorAction SilentlyContinue) {{
    $network += Get-NetUDPEndpoint -ErrorAction SilentlyContinue | ForEach-Object {{
      [pscustomobject]@{{
        protocol = 'udp'; local_address = [string]$_.LocalAddress; local_port = [uint16]$_.LocalPort;
        remote_address = $null; remote_port = $null; state = $null; pid = [uint32]$_.OwningProcess
      }}
    }}
  }}
}} catch {{ $warnings += "network inventory: $($_.Exception.Message)" }}

$services = @()
try {{
  $services = @(Get-CimInstance Win32_Service -ErrorAction Stop | ForEach-Object {{
    [pscustomobject]@{{
      name = [string]$_.Name; display_name = [string]$_.DisplayName;
      state = [string]$_.State; start_mode = [string]$_.StartMode;
      path = if ($_.PathName) {{ [string]$_.PathName }} else {{ $null }};
      account = if ($_.StartName) {{ [string]$_.StartName }} else {{ $null }}
    }}
  }})
}} catch {{ $warnings += "service inventory: $($_.Exception.Message)" }}

$gpus = @()
try {{
  $gpus = @({gpus})
}} catch {{ $warnings += "GPU inventory: $($_.Exception.Message)" }}

$counters = $null
{counters}

$smart = @()
try {{
  if (Get-Command Get-PhysicalDisk -ErrorAction SilentlyContinue) {{
    $smart = @(Get-PhysicalDisk -ErrorAction Stop | ForEach-Object {{
      $disk = $_
      $counter = $disk | Get-StorageReliabilityCounter -ErrorAction SilentlyContinue
      [pscustomobject]@{{
        name = [string]$disk.FriendlyName;
        serial = if ($disk.SerialNumber) {{ [string]$disk.SerialNumber }} else {{ $null }};
        media_type = if ($disk.MediaType) {{ [string]$disk.MediaType }} else {{ $null }};
        bus_type = if ($disk.BusType) {{ [string]$disk.BusType }} else {{ $null }};
        firmware_version = if ($disk.FirmwareVersion) {{ [string]$disk.FirmwareVersion }} else {{ $null }};
        health_status = if ($disk.HealthStatus) {{ [string]$disk.HealthStatus }} else {{ $null }};
        operational_status = if ($disk.OperationalStatus) {{ ([string[]]$disk.OperationalStatus) -join ', ' }} else {{ $null }};
        size_bytes = if ($disk.Size -and $disk.Size -ge 0) {{ [uint64]$disk.Size }} else {{ $null }};
        temperature_celsius = if ($counter -and $counter.Temperature -ne $null) {{ [double]$counter.Temperature }} else {{ $null }};
        temperature_max_celsius = if ($counter -and $counter.TemperatureMax -ne $null) {{ [double]$counter.TemperatureMax }} else {{ $null }};
        power_on_hours = if ($counter -and $counter.PowerOnHours -ne $null) {{ [uint64]$counter.PowerOnHours }} else {{ $null }};
        read_errors_total = if ($counter -and $counter.ReadErrorsTotal -ne $null) {{ [uint64]$counter.ReadErrorsTotal }} else {{ $null }};
        write_errors_total = if ($counter -and $counter.WriteErrorsTotal -ne $null) {{ [uint64]$counter.WriteErrorsTotal }} else {{ $null }};
        read_errors_uncorrected = if ($counter -and $counter.ReadErrorsUncorrected -ne $null) {{ [uint64]$counter.ReadErrorsUncorrected }} else {{ $null }};
        write_errors_uncorrected = if ($counter -and $counter.WriteErrorsUncorrected -ne $null) {{ [uint64]$counter.WriteErrorsUncorrected }} else {{ $null }};
        read_latency_max_ms = if ($counter -and $counter.ReadLatencyMax -ne $null) {{ [uint64]$counter.ReadLatencyMax }} else {{ $null }};
        write_latency_max_ms = if ($counter -and $counter.WriteLatencyMax -ne $null) {{ [uint64]$counter.WriteLatencyMax }} else {{ $null }};
        flush_latency_max_ms = if ($counter -and $counter.FlushLatencyMax -ne $null) {{ [uint64]$counter.FlushLatencyMax }} else {{ $null }};
        wear = if ($counter -and $counter.Wear -ne $null) {{ [double]$counter.Wear }} else {{ $null }}
      }}
    }})
  }}
}} catch {{ $warnings += "SMART inventory: $($_.Exception.Message)" }}

[pscustomobject]@{{
  network = $network
  services = $services
  gpus = $gpus
  gpu_counters = $counters
  smart_disks = $smart
  warnings = $warnings
}} | ConvertTo-Json -Depth 6 -Compress
"#,
        gpus = gpus_ps_script(),
        counters = gpu_counters_ps_script(),
    )
}

fn query_nvidia_smi() -> Option<Vec<NvidiaGpuMetrics>> {
    #[cfg(not(windows))]
    {
        return None;
    }

    #[cfg(windows)]
    {
        let mut command = Command::new("nvidia-smi");
        configure_hidden(&mut command);
        let output = command
            .args([
                "--query-gpu=name,driver_version,memory.total,memory.used,utilization.gpu,temperature.gpu,power.draw",
                "--format=csv,noheader,nounits",
            ])
            .output()
            .ok()?;
        if !output.status.success() {
            return None;
        }
        let stdout = String::from_utf8_lossy(&output.stdout);
        let parsed = parse_nvidia_smi_csv(&stdout);
        if parsed.is_empty() {
            None
        } else {
            Some(parsed)
        }
    }
}

fn parse_nvidia_smi_csv(stdout: &str) -> Vec<NvidiaGpuMetrics> {
    stdout
        .lines()
        .filter_map(|line| {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                return None;
            }
            let cols: Vec<&str> = trimmed.split(',').map(str::trim).collect();
            if cols.len() < 7 {
                return None;
            }
            let parse_opt_f64 = |s: &str| {
                if s.eq_ignore_ascii_case("N/A") || s.eq_ignore_ascii_case("[Not Supported]") {
                    None
                } else {
                    s.parse::<f64>().ok()
                }
            };
            let mib_to_bytes =
                |s: &str| parse_opt_f64(s).map(|mib| (mib.max(0.0) * 1024.0 * 1024.0) as u64);
            Some(NvidiaGpuMetrics {
                name: cols[0].to_string(),
                driver_version: if cols[1].is_empty() {
                    None
                } else {
                    Some(cols[1].to_string())
                },
                total_bytes: mib_to_bytes(cols[2]),
                used_bytes: mib_to_bytes(cols[3]),
                utilization_pct: parse_opt_f64(cols[4]),
                temperature_celsius: parse_opt_f64(cols[5]),
                power_watts: parse_opt_f64(cols[6]),
            })
        })
        .collect()
}

fn collect_or_warn<T>(
    label: &str,
    result: Result<Vec<T>, PlatformError>,
    warnings: &mut Vec<String>,
) -> Vec<T> {
    match result {
        Ok(rows) => rows,
        Err(error) => {
            warnings.push(format!("{label}: {error}"));
            Vec::new()
        }
    }
}

fn deserialize_items<T: DeserializeOwned>(value: Value) -> Result<Vec<T>, PlatformError> {
    let values = match value {
        Value::Null => Vec::new(),
        Value::Array(values) => values,
        value => vec![value],
    };
    values
        .into_iter()
        .map(|value| {
            serde_json::from_value(value).map_err(|error| PlatformError::Parse(error.to_string()))
        })
        .collect()
}

#[cfg(windows)]
fn configure_hidden(command: &mut Command) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    command.creation_flags(CREATE_NO_WINDOW);
}

fn run_powershell(script: &str) -> Result<Value, PlatformError> {
    #[cfg(not(windows))]
    {
        let _ = script;
        return Err(PlatformError::Unsupported);
    }

    #[cfg(windows)]
    {
        let mut command = Command::new("powershell.exe");
        configure_hidden(&mut command);
        let output = command
            .args([
                "-NoLogo",
                "-NoProfile",
                "-NonInteractive",
                "-ExecutionPolicy",
                "Bypass",
                "-Command",
                script,
            ])
            .output()
            .map_err(|error| PlatformError::Command(error.to_string()))?;
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
            let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
            let detail = if stderr.is_empty() { stdout } else { stderr };
            return Err(PlatformError::Command(detail));
        }
        let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
        if stdout.is_empty() {
            return Ok(Value::Null);
        }
        serde_json::from_str(&stdout).map_err(|error| PlatformError::Parse(error.to_string()))
    }
}

fn run_sc_output(args: &[&str]) -> Result<String, PlatformError> {
    #[cfg(not(windows))]
    {
        let _ = args;
        return Err(PlatformError::Unsupported);
    }

    #[cfg(windows)]
    {
        let mut command = Command::new("sc.exe");
        configure_hidden(&mut command);
        let output = command
            .args(args)
            .output()
            .map_err(|error| PlatformError::Command(error.to_string()))?;
        let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        if output.status.success() {
            Ok(stdout)
        } else {
            // sc.exe writes diagnostic errors to stdout rather than stderr.
            let detail = if !stderr.is_empty() {
                stderr
            } else if !stdout.is_empty() {
                stdout
            } else {
                format!("sc.exe exited with {}", output.status)
            };
            Err(PlatformError::Command(detail))
        }
    }
}

fn run_sc(args: &[&str]) -> Result<(), PlatformError> {
    run_sc_output(args).map(|_| ())
}

fn wait_for_service_stopped(name: &str, timeout: Duration) -> Result<(), PlatformError> {
    let deadline = Instant::now() + timeout;
    loop {
        let output = run_sc_output(&["query", name])?;
        if parse_sc_query_state(&output).as_deref() == Some("STOPPED") {
            return Ok(());
        }
        if Instant::now() >= deadline {
            return Err(PlatformError::Command(format!(
                "timed out waiting for service {name} to stop"
            )));
        }
        std::thread::sleep(Duration::from_millis(250));
    }
}

fn parse_sc_query_state(output: &str) -> Option<String> {
    for line in output.lines() {
        let trimmed = line.trim();
        if let Some((_, rest)) = trimmed.split_once("STATE")
            && let Some((_, value)) = rest.split_once(':')
            && let Some(state_name) = value.split_whitespace().nth(1)
        {
            return Some(state_name.to_ascii_uppercase());
        }
    }
    None
}

fn is_protected_process(pid: u32, name: &str) -> bool {
    if pid <= 4 || pid == std::process::id() {
        return true;
    }
    matches!(
        name.to_ascii_lowercase().as_str(),
        "aiso.exe"
            | "aiso-desktop.exe"
            | "system"
            | "registry"
            | "smss.exe"
            | "csrss.exe"
            | "wininit.exe"
            | "winlogon.exe"
            | "services.exe"
            | "lsass.exe"
            | "dwm.exe"
            | "fontdrvhost.exe"
    )
}

fn valid_service_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 256
        && name.chars().all(|character| {
            character.is_ascii_alphanumeric() || matches!(character, '_' | '.' | '-')
        })
}

fn is_protected_service(name: &str) -> bool {
    matches!(
        name.to_ascii_lowercase().as_str(),
        "rpcss"
            | "dcomlaunch"
            | "plugplay"
            | "eventlog"
            | "lsm"
            | "samss"
            | "windefend"
            | "mpssvc"
            | "wuauserv"
            | "bits"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn protects_core_and_self_processes() {
        assert!(is_protected_process(4, "System"));
        assert!(is_protected_process(200, "lsass.exe"));
        assert!(is_protected_process(200, "dwm.exe"));
        assert!(is_protected_process(std::process::id(), "anything.exe"));
        assert!(!is_protected_process(999_999, "notepad.exe"));
    }

    #[test]
    fn validates_service_names_without_shell_metacharacters() {
        assert!(valid_service_name("Spooler"));
        assert!(valid_service_name("my_service-2"));
        assert!(!valid_service_name("Spooler; Remove-Item *"));
        assert!(!valid_service_name(""));
        assert!(is_protected_service("WinDefend"));
        assert!(!is_protected_service("Spooler"));
    }

    #[test]
    fn rejects_invalid_and_protected_service_start_mode() {
        assert!(matches!(
            set_service_start_mode("bad;name", "auto"),
            Err(PlatformError::InvalidServiceName)
        ));
        assert!(matches!(
            set_service_start_mode("WinDefend", "disabled"),
            Err(PlatformError::ProtectedService(_))
        ));
        assert!(matches!(
            set_service_start_mode("Spooler", "bogus"),
            Err(PlatformError::InvalidServiceStartMode)
        ));
    }

    #[test]
    fn deserializes_single_and_array_json() {
        let one: Vec<NetworkEndpoint> = deserialize_items(serde_json::json!({
            "protocol": "tcp",
            "local_address": "127.0.0.1",
            "local_port": 80,
            "remote_address": null,
            "remote_port": null,
            "state": "Listen",
            "pid": 1
        }))
        .expect("single item");
        assert_eq!(one.len(), 1);
        assert!(one[0].process_name.is_none());

        let empty: Vec<NetworkEndpoint> = deserialize_items(Value::Null).expect("empty");
        assert!(empty.is_empty());
    }

    #[test]
    fn parses_sc_query_state_and_nvidia_csv() {
        let sample = "SERVICE_NAME: Spooler\n        TYPE               : 110  WIN32_OWN_PROCESS\n        STATE              : 1  STOPPED\n";
        assert_eq!(parse_sc_query_state(sample).as_deref(), Some("STOPPED"));

        let csv = "NVIDIA GeForce RTX 4070, 560.94, 12282, 1024, 27, 48, 32.5\n";
        let gpus = parse_nvidia_smi_csv(csv);
        assert_eq!(gpus.len(), 1);
        assert_eq!(gpus[0].utilization_pct, Some(27.0));
        assert_eq!(gpus[0].temperature_celsius, Some(48.0));
        assert_eq!(gpus[0].power_watts, Some(32.5));
        assert_eq!(gpus[0].used_bytes, Some(1024 * 1024 * 1024));
    }

    #[test]
    fn detects_virtual_display_adapters() {
        assert!(is_virtual_gpu(
            "MS Idd Device",
            Some("MS\\IDDBUS2\\1&79F5D87&0&03")
        ));
        assert!(!is_virtual_gpu(
            "Intel(R) HD Graphics 4600",
            Some("PCI\\VEN_8086&DEV_0412")
        ));
    }

    #[test]
    fn parses_smartctl_ata_nvme_and_access_denied() {
        let denied = serde_json::json!({
            "smartctl": {
                "messages": [{ "string": "Smartctl open device: /dev/sda [SAT] failed: \\\\.\\PhysicalDrive0: Open failed, Error=5" }]
            }
        });
        assert!(smartctl_reports_access_denied(&denied));

        let nvme = serde_json::json!({
            "model_name": "Samsung SSD 980 PRO",
            "serial_number": "S5P2NG0R",
            "firmware_version": "5B2QGXA7",
            "user_capacity": { "bytes": 1_000_204_886_016u64 },
            "smart_status": { "passed": true },
            "nvme_smart_health_information_log": {
                "temperature": 41,
                "percentage_used": 3,
                "power_on_hours": 1420,
                "media_errors": 0
            }
        });
        let parsed_nvme = parse_smartctl_device_json(&nvme);
        assert!(parsed_nvme.has_counters);
        assert_eq!(parsed_nvme.health_status.as_deref(), Some("Healthy"));
        assert_eq!(parsed_nvme.temperature_celsius, Some(41.0));
        assert_eq!(parsed_nvme.wear, Some(3.0));
        assert_eq!(parsed_nvme.power_on_hours, Some(1420));
        assert_eq!(parsed_nvme.read_errors_uncorrected, Some(0));

        let ata = serde_json::json!({
            "model_name": "KINGSTON SA400S37240G",
            "serial_number": "50026B7",
            "smart_status": { "passed": true },
            "temperature": { "current": 34 },
            "power_on_time": { "hours": 4200 },
            "ata_smart_attributes": {
                "table": [
                    { "id": 231, "value": 92, "raw": { "value": 92 } },
                    { "id": 187, "value": 100, "raw": { "value": 2 } }
                ]
            }
        });
        let parsed_ata = parse_smartctl_device_json(&ata);
        assert!(parsed_ata.has_counters);
        assert_eq!(parsed_ata.temperature_celsius, Some(34.0));
        assert_eq!(parsed_ata.power_on_hours, Some(4200));
        assert_eq!(parsed_ata.wear, Some(8.0));
        assert_eq!(parsed_ata.read_errors_uncorrected, Some(2));
    }

    #[test]
    fn filters_processes_network_and_services() {
        let procs = vec![
            ManagedProcess {
                pid: 10,
                parent_pid: Some(4),
                name: "alpha.exe".into(),
                executable: None,
                status: "Run".into(),
                cpu_usage_pct: 12.0,
                memory_bytes: 100,
                disk_read_bytes: 0,
                disk_written_bytes: 0,
                run_time_secs: 5,
            },
            ManagedProcess {
                pid: 20,
                parent_pid: Some(10),
                name: "beta.exe".into(),
                executable: None,
                status: "Run".into(),
                cpu_usage_pct: 45.0,
                memory_bytes: 50,
                disk_read_bytes: 0,
                disk_written_bytes: 0,
                run_time_secs: 10,
            },
        ];
        let by_cpu = filter_and_sort_processes(procs, Some("beta"), Some("cpu"), 10);
        assert_eq!(by_cpu.len(), 1);
        assert_eq!(by_cpu[0].pid, 20);

        let eps = vec![
            NetworkEndpoint {
                protocol: "tcp".into(),
                local_address: "127.0.0.1".into(),
                local_port: 8080,
                remote_address: Some("0.0.0.0".into()),
                remote_port: Some(0),
                state: Some("Listen".into()),
                pid: 20,
                process_name: Some("beta.exe".into()),
            },
            NetworkEndpoint {
                protocol: "tcp".into(),
                local_address: "10.0.0.2".into(),
                local_port: 54321,
                remote_address: Some("1.1.1.1".into()),
                remote_port: Some(443),
                state: Some("Established".into()),
                pid: 10,
                process_name: Some("alpha.exe".into()),
            },
        ];
        let listening =
            filter_network_endpoints(eps, true, Some(8080), Some("tcp"), Some("beta"), 10);
        assert_eq!(listening.len(), 1);
        assert_eq!(listening[0].local_port, 8080);

        let svcs = vec![
            ServiceInfo {
                name: "Spooler".into(),
                display_name: "Print Spooler".into(),
                state: "Running".into(),
                start_mode: "Auto".into(),
                path: None,
                account: None,
            },
            ServiceInfo {
                name: "Fax".into(),
                display_name: "Fax".into(),
                state: "Stopped".into(),
                start_mode: "Manual".into(),
                path: None,
                account: None,
            },
        ];
        let running = filter_services(svcs, Some("running"), Some("print"), 10);
        assert_eq!(running.len(), 1);
        assert_eq!(running[0].name, "Spooler");
    }
}
