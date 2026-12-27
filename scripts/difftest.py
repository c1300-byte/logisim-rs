#!/usr/bin/env python3
"""Differential test: compare Logisim-RS truth tables with Logisim-Evolution's.

usage: difftest.py LOGISIM_JAR LOGISIM_CLI FILE.circ...
"""
import subprocess, sys

def table(cmd):
    out = subprocess.run(cmd, capture_output=True, text=True, timeout=300).stdout
    lines = [l.split() for l in out.splitlines() if l.strip() and not l.startswith(("Dec", "INFO", "WARN"))]
    head, rows = lines[0], lines[1:]
    return head, {tuple(r) for r in rows}

def canon(v):
    # Logisim prints wide values in hex (0x94); we print binary. Compare numerically.
    # A hex digit that isn't fully defined is printed as U or E; compare those by the
    # kinds of undefined bits they contain.
    if v.startswith("0x"):
        try:
            return int(v, 16)
        except ValueError:
            return "?" + "".join(sorted(set(v[2:]) & {"U", "E"}))
    if v and set(v) <= {"0", "1"}:
        return int(v, 2)
    if set(v) & {"U", "E"}:
        return "?" + "".join(sorted(set(v) & {"U", "E"}))
    return v

def normalise(head, rows, ins):
    idx = {n: i for i, n in enumerate(head)}
    order = sorted(head, key=lambda n: (n not in ins, n))
    return {tuple(canon(r[idx[n]]) for n in order) for r in rows}

jar, cli, files = sys.argv[1], sys.argv[2], sys.argv[3:]
fails = 0
for f in files:
    h1, r1 = table([cli, "table", f])
    h2, r2 = table(["java", "-Djava.awt.headless=true", "-jar", jar, "-tty", "table", f])
    ins = {n for n in h1 if n.startswith("i")}
    a, b = normalise(h1, r1, ins), normalise(h2, r2, ins)
    if sorted(h1) != sorted(h2) or a != b:
        fails += 1
        print(f"MISMATCH {f}: rs-only rows {sorted(a - b)[:3]} logisim-only rows {sorted(b - a)[:3]}")
    else:
        print(f"ok       {f} ({len(a)} rows)")
print(f"{len(files) - fails}/{len(files)} match")
sys.exit(1 if fails else 0)
