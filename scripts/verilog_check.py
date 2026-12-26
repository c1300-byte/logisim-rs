#!/usr/bin/env python3
"""Check exported Verilog against the Logisim-RS simulator using Yosys.

For each .circ: export Verilog, synthesize it with Yosys, then evaluate every
truth-table row with `eval` and compare against `logisim-cli table`.

usage: verilog_check.py LOGISIM_CLI FILE.circ...   (needs `yowasp-yosys` or `yosys`)
"""
import re, shutil, subprocess, sys, tempfile, os

yosys = shutil.which("yosys") or shutil.which("yowasp-yosys")
cli, files = sys.argv[1], sys.argv[2:]
fails = 0
for f in files:
    tab = subprocess.run([cli, "table", f], capture_output=True, text=True).stdout.split("\n")
    head = tab[0].split("\t")
    rows = [r.split("\t") for r in tab[1:] if r]
    with tempfile.TemporaryDirectory() as d:
        v = os.path.join(d, "m.v")
        subprocess.run([cli, "verilog", f, "-o", v], check=True, capture_output=True)
        src = open(v).read()
        header = re.findall(r"^module \w+ \((.*?)\);", src, re.M | re.S)[-1]
        nin = len(re.findall(r"^\s*input\b", header, re.M))
        ins, outs = head[:nin], head[nin:]
        top = re.findall(r"^module (\w+)", open(v).read(), re.M)[-1]
        script = ["read_verilog m.v", f"hierarchy -top {top}", "proc", "flatten", "memory", "opt_clean"]
        for r in rows:
            sets = " ".join(f"-set {n} {int(val, 2)}" for n, val in zip(head, r) if n in ins)
            script.append(f"eval {sets} " + " ".join(f"-show {o}" for o in outs))
        script.append(f"synth -top {top}")
        ys = os.path.join(d, "s.ys")
        open(ys, "w").write("\n".join(script))
        res = subprocess.run([yosys, "-s", "s.ys"], capture_output=True, text=True, cwd=d)
        if res.returncode:
            fails += 1
            print(f"YOSYS ERROR {f}: {(res.stderr + res.stdout).strip()[-400:]}")
            continue
        got = re.findall(r"\\(\w+) = (\d+)'([01xz]+)", res.stdout)
    # Yosys prints each eval's outputs in its own order: compare by name, row by row
    bad = []
    k = len(outs)
    chunks = [dict((n, val) for n, _, val in got[i:i + k]) for i in range(0, len(got), k)] if k else [{} for _ in rows]
    for r, g in zip(rows, chunks):
        for n, val in zip(head, r):
            if n in outs and set(val) <= {"0", "1"} and (n not in g or val.zfill(len(g[n])) != g[n]):
                bad.append((n, val, g.get(n)))
    if len(chunks) != len(rows) or bad:
        fails += 1
        print(f"MISMATCH {f}: {len(chunks)}/{len(rows)} rows, first diffs {bad[:3]}")
    else:
        print(f"ok       {f} ({len(rows)} rows)")
print(f"{len(files) - fails}/{len(files)} match")
sys.exit(1 if fails else 0)
