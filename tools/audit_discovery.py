"""Live Discovery acceptance probe, using the production anonymous transport.

Run from repository root: python -m tools.audit_discovery
No credentials or workspace data. Separate diagnostic session.
"""
import json
import time
from concurrent.futures import ThreadPoolExecutor, as_completed

from blackchpok_ide.web_ai import DreamApiPool
from blackchpok_ide.autonomous_migration import review_order
from blackchpok_ide.migration_telemetry import safe_label


def audit(pool):
    pool.maintain()
    rows = dict(pool.review_providers)
    results = []
    def review(name):
        row = rows[name]
        proof = pool.admission_proofs.get(name, {})
        record = {"provider": name, "endpoint": "https://" + row[1] + row[2],
                  "access": "protected-review" if name in pool.protected_providers else "reviewed-catalog",
                  "admission_probe": proof.get("probe", "catalog-only"),
                  "admission_model": safe_label(proof.get("model")),
                  "work_verified": False}
        try:
            answer, info = pool.consult("rust", "rust_review", provider=name)
            record.update(work_verified=True, model=safe_label(info["model"]),
                          seconds=round(info["seconds"], 2), checks=list(review_order(answer)))
        except Exception as exc:
            record["failure"] = safe_label(str(exc)) if type(exc).__name__ == "DreamApiError" else type(exc).__name__
        record["attempts"] = [{"model": safe_label(entry.get("model")), "result": safe_label(entry.get("result"))}
                              for entry in pool.review_attempts.get(name, [])]
        return record
    if rows:
        with ThreadPoolExecutor(max_workers=min(32, len(rows))) as executor:
            for future in as_completed([executor.submit(review, name) for name in rows]):
                results.append(future.result())
    return {"time_utc": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
            "search_queries": pool.discovery_queries, "search_successes": pool.discovery_successes,
            "search_hits": len(pool.candidates),
            "search_errors": pool.discovery_errors,
            "documentation_checked": pool.documentation_checked,
            "documentation_successes": pool.documentation_successes,
            "documentation_errors": pool.documentation_errors,
            "documentation_sources": pool.documentation_sources,
            "directories": pool.directory_results,
            "endpoint_candidates": [v[len("endpoint:"):] for v in pool.candidates if v.startswith("endpoint:")],
            "pending": [{"name": key, "endpoint": "https://" + row[1] + row[2],
                         "reason": pool.admission_reasons.get(key, "not-probed")}
                        for key, row in pool.pending_providers.items()],
            "protected_access": getattr(pool, "protected_checks", {}),
            "protected_failures": dict(pool.protected_reasons),
            "providers": sorted(results, key=lambda r: r["provider"]),
            "verified_work_count": sum(r["work_verified"] for r in results),
            "new_admission_and_work_count": sum(r["work_verified"] and r["admission_probe"] != "catalog-only" for r in results)}


if __name__ == "__main__":
    print(json.dumps(audit(DreamApiPool(migration_reviews=True)), ensure_ascii=True, indent=2))
