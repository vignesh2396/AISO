# MCP integration

AISO exposes strictly local, read-only tools over the Model Context Protocol
(MCP) stdio transport (newline-delimited JSON-RPC 2.0). No network connection,
cloud provider, or administrator privileges are required.

Every tool advertises `annotations.readOnlyHint: true`, `destructiveHint: false`,
`idempotentHint: true`, and `openWorldHint: false`. MCP tools cannot terminate
processes, change process priority, control Windows services, or modify power
plans — those operations stay behind explicit confirmation in the desktop UI or
the safety-gated CLI.

Supported protocol versions: `2025-03-26`, `2024-11-05` (defaults to
`2024-11-05`). Malformed JSON returns a JSON-RPC `-32700` parse error without
terminating the session.

## Available tools

| Tool | Arguments | Purpose |
|------|-----------|---------|
| `system_health` | none | Read-only CPU, memory, disk, process and power diagnostic snapshot. |
| `hardware_profile` | none | Static CPU, core count, memory, OS, architecture and disk inventory. |
| `power_status` | none | AC/battery and charging status when available. |
| `resource_history` | `limit` (1–500, default 60) | Recent telemetry samples from AISO's local SQLite history (newest first). Does not create a database if none exists yet. |
| `processes` | `limit` (1–500), `filter`, `sort_by` (`memory` \| `cpu` \| `pid` \| `name`) | Processes with PID, parent PID, CPU %, memory, cumulative disk I/O and uptime. |
| `network_connections` | `listening_only`, `port`, `protocol` (`tcp` \| `udp`), `filter`, `limit` (1–500) | Local TCP/UDP endpoints enriched with owning process names. |
| `services` | `state`, `filter`, `limit` (1–500) | Windows services with runtime state, startup mode, binary path and account. |
| `gpu_info` | none | GPUs (physical + virtual flag), 64-bit registry VRAM, Windows GPU counters (when unambiguous) and `nvidia-smi` metrics if installed. |
| `smart_disks` | none | Physical disks, Windows Storage Reliability Counters and `smartctl --json` fallback (auto-detected on `PATH` or `C:\Program Files\smartmontools\bin\smartctl.exe`), with an explicit note when elevation is required. |
| `platform_snapshot` | none | Combined local inventory snapshot in a single batched PowerShell call plus `sysinfo`. |

## Launch from source

From the repository root:

```powershell
cargo run -p aiso -- mcp
```

To point `resource_history` at a specific SQLite file:

```powershell
cargo run -p aiso -- --db "C:\path\to\aiso.db" mcp
```

## Launch the installed desktop binary

The desktop executable also supports `--mcp`:

```json
{
  "mcpServers": {
    "aiso": {
      "command": "D:\\vigne\\AISO\\aiso-desktop.exe",
      "args": ["--mcp"]
    }
  }
}
```

(Default install path is `C:\Users\<user>\AppData\Local\AISO\aiso-desktop.exe`.)

The client starts one process per MCP connection and communicates over
stdin/stdout with newline-delimited JSON-RPC 2.0.
