"""Unit tests for the standalone read-only AISO SQLite MCP server."""

from __future__ import annotations

import importlib.util
import io
import json
import sqlite3
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from typing import Any

HERE = Path(__file__).resolve().parent
REPO_ROOT = HERE.parents[1]
MIGRATIONS_DIR = REPO_ROOT / "database" / "migrations"
SERVER_PATH = HERE / "server.py"


def _load_server_module() -> Any:
    spec = importlib.util.spec_from_file_location("aiso_mcp_server", SERVER_PATH)
    if spec is None or spec.loader is None:
        raise RuntimeError(f"Unable to load {SERVER_PATH}")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


server = _load_server_module()


def _apply_migrations(db_path: Path, up_to: int = 5) -> None:
    conn = sqlite3.connect(db_path)
    try:
        conn.execute(
            """
            CREATE TABLE IF NOT EXISTS schema_migrations (
                version       INTEGER PRIMARY KEY,
                applied_at_ms INTEGER NOT NULL
            )
            """
        )
        migration_files = sorted(MIGRATIONS_DIR.glob("*.sql"))
        assert len(migration_files) >= 5, "expected all 5 repo migrations"
        for sql_file in migration_files:
            version = int(sql_file.name.split("_", 1)[0])
            if version > up_to:
                continue
            conn.executescript(sql_file.read_text(encoding="utf-8"))
            conn.execute(
                "INSERT INTO schema_migrations (version, applied_at_ms) VALUES (?, ?)",
                (version, 1_700_000_000_000 + version),
            )
        conn.commit()
    finally:
        conn.close()


def _seed_sample_data(db_path: Path) -> None:
    conn = sqlite3.connect(db_path)
    try:
        samples = [
            (1_700_000_001_000 + i * 1_000, float(i), 1024 * (i + 1), 8192, 100, 50, 80, "AC", 50.0, 42 + i, 12.5)
            for i in range(120)
        ]
        conn.executemany(
            """
            INSERT INTO telemetry_samples (
                captured_at_ms, cpu_usage_pct, memory_used_bytes, memory_total_bytes,
                disk_read_bytes_per_sec, disk_write_bytes_per_sec, battery_percent,
                power_source, thermal_celsius, process_count, max_process_cpu_pct
            ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
            """,
            samples,
        )
        conn.executemany(
            """
            INSERT INTO activity_memory (
                observed_at_ms, executable_name, is_foreground, workload_category,
                duration_ms, cpu_usage_pct, memory_used_bytes
            ) VALUES (?, ?, ?, ?, ?, ?, ?)
            """,
            [
                (1_700_000_010_000, "code.exe", 1, "coding", 60_000, 8.2, 500_000),
                (1_700_000_020_000, "cargo.exe", 0, "compile", 15_000, 45.0, 900_000),
                (1_700_000_030_000, "wt.exe", 1, "terminal", 5_000, 1.5, 120_000),
            ],
        )
        conn.executemany(
            """
            INSERT INTO memory_entries (
                domain, key, content_json, confidence, created_at_ms, updated_at_ms
            ) VALUES (?, ?, ?, ?, ?, ?)
            """,
            [
                ("hardware", "cpu", json.dumps({"cores": 8}), 0.7, 100, 100),
                ("hardware", "cpu", json.dumps({"cores": 8, "boost": True}), 0.9, 200, 200),
                ("hardware", None, json.dumps({"note": "v1"}), 0.5, 150, 150),
                ("hardware", None, json.dumps({"note": "v2"}), 0.6, 250, 250),
                ("hardware", "", json.dumps({"note": "empty-key"}), 0.8, 220, 220),
                ("policy", "mode", json.dumps({"level": "OBSERVE_ONLY"}), 1.0, 300, 300),
                ("policy", "mode", json.dumps({"level": "OBSERVE_ONLY", "rev": 2}), 1.0, 300, 300),
            ],
        )
        conn.commit()
    finally:
        conn.close()


def _call_rpc(db_path: Path, message: dict[str, Any]) -> dict[str, Any] | None:
    return server.handle_line(json.dumps(message), db_path)


def _decode_tool_payload(response: dict[str, Any]) -> tuple[bool, dict[str, Any]]:
    result = response["result"]
    text = result["content"][0]["text"]
    return bool(result["isError"]), json.loads(text)


class AisoMcpServerTests(unittest.TestCase):
    def setUp(self) -> None:
        self._tmp = tempfile.TemporaryDirectory(prefix="aiso mcp (test) ")
        self.tmp_dir = Path(self._tmp.name)
        self.db_path = self.tmp_dir / "aiso.db"
        _apply_migrations(self.db_path, up_to=5)
        _seed_sample_data(self.db_path)

    def tearDown(self) -> None:
        self._tmp.cleanup()

    def test_initialize_notification_and_tools_list(self) -> None:
        init_resp = _call_rpc(
            self.db_path,
            {"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2025-03-26"}},
        )
        assert init_resp is not None
        self.assertEqual(init_resp["id"], 1)
        self.assertEqual(init_resp["result"]["protocolVersion"], "2025-03-26")
        self.assertEqual(init_resp["result"]["capabilities"], {"tools": {}})

        fallback_init = _call_rpc(
            self.db_path,
            {"jsonrpc": "2.0", "id": 2, "method": "initialize", "params": {"protocolVersion": "1999-01-01"}},
        )
        assert fallback_init is not None
        self.assertEqual(fallback_init["result"]["protocolVersion"], "2024-11-05")

        notif_resp = _call_rpc(
            self.db_path,
            {"jsonrpc": "2.0", "method": "notifications/initialized"},
        )
        self.assertIsNone(notif_resp)

        list_resp = _call_rpc(self.db_path, {"jsonrpc": "2.0", "id": 3, "method": "tools/list"})
        assert list_resp is not None
        tools = list_resp["result"]["tools"]
        names = [t["name"] for t in tools]
        self.assertEqual(
            names,
            ["aiso_info", "aiso_recent_samples", "aiso_recent_activity", "aiso_memory_entries"],
        )
        for tool in tools:
            self.assertTrue(tool["annotations"]["readOnlyHint"])
            self.assertFalse(tool["annotations"]["destructiveHint"])

    def test_protocol_error_codes(self) -> None:
        parse_err = server.handle_line("{not json", self.db_path)
        assert parse_err is not None
        self.assertEqual(parse_err["error"]["code"], -32700)

        bad_req = _call_rpc(self.db_path, {"jsonrpc": "1.0", "id": 10, "method": "ping"})
        assert bad_req is not None
        self.assertEqual(bad_req["error"]["code"], -32600)

        missing_method = _call_rpc(self.db_path, {"jsonrpc": "2.0", "id": 11, "method": "nope/method"})
        assert missing_method is not None
        self.assertEqual(missing_method["error"]["code"], -32601)

        unknown_tool = _call_rpc(
            self.db_path,
            {"jsonrpc": "2.0", "id": 12, "method": "tools/call", "params": {"name": "run_sql", "arguments": {}}},
        )
        assert unknown_tool is not None
        self.assertEqual(unknown_tool["error"]["code"], -32602)

        bad_limit = _call_rpc(
            self.db_path,
            {
                "jsonrpc": "2.0",
                "id": 13,
                "method": "tools/call",
                "params": {"name": "aiso_recent_samples", "arguments": {"limit": 0}},
            },
        )
        assert bad_limit is not None
        self.assertEqual(bad_limit["error"]["code"], -32602)

        bool_limit = _call_rpc(
            self.db_path,
            {
                "jsonrpc": "2.0",
                "id": 14,
                "method": "tools/call",
                "params": {"name": "aiso_recent_samples", "arguments": {"limit": True}},
            },
        )
        assert bool_limit is not None
        self.assertEqual(bool_limit["error"]["code"], -32602)

    def test_aiso_info(self) -> None:
        resp = _call_rpc(
            self.db_path,
            {"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": "aiso_info"}},
        )
        assert resp is not None
        is_error, data = _decode_tool_payload(resp)
        self.assertFalse(is_error)
        self.assertTrue(data["read_only"])
        self.assertEqual(data["schema_version"], 5)
        self.assertEqual(len(data["applied_migrations"]), 5)
        self.assertEqual(
            data["row_counts"],
            {"telemetry_samples": 120, "activity_memory": 3, "memory_entries": 7},
        )
        self.assertEqual(data["latest_capture_at_ms"], 1_700_000_120_000)
        self.assertEqual(data["latest_activity_at_ms"], 1_700_000_030_000)
        self.assertEqual(data["missing_tables"], [])

    def test_recent_samples_filter_and_limit_cap(self) -> None:
        capped_resp = _call_rpc(
            self.db_path,
            {
                "jsonrpc": "2.0",
                "id": 2,
                "method": "tools/call",
                "params": {"name": "aiso_recent_samples", "arguments": {"limit": 500}},
            },
        )
        assert capped_resp is not None
        is_error, data = _decode_tool_payload(capped_resp)
        self.assertFalse(is_error)
        self.assertEqual(data["limit"], 100)
        self.assertTrue(data["limit_capped"])
        self.assertEqual(data["count"], 100)
        self.assertEqual(data["samples"][0]["captured_at_ms"], 1_700_000_120_000)
        self.assertIn("process_count", data["samples"][0])
        self.assertIn("max_process_cpu_pct", data["samples"][0])

        filtered_resp = _call_rpc(
            self.db_path,
            {
                "jsonrpc": "2.0",
                "id": 3,
                "method": "tools/call",
                "params": {
                    "name": "aiso_recent_samples",
                    "arguments": {"limit": 10, "since_ms": 1_700_000_118_000},
                },
            },
        )
        assert filtered_resp is not None
        is_error, filtered = _decode_tool_payload(filtered_resp)
        self.assertFalse(is_error)
        self.assertEqual(filtered["count"], 3)
        self.assertFalse(filtered["limit_capped"])

    def test_recent_activity(self) -> None:
        resp = _call_rpc(
            self.db_path,
            {
                "jsonrpc": "2.0",
                "id": 4,
                "method": "tools/call",
                "params": {
                    "name": "aiso_recent_activity",
                    "arguments": {"limit": 10, "since_ms": 1_700_000_020_000},
                },
            },
        )
        assert resp is not None
        is_error, data = _decode_tool_payload(resp)
        self.assertFalse(is_error)
        self.assertEqual(data["count"], 2)
        self.assertEqual(data["activity"][0]["executable_name"], "wt.exe")
        self.assertIs(data["activity"][0]["is_foreground"], True)
        self.assertEqual(data["activity"][1]["executable_name"], "cargo.exe")
        self.assertIs(data["activity"][1]["is_foreground"], False)

    def test_memory_entries_latest_per_domain_key_and_filter(self) -> None:
        resp = _call_rpc(
            self.db_path,
            {
                "jsonrpc": "2.0",
                "id": 5,
                "method": "tools/call",
                "params": {"name": "aiso_memory_entries", "arguments": {"limit": 20}},
            },
        )
        assert resp is not None
        is_error, data = _decode_tool_payload(resp)
        self.assertFalse(is_error)
        self.assertEqual(data["count"], 4)
        by_key = {(e["domain"], e["key"]): e["content"] for e in data["entries"]}
        self.assertEqual(by_key[("hardware", "cpu")], {"cores": 8, "boost": True})
        self.assertEqual(by_key[("hardware", None)], {"note": "v2"})
        self.assertEqual(by_key[("hardware", "")], {"note": "empty-key"})
        self.assertEqual(by_key[("policy", "mode")], {"level": "OBSERVE_ONLY", "rev": 2})

        filtered_resp = _call_rpc(
            self.db_path,
            {
                "jsonrpc": "2.0",
                "id": 6,
                "method": "tools/call",
                "params": {"name": "aiso_memory_entries", "arguments": {"domain": "policy"}},
            },
        )
        assert filtered_resp is not None
        is_error, filtered = _decode_tool_payload(filtered_resp)
        self.assertFalse(is_error)
        self.assertEqual(filtered["count"], 1)
        self.assertEqual(filtered["entries"][0]["domain"], "policy")

    def test_missing_database_returns_structured_error_without_creating_file(self) -> None:
        missing_path = self.tmp_dir / "does_not_exist.db"
        resp = _call_rpc(
            missing_path,
            {"jsonrpc": "2.0", "id": 7, "method": "tools/call", "params": {"name": "aiso_info"}},
        )
        assert resp is not None
        is_error, data = _decode_tool_payload(resp)
        self.assertTrue(is_error)
        self.assertEqual(data["error"], "database_not_found")
        self.assertFalse(missing_path.exists())

    def test_missing_tables_handled_gracefully(self) -> None:
        v1_db = self.tmp_dir / "v1_only.db"
        _apply_migrations(v1_db, up_to=1)
        conn = sqlite3.connect(v1_db)
        try:
            conn.execute(
                "INSERT INTO telemetry_samples (captured_at_ms, cpu_usage_pct) VALUES (?, ?)",
                (1_700_000_000_000, 12.0),
            )
            conn.commit()
        finally:
            conn.close()

        info_resp = _call_rpc(
            v1_db,
            {"jsonrpc": "2.0", "id": 8, "method": "tools/call", "params": {"name": "aiso_info"}},
        )
        assert info_resp is not None
        is_error, info = _decode_tool_payload(info_resp)
        self.assertFalse(is_error)
        self.assertEqual(info["schema_version"], 1)
        self.assertIsNone(info["row_counts"]["memory_entries"])
        self.assertIn("memory_entries", info["missing_tables"])

        samples_resp = _call_rpc(
            v1_db,
            {
                "jsonrpc": "2.0",
                "id": 9,
                "method": "tools/call",
                "params": {"name": "aiso_recent_samples", "arguments": {"limit": 5}},
            },
        )
        assert samples_resp is not None
        is_error, samples = _decode_tool_payload(samples_resp)
        self.assertFalse(is_error)
        self.assertEqual(samples["count"], 1)
        self.assertNotIn("process_count", samples["samples"][0])

        mem_resp = _call_rpc(
            v1_db,
            {
                "jsonrpc": "2.0",
                "id": 10,
                "method": "tools/call",
                "params": {"name": "aiso_memory_entries"},
            },
        )
        assert mem_resp is not None
        is_error, mem_err = _decode_tool_payload(mem_resp)
        self.assertTrue(is_error)
        self.assertEqual(mem_err["error"], "table_missing")
        self.assertEqual(mem_err["table"], "memory_entries")

    def test_readonly_connection_rejects_writes(self) -> None:
        conn = server.open_readonly(self.db_path)
        try:
            with self.assertRaises(sqlite3.OperationalError) as ctx:
                conn.execute(
                    "INSERT INTO telemetry_samples (captured_at_ms, cpu_usage_pct) VALUES (?, ?)",
                    (9_999_999_999_999, 99.0),
                )
            self.assertIn("attempt to write a readonly database", str(ctx.exception).lower())
        finally:
            conn.close()

    def test_resolve_db_path_precedence(self) -> None:
        explicit = server.resolve_db_path(
            {"AISO_DB_PATH": str(self.db_path), "LOCALAPPDATA": str(self.tmp_dir)}
        )
        self.assertEqual(explicit, self.db_path)

        local = server.resolve_db_path({"LOCALAPPDATA": str(self.tmp_dir)})
        self.assertEqual(local, self.tmp_dir / "AISO" / "aiso.db")

    def test_serve_stdio_stream_and_subprocess_env(self) -> None:
        payload = "\n".join(
            [
                json.dumps({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {}}),
                json.dumps({"jsonrpc": "2.0", "method": "notifications/initialized"}),
                json.dumps({"jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": {"name": "aiso_info"}}),
            ]
        ) + "\n"
        out = io.StringIO()
        server.serve_stdio(db_path=self.db_path, stdin=io.StringIO(payload), stdout=out)
        lines = [json.loads(line) for line in out.getvalue().splitlines()]
        self.assertEqual(len(lines), 2)
        self.assertEqual(lines[0]["id"], 1)
        self.assertEqual(lines[1]["id"], 2)

        proc = subprocess.run(
            [sys.executable, str(SERVER_PATH)],
            input=payload,
            text=True,
            encoding="utf-8",
            capture_output=True,
            env={"AISO_DB_PATH": str(self.db_path), "SYSTEMROOT": r"C:\Windows"},
            check=True,
        )
        sub_lines = [json.loads(line) for line in proc.stdout.splitlines()]
        self.assertEqual(len(sub_lines), 2)
        is_error, info = _decode_tool_payload(sub_lines[1])
        self.assertFalse(is_error)
        self.assertEqual(info["schema_version"], 5)


if __name__ == "__main__":
    unittest.main()
