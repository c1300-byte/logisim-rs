#!/usr/bin/env python3
"""Differential test of test-vector runs: Logisim-RS vs Logisim-Evolution.

For each circuit, writes a random test vector (inputs driven with random values in
binary, hex, decimal and negative forms; expected outputs random, partly `x` or <DC>,
some rows grouped with <set>/<seq>) and compares every reported failure (row, pin and
computed value) from both tools.

usage: tvtest.py LOGISIM_JAR LOGISIM_CLI [--seq] FILE.circ...
Logisim's -w option opens a window, so run under a display (e.g. Xvfb, DISPLAY=:99).
"""
import random, re, subprocess, sys, xml.etree.ElementTree as ET

def pins(path):
    root = ET.parse(path).getroot()
    main = root.find("main").get("name")
    circ = next(c for c in root.findall("circuit") if c.get("name") == main)
    out = []
    for comp in circ.findall("comp"):
        if comp.get("name") != "Pin":
            continue
        a = {x.get("name"): x.get("val") for x in comp.findall("a")}
        if not a.get("label"):
            continue
        out.append((a["label"], int(a.get("width", "1")), a.get("output") == "true" or a.get("type") == "output"))
    return main, out

def fmt_in(w, rng):
    v = rng.getrandbits(w)
    k = rng.randrange(4)
    if k == 0:
        return format(v, f"0{w}b")
    if k == 1:
        return "0x" + format(v, "x")
    if k == 2 and w > 1:
        s = v - (1 << w) if v >= 1 << (w - 1) else v
        if len(str(s)) != w:
            return str(s)
    return format(v, f"0{w}b") if w == 1 else "0b" + format(v, "b")

def fmt_out(w, rng):
    k = rng.randrange(10)
    if k == 0:
        return "<DC>"
    bits = "".join(rng.choice("01x" if k < 4 else "01") for _ in range(w))
    if bits.startswith("0x"):
        bits = "1" + bits[1:]  # would read as a hex prefix
    return bits

def vector(pl, rng, seq):
    cols = [f"{n}[{w}]" for n, w, _ in pl]
    lines = ["# generated", ("<set> <seq> " if seq else "") + " ".join(cols)]
    sets = []
    if seq:
        for s in range(1, 4):
            sets += [(s, q) for q in range(1, rng.randrange(4, 12))]
        sets = [(0, 0)] * 2 + sets
    else:
        sets = [None] * 24
    for ss in sets:
        vals = [fmt_out(w, rng) if out else fmt_in(w, rng) for _, w, out in pl]
        lines.append((f"{ss[0]} {ss[1]} " if ss else "") + " ".join(vals))
    return "\n".join(lines) + "\n"

def canon(v):
    return v.replace(" ", "")

def logisim(jar, circ, main, vec):
    out = subprocess.run(["java", "-jar", jar, "-w", main, vec, circ],
                         stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, timeout=300).stdout
    fails, row, summary = set(), None, None
    for l in out.splitlines():
        m = re.match(r"Error on test vector (\d+)", l)
        if m:
            row = int(m.group(1))
            continue
        m = re.match(r"\s+(\S+) = (.+?) \(expected", l)
        if m and row is not None:
            fails.add((row, m.group(1), canon(m.group(2))))
        m = re.match(r"Passed: (\d+), Failed: (\d+)", l)
        if m:
            summary = (int(m.group(1)), int(m.group(2)))
    return fails, summary, out

def ours(cli, circ, vec):
    out = subprocess.run([cli, "test", circ, vec], capture_output=True, text=True, timeout=300).stdout
    fails, row, summary = set(), None, None
    for l in out.splitlines():
        m = re.match(r"row (\d+)", l)
        if m:
            row = int(m.group(1))
            continue
        m = re.match(r"\s+(\S+) = (\S+) \(expected", l)
        if m:
            fails.add((row, m.group(1), m.group(2)))
        m = re.match(r"passed: (\d+), failed: (\d+)", l)
        if m:
            summary = (int(m.group(1)), int(m.group(2)))
    return fails, summary, out

def main():
    jar, cli, *files = sys.argv[1:]
    seq = "--seq" in files
    files = [f for f in files if f != "--seq"]
    ok = 0
    for i, f in enumerate(files):
        rng = random.Random(1000 + i)
        main_name, pl = pins(f)
        if not any(out for _, _, out in pl):
            print(f"{f}: no labelled outputs, skipped")
            continue
        vec = f[:-5] + ".tv.txt"
        open(vec, "w").write(vector(pl, rng, seq))
        a, sa, ra = logisim(jar, f, main_name, vec)
        b, sb, rb = ours(cli, f, vec)
        if a == b and sa == sb and sa is not None:
            ok += 1
        else:
            print(f"{f}: DIFF logisim={sa} ours={sb}")
            for d in sorted(a - b)[:5]:
                print("   only logisim:", d)
            for d in sorted(b - a)[:5]:
                print("   only ours:   ", d)
    print(f"{ok}/{len(files)} identical")

main()
