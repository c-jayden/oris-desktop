#!/usr/bin/env python3
"""Validate audited entry coverage; this is not a behavioral acceptance test."""

import argparse
import json
from pathlib import Path
import re


def names(path):
    return set(re.findall(r"pub\s+(?:async\s+)?fn\s+(\w+)\s*\(", path.read_text()))


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--baseline-commands", required=True)
    parser.add_argument("--output", required=True)
    args = parser.parse_args()
    root = Path(__file__).resolve().parent.parent
    audit = json.loads(
        (root / "docs/service-refactor/action-effects.json").read_text()
    )["actions"]
    baseline = names(Path(args.baseline_commands))
    current = names(root / "src-tauri/src/app/commands.rs")
    service = set(
        re.findall(
            r'"([a-z_.]+)"',
            (root / "src-tauri/src/control/dispatch.rs")
            .read_text()
            .split("pub async fn invoke", 1)[0],
        )
    )
    assert baseline <= current, sorted(baseline - current)
    assert baseline <= set(audit), sorted(baseline - set(audit))
    audited_service = {
        name for name, value in audit.items() if value["entry"] == "service"
    }
    assert service == audited_service, (
        sorted(service - audited_service),
        sorted(audited_service - service),
    )
    for name, value in audit.items():
        assert value["boundary"] and value["effect"] and value["evidence"], name
        for evidence in value["evidence"]:
            assert (root / evidence).is_file(), evidence
    report = {
        "checks": {
            "all_imported_gui_entry_names_retained": True,
            "all_imported_entries_have_explicit_effect_audit": True,
            "all_current_dispatch_entries_classified_without_default_fallback": True,
            "all_audit_evidence_paths_exist": True,
        },
        "counts": {
            "baseline_entries": len(baseline),
            "current_gui_entries": len(current),
            "service_dispatch_entries": len(service),
            "audit_entries": len(audit),
        },
        "limits": [
            "Coverage of a manually reviewed action/effect register, not runtime proof for every native/provider action.",
            "Atomicity/resource-lineage failure cases are tested separately; paid model/device/session/permission acceptance remains separate.",
        ],
    }
    Path(args.output).write_text(json.dumps(report, indent=2) + "\n")
    print(json.dumps(report, indent=2))


if __name__ == "__main__":
    main()
