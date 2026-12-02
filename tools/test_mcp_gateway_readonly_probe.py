from __future__ import annotations

import unittest

from tools import mcp_gateway_readonly_probe as probe


class GatewayReadonlyProbeTests(unittest.TestCase):
    def test_lifecycle_calls_are_model_free_and_preserve_presence_pairing(self) -> None:
        calls = probe.model_free_calls("release-operator")
        names = [name for name, _ in calls]

        self.assertEqual(
            names,
            ["agent_heartbeat", "list_memories", "agent_farewell"],
        )
        self.assertNotIn("search_memory", names)
        self.assertEqual(calls[0][1]["agent_id"], calls[2][1]["agent_id"])
        self.assertEqual(calls[1][1]["actor_id"], "release-operator")
        self.assertEqual(calls[1][1]["user_id"], "release-operator")
        self.assertEqual(calls[1][1]["limit"], 1)

    def test_tool_error_fails_instead_of_reporting_a_green_probe(self) -> None:
        with self.assertRaisesRegex(RuntimeError, "list_memories.*tool error"):
            probe.require_tool_success("list_memories", {"isError": True})

    def test_success_accepts_both_omitted_and_explicit_false_error_flags(self) -> None:
        probe.require_tool_success("list_memories", {"content": []})
        probe.require_tool_success("list_memories", {"isError": False, "content": []})


if __name__ == "__main__":
    unittest.main()
