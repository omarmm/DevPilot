import importlib.util
import json
import unittest
from pathlib import Path


SOURCE = Path(__file__).resolve().parents[1] / "linux_work_setup.py"
SPEC = importlib.util.spec_from_file_location("devpilot_app", SOURCE)
MODULE = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(MODULE)


class DeveloperToolkitHelperTests(unittest.TestCase):
    def test_serena_config_preserves_unrelated_opencode_settings(self):
        original = {
            "theme": "dark",
            "mcp": {"other-server": {"type": "local", "command": ["other"]}},
        }
        updated = MODULE.update_opencode_serena_config(
            json.dumps(original), ["/usr/bin/serena", "start-mcp-server"], True
        )
        result = json.loads(updated)
        self.assertEqual(result["theme"], "dark")
        self.assertEqual(result["mcp"]["other-server"], original["mcp"]["other-server"])
        self.assertEqual(
            result["mcp"]["serena"]["command"],
            ["/usr/bin/serena", "start-mcp-server"],
        )
        self.assertTrue(result["mcp"]["serena"]["enabled"])

    def test_serena_config_can_toggle_without_replacing_command(self):
        original = {
            "mcp": {
                "serena": {
                    "type": "local",
                    "command": ["uvx", "serena"],
                    "enabled": True,
                }
            }
        }
        result = json.loads(
            MODULE.update_opencode_serena_config(json.dumps(original), enabled=False)
        )
        self.assertEqual(result["mcp"]["serena"]["command"], ["uvx", "serena"])
        self.assertFalse(result["mcp"]["serena"]["enabled"])

    def test_invalid_json_is_rejected_without_silent_overwrite(self):
        with self.assertRaises(ValueError):
            MODULE.update_opencode_serena_config('{"mcp": { // jsonc')

    def test_invalid_mcp_shape_is_rejected(self):
        with self.assertRaises(ValueError):
            MODULE.update_opencode_serena_config(json.dumps({"mcp": []}))

    def test_ccusage_extracts_tokens_and_cost_when_present(self):
        payload = json.dumps({
            "daily": [
                {"inputTokens": 120, "outputTokens": 30, "totalCost": 0.42},
                {"inputTokens": 80, "outputTokens": 20, "totalCost": 0.18},
            ]
        })
        result = MODULE.summarize_ccusage_json(payload)
        self.assertEqual(result["rows"], 2)
        self.assertEqual(result["tokens"]["inputTokens"], 200)
        self.assertEqual(result["tokens"]["outputTokens"], 50)
        self.assertAlmostEqual(result["cost"]["totalCost"], 0.60)

    def test_ccusage_never_reports_missing_cost_as_zero(self):
        result = MODULE.summarize_ccusage_json(json.dumps({
            "daily": [{"inputTokens": 10, "outputTokens": 4}]
        }))
        self.assertEqual(result["cost"], {})
        self.assertIn("unavailable", result["pricing_note"])

    def test_ccusage_rejects_invalid_json(self):
        with self.assertRaises(ValueError):
            MODULE.summarize_ccusage_json("not json")


if __name__ == "__main__":
    unittest.main()
