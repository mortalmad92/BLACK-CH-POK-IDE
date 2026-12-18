# CHPOK-STABLE-REVIEW: 2026-12-13 | scoped-static-reviewed; runtime-tests=pending
# Scope: IDE-02 QA-01 add regression for obsolete syntax diagnostic after checker changes the source.
# Remaining: full test suite audit and execution on actual platforms.
"""Regression checks for language-neutral agent runtime."""
import json
import tempfile
import unittest
from pathlib import Path

from blackchpok_ide.agent_runtime import (
    incomplete_reason,
    validation_feedback,
    workspace_diagnostics,
)


class AgentRuntimeTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.root = Path(self.tmp.name)

    def write(self, name, source):
        (self.root / name).write_text(source, encoding="utf-8")

    def test_numbered_tool_listing_cannot_overwrite_its_source(self):
        from blackchpok_ide.agent_tools import ToolError, ToolRegistry
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            target = root / "app.js"
            source = "const answer = 42;\n"
            target.write_text(source, encoding="utf-8")
            registry = ToolRegistry(root)
            listing = registry.read_file("app.js")
            with self.assertRaises(ToolError):
                registry.write_file("app.js", listing)
            self.assertEqual(target.read_text(encoding="utf-8"), source)
            self.assertFalse((root / "app.js.bak").exists())
            registry.write_file("app.js", registry.read_file("app.js", raw=True))

    def test_git_branch_inventory_and_comparison_do_not_mutate_repository(self):
        import shutil
        import subprocess
        from blackchpok_ide.agent_tools import ToolRegistry
        from blackchpok_ide import permissions
        if not shutil.which("git"):
            self.skipTest("git unavailable")
        def git(*args):
            return subprocess.check_output(["git", *args], cwd=self.root,
                                           stderr=subprocess.PIPE, text=True).strip()
        git("init", "-b", "main")
        git("config", "user.name", "Fixture")
        git("config", "user.email", "fixture@example.invalid")
        self.write("a.txt", "one")
        git("add", "a.txt")
        git("commit", "-m", "first")
        first = git("rev-parse", "HEAD")
        git("branch", "base")
        self.write("a.txt", "two")
        git("commit", "-am", "second")
        head = git("rev-parse", "HEAD")
        git("update-ref", "refs/remotes/origin/main", first)
        registry = ToolRegistry(self.root)
        self.assertTrue(permissions.check_tool("git_branches", {},
                                               mode=permissions.READ_ONLY).allowed)
        inventory = registry.call("git_branches", {})
        self.assertTrue(inventory.ok)
        self.assertIn("refs/heads/main " + head, inventory.output)
        self.assertIn("refs/remotes/origin/main " + first, inventory.output)
        compare = registry.call("git_branches", {"base": "refs/heads/base",
                                                "target": "refs/heads/main"})
        self.assertTrue(compare.ok)
        self.assertIn("base-only: 0", compare.output)
        self.assertIn("target-only: 1", compare.output)
        self.assertFalse(registry.call("git_branches", {"base": "--all",
                                                       "target": "refs/heads/main"}).ok)
        historical = registry.call("git_read_revision", {"ref": "refs/heads/base",
            "path": "a.txt", "expected_commit": first})
        self.assertTrue(historical.ok, historical.output)
        self.assertIn("commit=" + first, historical.output)
        self.assertTrue(historical.output.endswith("\none"))
        for args in ({"ref": "refs/heads/main", "path": "a.txt", "expected_commit": first},
                     {"ref": "HEAD~1", "path": "a.txt"},
                     {"ref": "refs/heads/base", "path": "../a.txt"},
                     {"ref": "refs/heads/base", "path": ".env"}):
            self.assertFalse(registry.call("git_read_revision", args).ok)
        self.assertEqual((self.root / "a.txt").read_text(), "two")
        self.assertEqual(git("rev-parse", "HEAD"), head)
        self.assertEqual(git("status", "--porcelain"), "")

    def test_git_object_reads_ignore_foreign_git_environment(self):
        import os
        import shutil
        import subprocess
        from unittest.mock import patch
        from blackchpok_ide import git_repo
        if not shutil.which("git"):
            self.skipTest("git unavailable")
        def init(root, branch, content):
            root.mkdir()
            def git(*args):
                return subprocess.check_output(["git", *args], cwd=root,
                    stderr=subprocess.PIPE, text=True).strip()
            git("init", "-b", branch)
            git("config", "user.name", "Fixture")
            git("config", "user.email", "fixture@example.invalid")
            (root / "a.txt").write_text(content, encoding="utf-8")
            git("add", "a.txt")
            git("commit", "-m", "fixture")
            return git("rev-parse", "HEAD")
        own, other = self.root / "own", self.root / "other"
        oid = init(own, "own", "own data")
        init(other, "foreign", "foreign data")
        with patch.dict(os.environ, {"GIT_DIR": str(other / ".git"),
                                      "GIT_WORK_TREE": str(other),
                                      "GIT_CONFIG_COUNT": "1",
                                      "GIT_CONFIG_KEY_0": "core.bare",
                                      "GIT_CONFIG_VALUE_0": "true"}):
            report = git_repo.branch_report(own)
            self.assertIn("refs/heads/own " + oid, report)
            self.assertNotIn("refs/heads/foreign", report)
            value = git_repo.read_revision_file(own, "refs/heads/own",
                                                "a.txt", expected_commit=oid)
            self.assertTrue(value.endswith("\nown data"))
            with self.assertRaises(git_repo.GitError):
                git_repo.read_revision_file(own, "refs/heads/own", ".ssh/config")

    def test_github_review_is_pinned_to_approved_origin_and_live_commit(self):
        from unittest.mock import patch
        from blackchpok_ide import git_repo
        sha, other = "a" * 40, "b" * 40
        def tip(oid):
            return {"ref": "refs/heads/main", "object": {"type": "commit", "sha": oid}}
        response = {"total_count": 1, "workflow_runs": [
            {"id": 1, "name": "CI", "head_sha": sha, "status": "completed", "conclusion": "success"}]}
        with patch.object(git_repo, "_GITHUB_REVIEW_CONFIG", (str(self.root), "owner/project")), \
             patch.object(git_repo, "_local_object_reader", return_value=lambda *args: b"https://github.com/owner/project.git"), \
             patch.object(git_repo, "_github_get", side_effect=[tip(sha), response, tip(sha)]) as get:
            output = git_repo.github_review(self.root, "main", sha)
            self.assertIn(sha, output)
            self.assertIn('"conclusion": "success"', output)
            self.assertEqual(get.call_count, 3)
            self.assertIn("head_sha=" + sha, get.call_args_list[1].args[0])
            get.reset_mock()
            get.side_effect = [tip(sha), response, tip(other)]
            with self.assertRaises(git_repo.GitError):
                git_repo.github_review(self.root, "main", sha)
            get.reset_mock()
            with self.assertRaises(git_repo.GitError):
                git_repo.github_review(self.root, "../foreign")
            get.assert_not_called()

    def test_github_review_rejects_unapproved_origin_before_network(self):
        from unittest.mock import patch
        from blackchpok_ide import git_repo
        with patch.object(git_repo, "_GITHUB_REVIEW_CONFIG", (str(self.root), "owner/project")), \
             patch.object(git_repo, "_local_object_reader", return_value=lambda *args: b"https://github.com/other/project"), \
             patch.object(git_repo, "_github_get") as get:
            with self.assertRaises(git_repo.GitError):
                git_repo.github_review(self.root, "main")
            get.assert_not_called()
        with patch.object(git_repo, "_GITHUB_REVIEW_CONFIG", ("", "")), \
             patch.object(git_repo, "_github_get") as get:
            with self.assertRaises(git_repo.GitError):
                git_repo.github_review(self.root, "main")
            get.assert_not_called()

    def test_github_public_transport_is_fixed_and_rejects_redirects(self):
        import io
        import urllib.request
        from unittest.mock import Mock, patch
        from blackchpok_ide import git_repo
        opener = Mock()
        opener.open.return_value = io.BytesIO(b'{"value":1}')
        with patch.object(urllib.request, "build_opener", return_value=opener) as build:
            self.assertEqual(git_repo._github_get("/repos/owner/project"), {"value": 1})
            request = opener.open.call_args.args[0]
            self.assertEqual(request.full_url, "https://api.github.com/repos/owner/project")
            self.assertEqual(request.get_method(), "GET")
            self.assertIsNone(request.get_header("Authorization"))
            proxy, redirect = build.call_args.args
            self.assertEqual(proxy.proxies, {})
            self.assertIsNone(redirect.redirect_request(request, None, 302, "", {}, "https://example.invalid"))
            opener.reset_mock()
            with self.assertRaises(git_repo.GitError):
                git_repo._github_get("https://example.invalid")
            opener.open.assert_not_called()
            opener.open.return_value = io.BytesIO(b"x" * (512 * 1024 + 1))
            with self.assertRaises(git_repo.GitError):
                git_repo._github_get("/repos/owner/project")

    def test_github_review_rejects_malformed_or_wrong_commit_ci(self):
        from unittest.mock import patch
        from blackchpok_ide import git_repo
        sha = "a" * 40
        tip = {"ref": "refs/heads/main", "object": {"type": "commit", "sha": sha}}
        run = {"id": 1, "name": "CI", "head_sha": sha, "status": "completed", "conclusion": "success"}
        with patch.object(git_repo, "_GITHUB_REVIEW_CONFIG", (str(self.root), "owner/project")), \
             patch.object(git_repo, "_local_object_reader", return_value=lambda *args: b"https://github.com/owner/project"), \
             patch.object(git_repo, "_github_get") as get:
            for rows in ([dict(run, head_sha="b" * 40)], [dict(run, status=[])],
                         [dict(run, conclusion=None)], [dict(run, conclusion={})], [run, run]):
                get.side_effect = [tip, {"total_count": len(rows), "workflow_runs": rows}]
                with self.assertRaises(git_repo.GitError):
                    git_repo.github_review(self.root, "main")

    def test_git_reads_refuse_external_metadata_and_alternates(self):
        import shutil
        import subprocess
        from blackchpok_ide import git_repo
        if not shutil.which("git"):
            self.skipTest("git unavailable")
        subprocess.run(["git", "init", "-b", "main"], cwd=self.root, check=True,
                       stdout=subprocess.PIPE, stderr=subprocess.PIPE)
        alternates = self.root / ".git" / "objects" / "info" / "alternates"
        alternates.write_text(str(self.root.parent / "external"), encoding="utf-8")
        with self.assertRaises(git_repo.GitError):
            git_repo.branch_report(self.root)
        alternates.unlink()
        child = self.root / "nested"
        child.mkdir()
        with self.assertRaises(git_repo.GitError):
            git_repo.branch_report(child)

    def test_source_enumeration_excludes_links_and_protected_files(self):
        from blackchpok_ide.agent_tools import ToolRegistry
        root = self.root / "project"
        root.mkdir()
        outside = self.root / "outside"
        outside.mkdir()
        (outside / "outside_marker.txt").write_text("unique_fixture", encoding="utf-8")
        (root / "safe.txt").write_text("unique_fixture", encoding="utf-8")
        (root / ".env").write_text("unique_fixture", encoding="utf-8")
        (root / ".git").mkdir()
        (root / ".git" / "config").write_text("unique_fixture", encoding="utf-8")
        try:
            (root / "linked").symlink_to(outside, target_is_directory=True)
        except OSError:
            pass
        registry = ToolRegistry(root)
        for output in (registry.project_tree(), registry.list_dir(),
                       registry.find_files("*"), registry.search_text("unique_fixture")):
            self.assertIn("safe.txt", output)
            for hidden in (".env", ".git", "outside_marker", "linked"):
                self.assertNotIn(hidden, output)

    def test_selected_commit_plan_binds_bytes_and_never_stages_or_moves_head(self):
        import hashlib
        import shutil
        import subprocess
        from blackchpok_ide import git_repo
        from blackchpok_ide.agent_tools import ToolRegistry
        if not shutil.which("git"):
            self.skipTest("git unavailable")
        def git(*args):
            return subprocess.check_output(["git", *args], cwd=self.root,
                                           stderr=subprocess.PIPE, text=True).strip()
        git("init", "-b", "main")
        git("config", "user.name", "Fixture")
        git("config", "user.email", "fixture@example.invalid")
        git("config", "core.autocrlf", "false")
        self.write("a.py", "a = 1\n")
        self.write("b.py", "b = 1\n")
        git("add", "a.py", "b.py")
        git("commit", "-m", "fixture")
        head = git("rev-parse", "HEAD")
        self.write("a.py", "a = 2\n")
        self.write("b.py", "b = 2\n")
        digest = hashlib.sha256((self.root / "a.py").read_bytes()).hexdigest()
        files = [{"path": "a.py", "sha256": digest}]
        before = (self.root / ".git" / "index").read_bytes()
        registry = ToolRegistry(self.root)
        result = registry.call("git_prepare_commit", {"branch": "refs/heads/main",
            "expected_head": head, "files": files})
        self.assertTrue(result.ok, result.output)
        plan = json.loads(result.output.split("\n", 1)[1])
        self.assertEqual(plan["base_commit"], head)
        self.assertEqual([row["path"] for row in plan["files"]], ["a.py"])
        self.assertEqual(plan["files"][0]["sha256"], digest)
        self.assertEqual(plan["files"][0]["candidate_blob"], git("hash-object", "--no-filters", "a.py"))
        self.assertEqual((self.root / ".git" / "index").read_bytes(), before)
        self.assertEqual(git("rev-parse", "HEAD"), head)
        self.assertEqual(git("diff", "--cached", "--name-only"), "")
        for branch, sha, selected in (
                ("refs/heads/other", head, files),
                ("refs/heads/main", "f" * len(head), files),
                ("refs/heads/main", head, [{"path": "a.py", "sha256": "0" * 64}]),
                ("refs/heads/main", head, files + files),
                ("refs/heads/main", head, [{"path": ".git/config", "sha256": digest}])):
            with self.assertRaises(git_repo.GitError):
                git_repo.prepare_selected_commit(self.root, branch, sha, selected)
        git("add", "b.py")
        with self.assertRaises(git_repo.GitError):
            git_repo.prepare_selected_commit(self.root, "refs/heads/main", head, files)
        self.assertEqual(git("diff", "--cached", "--name-only"), "b.py")

    def test_create_selected_commit_object_preserves_real_index_and_unrelated_changes(self):
        import hashlib
        import shutil
        import subprocess
        from unittest.mock import patch
        from blackchpok_ide import git_repo
        if not shutil.which("git"):
            self.skipTest("git unavailable")
        def git(*args):
            return subprocess.check_output(["git", *args], cwd=self.root,
                                           stderr=subprocess.PIPE, text=True).strip()
        git("init", "-b", "main")
        git("config", "user.name", "Fixture")
        git("config", "user.email", "fixture@example.invalid")
        git("config", "core.autocrlf", "false")
        self.write("a.py", "a = 1\n")
        self.write("b.py", "b = 1\n")
        git("add", "a.py", "b.py")
        git("commit", "-m", "base")
        head = git("rev-parse", "HEAD")
        self.write("a.py", "a = 2\n")
        self.write("b.py", "b = 2\n")
        files = [{"path": "a.py", "sha256": hashlib.sha256((self.root / "a.py").read_bytes()).hexdigest()}]
        branch = "refs/heads/main"
        plan = json.loads(git_repo.prepare_selected_commit(self.root, branch, head, files).split("\n", 1)[1])
        args = (self.root, branch, head, files, plan["plan_sha256"], "Candidate fixture")
        index = (self.root / ".git" / "index").read_bytes()
        with patch.object(git_repo, "_GIT_COMMIT_CONFIG", ("", "", "", "")):
            with self.assertRaises(git_repo.GitCommitRefused):
                git_repo.create_selected_commit(*args)
        grant = (str(self.root), branch, "Fixture", "fixture@example.invalid")
        with patch.object(git_repo, "_GIT_COMMIT_CONFIG", grant):
            with self.assertRaises(git_repo.GitCommitRefused):
                git_repo.create_selected_commit(*args, stop=lambda: True)
            result = git_repo.create_selected_commit(*args)
            commit = result["git_commit"]
            self.assertEqual(git("rev-parse", commit + "^"), head)
            self.assertEqual(git("show", commit + ":a.py"), "a = 2")
            self.assertEqual(git("show", commit + ":b.py"), "b = 1")
            self.assertEqual(git("rev-parse", "HEAD"), head)
            self.assertEqual((self.root / ".git" / "index").read_bytes(), index)
            self.assertEqual(git("diff", "--cached", "--name-only"), "")
            self.assertFalse(result["git_ref_updated"])
            self.assertEqual(git_repo.verify_selected_commit(*args, commit), result)
            self.write("a.py", "a = 3\n")
            with self.assertRaises(git_repo.GitError):
                git_repo.verify_selected_commit(*args, commit)
            with self.assertRaises(git_repo.GitCommitRefused):
                git_repo.create_selected_commit(*args)

    def test_github_candidate_publication_uses_exact_server_cas_and_verified_tree(self):
        import hashlib
        from unittest.mock import patch
        from blackchpok_ide import git_repo
        head, candidate, tree, remote = ("a" * 40, "b" * 40, "c" * 40, "d" * 40)
        branch, repo = "refs/heads/STABLE", "owner/project"
        raw, base_raw = b"x = 2\n", b"x = 1\n"
        digest = hashlib.sha256(raw).hexdigest()
        base_revisions = {"src/a.py": hashlib.sha256(base_raw).hexdigest()}
        files = [{"path": "src/a.py", "sha256": digest}]
        plan = {"files": [{"path": "src/a.py", "sha256": digest, "mode": "100644",
                           "base_blob": "1" * 40, "candidate_blob": "e" * 40, "size": len(raw)}]}
        def read(*args):
            if args[0] == "config":
                return b"https://github.com/owner/project.git"
            if args[:2] == ("cat-file", "-s"):
                return str(len(base_raw)).encode("ascii")
            if args[0] == "cat-file":
                return base_raw if args[-1] == "1" * 40 else raw
            raise AssertionError(args)
        def target(oid):
            return {"oid": oid, "tree": {"oid": tree},
                    "parents": {"totalCount": 1, "nodes": [{"oid": head}]}}
        def branch_data(oid):
            return {"repository": {"nameWithOwner": repo, "ref": {
                "name": "STABLE", "prefix": "refs/heads/", "target": target(oid)}}}
        def transport(document, variables, token):
            if document == git_repo._GITHUB_BRANCH_QUERY:
                return branch_data(remote if any(call.args[0] == git_repo._GITHUB_COMMIT_MUTATION
                                                 for call in graphql.call_args_list) else head)
            self.assertEqual(variables["input"]["expectedHeadOid"], head)
            self.assertEqual(variables["input"]["branch"], {"repositoryNameWithOwner": repo, "refName": branch})
            self.assertEqual(variables["input"]["fileChanges"],
                {"additions": [{"path": "src/a.py", "contents": "eCA9IDIK"}]})
            return {"createCommitOnBranch": {"clientMutationId": variables["input"]["clientMutationId"],
                "commit": target(remote), "ref": {"prefix": "refs/heads/", "name": "STABLE",
                    "repository": {"nameWithOwner": repo}, "target": {"oid": remote}}}}
        args = (self.root, branch, head, files, "f" * 64, "Fixture", candidate)
        with patch.object(git_repo, "_GITHUB_PUBLISH_CONFIG", (str(self.root), repo, branch, "src/")), \
             patch.object(git_repo, "_candidate_plan", return_value=plan), \
             patch.object(git_repo, "_local_object_reader", return_value=read), \
             patch.object(git_repo, "_verify_commit_object", return_value={"git_tree": tree}), \
             patch.object(git_repo, "_github_graphql", side_effect=transport) as graphql:
            token = "github_pat_" + "X" * 30
            result = git_repo.publish_selected_candidate(*args, token=token, base_revisions=base_revisions)
            self.assertEqual(result["git_remote_commit"], remote)
            self.assertTrue(result["git_publication_verified"])
            self.assertEqual(graphql.call_count, 3)
            graphql.reset_mock()
            graphql.side_effect = None
            graphql.return_value = branch_data(remote)
            with self.assertRaises(git_repo.GitCommitRefused):
                git_repo.publish_selected_candidate(*args, token=token, base_revisions=base_revisions)
            self.assertEqual(graphql.call_count, 1)
            graphql.reset_mock()
            with patch.object(git_repo, "_GITHUB_PUBLISH_CONFIG", (str(self.root), repo, branch, "other/")):
                with self.assertRaises(git_repo.GitCommitRefused):
                    git_repo.publish_selected_candidate(*args, token=token, base_revisions=base_revisions)
            graphql.assert_not_called()
            with self.assertRaises(git_repo.GitCommitRefused):
                git_repo.publish_selected_candidate(*args, token=token,
                    base_revisions={"src/a.py": "0" * 64})
            graphql.assert_not_called()
            graphql.side_effect = [branch_data(head), git_repo.GitError("lost response")]
            with self.assertRaises(git_repo.GitError) as error:
                git_repo.publish_selected_candidate(*args, token=token, base_revisions=base_revisions)
            self.assertNotIsInstance(error.exception, git_repo.GitCommitRefused)
            self.assertEqual(graphql.call_count, 2)

    def test_valid_sources_in_multiple_languages(self):
        self.write("main.py", "print('Привіт, 世界')\n")
        self.write("data.json", '{"message":"こんにちは"}')
        self.assertEqual(workspace_diagnostics(
            self.root, ["main.py", "data.json"]), [])

    def test_javascript_real_parser_and_compatibility_tool(self):
        import shutil
        from blackchpok_ide.agent_tools import ToolRegistry
        if not shutil.which("node"):
            self.skipTest("Node.js not installed; unavailable case tested separately")
        self.write("main.js", "function calculate() { } catch(e) {}\n")
        registry = ToolRegistry(self.root)
        before = (self.root / "main.js").read_bytes()
        diagnostics = workspace_diagnostics(self.root, ["main.js"])
        self.assertEqual([d.code for d in diagnostics], ["JAVASCRIPT_SYNTAX"], diagnostics)
        self.assertFalse(registry.call("python_check", {"path": "main.js"}).ok)
        self.assertEqual((self.root / "main.js").read_bytes(), before)
        # This source would throw if run; parser must not execute it.
        self.write("main.js", "throw new Error('must not execute');\n")
        self.write("module.mjs", "export const value = 1;\n")
        self.write("browser.js", "export const value = 1;\n")
        self.assertEqual(workspace_diagnostics(self.root, ["main.js", "module.mjs"]), [])
        self.assertEqual(workspace_diagnostics(self.root, ["browser.js"]), [])
        self.assertTrue(registry.call("python_check", {"path": "main.js"}).ok)

    def test_javascript_missing_parser_is_not_success(self):
        from unittest.mock import patch
        from blackchpok_ide.agent_tools import ToolRegistry
        self.write("main.js", "const value = 1;")
        with patch("blackchpok_ide.agent_runtime.shutil.which", return_value=None):
            errors = workspace_diagnostics(self.root, ["main.js"])
            self.assertEqual([d.code for d in errors], ["VALIDATION_UNAVAILABLE"])
            self.assertFalse(ToolRegistry(self.root).call(
                "python_check", {"path": "main.js"}).ok)

    def test_javascript_parser_uses_stdin_and_sanitizes_environment(self):
        from unittest.mock import patch
        from types import SimpleNamespace
        import os
        import sys
        self.write("main.js", "throw new Error('must not execute');")
        with patch("blackchpok_ide.agent_runtime.shutil.which", return_value=sys.executable), \
             patch.dict(os.environ, {"NODE_OPTIONS": "--require=unsafe.js", "NODE_PATH": "unsafe",
                                    "NODE_V8_COVERAGE": "coverage", "NODE_COMPILE_CACHE": "cache",
                                    "node_redirect_warnings": "warnings.log"}), \
             patch("blackchpok_ide.agent_runtime.subprocess.run",
                   return_value=SimpleNamespace(returncode=0, stderr=b"")) as run:
            self.assertEqual(workspace_diagnostics(self.root, ["main.js"]), [])
        args, kwargs = run.call_args
        self.assertIn("--check", args[0])
        self.assertNotIn(str(self.root / "main.js"), args[0])
        self.assertIn(b"must not execute", kwargs["input"])
        self.assertNotIn("NODE_OPTIONS", kwargs["env"])
        self.assertNotIn("NODE_PATH", kwargs["env"])
        self.assertFalse(any(k.upper().startswith("NODE_") for k in kwargs["env"]))
        self.assertFalse(kwargs["shell"])
        self.assertGreater(kwargs["timeout"], 0)

    def test_javascript_cold_start_and_module_share_one_file_budget(self):
        from types import SimpleNamespace
        from unittest.mock import patch
        import subprocess
        import sys
        self.write("module.js", "export const value = 1;")
        clock = [0.0]
        timeouts = []

        def check(args, **kwargs):
            timeouts.append(kwargs["timeout"])
            delay = 6.0 if len(timeouts) == 1 else 1.0
            if kwargs["timeout"] < delay:
                raise subprocess.TimeoutExpired(args, kwargs["timeout"])
            clock[0] += delay
            if "--input-type=commonjs" in args:
                return SimpleNamespace(returncode=1, stderr=b"SyntaxError: Unexpected token 'export'")
            return SimpleNamespace(returncode=0, stderr=b"")

        with patch("blackchpok_ide.agent_runtime.shutil.which", return_value=sys.executable), \
             patch("blackchpok_ide.agent_runtime.time.monotonic", side_effect=lambda: clock[0]), \
             patch("blackchpok_ide.agent_runtime.JS_CHECK_TIMEOUT", 10.0), \
             patch("blackchpok_ide.agent_runtime.subprocess.run", side_effect=check):
            self.assertEqual(workspace_diagnostics(self.root, ["module.js"]), [])
        self.assertEqual(timeouts, [10.0, 4.0])

    def test_javascript_file_budget_cannot_restart_for_second_mode(self):
        from types import SimpleNamespace
        from unittest.mock import patch
        import sys
        self.write("module.js", "export const value = 1;")
        clock = [0.0]

        def slow_creation(*args, **kwargs):
            # OS process creation can outlast communicate's timeout.
            clock[0] = 11.0
            return SimpleNamespace(returncode=1, stderr=b"SyntaxError: Unexpected token 'export'")

        with patch("blackchpok_ide.agent_runtime.shutil.which", return_value=sys.executable), \
             patch("blackchpok_ide.agent_runtime.time.monotonic", side_effect=lambda: clock[0]), \
             patch("blackchpok_ide.agent_runtime.JS_CHECK_TIMEOUT", 10.0), \
             patch("blackchpok_ide.agent_runtime.subprocess.run", side_effect=slow_creation) as run:
            errors = workspace_diagnostics(self.root, ["module.js"])
        run.assert_called_once()
        self.assertEqual([d.code for d in errors], ["VALIDATION_UNAVAILABLE"], errors)
        self.assertIn("file validation time budget exhausted during commonjs", errors[0].message)

    def test_javascript_late_success_does_not_establish_validation(self):
        from types import SimpleNamespace
        from unittest.mock import patch
        import sys
        self.write("main.cjs", "const value = 1;")
        for expected, file_limit, batch_limit in (("file", 5.0, 10.0), ("batch", 10.0, 5.0)):
            for elapsed in (5.0, 6.0):
                with self.subTest(budget=expected, elapsed=elapsed):
                    clock = [0.0]

                    def late_success(*args, **kwargs):
                        clock[0] = elapsed
                        return SimpleNamespace(returncode=0, stderr=b"")

                    with patch("blackchpok_ide.agent_runtime.shutil.which", return_value=sys.executable), \
                         patch("blackchpok_ide.agent_runtime.time.monotonic", side_effect=lambda: clock[0]), \
                         patch("blackchpok_ide.agent_runtime.JS_CHECK_TIMEOUT", file_limit), \
                         patch("blackchpok_ide.agent_runtime.JS_BATCH_TIMEOUT", batch_limit), \
                         patch("blackchpok_ide.agent_runtime.subprocess.run", side_effect=late_success) as run:
                        errors = workspace_diagnostics(self.root, ["main.cjs"])
                    run.assert_called_once()
                    self.assertEqual([d.code for d in errors], ["VALIDATION_UNAVAILABLE"])
                    self.assertIn(f"{expected} validation time budget exhausted during commonjs",
                                  errors[0].message)

    def test_javascript_batch_budget_exhaustion_does_not_pass_unchecked_files(self):
        from types import SimpleNamespace
        from unittest.mock import patch
        import subprocess
        import sys
        names = ["first.cjs", "second.cjs", "third.cjs"]
        for name in names:
            self.write(name, "const value = 1;")
        clock = [0.0]
        timeouts = []

        def check(args, **kwargs):
            timeouts.append(kwargs["timeout"])
            if len(timeouts) == 1:
                clock[0] += 7.0
                return SimpleNamespace(returncode=0, stderr=b"")
            clock[0] += kwargs["timeout"]
            raise subprocess.TimeoutExpired(args, kwargs["timeout"])

        with patch("blackchpok_ide.agent_runtime.shutil.which", return_value=sys.executable), \
             patch("blackchpok_ide.agent_runtime.time.monotonic", side_effect=lambda: clock[0]), \
             patch("blackchpok_ide.agent_runtime.JS_CHECK_TIMEOUT", 10.0), \
             patch("blackchpok_ide.agent_runtime.JS_BATCH_TIMEOUT", 12.0), \
             patch("blackchpok_ide.agent_runtime.subprocess.run", side_effect=check) as run:
            errors = workspace_diagnostics(self.root, names)
        self.assertEqual(run.call_count, 2)
        self.assertEqual(timeouts, [10.0, 5.0])
        self.assertEqual([(d.path, d.code) for d in errors],
                         [(name, "VALIDATION_UNAVAILABLE") for name in names[1:]], errors)
        self.assertIn("timed out in commonjs mode", errors[0].message)
        self.assertIn("batch validation time budget exhausted", errors[1].message)
        self.assertFalse(json.loads(validation_feedback(errors))["ok"])

    def test_javascript_default_budget_allows_observed_cold_start(self):
        from types import SimpleNamespace
        from unittest.mock import patch
        import sys
        self.write("main.js", "function calculate() { } catch(e) {}")
        clock = [0.0]

        def check(args, **kwargs):
            self.assertGreaterEqual(kwargs["timeout"], 11.0)
            clock[0] += 11.0 if "--input-type=commonjs" in args else 1.0
            return SimpleNamespace(returncode=1, stderr=b"SyntaxError: Unexpected token 'catch'")

        # Cold first process uses 11 seconds; the second must share the
        # remaining 9 seconds, not receive a fresh file budget.
        def parse(args, **kwargs):
            if "--input-type=commonjs" in args:
                return check(args, **kwargs)
            self.assertEqual(kwargs["timeout"], 9.0)
            return SimpleNamespace(returncode=1, stderr=b"SyntaxError: Unexpected token 'catch'")

        with patch("blackchpok_ide.agent_runtime.shutil.which", return_value=sys.executable), \
             patch("blackchpok_ide.agent_runtime.time.monotonic", side_effect=lambda: clock[0]), \
             patch("blackchpok_ide.agent_runtime.subprocess.run", side_effect=parse):
            errors = workspace_diagnostics(self.root, ["main.js"])
        self.assertEqual([d.code for d in errors], ["JAVASCRIPT_SYNTAX"], errors)

    def test_javascript_infrastructure_failures_are_explicit_and_not_retried(self):
        from types import SimpleNamespace
        from unittest.mock import patch
        import subprocess
        import sys
        self.write("main.js", "const value = 1;")
        cases = [
            (subprocess.TimeoutExpired("node", 1, output=b"private-fixture"), "timed out in commonjs"),
            (PermissionError("private-fixture"), "could not start in commonjs mode (PermissionError)"),
            (SimpleNamespace(returncode=1, stderr=b"loader: SyntaxError: private-fixture"), "exit 1"),
            (SimpleNamespace(returncode=9, stderr=b"SyntaxError: private-fixture"), "exit 9"),
        ]
        for outcome, reason in cases:
            with self.subTest(reason=reason), \
                 patch("blackchpok_ide.agent_runtime.shutil.which", return_value=sys.executable), \
                 patch("blackchpok_ide.agent_runtime.subprocess.run") as run:
                if isinstance(outcome, Exception):
                    run.side_effect = outcome
                else:
                    run.return_value = outcome
                errors = workspace_diagnostics(self.root, ["main.js"])
                run.assert_called_once()
                self.assertEqual([d.code for d in errors], ["VALIDATION_UNAVAILABLE"], errors)
                self.assertIn(reason, errors[0].message)
                self.assertNotIn("private-fixture", validation_feedback(errors))

    def test_all_changed_files_checked_and_not_modified(self):
        self.write("first.py", "def broken(:\n")
        for index in range(4):
            self.write(f"valid{index}.py", "pass\n")
        self.write("data.json", '{"broken":}')
        names = ["first.py", "valid0.py", "valid1.py", "valid2.py",
                 "valid3.py", "data.json", "first.py"]
        before = (self.root / "first.py").read_bytes()
        errors = workspace_diagnostics(self.root, names)
        self.assertEqual([item.code for item in errors],
                         ["PYTHON_SYNTAX", "JSON_SYNTAX"])
        self.assertEqual(errors[0].line, 1)
        self.assertEqual((self.root / "first.py").read_bytes(), before)
        self.write("first.py", "def fixed():\n    return 1\n")
        self.write("data.json", "{}")
        self.assertEqual(workspace_diagnostics(self.root, names), [])

    def test_managed_analyzer_candidates_discover_languages_and_pin_release(self):
        from blackchpok_ide import env_setup
        self.write("example.py", "pass")
        self.write("example.ts", "const x = 1;")
        (self.root / "node_modules").mkdir()
        self.assertEqual(env_setup.analyzer_candidates(self.root), ("biome", "ruff"))
        for row in env_setup._ANALYZER_RELEASES:
            self.assertEqual(len(row[5]), 64)
            self.assertIn(row[2], ("win32", "linux", "darwin"))
            self.assertIn(row[3], ("x64", "arm64"))
        self.assertEqual(len(env_setup._ANALYZER_RELEASES), 12)

    def test_managed_analyzer_corruption_or_cancel_never_publishes_candidate(self):
        from unittest.mock import patch
        from blackchpok_ide import env_setup
        import hashlib
        raw = b"fixture inert candidate"
        row = ("ruff", "fixture", "linux", "x64", "fixture.tar.gz",
               hashlib.sha256(raw).hexdigest(), len(raw), "https://github.com/fixture")
        with patch.object(env_setup, "_ANALYZER_RELEASES", (row,)):
            with self.assertRaises(PermissionError):
                env_setup._analyzer_stage_verified(self.root, row, b"bad", lambda: False)
            with self.assertRaises(PermissionError):
                env_setup._analyzer_stage_verified(self.root, row, raw, lambda: True)
            self.assertEqual(list(self.root.iterdir()), [])
            self.assertEqual(env_setup._analyzer_stage_verified(self.root, row, raw, lambda: False), "staged")
            slot = next(self.root.glob("*.candidate"))
            self.assertEqual(slot.read_bytes(), raw)
            slot.write_bytes(b"changed")
            with self.assertRaises(PermissionError):
                env_setup._analyzer_stage_verified(self.root, row, raw, lambda: False)
            self.assertEqual(slot.read_bytes(), b"changed")

    def test_managed_library_settings_and_host_dispatch(self):
        from types import SimpleNamespace
        from blackchpok_ide import env_setup, permissions
        from blackchpok_ide.agent_tools import ToolRegistry
        settings = SimpleNamespace(allow_managed_libraries=True, managed_packaging=True)
        self.assertTrue(env_setup.managed_library_enabled(settings, "packaging"))
        self.assertFalse(env_setup.managed_library_enabled(settings, "ruff"))
        self.assertFalse(env_setup.managed_library_enabled(settings, "../evil"))
        settings.managed_packaging = False
        self.assertFalse(env_setup.managed_library_enabled(settings, "packaging"))
        self.assertFalse(permissions.check_tool("install_managed_library", {"name": "packaging"},
                                               mode=permissions.READ_ONLY).allowed)
        self.assertFalse(permissions.check_tool("install_managed_library", {"name": "unknown"},
                                               mode=permissions.FULL).allowed)
        self.assertFalse(ToolRegistry(self.root).call("install_managed_library",
                                                      {"name": "packaging"}).ok)

    def test_managed_wheel_install_keeps_exact_files_without_import_or_overwrite(self):
        from unittest.mock import patch
        from blackchpok_ide import env_setup
        import hashlib
        import io
        import zipfile
        raw = io.BytesIO()
        with zipfile.ZipFile(raw, "w") as archive:
            archive.writestr("fixture/__init__.py", "value = 1\n")
            archive.writestr("fixture-1.0.dist-info/METADATA",
                             "Name: fixture\nVersion: 1.0\nLicense-Expression: MIT\n")
            archive.writestr("fixture-1.0.dist-info/WHEEL",
                             "Wheel-Version: 1.0\nRoot-Is-Purelib: true\nTag: py3-none-any\n")
            archive.writestr("fixture-1.0.dist-info/licenses/LICENSE", "MIT license fixture")
        data = raw.getvalue()
        row = ("1.0", "MIT", "fixture-1.0-py3-none-any.whl",
               hashlib.sha256(data).hexdigest(), "https://files.pythonhosted.org/fixture")
        self.assertEqual(env_setup._managed_install_source(self.root.resolve(), "fixture", row, data,
                                                           lambda: False), "installed-isolated")
        slot = next(self.root.iterdir())
        target = slot / "fixture" / "__init__.py"
        self.assertEqual(target.read_text(encoding="utf-8"), "value = 1\n")
        self.assertEqual(env_setup._managed_install_source(self.root.resolve(), "fixture", row, data,
                                                           lambda: False), "installed-isolated")
        target.write_text("value = 2\n", encoding="utf-8")
        with self.assertRaises(PermissionError):
            env_setup._managed_install_source(self.root.resolve(), "fixture", row, data, lambda: False)
        self.assertEqual(target.read_text(encoding="utf-8"), "value = 2\n")

    def test_managed_library_cache_reuses_offline_and_denies_tampering(self):
        from unittest.mock import Mock, patch
        from blackchpok_ide import env_setup
        import hashlib
        import io
        import tempfile
        import zipfile
        raw = io.BytesIO()
        with zipfile.ZipFile(raw, "w") as archive:
            archive.writestr("packaging/__init__.py", "value = 1\n")
            archive.writestr("packaging-1.0.dist-info/METADATA",
                             "Name: packaging\nVersion: 1.0\nLicense-Expression: MIT\n")
            archive.writestr("packaging-1.0.dist-info/WHEEL",
                             "Wheel-Version: 1.0\nRoot-Is-Purelib: true\nTag: py3-none-any\n")
            archive.writestr("packaging-1.0.dist-info/licenses/LICENSE", "MIT license fixture")
        data = raw.getvalue()
        row = ("1.0", "MIT", "packaging-1.0-py3-none-any.whl",
               hashlib.sha256(data).hexdigest(), "https://files.pythonhosted.org/fixture")
        with tempfile.TemporaryDirectory() as folder:
            from pathlib import Path
            store = Path(folder).resolve()
            with patch.object(env_setup, "_analyzer_store", return_value=store), \
                    patch.dict(env_setup._MANAGED_WHEELS, {"packaging": row}):
                downloader = Mock(return_value=data)
                install = lambda **kw: env_setup.install_managed_library(
                    "packaging", self.root, download=downloader, **kw)
                first = install()
                self.assertFalse(first.ok)
                self.assertTrue(first.details["source_installed"])
                self.assertEqual(first.details["isolated_version_smoke"], "unavailable")
                self.assertFalse(first.details["project_activation"])
                cache = next(store.glob("*.wheel-cache"))
                self.assertEqual(cache.read_bytes(), data)
                downloader.assert_called_once()
                downloader.side_effect = OSError("offline")
                reused = install()
                self.assertFalse(reused.ok)
                self.assertTrue(reused.details["source_installed"])
                self.assertFalse(install(stop=lambda: True).ok)
                downloader.assert_called_once()

                slot = store / ("packaging-1.0-" + row[3])
                target = slot / "packaging" / "__init__.py"
                target.write_bytes(b"value = 2\n")
                self.assertFalse(install().ok)
                self.assertEqual(target.read_bytes(), b"value = 2\n")
                target.write_bytes(b"value = 1\n")
                unexpected = slot / "unexpected"
                unexpected.mkdir()
                self.assertFalse(install().ok)
                self.assertTrue(unexpected.is_dir())
                unexpected.rmdir()
                target.unlink()
                self.assertFalse(install().ok)
                self.assertFalse(target.exists())
                target.write_bytes(b"value = 1\n")
                repaired = install()
                self.assertFalse(repaired.ok)
                self.assertTrue(repaired.details["source_installed"])
                cache.write_bytes(b"tampered")
                self.assertFalse(install().ok)
                self.assertEqual(cache.read_bytes(), b"tampered")
                self.assertEqual(target.read_bytes(), b"value = 1\n")
                downloader.assert_called_once()

    def test_managed_slot_walk_error_and_cancellation_are_not_success(self):
        from unittest.mock import patch
        from blackchpok_ide import env_setup
        slot = self.root / "slot"
        slot.mkdir()
        files = {"module.py": b"value = 1\n"}
        (slot / "module.py").write_bytes(files["module.py"])
        env_setup._managed_verify_slot(slot, self.root, files, lambda: False)

        def failed_walk(*args, **kwargs):
            kwargs["onerror"](PermissionError("fixture walk error"))
            return iter(())

        with patch.object(env_setup.os, "walk", side_effect=failed_walk):
            with self.assertRaises(PermissionError):
                env_setup._managed_verify_slot(slot, self.root, files, lambda: False)
        with self.assertRaises(PermissionError):
            env_setup._managed_verify_slot(slot, self.root, files, lambda: True)
        self.assertEqual((slot / "module.py").read_bytes(), files["module.py"])

    def test_managed_library_denial_reports_policy_rule_without_input_leak(self):
        import hashlib
        import io
        import zipfile
        from unittest.mock import patch
        from blackchpok_ide import env_setup

        archive_bytes = io.BytesIO()
        with zipfile.ZipFile(archive_bytes, "w") as archive:
            archive.writestr("packaging/__init__.py", "import subprocess\nsubprocess.run([])\n")
        raw = archive_bytes.getvalue()
        row = ("1.0", "MIT", "packaging-1.0-py3-none-any.whl",
               hashlib.sha256(raw).hexdigest(), "https://files.pythonhosted.org/fixture")
        with tempfile.TemporaryDirectory() as folder:
            store = Path(folder).resolve()
            with patch.object(env_setup, "_analyzer_store", return_value=store), \
                    patch.dict(env_setup._MANAGED_WHEELS, {"packaging": row}):
                denied = env_setup.install_managed_library(
                    "packaging", self.root, download=lambda *args: raw)
                self.assertFalse(denied.ok)
                self.assertIn("wheel-member-endpoint-block:external-dangerous-primitive",
                              denied.message)
                self.assertEqual(list(store.iterdir()), [])
                def failed(*args):
                    raise PermissionError("private-path-or-credential-fixture")
                failure = env_setup.install_managed_library(
                    "packaging", self.root, download=failed)
                self.assertFalse(failure.ok)
                self.assertIn("policy-or-access-denied", failure.message)
                self.assertNotIn("private-path-or-credential-fixture", failure.message)

    def test_managed_inert_snapshot_does_not_authorize_executable_wheel(self):
        import hashlib
        import io
        import zipfile
        from unittest.mock import patch
        from blackchpok_ide import guardian_dependencies as guardian

        member = b"import subprocess\nsubprocess.run([])\n"
        buffer = io.BytesIO()
        with zipfile.ZipFile(buffer, "w") as archive:
            archive.writestr("packaging/tags.py", member)
        raw = buffer.getvalue()
        digest = hashlib.sha256(raw).hexdigest()
        member_digest = hashlib.sha256(member).hexdigest()
        path = self.root / "fixture.whl"
        path.write_bytes(raw)
        with patch.object(guardian, "_INERT_SOURCE_WHEEL", digest), \
                patch.object(guardian, "_INERT_SOURCE_MEMBERS",
                             {"packaging/tags.py": member_digest}):
            self.assertEqual(guardian.review_managed_source_snapshot(path), digest)
            with self.assertRaises(guardian.WheelEndpointDenied):
                guardian.review_wheel(path)
            rule = ("external-dangerous-primitive",)
            for archive_digest, name, data, findings in (
                    ("0" * 64, "packaging/tags.py", member, rule),
                    (digest, "packaging/other.py", member, rule),
                    (digest, "packaging/tags.py", member + b"# changed", rule),
                    (digest, "packaging/tags.py", member, rule + ("external-sensitive",))):
                self.assertFalse(guardian._inert_source_member(
                    archive_digest, name, data, findings))

    def test_managed_packaging_smoke_requires_exact_isolated_evidence(self):
        import hashlib
        from unittest.mock import Mock, patch
        from blackchpok_ide import env_setup, guardian_sandbox

        raw = b"fixture wheel bytes"
        row = ("26.0", "MIT", "fixture.whl", hashlib.sha256(raw).hexdigest(),
               "https://files.pythonhosted.org/fixture")
        files = {name: b"value = 1\n" for name in env_setup._PACKAGING_VERSION_FILES}
        files["packaging/tags.py"] = b"import subprocess\nsubprocess.run([])\n"
        cache = self.root / ("packaging-26.0-" + row[3] + ".wheel-cache")
        cache.write_bytes(raw)
        slot = self.root / ("packaging-26.0-" + row[3])
        for name, data in files.items():
            target = slot / name
            target.parent.mkdir(parents=True, exist_ok=True)
            target.write_bytes(data)

        def isolated(root, selected, test_name, **kwargs):
            self.assertEqual(set(selected), set(env_setup._PACKAGING_VERSION_FILES)
                             | {"test_managed_version.py"})
            self.assertFalse((root / "packaging/tags.py").exists())
            self.assertEqual(test_name, "test_managed_version.py")
            return True, "private backend output must not be returned", {
                "isolated": True, "snapshot_current": True, "exit_code": 0,
                "test_file": test_name,
                "snapshot_sha256": {name: hashlib.sha256((root / name).read_bytes()).hexdigest()
                                    for name in selected},
            }

        with patch.dict(env_setup._MANAGED_WHEELS, {"packaging": row}), \
                patch.object(env_setup, "_managed_wheel_files", return_value=files), \
                patch.object(guardian_sandbox, "project_tests_available", return_value=False), \
                patch.object(guardian_sandbox, "run_python_snapshot") as runner:
            self.assertEqual(env_setup._managed_packaging_smoke(self.root, row, lambda: False),
                             "unavailable")
            runner.assert_not_called()
        with patch.dict(env_setup._MANAGED_WHEELS, {"packaging": row}), \
                patch.object(env_setup, "_managed_wheel_files", return_value=files), \
                patch.object(guardian_sandbox, "project_tests_available", return_value=True), \
                patch.object(guardian_sandbox, "run_python_snapshot", side_effect=isolated) as runner:
            smoke = lambda: env_setup._managed_packaging_smoke(self.root, row, lambda: False)
            self.assertEqual(smoke(), "passed")
            runner.assert_called_once()
            runner.side_effect = None
            runner.return_value = (True, "OK", {})
            self.assertEqual(smoke(), "failed")
            runner.reset_mock()
            self.assertEqual(env_setup._managed_packaging_smoke(self.root, row, lambda: True),
                             "canceled")
            runner.assert_not_called()
            unsafe = "packaging/version.py"
            files[unsafe] = b"import subprocess\nsubprocess.run([])\n"
            (slot / unsafe).write_bytes(files[unsafe])
            self.assertEqual(smoke(), "blocked")
            runner.assert_not_called()

    def test_managed_packaging_real_pinned_wheel_acceptance(self):
        """Opt-in live acceptance; never import or execute the downloaded wheel."""
        import os
        import sys
        from unittest.mock import Mock, patch
        from blackchpok_ide import env_setup
        if os.environ.get("BLACKCHPOK_MANAGED_WHEEL_LIVE") != "1":
            self.skipTest("explicit public wheel live acceptance not requested")
        row = env_setup._MANAGED_WHEELS["packaging"]
        before = tuple(sys.path)
        with tempfile.TemporaryDirectory() as folder:
            store = Path(folder).resolve()
            with patch.object(env_setup, "_analyzer_store", return_value=store):
                result = env_setup.install_managed_library("packaging", self.root)
                self.assertFalse(result.ok, result.message)
                self.assertTrue(result.details.get("source_installed"), result.message)
                self.assertEqual(result.details["isolated_version_smoke"], "unavailable")
                slot = store / ("packaging-" + row[0] + "-" + row[3])
                self.assertTrue((slot / "packaging" / "__init__.py").is_file())
                self.assertTrue((slot / ("packaging-" + row[0] + ".dist-info")
                                 / "METADATA").is_file())
                self.assertTrue(any(p.is_file() for p in slot.rglob("LICENSE*")))
                cache = store / ("packaging-" + row[0] + "-" + row[3] + ".wheel-cache")
                import hashlib
                self.assertEqual(hashlib.sha256(cache.read_bytes()).hexdigest(), row[3])
                from blackchpok_ide import guardian_dependencies as guardian
                # Even the real reviewed snapshot must remain denied by the
                # ordinary executable dependency gate.
                with self.assertRaises(guardian.WheelEndpointDenied):
                    guardian.review_wheel(cache)
                # Real wheel source is selected and strictly scanned before
                # any optional isolated execution. A mocked backend receipt
                # is deliberately not evidence of physical sandbox use.
                from blackchpok_ide import guardian_sandbox
                def inspect_snapshot(root, selected, test_name, **kwargs):
                    self.assertEqual(set(selected), set(env_setup._PACKAGING_VERSION_FILES)
                                     | {"test_managed_version.py"})
                    self.assertFalse((root / "packaging/tags.py").exists())
                    self.assertFalse((root / "packaging/_musllinux.py").exists())
                    for name in env_setup._PACKAGING_VERSION_FILES:
                        self.assertEqual((root / name).read_bytes(), (slot / name).read_bytes())
                    return False, "fixture only", {}
                with patch.object(guardian_sandbox, "project_tests_available", return_value=True), \
                        patch.object(guardian_sandbox, "run_python_snapshot",
                                     side_effect=inspect_snapshot) as runner:
                    self.assertEqual(env_setup._managed_packaging_smoke(store, row, lambda: False),
                                     "failed")
                    runner.assert_called_once()
                offline = Mock(side_effect=OSError("offline"))
                reused = env_setup.install_managed_library(
                    "packaging", self.root, download=offline)
                self.assertFalse(reused.ok, reused.message)
                self.assertTrue(reused.details.get("source_installed"), reused.message)
                self.assertEqual(reused.details["isolated_version_smoke"], "unavailable")
                offline.assert_not_called()
                self.assertEqual(tuple(sys.path), before)
                self.assertEqual(list(self.root.iterdir()), [])

    def test_managed_packaging_real_guardian_execution(self):
        """Explicit Linux CI opt-in: exercise the real approved Docker backend."""
        import os
        import sys
        from unittest.mock import Mock, patch
        from blackchpok_ide import env_setup, guardian_sandbox

        if os.environ.get("BLACKCHPOK_MANAGED_SANDBOX_LIVE") != "1":
            self.skipTest("explicit managed sandbox acceptance not requested")
        self.assertTrue(guardian_sandbox.project_tests_available(),
                        "real Guardian backend must be explicitly provisioned")
        # First prove the actual backend can execute an isolated fixed
        # fixture, so failure has a clear stage instead of a generic smoke error.
        import json
        ok, output = guardian_sandbox.run(json.dumps({
            "code": "def run():\n    return 42\n", "arguments": {}
        }).encode("utf-8"))
        self.assertTrue(ok, output)
        self.assertEqual(output, "42")
        before = tuple(sys.path)
        with tempfile.TemporaryDirectory() as folder:
            store = Path(folder).resolve()
            with patch.object(env_setup, "_analyzer_store", return_value=store):
                result = env_setup.install_managed_library("packaging", self.root)
                self.assertTrue(result.ok, result.message)
                self.assertTrue(result.details["source_installed"])
                self.assertEqual(result.details["isolated_version_smoke"], "passed")
                self.assertFalse(result.details["host_activation"])
                self.assertFalse(result.details["project_activation"])
                offline = Mock(side_effect=OSError("offline"))
                reused = env_setup.install_managed_library(
                    "packaging", self.root, download=offline)
                self.assertTrue(reused.ok, reused.message)
                self.assertEqual(reused.details["isolated_version_smoke"], "passed")
                offline.assert_not_called()
                cache = next(store.glob("*.wheel-cache"))
                cache.write_bytes(cache.read_bytes() + b"tampered")
                refused = env_setup.install_managed_library(
                    "packaging", self.root, download=offline)
                self.assertFalse(refused.ok)
                self.assertNotEqual(refused.details.get("isolated_version_smoke"), "passed")
                offline.assert_not_called()
                self.assertEqual(tuple(sys.path), before)
                self.assertEqual(list(self.root.iterdir()), [])

    def test_workspace_boundary(self):
        errors = workspace_diagnostics(self.root, ["../outside.py"])
        self.assertEqual(len(errors), 1)
        self.assertEqual(errors[0].code, "OUTSIDE_WORKSPACE")

    def test_syntax_failure_for_obsolete_revision_is_not_published(self):
        from unittest.mock import patch
        self.write("changed.py","if:\n")
        def changed(*args,**kwargs):
            self.write("changed.py","pass\n")
            raise SyntaxError("obsolete parser diagnostic")
        with patch("blackchpok_ide.agent_runtime.compile",side_effect=changed,create=True):
            errors=workspace_diagnostics(self.root,["changed.py"])
        self.assertEqual([item.code for item in errors],["VALIDATION_UNAVAILABLE"])

    def test_missing_file_can_be_deleted_intentionally(self):
        self.assertEqual(workspace_diagnostics(self.root, ["removed.py"]), [])

    def test_structured_feedback(self):
        self.write("broken.py", "if:\n")
        payload = json.loads(validation_feedback(
            workspace_diagnostics(self.root, ["broken.py"])))
        self.assertEqual(payload["event"], "workspace_validation")
        self.assertFalse(payload["ok"])
        self.assertEqual(payload["diagnostics"][0]["path"], "broken.py")
        self.assertEqual(payload["diagnostics"][0]["code"], "PYTHON_SYNTAX")
        self.assertTrue(json.loads(validation_feedback([]))["ok"])

    def test_python_encoding_declaration(self):
        (self.root / "encoded.py").write_bytes(
            b"# coding: latin-1\nvalue = '\xe9'\n")
        self.assertEqual(workspace_diagnostics(self.root, ["encoded.py"]), [])

    def test_large_file_and_directory_are_not_reported_as_valid(self):
        from unittest.mock import patch
        self.write("large.py", "pass\n" * 10)
        (self.root / "directory.py").mkdir()
        with patch("blackchpok_ide.agent_runtime.MAX_VALIDATION_BYTES", 16):
            errors = workspace_diagnostics(self.root, ["large.py", "directory.py"])
        self.assertEqual([e.code for e in errors],
                         ["VALIDATION_LIMIT", "VALIDATION_UNAVAILABLE"])

    def test_validation_path_limit_is_explicit(self):
        from unittest.mock import patch
        self.write("first.py", "pass")
        self.write("second.py", "pass")
        with patch("blackchpok_ide.agent_runtime.MAX_VALIDATION_PATHS", 1):
            errors = workspace_diagnostics(self.root, ["first.py", "first.py", "second.py"])
        self.assertEqual([e.code for e in errors], ["VALIDATION_LIMIT"])
        self.assertFalse(json.loads(validation_feedback(errors))["ok"])

    def test_static_preview_selects_nested_page_and_assets(self):
        from types import SimpleNamespace
        from blackchpok_ide.app_control import AppController
        from blackchpok_ide.web_server import Recipe, STATIC
        self.write("index.html", "old root")
        nested = self.root / "calculator test"
        nested.mkdir()
        self.write("calculator test/index.html", "calculator")
        self.write("calculator test/style.css", "body {}")
        controller = AppController(lambda: self.root)
        server = SimpleNamespace(running=True, url="http://127.0.0.1:8000/",
                                 recipe=Recipe(STATIC, cwd=str(self.root)))
        controller.server = server
        self.assertTrue(controller.select_preview("calculator test/index.html"))
        expected = "http://127.0.0.1:8000/calculator%20test/index.html"
        self.assertEqual(controller.url, expected)
        self.assertTrue(controller.select_preview("calculator test/style.css"))
        self.assertEqual(controller.url, expected)
        self.assertFalse(controller.select_preview("../outside.html"))
        self.assertFalse(controller.select_preview("missing.html"))
        self.assertEqual(controller.url, expected)
        controller.server = SimpleNamespace(running=True, url="http://127.0.0.1:8001/",
                                            recipe=server.recipe)
        self.assertEqual(controller.url, "http://127.0.0.1:8001/")

    def test_preview_does_not_guess_dynamic_or_outside_served_root(self):
        from types import SimpleNamespace
        from blackchpok_ide.app_control import AppController
        from blackchpok_ide.web_server import Recipe, NODE, STATIC
        self.write("index.html", "root")
        (self.root / "nested").mkdir()
        self.write("nested/index.html", "nested")
        controller = AppController(lambda: self.root)
        controller.server = SimpleNamespace(running=True, url="http://127.0.0.1:8000/",
                                            recipe=Recipe(NODE, cwd=str(self.root)))
        self.assertFalse(controller.select_preview("nested/index.html"))
        controller.server.recipe = Recipe(STATIC, cwd=str(self.root / "nested"))
        self.assertFalse(controller.select_preview("index.html"))
        self.assertTrue(controller.select_preview("nested/index.html"))
        self.assertEqual(controller.url, "http://127.0.0.1:8000/index.html")

    def test_provider_stop_reasons(self):
        for reason in ("length", "max_tokens", "MAX_OUTPUT_TOKENS",
                       "content_filter", "SAFETY", "cancelled", "error",
                       "incomplete"):
            with self.subTest(reason=reason):
                self.assertTrue(incomplete_reason(reason))
        for reason in ("stop", "end_turn", "tool_calls", "tool_use", ""):
            with self.subTest(reason=reason):
                self.assertFalse(incomplete_reason(reason))


class ComputeMarketPreviewTests(unittest.TestCase):
    def peer(self, name, **changes):
        from blackchpok_ide.compute_market import PeerObservation
        return PeerObservation(**dict(dict(peer_id=name, model_compatible=True,
            context_tokens=8192, free_slots=1, rtt_ms=20, queue_ms=0,
            transfer_ms=100, prefill_tps=500, decode_tps=50,
            reliability_bp=9900, input_rate_micro=20000, output_rate_micro=100000), **changes))

    def test_integer_quotes_and_aggregate_budget(self):
        from blackchpok_ide import compute_market as m
        self.assertEqual(m.quote_micro(2000, 1000, 20000, 100000), 140000)
        self.assertEqual(m.quote_micro(1, 0, 1, 0), 1)
        self.assertTrue(m.preview_total([140000, 140000], available_micro=300000,
                                       user_limit_micro=280000)["within_budget"])
        report = m.preview_total([140000, 140000], available_micro=300000, user_limit_micro=279999)
        self.assertFalse(report["within_budget"])
        self.assertFalse(report["spend_authorized"])

    def test_fast_remote_peer_can_beat_nearby_peer_but_queue_matters(self):
        from blackchpok_ide import compute_market as m
        peers = [self.peer("near", rtt_ms=5, decode_tps=20),
                 self.peer("far-fast", rtt_ms=180, decode_tps=100),
                 self.peer("busy", decode_tps=500, queue_ms=100000)]
        report = m.rank_candidates(peers, input_tokens=2000, max_output_tokens=1000,
                                   budget_micro=150000, effort="high")
        self.assertEqual([p["peer_id"] for p in report["candidates"]], ["far-fast", "near", "busy"])
        self.assertFalse(report["spend_authorized"])

    def test_exclude_incompatible_busy_expensive_or_unreliable_nodes(self):
        from blackchpok_ide import compute_market as m
        peers = [self.peer("ok"), self.peer("no-slot", free_slots=0),
                 self.peer("small", context_tokens=2999),
                 self.peer("incompatible", model_compatible=False),
                 self.peer("unreliable", reliability_bp=5000),
                 self.peer("expensive", output_rate_micro=200000)]
        report = m.rank_candidates(peers, input_tokens=2000, max_output_tokens=1000,
                                   budget_micro=150000)
        self.assertEqual([p["peer_id"] for p in report["candidates"]], ["ok"])

    def test_effort_caps_and_duplicate_candidates(self):
        from blackchpok_ide import compute_market as m
        peers = [self.peer(str(i)) for i in range(20)]
        for effort, limit in m.EFFORT_LIMITS.items():
            report = m.rank_candidates(peers, input_tokens=100, max_output_tokens=100,
                                       budget_micro=100000, effort=effort)
            self.assertEqual(len(report["candidates"]), limit)
            self.assertEqual(report["parallel_limit"], limit)
        with self.assertRaises(ValueError):
            m.rank_candidates([peers[0], peers[0]], input_tokens=100,
                              max_output_tokens=100, budget_micro=100000)

    def test_invalid_or_excessive_quotes_fail_closed(self):
        from blackchpok_ide import compute_market as m
        for count in (True, -1, 1.5, m.MAX_TOKENS + 1):
            with self.assertRaises(ValueError):
                m.quote_micro(count, 0, 1, 0)
        with self.assertRaises(ValueError):
            m.rank_candidates([self.peer("bad", decode_tps=0)], input_tokens=100,
                              max_output_tokens=100, budget_micro=100000)
        with self.assertRaises(ValueError):
            m.quote_micro(m.MAX_TOKENS, m.MAX_TOKENS, m.CAP_MICRO, m.CAP_MICRO)


if __name__ == "__main__":
    unittest.main()
