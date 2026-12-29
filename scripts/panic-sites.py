#!/usr/bin/env python3
"""Hold panic-prone sites in production code to a baseline: the counts may fall, never rise.

    python3 scripts/panic-sites.py            # check every budget (the gate)
    python3 scripts/panic-sites.py --code     # check one: --diff, --code, --code-tui or --sql
    python3 scripts/panic-sites.py --update   # write the current counts as the new baselines (or only the named one)

Counts clippy's `unwrap_used`, `expect_used`, `panic`, `unreachable` and `string_slice` over production
libraries and binaries (tests excluded), each site once. Linux only: counts include platform code.
Every site belongs to one budget, by the crate its file is in: code-core and code-gui to Lenz Code's, code-tui to
its terminal adapter's, sql-core, sql-gui and sql-tui to Lenz SQL's, and every other crate (the shared Content, GPUI
and Engine among them) to Lenz Diff's. One clippy run over the workspace serves all four.
"""
import json, pathlib, subprocess, sys

LINTS = ["unwrap_used", "expect_used", "panic", "unreachable", "string_slice"]
BASELINE = pathlib.Path(__file__).with_name("panic-sites.txt")

# The crates that own a budget of their own; Diff's holds the rest.
OWNERS = {"code": ("code-core", "code-gui"), "code-tui": ("code-tui",), "sql": ("sql-core", "sql-gui", "sql-tui")}
BUDGETS = ("diff", *OWNERS)

def owner(file: str) -> str:
    return next((budget for budget, crates in OWNERS.items() if file.startswith(tuple(f"crates/{c}/" for c in crates))), "diff")

def current() -> dict[str, dict[str, int]]:
    cmd = ["cargo", "clippy", "--locked", "--workspace", "--lib", "--bins", "--message-format=json", "--"]
    cmd += [f"-Wclippy::{lint}" for lint in LINTS]
    out = subprocess.run(cmd, stdout=subprocess.PIPE, text=True, check=True).stdout
    sites = {budget: {lint: set() for lint in LINTS} for budget in BUDGETS}
    for line in out.splitlines():
        msg = json.loads(line).get("message") or {}
        lint = ((msg.get("code") or {}).get("code") or "").removeprefix("clippy::")
        if lint in LINTS:
            span = next(s for s in msg["spans"] if s["is_primary"])
            sites[owner(span["file_name"])][lint].add((span["file_name"], span["line_start"], span["column_start"]))
    return {budget: {lint: len(found) for lint, found in lints.items()} for budget, lints in sites.items()}

def baseline_path(budget: str) -> pathlib.Path:
    return BASELINE if budget == "diff" else BASELINE.with_name(f"panic-sites-{budget}.txt")

def main() -> int:
    unknown = set(sys.argv[1:]) - {"--update", *(f"--{budget}" for budget in BUDGETS)}
    if unknown:
        print(f"unknown argument: {', '.join(sorted(unknown))}", file=sys.stderr)
        return 2
    named = [budget for budget in BUDGETS if f"--{budget}" in sys.argv] or BUDGETS
    counts = current()
    failed = fell = False
    for budget in named:
        path = baseline_path(budget)
        if "--update" in sys.argv:
            path.write_text("".join(f"{lint} {n}\n" for lint, n in counts[budget].items()))
            print(f"wrote {path}")
            continue
        baseline = {k: int(v) for k, v in (line.split() for line in path.read_text().splitlines() if line.strip())}
        for lint, n in counts[budget].items():
            allowed = baseline.get(lint, 0)
            failed |= n > allowed
            fell |= n < allowed
            print(f"{budget:8} {lint:14} {n:4} (baseline {allowed}) {'over' if n > allowed else 'ok'}")
    if failed:
        print("New panic-prone sites: handle the error, or prove the invariant in a comment and raise the baseline.")
    elif fell:
        print("Counts fell: lower the baseline with --update.")
    return 1 if failed else 0

if __name__ == "__main__":
    sys.exit(main())
