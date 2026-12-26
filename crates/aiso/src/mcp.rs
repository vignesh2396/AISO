//! Local read-only MCP (Model Context Protocol) server for AISO.
//!
//! Uses newline-delimited JSON-RPC 2.0 over stdin/stdout. Every exposed tool is
//! strictly local and read-only; process termination, priority changes, service
//! control and power-plan changes stay behind the confirmed UI or safety-gated
//! CLI.

use std::io::{self, BufRead, Write};
use std::path::Path;

use aiso_core::Config;
use aiso_diagnostics::DiagnosticRegistry;
use aiso_memory::Store;
use aiso_platform::{
    filter_and_sort_processes, filter_network_endpoints, filter_services, gpus, network_endpoints,
    processes, services, smart_disks, snapshot,
};
use serde::Serialize;
use serde_json::{Value, json};

const SUPPORTED_PROTOCOLS: &[&str] = &["2025-03-26", "2024-11-05"];
const DEFAULT_PROTOCOL: &str = "2024-11-05";

/// Runs the local MCP stdio server using the default SQLite path until stdin closes.
pub fn serve_stdio() -> Result<(), String> {
    serve_stdio_with_db(None)
}

/// Runs the local MCP stdio server with an optional custom SQLite path for
/// `resource_history`. The database is never created if it does not yet exist.
pub fn serve_stdio_with_db(db_path: Option<&Path>) -> Result<(), String> {
    let default_path = Config::default().db_path;
    let history_db = db_path.unwrap_or(default_path.as_path());
    let stdin = io::stdin();
    let mut stdout = io::BufWriter::new(io::stdout().lock());

    for line in stdin.lock().lines() {
        let line = line.map_err(|error| error.to_string())?;
        if line.trim().is_empty() {
            continue;
        }
        let response = match serde_json::from_str::<Value>(&line) {
            Ok(request) => handle_request(&request, history_db),
            Err(error) => Some(json!({
                "jsonrpc": "2.0",
                "id": Value::Null,
                "error": {
                    "code": -32700,
                    "message": format!("parse error: {error}")
                }
            })),
        };
        if let Some(response) = response {
            serde_json::to_writer(&mut stdout, &response).map_err(|error| error.to_string())?;
            stdout.write_all(b"\n").map_err(|error| error.to_string())?;
            stdout.flush().map_err(|error| error.to_string())?;
        }
    }
    Ok(())
}

fn handle_request(request: &Value, db_path: &Path) -> Option<Value> {
    let id = request.get("id").cloned();
    let method = request.get("method").and_then(Value::as_str).unwrap_or("");
    let params = request.get("params").cloned().unwrap_or_else(|| json!({}));

    if id.is_none() || method.starts_with("notifications/") {
        return None;
    }
    let id = id.expect("checked above");
    let result = if request.get("jsonrpc").and_then(Value::as_str) != Some("2.0") {
        Err((-32600, "invalid request: jsonrpc must be '2.0'".to_string()))
    } else {
        match method {
            "initialize" => Ok(initialize_result(&params)),
            "ping" => Ok(json!({})),
            "tools/list" => Ok(json!({ "tools": tool_descriptors() })),
            "tools/call" => call_tool(&params, db_path),
            _ => Err((-32601, format!("method not found: {method}"))),
        }
    };

    Some(match result {
        Ok(result) => json!({ "jsonrpc": "2.0", "id": id, "result": result }),
        Err((code, message)) => json!({
            "jsonrpc": "2.0",
            "id": id,
            "error": { "code": code, "message": message }
        }),
    })
}

fn initialize_result(params: &Value) -> Value {
    let requested = params.get("protocolVersion").and_then(Value::as_str);
    let protocol = requested
        .filter(|version| SUPPORTED_PROTOCOLS.contains(version))
        .unwrap_or(DEFAULT_PROTOCOL);
    json!({
        "protocolVersion": protocol,
        "capabilities": { "tools": {} },
        "serverInfo": { "name": "aiso", "version": env!("CARGO_PKG_VERSION") }
    })
}

fn read_only_annotations() -> Value {
    json!({
        "readOnlyHint": true,
        "destructiveHint": false,
        "idempotentHint": true,
        "openWorldHint": false
    })
}

fn tool_descriptor(name: &str, description: &str, input_schema: Value) -> Value {
    json!({
        "name": name,
        "description": description,
        "inputSchema": input_schema,
        "annotations": read_only_annotations()
    })
}

fn tool_descriptors() -> Vec<Value> {
    let empty_schema =
        || json!({ "type": "object", "properties": {}, "additionalProperties": false });
    vec![
        tool_descriptor(
            "system_health",
            "Capture a read-only CPU, memory, disk, process and power snapshot.",
            empty_schema(),
        ),
        tool_descriptor(
            "hardware_profile",
            "Return static CPU, memory, OS, architecture and disk inventory.",
            empty_schema(),
        ),
        tool_descriptor(
            "power_status",
            "Return current AC/battery and charging status when available.",
            empty_schema(),
        ),
        tool_descriptor(
            "resource_history",
            "Read recent telemetry samples from AISO's local SQLite history (newest first).",
            json!({
                "type": "object",
                "properties": {
                    "limit": {
                        "type": "integer",
                        "minimum": 1,
                        "maximum": 500,
                        "description": "Maximum number of samples to return (default 60)."
                    }
                },
                "additionalProperties": false
            }),
        ),
        tool_descriptor(
            "processes",
            "List local processes with parent PID, CPU %, memory, disk I/O and runtime.",
            json!({
                "type": "object",
                "properties": {
                    "limit": {
                        "type": "integer",
                        "minimum": 1,
                        "maximum": 500,
                        "description": "Maximum number of processes to return (default 100)."
                    },
                    "filter": {
                        "type": "string",
                        "description": "Optional substring filter matching process name, executable path or PID."
                    },
                    "sort_by": {
                        "type": "string",
                        "enum": ["memory", "cpu", "pid", "name"],
                        "description": "Sort column (default memory)."
                    }
                },
                "additionalProperties": false
            }),
        ),
        tool_descriptor(
            "network_connections",
            "List local TCP and UDP endpoints enriched with owning process names.",
            json!({
                "type": "object",
                "properties": {
                    "listening_only": {
                        "type": "boolean",
                        "description": "Only return TCP endpoints in Listen state."
                    },
                    "port": {
                        "type": "integer",
                        "minimum": 1,
                        "maximum": 65535,
                        "description": "Filter by local or remote port number."
                    },
                    "protocol": {
                        "type": "string",
                        "enum": ["tcp", "udp"],
                        "description": "Filter by protocol."
                    },
                    "filter": {
                        "type": "string",
                        "description": "Optional substring filter matching address, port, PID or process name."
                    },
                    "limit": {
                        "type": "integer",
                        "minimum": 1,
                        "maximum": 500,
                        "description": "Maximum number of endpoints to return (default 200)."
                    }
                },
                "additionalProperties": false
            }),
        ),
        tool_descriptor(
            "services",
            "List Windows services, their runtime state and startup mode.",
            json!({
                "type": "object",
                "properties": {
                    "state": {
                        "type": "string",
                        "description": "Optional state filter (for example Running or Stopped)."
                    },
                    "filter": {
                        "type": "string",
                        "description": "Optional substring filter matching name, display name or binary path."
                    },
                    "limit": {
                        "type": "integer",
                        "minimum": 1,
                        "maximum": 500,
                        "description": "Maximum number of services to return (default 200)."
                    }
                },
                "additionalProperties": false
            }),
        ),
        tool_descriptor(
            "gpu_info",
            "List detected GPUs, virtual display adapters, driver, VRAM and live counter data.",
            empty_schema(),
        ),
        tool_descriptor(
            "smart_disks",
            "List physical disks and best-effort SMART reliability counters.",
            empty_schema(),
        ),
        tool_descriptor(
            "platform_snapshot",
            "Return all available Argus-style local inventory sections in one batched snapshot.",
            empty_schema(),
        ),
    ]
}

fn call_tool(params: &Value, db_path: &Path) -> Result<Value, (i32, String)> {
    let name = params
        .get("name")
        .and_then(Value::as_str)
        .ok_or((-32602, "tools/call requires a tool name".to_string()))?;
    let arguments = params
        .get("arguments")
        .cloned()
        .unwrap_or_else(|| json!({}));

    let result = match name {
        "system_health" => {
            let registry = DiagnosticRegistry::builtin().map_err(internal_error)?;
            to_json(registry.run("system.health", &json!({})))?
        }
        "hardware_profile" => to_json(aiso_hardware::detect())?,
        "power_status" => match aiso_windows_adapter::power_status() {
            Some(status) => json!({
                "has_battery": status.has_battery,
                "on_ac": status.on_ac,
                "battery_percent": status.battery_percent,
                "charging": status.charging
            }),
            None => Value::Null,
        },
        "resource_history" => {
            let limit = arguments
                .get("limit")
                .and_then(Value::as_u64)
                .unwrap_or(60)
                .clamp(1, 500) as u32;
            if !db_path.exists() {
                json!({
                    "database_path": db_path.display().to_string(),
                    "samples": [],
                    "note": "No local AISO history database exists yet."
                })
            } else {
                let store = Store::open(db_path).map_err(internal_error)?;
                let rows = store.recent_samples(limit).map_err(internal_error)?;
                let samples = rows
                    .into_iter()
                    .map(|row| json!({ "id": row.id, "snapshot": row.snapshot }))
                    .collect::<Vec<_>>();
                json!({
                    "database_path": db_path.display().to_string(),
                    "samples": samples
                })
            }
        }
        "processes" => {
            let limit = arguments
                .get("limit")
                .and_then(Value::as_u64)
                .unwrap_or(100)
                .clamp(1, 500) as usize;
            let filter = arguments.get("filter").and_then(Value::as_str);
            let sort_by = arguments.get("sort_by").and_then(Value::as_str);
            let rows = processes(500).map_err(internal_error)?;
            let filtered = filter_and_sort_processes(rows, filter, sort_by, limit);
            serde_json::to_value(filtered).map_err(internal_error)?
        }
        "network_connections" => {
            let listening_only = arguments
                .get("listening_only")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let port = arguments
                .get("port")
                .and_then(Value::as_u64)
                .and_then(|value| u16::try_from(value).ok());
            let protocol = arguments.get("protocol").and_then(Value::as_str);
            let filter = arguments.get("filter").and_then(Value::as_str);
            let limit = arguments
                .get("limit")
                .and_then(Value::as_u64)
                .unwrap_or(200)
                .clamp(1, 500) as usize;
            let rows = network_endpoints().map_err(internal_error)?;
            let filtered =
                filter_network_endpoints(rows, listening_only, port, protocol, filter, limit);
            serde_json::to_value(filtered).map_err(internal_error)?
        }
        "services" => {
            let state = arguments.get("state").and_then(Value::as_str);
            let filter = arguments.get("filter").and_then(Value::as_str);
            let limit = arguments
                .get("limit")
                .and_then(Value::as_u64)
                .unwrap_or(200)
                .clamp(1, 500) as usize;
            let rows = services().map_err(internal_error)?;
            let filtered = filter_services(rows, state, filter, limit);
            serde_json::to_value(filtered).map_err(internal_error)?
        }
        "gpu_info" => to_json(gpus())?,
        "smart_disks" => to_json(smart_disks())?,
        "platform_snapshot" => serde_json::to_value(snapshot()).map_err(internal_error)?,
        _ => return Err((-32602, format!("unknown tool: {name}"))),
    };

    let text = serde_json::to_string_pretty(&result).map_err(internal_error)?;
    Ok(json!({
        "content": [{ "type": "text", "text": text }],
        "structuredContent": result
    }))
}

fn to_json<T: Serialize, E: std::fmt::Display>(
    result: Result<T, E>,
) -> Result<Value, (i32, String)> {
    let value = result.map_err(internal_error)?;
    serde_json::to_value(value).map_err(internal_error)
}

fn internal_error(error: impl std::fmt::Display) -> (i32, String) {
    (-32000, error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn initialize_negotiates_supported_protocol_and_capability() {
        let response = handle_request(
            &json!({
                "jsonrpc": "2.0",
                "id": 1,
                "method": "initialize",
                "params": { "protocolVersion": "2025-03-26" }
            }),
            Path::new("nonexistent.db"),
        )
        .expect("response");
        assert_eq!(response["result"]["protocolVersion"], "2025-03-26");
        assert_eq!(response["result"]["serverInfo"]["name"], "aiso");
        assert!(response["result"]["capabilities"]["tools"].is_object());

        let fallback = handle_request(
            &json!({
                "jsonrpc": "2.0",
                "id": 2,
                "method": "initialize",
                "params": { "protocolVersion": "2099-01-01" }
            }),
            Path::new("nonexistent.db"),
        )
        .expect("response");
        assert_eq!(fallback["result"]["protocolVersion"], DEFAULT_PROTOCOL);
    }

    #[test]
    fn tools_list_exposes_schemas_and_read_only_tools_only() {
        let response = handle_request(
            &json!({
                "jsonrpc": "2.0",
                "id": "list",
                "method": "tools/list"
            }),
            Path::new("nonexistent.db"),
        )
        .expect("response");
        let tools = response["result"]["tools"].as_array().expect("tools");
        assert!(tools.iter().any(|tool| tool["name"] == "platform_snapshot"));
        assert!(tools.iter().any(|tool| tool["name"] == "resource_history"));
        assert!(tools.iter().any(|tool| tool["name"] == "hardware_profile"));
        assert!(!tools.iter().any(|tool| tool["name"] == "terminate_process"));
        assert!(!tools.iter().any(|tool| tool["name"] == "service_action"));
        assert!(
            tools
                .iter()
                .all(|tool| tool["annotations"]["readOnlyHint"] == true)
        );
        let processes_tool = tools
            .iter()
            .find(|tool| tool["name"] == "processes")
            .expect("processes tool");
        assert!(processes_tool["inputSchema"]["properties"]["limit"].is_object());
        assert!(processes_tool["inputSchema"]["properties"]["filter"].is_object());
        assert!(processes_tool["inputSchema"]["properties"]["sort_by"].is_object());
    }

    #[test]
    fn notifications_do_not_receive_a_response() {
        assert!(
            handle_request(
                &json!({
                    "jsonrpc": "2.0",
                    "method": "notifications/initialized"
                }),
                Path::new("nonexistent.db"),
            )
            .is_none()
        );
    }

    #[test]
    fn resource_history_does_not_create_missing_db() {
        let missing = std::env::temp_dir().join("aiso-mcp-missing-test-db.sqlite");
        let _ = std::fs::remove_file(&missing);
        let response = handle_request(
            &json!({
                "jsonrpc": "2.0",
                "id": 9,
                "method": "tools/call",
                "params": { "name": "resource_history", "arguments": { "limit": 5 } }
            }),
            &missing,
        )
        .expect("response");
        assert!(!missing.exists());
        assert_eq!(
            response["result"]["structuredContent"]["samples"]
                .as_array()
                .expect("samples")
                .len(),
            0
        );
    }

    #[test]
    fn rejects_invalid_jsonrpc_version() {
        let response = handle_request(
            &json!({ "id": 3, "method": "ping" }),
            Path::new("nonexistent.db"),
        )
        .expect("error response");
        assert_eq!(response["error"]["code"], -32600);
    }
}
