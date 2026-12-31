#!/usr/bin/env python3
"""Lines of Rust, counted from what git holds: python tools/count-lines.py REPO [FOLDER...]
Told apart: code, blank lines, comments; written by Studio or PHS (*_ui.rs, *_page.rs, *_part.rs, phs_site.rs) and tests."""
import subprocess, sys, re, collections
repo, only = sys.argv[1], sys.argv[2:]
files = subprocess.run(["git", "-C", repo, "-c", "core.quotepath=false", "ls-files", "-z", "--", *(only or ["."])], capture_output=True).stdout.decode().split("\0")
total, crates, by = collections.Counter(), set(), collections.defaultdict(collections.Counter)
for f in files:
    if f.endswith("Cargo.toml"):
        t = open(f"{repo}/{f}", encoding="utf-8").read()
        if "[package]" in t: crates.add(f)
    if not f.endswith(".rs"): continue
    t = open(f"{repo}/{f}", encoding="utf-8", errors="replace").read().splitlines()
    kind = "made by a program" if re.search(r"(_ui|_page|_part|phs_site)\.rs$", f) else "tests, examples" if re.search(r"(^|/)(tests|examples|benches)/", f) else "written"
    inside = False
    for l in t:
        s = l.strip(); c = "code"
        if inside: c = "comment"; inside = "*/" not in s
        elif not s: c = "blank"
        elif s.startswith("//"): c = "comment"
        elif s.startswith("/*"): c = "comment"; inside = "*/" not in s
        total[kind, c] += 1; by["/".join(f.split("/")[:2])][c] += 1
print(repo, *only, "|", len(crates), "crates |", sum(1 for f in files if f.endswith(".rs")), "files |", f"{sum(total.values()):,} lines")
for k in ("written", "tests, examples", "made by a program"):
    print(f"  {k:18}", "  ".join(f"{c} {total[k, c]:,}" for c in ("code", "comment", "blank")), f"  all {sum(total[k, c] for c in ('code', 'comment', 'blank')):,}")
