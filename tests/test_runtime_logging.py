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

    def test_startup_banner_reports_point_edit_selected_backend(self):
        import contextlib
        import io
        from blackchpok_ide import point_edit, swarm_mesh

        for backend, expected in (
            ("python", "Point Edit: Python | Rust: inactive"),
            ("rust", "Point Edit: Rust (active)"),
            ("unknown", "Point Edit: unknown | Rust: unconfirmed"),
        ):
            with self.subTest(backend=backend):
                output = io.StringIO()
                with patch.object(point_edit, "runtime_backend", return_value=backend,
                                  create=True) as report, \
                     patch.object(swarm_mesh, "verify_swarm_eligibility"), \
                     contextlib.redirect_stdout(output):
                    cli_logger.print_startup_banner()
                report.assert_called_once_with()
                self.assertIn(expected, output.getvalue())
                if backend != "rust":
                    self.assertNotIn("Rust (active)", output.getvalue())

    def test_point_edit_status_does_not_claim_rust_without_adapter(self):
        from blackchpok_ide import point_edit
        with patch.object(point_edit, "runtime_backend", None, create=True):
            self.assertEqual(cli_logger._point_edit_runtime_status(),
                             "Point Edit: Python | Rust: inactive")
        with patch.object(point_edit, "runtime_backend", create=True,
                          side_effect=RuntimeError("load failed")):
            self.assertEqual(cli_logger._point_edit_runtime_status(),
                             "Point Edit: unknown | Rust: unconfirmed")

    def test_console_and_file_have_redaction_filters(self):
        cli_logger.setup_clean_terminal_logging()
        config.setup_logging()
        for h in self.app.handlers:
            self.assertTrue(any(isinstance(f, config._RedactSecrets)
                                for f in h.filters))

    def test_console_preserves_unicode_and_actual_warning(self):
        formatter = cli_logger.CleanCliFormatter(use_color=False)
        message = "NEUROMESH: помилка завантаження, GPU GGUF unavailable"
        record = logging.LogRecord("blackchpok.agent", logging.WARNING, "", 0, message, (), None)
        rendered = formatter.format(record)
        self.assertIn(message, rendered)
        self.assertIn("WARN", rendered)
        self.assertNotIn("Model loaded", rendered)

    def test_console_controls_and_bounded_deduplication(self):
        import io
        stream = io.StringIO()
        handler = cli_logger.DeduplicatingStreamHandler(stream, cooldown_sec=60)
        handler._recent_limit = 3
        handler.setFormatter(cli_logger.CleanCliFormatter(use_color=False))
        def emit(message, level=logging.INFO):
            handler.handle(logging.LogRecord("fixture", level, "", 0, message, (), None))
        emit("перевірка\x1b[2J")
        emit("перевірка\x1b[2J")
        self.assertEqual(stream.getvalue().count("перевірка"), 1)
        self.assertNotIn("\x1b", stream.getvalue())
        for i in range(10):
            emit(str(i))
        self.assertEqual(len(handler._recent), 3)
        emit("failure", logging.ERROR)
        emit("failure", logging.ERROR)
        self.assertEqual(stream.getvalue().count("failure"), 2)

    def test_startup_point_edit_smoke_reports_actual_backend(self):
        from blackchpok_ide import point_edit, self_diagnostics
        with patch.object(point_edit, "runtime_backend", return_value="python"):
            status, errors = self_diagnostics.point_edit_smoke()
        self.assertIn("Point Edit [Python]: PASS 6/6", status)
        self.assertEqual(errors, [])
        with patch.object(point_edit, "runtime_backend", return_value="rust"), \
             patch.object(point_edit, "line_span", return_value=(9, 10)):
            status, errors = self_diagnostics.point_edit_smoke()
        self.assertIn("Point Edit [Rust]: FAIL 5/6", status)
        self.assertEqual(errors, ["[POINT EDIT] line_span failed."])
        with patch.object(point_edit, "runtime_backend", return_value="unknown"):
            status, errors = self_diagnostics.point_edit_smoke()
        self.assertIn("NOT CHECKED", status)
        self.assertTrue(errors)

    def test_point_edit_benchmark_skips_inactive_rust(self):
        from blackchpok_ide import bench, point_edit
        with patch.object(point_edit, "runtime_backend", return_value="python"), \
             patch.object(bench, "point_edit_benchmark") as measure:
            lines, raw = bench.active_point_edit_benchmark()
        measure.assert_not_called()
        self.assertIn("NOT RUN", lines[0])
        self.assertIsNone(raw)

    def test_point_edit_benchmark_compares_without_switching(self):
        from blackchpok_ide import bench, point_edit
        from copy import deepcopy
        row = {"case": "append", "input_bytes": 100, "input_sha256": "a",
               "output_sha256": "b", "wall_p50_ns": 2000, "wall_p95_ns": 4000,
               "cpu_p50_ns": 1500}
        left = {"results": [dict(row) for _ in range(8)]}
        right = deepcopy(left)
        for item in right["results"]:
            item["wall_p50_ns"] = 1000
        with patch.object(point_edit, "runtime_backend", return_value="rust"), \
             patch.object(bench, "point_edit_benchmark", side_effect=[left, right]) as measure:
            lines, raw = bench.active_point_edit_benchmark()
        self.assertIn("2.00x", lines[1])
        self.assertEqual(len(lines), 10)
        self.assertIs(raw["rust"], right)
        self.assertIs(measure.call_args_list[1].args[0], point_edit)
        self.assertIs(measure.call_args_list[0].args[0].append_text, point_edit._python_append_text)
        self.assertFalse(measure.call_args_list[0].kwargs["trace_allocations"])
        right["results"][0]["output_sha256"] = "different"
        with patch.object(point_edit, "runtime_backend", return_value="rust"), \
             patch.object(bench, "point_edit_benchmark", side_effect=[left, right]):
            with self.assertRaisesRegex(AssertionError, "output mismatch"):
                bench.active_point_edit_benchmark()

    def test_hybrid_benchmark_labels_python_routes_honestly(self):
        from blackchpok_ide import bench, point_edit
        row = {"input_bytes": 100, "input_sha256": "a", "output_sha256": "b",
               "wall_p50_ns": 1000, "wall_p95_ns": 2000, "cpu_p50_ns": 500}
        cases = ("append", "line_edit_apply", "exact_edit_apply", "apply_256")
        sample = {"results": [dict(row, case=case) for case in cases * 2]}
        with patch.object(point_edit, "runtime_backend", return_value="rust"), \
             patch.object(point_edit, "native_policy", return_value="hybrid"), \
             patch.object(bench, "point_edit_benchmark", side_effect=[sample, sample]):
            self.assertIn("Hybrid (PyO3 + Python)", cli_logger._point_edit_runtime_status())
            lines, raw = bench.active_point_edit_benchmark()
        self.assertIn("active Hybrid", lines[0])
        self.assertIn("route=Python", lines[1])
        self.assertIn("route=PyO3 + Python", lines[2])
        self.assertEqual(raw["active_policy"], "hybrid")
        self.assertEqual(raw["routes"]["apply_256"], "Python")

    def test_terminal_displays_current_startup_summary_once(self):
        from types import SimpleNamespace
        from unittest.mock import Mock
        from blackchpok_ide import self_diagnostics
        from blackchpok_ide.terminal import TerminalPanel
        panel = SimpleNamespace(_shown_startup_summary=(), write_text=Mock())
        with patch.object(self_diagnostics, "latest_startup_summary", return_value=()):
            TerminalPanel._show_startup_summary(panel)
        panel.write_text.assert_not_called()
        summary = ("Point Edit [Rust]: PASS 6/6 (0.10 ms; startup smoke only)",
                   "Startup diagnostics: 0 error(s); full suite NOT RUN")
        with patch.object(self_diagnostics, "latest_startup_summary", return_value=summary):
            TerminalPanel._show_startup_summary(panel)
            TerminalPanel._show_startup_summary(panel)
        self.assertEqual(panel.write_text.call_count, 3)
        panel.write_text.assert_any_call(summary[0], "info")
        panel.write_text.assert_any_call(summary[1], "info")

    def test_diagnostics_cancellation_prevents_late_publication(self):
        import threading
        from blackchpok_ide import self_diagnostics
        started, release = threading.Event(), threading.Event()
        report = self.folder / "diagnostic_report.log"
        report.write_text("existing", encoding="utf-8")
        def delayed(path, *, publish):
            started.set()
            if release.wait(5):
                publish(lambda: path.write_text("late", encoding="utf-8"))
        with patch.object(self_diagnostics, "run_startup_diagnostics", side_effect=delayed):
            worker = self_diagnostics.start_background_diagnostics(report)
            try:
                self.assertTrue(started.wait(5))
                worker.cancel_publication()
            finally:
                release.set()
                worker.join(5)
            self.assertFalse(worker.is_alive())
        self.assertEqual(report.read_text(encoding="utf-8"), "existing")


if __name__ == "__main__":
    unittest.main()
