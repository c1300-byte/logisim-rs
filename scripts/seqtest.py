#!/usr/bin/env python3
"""Differential test for clocked circuits: run until the `halt` output is 1 in both
Logisim-Evolution (`-tty table`) and Logisim-RS (`logisim-cli run`), and compare the
sequence of output rows (consecutive duplicates removed, as Logisim prints them).

usage: seqtest.py LOGISIM_JAR LOGISIM_CLI FILE.circ...
"""
import subprocess, sys

def canon(v):
    if v.startswith("0x"):
        return int(v, 16)
    if v and set(v) <= {"0", "1"}:
        return int(v, 2)
    return v

def dedupe(rows):
    out = []
    for r in rows:
        if not out or out[-1] != r:
            out.append(r)
    return out

jar, cli, files = sys.argv[1], sys.argv[2], sys.argv[3:]
fails = 0
for f in files:
    rs = subprocess.run([cli, "run", f], capture_output=True, text=True, timeout=300).stdout.splitlines()
    head = rs[0].split("\t")[1:]
    keep = [i for i, h in enumerate(head) if h != "halt"]
    rs_rows = dedupe([tuple(canon(r.split("\t")[1:][i]) for i in keep) for r in rs[1:] if r])
    le = subprocess.run(["java", "-Djava.awt.headless=true", "-jar", jar, "-tty", "table", f], capture_output=True, text=True, timeout=300).stdout.splitlines()
    # Logisim prints no header here; columns are the non-halt outputs in canonical order,
    # which is also the order logisim-cli uses.
    le_rows = dedupe([tuple(canon(v.replace(" ", "")) for v in l.split("\t")) for l in le if l.strip()])
    if rs_rows != le_rows:
        fails += 1
        n = next((i for i, (a, b) in enumerate(zip(rs_rows, le_rows)) if a != b), min(len(rs_rows), len(le_rows)))
        print(f"MISMATCH {f}: first difference at change #{n}: rs={rs_rows[n] if n < len(rs_rows) else None} logisim={le_rows[n] if n < len(le_rows) else None} ({[head[i] for i in keep]})")
    else:
        print(f"ok       {f} ({len(rs_rows)} distinct states)")
print(f"{len(files) - fails}/{len(files)} match")
sys.exit(1 if fails else 0)
