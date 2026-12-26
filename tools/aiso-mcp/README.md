# AISO Read-Only SQLite MCP Adapter (`tools/aiso-mcp`)

Standalone, zero-dependency Python 3.12+ stdio MCP server that exposes
read-only views of AISO's local SQLite history (`aiso.db`).

> **Zero core impact & strictly read-only:** This adapter lives completely
> outside the Rust workspace (`Cargo.toml`, `crates/`, `apps/`, `database/`)
> and does not touch AISO's `OBSERVE_ONLY` safety controller. It complements
> the built-in Rust `aiso mcp` server (documented in
> [`docs/integrations/mcp.md`](../../docs/integrations/mcp.md)) by exposing
> `schema_migrations`, `activity_memory`, and versioned `memory_entries`
> directly from `aiso.db` without launching the Rust binary.

## Safety guarantees

- Connects exclusively via SQLite URI `?mode=ro` plus `PRAGMA query_only = ON`
  and `PRAGMA busy_timeout = 3000`.
- Never creates an empty database file when `aiso.db` is missing.
- No raw SQL tool; every query is parameterized and `limit` is hard-capped at
  `100` (`limit_capped: true` is returned if a caller requests more).
- Advertises `readOnlyHint: true`, `destructiveHint: false`,
  `idempotentHint: true`, and `openWorldHint: false`.
- Activity results contain only application identity, duration, CPU, and memory
  fields — matching AISO's privacy model.

## Database path resolution

1. `AISO_DB_PATH` environment variable (if set and non-empty).
2. `%LOCALAPPDATA%\AISO\aiso.db` (Windows default).
3. `~/.local/share/AISO/aiso.db` (fallback when `LOCALAPPDATA` is unset).

## Available tools

| Tool | Arguments | Purpose |
|------|-----------|---------|
| `aiso_info` | none | Applied `schema_migrations` version, row counts across `telemetry_samples`, `activity_memory`, and `memory_entries`, and latest capture/activity timestamps. |
| `aiso_recent_samples` | `limit` (1–100, default 20), `since_ms` (optional) | Latest rows from `telemetry_samples` (newest first); adapts cleanly if migrations `0004`/`0005` are absent. |
| `aiso_recent_activity` | `limit` (1–100, default 20), `since_ms` (optional) | Latest rows from `activity_memory` (newest first). |
| `aiso_memory_entries` | `limit` (1–100, default 20), `domain` (optional) | Latest versioned entry per `(domain, key)` from `memory_entries`, with parsed JSON in `content`. |

## Host registration (stdio MCP)

Use the same server entry in Antigravity, Claude Code, Codex, or DSH Go:

```json
{
  "mcpServers": {
    "aiso-db": {
      "command": "python",
      "args": [
        "d:/Google_Backup_Pc/Personal Projects/Adaptive Intelligence System Optimizer (AISO)/tools/aiso-mcp/server.py"
      ],
      "env": {
        "AISO_DB_PATH": "C:\\Users\\<user>\\AppData\\Local\\AISO\\aiso.db"
      }
    }
  }
}
```

For Codex CLI (`~/.codex/config.toml`):

```toml
[mcp_servers.aiso-db]
command = "python"
args = ["d:/Google_Backup_Pc/Personal Projects/Adaptive Intelligence System Optimizer (AISO)/tools/aiso-mcp/server.py"]

[mcp_servers.aiso-db.env]
AISO_DB_PATH = "C:\\Users\\<user>\\AppData\\Local\\AISO\\aiso.db"
```

Remove the `AISO_DB_PATH` override if you want automatic `%LOCALAPPDATA%\AISO\aiso.db` resolution.

## Tests

```powershell
python -m unittest tools/aiso-mcp/test_server.py -v
```
