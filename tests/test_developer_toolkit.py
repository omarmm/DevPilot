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


    def test_claude_mem_data_dir_defaults_to_hidden_home_directory(self):
        result = MODULE.claude_mem_data_dir("/tmp/test-home", {})
        self.assertEqual(result, Path("/tmp/test-home/.claude-mem"))

    def test_claude_mem_data_dir_respects_explicit_override(self):
        result = MODULE.claude_mem_data_dir("/tmp/test-home", {
            "CLAUDE_MEM_DATA_DIR": "/tmp/custom-memory"
        })
        self.assertEqual(result, Path("/tmp/custom-memory"))

    def test_claude_mem_worker_port_accepts_valid_port(self):
        import tempfile
        with tempfile.TemporaryDirectory() as directory:
            (Path(directory) / ".worker.port").write_text("37777")
            self.assertEqual(MODULE.claude_mem_worker_port(directory), 37777)

    def test_claude_mem_worker_port_rejects_invalid_port(self):
        import tempfile
        with tempfile.TemporaryDirectory() as directory:
            (Path(directory) / ".worker.port").write_text("99999")
            self.assertIsNone(MODULE.claude_mem_worker_port(directory))

    def test_claude_mem_opencode_plugin_detection(self):
        import tempfile
        with tempfile.TemporaryDirectory() as directory:
            plugin_dir = Path(directory) / ".config" / "opencode" / "plugins"
            plugin_dir.mkdir(parents=True)
            plugin = plugin_dir / "claude-mem.js"
            plugin.write_text("// test plugin")
            state, detected_path = MODULE.claude_mem_opencode_state(directory)
            self.assertEqual(state, "Plugin file detected")
            self.assertEqual(detected_path, plugin)

    def test_claude_mem_opencode_detection_does_not_rewrite_jsonc(self):
        import tempfile
        with tempfile.TemporaryDirectory() as directory:
            config = Path(directory) / ".config" / "opencode" / "opencode.json"
            config.parent.mkdir(parents=True)
            config.write_text('{ // comments are valid JSONC\\n "plugin": [] }')
            state, detected_path = MODULE.claude_mem_opencode_state(directory)
            self.assertEqual(state, "Config present; format not verified")
            self.assertEqual(detected_path, config)

    def test_claude_mem_claude_code_plugin_directory_detection(self):
        import tempfile
        with tempfile.TemporaryDirectory() as directory:
            plugin = Path(directory) / ".claude" / "plugins" / "claude-mem"
            plugin.mkdir(parents=True)
            state, detected_path = MODULE.claude_mem_claude_code_state(directory)
            self.assertEqual(state, "Plugin directory detected")
            self.assertEqual(detected_path, plugin)


    def test_ccusage_parser_accepts_warning_before_json(self):
        payload = 'WARN codex: skipped 2 inputs (unreadable)\\n' + json.dumps({
            'daily': [{'inputTokens': 10, 'outputTokens': 5}],
            'totals': {'inputTokens': 10, 'outputTokens': 5, 'totalTokens': 15}
        })
        result = MODULE.summarize_ccusage_json(payload)
        self.assertEqual(result['rows'], 1)
        self.assertEqual(result['tokens']['totalTokens'], 15)


if __name__ == "__main__":
    unittest.main()
