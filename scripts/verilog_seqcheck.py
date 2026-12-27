#!/usr/bin/env python3
"""Check exported Verilog of clocked circuits against the simulator, cycle by cycle.

Yosys's `sat -seq` steps every flip-flop once per time step, so this only fits
circuits with one plain clock (high = low = 1 tick) and rising edges only — make
them with `SEQ_RISING_ONLY=1 cargo run --example seq_gen -- DIR N SEED`.
Step t of the solver is compared with the simulator after t-1 rising edges
(tick 2t-2). Values the simulator shows as undefined are skipped.

usage: verilog_seqcheck.py LOGISIM_CLI STEPS FILE.circ...
"""
import os, re, subprocess, sys, tempfile

cli, steps, files = sys.argv[1], int(sys.argv[2]), sys.argv[3:]
fails = 0
skipped = 0
for f in files:
    rs = subprocess.run([cli, "run", f, "--ticks", str(2 * steps)], capture_output=True, text=True).stdout.splitlines()
    head = rs[0].split("\t")[1:]
    rows = {int(r.split("\t")[0]): r.split("\t")[1:] for r in rs[1:] if r}
    with tempfile.TemporaryDirectory() as d:
        gen = subprocess.run([cli, "verilog", os.path.abspath(f), "-o", os.path.join(d, "m.v")], check=True, capture_output=True, text=True)
        if "driven by both" in gen.stderr:
            # two outputs fight over one net: 4-state behaviour Verilog can't express
            print(f"skip     {f} (conflicting drivers)")
            skipped += 1
            continue
        top = re.findall(r"^module (\w+)", open(os.path.join(d, "m.v")).read(), re.M)[-1]
        show = " ".join(f"-show {n}" for n in head)
        script = ["read_verilog m.v", f"hierarchy -top {top}", "proc", "flatten", "memory", "async2sync", "opt_clean",
                  f"sat -seq {steps} -set-init-undef -enable_undef {show}"]
        open(os.path.join(d, "s.ys"), "w").write("\n".join(script) + "\n")
        res = subprocess.run(["yowasp-yosys", "-s", "s.ys"], cwd=d, capture_output=True, text=True)
    got = {}
    for t, name, bits in re.findall(r"^\s+(\d+) \\(\w+)\s+\S+\s+\S+\s+([01xz]+)\s*$", res.stdout, re.M):
        got[(int(t), name)] = bits
    if not got:
        fails += 1
        print(f"YOSYS ERROR {f}: {res.stdout[-400:]}{res.stderr[-400:]}")
        continue
    bad = []
    for t in range(1, steps + 1):
        row = rows.get(2 * t - 2)
        if row is None:
            continue
        for n, v in zip(head, row):
            if not set(v) <= {"0", "1"}:
                continue
            g = got.get((t, n))
            if g is None or g.zfill(len(v)) != v:
                bad.append((t, n, v, g))
    if bad:
        fails += 1
        print(f"MISMATCH {f}: {bad[:4]}")
    else:
        print(f"ok       {f}")
print(f"{len(files) - fails - skipped}/{len(files) - skipped} match ({skipped} skipped)")
sys.exit(1 if fails else 0)
