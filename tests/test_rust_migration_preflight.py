"""Migration preflight is static and conservative; never executes inputs."""
import unittest

from tools.rust_migration_preflight import inspect_source


class MigrationPreflightTests(unittest.TestCase):
    def test_typed_dependency_closure(self):
        raw = b"def helper(x: int) -> int:\n    return x + 1\n\ndef entry(x: int) -> int:\n    return helper(x)\n"
        result = inspect_source(raw, ["entry"], emit_source=True)
        self.assertEqual(result["status"], "candidate_source_ready")
        self.assertEqual([item["name"] for item in result["functions"]], ["helper", "entry"])
        self.assertIn("def helper", result["candidate_source"])
        self.assertFalse(result["accepted"])
        self.assertEqual(len(result["source_sha256"]), 64)

    def test_reject_external_and_dynamic_behavior(self):
        raw = b"import os\n\ndef f(x: str) -> str:\n    return os.getenv(x)\n"
        result = inspect_source(raw, ["f"], emit_source=True)
        self.assertEqual(result["status"], "manual_review")
        self.assertTrue(any("attribute" in item for item in result["blockers"]))
        self.assertNotIn("candidate_source", result)

    def test_no_execution_and_untyped_rejected(self):
        raw = b"raise RuntimeError('never executed')\n\ndef f(x):\n    return x\n"
        result = inspect_source(raw, ["f"])
        self.assertEqual(result["status"], "manual_review")
        self.assertFalse(result["accepted"])

    def test_shadowed_function_and_builtin(self):
        raw = b"len = 7\n\ndef f(x: int) -> int:\n    return len(x)\n"
        self.assertTrue(any("shadowed builtin" in item
                            for item in inspect_source(raw, ["f"])["blockers"]))
        raw = b"def f(x: int) -> int:\n    return x\nf = 3\n"
        self.assertEqual(inspect_source(raw, ["f"])["status"], "manual_review")

    def test_missing_or_recursive_function(self):
        self.assertEqual(inspect_source(b"pass", ["missing"])["status"], "manual_review")
        raw = b"def f(x: int) -> int:\n    return f(x)\n"
        self.assertEqual(len(inspect_source(raw, ["f"])["functions"]), 1)

    def test_bounded_input(self):
        with self.assertRaises(ValueError):
            inspect_source(b"x" * (1024 * 1024 + 1), ["f"])


if __name__ == "__main__":
    unittest.main()
