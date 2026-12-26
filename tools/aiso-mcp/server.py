#!/usr/bin/env python3
"""Standalone, zero-dependency, read-only stdio MCP server for AISO's SQLite DB.

Speaks newline-delimited JSON-RPC 2.0 over stdin/stdout (Model Context Protocol
versions ``2025-03-26`` and ``2024-11-05``). Every tool uses parameterized
read-only SQL against a connection opened with ``?mode=ro``,
``PRAGMA query_only = ON``, and ``PRAGMA busy_timeout = 3000``.

No raw SQL tool is exposed, and the database file is never created or modified.
"""

from __future__ import annotations

import contextlib
import json
import os
import sqlite3
import sys
from pathlib import Path
from typing import Any, Callable, TextIO

SERVER_NAME = "aiso-db-mcp"
SERVER_VERSION = "0.1.0"
SUPPORTED_PROTOCOLS = ("2025-03-26", "2024-11-05")
DEFAULT_PROTOCOL = "2024-11-05"

MAX_LIMIT = 100
DEFAULT_LIMIT = 20
BUSY_TIMEOUT_MS = 3000

CORE_COUNT_TABLES = ("telemetry_samples", "activity_memory", "memory_entries")
OPTIONAL_TELEMETRY_COLUMNS = ("process_count", "max_process_cpu_pct")
BASE_TELEMETRY_COLUMNS = (
    "id",
    "captured_at_ms",
    "cpu_usage_pct",
    "memory_used_bytes",
    "memory_total_bytes",
    "disk_read_bytes_per_sec",
    "disk_write_bytes_per_sec",
    "battery_percent",
    "power_source",
    "thermal_celsius",
)


class InvalidParamsError(ValueError):
    """Raised when a JSON-RPC request supplies invalid tool parameters."""


class ToolExecutionError(RuntimeError):
    """Raised when a tool cannot complete and should return a structured error."""

    def __init__(self, code: str, message: str, **details: Any) -> None:
        super().__init__(message)
        self.payload: dict[str, Any] = {"error": code, "message": message, **details}


def resolve_db_path(env: dict[str, str] | os._Environ[str] | None = None) -> Path:
    """Resolve AISO's SQLite path from ``AISO_DB_PATH`` or ``%LOCALAPPDATA%``."""
    source = os.environ if env is None else env
    explicit = source.get("AISO_DB_PATH", "").strip()
    if explicit:
        return Path(explicit).expanduser()
    local_appdata = source.get("LOCALAPPDATA", "").strip()
    if local_appdata:
        return Path(local_appdata) / "AISO" / "aiso.db"
    return Path.home() / ".local" / "share" / "AISO" / "aiso.db"


def to_readonly_sqlite_uri(db_path: Path) -> str:
    """Build an RFC 3986 ``file:`` URI with ``?mode=ro`` for Windows and POSIX."""
    resolved = db_path.resolve()
    return f"{resolved.as_uri()}?mode=ro"


def open_readonly(db_path: Path) -> sqlite3.Connection:
    """Open an existing SQLite database strictly read-only.

    Raises ``FileNotFoundError`` if the database file does not exist so no empty
    file is ever created, and enables ``PRAGMA query_only = ON`` on top of
    ``?mode=ro``.
    """
    if not db_path.exists():
        raise FileNotFoundError(f"AISO database not found: {db_path}")
    if not db_path.is_file():
        raise OSError(f"AISO database path is not a file: {db_path}")

    uri = to_readonly_sqlite_uri(db_path)
    conn = sqlite3.connect(uri, uri=True, timeout=BUSY_TIMEOUT_MS / 1000.0)
    try:
        conn.row_factory = sqlite3.Row
        conn.execute("PRAGMA query_only = ON;")
        conn.execute(f"PRAGMA busy_timeout = {int(BUSY_TIMEOUT_MS)};")
        # Trigger schema readability check immediately rather than deferring errors.
        conn.execute("SELECT 1 FROM sqlite_master LIMIT 1;").fetchone()
    except Exception:
        conn.close()
        raise
    return conn


def _table_exists(conn: sqlite3.Connection, table_name: str) -> bool:
    row = conn.execute(
        "SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ? LIMIT 1",
        (table_name,),
    ).fetchone()
    return row is not None


def _table_columns(conn: sqlite3.Connection, table_name: str) -> set[str]:
    if table_name not in {
        "schema_migrations",
        "telemetry_samples",
        "activity_memory",
        "process_samples",
        "memory_entries",
    }:
        raise ValueError(f"Unsupported table name: {table_name}")
    rows = conn.execute(f"PRAGMA table_info({table_name})").fetchall()
    return {str(row["name"]) for row in rows}


def _parse_limit(args: dict[str, Any], default: int = DEFAULT_LIMIT) -> tuple[int, bool]:
    if "limit" not in args or args["limit"] is None:
        return default, False
    raw = args["limit"]
    if isinstance(raw, bool) or not isinstance(raw, int):
        raise InvalidParamsError("'limit' must be an integer")
    if raw < 1:
        raise InvalidParamsError("'limit' must be at least 1")
    if raw > MAX_LIMIT:
        return MAX_LIMIT, True
    return raw, False


def _parse_optional_int(args: dict[str, Any], name: str) -> int | None:
    if name not in args or args[name] is None:
        return None
    raw = args[name]
    if isinstance(raw, bool) or not isinstance(raw, int):
        raise InvalidParamsError(f"'{name}' must be an integer")
    if raw < 0:
        raise InvalidParamsError(f"'{name}' must be non-negative")
    return raw


def _parse_optional_str(args: dict[str, Any], name: str) -> str | None:
    if name not in args or args[name] is None:
        return None
    raw = args[name]
    if not isinstance(raw, str):
        raise InvalidParamsError(f"'{name}' must be a string")
    value = raw.strip()
    return value or None


def _validate_allowed_keys(args: dict[str, Any], allowed: set[str]) -> None:
    unexpected = sorted(set(args.keys()) - allowed)
    if unexpected:
        raise InvalidParamsError(f"unexpected argument(s): {', '.join(unexpected)}")


def _with_db(db_path: Path, fn: Callable[[sqlite3.Connection], dict[str, Any]]) -> dict[str, Any]:
    try:
        conn = open_readonly(db_path)
    except FileNotFoundError:
        raise ToolExecutionError(
            "database_not_found",
            f"AISO database does not exist at {db_path}",
            db_path=str(db_path),
        ) from None
    except (OSError, sqlite3.Error) as exc:
        raise ToolExecutionError(
            "database_unreadable",
            f"Unable to open AISO database read-only: {exc}",
            db_path=str(db_path),
        ) from None

    with contextlib.closing(conn):
        try:
            return fn(conn)
        except ToolExecutionError:
            raise
        except sqlite3.Error as exc:
            raise ToolExecutionError(
                "query_failed",
                f"Read-only query failed: {exc}",
                db_path=str(db_path),
            ) from None


def _tool_aiso_info(db_path: Path, args: dict[str, Any]) -> dict[str, Any]:
    _validate_allowed_keys(args, set())

    def query(conn: sqlite3.Connection) -> dict[str, Any]:
        missing_tables: list[str] = []
        schema_version: int | None = None
        applied_migrations: list[dict[str, Any]] = []

        if _table_exists(conn, "schema_migrations"):
            cols = _table_columns(conn, "schema_migrations")
            if "version" in cols:
                row = conn.execute(
                    "SELECT MAX(version) AS max_version FROM schema_migrations"
                ).fetchone()
                if row is not None and row["max_version"] is not None:
                    schema_version = int(row["max_version"])
                if "applied_at_ms" in cols:
                    rows = conn.execute(
                        "SELECT version, applied_at_ms FROM schema_migrations ORDER BY version ASC"
                    ).fetchall()
                    applied_migrations = [
                        {"version": int(r["version"]), "applied_at_ms": int(r["applied_at_ms"])}
                        for r in rows
                    ]
                else:
                    rows = conn.execute(
                        "SELECT version FROM schema_migrations ORDER BY version ASC"
                    ).fetchall()
                    applied_migrations = [{"version": int(r["version"])} for r in rows]
        else:
            missing_tables.append("schema_migrations")

        row_counts: dict[str, int | None] = {}
        for table in CORE_COUNT_TABLES:
            if _table_exists(conn, table):
                count_row = conn.execute(f"SELECT COUNT(*) AS cnt FROM {table}").fetchone()
                row_counts[table] = int(count_row["cnt"]) if count_row is not None else 0
            else:
                row_counts[table] = None
                missing_tables.append(table)

        latest_capture_at_ms: int | None = None
        if _table_exists(conn, "telemetry_samples"):
            cap_row = conn.execute(
                "SELECT MAX(captured_at_ms) AS latest_ms FROM telemetry_samples"
            ).fetchone()
            if cap_row is not None and cap_row["latest_ms"] is not None:
                latest_capture_at_ms = int(cap_row["latest_ms"])

        latest_activity_at_ms: int | None = None
        if _table_exists(conn, "activity_memory"):
            act_row = conn.execute(
                "SELECT MAX(observed_at_ms) AS latest_ms FROM activity_memory"
            ).fetchone()
            if act_row is not None and act_row["latest_ms"] is not None:
                latest_activity_at_ms = int(act_row["latest_ms"])

        return {
            "db_path": str(db_path),
            "read_only": True,
            "schema_version": schema_version,
            "applied_migrations": applied_migrations,
            "row_counts": row_counts,
            "latest_capture_at_ms": latest_capture_at_ms,
            "latest_activity_at_ms": latest_activity_at_ms,
            "missing_tables": missing_tables,
        }

    return _with_db(db_path, query)


def _tool_aiso_recent_samples(db_path: Path, args: dict[str, Any]) -> dict[str, Any]:
    _validate_allowed_keys(args, {"limit", "since_ms"})
    limit, limit_capped = _parse_limit(args)
    since_ms = _parse_optional_int(args, "since_ms")

    def query(conn: sqlite3.Connection) -> dict[str, Any]:
        if not _table_exists(conn, "telemetry_samples"):
            raise ToolExecutionError(
                "table_missing",
                "Table 'telemetry_samples' is not present in this AISO database.",
                table="telemetry_samples",
                db_path=str(db_path),
            )
        available = _table_columns(conn, "telemetry_samples")
        selected = [col for col in BASE_TELEMETRY_COLUMNS if col in available]
        selected.extend(col for col in OPTIONAL_TELEMETRY_COLUMNS if col in available)
        if not selected:
            raise ToolExecutionError(
                "table_schema_invalid",
                "Table 'telemetry_samples' has no recognized columns.",
                table="telemetry_samples",
                db_path=str(db_path),
            )

        cols_sql = ", ".join(selected)
        params: list[Any] = []
        where_sql = ""
        if since_ms is not None:
            where_sql = " WHERE captured_at_ms >= ?"
            params.append(since_ms)
        params.append(limit)
        sql = (
            f"SELECT {cols_sql} FROM telemetry_samples"
            f"{where_sql} ORDER BY captured_at_ms DESC, id DESC LIMIT ?"
        )
        rows = [dict(row) for row in conn.execute(sql, params).fetchall()]
        return {
            "count": len(rows),
            "limit": limit,
            "limit_capped": limit_capped,
            "since_ms": since_ms,
            "samples": rows,
        }

    return _with_db(db_path, query)


def _tool_aiso_recent_activity(db_path: Path, args: dict[str, Any]) -> dict[str, Any]:
    _validate_allowed_keys(args, {"limit", "since_ms"})
    limit, limit_capped = _parse_limit(args)
    since_ms = _parse_optional_int(args, "since_ms")

    def query(conn: sqlite3.Connection) -> dict[str, Any]:
        if not _table_exists(conn, "activity_memory"):
            raise ToolExecutionError(
                "table_missing",
                "Table 'activity_memory' is not present in this AISO database.",
                table="activity_memory",
                db_path=str(db_path),
            )
        params: list[Any] = []
        where_sql = ""
        if since_ms is not None:
            where_sql = " WHERE observed_at_ms >= ?"
            params.append(since_ms)
        params.append(limit)
        sql = (
            "SELECT id, observed_at_ms, executable_name, is_foreground, "
            "workload_category, duration_ms, cpu_usage_pct, memory_used_bytes "
            f"FROM activity_memory{where_sql} ORDER BY observed_at_ms DESC, id DESC LIMIT ?"
        )
        rows = []
        for row in conn.execute(sql, params).fetchall():
            item = dict(row)
            item["is_foreground"] = bool(item["is_foreground"])
            rows.append(item)
        return {
            "count": len(rows),
            "limit": limit,
            "limit_capped": limit_capped,
            "since_ms": since_ms,
            "activity": rows,
        }

    return _with_db(db_path, query)


def _tool_aiso_memory_entries(db_path: Path, args: dict[str, Any]) -> dict[str, Any]:
    _validate_allowed_keys(args, {"limit", "domain"})
    limit, limit_capped = _parse_limit(args)
    domain = _parse_optional_str(args, "domain")

    def query(conn: sqlite3.Connection) -> dict[str, Any]:
        if not _table_exists(conn, "memory_entries"):
            raise ToolExecutionError(
                "table_missing",
                "Table 'memory_entries' is not present in this AISO database.",
                table="memory_entries",
                db_path=str(db_path),
            )
        params: list[Any] = []
        where_sql = ""
        if domain is not None:
            where_sql = " WHERE domain = ?"
            params.append(domain)
        params.append(limit)
        sql = (
            "SELECT id, domain, key, content_json, confidence, created_at_ms, updated_at_ms "
            "FROM ("
            "  SELECT id, domain, key, content_json, confidence, created_at_ms, updated_at_ms, "
            "         ROW_NUMBER() OVER ("
            "             PARTITION BY domain, key "
            "             ORDER BY updated_at_ms DESC, created_at_ms DESC, id DESC"
            "         ) AS rn "
            f"  FROM memory_entries{where_sql}"
            ") ranked "
            "WHERE rn = 1 "
            "ORDER BY updated_at_ms DESC, created_at_ms DESC, id DESC "
            "LIMIT ?"
        )
        entries = []
        for row in conn.execute(sql, params).fetchall():
            item = dict(row)
            try:
                item["content"] = json.loads(item["content_json"])
            except (TypeError, json.JSONDecodeError):
                item["content"] = None
            entries.append(item)
        return {
            "count": len(entries),
            "limit": limit,
            "limit_capped": limit_capped,
            "domain": domain,
            "entries": entries,
        }

    return _with_db(db_path, query)


_READ_ONLY_ANNOTATIONS = {
    "readOnlyHint": True,
    "destructiveHint": False,
    "idempotentHint": True,
    "openWorldHint": False,
}

TOOL_DESCRIPTORS: list[dict[str, Any]] = [
    {
        "name": "aiso_info",
        "description": (
            "Inspect AISO SQLite schema migrations version, core table row counts, "
            "and latest capture/activity timestamps (strictly read-only)."
        ),
        "inputSchema": {
            "type": "object",
            "properties": {},
            "additionalProperties": False,
        },
        "annotations": _READ_ONLY_ANNOTATIONS,
    },
    {
        "name": "aiso_recent_samples",
        "description": (
            "Return the latest telemetry_samples rows (newest first), optionally "
            "filtered by since_ms. Limit is hard-capped at 100."
        ),
        "inputSchema": {
            "type": "object",
            "properties": {
                "limit": {
                    "type": "integer",
                    "minimum": 1,
                    "maximum": MAX_LIMIT,
                    "description": f"Maximum rows to return (default {DEFAULT_LIMIT}, capped at {MAX_LIMIT}).",
                },
                "since_ms": {
                    "type": "integer",
                    "minimum": 0,
                    "description": "Optional inclusive lower bound on captured_at_ms (Unix ms).",
                },
            },
            "additionalProperties": False,
        },
        "annotations": _READ_ONLY_ANNOTATIONS,
    },
    {
        "name": "aiso_recent_activity",
        "description": (
            "Return the latest activity_memory rows (application identity, duration, "
            "CPU/memory only; newest first), optionally filtered by since_ms. Limit is "
            "hard-capped at 100."
        ),
        "inputSchema": {
            "type": "object",
            "properties": {
                "limit": {
                    "type": "integer",
                    "minimum": 1,
                    "maximum": MAX_LIMIT,
                    "description": f"Maximum rows to return (default {DEFAULT_LIMIT}, capped at {MAX_LIMIT}).",
                },
                "since_ms": {
                    "type": "integer",
                    "minimum": 0,
                    "description": "Optional inclusive lower bound on observed_at_ms (Unix ms).",
                },
            },
            "additionalProperties": False,
        },
        "annotations": _READ_ONLY_ANNOTATIONS,
    },
    {
        "name": "aiso_memory_entries",
        "description": (
            "Return the latest versioned entry per (domain, key) from memory_entries, "
            "optionally filtered by domain. Limit is hard-capped at 100."
        ),
        "inputSchema": {
            "type": "object",
            "properties": {
                "limit": {
                    "type": "integer",
                    "minimum": 1,
                    "maximum": MAX_LIMIT,
                    "description": f"Maximum entries to return (default {DEFAULT_LIMIT}, capped at {MAX_LIMIT}).",
                },
                "domain": {
                    "type": "string",
                    "description": "Optional domain filter (e.g. hardware, activity, experience, policy, failure, preference).",
                },
            },
            "additionalProperties": False,
        },
        "annotations": _READ_ONLY_ANNOTATIONS,
    },
]

TOOL_HANDLERS: dict[str, Callable[[Path, dict[str, Any]], dict[str, Any]]] = {
    "aiso_info": _tool_aiso_info,
    "aiso_recent_samples": _tool_aiso_recent_samples,
    "aiso_recent_activity": _tool_aiso_recent_activity,
    "aiso_memory_entries": _tool_aiso_memory_entries,
}


def _jsonrpc_error(request_id: Any, code: int, message: str) -> dict[str, Any]:
    return {
        "jsonrpc": "2.0",
        "id": request_id,
        "error": {"code": code, "message": message},
    }


def _jsonrpc_result(request_id: Any, result: dict[str, Any]) -> dict[str, Any]:
    return {"jsonrpc": "2.0", "id": request_id, "result": result}


def _initialize_result(params: dict[str, Any]) -> dict[str, Any]:
    requested = params.get("protocolVersion")
    protocol = requested if requested in SUPPORTED_PROTOCOLS else DEFAULT_PROTOCOL
    return {
        "protocolVersion": protocol,
        "capabilities": {"tools": {}},
        "serverInfo": {"name": SERVER_NAME, "version": SERVER_VERSION},
    }


def _call_tool(params: dict[str, Any], db_path: Path) -> dict[str, Any]:
    name = params.get("name")
    if not isinstance(name, str) or not name:
        raise InvalidParamsError("'name' must be a non-empty string")
    handler = TOOL_HANDLERS.get(name)
    if handler is None:
        raise InvalidParamsError(f"unknown tool: {name}")

    arguments = params.get("arguments", {})
    if arguments is None:
        arguments = {}
    if not isinstance(arguments, dict):
        raise InvalidParamsError("'arguments' must be an object")

    try:
        payload = handler(db_path, arguments)
    except ToolExecutionError as exc:
        return {
            "isError": True,
            "content": [{"type": "text", "text": json.dumps(exc.payload, ensure_ascii=False)}],
        }
    return {
        "isError": False,
        "content": [{"type": "text", "text": json.dumps(payload, ensure_ascii=False)}],
    }


def handle_message(message: Any, db_path: Path) -> dict[str, Any] | None:
    """Process a single decoded JSON-RPC message; returns ``None`` for notifications."""
    if not isinstance(message, dict):
        return _jsonrpc_error(None, -32600, "invalid request: expected JSON object")

    has_id = "id" in message
    request_id = message.get("id")
    method = message.get("method")

    if isinstance(method, str) and method.startswith("notifications/"):
        return None
    if not has_id:
        return None

    if message.get("jsonrpc") != "2.0" or not isinstance(method, str) or not method:
        return _jsonrpc_error(
            request_id, -32600, "invalid request: jsonrpc must be '2.0' and method must be a string"
        )

    params = message.get("params", {})
    if params is None:
        params = {}
    if not isinstance(params, dict):
        return _jsonrpc_error(request_id, -32602, "invalid params: expected JSON object")

    try:
        if method == "initialize":
            return _jsonrpc_result(request_id, _initialize_result(params))
        if method == "ping":
            return _jsonrpc_result(request_id, {})
        if method == "tools/list":
            return _jsonrpc_result(request_id, {"tools": TOOL_DESCRIPTORS})
        if method == "tools/call":
            return _jsonrpc_result(request_id, _call_tool(params, db_path))
        return _jsonrpc_error(request_id, -32601, f"method not found: {method}")
    except InvalidParamsError as exc:
        return _jsonrpc_error(request_id, -32602, str(exc))


def handle_line(line: str, db_path: Path) -> dict[str, Any] | None:
    """Parse and handle one newline-delimited JSON-RPC message."""
    if not line.strip():
        return None
    try:
        message = json.loads(line)
    except json.JSONDecodeError as exc:
        return _jsonrpc_error(None, -32700, f"parse error: {exc.msg}")
    return handle_message(message, db_path)


def serve_stdio(
    db_path: Path | None = None,
    stdin: TextIO | None = None,
    stdout: TextIO | None = None,
) -> None:
    """Run the stdio MCP loop until EOF."""
    target_db = resolve_db_path() if db_path is None else db_path
    in_stream = sys.stdin if stdin is None else stdin
    out_stream = sys.stdout if stdout is None else stdout

    for line in in_stream:
        response = handle_line(line, target_db)
        if response is not None:
            out_stream.write(json.dumps(response, ensure_ascii=False) + "\n")
            out_stream.flush()


def main() -> int:
    if hasattr(sys.stdin, "reconfigure"):
        sys.stdin.reconfigure(encoding="utf-8")
    if hasattr(sys.stdout, "reconfigure"):
        sys.stdout.reconfigure(encoding="utf-8")
    serve_stdio()
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
