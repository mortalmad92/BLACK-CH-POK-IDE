import unittest
from unittest.mock import patch

from tools import rust_migration_nightly as nightly


class NightlyMigrationTests(unittest.TestCase):
    def test_discovery_does_not_import_or_execute_source(self):
        raw = b"raise RuntimeError('never execute')\n\ndef arithmetic(x: int) -> int:\n    # a deliberately long enough source fragment for the discovery filter to retain it\n    return x + 1\n\ndef bad(x: str) -> str:\n    return open(x).read() # forbidden filesystem access even in a candidate\n"
        with patch.object(nightly, "MODULES", ("fixture.py",)):
            tasks = nightly.discover(lambda _: raw)
        self.assertEqual([x[2] for x in tasks], ["arithmetic"])

    def test_duplicate_functions_are_not_candidates(self):
        raw = b"def twice(x: int) -> int:\n    # a deliberately long enough source fragment for the discovery filter to retain it\n    return x + 1\n\ndef twice(x: int) -> int:\n    # another deliberately long enough source fragment for the discovery filter to retain it\n    return x + 2\n"
        with patch.object(nightly, "MODULES", ("fixture.py",)):
            self.assertEqual(nightly.discover(lambda _: raw), [])
