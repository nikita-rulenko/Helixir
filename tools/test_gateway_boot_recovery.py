"""Black-box MCP regression: backend outage/recovery and malformed FastThink.

Run through make test-gateway-boot, which builds both tested executables.
Only disposable loopback processes and synthetic mock data are used.
"""

from __future__ import annotations

import json
import os
from pathlib import Path
import socket
import subprocess
import tempfile
import time
import unittest
import urllib.error
import urllib.request

ROOT = Path(__file__).resolve().parents[1]


def unused_port() -> int:
    with socket.socket() as listener:
        listener.bind(("127.0.0.1", 0))
        return listener.getsockname()[1]


class GatewayBootRecoveryTests(unittest.TestCase):
    def setUp(self) -> None:
        self.work = tempfile.TemporaryDirectory(prefix="helixir-gateway-boot-")
        self.addCleanup(self.work.cleanup)
        self.directory = Path(self.work.name)
        self.process_logs: dict[int, Path] = {}
        self.opener = urllib.request.build_opener(urllib.request.ProxyHandler({}))
        self.backend_port = unused_port()
        self.gateway_port = unused_port()
        while self.gateway_port == self.backend_port:
            self.gateway_port = unused_port()
        self.url = f"http://127.0.0.1:{self.gateway_port}/mcp"
        self.session_id: str | None = None
        self.request_id = 0
        self.env = {
            key: value for key, value in os.environ.items()
            if not key.startswith(("HELIX_", "HELIXIR_", "HELIXDB_MOCK_"))
        }
        config = self.directory / "helixir.toml"
        config.write_text(
            f'host = "127.0.0.1"\nport = {self.backend_port}\n'
            'llm_fallback_enabled = false\nllm_fallback_chain = []\n'
            f'llm_base_url = "http://127.0.0.1:{self.backend_port}/unexpected-llm"\n'
            f'embedding_url = "http://127.0.0.1:{self.backend_port}/unexpected-embedding"\n'
            '[retry]\nmax = 1\ninitial_delay_ms = 1\n'
            '[gateway]\nauth_token = "boot-regression-token"\n',
            encoding="utf-8",
        )
        self.env.update({
            "HELIXIR_CONFIG": str(config), "HELIXIR_SELF_SEED": "0",
            "HELIXIR_EMBED_CACHE_WARMUP": "0", "HELIXIR_INGEST_BUFFER": "1",
            "NO_PROXY": "localhost,127.0.0.1,::1",
            "no_proxy": "localhost,127.0.0.1,::1", "RUST_LOG": "helixir=info",
        })
        self.gateway = self.spawn(
            ROOT / "helixir/target/debug/helixir", "gateway", "run",
            "--bind", f"127.0.0.1:{self.gateway_port}", "--require-auth",
        )

    def spawn(self, executable: Path, *args: str) -> subprocess.Popen:
        self.assertTrue(executable.is_file(), f"build executable first: {executable}")
        log = (self.directory / f"{executable.name}-{time.monotonic_ns()}.log").open("w+")
        self.addCleanup(log.close)
        process = subprocess.Popen(
            [str(executable), *args], env=self.env, stdout=log, stderr=log,
        )
        self.process_logs[process.pid] = Path(log.name)

        def stop() -> None:
            if process.poll() is None:
                process.terminate()
                try:
                    process.wait(timeout=5)
                except subprocess.TimeoutExpired:
                    process.kill()
                    process.wait(timeout=5)

        self.addCleanup(stop)
        return process

    def rpc(self, method: str, params: dict, *, authorize: bool = True) -> dict:
        self.request_id += 1
        headers = {
            "Accept": "application/json, text/event-stream",
            "Content-Type": "application/json",
        }
        if authorize:
            headers["Authorization"] = "Bearer boot-regression-token"
        if self.session_id:
            headers["mcp-session-id"] = self.session_id
        payload = {"jsonrpc": "2.0", "method": method, "params": params}
        if not method.startswith("notifications/"):
            payload["id"] = self.request_id
        request = urllib.request.Request(
            self.url, json.dumps(payload).encode(), headers, method="POST",
        )
        with self.opener.open(request, timeout=3) as response:
            body = response.read().decode()
            if method == "initialize":
                self.session_id = response.headers.get("mcp-session-id")
            if "text/event-stream" in response.headers.get("content-type", ""):
                body = next(line[6:] for line in body.splitlines() if line.startswith("data: "))
        return json.loads(body) if body.strip() else {}

    def tool(self, name: str, **arguments: object) -> object:
        envelope = self.rpc("tools/call", {"name": name, "arguments": arguments})
        self.assertNotIn("error", envelope, envelope)
        result = envelope["result"]
        self.assertFalse(result.get("isError"), result)
        return json.loads(result["content"][0]["text"])

    def test_backend_recovery_keeps_session_and_invalid_thoughts_are_atomic(self) -> None:
        initialize = {
            "protocolVersion": "2025-06-18", "capabilities": {},
            "clientInfo": {"name": "boot-regression", "version": "1"},
        }
        deadline = time.monotonic() + 10
        while True:
            self.assertIsNone(self.gateway.poll(), "gateway exited before backend recovery")
            try:
                self.rpc("initialize", initialize)
                break
            except urllib.error.URLError:
                if time.monotonic() >= deadline:
                    raise
                time.sleep(0.05)
        self.assertIsNotNone(self.session_id)
        original_session = self.session_id
        self.rpc("notifications/initialized", {})
        tools = self.rpc("tools/list", {})["result"]["tools"]
        self.assertEqual(len(tools), 23)
        self.assertIn("search_memory", {tool["name"] for tool in tools})
        with self.assertRaises(urllib.error.HTTPError) as denied:
            self.rpc("tools/list", {}, authorize=False)
        self.assertEqual(denied.exception.code, 401)

        # A real memory request must fail rather than fabricate an empty result.
        unavailable = self.rpc("tools/call", {
            "name": "list_memories",
            "arguments": {"actor_id": "operator", "user_id": "operator", "limit": 1},
        })
        self.assertTrue("error" in unavailable or unavailable.get("result", {}).get("isError"))

        self.backend = self.spawn(
            ROOT / "helixdb-mock/target/debug/helixdb-mock",
            "--listen", f"127.0.0.1:{self.backend_port}",
            "--profile", "fast", "--scenario", "baseline-5k",
        )
        deadline = time.monotonic() + 30
        while True:
            self.assertIsNone(self.gateway.poll())
            self.assertIsNone(self.backend.poll())
            envelope = self.rpc("tools/call", {
                "name": "list_memories",
                "arguments": {"actor_id": "operator", "user_id": "operator", "limit": 1},
            })
            if "error" not in envelope and not envelope["result"].get("isError"):
                break
            self.assertLess(time.monotonic(), deadline, envelope)
            time.sleep(0.1)
        self.assertEqual(self.session_id, original_session)
        self.assertIsInstance(json.loads(envelope["result"]["content"][0]["text"]), list)

        # list_memories can access the recovered DB directly. Separately prove
        # the failed background initializer retried and finished its bootstrap.
        deadline = time.monotonic() + 30
        while "Gateway ready" not in self.process_logs[self.gateway.pid].read_text():
            self.assertIsNone(self.gateway.poll())
            self.assertLess(time.monotonic(), deadline, "backend initializer did not recover")
            time.sleep(0.1)

        args = {"actor_id": "operator", "session_id": "boot-fastthink"}
        root = self.tool("think_start", **args, initial_thought="root")["root_thought_idx"]
        for invalid in [root + 1, 999]:
            cases = [
                ("think_add", {"content": "bad", "parent_idx": invalid}),
                ("think_recall", {"query": "bad", "user_id": "operator", "parent_idx": invalid}),
                ("think_conclude", {"conclusion": "bad", "supporting_idx": [invalid]}),
                ("think_conclude", {"conclusion": "bad", "supporting_idx": [root, invalid]}),
            ]
            for name, extra in cases:
                rejected = self.rpc("tools/call", {"name": name, "arguments": {**args, **extra}})
                self.assertEqual(rejected["error"]["code"], -32602)
                status = self.tool("think_status", **args)
                self.assertEqual(status["thought_count"], 1)
                self.assertEqual(status["status"], "thinking")
        added = self.tool("think_add", **args, content="valid", parent_idx=root)
        self.tool("think_conclude", **args, conclusion="recovered", supporting_idx=[root, added["thought_idx"]])
        self.assertTrue(self.tool("think_status", **args)["has_conclusion"])
        self.tool("think_discard", **args)


if __name__ == "__main__":
    unittest.main()
