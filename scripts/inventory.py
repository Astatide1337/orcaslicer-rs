#!/usr/bin/env python3
"""Regenerate port/inventory.tsv from the pristine reference checkout.

Every upstream first-party source file and every vendored or external
dependency has one row, so nothing leaves scope without a visible change.
Hand-maintained columns (status, rust, evidence) are preserved.

status: todo | partial | ported | verified | boundary | na
  ported   = all behaviour translated, not fully compared with the reference
  verified = compared with the reference; `evidence` names the test
  boundary = operating system, GPU or proprietary interface; see docs/DECISIONS.md
"""
import csv, os, pathlib, sys
ref = pathlib.Path(os.environ.get("ORCA_REFERENCE", os.path.expanduser("~/.local/share/orcaslicer-rs/reference")))
out = pathlib.Path(__file__).resolve().parent.parent / "port/inventory.tsv"
old = {}
if out.exists():
    old = {r["path"]: r for r in csv.DictReader(out.open(), delimiter="\t")}
ext = {".cpp", ".hpp", ".h", ".c", ".cc", ".mm", ".m", ".tcc", ".in"}
rows = []
for root in ("src", "tests"):
    for p in sorted((ref / root).rglob("*")):
        if p.is_file() and p.suffix in ext and "catch2" not in p.parts:
            rows.append((str(p.relative_to(ref)), len(p.read_bytes().splitlines())))
for root in ("deps_src", "deps"):
    for d in sorted((ref / root).iterdir()):
        if d.is_dir():
            n = sum(len(f.read_bytes().splitlines()) for f in d.rglob("*") if f.is_file() and f.suffix in ext)
            rows.append((f"{root}/{d.name}/", n))
for d in sorted((ref / "resources").iterdir()):
    rows.append((str(d.relative_to(ref)) + ("/" if d.is_dir() else ""), 0))
gone = set(old) - {p for p, _ in rows}
if gone:
    sys.exit(f"rows not in reference (baseline changed?): {sorted(gone)[:5]}")
with out.open("w", newline="") as f:
    w = csv.writer(f, delimiter="\t", lineterminator="\n")
    w.writerow(["path", "loc", "status", "rust", "evidence"])
    for p, n in rows:
        o = old.get(p, {})
        w.writerow([p, n, o.get("status") or "todo", o.get("rust") or "", o.get("evidence") or ""])
tot = {}
for p, n in rows:
    if p.startswith("src/"):
        s = old.get(p, {}).get("status") or "todo"
        tot[s] = tot.get(s, 0) + n
print({k: f"{v} loc" for k, v in sorted(tot.items())}, "of", sum(tot.values()), "first-party loc")
