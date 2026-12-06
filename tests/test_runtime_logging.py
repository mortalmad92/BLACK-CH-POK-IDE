"""Persistent file diagnostics must coexist with clean console logging."""
import logging
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

from blackchpok_ide import cli_logger, config


class RuntimeLoggingTests(unittest.TestCase):
    def setUp(self):
        self.root = logging.getLogger()
        self.app = logging.getLogger("blackchpok")
        self.saved = [(lg, list(lg.handlers), lg.level, lg.propagate)
                      for lg in (self.root, self.app)]
        for lg, handlers, _, _ in self.saved:
            for h in handlers:
                lg.removeHandler(h)
        self.addCleanup(self.restore_logging)
        tmp = tempfile.TemporaryDirectory()
        # Close new file handles before removing the directory (Windows).
        self.addCleanup(tmp.cleanup)
        self.addCleanup(self.close_test_handlers)
        self.folder = Path(tmp.name)
        p = patch.object(config, "app_data_dir", return_value=self.folder)
        p.start()
        self.addCleanup(p.stop)

    def close_test_handlers(self):
        handlers = set()
        for lg in (self.root, self.app):
            for h in list(lg.handlers):
                lg.removeHandler(h)
                handlers.add(h)
        for h in handlers:
            h.close()

    def restore_logging(self):
        for lg, handlers, level, propagate in self.saved:
            lg.setLevel(level)
            lg.propagate = propagate
            for h in handlers:
                lg.addHandler(h)

    def file_handlers(self):
        return [h for h in self.app.handlers if isinstance(h, logging.FileHandler)]

    def test_console_first_still_creates_file(self):
        cli_logger.setup_clean_terminal_logging()
        path = config.setup_logging()
        logging.getLogger("blackchpok.agent").warning("diagnostic marker")
        self.assertIn("diagnostic marker", path.read_text(encoding="utf-8"))
        self.assertEqual(len(self.file_handlers()), 1)

    def test_console_reconfigure_preserves_file(self):
        path = config.setup_logging()
        before = self.file_handlers()[0]
        cli_logger.setup_clean_terminal_logging()
        cli_logger.setup_clean_terminal_logging()
        config.setup_logging()
        self.assertEqual(self.file_handlers(), [before])
        logging.getLogger("blackchpok.agent").error("runtime marker")
        self.assertEqual(path.read_text(encoding="utf-8").count("runtime marker"), 1)
        console = [h for h in self.app.handlers
                   if isinstance(h, logging.StreamHandler)
                   and not isinstance(h, logging.FileHandler)]
        self.assertEqual(len(console), 1)

    def test_startup_banner_never_constructs_live_chain(self):
        import contextlib
        import io
        from blackchpok_ide import swarm_mesh
        output = io.StringIO()
        with patch.object(swarm_mesh.BlackChpokChain, "__init__",
                          side_effect=AssertionError("wallet constructor")) as constructor, \
             patch.object(swarm_mesh, "verify_swarm_eligibility"), \
             contextlib.redirect_stdout(output):
            cli_logger.print_startup_banner(chain_height=7)
        constructor.assert_not_called()
        self.assertIn("Chain Height: #7", output.getvalue())

    def test_console_and_file_have_redaction_filters(self):
        cli_logger.setup_clean_terminal_logging()
        config.setup_logging()
        for h in self.app.handlers:
            self.assertTrue(any(isinstance(f, config._RedactSecrets)
                                for f in h.filters))


if __name__ == "__main__":
    unittest.main()
