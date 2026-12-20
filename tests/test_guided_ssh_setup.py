import ast
import unittest
from pathlib import Path


class GuidedSSHSetupTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        source = Path(__file__).resolve().parents[1] / "linux_work_setup.py"
        tree = ast.parse(source.read_text(encoding="utf-8"))
        app = next(node for node in tree.body if isinstance(node, ast.ClassDef) and node.name == "App")
        cls.methods = {
            node.name: ast.unparse(node)
            for node in app.body
            if isinstance(node, (ast.FunctionDef, ast.AsyncFunctionDef))
        }

    def test_git_profiles_expose_guided_setup_action(self):
        self.assertIn("Set up SSH", self.methods["_git_ui"])
        self.assertIn("self.setup_ssh", self.methods["_git_ui"])

    def test_wizard_supports_public_key_registration_and_agent(self):
        wizard = self.methods["setup_ssh"]
        self.assertIn("clipboard_append", wizard)
        self.assertIn("ssh-add", wizard)
        self.assertIn("SSH_AUTH_SOCK", wizard)
        self.assertIn("webbrowser.open", wizard)

    def test_wizard_applies_managed_aliases_and_tests_authentication(self):
        wizard = self.methods["setup_ssh"]
        self.assertIn("SafeConfigEditor.replace_block", wizard)
        self.assertTrue("self.cfg.data['git_profiles']" in wizard or 'self.cfg.data["git_profiles"]' in wizard)
        # Alias rendering is shared with "Apply assigned profiles"; its output is verified
        # behaviourally in test_workstation_migration.GitConfigRendering.
        self.assertIn("render_ssh_alias_block", wizard)
        self.assertIn("ConnectTimeout", wizard)
        self.assertIn("successfully authenticated", wizard.lower())

    def test_wizard_does_not_overwrite_existing_key(self):
        wizard = self.methods["setup_ssh"]
        self.assertIn("if key.exists()", wizard)
        self.assertIn("Existing key preserved", wizard)

    def test_wizard_never_reads_or_displays_private_key_contents(self):
        wizard = self.methods["setup_ssh"]
        self.assertIn('str(key)', wizard)
        self.assertIn('pub.read_text', wizard)
        self.assertNotIn('key.read_text', wizard)


if __name__ == "__main__":
    unittest.main()
