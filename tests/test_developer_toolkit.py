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


    def test_workstation_bundle_exports_selected_configs_without_private_keys(self):
        import tempfile
        with tempfile.TemporaryDirectory() as source, tempfile.TemporaryDirectory() as output:
            home = Path(source)
            config = home / ".config" / "linux-work-setup" / "config.json"
            config.parent.mkdir(parents=True)
            config.write_text(json.dumps({"settings": {"workspace_root": str(home / "Projects")}}))
            ssh = home / ".ssh"
            ssh.mkdir()
            (ssh / "config").write_text("Host github.com\\n  IdentityFile ~/.ssh/id_ed25519\\n")
            (ssh / "id_ed25519").write_text("PRIVATE KEY MUST NOT BE EXPORTED")
            bundle = Path(output) / "machine.devpilot.zip"
            manifest = MODULE.create_workstation_bundle(home, bundle)
            imported, members = MODULE.inspect_workstation_bundle(bundle)
            self.assertEqual(imported["format"], "devpilot-workstation")
            self.assertIn("home/.ssh/config", members)
            self.assertNotIn("home/.ssh/id_ed25519", members)
            self.assertIn("SSH private keys", imported["excluded"])

    def test_workstation_bundle_restore_rewrites_home_paths_and_creates_safety_backup(self):
        import tempfile
        class FakeBackup:
            def create(self, extra_files=()):
                return Path("/tmp/pre-restore-backup")
        with tempfile.TemporaryDirectory() as source, tempfile.TemporaryDirectory() as output, tempfile.TemporaryDirectory() as target:
            source_home = Path(source)
            config = source_home / ".config" / "linux-work-setup" / "config.json"
            config.parent.mkdir(parents=True)
            config.write_text(json.dumps({"settings": {"workspace_root": str(source_home / "Projects")}}))
            bundle = Path(output) / "machine.devpilot.zip"
            MODULE.create_workstation_bundle(source_home, bundle)
            backup, restored = MODULE.restore_workstation_bundle(bundle, target, FakeBackup())
            self.assertEqual(backup, Path("/tmp/pre-restore-backup"))
            self.assertIn(".config/linux-work-setup/config.json", restored)
            restored_config = json.loads((Path(target) / ".config/linux-work-setup/config.json").read_text())
            self.assertEqual(restored_config["settings"]["workspace_root"], str(Path(target) / "Projects"))

    def test_workstation_bundle_rejects_wrong_format(self):
        import tempfile
        import zipfile
        with tempfile.TemporaryDirectory() as directory:
            bundle = Path(directory) / "bad.zip"
            with zipfile.ZipFile(bundle, "w") as archive:
                archive.writestr("manifest.json", json.dumps({"format": "other", "version": 1}))
            with self.assertRaises(ValueError):
                MODULE.inspect_workstation_bundle(bundle)



    def test_migration_export_redacts_secret_like_json_fields(self):
        value = {"provider": {"apiKey": "secret-value", "model": "local"}, "access_token": "token-value"}
        redacted = MODULE._redact_migration_secrets(value)
        # Secret values are replaced by a placeholder (not removed) so import can merge safely.
        self.assertEqual(redacted, {"provider": {"apiKey": MODULE.MIGRATION_REDACTED, "model": "local"},
                                    "access_token": MODULE.MIGRATION_REDACTED})
        self.assertNotIn("secret-value", json.dumps(redacted))
        self.assertNotIn("token-value", json.dumps(redacted))



    def test_workstation_bundle_includes_workspace_roots_and_skips_generated_and_secret_files(self):
        import tempfile
        with tempfile.TemporaryDirectory() as source, tempfile.TemporaryDirectory() as output:
            home = Path(source)
            projects = home / "Projects"
            project = projects / "personal" / "my-app"
            project.mkdir(parents=True)
            (home / ".config" / "linux-work-setup").mkdir(parents=True)
            (home / ".config" / "linux-work-setup" / "config.json").write_text(
                json.dumps({"settings": {"workspace_root": str(projects)}})
            )
            (project / "README.md").write_text("project")
            (project / ".env").write_text("SECRET=value")
            (project / "node_modules").mkdir()
            (project / "node_modules" / "large.js").write_text("generated")
            (project / ".git").mkdir()
            (project / ".git" / "config").write_text("[remote]\\n")
            bundle = Path(output) / "workstation.devpilot.zip"
            manifest = MODULE.create_workstation_bundle(home, bundle, include_workspaces=True)
            _, members = MODULE.inspect_workstation_bundle(bundle)
            self.assertIn("workspaces/personal/my-app/README.md", members)
            self.assertIn("workspaces/personal/my-app/.git/config", members)
            self.assertNotIn("workspaces/personal/my-app/.env", members)
            self.assertNotIn("workspaces/personal/my-app/node_modules/large.js", members)
            self.assertEqual(manifest["workspaces"][0]["directory"], "personal")


    def test_workstation_bundle_skips_projects_by_default(self):
        import tempfile
        with tempfile.TemporaryDirectory() as source, tempfile.TemporaryDirectory() as output:
            home = Path(source)
            projects = home / "Projects" / "personal" / "app"
            projects.mkdir(parents=True)
            (projects / "README.md").write_text("project")
            bundle = Path(output) / "default.devpilot.zip"
            manifest = MODULE.create_workstation_bundle(home, bundle)
            _, members = MODULE.inspect_workstation_bundle(bundle)
            self.assertFalse(manifest["include_workspaces"])
            self.assertEqual(manifest["workspace_files"], 0)
            self.assertEqual(manifest["workspace_root"], str(home / "Projects"))
            self.assertIn("home/.config/linux-work-setup/config.json", members)
            self.assertNotIn("workspaces/personal/app/README.md", members)


if __name__ == "__main__":
    unittest.main()
