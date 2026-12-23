"""Run focused BlackChpok IDE unittest suites without moving existing tests."""
from __future__ import annotations

import argparse
from pathlib import Path
import sys
import unittest

ROOT = Path(__file__).resolve().parent
TEST_DIR = ROOT / "tests"

# Each module belongs to exactly one primary suite. Security tests that
# exercise authorization through mocked GUI objects stay in blockchain.
GROUPS = {
    "blockchain": (
        "test_2fa_binding_protocol.py",
        "test_device_key_store.py",
        "test_ledger_audit.py",
        "test_chain_supervisor.py",
        "test_tps_telemetry.py",
        "test_light_node.py",
        "test_owner_authorization.py",
        "test_pq_migration.py",
        "test_portable_key_vault.py",
        "test_vault_crypto.py",
    ),
    "codemesh": (
        "test_codemesh.py",
        "test_codemesh_containment.py",
        "test_codemesh_escrow_sim.py",
        "test_codemesh_incremental.py",
        "test_codemesh_keys.py",
        "test_codemesh_media.py",
        "test_codemesh_media_runtime.py",
        "test_codemesh_mixed.py",
        "test_codemesh_network.py",
        "test_scoped_code_edit.py",
        "test_codemesh_privacy.py",
        "test_codemesh_reputation.py",
        "test_codemesh_sandbox.py",
        "test_codemesh_storage.py",
        "test_provider_admission.py",
    ),
    "ui": (
        "test_native_menu.py",
        "test_chat_activity_view.py",
        "test_i18n_catalog_contract.py",
        "test_live_studio_state.py",
        "test_crypto_ui.py",
        "test_dht_diagnostic.py",
        "test_outline_icons.py",
        "test_tk_case_workspace.py",
        "test_workspace_dock.py",
        "test_workspace_geometry.py",
    ),
    "runtime": (
        "test_autonomous_continuous.py",
        "test_rust_migration_engine.py",
        "test_rust_migration_nightly.py",
        "test_rust_migration_preflight.py",
        "test_native_queue_selection_parity.py",
        "test_agent_runtime.py",
        "test_install_ide.py",
        "test_point_edit.py",
        "test_runtime_posix_install.py",
        "test_gpu_fabric.py",
        "test_mcp_route_integrity.py",
        "test_config_admission.py",
        "test_computer_use.py",
        "test_context_policy.py",
        "test_transcript_recall.py",
        "test_file_evidence.py",
        "test_foreground_server.py",
        "test_runner_dispatch.py",
        "test_runner_loop.py",
        "test_runtime_logging.py",
        "test_ide_process_lock.py",
        "test_local_agent_probe.py",
        "test_native_library_discovery.py",
        "test_native_memory_prediction.py",
        "test_pcmm_durability.py",
        "test_model_readiness.py",
        "test_project_results.py",
        "test_polyglot_live.py",
        "test_semantic_router.py",
        "test_structured_orchestrator.py",
        "test_task_lifecycle.py",
        "test_operation_journal.py",
        "test_task_operations.py",
        "test_operation_dispatch.py",
        "test_tool_protocol.py",
        "test_tool_registry_budget.py",
        "test_skill_guardian.py",
        "test_workspace_binding.py",
        "test_suite_runner.py",
    ),
}


def validate_groups(test_dir: Path = TEST_DIR) -> None:
    """Reject missing, duplicate or unclassified test modules."""
    declared = [name for group in GROUPS.values() for name in group]
    actual = {p.relative_to(test_dir).as_posix() for p in test_dir.rglob("test_*.py")
              if p.is_file()}
    duplicates = sorted({name for name in declared if declared.count(name) > 1})
    missing = sorted(set(declared) - actual)
    unclassified = sorted(actual - set(declared))
    if duplicates or missing or unclassified:
        raise ValueError(f"Test suite manifest mismatch: duplicates={duplicates}; "
                         f"missing={missing}; unclassified={unclassified}")


def load_suite(group: str, test_dir: Path = TEST_DIR) -> unittest.TestSuite:
    validate_groups(test_dir)
    loader = unittest.TestLoader()
    if group == "all":
        return loader.discover(str(test_dir))
    if group not in GROUPS:
        raise ValueError(f"Unknown suite: {group}")
    suite = unittest.TestSuite()
    for module in GROUPS[group]:
        selected = loader.discover(str(test_dir), pattern=module)
        if not selected.countTestCases():
            raise ValueError(f"No tests discovered in {module}")
        suite.addTests(selected)
    return suite


def main(argv=None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("suite", nargs="?", default="all",
                        choices=(*GROUPS, "all"))
    parser.add_argument("--list", action="store_true",
                        help="List and validate module groups without importing tests")
    parser.add_argument("-v", "--verbose", action="store_true")
    args = parser.parse_args(argv)
    try:
        if args.list:
            validate_groups()
            for group, modules in GROUPS.items():
                print(f"{group}: {len(modules)} modules")
                for module in modules:
                    print(f"  {module}")
            return 0
        suite = load_suite(args.suite)
        count = suite.countTestCases()
        if not count:
            raise ValueError("Empty test suite")
        print(f"BlackChpok IDE: {args.suite} | {count} tests", flush=True)
        result = unittest.TextTestRunner(verbosity=2 if args.verbose else 1).run(suite)
        return 0 if result.wasSuccessful() else 1
    except (ValueError, ImportError, OSError) as exc:
        print(f"Test suite error: {exc}", file=sys.stderr)
        return 2


if __name__ == "__main__":
    raise SystemExit(main())
