"""Expose stalled unittest stacks in CI without changing test verdicts."""
from __future__ import annotations

import faulthandler

import run_tests


def main(argv=None, *, timeout=120):
    # Tracebacks are diagnostics only: never exit successfully or terminate a
    # slow test here. The existing CI job timeout remains the hard deadline.
    faulthandler.dump_traceback_later(timeout, repeat=True)
    try:
        return run_tests.main(argv)
    finally:
        faulthandler.cancel_dump_traceback_later()


if __name__ == "__main__":
    raise SystemExit(main())
