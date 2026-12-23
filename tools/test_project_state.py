"""Offline contracts for the project handoff validator; no product imports.

Run from the repository root: python tools/test_project_state.py
Acceptance records below are synthetic fixtures, never project evidence.
"""
from contextlib import redirect_stderr, redirect_stdout
from copy import deepcopy
from datetime import datetime, timezone
import io
import json
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

import project_state as state_tool


class ProjectStateTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.roadmap_text = (state_tool.ROOT / state_tool.ROADMAP_PATH).read_text(encoding="utf-8")
        cls.roadmap = state_tool.read_roadmap(state_tool.ROOT / state_tool.ROADMAP_PATH)

    def fixture(self):
        source, integrated, tree = "a" * 40, "b" * 40, "c" * 40
        observed = "2026-12-09T10:00:00+00:00"
        scopes = list(state_tool.REQUIREMENTS + state_tool.STAGES + state_tool.GATES) + ["PROJECT", "FIXTURE"]
        proof = {"id": "acceptance", "kind": "acceptance", "subject_sha": source,
                 "subject_tree_sha": tree, "url": "https://github.com/example/fixture/issues/1",
                 "outcome": "passed", "full_scope": True, "scope": scopes,
                 "platforms": ["synthetic"], "environment": "Synthetic validator fixture only",
                 "observed_at": observed, "skips": 0, "summary": "Synthetic full-scope proof",
                 "checks": [{"name": "fixture", "platform": "synthetic", "tests": 1, "skips": 0}]}
        integration = {**deepcopy(proof), "id": "integration", "kind": "integration",
                       "subject_sha": integrated, "outcome": "recorded", "full_scope": False}
        return {
            "schema_version": 1, "scope_version": 1, "updated_at": observed,
            "last_code_sha": integrated, "source_code_sha": source, "integrated_code_sha": integrated,
            "code_provenance": {"source_sha": source, "integrated_sha": integrated,
                                "source_tree_sha": tree, "integrated_tree_sha": tree,
                                "evidence_ids": ["integration"]},
            "work_branch": "fixture/work", "canonical_branch": "fixture/integration",
            "pull_request": {"number": 1, "url": "https://github.com/example/fixture/pull/1",
                             "state": "merged", "head": "fixture/work", "base": "fixture/integration"},
            "evidence": [integration, proof],
            "requirements": [{"id": identifier, "implementation": "partial", "verification": "partial",
                              "integration": "merged", "acceptance": "open", "evidence_ids": []}
                             for identifier in state_tool.REQUIREMENTS],
            "stages": [{"id": identifier, "status": "open", "evidence_ids": []} for identifier in state_tool.STAGES],
            "gates": [{"id": identifier, "status": "open", "evidence_ids": []} for identifier in state_tool.GATES],
            "work_items": [{"id": "FIXTURE", "status": "in_progress", "title": "Synthetic task",
                            "scope": ["S1"], "next_action": "Complete fixture", "blocker": "", "evidence_ids": []}],
            "active_work_item": "FIXTURE", "partial_work": [], "rust_puzzles": [],
            "coordination": {"expected_ref": integrated, "force_push_allowed": False, "claim": None},
            "release_acceptance": {"status": "open"},
            "production_authorization": {"status": "not_granted", "note": "Separate owner authorization required"},
            "ci_snapshot": {"subject_sha": source, "observed_at": observed, "successful_jobs": 1,
                            "failed_jobs": 0, "cancelled_jobs": 0, "pending_jobs": 0,
                            "evidence_ids": ["acceptance"], "note": "Synthetic fixture, not actual CI"},
        }

    def accept(self, state, identifier):
        if identifier == "PROJECT":
            row, scope = state["release_acceptance"], "full_project"
            row["status"] = "accepted"
        else:
            rows, scope = (state["requirements"], "full_requirement") if identifier in state_tool.REQUIREMENTS else (
                (state["stages"], "full_stage") if identifier in state_tool.STAGES else (state["gates"], "full_gate"))
            row = next(item for item in rows if item["id"] == identifier)
            if scope == "full_requirement":
                row.update(implementation="complete", verification="passed", integration="merged", acceptance="accepted")
            else:
                row["status"] = "accepted"
        row["evidence_ids"] = ["acceptance"]
        row["decision"] = {"scope": scope, "full_scope": True, "scope_version": state["scope_version"],
                           "scope_digest": self.roadmap.scope_digest, "candidate_sha": state["last_code_sha"],
                           "reviewed_by": "synthetic reviewer", "reviewed_at": state["updated_at"],
                           "criteria_ref": "docs/MASTER_ROADMAP.md", "evidence_ids": ["acceptance"]}
        return row

    def complete(self):
        state = self.fixture()
        for identifier in state_tool.REQUIREMENTS + state_tool.STAGES + state_tool.GATES + ("PROJECT",):
            self.accept(state, identifier)
        state["work_items"][0].update(status="done", evidence_ids=["acceptance"])
        state["active_work_item"] = None
        return state

    def write_checkpoint(self, root, state=None):
        state = self.fixture() if state is None else state
        (root / "docs").mkdir(parents=True, exist_ok=True)
        (root / state_tool.ROADMAP_PATH).write_text(self.roadmap_text, encoding="utf-8")
        (root / state_tool.STATE_PATH).write_text(json.dumps(state, ensure_ascii=False, indent=2), encoding="utf-8")
        (root / state_tool.STATUS_PATH).write_text(state_tool.render(state, self.roadmap), encoding="utf-8")

    def test_inventory_and_separate_progress_without_mutation(self):
        self.assertEqual((len(self.roadmap.requirements), len(self.roadmap.stages), len(self.roadmap.gates)), (47, 8, 5))
        state = self.fixture()
        original = deepcopy(state)
        state_tool.validate(state, self.roadmap)
        rendered = state_tool.render(state, self.roadmap)
        detailed = state_tool.render(state, self.roadmap, detailed=True)
        self.assertIn("| Evidence | Subject SHA |", detailed)
        self.assertNotIn("| Evidence | Subject SHA |", rendered)
        self.assertIn("--details", rendered)
        self.assertIn(state["work_items"][0]["next_action"], detailed)
        self.assertIn("0/47 (0.0%)", rendered)
        self.assertIn("не означає нуль реалізації", rendered)
        for identifier in state_tool.REQUIREMENTS:
            self.assertIn(f"| {identifier} | {self.roadmap.requirements[identifier]['estimate']} |", rendered)
        self.assertNotIn(self.roadmap.requirements["IDE-01"]["remaining"], rendered)
        self.assertIn("NEXT FIXTURE", state_tool.resume(state))
        self.assertEqual(state, original)

    def test_exact_coverage_duplicate_ids_and_schema(self):
        mutations = [lambda s: s["requirements"].pop(),
                     lambda s: s["requirements"].append(deepcopy(s["requirements"][0])),
                     lambda s: s["requirements"][0].update(id="IDE-99"),
                     lambda s: s["stages"].pop(), lambda s: s["gates"].pop(),
                     lambda s: s.update(schema_version=2), lambda s: s.update(schema_version=True),
                     lambda s: s["requirements"][0].update(estimate="100%")]
        for index, mutate in enumerate(mutations):
            with self.subTest(case=index):
                state = self.fixture()
                mutate(state)
                with self.assertRaises(state_tool.StateError):
                    state_tool.validate(state, self.roadmap)

    def test_unknown_evidence_and_scope_rejected(self):
        for key in ("reference", "scope"):
            with self.subTest(key=key):
                state = self.fixture()
                if key == "reference":
                    state["requirements"][0]["evidence_ids"] = ["absent"]
                else:
                    state["evidence"][0]["scope"] = ["UNKNOWN-01"]
                with self.assertRaises(state_tool.StateError):
                    state_tool.validate(state, self.roadmap)

    def test_duplicate_json_keys_and_non_json_numbers_rejected(self):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "state.json"
            for raw in ('{"schema_version":1,"schema_version":2}', '{"value":NaN}'):
                path.write_text(raw, encoding="utf-8")
                with self.assertRaises(state_tool.StateError):
                    state_tool.load_state(path)

    def test_acceptance_requires_full_pinned_scope_and_integration(self):
        state = self.fixture()
        row = self.accept(state, "IDE-01")
        state_tool.validate(state, self.roadmap)  # Source and merge SHA may differ with exact tree proof.
        mutations = [lambda s: s["requirements"][0].pop("decision"),
                     lambda s: s["requirements"][0].update(implementation="partial"),
                     lambda s: s["requirements"][0]["decision"].update(full_scope=False),
                     lambda s: s["requirements"][0]["decision"].update(scope_digest="0" * 64),
                     lambda s: s["requirements"][0]["decision"].update(candidate_sha="d" * 40),
                     lambda s: s["requirements"][0]["decision"].update(evidence_ids=[]),
                     lambda s: s["code_provenance"].update(source_tree_sha="d" * 40),
                     lambda s: s["code_provenance"].update(evidence_ids=["acceptance"])]
        self.assertEqual(row["decision"]["candidate_sha"], state["integrated_code_sha"])
        for index, mutate in enumerate(mutations):
            with self.subTest(case=index):
                invalid = deepcopy(state)
                mutate(invalid)
                with self.assertRaises(state_tool.StateError):
                    state_tool.validate(invalid, self.roadmap)

    def test_detailed_acceptance_checks_cannot_hide_skips_or_unknown_counts(self):
        for tests, skips in ((1, 1), (1, None), (None, 0), (0, 0)):
            with self.subTest(tests=tests, skips=skips):
                state = self.fixture()
                self.accept(state, "IDE-01")
                state["evidence"][1]["checks"][0].update(tests=tests, skips=skips)
                with self.assertRaisesRegex(state_tool.StateError, "detailed acceptance"):
                    state_tool.validate(state, self.roadmap)

    def test_current_failure_blocks_acceptance_until_explicit_current_pass(self):
        state = self.fixture()
        self.accept(state, "IDE-01")
        failure = {**deepcopy(state["evidence"][1]), "id": "current-failure", "kind": "ci",
                   "subject_sha": state["integrated_code_sha"], "outcome": "failed", "scope": ["IDE-01"]}
        state["evidence"].append(failure)
        with self.assertRaisesRegex(state_tool.StateError, "unresolved current failed"):
            state_tool.validate(state, self.roadmap)
        failure["superseded_by"] = "acceptance"
        state_tool.validate(state, self.roadmap)
        failure["observed_at"] = "2026-12-09T11:00:00+00:00"
        with self.assertRaisesRegex(state_tool.StateError, "unresolved current failed"):
            state_tool.validate(state, self.roadmap)
        failure["superseded_by"] = "missing"
        with self.assertRaisesRegex(state_tool.StateError, "superseded_by"):
            state_tool.validate(state, self.roadmap)

    def test_scope_digest_changes_only_inside_normative_boundary(self):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "roadmap.md"
            path.write_text("Operational checkpoint\n" + self.roadmap_text + "\nHistorical update\n", encoding="utf-8")
            self.assertEqual(state_tool.read_roadmap(path).scope_digest, self.roadmap.scope_digest)
            path.write_text(self.roadmap_text.replace("## 2.", "New mandatory criterion.\n\n## 2.", 1), encoding="utf-8")
            changed = state_tool.read_roadmap(path)
            self.assertNotEqual(changed.scope_digest, self.roadmap.scope_digest)
            state = self.fixture()
            self.accept(state, "IDE-01")
            with self.assertRaisesRegex(state_tool.StateError, "scope digest"):
                state_tool.validate(state, changed)

    def test_complete_release_has_no_invented_next_task_or_production_permission(self):
        state = self.complete()
        state_tool.validate(state, self.roadmap)
        self.assertIn("47/47 (100.0%)", state_tool.render(state, self.roadmap))
        handoff = state_tool.resume(state)
        self.assertIn("NEXT: none", handoff)
        self.assertIn("production authorization: not_granted", handoff)
        for key in ("requirements", "stages", "gates"):
            with self.subTest(incomplete=key):
                invalid = deepcopy(state)
                invalid[key][0]["acceptance" if key == "requirements" else "status"] = "open"
                with self.assertRaisesRegex(state_tool.StateError, "all 47 requirements"):
                    state_tool.validate(invalid, self.roadmap)
        state["ci_snapshot"]["failed_jobs"] = 1
        with self.assertRaisesRegex(state_tool.StateError, "CI catalog"):
            state_tool.validate(state, self.roadmap)
        state = self.fixture()
        state["active_work_item"] = None
        with self.assertRaisesRegex(state_tool.StateError, "concrete next task"):
            state_tool.validate(state, self.roadmap)

    def test_public_release_requires_full_acceptance_and_separate_owner_decision(self):
        with self.assertRaisesRegex(state_tool.StateError, "100%"):
            state_tool.require_public_release(self.fixture(), self.roadmap)
        with self.assertRaisesRegex(state_tool.StateError, "owner production authorization"):
            state_tool.require_public_release(self.complete(), self.roadmap)

    def public_release_fixture(self):
        state = self.complete()
        candidate = state["last_code_sha"]
        state["production_authorization"] = {
            "status": "granted", "note": "Synthetic owner decision",
            "authorized_by": "synthetic owner",
            "decision_url": "https://github.com/example/fixture/issues/2",
            "authorized_at": state["updated_at"],
        }
        evidence = {**deepcopy(state["evidence"][1]), "id": "release-ci",
                    "kind": "ci", "subject_sha": candidate, "scope": ["QA-01"]}
        state["evidence"].append(evidence)
        state["ci_snapshot"].update(subject_sha=candidate, evidence_ids=["release-ci"])
        return state

    def test_public_release_requires_exact_successful_ci_and_no_partial_work(self):
        state = self.public_release_fixture()
        self.assertEqual(state_tool.require_public_release(state, self.roadmap), state["last_code_sha"])
        mutations = (
            lambda s: s["ci_snapshot"].update(subject_sha=s["source_code_sha"]),
            lambda s: s["ci_snapshot"].update(successful_jobs=0),
            lambda s: s["ci_snapshot"].update(evidence_ids=["acceptance"]),
            lambda s: s["ci_snapshot"].update(pending_jobs=1),
            lambda s: s["partial_work"].append({
                "work_item": "FIXTURE", "state": "published_partial",
                "paths": ["fixture.py"], "note": "unfinished"}),
            lambda s: s["work_items"][0].update(status="review"),
        )
        for mutate in mutations:
            with self.subTest(mutate=mutate):
                invalid = deepcopy(state)
                mutate(invalid)
                with self.assertRaises(state_tool.StateError):
                    state_tool.require_public_release(invalid, self.roadmap)

    def test_public_release_cli_is_fail_closed_and_read_only(self):
        with tempfile.TemporaryDirectory() as directory, patch.object(state_tool, "ROOT", Path(directory)):
            root = Path(directory)
            self.write_checkpoint(root)
            before = {p.name: p.read_bytes() for p in (root / "docs").iterdir()}
            with redirect_stdout(io.StringIO()), redirect_stderr(io.StringIO()):
                self.assertEqual(state_tool.main(["--check-public-release"]), 1)
            self.assertEqual(before, {p.name: p.read_bytes() for p in (root / "docs").iterdir()})
            state = self.public_release_fixture()
            self.write_checkpoint(root, state)
            with redirect_stdout(io.StringIO()) as output:
                self.assertEqual(state_tool.main(["--check-public-release"]), 0)
            self.assertEqual(output.getvalue().strip(), state["last_code_sha"])

    def test_claim_is_expiring_advisory_and_force_push_stays_forbidden(self):
        state = self.fixture()
        state["coordination"]["claim"] = {"owner": "fixture-agent", "work_item": "FIXTURE",
            "expected_ref": state["last_code_sha"], "claimed_at": "2026-12-09T10:00:00Z",
            "expires_at": "2026-12-09T11:00:00Z"}
        state_tool.validate(state, self.roadmap)
        original = deepcopy(state)
        self.assertIn("expired; inspect", state_tool.resume(state, datetime(2026, 12, 9, 12, tzinfo=timezone.utc)))
        self.assertEqual(state, original)
        state["coordination"]["force_push_allowed"] = True
        with self.assertRaisesRegex(state_tool.StateError, "force pushes"):
            state_tool.validate(state, self.roadmap)
        state["coordination"]["force_push_allowed"] = False
        state["coordination"]["claim"]["expires_at"] = "2026-12-10T11:00:00Z"
        with self.assertRaisesRegex(state_tool.StateError, "four hours"):
            state_tool.validate(state, self.roadmap)

    def test_cli_check_resume_read_only_and_stale_render_rejected(self):
        with tempfile.TemporaryDirectory() as directory, patch.object(state_tool, "ROOT", Path(directory)):
            root = Path(directory)
            self.write_checkpoint(root)
            before = {path.name: path.read_bytes() for path in (root / "docs").iterdir()}
            with redirect_stdout(io.StringIO()), redirect_stderr(io.StringIO()):
                self.assertEqual(state_tool.main(["--check"]), 0)
                self.assertEqual(state_tool.main(["--resume"]), 0)
            self.assertEqual(before, {path.name: path.read_bytes() for path in (root / "docs").iterdir()})
            (root / state_tool.STATUS_PATH).write_text("stale dashboard", encoding="utf-8")
            with self.assertRaisesRegex(state_tool.StateError, "stale"):
                state_tool.check(root)
            with redirect_stdout(io.StringIO()):
                self.assertEqual(state_tool.main(["--render"]), 0)
            state_tool.check(root)
            self.assertEqual(before, {path.name: path.read_bytes() for path in (root / "docs").iterdir()})

    def test_exact_record_lookup_is_bounded_and_read_only(self):
        with tempfile.TemporaryDirectory() as directory, patch.object(state_tool, "ROOT", Path(directory)):
            root = Path(directory)
            fixture = self.fixture()
            self.write_checkpoint(root, fixture)
            before = {path.name: path.read_bytes() for path in (root / "docs").iterdir()}
            for collection, identifier in (("work_items", "FIXTURE"),
                                           ("evidence", "acceptance"),
                                           ("requirements", "IDE-01"),
                                           ("stages", "S1"), ("gates", "P0")):
                output = io.StringIO()
                with redirect_stdout(output):
                    self.assertEqual(state_tool.main(["--record", collection, identifier]), 0)
                selected = json.loads(output.getvalue())
                self.assertEqual(selected["record"],
                                 next(row for row in fixture[collection] if row["id"] == identifier))
                self.assertEqual(selected["code_sha"], fixture["last_code_sha"])
                if collection == "requirements":
                    self.assertEqual(selected["criteria"], self.roadmap.requirements[identifier])
                if collection == "work_items":
                    self.assertTrue(selected["active"])
                    self.assertEqual(selected["partial_work"], [])
                self.assertNotIn("evidence", selected)
            for collection, identifier in (("evidence", "missing"), ("unknown", "FIXTURE"),
                                           ("work_items", "../FIXTURE")):
                with redirect_stdout(io.StringIO()) as output, redirect_stderr(io.StringIO()):
                    self.assertEqual(state_tool.main(["--record", collection, identifier]), 1)
                self.assertEqual(output.getvalue(), "")
            self.assertEqual(before, {path.name: path.read_bytes() for path in (root / "docs").iterdir()})

    def test_scoped_work_context_excludes_unrelated_history(self):
        with tempfile.TemporaryDirectory() as directory, patch.object(state_tool, "ROOT", Path(directory)):
            root = Path(directory)
            fixture = self.fixture()
            fixture["work_items"][0]["scope"] = ["S1", "IDE-01", "P0", "FIXTURE"]
            self.write_checkpoint(root, fixture)
            before = {path.name: path.read_bytes() for path in (root / "docs").iterdir()}
            with redirect_stdout(io.StringIO()) as output:
                self.assertEqual(state_tool.main(["--work-context", "FIXTURE"]), 0)
            selected = json.loads(output.getvalue())
            self.assertEqual(selected["record"], fixture["work_items"][0])
            self.assertEqual(set(selected["criteria"]["requirements"]), {"IDE-01"})
            self.assertEqual(set(selected["criteria"]["stages"]), {"S1"})
            self.assertEqual(set(selected["criteria"]["gates"]), {"P0"})
            self.assertEqual(selected["unmapped_scope"], ["FIXTURE"])
            self.assertEqual(selected["scope_digest"], self.roadmap.scope_digest)
            self.assertNotIn("Synthetic full-scope proof", output.getvalue())
            self.assertEqual(before, {path.name: path.read_bytes() for path in (root / "docs").iterdir()})

    def test_document_context_exact_heading_and_fenced_code(self):
        with tempfile.TemporaryDirectory() as directory, patch.object(state_tool, "ROOT", Path(directory)):
            root = Path(directory)
            (root / "docs").mkdir()
            path = root / "docs/example.md"
            content = "# Заголовок\n\n## Same\nfirst\n~~~python\n# Not a heading\n~~~\n## Same\nsecond\n"
            path.write_bytes(content.encode("utf-8"))
            with redirect_stdout(io.StringIO()) as output:
                self.assertEqual(state_tool.main(["--sections", "docs/example.md"]), 0)
            index = json.loads(output.getvalue())
            self.assertEqual([row["heading"] for row in index["sections"]], ["Заголовок", "Same", "Same"])
            self.assertIn("Заголовок", output.getvalue())
            with redirect_stdout(io.StringIO()) as output:
                self.assertEqual(state_tool.main(["--section", "docs/example.md", "3"]), 0)
            selected = json.loads(output.getvalue())
            self.assertEqual(selected["content"], "## Same\nfirst\n~~~python\n# Not a heading\n~~~\n")
            self.assertEqual(selected["sha256"], index["sha256"])
            for document, selector in (("docs/example.md", "Same"), ("docs/example.md", "missing"),
                                       ("../secret.md", "1"), ("docs/../secret.md", "1"),
                                       ("docs/project_state.json", "1")):
                with redirect_stdout(io.StringIO()) as output, redirect_stderr(io.StringIO()):
                    self.assertEqual(state_tool.main(["--section", document, selector]), 1)
                self.assertEqual(output.getvalue(), "")
            self.assertEqual(path.read_bytes(), content.encode("utf-8"))

    def test_context_delta_is_exact_and_read_only(self):
        value = {"text": "Українська", "scope": ["IDE-01"]}
        initial = state_tool.context_delta(value, "initial")
        self.assertFalse(initial["unchanged"])
        self.assertEqual(initial["context"], value)
        self.assertEqual(initial["payload_bytes"], len(state_tool.context_json(value).encode("utf-8")))
        hit = state_tool.context_delta(value, initial["context_sha256"])
        self.assertTrue(hit["unchanged"])
        self.assertNotIn("context", hit)
        self.assertEqual(hit["omitted_payload_bytes"], initial["payload_bytes"])
        changed = state_tool.context_delta({**value, "scope": ["IDE-02"]}, initial["context_sha256"])
        self.assertFalse(changed["unchanged"])
        self.assertEqual(changed["omitted_payload_bytes"], 0)
        with self.assertRaises(state_tool.StateError):
            state_tool.context_delta(value, "invalid")

    def test_find_work_is_bounded_and_deterministic(self):
        fixture = self.fixture()
        fixture["work_items"][0]["next_action"] = "Complete Rust migration"
        for n in range(25):
            fixture["work_items"].append({
                **fixture["work_items"][0], "id": f"TASK-{n:02d}",
                "title": "Rust migration", "status": "todo"})
        result = state_tool.find_work(fixture, "RUST migration")
        self.assertEqual(result["total"], 26)
        self.assertEqual(len(result["results"]), 20)
        self.assertEqual(result["results"][0]["id"], "FIXTURE")
        self.assertNotIn("next_action", result["results"][0])
        self.assertNotIn("evidence_ids", result["results"][0])
        self.assertEqual(result, state_tool.find_work(fixture, "RUST migration"))
        self.assertEqual(state_tool.find_work(fixture, "unmatched")["total"], 0)
        for query in ("", " ", "x" * 241, " ".join(str(n) for n in range(13))):
            with self.assertRaises(state_tool.StateError):
                state_tool.find_work(fixture, query)

    def test_conditional_section_cli_rejects_stale_document(self):
        with tempfile.TemporaryDirectory() as directory, patch.object(state_tool, "ROOT", Path(directory)):
            root = Path(directory)
            (root / "docs").mkdir()
            path = root / "docs/example.md"
            path.write_text("# Example\nfirst\n", encoding="utf-8")
            command = ["--section", "docs/example.md", "1"]
            with redirect_stdout(io.StringIO()) as output:
                self.assertEqual(state_tool.main(command + ["--if-digest", "initial"]), 0)
            initial = json.loads(output.getvalue())
            digest = initial["context_sha256"]
            source = initial["context"]["sha256"]
            with redirect_stdout(io.StringIO()) as output:
                self.assertEqual(state_tool.main(command + ["--if-digest", digest,
                    "--expect-document-sha256", source]), 0)
            self.assertTrue(json.loads(output.getvalue())["unchanged"])
            path.write_text("# Example\nchanged\n", encoding="utf-8")
            with redirect_stdout(io.StringIO()) as output, redirect_stderr(io.StringIO()):
                self.assertEqual(state_tool.main(command + ["--expect-document-sha256", source]), 1)
                self.assertEqual(output.getvalue(), "")
            with redirect_stdout(io.StringIO()) as output:
                self.assertEqual(state_tool.main(command + ["--if-digest", digest]), 0)
            self.assertFalse(json.loads(output.getvalue())["unchanged"])
            for command in (["--check", "--if-digest", "initial"],
                            ["--sections", "docs/example.md", "--expect-document-sha256", source]):
                with redirect_stdout(io.StringIO()) as output, redirect_stderr(io.StringIO()):
                    self.assertEqual(state_tool.main(command), 1)
                    self.assertEqual(output.getvalue(), "")

    def test_migration_context_uses_existing_map_and_exact_local_blobs(self):
        import subprocess

        with tempfile.TemporaryDirectory() as directory, patch.object(state_tool, "ROOT", Path(directory)):
            root = Path(directory)

            def git(*args):
                return subprocess.check_output(["git", "-C", str(root), *args], stderr=subprocess.DEVNULL).decode().strip()

            git("init")
            git("config", "user.name", "Fixture")
            git("config", "user.email", "fixture@example.invalid")
            git("config", "core.autocrlf", "false")
            (root / "docs").mkdir()
            (root / "sample.py").write_bytes(b"def example():\n    return 1\n")
            git("add", "sample.py")
            git("commit", "-m", "source fixture")
            blob = git("rev-parse", "HEAD:sample.py")
            head = git("rev-parse", "HEAD")
            source = {"source_path": "sample.py", "source_blob": blob,
                      "primary_module": "M01", "secondary_modules": [],
                      "submodule": "M01.sample"}
            plan = {"modules": [{"id": "M01", "native_reference_paths": ["rust/sample.rs"]}],
                    "source_migration_map": {"baseline_commit": head, "inventory_count": 1,
                        "sources": [source], "submodules": [{"id": "M01.sample", "module": "M01"}]},
                    "migration_function_routes": [
                        {"source_path": "sample.py", "source_blob": blob, "source_symbol": "example"},
                        {"source_path": "sample.py", "source_blob": "a" * 40, "source_symbol": "old"}]}
            path = root / "docs/NATIVE_MODULE_PLAN.json"
            path.write_text(json.dumps(plan), encoding="utf-8")
            before = path.read_bytes()
            with redirect_stdout(io.StringIO()) as output:
                self.assertEqual(state_tool.main(["--migration-context", "sample.py", "--if-digest", "initial"]), 0)
            response = json.loads(output.getvalue())
            context = response["context"]
            self.assertEqual(context["source"], source)
            self.assertTrue(context["plan_matches_head"])
            self.assertTrue(context["plan_matches_worktree_raw"])
            self.assertTrue(context["function_routes"][0]["matches_worktree_raw"])
            self.assertFalse(context["function_routes"][1]["matches_head"])
            self.assertNotIn("return 1", output.getvalue())
            with redirect_stdout(io.StringIO()) as output:
                self.assertEqual(state_tool.main(["--migration-context", "sample.py", "--if-digest",
                                                response["context_sha256"]]), 0)
            self.assertTrue(json.loads(output.getvalue())["unchanged"])
            (root / "sample.py").write_bytes(b"def example():\n    return 2\n")
            changed = state_tool.migration_context(root, "sample.py")
            self.assertTrue(changed["plan_matches_head"])
            self.assertFalse(changed["plan_matches_worktree_raw"])
            self.assertEqual(path.read_bytes(), before)
            for invalid in ("missing.py", "../sample.py", "sample.rs"):
                with self.assertRaises(state_tool.StateError):
                    state_tool.migration_context(root, invalid)
            plan["source_migration_map"]["sources"].append(source)
            plan["source_migration_map"]["inventory_count"] = 2
            path.write_text(json.dumps(plan), encoding="utf-8")
            with self.assertRaisesRegex(state_tool.StateError, "ambiguous"):
                state_tool.migration_context(root, "sample.py")

    def test_migration_plan_real_inventory_lookup(self):
        # Real plan structure only; no checkout mutations and no parity claim.
        plan = state_tool.load_state(state_tool.ROOT / "docs/NATIVE_MODULE_PLAN.json")
        inventory = plan["source_migration_map"]
        self.assertEqual(inventory["inventory_count"], len(inventory["sources"]))
        modules = state_tool.index_rows(plan["modules"], "migration modules")
        submodules = state_tool.index_rows(inventory["submodules"], "migration submodules")
        paths = set()
        for row in inventory["sources"]:
            self.assertNotIn(row["source_path"], paths)
            paths.add(row["source_path"])
            self.assertIn(row["primary_module"], modules)
            self.assertTrue(set(row["secondary_modules"]).issubset(modules))
            self.assertEqual(submodules[row["submodule"]]["module"], row["primary_module"])

    def test_focused_test_plan_transitive_imports_and_conservative_fallback(self):
        import subprocess

        with tempfile.TemporaryDirectory() as directory, patch.object(state_tool, "ROOT", Path(directory)):
            root = Path(directory)

            def git(*args):
                return subprocess.check_output(["git", "-C", str(root), *args],
                                               stderr=subprocess.DEVNULL).decode().strip()

            git("init")
            git("config", "user.name", "Fixture")
            git("config", "user.email", "fixture@example.invalid")
            files = {
                "run_tests.py": "GROUPS = {'runtime': ('test_sample.py',), 'ui': ('test_other.py',)}\n",
                "pkg/__init__.py": "",
                "pkg/core.py": "VALUE = 1\n",
                "pkg/adapter.py": "from .core import VALUE\n",
                "tests/test_sample.py": "from pkg import adapter\nraise RuntimeError('must not import')\n",
                "tests/test_other.py": "import unittest\n",
            }
            for name, content in files.items():
                path = root / name
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_text(content, encoding="utf-8")
            git("add", ".")
            git("commit", "-m", "fixture")
            base = git("rev-parse", "HEAD")
            self.assertEqual(state_tool.focused_test_plan(root, base)["mode"], "full_review")
            (root / "pkg/core.py").write_text("VALUE = 2\n", encoding="utf-8")
            with redirect_stdout(io.StringIO()) as output:
                self.assertEqual(state_tool.main(["--test-plan", base]), 0)
            plan = json.loads(output.getvalue())
            self.assertEqual(plan["mode"], "focused_candidates")
            self.assertEqual(plan["candidate_tests"], ["tests/test_sample.py"])
            self.assertEqual(plan["candidate_groups"], ["runtime"])
            self.assertTrue(plan["full_acceptance_unchanged"])
            self.assertEqual(plan["declared_test_modules"], 2)
            self.assertEqual(plan["full_suite_command"][-3:], ["run_tests.py", "all", "-v"])
            self.assertEqual(plan["commands"][0][-2:], ["test_sample.py", "-v"])
            (root / "pkg/core.py").write_text("INVALID (\n", encoding="utf-8")
            self.assertEqual(state_tool.focused_test_plan(root, base)["mode"], "full_review")
            (root / "pkg/core.py").write_text("VALUE = 3\n", encoding="utf-8")
            (root / "extra.py").write_text("raise RuntimeError('untracked')\n", encoding="utf-8")
            self.assertEqual(state_tool.focused_test_plan(root, base)["mode"], "full_review")
            (root / "extra.py").unlink()
            (root / "pkg/__init__.py").write_text("VALUE = 4\n", encoding="utf-8")
            self.assertEqual(state_tool.focused_test_plan(root, base)["mode"], "full_review")
            with self.assertRaises(state_tool.StateError):
                state_tool.focused_test_plan(root, "HEAD")

    def test_work_overlap_uses_existing_paths_without_claiming_live_locks(self):
        state = self.fixture()
        state["work_items"][0]["affected_paths"] = ["a.py", "b.py"]
        for identifier, status, paths in (("OTHER", "review", ["b.py", "c.py"]),
                                           ("DONE", "done", ["b.py"]),
                                           ("UNKNOWN", "todo", []),
                                           ("PARTIAL", "todo", [])):
            state["work_items"].append({**state["work_items"][0], "id": identifier,
                                        "status": status, "affected_paths": paths})
        state["partial_work"] = [{"work_item": "PARTIAL", "paths": ["a.py", "a.py"]}]
        before = deepcopy(state)
        result = state_tool.work_overlap(state, "FIXTURE")
        self.assertEqual(result["recorded_path_count"], 2)
        self.assertEqual(result["overlap_count"], 2)
        self.assertEqual([row["id"] for row in result["overlaps"]], ["OTHER", "PARTIAL"])
        self.assertEqual(result["overlaps"][0]["shared_paths"], ["b.py"])
        self.assertEqual(result["overlaps"][1]["shared_path_count"], 1)
        self.assertEqual(result["unmapped_open_tasks"], ["UNKNOWN"])
        self.assertTrue(result["advisory_only"])
        self.assertFalse(result["claim_record_present"])
        self.assertEqual(state, before)
        for identifier in ("missing", "../FIXTURE"):
            with self.assertRaises(state_tool.StateError):
                state_tool.work_overlap(state, identifier)

    def test_duplicate_documents_match_bodies_not_headings(self):
        with tempfile.TemporaryDirectory() as directory, patch.object(state_tool, "ROOT", Path(directory)):
            root = Path(directory)
            (root / "docs").mkdir()
            shared = "A substantial canonical requirement with preserved internal spacing. " * 4
            first = "# First\n" + shared + "\n## Same\nshort\n"
            second = "# Different title\n" + shared + "\n## Same\nother\n"
            files = {"docs/a.md": first, "docs/b.md": second}
            for path, content in files.items():
                (root / path).write_text(content, encoding="utf-8")
            with redirect_stdout(io.StringIO()) as output:
                self.assertEqual(state_tool.main(["--duplicate-docs", *files]), 0)
            report = json.loads(output.getvalue())
            self.assertEqual(report["duplicate_groups"], 1)
            self.assertEqual(report["duplicate_occurrences"], 2)
            self.assertEqual(report["sections_scanned"], 4)
            self.assertEqual(report["eligible_sections"], 2)
            self.assertEqual([row["heading"] for row in report["groups"][0]["locations"]],
                             ["First", "Different title"])
            self.assertNotIn(shared.strip(), output.getvalue())
            self.assertTrue(report["advisory_only"])
            self.assertEqual({path: (root / path).read_text(encoding="utf-8") for path in files}, files)
            with self.assertRaises(state_tool.StateError):
                state_tool.duplicate_document_bodies(root, ["docs/a.md", "docs/a.md"])

    def test_duplicate_python_functions_preserve_signature_and_body(self):
        import subprocess

        with tempfile.TemporaryDirectory() as directory, patch.object(state_tool, "ROOT", Path(directory)):
            root = Path(directory)
            subprocess.check_call(["git", "-C", directory, "init", "-q"])
            body = ("def NAME(value: int = 1):\n"
                    "    total = value + 2 + 1\n"
                    "    if total > 3:\n"
                    "        total *= 2\n"
                    "    return total\n")
            files = {"a.py": body.replace("NAME", "first"),
                     "b.py": body.replace("NAME", "second"),
                     "c.py": body.replace("NAME", "different").replace("value: int = 1", "value: int = 2"),
                     "invalid.py": "def bad(\n"}
            for path, content in files.items():
                (root / path).write_text(content, encoding="utf-8")
            subprocess.check_call(["git", "-C", directory, "add", "--", *files])
            (root / "untracked.py").write_text(body.replace("NAME", "untracked"), encoding="utf-8")
            with redirect_stdout(io.StringIO()) as output:
                self.assertEqual(state_tool.main(["--duplicate-functions"]), 0)
            report = json.loads(output.getvalue())
            self.assertEqual(report["tracked_files"], 4)
            self.assertEqual(report["parsed_files"], 3)
            self.assertFalse(report["complete"])
            self.assertEqual(report["error_count"], 1)
            self.assertEqual(report["duplicate_groups"], 1)
            self.assertEqual([row["name"] for row in report["groups"][0]["locations"]],
                             ["first", "second"])
            self.assertEqual(report["duplicate_occurrences"], 2)
            self.assertNotIn("total *= 2", output.getvalue())
            self.assertEqual({path: (root / path).read_text(encoding="utf-8") for path in files}, files)

    def test_context_metrics_counts_envelopes_and_keeps_state_unchanged(self):
        with tempfile.TemporaryDirectory() as directory, patch.object(state_tool, "ROOT", Path(directory)):
            root = Path(directory)
            fixture = self.fixture()
            self.write_checkpoint(root, fixture)
            before = {path.name: path.read_bytes() for path in (root / "docs").iterdir()}
            value = state_tool.select_work_context(fixture, self.roadmap, "FIXTURE")
            initial = state_tool.context_delta(value, "initial")
            hit = state_tool.context_delta(value, initial["context_sha256"])
            def size(response):
                return len((state_tool.context_json(response) + "\n").encode("utf-8"))
            with redirect_stdout(io.StringIO()) as output:
                self.assertEqual(state_tool.main(["--context-metrics", "FIXTURE"]), 0)
            report = json.loads(output.getvalue())
            self.assertEqual(report["scoped_response_bytes"], size(value))
            self.assertEqual(report["initial_conditional_response_bytes"], size(initial))
            self.assertEqual(report["unchanged_conditional_response_bytes"], size(hit))
            self.assertEqual(report["repeat_net_bytes_saved"], size(value) - size(hit))
            self.assertEqual(report["two_reads_net_bytes_saved"], 2 * size(value) - size(initial) - size(hit))
            self.assertEqual(report["full_files_total_bytes"],
                             len(before["project_state.json"]) + len(before["MASTER_ROADMAP.md"]))
            self.assertNotIn("tokens_saved", report)
            self.assertEqual(before, {path.name: path.read_bytes() for path in (root / "docs").iterdir()})

    def test_rolling_component_exact_candidate_and_conflicts(self):
        import shutil
        import subprocess
        if not shutil.which("git"):
            self.skipTest("git unavailable")
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            def git(*args):
                return subprocess.check_output(
                    ["git", "-C", folder, *args], stderr=subprocess.STDOUT,
                    text=True).strip()
            def commit(message):
                git("add", "--all")
                git("commit", "-m", message)
                return git("rev-parse", "HEAD")
            git("init", "-q")
            git("config", "user.name", "Fixture")
            git("config", "user.email", "fixture@example.invalid")
            (root / "a.py").write_text("a = 1\n", encoding="utf-8")
            (root / "b.py").write_text("b = 1\n", encoding="utf-8")
            base = commit("base")
            (root / "b.py").write_text("b = 2\n", encoding="utf-8")
            commit("unrelated change")
            (root / "a.py").write_text("a = 2\n", encoding="utf-8")
            source = commit("selected change")
            git("checkout", "--detach", base)
            (root / "a.py").write_text("a = 2\n", encoding="utf-8")
            candidate = commit("isolated candidate")
            tree = git("rev-parse", candidate + "^{tree}")
            head = git("commit-tree", git("rev-parse", source + "^{tree}"),
                       "-p", source, "-p", candidate, "-m", "retain candidate object")
            plan = {"id": "fixture", "base": base, "source": source,
                    "commits": [source], "candidate": candidate, "tree": tree,
                    "paths": ["a.py"], "scope": "fixture only"}
            before = git("status", "--porcelain")
            result = state_tool.check_component(root, plan, base=base, head=head)
            self.assertEqual(result["candidate"], candidate)
            self.assertEqual(result["paths"], ["a.py"])
            self.assertEqual(git("status", "--porcelain"), before)
            with self.assertRaisesRegex(state_tool.StateError, "main moved"):
                state_tool.check_component(root, plan, base=source, head=head)
            with self.assertRaisesRegex(state_tool.StateError, "ancestry"):
                state_tool.check_component(root, plan, base=base, head=source)
            for bad in ({**plan, "paths": ["a.py", "b.py"]},
                        {**plan, "tree": "0" * 40},
                        {**plan, "commits": [source, source]},
                        {**plan, "paths": ["../a.py"]}):
                with self.assertRaises(state_tool.StateError):
                    state_tool.check_component(root, bad, base=base, head=head)
            git("checkout", "--detach", candidate)
            (root / "b.py").write_text("b = 3\n", encoding="utf-8")
            git("add", "b.py")
            wrong_tree = git("write-tree")
            wrong = git("commit-tree", wrong_tree, "-p", base, "-m", "unrelated file")
            wrong_head = git("commit-tree", git("rev-parse", source + "^{tree}"),
                             "-p", source, "-p", wrong, "-m", "retain wrong candidate")
            with self.assertRaisesRegex(state_tool.StateError, "unrelated changes"):
                state_tool.check_component(root, {**plan, "candidate": wrong, "tree": wrong_tree},
                                           base=base, head=wrong_head)

    def test_component_ci_requires_exact_successful_attempt_and_all_steps(self):
        plan = {"id": "fixture", "base": "a" * 40, "source": "b" * 40,
                "commits": ["c" * 40], "candidate": "d" * 40, "tree": "e" * 40,
                "paths": ["a.py"], "scope": "fixture"}
        head = "f" * 40
        repo = {"full_name": state_tool._COMPONENT_REPO}
        run = {"id": 123, "head_sha": head, "head_branch": "STABLE",
               "path": state_tool._COMPONENT_WORKFLOW, "event": "pull_request",
               "repository": repo, "head_repository": repo, "run_attempt": 2,
               "status": "completed", "conclusion": "success", "pull_requests": [
                   {"number": 51, "head": {"ref": "STABLE", "sha": head},
                    "base": {"ref": "main", "sha": plan["base"]}}]}
        rows = [{"name": name, "id": n, "head_sha": head, "run_attempt": 2,
                 "run_id": 123, "status": "completed", "conclusion": "success",
                 "steps": [{"name": step, "status": "completed", "conclusion": "success"}
                           for step in steps]}
                for n, (name, steps) in enumerate(state_tool._COMPONENT_JOBS.items(), 1)]
        jobs = {"total_count": len(rows), "jobs": rows}
        def verify(run=run, jobs=jobs):
            return state_tool.validate_component_ci(plan, run, jobs, run_id=123, head=head)
        receipt = verify()
        push = {**run, "event": "push", "pull_requests": []}
        self.assertTrue(verify(run=push)["ci_passed"])
        with self.assertRaises(state_tool.StateError):
            verify(run={**push, "head_branch": "main"})
        with self.assertRaises(state_tool.StateError):
            verify(run={**push, "event": "workflow_dispatch"})
        newer = deepcopy(run)
        newer["pull_requests"][0]["number"] = 59
        with self.assertRaises(state_tool.StateError):
            verify(run=newer)
        self.assertTrue(state_tool.validate_component_ci(plan, newer, jobs, run_id=123, head=head, pr_number=59)["ci_passed"])
        self.assertTrue(receipt["ci_passed"])
        self.assertFalse(receipt["publication_authorized"])
        self.assertEqual(receipt["candidate"], plan["candidate"])
        for field, value in (("head_sha", "0" * 40), ("status", "in_progress"),
                             ("conclusion", "failure"), ("run_attempt", 3),
                             ("path", ".github/workflows/other.yml")):
            with self.subTest(field=field), self.assertRaises(state_tool.StateError):
                verify(run={**run, field: value})
        wrong_base = deepcopy(run)
        wrong_base["pull_requests"][0]["base"]["sha"] = "0" * 40
        with self.assertRaises(state_tool.StateError):
            verify(run=wrong_base)
        for field, value in (("conclusion", "cancelled"), ("run_attempt", 1),
                             ("run_id", 124), ("head_sha", "0" * 40)):
            wrong = deepcopy(jobs)
            wrong["jobs"][-1][field] = value
            with self.subTest(job_field=field), self.assertRaises(state_tool.StateError):
                verify(jobs=wrong)
        for outcome in ("skipped", "failure", None):
            wrong = deepcopy(jobs)
            wrong["jobs"][-1]["steps"][0]["conclusion"] = outcome
            with self.assertRaises(state_tool.StateError):
                verify(jobs=wrong)
        wrong = deepcopy(jobs)
        wrong["jobs"][-1] = wrong["jobs"][0]
        with self.assertRaises(state_tool.StateError):
            verify(jobs=wrong)

    def test_release_progress_does_not_confuse_work_or_ci_with_acceptance(self):
        state = self.fixture()
        for row in state["requirements"]:
            row["acceptance"] = "open"
            row["implementation"] = "legacy_unrevalidated"
            row["verification"] = "legacy_unrevalidated"
        progress = state_tool.release_progress(state)
        self.assertEqual(progress["requirements"]["done"], 0)
        self.assertEqual(progress["requirements"]["total"], 47)
        self.assertEqual(progress["requirements"]["percent"], 0)
        self.assertEqual(progress["legacy_unrevalidated"], 47)
        self.assertIsNone(progress["eta"])
        state["requirements"][0]["acceptance"] = "accepted"
        self.assertEqual(state_tool.release_progress(state)["requirements"]["done"], 1)
        self.assertEqual(state_tool.release_progress(state)["requirements"]["remaining"], 46)

    def test_rust_source_coverage_uses_fixed_inventory_and_separate_credit(self):
        state = self.fixture()
        inventory = {"baseline_sha": "a" * 40, "baseline_tree": "b" * 40,
                     "scope": "Synthetic source inventory",
                     "paths": ["a.py", "b.py", "c.py", "d.py"]}
        state_tool.validate_rust_source_inventory(inventory)
        state["rust_source_inventory"] = inventory
        state["rust_puzzles"] = [
            {"source_path": "a.py", "status": "candidate"},
            {"source_path": "b.py", "status": "accepted"},
            {"source_path": "c.py", "status": "revoked"},
            {"source_path": "outside.py", "status": "published"},
        ]
        coverage = state_tool.rust_source_coverage(state)
        self.assertEqual(coverage["total"], 4)
        self.assertEqual(coverage["candidate_or_better_percent"], 50.0)
        self.assertEqual(coverage["accepted_percent"], 25.0)
        self.assertEqual(coverage["published_percent"], 0.0)
        for bad in (["a.py", "a.py"], ["tests/a.py"], ["test_a.py"], ["a.rs"]):
            with self.assertRaises(state_tool.StateError):
                state_tool.validate_rust_source_inventory({**inventory, "paths": bad})

    def test_rust_puzzle_credit_requires_exact_main_publication(self):
        state = self.fixture()
        state["work_items"].append({"id": "RUST-RUNTIME-MIGRATION", "status": "todo",
                                    "title": "Migration", "scope": ["S1"],
                                    "next_action": "Migrate", "blocker": "", "evidence_ids": []})
        row = {"id": "point-edit", "source_path": "point_edit.py",
               "source_sha": "a" * 40, "source_blob": "d" * 40, "status": "candidate"}
        state["rust_puzzles"] = [row]
        def progress():
            state_tool.validate(state, self.roadmap)
            return state_tool.release_progress(state)["rust_puzzles"]
        self.assertEqual(progress()["migration_index_percent"], 0)
        baseline = {**deepcopy(state["evidence"][1]), "id": "python-baseline",
                    "scope": ["RUST-RUNTIME-MIGRATION"], "rust_puzzles": ["point-edit"]}
        accepted = {**deepcopy(baseline), "id": "rust-accepted", "subject_sha": "b" * 40}
        ci = {**deepcopy(accepted), "id": "rust-ci", "kind": "ci"}
        merged = {**deepcopy(accepted), "id": "rust-main", "kind": "integration",
                  "outcome": "recorded", "branch": "main"}
        state["evidence"].extend([baseline, accepted, ci, merged])
        row.update(status="accepted", replacement_paths=["core/src/lib.rs"],
                   candidate_sha="b" * 40, candidate_tree="c" * 40,
                   reviewed_by="synthetic", reviewed_at=state["updated_at"],
                   evidence_ids=["python-baseline", "rust-accepted", "rust-ci"])
        self.assertEqual(progress()["accepted"], 1)
        self.assertEqual(progress()["published"], 0)
        row.update(status="published", main_sha="b" * 40)
        with self.assertRaises(state_tool.StateError):
            progress()
        row["evidence_ids"].append("rust-main")
        self.assertEqual(progress()["migration_index_percent"], 1)
        self.assertEqual(progress()["program_modernization_index_percent"], 1)
        self.assertEqual(state_tool.release_progress(state)["requirements"]["done"], 0)
        for proof, key, wrong in ((merged, "branch", "STABLE"),
                                  (ci, "skips", 1), (accepted, "subject_tree_sha", "e" * 40)):
            with self.subTest(key=key):
                old = proof[key]
                proof[key] = wrong
                with self.assertRaises(state_tool.StateError):
                    progress()
                proof[key] = old
        state["rust_puzzles"].append({**deepcopy(row), "id": "duplicate"})
        with self.assertRaisesRegex(state_tool.StateError, "duplicate source file"):
            progress()
        state["rust_puzzles"].pop()
        row["status"] = "revoked"
        self.assertEqual(progress()["published"], 0)

    def test_rust_index_saturates_but_preserves_file_count(self):
        state = self.fixture()
        state["rust_puzzles"] = [{"status": "published"} for _ in range(101)]
        progress = state_tool.rust_puzzle_progress(state)
        self.assertEqual(progress["published"], 101)
        self.assertEqual(progress["migration_index_percent"], 100)

    def test_rust_benchmark_is_bound_and_separate_from_migration_credit(self):
        state = self.fixture()
        state["work_items"].append({"id": "RUST-RUNTIME-MIGRATION", "status": "todo",
                                    "title": "Migration", "scope": ["S1"],
                                    "next_action": "Migrate", "blocker": "", "evidence_ids": []})
        puzzle = {"id": "point-edit", "source_path": "point_edit.py",
                  "source_sha": "a" * 40, "source_blob": "d" * 40,
                  "status": "candidate", "baseline_benchmark_id": "benchmark"}
        case = {"case": "append", "input_bytes": 100, "samples": 21, "warmups": 2,
                "wall_p50_ns": 1000, "wall_p95_ns": 2000, "cpu_p50_ns": 800,
                "python_traced_peak_bytes": 1024, "input_sha256": "a" * 64,
                "output_sha256": "b" * 64}
        proof = {**deepcopy(state["evidence"][1]), "id": "benchmark", "kind": "manual",
                 "scope": ["RUST-RUNTIME-MIGRATION"], "rust_puzzles": ["point-edit"],
                 "benchmark": {"schema": 1, "source_blob": "d" * 40,
                               "source_sha256": "c" * 64, "script_sha256": "e" * 64,
                               "environment": "synthetic", "cases": [case]}}
        state["rust_puzzles"] = [puzzle]
        state["evidence"].append(proof)
        state_tool.validate(state, self.roadmap)
        self.assertEqual(state_tool.release_progress(state)["rust_puzzles"]["published"], 0)
        self.assertEqual(state_tool.release_progress(state)["rust_performance_baselines"][0]["cases"], [case])
        self.assertIn("| append | 100 | 0.001 | 0.002 | 0.001 | 1024 |",
                      state_tool.render(state, self.roadmap))
        for target, field, invalid in ((proof, "subject_sha", "f" * 40),
                                       (proof["benchmark"], "source_blob", "f" * 40),
                                       (case, "samples", 20),
                                       (case, "wall_p95_ns", 999)):
            old = target[field]
            target[field] = invalid
            with self.subTest(field=field), self.assertRaises(state_tool.StateError):
                state_tool.validate(state, self.roadmap)
            target[field] = old
        proof["benchmark"]["cases"].append(deepcopy(case))
        with self.assertRaisesRegex(state_tool.StateError, "duplicate benchmark workload"):
            state_tool.validate(state, self.roadmap)

    def test_malformed_nested_records_fail_cleanly_without_traceback(self):
        with tempfile.TemporaryDirectory() as directory, patch.object(state_tool, "ROOT", Path(directory)):
            root = Path(directory)
            for key in ("pull_request", "coordination", "release_acceptance", "production_authorization", "ci_snapshot"):
                for value in (None, []):
                    with self.subTest(key=key, value=value):
                        state = self.fixture()
                        self.write_checkpoint(root, state)
                        state[key] = value
                        (root / state_tool.STATE_PATH).write_text(json.dumps(state), encoding="utf-8")
                        output = io.StringIO()
                        with redirect_stderr(output):
                            self.assertEqual(state_tool.main(["--check"]), 1)
                        self.assertIn(f"{key}: expected an object", output.getvalue())
                        self.assertNotIn("Traceback", output.getvalue())


if __name__ == "__main__":
    unittest.main()
