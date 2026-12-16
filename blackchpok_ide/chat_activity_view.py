# CHPOK-STABLE-REVIEW: 2026-12-13 | static-reviewed; runtime-tests=pending
# Scope: IDE-08 distinguish unknown outcomes from results, classify only explicit command records.
"""Bounded, read-only visual projection of the existing ActivityLedger.

No raw prompt, arguments, command, path, result, call ID or model prose is
retained here. Marks represent observed tool records, not verified project
quality, model reasoning, dependencies or network traffic.
"""
from dataclasses import dataclass

MAX_RECORDS = 200
MAX_MARKS = 12
CAPTURE_TOOLS = frozenset(("capture_screen", "capture_region", "crop_screenshot",
    "app_screenshot", "project_screenshot", "window_screenshot", "web_screenshot"))
CHECK_TOOLS = frozenset(("python_check", "self_diagnose", "web_audit", "web_responsive"))
CATEGORIES = {
    "read": frozenset(("read_file","list_dir","search_text","find_files",
                       "project_tree","request_context")),
    "code": frozenset(("write_file","edit_file","append_file","delete_file",
                       "apply_patch","rename_file")),
    "run": frozenset(("run_command","app_start","app_stop","app_restart",
                      "app_click","app_type","app_key","web_click","web_type")),
    "check": frozenset(("python_check","self_diagnose","web_audit",
                        "web_responsive","web_console","app_status")),
    "vision": frozenset(("capture_screen","capture_region","crop_screenshot",
                         "app_screenshot","project_screenshot","window_screenshot",
                         "web_screenshot","get_image_dimensions","get_screenshot_metadata",
                         "inspect_screenshot_regions","compare_screenshots")),
    "network": frozenset(("search_web","fetch_url","web_open","web_api",
                           "internet_status","git_remote_info","git_publish")),
}
TO_CATEGORY = {name: category for category,names in CATEGORIES.items() for name in names}


@dataclass(frozen=True)
class ActivityMark:
    number: int
    category: str
    state: str


@dataclass(frozen=True)
class OutcomeSummary:
    changed_files: int
    captures_reported: int
    checks_succeeded: int
    checks_failed: int
    commands_succeeded: int
    commands_failed: int
    source_passed: int = 0
    source_failed: int = 0
    source_unavailable: int = 0
    source_not_checked: int = 0


def result_group(row):
    """Classify an observed result, not an inferred artifact or test pass."""
    name=row.get("name")
    if type(name) is not str:
        return "other"
    if name in CAPTURE_TOOLS:
        return "captures"
    if name in CHECK_TOOLS:
        return "checks"
    if name in ("run_command","terminal_run") or (type(row.get("command")) is str and row["command"]):
        return "commands"
    if row.get("ok") is True and type(row.get("path")) is str and row["path"]:
        return "files"
    return "other"


def summarize_outcomes(rows):
    if not isinstance(rows,(list,tuple)):
        raise ValueError("Expected local activity ledger rows")
    paths=set()
    captures=checks_ok=checks_bad=commands_ok=commands_bad=0
    source_passed=source_failed=source_unavailable=source_not_checked=0
    for row in rows[-MAX_RECORDS:]:
        if not isinstance(row,dict):
            raise ValueError("Invalid activity record")
        status=row.get("ok")
        if status is None:
            continue
        if status is not True and status is not False:
            raise ValueError("Invalid tool outcome")
        path=row.get("path")
        if status is True and type(path) is str and path:
            paths.add(path)
        check=row.get("source_check")
        source_passed+=check=="passed"
        source_failed+=check=="failed"
        source_unavailable+=check=="unavailable"
        source_not_checked+=check=="not_checked"
        group=result_group(row)
        if group=="captures" and status is True:
            captures+=1
        elif group=="checks":
            checks_ok+=status is True
            checks_bad+=status is False
        elif group=="commands":
            commands_ok+=status is True
            commands_bad+=status is False
    return OutcomeSummary(len(paths),captures,checks_ok,checks_bad,commands_ok,commands_bad,
                          source_passed,source_failed,source_unavailable,source_not_checked)


@dataclass(frozen=True)
class ActivityView:
    retained: int
    succeeded: int
    failed: int
    pending: int
    marks: tuple[ActivityMark,...]
    outcomes: OutcomeSummary


def project_activity(rows):
    """Project only the latest bounded ledger records, in their stored order."""
    if not isinstance(rows,(list,tuple)):
        raise ValueError("Expected local activity ledger rows")
    records=rows[-MAX_RECORDS:]
    succeeded=failed=pending=0
    marks=[]
    for number,row in enumerate(records,1):
        if not isinstance(row,dict):
            raise ValueError("Invalid activity record")
        status=row.get("ok")
        if status is True:
            state="success"
            succeeded+=1
        elif status is False:
            state="failed"
            failed+=1
        elif status is None:
            state="pending"
            pending+=1
        else:
            raise ValueError("Invalid tool outcome")
        if number>len(records)-MAX_MARKS:
            name=row.get("name")
            category=TO_CATEGORY.get(name,"other") if type(name) is str else "other"
            marks.append(ActivityMark(number,category,state))
    return ActivityView(len(records),succeeded,failed,pending,tuple(marks),summarize_outcomes(records))

def activity_to_meta(view):
    """Serialize only the bounded, redacted projection, not ledger records."""
    from dataclasses import asdict
    if not isinstance(view, ActivityView):
        raise ValueError("Expected activity view")
    return {"version": 1, **asdict(view), "marks": [asdict(mark) for mark in view.marks]}


def activity_from_meta(data):
    """Decode inert historical data; malformed metadata never becomes a widget."""
    if not isinstance(data, dict) or type(data.get("version")) is not int or data["version"] != 1:
        return None
    def count(value):
        if type(value) is not int or not 0 <= value <= MAX_RECORDS:
            raise ValueError("Invalid count")
        return value
    try:
        retained, succeeded, failed, pending = (count(data[key]) for key in
            ("retained", "succeeded", "failed", "pending"))
        if not retained or succeeded + failed + pending != retained:
            return None
        raw = data["marks"]
        if not isinstance(raw, list) or len(raw) != min(retained, MAX_MARKS):
            return None
        marks = []
        for number, mark in enumerate(raw, retained - len(raw) + 1):
            if (not isinstance(mark, dict) or type(mark.get("number")) is not int
                    or mark["number"] != number
                    or mark.get("category") not in (*CATEGORIES, "other")
                    or mark.get("state") not in ("success", "failed", "pending")):
                return None
            marks.append(ActivityMark(number, mark["category"], mark["state"]))
        for state, total in (("success", succeeded), ("failed", failed), ("pending", pending)):
            if sum(mark.state == state for mark in marks) > total:
                return None
        raw_outcomes = data["outcomes"]
        if not isinstance(raw_outcomes, dict):
            return None
        outcomes = OutcomeSummary(**{key: count(raw_outcomes[key])
                                     for key in OutcomeSummary.__dataclass_fields__})
        if (outcomes.changed_files > succeeded or outcomes.captures_reported > succeeded
                or outcomes.checks_succeeded + outcomes.commands_succeeded > succeeded
                or outcomes.checks_failed + outcomes.commands_failed > failed
                or sum((outcomes.source_passed, outcomes.source_failed,
                        outcomes.source_unavailable, outcomes.source_not_checked)) > succeeded + failed):
            return None
        return ActivityView(retained, succeeded, failed, pending, tuple(marks), outcomes)
    except (KeyError, TypeError, ValueError):
        return None

