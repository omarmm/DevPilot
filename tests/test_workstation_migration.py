"""Regression tests for workstation migration defects found in the 2026-12 audit (M-*, S-*, X-1, G-2)."""
import importlib.util
import json
import os
import tempfile
import unittest
import zipfile
from pathlib import Path

SOURCE = Path(__file__).resolve().parents[1] / "linux_work_setup.py"
SPEC = importlib.util.spec_from_file_location("devpilot_app_migration", SOURCE)
MODULE = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(MODULE)


class RecordingBackup:
    """Backup double that copies requested files, like the real Backup.create."""

    def __init__(self, root):
        self.root = Path(root)
        self.requested = []

    def create(self, extra_files=()):
        self.requested = [Path(p) for p in extra_files]
        dest = self.root / "safety"
        dest.mkdir(parents=True, exist_ok=True)
        for index, path in enumerate(self.requested):
            (dest / f"{index}-{path.name}").write_bytes(Path(path).read_bytes())
        return dest


class MigrationTestCase(unittest.TestCase):
    def setUp(self):
        self._dirs = [tempfile.TemporaryDirectory() for _ in range(4)]
        self.source, self.target, self.out, self.scratch = (Path(d.name) for d in self._dirs)

    def tearDown(self):
        for d in self._dirs:
            d.cleanup()

    def write(self, base, relative, text):
        path = base / relative
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text, encoding="utf-8")
        return path

    def export(self, include_workspaces=False):
        bundle = self.out / "b.devpilot.zip"
        manifest = MODULE.create_workstation_bundle(self.source, bundle, include_workspaces=include_workspaces)
        return bundle, manifest


class WorkspaceRootAlwaysIncluded(MigrationTestCase):
    def test_generated_config_carries_default_workspace_root(self):  # M-1
        bundle, manifest = self.export()
        with zipfile.ZipFile(bundle) as z:
            config = json.loads(z.read("home/.config/linux-work-setup/config.json"))
        self.assertEqual(config["settings"]["workspace_root"], str(self.source.resolve() / "Projects"))
        item = next(i for i in manifest["items"] if i["path"].endswith("config.json"))
        self.assertTrue(item.get("generated"))

    def test_manifest_note_matches_project_folder_choice(self):  # G-2
        _, manifest = self.export(include_workspaces=False)
        self.assertIn("not included", manifest["note"])
        self.assertNotIn("included recursively", manifest["note"])


class ImportPreview(MigrationTestCase):
    def test_preview_summarizes_config_and_project_members(self):  # M-2
        self.write(self.source, "Projects/app/README.md", "x")
        self.write(self.source, "Projects/app/src/main.py", "x")
        bundle, _ = self.export(include_workspaces=True)
        _, members = MODULE.inspect_workstation_bundle(bundle)
        config, projects = MODULE.summarize_bundle_members(members)
        self.assertIn(".config/linux-work-setup/config.json", config)
        self.assertEqual(projects, {"app": 2})


class GitIdentityMigration(MigrationTestCase):
    def test_profile_include_files_are_exported_and_paths_rewritten(self):  # M-3
        src_home = str(self.source.resolve())
        profile = self.write(self.source, ".config/linux-work-setup/git-profiles/abc.gitconfig",
                             '[user]\n\tname = "Dev"\n\temail = "dev@example.com"\n')
        self.write(self.source, ".gitconfig",
                   f'[includeIf "gitdir:{src_home}/Projects/work/**"]\n\tpath = "{profile}"\n')
        self.write(self.source, ".ssh/config", f"Host gh-work\n    IdentityFile {src_home}/.ssh/id_ed25519_gh-work\n")
        bundle, _ = self.export()
        MODULE.restore_workstation_bundle(bundle, self.target, RecordingBackup(self.scratch))
        dst = str(self.target.resolve())
        self.assertTrue((self.target / ".config/linux-work-setup/git-profiles/abc.gitconfig").is_file())
        gitconfig = (self.target / ".gitconfig").read_text()
        self.assertIn(f"gitdir:{dst}/Projects/work/**", gitconfig)
        self.assertIn(f'"{dst}/.config/linux-work-setup/git-profiles/abc.gitconfig"', gitconfig)
        self.assertNotIn(src_home + "/", gitconfig)
        self.assertIn(f"IdentityFile {dst}/.ssh/id_ed25519_gh-work", (self.target / ".ssh/config").read_text())

    def test_home_rewrite_respects_path_boundaries(self):
        self.assertEqual(MODULE._replace_home_in_text("/home/a/x /home/ab/y", "/home/a", "/home/z"),
                         "/home/z/x /home/ab/y")


class SafeRestore(MigrationTestCase):
    def test_every_overwritten_file_is_backed_up(self):  # M-4
        self.write(self.source, ".claude/settings.json", json.dumps({"model": "x"}))
        self.write(self.source, ".codex/config.toml", 'model = "x"\n')
        original = self.write(self.target, ".claude/settings.json", json.dumps({"model": "old"}))
        self.write(self.target, ".codex/config.toml", 'model = "old"\n')
        bundle, _ = self.export()
        backup = RecordingBackup(self.scratch)
        MODULE.restore_workstation_bundle(bundle, self.target, backup)
        requested = {p.resolve() for p in backup.requested}
        self.assertIn(original.resolve(), requested)
        self.assertIn((self.target / ".codex/config.toml").resolve(), requested)

    def test_destination_secrets_survive_import(self):  # M-5
        self.write(self.source, ".claude/settings.json",
                   json.dumps({"env": {"ANTHROPIC_API_KEY": "source-secret", "MODE": "a"}}))
        self.write(self.target, ".claude/settings.json",
                   json.dumps({"env": {"ANTHROPIC_API_KEY": "destination-secret"}}))
        bundle, _ = self.export()
        with zipfile.ZipFile(bundle) as z:
            self.assertNotIn(b"source-secret", z.read("home/.claude/settings.json"))
        MODULE.restore_workstation_bundle(bundle, self.target, RecordingBackup(self.scratch))
        restored = json.loads((self.target / ".claude/settings.json").read_text())
        self.assertEqual(restored["env"]["ANTHROPIC_API_KEY"], "destination-secret")
        self.assertEqual(restored["env"]["MODE"], "a")

    def test_placeholder_is_never_written_when_destination_has_no_value(self):
        self.write(self.source, ".claude/settings.json", json.dumps({"apiKey": "s", "theme": "dark"}))
        bundle, _ = self.export()
        MODULE.restore_workstation_bundle(bundle, self.target, RecordingBackup(self.scratch))
        restored = (self.target / ".claude/settings.json").read_text()
        self.assertNotIn(MODULE.MIGRATION_REDACTED, restored)
        self.assertEqual(json.loads(restored), {"theme": "dark"})

    def test_toml_secrets_are_redacted_and_merged(self):  # S-2
        self.write(self.source, ".codex/config.toml",
                   '[mcp_servers.gh.env]\nGITHUB_TOKEN = "ghp_source"\nOTHER = "keep"\n')
        self.write(self.target, ".codex/config.toml", '[mcp_servers.gh.env]\nGITHUB_TOKEN = "ghp_dest"\n')
        bundle, _ = self.export()
        with zipfile.ZipFile(bundle) as z:
            exported = z.read("home/.codex/config.toml").decode()
        self.assertNotIn("ghp_source", exported)
        MODULE.restore_workstation_bundle(bundle, self.target, RecordingBackup(self.scratch))
        restored = (self.target / ".codex/config.toml").read_text()
        self.assertIn('GITHUB_TOKEN = "ghp_dest"', restored)
        self.assertIn('OTHER = "keep"', restored)
        self.assertNotIn(MODULE.MIGRATION_REDACTED, restored)


class ProjectExportSecurity(MigrationTestCase):
    def test_git_remote_credentials_are_scrubbed_but_history_kept(self):  # S-1
        self.write(self.source, "Projects/app/.git/config",
                   '[remote "origin"]\n\turl = https://user:ghp_SECRET@github.com/o/r.git\n'
                   '[remote "tok"]\n\turl = https://ghp_ONLYTOKEN@github.com/o/r.git\n'
                   '[remote "ssh"]\n\turl = ssh://git@github.com/o/r.git\n'
                   '[http]\n\textraheader = AUTHORIZATION: basic abc\n')
        self.write(self.source, "Projects/app/.git/HEAD", "ref: refs/heads/main\n")
        bundle, _ = self.export(include_workspaces=True)
        with zipfile.ZipFile(bundle) as z:
            config = z.read("workspaces/app/.git/config").decode()
            self.assertIn("workspaces/app/.git/HEAD", z.namelist())
        self.assertNotIn("ghp_SECRET", config)
        self.assertNotIn("ghp_ONLYTOKEN", config)
        self.assertNotIn("AUTHORIZATION", config)
        self.assertIn("https://github.com/o/r.git", config)
        self.assertIn("ssh://git@github.com/o/r.git", config)

    def test_env_templates_are_kept_and_real_env_files_excluded(self):  # X-1
        self.write(self.source, "Projects/app/.env.example", "KEY=\n")
        self.write(self.source, "Projects/app/.env", "KEY=secret\n")
        self.write(self.source, "Projects/app/.git-credentials", "https://u:p@h\n")
        bundle, _ = self.export(include_workspaces=True)
        with zipfile.ZipFile(bundle) as z:
            names = z.namelist()
        self.assertIn("workspaces/app/.env.example", names)
        self.assertNotIn("workspaces/app/.env", names)
        self.assertNotIn("workspaces/app/.git-credentials", names)

    def test_executable_mode_survives_round_trip(self):
        script = self.write(self.source, "Projects/app/run.sh", "#!/bin/sh\n")
        os.chmod(script, 0o755)
        bundle, _ = self.export(include_workspaces=True)
        MODULE.restore_workstation_bundle(bundle, self.target, RecordingBackup(self.scratch))
        self.assertTrue(os.access(self.target / "Projects/app/run.sh", os.X_OK))


class BundleValidation(MigrationTestCase):
    def _bundle(self, members):
        bundle = self.out / "evil.zip"
        with zipfile.ZipFile(bundle, "w") as z:
            z.writestr("manifest.json", json.dumps({"format": MODULE.MIGRATION_FORMAT, "version": MODULE.MIGRATION_VERSION}))
            for info in members:
                z.writestr(info, b"x")
        return bundle

    def test_rejects_traversal_and_symlinks(self):  # S-8
        with self.assertRaises(ValueError):
            MODULE.inspect_workstation_bundle(self._bundle([zipfile.ZipInfo("home/../../etc/passwd")]))
        link = zipfile.ZipInfo("home/.gitconfig")
        link.external_attr = (0o120777 << 16)
        with self.assertRaises(ValueError):
            MODULE.inspect_workstation_bundle(self._bundle([link]))


class GitConfigRendering(unittest.TestCase):  # S-3
    def test_identity_file_cannot_inject_sections(self):
        with self.assertRaises(ValueError):
            MODULE.render_git_identity_file("Eve\n[core]\n\tsshCommand = touch /tmp/pwned", "e@example.com")

    def test_identity_values_are_quoted_and_escaped(self):
        rendered = MODULE.render_git_identity_file('A "quoted" \\ name', "a@example.com")
        self.assertIn('name = "A \\"quoted\\" \\\\ name"', rendered)

    def test_ssh_block_rejects_unsafe_hosts(self):
        profile = {"name": "w", "auth": "ssh", "host_alias": "gh-w", "host": "github.com\n  ProxyCommand x",
                   "key_path": "/k"}
        with self.assertRaises(ValueError):
            MODULE.render_ssh_alias_block([profile])

    def test_ssh_block_renders_valid_profiles(self):
        block = MODULE.render_ssh_alias_block([
            {"name": "w", "auth": "ssh", "host_alias": "github-work", "host": "github.com", "key_path": "/home/u/.ssh/id"},
            {"name": "h", "auth": "https", "host_alias": "", "host": "github.com", "key_path": ""},
        ])
        self.assertIn("Host github-work\n    HostName github.com", block)
        self.assertIn("    IdentitiesOnly yes", block)
        self.assertIn("    IdentityFile /home/u/.ssh/id", block)
        self.assertEqual(block.count("Host "), 1)

    def test_git_include_block_round_trips_through_git(self):
        import shutil, subprocess
        if not shutil.which("git"):
            self.skipTest("git not installed")
        with tempfile.TemporaryDirectory() as d:
            include = Path(d) / "id.gitconfig"
            include.write_text(MODULE.render_git_identity_file('Dev "Q" Name', "dev@example.com"))
            cfg = Path(d) / "gitconfig"
            cfg.write_text(MODULE.render_git_include_block([(Path(d) / "ws", include)]))
            repo = Path(d) / "ws" / "repo"
            repo.mkdir(parents=True)
            env = {**os.environ, "GIT_CONFIG_GLOBAL": str(cfg), "GIT_CONFIG_NOSYSTEM": "1", "HOME": d}
            subprocess.run(["git", "init", "-q", str(repo)], check=True, env=env)
            name = subprocess.run(["git", "-C", str(repo), "config", "user.name"], capture_output=True, text=True, env=env)
            self.assertEqual(name.stdout.strip(), 'Dev "Q" Name')

    def test_profile_validation(self):
        good = {"name": "Work", "git_name": "Dev", "email": "d@example.com", "host": "github.com",
                "username": "dev-1", "auth": "SSH"}
        self.assertEqual(MODULE.validate_git_profile(good)["auth"], "ssh")
        for key, value in (("email", "nope"), ("host", "git hub"), ("auth", "ftp"), ("git_name", "a\nb")):
            with self.assertRaises(ValueError):
                MODULE.validate_git_profile({**good, key: value})

    def test_alias_generation_avoids_collisions(self):
        self.assertEqual(MODULE.make_ssh_alias("github.com", "Work", {"github-work"}), "github-work-2")


if __name__ == "__main__":
    unittest.main()
