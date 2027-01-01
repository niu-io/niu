"""Guard operator documentation against routes and paths that do not exist."""
import ast
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]


class OperatorDocumentationTest(unittest.TestCase):
    def test_readme_first_request_uses_atomic_onboarding(self):
        readme = (ROOT / "README.md").read_text()
        script = "scripts/first-request.py"
        self.assertIn(f"]({script})", readme)
        self.assertIn(f"python3 {script} --model", readme)
        source = (ROOT / script).read_text()
        routes = (ROOT / "apps/gateway/src/web/routes.rs").read_text()
        for route in ("/api/v1/admin/customers", "/api/v1/workspaces/{workspace}/keys"):
            self.assertIn(f'"{route}"', routes)
        self.assertIn("/api/v1/workspaces/{customer['workspace_id']}/keys", source)
        onboard, = [
            node for node in ast.walk(ast.parse(source))
            if isinstance(node, ast.Call) and isinstance(node.func, ast.Name)
            and node.func.id == "call" and node.args and isinstance(node.args[0], ast.Constant)
            and node.args[0].value == "/api/v1/admin/customers"
        ]
        body = ast.literal_eval(onboard.args[2])
        self.assertIs(body["create_default_workspace"], True)
        self.assertEqual(body["trial_credit_nanos"], "1000000000")
        self.assertNotIn("currency", body)
        self.assertEqual(ast.literal_eval(onboard.args[3]), "customer")
        self.assertNotIn("/grants", source)

    def test_no_legacy_or_duplicate_grant_for_first_request(self):
        readme = (ROOT / "README.md").read_text()
        self.assertNotIn("/balance/grants", readme)
        # The walkthrough already funds its workspace. A separate grant would
        # double-fund it, even with an idempotency key on each transaction.
        walkthrough = readme.split("### 2. Fund a customer", 1)[1].split("\n### ", 1)[0]
        self.assertNotIn("/billing/accounts/", walkthrough)

    def test_ci_scope_document_uses_registered_health_paths(self):
        scope = (ROOT / "docs/reference/ci-verification-scope.md").read_text()
        self.assertNotIn("/health/ready", scope)
        self.assertNotIn("/health/live", scope)
        self.assertIn("/readyz", scope)
        self.assertIn("/healthz", scope)


if __name__ == "__main__":
    unittest.main()
