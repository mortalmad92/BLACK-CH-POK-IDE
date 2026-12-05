"""Bounded, read-only visual projection of the existing ActivityLedger.

No raw prompt, arguments, command, path, result, call ID or model prose is
retained here. Marks represent observed tool records, not verified project
quality, model reasoning, dependencies or network traffic.
"""
from dataclasses import dataclass

MAX_RECORDS = 200
MAX_MARKS = 12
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
class ActivityView:
    retained: int
    succeeded: int
    failed: int
    pending: int
    marks: tuple[ActivityMark,...]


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
    return ActivityView(len(records),succeeded,failed,pending,tuple(marks))
