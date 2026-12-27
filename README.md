# Logisim-RS

Logisim-RS is a digital logic editor and simulator written in Rust. It reads and writes
Logisim-Evolution `.circ` files. The geometry and simulation behaviour of its
components come from the [Logisim-Evolution](https://github.com/logisim-evolution/logisim-evolution)
source, so existing circuits open, wire up and behave the same way.

![Logisim-RS, dark theme](docs/screenshot-dark.png)

The three goals of this rewrite:

| Goal | Where it stands |
|---|---|
| **Faster simulation** | A single-threaded event-driven engine works on bit-level nets. Splitters, tunnels and subcircuit boundaries are resolved before simulation starts, so they cost nothing while it runs. It is **10–20× faster** than Logisim-Evolution 4.1.0 on the benchmarks below, and large hierarchical designs need a few bytes per gate. |
| **Modern, snappier UI** | An immediate-mode GPU canvas (egui) with smooth zoom and pan, live wire colours, hover inspection of values, undo/redo, and dark and light themes. |
| **Better HDL/FPGA export** | The generated Verilog is readable and synthesizable, built from the bit-level netlist: one module per circuit, splitters as plain bit selects, meaningful signal names, ROMs as initialised arrays. Yosys checked it on 126 circuits. |

## Quick start

```sh
# Editor (first build downloads and compiles the GUI dependencies)
cargo run --release -p logisim-app -- examples/counter4.circ

# Headless tools
cargo run --release -p logisim-cli -- table   examples/half_adder.circ
cargo run --release -p logisim-cli -- run     examples/counter4.circ --ticks 8
cargo run --release -p logisim-cli -- verilog examples/counter4.circ -o counter4.v
cargo run --release -p logisim-cli -- bench   some_design.circ            # until output "halt" = 1
cargo run --release -p logisim-cli -- analyze examples/full_adder.circ     # minimized expressions
cargo run --release -p logisim-cli -- synth   exprs.txt -o logic.circ      # "y = a b + c'" → circuit
cargo run --release -p logisim-cli -- test    examples/full_adder.circ examples/full_adder.test.txt

# Editor binary, without opening a window
cargo run --release -p logisim-app -- examples/counter4.circ --export counter4.svg   # or .png [--scale 3]
cargo run --release -p logisim-app -- examples/counter4.circ --test examples/counter4.test.txt  # opens with results
```

On Linux you need the usual X11/Wayland libraries, which any desktop already has.
Open and save dialogs use the XDG desktop portal.

### Editor basics

| Action | How |
|---|---|
| Place a component | Click it in the left palette, then click on the canvas (Esc stops placing) |
| Draw a wire | Drag from any port or wire end (Select tool), or use the Wire tool |
| Flip an input pin | Poke tool (Ctrl+1) and click the bit, or double-click the pin in Select mode |
| Pan / zoom | Right- or middle-drag, scroll / Ctrl+scroll or pinch; Ctrl+0 zooms to fit |
| Rotate | R or the arrow keys, for the selection or the component being placed |
| Gate inputs | Digits 2–9 with a gate selected |
| Clock | Space ticks once; Ctrl+K runs and pauses at the frequency in the toolbar |
| Verilog | Ctrl+E opens the generated code, which you can copy or save as `.v` |
| Undo / redo | Ctrl+Z / Ctrl+Y |
| Subcircuits | Your other circuits appear under **This project** in the palette. Double-click an instance to see its values inside; Esc or the path bar goes back up |
| RAM / ROM | Poke one (or **Edit contents…** in its properties) to open the hex editor. Type hex digits; arrows move; Open/Save use Logisim's `v2.0 raw` format |
| Button / DIP switch | Poke tool: hold the mouse on a button; click a switch to flip it |
| Analysis | **Analyze** in the toolbar shows the truth table and minimized expressions. Edit the table or type expressions, then **Build circuit** |
| Keyboard component | Poke it (it gets a blue outline), then type: letters, Enter and Backspace go into its buffer. Esc or clicking elsewhere stops typing |
| Timing diagram | **Simulate → Timing diagram…** records the labelled pins and the clocks at every tick or input change. Choose signals under **Signals…**, drag or scroll to move along, Ctrl+scroll to zoom, hover to read values, **Export VCD…** for GTKWave and other viewers |
| Test vectors | **Project → Test vector…** loads a Logisim test-vector file and runs it against the circuit; failed cells show the value the circuit produced. **Run** re-runs after edits |
| Export image | **File → Export image…** saves the circuit as SVG or PNG, with its current values and theme |

Hover over any wire or port to see its value in binary, hex and decimal. Orange wires
mark bit-width conflicts. A red status line means the circuit is oscillating. Wires
attached to a component stretch to follow it when you move or rotate it.

| | |
|---|---|
| ![Inside a subcircuit instance](docs/inside-subcircuit.png) | ![Counter, ROM font, RAM, button and DIP switches](docs/memory-demo.png) |
| ![Combinational analysis](docs/analysis.png) | ![Wires stretching while a gate is dragged](docs/wire-stretch.png) |
| ![Timing diagram of the 4-bit counter](docs/timing-diagram.png) | ![Test vector results](docs/test-vector.png) |

## Workspace layout

```
crates/
  logisim-core   circuit model, Logisim geometry, netlist extraction, simulator   (no deps)
  logisim-circ   .circ reader/writer that keeps anything it does not understand
  logisim-hdl    Verilog generator
  logisim-cli    headless front end + example/fuzz/benchmark generators
  logisim-app    egui editor
scripts/
  difftest.py       compare truth tables with the real Logisim-Evolution (-tty table)
  verilog_check.py  check exported Verilog against the simulator with Yosys
  seqtest.py        compare clocked circuits tick by tick with Logisim-Evolution
  verilog_seqcheck.py  check exported Verilog of clocked circuits cycle by cycle (Yosys sat)
  tvtest.py         compare test-vector runs with Logisim-Evolution (-w)
  Dump.java         print every port position Logisim computes (geometry check)
examples/           half adder, full adder (subcircuits), 4-bit counter, memory demo,
                    I/O demo (keyboard → TTY, shift register → LED matrix, random digit),
                    a splitter test from Logisim's repo, and test vectors for two of them
```

How a design flows through the crates: the editable `Circuit` (components and wires) becomes
a `Netlist`. Wires connected to each other form *bundles*. Splitters and tunnels then merge
individual bits into single-bit *nets*. A `Design` flattens the subcircuit hierarchy from the
simulated circuit down, joining each instance's ports to the pins inside it, and remembers
the instance tree so the editor can show any instance's values. The `Simulator` drives the
nets with 0/1/Z/X values, using a unit delay per component as Logisim does. After an edit,
state (flip-flops, registers, RAM, pin values) is carried over by instance path and location.

## Supported components

Wiring: Pin (input/output, 1–64 bits), Constant, Clock (high/low/phase), Splitter
(all appearances, spacing and bit maps), Tunnel, Probe, Ground, Power, Bit Extender.
Gates: AND, OR, NAND, NOR, XOR, XNOR (2–64 inputs, 3 sizes, negated inputs, both XOR
behaviours), NOT, Buffer, Controlled Buffer, Controlled Inverter.
Plexers: Multiplexer, Demultiplexer, Decoder (1–5 select bits, enable, three-state and
disabled-output options), Priority Encoder, Bit Selector.
Arithmetic: Adder, Subtractor, Multiplier, Divider, Negator, Comparator (two's complement or
unsigned), Shifter (logical, arithmetic, rotate).
Memory: D, T, J-K and S-R flip-flops, Register, Counter (all goal behaviours), Shift
Register (1–64 stages, parallel load), Random Generator (Logisim 4.1.0's sequence for a
given seed), ROM, RAM (separate, bidirectional and bus-controlled data, edge or level
trigger, async read, clear pin, multi-word lines of 2/4/8 words with line enables and
misaligned access, byte enables). Flip-flops, registers and counters have both appearances
and edge or level triggers.
I/O: Button, DIP Switch, LED, 7-Segment Display (separate or bus inputs, active low), Hex
Digit Display, Keyboard (type into it in the editor), TTY, LED Matrix (column, row and
select inputs, persistence, three dot shapes). Base: Text.
Subcircuits: classic, Logisim-Evolution (including fixed box width), Holy Cross and custom
(`<appear>`) appearances, nested to any depth.

Any other component still loads. It is drawn as a dashed placeholder, it is not simulated,
and it is saved back unchanged, together with the other elements Logisim writes
(`<options>`, `<toolbar>`, library tool defaults). Such files still open correctly in
Logisim-Evolution.

## How it was checked

* **Differential testing against Logisim-Evolution 4.1.0.** `fuzz_gen` builds random
  combinational circuits that use every combinational component in every orientation, size
  and attribute combination, plus random subcircuits in every appearance. `difftest.py`
  compares the full truth tables against `java -jar logisim-evolution.jar -tty table`.
  Result: **all identical** — 120 from milestone 2, 190 from milestone 1, and 50 more
  that use ROMs with multi-word lines.
* **Port geometry.** `gallery_gen` places 510 variants of every component, including
  flip-flops, counters, shift registers, every RAM/ROM line and byte-enable layout, TTY,
  LED matrix, keyboard and subcircuits in all appearances and facings.
  `scripts/Dump.java` loads the same file in Logisim and prints every port position:
  all 510 match exactly.
* **Clocked circuits.** `seq_gen` builds random circuits with flip-flops, registers,
  counters, shift registers, random generators and RAM (including line and byte-enable
  modes), and `seqtest.py` compares every output after every tick with Logisim:
  **118 / 120 identical** for the new sets. The 2 that differ do so only before the first
  clock edge, where a RAM output reads "undefined" in Logisim-RS and "error" in Logisim.
  `vtest_gen` adds 14 directed tests of the new memories; all 14 match.
* **Test vectors.** `tvtest.py` writes random test vectors (all number formats, don't-care
  bits, `<DC>`, sets and sequences) and compares every reported failure with Logisim's
  `-w` option: **30 / 30** combinational circuits identical, including the files both
  reject. For clocked circuits **38 / 44** are identical; all differences are on the
  first row after a reset in circuits with RAM, where Logisim leaves the RAM output
  undefined and Logisim-RS shows the cleared memory.
* **Verilog.** `verilog_check.py` synthesizes the exported modules with Yosys and evaluates
  every truth-table row: **253 / 256 match** the simulator. The exceptions pass a floating
  (Z) signal into logic, which hardware can't represent. `verilog_seqcheck.py` runs
  clocked designs cycle by cycle with Yosys `sat -seq`: the 14 directed memory tests all
  match, and 73 of 79 random designs do; the rest differ only in undefined start-up values.
* **Analysis.** Circuits built from expressions give the same truth table in Logisim.
* **Unit tests.** `cargo test --workspace` runs 30 tests, including a VCD round trip.

```sh
cargo run --release -p logisim-cli --example fuzz_gen -- /tmp/fuzz 50
python3 scripts/difftest.py logisim-evolution-4.1.0-all.jar target/release/logisim-cli /tmp/fuzz/*.circ
python3 scripts/verilog_check.py target/release/logisim-cli /tmp/fuzz/*.circ    # needs yosys
```

### Benchmarks

The test design is N independent W-bit counters (register + adder) sharing one clock,
running until a `halt` output fires (`cargo run --example bench_gen`). Logisim-Evolution ran
with `-tty speed`. Both ran on the same 2-core cloud VM.

| Design | Ticks | Logisim-Evolution 4.1.0 | Logisim-RS | Speed-up |
|---|---|---|---|---|
| 32 × 12-bit counters | 8,189 | 22.7 k ticks/s | 455 k ticks/s | 20× |
| 64 × 16-bit counters | 131,069 | 22.6 k ticks/s | 226 k ticks/s | 10× |

### Memory and CPU use

`hier_bench_gen` builds gate-level designs from nested subcircuits: N 8-bit counters,
each made of eight full-adder instances. Best of several runs on the same 2-core VM:

| Design | Milestone 2 | Now | |
|---|---|---|---|
| 1,024 counters (≈41 k gates, 9,216 instances), 2,000 ticks | 12.6 s, 232 MB | 1.5–2.4 s, 19 MB | 5–8× faster, 12× less memory |
| 4,096 counters (≈164 k gates, 36,864 instances), 200 ticks | 7.6 s, 915 MB | 1.3 s, 66 MB | 6× faster, 14× less memory |
| RAM with a 24-bit address, written at the top address | 131 MB | 13 MB | 10× less memory |
| Editor, 4 Hz clock running (software rendering) | 169 % CPU | 18 % CPU | redraws only when a tick is due |

How:

* **Shared attributes.** Every instance of a component points at one copy of its
  settings, instead of copying labels and other strings into each instance (and again on
  every evaluation).
* **Only what simulates is stored.** Tunnels, splitters, displays and the pins inside
  subcircuits have no runtime entry; their values are read straight from the nets.
  Gates carry no state slot, and only ports that drive a net keep a "driven value".
* **Flat tables.** Ports, nets per port, and the drivers and readers of each net live in
  a few large arrays instead of millions of small lists, built in place without
  temporary copies.
* **Incremental inputs.** Multi-bit inputs (an adder's operands, a register's data) are
  kept up to date bit by bit as nets change, so evaluating a component no longer rebuilds
  its inputs from individual bits. Outputs that would not change anything are dropped
  before they become events.
* **Sparse memories.** ROM/RAM contents are stored in 4,096-word pages, allocated only
  where something is written, each page in the narrowest integer type that holds its
  values (one byte per word for an 8-bit RAM).
* **Editor.** While the clock runs, the window redraws when the next tick is due instead
  of continuously, draws only the wires on screen, and works out wire junctions once per
  edit rather than every frame. After an edit, simulation state is matched to the new
  design instance by instance rather than through per-component path copies.

Every change was checked by running the previous version and this one on 283 test
circuits (truth tables and 80-tick traces): all outputs are identical.

## Known differences from Logisim-Evolution 4.1.0

* The unsigned Divider in 4.1.0 sign-extends its inputs (fixed in Logisim's main branch).
  Logisim-RS follows the fixed behaviour. The Multiplier's "signed × unsigned" mode and
  the RAM's bus-controlled mode also come from the main branch.
* Before the first clock edge, a synchronous RAM's output, and a counter that depends on
  it, can read "undefined" where Logisim shows "error".
* In a test vector, the first row after a reset can show a RAM's cleared contents where
  Logisim reports an undefined output.
* The Random Generator reproduces Logisim 4.1.0's sequence. Newer Logisim versions use a
  different generator, so their sequences differ. A seed of 0 picks a time-based seed in
  both.
* Joystick and the FPGA board components (buttons, switches, LEDs and displays tied to
  board pins) are not simulated yet; they load, show as placeholders and save unchanged.
* In exported Verilog, a Keyboard, TTY or LED Matrix becomes ports of the top module,
  so it can be wired to real hardware or a testbench.

## Roadmap

1. **Editor.** Time-travel stepping (scrub back through the timing diagram), a custom
   appearance editor, label font and position editing, printing.
2. **More components.** Joystick and the FPGA board I/O components.
3. **Speed.** Levelised evaluation of combinational logic, word-level nets for wide buses,
   and parallel simulation of independent subcircuits.
4. **FPGA flow.** Board pin mapping and constraint export (XDC/PCF/QSF), a testbench
   generator, VHDL output, and a one-click Yosys/nextpnr build.
5. **Web.** egui already compiles to WebAssembly, so `logisim-app` can run in a browser
   with only file-access changes.

## License

GPL-3.0-or-later, like Logisim-Evolution, from which the component geometry and behaviour
are derived. See [LICENSE.md](LICENSE.md).
