//! Event-driven simulator over the bit-level nets of a flattened `Design`.
//!
//! Every component has a propagation delay of one step. `propagate()` runs until
//! the circuit is stable (or flags an oscillation). Component behaviour follows
//! Logisim-Evolution's `propagate` methods.

use std::collections::HashMap;

use crate::circuit::{Circuit, Project};
use crate::component::MemLayout;
use crate::component::{Kind, PortDir, RamBus};
use crate::design::{Design, NO_COMP};
use crate::geom::Pt;
use crate::mem::MemImage;
use crate::netlist::{BundleId, NetId};
use crate::value::{mask, Bit, Value};

/// Give up on a propagation after this many steps (circuit is oscillating).
const MAX_STEPS: u32 = 20_000;

#[derive(Clone, Debug, PartialEq)]
pub enum CompState {
    None,
    Pin(Value),
    Clock(bool),
    FlipFlop {
        q: Bit,
        last_clk: Bit,
    },
    Register {
        q: Value,
        last_clk: Bit,
    },
    Counter {
        q: Value,
        last_clk: Bit,
    },
    Ram {
        mem: MemImage,
        last_clk: Bit,
    },
    Button(bool),
    Dip(u64),
    /// Ring buffer of stages: the oldest value (the output) is at `pos`.
    ShiftReg {
        vals: Vec<Value>,
        pos: usize,
        last_clk: Bit,
    },
    /// Logisim 4.1.0's 48-bit linear congruential generator.
    Random {
        cur: u64,
        value: i32,
        reset_val: u64,
        old_reset: Bit,
        last_clk: Bit,
    },
    /// Characters typed but not yet read (7-bit ASCII).
    Keyboard {
        buf: Vec<u8>,
        last_clk: Bit,
    },
    /// Finished rows, the number of them in use, and the row being written.
    Tty {
        done: Vec<String>,
        row: usize,
        cur: String,
        last_clk: Bit,
    },
    /// LED matrix cells (row-major, top row first) and the tick until which a cell
    /// that went dark keeps glowing.
    Matrix {
        grid: Vec<Bit>,
        persist_to: Vec<i64>,
    },
}

impl CompState {
    /// One cell of an LED matrix as seen at clock tick `tick`, with persistence.
    pub fn matrix_cell(&self, idx: usize, tick: u64) -> Bit {
        match self {
            CompState::Matrix { grid, persist_to } => {
                let b = grid.get(idx).copied().unwrap_or(Bit::Z);
                if b == Bit::Zero
                    && persist_to.get(idx).copied().unwrap_or(i64::MIN) - tick as i64 >= 0
                {
                    Bit::One
                } else {
                    b
                }
            }
            _ => Bit::Z,
        }
    }

    /// Rows of a TTY screen, top to bottom, and the cursor (row, column).
    pub fn tty_lines(&self, rows: usize) -> (Vec<String>, (usize, usize)) {
        match self {
            CompState::Tty { done, row, cur, .. } => {
                let mut out: Vec<String> = Vec::with_capacity(rows);
                for i in 0..rows {
                    if i < *row {
                        out.push(done[i].clone());
                    } else if i == *row {
                        out.push(cur.clone());
                    } else {
                        out.push(String::new());
                    }
                }
                (out, (*row, cur.chars().count()))
            }
            _ => (vec![String::new(); rows], (0, 0)),
        }
    }
}

const LCG_MULT: u64 = 0x5_DEEC_E66D;
const LCG_MASK: u64 = (1 << 48) - 1;

/// Seed of a random generator: the attribute, or the time when it is 0.
fn random_seed(seed: i64, avoid: u64) -> u64 {
    let s = seed as i32 as i64 as u64;
    if s != 0 {
        return s;
    }
    let ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(1);
    let mut r = (ms ^ LCG_MULT) & LCG_MASK;
    if r == avoid {
        r = (r + LCG_MULT) & LCG_MASK;
    }
    r
}

/// One bit of a component port that drives a net.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Driver {
    /// Global port index (`Design::ports`).
    port: u32,
    bit: u8,
}

/// A pending output change. Every component has a delay of one step, so events
/// only ever target "the next step" and a pair of vectors replaces a priority queue.
#[derive(Debug, Clone, Copy)]
struct Event {
    /// Global port index.
    port: u32,
    val: Value,
}

/// A list of lists stored in two flat vectors (much less memory than `Vec<Vec<T>>`).
#[derive(Debug, Default)]
struct Csr<T> {
    start: Vec<u32>,
    items: Vec<T>,
}

impl<T: Copy> Csr<T> {
    #[inline]
    fn get(&self, k: usize) -> &[T] {
        &self.items[self.start[k] as usize..self.start[k + 1] as usize]
    }
}

const NO_STATE: u32 = u32::MAX;
const NO_SLOT: u32 = u32::MAX;

/// A component input that reads a net. Multi-bit input ports keep their current
/// value in `Simulator::in_cache` (slot), updated bit by bit as nets change, so
/// evaluating a component doesn't rebuild its inputs from individual nets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Reader {
    comp: u32,
    slot: u32,
    bit: u8,
}

pub struct Simulator {
    design: Design,
    /// State of the components that have one (pins, clocks, memories, …).
    state: Vec<CompState>,
    /// Index into `state` per flat component (`NO_STATE` for stateless ones).
    sidx: Vec<u32>,
    /// Flat components that are clocks.
    clocks: Vec<u32>,
    net_value: Vec<Bit>,
    net_drivers: Csr<Driver>,
    net_readers: Csr<Reader>,
    /// Cached value of each multi-bit input port.
    in_cache: Vec<Value>,
    /// Per global port: index into `drive` for ports that drive nets, into
    /// `in_cache` for multi-bit inputs, else `NO_SLOT`.
    pslot: Vec<u32>,
    /// Value each driving port currently drives (indexed through `pslot`).
    drive: Vec<Value>,
    next: Vec<Event>,
    applying: Vec<Event>,
    dirty: Vec<u32>,
    dirty_flag: Vec<bool>,
    pub ticks: u64,
    pub oscillating: bool,
    /// Total events processed (for the status bar / benchmarks).
    pub events: u64,
}

fn fresh_state(kind: Kind, a: &crate::component::Attrs, passive: bool) -> CompState {
    match kind {
        Kind::Pin if !a.output && !passive => CompState::Pin(Value::zero(a.width)),
        Kind::Clock => CompState::Clock(false),
        k if k.is_flip_flop() => CompState::FlipFlop {
            q: Bit::Zero,
            last_clk: Bit::Z,
        },
        Kind::Register => CompState::Register {
            q: Value::zero(a.width),
            last_clk: Bit::Z,
        },
        Kind::Counter => CompState::Counter {
            q: Value::zero(a.width),
            last_clk: Bit::Z,
        },
        Kind::Ram => CompState::Ram {
            mem: (*a.contents).clone(),
            last_clk: Bit::Z,
        },
        Kind::Button => CompState::Button(false),
        Kind::DipSwitch => CompState::Dip(0),
        Kind::ShiftRegister => CompState::ShiftReg {
            vals: vec![Value::zero(a.width); a.length.max(1) as usize],
            pos: 0,
            last_clk: Bit::Z,
        },
        Kind::Random => {
            let s = random_seed(a.seed, 0);
            CompState::Random {
                cur: s,
                value: s as i32,
                reset_val: s,
                old_reset: Bit::X,
                last_clk: Bit::Z,
            }
        }
        Kind::Keyboard => CompState::Keyboard {
            buf: Vec::new(),
            last_clk: Bit::X,
        },
        Kind::Tty => CompState::Tty {
            done: vec![String::new(); (a.rows.max(1) - 1) as usize],
            row: 0,
            cur: String::new(),
            last_clk: Bit::X,
        },
        Kind::LedMatrix => {
            let n = a.rows.max(1) as usize * a.cols.max(1) as usize;
            CompState::Matrix {
                grid: vec![Bit::Z; n],
                persist_to: vec![-1; n],
            }
        }
        _ => CompState::None,
    }
}

/// Size of a state, to tell whether it still fits an edited component.
fn shape_of(s: &CompState) -> (usize, u8) {
    match s {
        CompState::ShiftReg { vals, .. } => {
            (vals.len(), vals.first().map(|v| v.width).unwrap_or(0))
        }
        CompState::Tty { done, .. } => (done.len(), 0),
        CompState::Matrix { grid, .. } => (grid.len(), 0),
        _ => (0, 0),
    }
}

/// Logisim's `Adder.computeSum`: ripple through undefined bits.
fn compute_sum(w: u8, a: Value, b: Value, cin: Bit) -> (Value, Bit) {
    let cin = if cin == Bit::Z { Bit::Zero } else { cin };
    if a.is_fully_defined() && b.is_fully_defined() && cin.is_defined() {
        let s = a.val as u128 + b.val as u128 + (cin == Bit::One) as u128;
        return (
            Value::from_u64(w, s as u64),
            Bit::from_bool((s >> w) & 1 == 1),
        );
    }
    let mut out = Value::zero(w);
    let mut carry = cin;
    for i in 0..w {
        let bit = match carry {
            Bit::X => Bit::X,
            Bit::Z => Bit::Z,
            _ => {
                let (x, y) = (a.bit(i), b.bit(i));
                if x == Bit::X || y == Bit::X {
                    carry = Bit::X;
                    Bit::X
                } else if x == Bit::Z || y == Bit::Z {
                    carry = Bit::Z;
                    Bit::Z
                } else {
                    let s =
                        (x == Bit::One) as u8 + (y == Bit::One) as u8 + (carry == Bit::One) as u8;
                    carry = Bit::from_bool(s >= 2);
                    Bit::from_bool(s & 1 == 1)
                }
            }
        };
        out.set_bit(i, bit);
    }
    (out, carry)
}

/// Logical NOT that keeps floating bits floating (Logisim's `Value.not`).
fn not_keep_z(v: Value) -> Value {
    let d = v.defined();
    Value {
        width: v.width,
        val: !v.val & d,
        z: v.z,
        x: v.x,
    }
}

/// Logisim's `Value.toLongValue()`: all ones when any bit is undefined.
fn to_long(v: &Value) -> u64 {
    if v.is_fully_defined() {
        v.val
    } else {
        u64::MAX
    }
}

fn sext(v: u64, w: u8) -> i64 {
    if w >= 64 {
        v as i64
    } else {
        ((v << (64 - w)) as i64) >> (64 - w)
    }
}

/// Logisim's "partly unknown" result: error if any input has an error, else floating.
fn bad(w: u8, inputs: &[&Value]) -> Value {
    if inputs.iter().any(|v| v.has_error()) {
        Value::error(w)
    } else {
        Value::floating(w)
    }
}

impl Simulator {
    /// Simulate circuit `root` of `project` (subcircuit layouts must be refreshed).
    pub fn new(project: &Project, root: usize) -> Simulator {
        Self::with_previous(Design::build(project, root), None)
    }

    /// Convenience for a single circuit with no subcircuits.
    pub fn for_circuit(c: &Circuit) -> Simulator {
        let p = Project {
            circuits: vec![c.clone()],
            main: 0,
            ..Default::default()
        };
        Self::new(&p, 0)
    }

    /// Build a simulator, carrying over pin values and memory state from `prev`
    /// for components that are still at the same place (used after edits).
    pub fn with_previous(design: Design, prev: Option<&Simulator>) -> Simulator {
        // Match new instances to old ones by the location of each subcircuit
        // component along the path from the root, then states by (instance, loc, kind).
        let mut carried: HashMap<(u32, Pt, Kind), u32> = HashMap::new();
        let mut prev_of: Vec<u32> = vec![NO_COMP; design.insts.len()];
        if let Some(p) = prev {
            if !p.design.insts.is_empty() && !design.insts.is_empty() {
                prev_of[0] = 0;
                for i in 1..design.insts.len() {
                    let inst = &design.insts[i];
                    let Some((parent, _)) = inst.parent else {
                        continue;
                    };
                    let pp = prev_of[parent as usize];
                    if pp == NO_COMP {
                        continue;
                    }
                    prev_of[i] = p.design.insts[pp as usize]
                        .children
                        .iter()
                        .map(|&(_, c)| c)
                        .find(|&c| p.design.insts[c as usize].loc == inst.loc)
                        .unwrap_or(NO_COMP);
                }
            }
            for (fi, fc) in p.design.comps.iter().enumerate() {
                if p.sidx[fi] != NO_STATE {
                    carried.insert((fc.inst, fc.loc, fc.kind), p.sidx[fi]);
                }
            }
        }
        let n = design.num_nets;
        let mut in_cache: Vec<Value> = Vec::new();
        let mut drive: Vec<Value> = Vec::new();
        // Per global port: its slot in `drive` (ports that drive nets), or in
        // `in_cache` (multi-bit inputs), or NO_SLOT.
        let mut pslot: Vec<u32> = Vec::with_capacity(design.ports.len());
        let mut state = Vec::new();
        let mut sidx = Vec::with_capacity(design.comps.len());
        let mut clocks = Vec::new();
        // Count drivers and readers per net first, so the lists can be filled in
        // place without a temporary list of pairs.
        let mut dcount = vec![0u32; n + 1];
        let mut rcount = vec![0u32; n + 1];
        for (ci, fc) in design.comps.iter().enumerate() {
            for pi in 0..fc.nports as usize {
                let gp = fc.port0 as usize + pi;
                let dir = design.ports[gp].dir;
                let nets = design.port_nets(ci, pi);
                let drives = matches!(dir, PortDir::Out | PortDir::InOut);
                let reads = matches!(dir, PortDir::In | PortDir::InOut);
                let slot = if drives {
                    drive.push(Value::floating(nets.len().clamp(1, 64) as u8));
                    (drive.len() - 1) as u32
                } else if reads && nets.len() > 1 {
                    in_cache.push(Value::floating(nets.len().min(64) as u8));
                    (in_cache.len() - 1) as u32
                } else {
                    NO_SLOT
                };
                pslot.push(slot);
                for (bi, &net) in nets.iter().enumerate() {
                    if drives {
                        dcount[net as usize + 1] += 1;
                    }
                    if reads && bi < 64 {
                        rcount[net as usize + 1] += 1;
                    }
                }
            }
            if fc.kind == Kind::Clock {
                clocks.push(ci as u32);
            }
            let a = &fc.attrs;
            let fresh = fresh_state(fc.kind, a, false);
            if fresh == CompState::None {
                sidx.push(NO_STATE);
                continue;
            }
            let old = prev.and_then(|p| {
                let pi = prev_of[fc.inst as usize];
                if pi == NO_COMP {
                    return None;
                }
                carried
                    .get(&(pi, fc.loc, fc.kind))
                    .map(|&k| p.state[k as usize].clone())
            });
            let st = match (old, &fresh) {
                (Some(CompState::Pin(v)), CompState::Pin(_)) => {
                    CompState::Pin(v.resize(a.width).buffered_or_zero())
                }
                (Some(CompState::Register { q, last_clk }), CompState::Register { .. }) => {
                    CompState::Register {
                        q: q.resize(a.width),
                        last_clk,
                    }
                }
                (Some(CompState::Counter { q, last_clk }), CompState::Counter { .. }) => {
                    CompState::Counter {
                        q: q.resize(a.width),
                        last_clk,
                    }
                }
                (
                    Some(
                        s @ (CompState::Clock(_)
                        | CompState::FlipFlop { .. }
                        | CompState::Ram { .. }
                        | CompState::Dip(_)
                        | CompState::Random { .. }
                        | CompState::Keyboard { .. }),
                    ),
                    f,
                ) if std::mem::discriminant(&s) == std::mem::discriminant(f) => s,
                (Some(s @ CompState::ShiftReg { .. }), f @ CompState::ShiftReg { .. })
                    if shape_of(&s) == shape_of(f) =>
                {
                    s
                }
                (Some(s @ CompState::Tty { .. }), f @ CompState::Tty { .. })
                | (Some(s @ CompState::Matrix { .. }), f @ CompState::Matrix { .. })
                    if shape_of(&s) == shape_of(f) =>
                {
                    s
                }
                _ => fresh,
            };
            sidx.push(state.len() as u32);
            state.push(st);
        }
        for i in 0..n {
            dcount[i + 1] += dcount[i];
            rcount[i + 1] += rcount[i];
        }
        let mut dfill = dcount.clone();
        let mut rfill = rcount.clone();
        let blank_d = Driver { port: 0, bit: 0 };
        let blank_r = Reader {
            comp: 0,
            slot: NO_SLOT,
            bit: 0,
        };
        let mut ditems = vec![blank_d; dcount[n] as usize];
        let mut ritems = vec![blank_r; rcount[n] as usize];
        for (ci, fc) in design.comps.iter().enumerate() {
            for pi in 0..fc.nports as usize {
                let gp = fc.port0 as usize + pi;
                let dir = design.ports[gp].dir;
                let drives = matches!(dir, PortDir::Out | PortDir::InOut);
                let reads = matches!(dir, PortDir::In | PortDir::InOut);
                // an in-out port's slot is its drive slot; it reads its nets directly
                let cache = if reads && !drives { pslot[gp] } else { NO_SLOT };
                for (bi, &net) in design.port_nets(ci, pi).iter().enumerate() {
                    let net = net as usize;
                    if drives {
                        ditems[dfill[net] as usize] = Driver {
                            port: gp as u32,
                            bit: bi as u8,
                        };
                        dfill[net] += 1;
                    }
                    if reads && bi < 64 {
                        ritems[rfill[net] as usize] = Reader {
                            comp: ci as u32,
                            slot: cache,
                            bit: bi as u8,
                        };
                        rfill[net] += 1;
                    }
                }
            }
        }
        let net_drivers = Csr {
            start: dcount,
            items: ditems,
        };
        let net_readers = Csr {
            start: rcount,
            items: ritems,
        };
        let ncomp = design.comps.len();
        let mut s = Simulator {
            design,
            state,
            sidx,
            clocks,
            net_value: vec![Bit::Z; n],
            net_drivers,
            net_readers,
            in_cache,
            pslot,
            drive,
            next: Vec::new(),
            applying: Vec::new(),
            dirty: (0..ncomp as u32).rev().collect(),
            dirty_flag: vec![true; ncomp],
            ticks: prev.map(|p| p.ticks).unwrap_or(0),
            oscillating: false,
            events: 0,
        };
        s.update_clocks();
        s.propagate();
        s
    }

    // ---------------------------------------------------------------- queries

    pub fn design(&self) -> &Design {
        &self.design
    }

    pub fn net(&self, n: NetId) -> Bit {
        self.net_value.get(n as usize).copied().unwrap_or(Bit::Z)
    }

    /// Value of a list of nets (one per bit), built directly as bit masks.
    #[inline]
    fn gather(&self, nets: &[NetId]) -> Value {
        let nets = &nets[..nets.len().min(64)];
        let (mut val, mut z, mut x) = (0u64, 0u64, 0u64);
        for (i, &n) in nets.iter().enumerate() {
            let b = self.net_value[n as usize] as u64;
            // Bit codes: 0 = Zero, 1 = One, 2 = Z, 3 = X
            val |= (b == 1) as u64 * (1 << i);
            z |= (b == 2) as u64 * (1 << i);
            x |= (b == 3) as u64 * (1 << i);
        }
        Value {
            width: nets.len().max(1) as u8,
            val,
            z: if nets.is_empty() { 1 } else { z },
            x,
        }
    }

    /// Value of local nets of instance `inst`.
    pub fn local_value(&self, inst: u32, nets: &[NetId]) -> Value {
        let m = &self.design.insts[inst as usize].net_map;
        let mut v = Value::floating(nets.len().clamp(1, 64) as u8);
        for (i, &n) in nets.iter().enumerate().take(64) {
            v.set_bit(
                i as u8,
                m.get(n as usize).map(|&g| self.net(g)).unwrap_or(Bit::Z),
            );
        }
        v
    }

    /// Value carried by a bundle (a connected group of wires) in an instance.
    pub fn bundle_value_in(&self, inst: u32, b: BundleId) -> Value {
        let ci = self.design.insts[inst as usize].circuit;
        match self.design.netlists[ci].bundles.get(b as usize) {
            Some(bd) if !bd.nets.is_empty() => self.local_value(inst, &bd.nets),
            _ => Value::floating(1),
        }
    }

    pub fn port_value_in(&self, inst: u32, comp: usize, port: usize) -> Value {
        let ci = self.design.insts[inst as usize].circuit;
        match self.design.netlists[ci]
            .ports
            .get(comp)
            .and_then(|p| p.get(port))
        {
            Some(pc) => self.local_value(inst, &pc.nets),
            None => Value::floating(1),
        }
    }

    pub fn state_in(&self, inst: u32, comp: usize) -> &CompState {
        static NONE: CompState = CompState::None;
        match self.flat(inst, comp) {
            Some(f) if self.sidx[f] != NO_STATE => &self.state[self.sidx[f] as usize],
            _ => &NONE,
        }
    }

    fn flat(&self, inst: u32, comp: usize) -> Option<usize> {
        self.design
            .insts
            .get(inst as usize)?
            .flat(comp)
            .map(|f| f as usize)
    }

    /// Mutable state of flat component `f`, if it has any.
    fn state_mut(&mut self, f: usize) -> Option<&mut CompState> {
        match self.sidx[f] {
            NO_STATE => None,
            k => Some(&mut self.state[k as usize]),
        }
    }

    // Root-instance shorthands (used by the CLI and tests).
    pub fn bundle_value(&self, b: BundleId) -> Value {
        self.bundle_value_in(0, b)
    }
    pub fn port_value(&self, comp: usize, port: usize) -> Value {
        self.port_value_in(0, comp, port)
    }
    pub fn state(&self, comp: usize) -> &CompState {
        self.state_in(0, comp)
    }

    // ---------------------------------------------------------------- inputs

    /// Set an input pin's value (the "poke" tool).
    pub fn set_pin_in(&mut self, inst: u32, comp: usize, v: Value) {
        let Some(f) = self.flat(inst, comp) else {
            return;
        };
        let w = self.design.comps[f].attrs.width;
        if let Some(CompState::Pin(cur)) = self.state_mut(f) {
            *cur = v.resize(w).buffered_or_zero();
            self.mark_dirty(f as u32);
            self.propagate();
        }
    }
    pub fn set_pin(&mut self, comp: usize, v: Value) {
        self.set_pin_in(0, comp, v)
    }

    /// Set several top-level input pins at once, then propagate once.
    pub fn set_pins(&mut self, pins: &[(usize, Value)]) {
        for &(comp, v) in pins {
            let Some(f) = self.flat(0, comp) else {
                continue;
            };
            let w = self.design.comps[f].attrs.width;
            if let Some(CompState::Pin(cur)) = self.state_mut(f) {
                let nv = v.resize(w).buffered_or_zero();
                if *cur != nv {
                    *cur = nv;
                    self.mark_dirty(f as u32);
                }
            }
        }
        self.propagate();
    }

    pub fn set_button(&mut self, inst: u32, comp: usize, pressed: bool) {
        let Some(f) = self.flat(inst, comp) else {
            return;
        };
        if let Some(CompState::Button(b)) = self.state_mut(f) {
            if *b != pressed {
                *b = pressed;
                self.mark_dirty(f as u32);
                self.propagate();
            }
        }
    }

    pub fn toggle_dip(&mut self, inst: u32, comp: usize, switch: u8) {
        let Some(f) = self.flat(inst, comp) else {
            return;
        };
        if let Some(CompState::Dip(b)) = self.state_mut(f) {
            *b ^= 1 << switch;
            self.mark_dirty(f as u32);
            self.propagate();
        }
    }

    /// Overwrite a RAM word (hex editor).
    pub fn set_ram_word(&mut self, inst: u32, comp: usize, addr: u64, v: u64) {
        let Some(f) = self.flat(inst, comp) else {
            return;
        };
        let w = self.design.comps[f].attrs.width;
        if let Some(CompState::Ram { mem, .. }) = self.state_mut(f) {
            mem.set(addr, v & mask(w));
            self.mark_dirty(f as u32);
            self.propagate();
        }
    }

    /// Replace a RAM's whole contents (hex editor "Open").
    pub fn load_ram(&mut self, inst: u32, comp: usize, img: MemImage) {
        let Some(f) = self.flat(inst, comp) else {
            return;
        };
        if let Some(CompState::Ram { mem, .. }) = self.state_mut(f) {
            *mem = img;
            self.mark_dirty(f as u32);
            self.propagate();
        }
    }

    /// Re-evaluate every component (debugging aid; a settled circuit must not change).
    pub fn reevaluate_all(&mut self) {
        for i in 0..self.design.comps.len() {
            self.mark_dirty(i as u32);
        }
        self.propagate();
    }

    /// Advance all clocks by one half-period tick and propagate.
    pub fn tick(&mut self) {
        self.ticks += 1;
        self.update_clocks();
        self.propagate();
    }

    /// Reset memory and inputs to power-on state.
    pub fn reset(&mut self) {
        for i in 0..self.design.comps.len() {
            if self.sidx[i] != NO_STATE {
                let fc = &self.design.comps[i];
                self.state[self.sidx[i] as usize] = fresh_state(fc.kind, &fc.attrs, false);
            }
            self.mark_dirty(i as u32);
        }
        self.ticks = 0;
        self.oscillating = false;
        self.update_clocks();
        self.propagate();
    }

    fn update_clocks(&mut self) {
        let t = self.ticks;
        for k in 0..self.clocks.len() {
            let i = self.clocks[k] as usize;
            if let CompState::Clock(cur) = &mut self.state[self.sidx[i] as usize] {
                let a = &self.design.comps[i].attrs;
                let (hi, lo) = (a.high.max(1) as u64, a.low.max(1) as u64);
                let cycle = hi + lo;
                let phase = a.phase as u64 % cycle;
                let high = (t + phase) % cycle >= lo;
                if *cur != high {
                    *cur = high;
                    if !self.dirty_flag[i] {
                        self.dirty_flag[i] = true;
                        self.dirty.push(i as u32);
                    }
                }
            }
        }
    }

    // ---------------------------------------------------------------- engine

    fn mark_dirty(&mut self, c: u32) {
        if !self.dirty_flag[c as usize] {
            self.dirty_flag[c as usize] = true;
            self.dirty.push(c);
        }
    }

    pub fn propagate(&mut self) {
        let mut steps = 0u32;
        loop {
            while let Some(c) = self.dirty.pop() {
                self.dirty_flag[c as usize] = false;
                self.evaluate(c as usize);
            }
            if self.next.is_empty() {
                break;
            }
            std::mem::swap(&mut self.next, &mut self.applying);
            let mut batch = std::mem::take(&mut self.applying);
            for ev in batch.drain(..) {
                self.apply(ev);
            }
            self.applying = batch;
            steps += 1;
            if steps > MAX_STEPS {
                self.oscillating = true;
                self.next.clear();
                self.dirty.clear();
                self.dirty_flag.iter_mut().for_each(|f| *f = false);
                return;
            }
        }
        self.oscillating = false;
    }

    fn apply(&mut self, ev: Event) {
        self.events += 1;
        let gp = ev.port as usize;
        let ds = self.pslot[gp] as usize;
        let new = ev.val;
        let old = self.drive[ds];
        if old == new {
            return;
        }
        self.drive[ds] = new;
        let fp = self.design.ports[gp];
        // bits whose value changed
        let changed =
            ((old.val ^ new.val) | (old.z ^ new.z) | (old.x ^ new.x)) & mask(fp.width.max(1));
        let mut bits = changed;
        while bits != 0 {
            let i = bits.trailing_zeros() as usize;
            bits &= bits - 1;
            let net = self.design.port_nets[fp.net0 as usize + i] as usize;
            let drv = self.net_drivers.get(net);
            let resolved = if drv.len() == 1 {
                new.bit(i as u8)
            } else {
                drv.iter().fold(Bit::Z, |acc, d| {
                    acc.combine(self.drive[self.pslot[d.port as usize] as usize].bit(d.bit))
                })
            };
            if resolved != self.net_value[net] {
                self.net_value[net] = resolved;
                let (s0, s1) = (self.net_readers.start[net], self.net_readers.start[net + 1]);
                for k in s0..s1 {
                    let r = self.net_readers.items[k as usize];
                    if r.slot != NO_SLOT {
                        self.in_cache[r.slot as usize].set_bit(r.bit, resolved);
                    }
                    self.mark_dirty(r.comp);
                }
            }
        }
    }

    #[inline]
    fn input(&self, c: usize, p: usize) -> Value {
        let fc = &self.design.comps[c];
        if p >= fc.nports as usize {
            return Value::floating(1);
        }
        let gp = fc.port0 as usize + p;
        let slot = self.pslot[gp];
        if slot != NO_SLOT && self.design.ports[gp].dir == PortDir::In {
            return self.in_cache[slot as usize];
        }
        let nets = self.design.port_nets(c, p);
        match nets.len() {
            0 => Value::floating(1),
            1 => Value::from_bit(self.net_value[nets[0] as usize]),
            _ => self.gather(nets),
        }
    }

    #[inline]
    fn bit_in(&self, c: usize, p: usize) -> Bit {
        match self.design.port_nets(c, p).first() {
            Some(&n) => self.net_value[n as usize],
            None => Bit::Z,
        }
    }

    #[inline]
    fn connected(&self, c: usize, p: usize) -> bool {
        p < self.design.comps[c].nports as usize && self.design.port(c, p).connected
    }

    #[inline]
    fn output(&mut self, c: usize, p: usize, v: Value) {
        let fc = &self.design.comps[c];
        if p < fc.nports as usize {
            let gp = fc.port0 + p as u32;
            // A component is evaluated at most once per step, so an output equal to
            // what the port already drives would be a no-op event: skip it.
            let ds = self.pslot[gp as usize];
            if ds != NO_SLOT && self.drive[ds as usize] != v {
                self.next.push(Event { port: gp, val: v });
            }
        }
    }

    /// Update a clock memory; returns whether the trigger condition holds.
    fn trigger(last: &mut Bit, clk: Bit, falling: bool, level: bool) -> bool {
        let old = std::mem::replace(last, clk);
        match (falling, level) {
            (false, false) => old == Bit::Zero && clk == Bit::One,
            (true, false) => old == Bit::One && clk == Bit::Zero,
            (false, true) => clk == Bit::One,
            (true, true) => clk == Bit::Zero,
        }
    }

    fn evaluate(&mut self, c: usize) {
        let kind = self.design.comps[c].kind;
        // shared, so this is a reference-count bump rather than a deep copy
        let a = self.design.comps[c].attrs.clone();
        let w = a.width;
        match kind {
            Kind::And | Kind::Or | Kind::Nand | Kind::Nor | Kind::Xor | Kind::Xnor => {
                let n = a.inputs as usize;
                let mut acc: Option<Value> = None;
                let (mut one, mut two, mut undefined) = (0u64, 0u64, 0u64);
                for i in 0..n {
                    if !self.connected(c, i) {
                        continue;
                    }
                    let mut v = self.input(c, i);
                    if (a.negate >> i) & 1 == 1 {
                        v = v.not();
                    }
                    let d = v.defined();
                    undefined |= mask(w) & !d;
                    let ones = v.val & d;
                    two |= one & ones;
                    one |= ones;
                    acc = Some(match (acc, kind) {
                        (None, _) => v,
                        (Some(x), Kind::And | Kind::Nand) => x.and(&v),
                        (Some(x), Kind::Or | Kind::Nor) => x.or(&v),
                        (Some(x), _) => x.xor(&v),
                    });
                }
                let out = match acc {
                    // Logisim: a gate with no connected inputs outputs an error
                    None => Value::error(w),
                    Some(x) => {
                        let x = if matches!(kind, Kind::Xor | Kind::Xnor) && !a.xor_odd {
                            let m = mask(w);
                            Value {
                                width: w,
                                val: one & !two & m & !undefined,
                                z: 0,
                                x: undefined & m,
                            }
                        } else {
                            x
                        };
                        if matches!(kind, Kind::Nand | Kind::Nor | Kind::Xnor) {
                            x.not()
                        } else {
                            x
                        }
                    }
                };
                self.output(c, n, out);
            }
            Kind::Not | Kind::Buffer => {
                let out = if self.connected(c, 0) {
                    let v = self.input(c, 0);
                    // Logisim's buffer passes floating bits through (gateUndefined = ignore)
                    if kind == Kind::Not {
                        v.not()
                    } else {
                        v
                    }
                } else {
                    Value::floating(w)
                };
                self.output(c, 1, out);
            }
            Kind::ControlledBuffer | Kind::ControlledInverter => {
                let ctl = self.bit_in(c, 2);
                let out = match ctl {
                    Bit::One => {
                        let v = self.input(c, 1);
                        if kind == Kind::ControlledInverter {
                            v.not()
                        } else {
                            v
                        }
                    }
                    Bit::X => Value::error(w),
                    _ => Value::floating(w),
                };
                self.output(c, 0, out);
            }
            Kind::Pin => {
                if let CompState::Pin(v) = self.state[self.sidx[c] as usize] {
                    self.output(c, 0, v);
                }
            }
            Kind::Constant => self.output(c, 0, Value::from_u64(w, a.value)),
            Kind::Ground => self.output(c, 0, Value::zero(w)),
            Kind::Power => self.output(c, 0, Value::from_u64(w, u64::MAX)),
            Kind::Clock => {
                if let CompState::Clock(h) = self.state[self.sidx[c] as usize] {
                    self.output(c, 0, Value::from_bool(h));
                }
            }
            Kind::Button => {
                if let CompState::Button(p) = self.state[self.sidx[c] as usize] {
                    self.output(c, 0, Value::from_bool(p != a.active_low));
                }
            }
            Kind::DipSwitch => {
                if let CompState::Dip(bits) = self.state[self.sidx[c] as usize] {
                    for i in 0..a.count as usize {
                        self.output(c, i, Value::from_bool((bits >> i) & 1 == 1));
                    }
                }
            }
            Kind::BitExtender => {
                let v = self.input(c, 1);
                let fill = match a.ext {
                    0 => Bit::Zero,
                    1 => Bit::One,
                    2 => v.bit(v.width - 1),
                    _ => {
                        let e = self.input(c, 2);
                        if e.width == 1 {
                            e.bit(0)
                        } else {
                            Bit::X
                        }
                    }
                };
                let mut out = v.resize(w);
                for i in v.width..w {
                    out.set_bit(i, fill);
                }
                self.output(c, 0, out);
            }
            Kind::Mux => {
                let inputs = 1usize << a.select;
                let en = if a.enable {
                    self.bit_in(c, inputs + 1)
                } else {
                    Bit::One
                };
                let out = if en == Bit::Zero {
                    if a.disabled_floating {
                        Value::floating(w)
                    } else {
                        Value::zero(w)
                    }
                } else if en == Bit::X && self.connected(c, inputs + 1) {
                    Value::error(w)
                } else {
                    let sel = self.input(c, inputs);
                    match sel.to_u64() {
                        Some(s) => self.input(c, s as usize),
                        None if sel.has_error() => Value::error(w),
                        None => Value::floating(w),
                    }
                };
                let out_port = self.design.comps[c].nports as usize - 1;
                self.output(c, out_port, out);
            }
            Kind::Demux | Kind::Decoder => {
                let outputs = 1usize << a.select;
                let dw = if kind == Kind::Decoder { 1 } else { w };
                let en = if a.enable {
                    self.bit_in(c, outputs + 1)
                } else {
                    Bit::One
                };
                let mut others = if a.tristate {
                    Value::floating(dw)
                } else {
                    Value::zero(dw)
                };
                let mut special: Option<(usize, Value)> = None;
                if en == Bit::Zero {
                    others = if a.disabled_floating {
                        Value::floating(dw)
                    } else {
                        Value::zero(dw)
                    };
                } else if en == Bit::X && self.connected(c, outputs + 1) {
                    others = Value::error(dw);
                } else {
                    let sel = self.input(c, outputs);
                    match sel.to_u64() {
                        Some(s) => {
                            let v = if kind == Kind::Decoder {
                                Value::from_bool(true)
                            } else {
                                self.input(c, outputs + if a.enable { 2 } else { 1 })
                            };
                            special = Some((s as usize, v));
                        }
                        None if sel.has_error() => others = Value::error(dw),
                        None => others = Value::floating(dw),
                    }
                }
                for i in 0..outputs {
                    let v = match special {
                        Some((s, v)) if s == i => v,
                        _ => others,
                    };
                    self.output(c, i, v);
                }
            }
            Kind::PriorityEncoder => {
                let n = 1usize << a.select;
                let enabled = self.bit_in(c, n + 1) != Bit::Zero;
                let mut found = None;
                let default = if enabled {
                    Value::floating(a.select)
                } else if a.disabled_floating {
                    Value::floating(a.select)
                } else {
                    Value::zero(a.select)
                };
                if enabled {
                    found = (0..n).rev().find(|&i| self.bit_in(c, i) == Bit::One);
                }
                match found {
                    None => {
                        self.output(c, n, default);
                        self.output(c, n + 2, Value::from_bool(enabled));
                        self.output(c, n + 3, Value::from_bool(false));
                    }
                    Some(i) => {
                        self.output(c, n, Value::from_u64(a.select, i as u64));
                        self.output(c, n + 2, Value::from_bool(false));
                        self.output(c, n + 3, Value::from_bool(true));
                    }
                }
            }
            Kind::BitSelector => {
                let g = a.group.max(1);
                let data = self.input(c, 1);
                let sel = self.input(c, 2);
                let out = match sel.to_u64() {
                    None => Value::floating(g),
                    Some(s) => {
                        let shift = s * g as u64;
                        let mut o = Value::zero(g);
                        for i in 0..g as u64 {
                            let b = if shift + i >= data.width as u64 {
                                Bit::Zero
                            } else {
                                data.bit((shift + i) as u8)
                            };
                            o.set_bit(i as u8, b);
                        }
                        o
                    }
                };
                self.output(c, 0, out);
            }
            Kind::Adder => {
                let (s, co) = compute_sum(w, self.input(c, 0), self.input(c, 1), self.bit_in(c, 3));
                self.output(c, 2, s);
                self.output(c, 4, Value::from_bit(co));
            }
            Kind::Subtractor => {
                let bin = match self.bit_in(c, 3) {
                    Bit::Z => Bit::Zero,
                    b => b,
                };
                let nb = not_keep_z(self.input(c, 1));
                let nbin = match bin {
                    Bit::Zero => Bit::One,
                    Bit::One => Bit::Zero,
                    b => b,
                };
                let (s, co) = compute_sum(w, self.input(c, 0), nb, nbin);
                let bout = match co {
                    Bit::Zero => Bit::One,
                    Bit::One => Bit::Zero,
                    b => b,
                };
                self.output(c, 2, s);
                self.output(c, 4, Value::from_bit(bout));
            }
            Kind::Multiplier => {
                let (x, y) = (self.input(c, 0), self.input(c, 1));
                let mut cin = self.input(c, 3);
                if cin.is_fully_floating() {
                    cin = Value::zero(w);
                }
                let (ua, ub) = (a.mode == 1, a.mode != 0);
                if let (Some(xa), Some(yb), Some(cc)) = (x.to_u64(), y.to_u64(), cin.to_u64()) {
                    let xa = if ua { xa as i128 } else { sext(xa, w) as i128 };
                    let yb = if ub { yb as i128 } else { sext(yb, w) as i128 };
                    let cc = if ua && ub {
                        cc as i128
                    } else {
                        sext(cc, w) as i128
                    };
                    let r = xa.wrapping_mul(yb).wrapping_add(cc);
                    self.output(c, 2, Value::from_u64(w, r as u64));
                    self.output(c, 4, Value::from_u64(w, (r >> w) as u64));
                } else {
                    let b = bad(w, &[&x, &y, &cin]);
                    self.output(c, 2, b);
                    self.output(c, 4, b);
                }
            }
            Kind::Divider => {
                let (x, y) = (self.input(c, 0), self.input(c, 1));
                let up = self.input(c, 3);
                let has_upper = !up.is_fully_floating();
                let unsigned = a.mode == 1;
                let upv = if has_upper { up } else { Value::zero(w) };
                if let (Some(xa), Some(yb), Some(u)) = (x.to_u64(), y.to_u64(), upv.to_u64()) {
                    let (q, r) = if unsigned {
                        let den = if yb == 0 { 1 } else { yb as u128 };
                        let num = if has_upper {
                            ((u as u128) << w) | xa as u128
                        } else {
                            xa as u128
                        };
                        ((num / den) as u64, (num % den) as u64)
                    } else {
                        let bb = sext(yb, w) as i128;
                        let den = if bb == 0 { 1 } else { bb };
                        let num = if has_upper {
                            ((sext(u, w) as i128) << w) | xa as i128
                        } else {
                            sext(xa, w) as i128
                        };
                        (num.wrapping_div(den) as u64, num.wrapping_rem(den) as u64)
                    };
                    self.output(c, 2, Value::from_u64(w, q));
                    self.output(c, 4, Value::from_u64(w, r));
                } else {
                    let b = bad(w, &[&x, &y, &upv]);
                    self.output(c, 2, b);
                    self.output(c, 4, b);
                }
            }
            Kind::Negator => {
                let v = self.input(c, 0);
                let out = match v.to_u64() {
                    Some(x) => Value::from_u64(w, x.wrapping_neg()),
                    None => {
                        // Logisim: copy bits up to and including the lowest 1, invert the rest.
                        let mut o = v;
                        let mut fill = Bit::Zero;
                        let mut pos = 0u8;
                        while pos < w {
                            let b = v.bit(pos);
                            match b {
                                Bit::Zero => o.set_bit(pos, fill),
                                Bit::One => {
                                    if fill != Bit::Zero {
                                        o.set_bit(pos, fill);
                                    }
                                    pos += 1;
                                    break;
                                }
                                Bit::X => fill = Bit::X,
                                Bit::Z => {
                                    if fill == Bit::Zero {
                                        fill = b;
                                    } else {
                                        o.set_bit(pos, fill);
                                    }
                                }
                            }
                            pos += 1;
                        }
                        while pos < w {
                            match o.bit(pos) {
                                Bit::One => o.set_bit(pos, Bit::Zero),
                                Bit::Zero => o.set_bit(pos, Bit::One),
                                _ => {}
                            }
                            pos += 1;
                        }
                        o
                    }
                };
                self.output(c, 1, out);
            }
            Kind::Comparator => {
                let (x, y) = (self.input(c, 0), self.input(c, 1));
                let (mut gt, mut eq, mut lt) = (Bit::Zero, Bit::One, Bit::Zero);
                for pos in (0..w).rev() {
                    let (mut ab, mut bb) = (x.bit(pos), y.bit(pos));
                    if pos == w - 1 && ab != bb && a.mode != 1 {
                        std::mem::swap(&mut ab, &mut bb);
                    }
                    if ab == Bit::X || bb == Bit::X {
                        (gt, eq, lt) = (Bit::X, Bit::X, Bit::X);
                        break;
                    } else if ab == Bit::Z || bb == Bit::Z {
                        (gt, eq, lt) = (Bit::Z, Bit::Z, Bit::Z);
                        break;
                    } else if ab != bb {
                        eq = Bit::Zero;
                        if ab == Bit::One {
                            gt = Bit::One;
                        } else {
                            lt = Bit::One;
                        }
                        break;
                    }
                }
                self.output(c, 2, Value::from_bit(gt));
                self.output(c, 3, Value::from_bit(eq));
                self.output(c, 4, Value::from_bit(lt));
            }
            Kind::Shifter => {
                let x = self.input(c, 0);
                let d = self.input(c, 1);
                let bits = w as u32;
                let out = match d.to_u64() {
                    None => Value::error(w),
                    Some(d) => {
                        let mut d = d as u32;
                        if d == 0 {
                            x
                        } else if let Some(xv) = x.to_u64() {
                            let y = match a.shift {
                                1 => xv.wrapping_shr(d),
                                2 => {
                                    if d >= bits {
                                        d = bits - 1;
                                    }
                                    let xi = xv as i64;
                                    (xi.wrapping_shr(d)
                                        | (xi.wrapping_shl(64 - bits)).wrapping_shr(64 - bits + d))
                                        as u64
                                }
                                4 => {
                                    if d >= bits {
                                        d -= bits;
                                    }
                                    xv.wrapping_shr(d) | xv.wrapping_shl(bits.wrapping_sub(d))
                                }
                                3 => {
                                    if d >= bits {
                                        d -= bits;
                                    }
                                    xv.wrapping_shl(d) | xv.wrapping_shr(bits.wrapping_sub(d))
                                }
                                _ => xv.wrapping_shl(d),
                            };
                            Value::from_u64(w, y)
                        } else {
                            let get = |i: u32| x.bit(i as u8);
                            let mut o = Value::zero(w);
                            for i in 0..bits {
                                let b = match a.shift {
                                    1 => {
                                        let dd = d.min(bits);
                                        if i + dd < bits {
                                            get(i + dd)
                                        } else {
                                            Bit::Zero
                                        }
                                    }
                                    2 => {
                                        let dd = d.min(bits);
                                        if i + dd < bits {
                                            get(i + dd)
                                        } else {
                                            get(bits - 1)
                                        }
                                    }
                                    4 => {
                                        let dd = if d >= bits { d - bits } else { d };
                                        get((i + dd) % bits)
                                    }
                                    3 => {
                                        let dd = if d >= bits { d - bits } else { d };
                                        get((i + bits - dd % bits) % bits)
                                    }
                                    _ => {
                                        let dd = d.min(bits);
                                        if i >= dd {
                                            get(i - dd)
                                        } else {
                                            Bit::Zero
                                        }
                                    }
                                };
                                o.set_bit(i as u8, b);
                            }
                            o
                        }
                    }
                };
                self.output(c, 2, out);
            }
            k if k.is_flip_flop() => {
                let n = if matches!(k, Kind::JkFlipFlop | Kind::SrFlipFlop) {
                    2
                } else {
                    1
                };
                let ins: Vec<Bit> = (0..n).map(|i| self.bit_in(c, i)).collect();
                let clk = self.bit_in(c, n);
                let r = self.bit_in(c, n + 3);
                let s = self.bit_in(c, n + 4);
                let CompState::FlipFlop { q, last_clk } = &mut self.state[self.sidx[c] as usize]
                else {
                    return;
                };
                let trig = Self::trigger(last_clk, clk, a.falling, a.level);
                if r == Bit::One {
                    *q = Bit::Zero;
                } else if s == Bit::One {
                    *q = Bit::One;
                } else if trig {
                    let nq = match k {
                        Kind::DFlipFlop => ins[0],
                        Kind::TFlipFlop => {
                            let cur = if *q == Bit::Z { Bit::Zero } else { *q };
                            if ins[0] == Bit::One {
                                not_bit(cur)
                            } else {
                                cur
                            }
                        }
                        Kind::JkFlipFlop => match (ins[0], ins[1]) {
                            (Bit::Zero, Bit::Zero) => *q,
                            (Bit::Zero, Bit::One) => Bit::Zero,
                            (Bit::One, Bit::Zero) => Bit::One,
                            (Bit::One, Bit::One) => not_bit(*q),
                            _ => Bit::Z,
                        },
                        _ => match (ins[0], ins[1]) {
                            (Bit::Zero, Bit::Zero) => *q,
                            (Bit::Zero, Bit::One) => Bit::Zero,
                            (Bit::One, Bit::Zero) => Bit::One,
                            (Bit::One, Bit::One) => Bit::X,
                            _ => Bit::Z,
                        },
                    };
                    if nq.is_defined() {
                        *q = nq;
                    }
                }
                let qv = Value::from_bit(*q);
                self.output(c, n + 1, qv);
                self.output(c, n + 2, qv.not());
            }
            Kind::Register => {
                let d = self.input(c, 0);
                let clk = self.bit_in(c, 1);
                let clr = self.bit_in(c, 2);
                let en_connected = self.connected(c, 3);
                let en = self.bit_in(c, 3);
                let CompState::Register { q, last_clk } = &mut self.state[self.sidx[c] as usize]
                else {
                    return;
                };
                let trig = Self::trigger(last_clk, clk, a.falling, a.level);
                if clr == Bit::One {
                    *q = Value::zero(w);
                } else if trig && (!en_connected || en != Bit::Zero) {
                    *q = d.resize(w);
                }
                let qv = *q;
                self.output(c, 4, qv);
            }
            Kind::Counter => {
                let clk = self.bit_in(c, 2);
                let clr = self.bit_in(c, 3);
                let ld = self.bit_in(c, 4) == Bit::One;
                let up = self.bit_in(c, 5) != Bit::Zero;
                let en = self.bit_in(c, 6) != Bit::Zero;
                let load = to_long(&self.input(c, 1)) & mask(w);
                let max = a.max & mask(w);
                let CompState::Counter { q, last_clk } = &mut self.state[self.sidx[c] as usize]
                else {
                    return;
                };
                let trig = Self::trigger(last_clk, clk, a.falling, a.level);
                let carry;
                if clr == Bit::One {
                    *q = Value::zero(w);
                    carry = false;
                } else {
                    let old = to_long(q) & mask(w);
                    let new: Option<u64> = if !trig {
                        Some(old)
                    } else if ld {
                        Some(if load > max { load & max } else { load })
                    } else if !q.is_fully_defined() {
                        None
                    } else if en {
                        let goal = if up { max } else { 0 };
                        if old == goal {
                            match a.on_goal {
                                0 => Some(if up { 0 } else { max }),
                                1 => Some(old),
                                3 => Some(if load > max { load & max } else { load }),
                                _ => Some(if up {
                                    old.wrapping_add(1)
                                } else {
                                    old.wrapping_sub(1)
                                }),
                            }
                        } else {
                            Some(if up {
                                old.wrapping_add(1)
                            } else {
                                old.wrapping_sub(1)
                            })
                        }
                    } else {
                        Some(old)
                    };
                    match new {
                        Some(v) => {
                            carry = v == if up { max } else { 0 };
                            *q = Value::from_u64(w, v);
                        }
                        None => {
                            carry = false;
                            *q = Value::error(w);
                        }
                    }
                }
                let qv = *q;
                self.output(c, 0, qv);
                self.output(c, 7, Value::from_bool(carry));
            }
            Kind::Rom => {
                let addr = self.input(c, 0);
                let lines = a.line.max(1) as u64;
                for i in 0..lines {
                    let out = if addr.has_error() {
                        Value::error(w)
                    } else {
                        match addr.to_u64() {
                            Some(ad) if ad % lines != 0 && !a.misaligned => Value::error(w),
                            Some(ad) => Value::from_u64(w, a.contents.get(ad + i)),
                            None => Value::floating(w),
                        }
                    };
                    self.output(c, 1 + i as usize, out);
                }
            }
            Kind::Ram => self.eval_ram(c, &a),
            Kind::ShiftRegister => self.eval_shift_register(c, &a),
            Kind::Random => {
                let clk = self.bit_in(c, 1);
                let next = self.bit_in(c, 2);
                let rst = self.bit_in(c, 3);
                let CompState::Random {
                    cur,
                    value,
                    reset_val,
                    old_reset,
                    last_clk,
                } = &mut self.state[self.sidx[c] as usize]
                else {
                    return;
                };
                let edge = Self::trigger(last_clk, clk, a.falling, false);
                if *old_reset == Bit::Zero && rst == Bit::One {
                    *reset_val = random_seed(a.seed, *reset_val);
                }
                *old_reset = rst;
                if rst == Bit::One {
                    *cur = *reset_val;
                    *value = *reset_val as i32;
                } else if edge && next != Bit::Zero {
                    let v = cur.wrapping_mul(LCG_MULT).wrapping_add(0xB) & LCG_MASK;
                    *cur = v;
                    *value = (v >> 12) as i32;
                }
                // an int widened to long: sign-extended above bit 31
                let out = Value::from_u64(w, *value as i64 as u64);
                self.output(c, 0, out);
            }
            Kind::Keyboard => {
                let clr = self.bit_in(c, 0);
                let clk = self.bit_in(c, 1);
                let read = self.bit_in(c, 2);
                let CompState::Keyboard { buf, last_clk } = &mut self.state[self.sidx[c] as usize]
                else {
                    return;
                };
                let edge = Self::trigger(last_clk, clk, a.falling, false);
                if clr == Bit::One {
                    buf.clear();
                } else if read != Bit::Zero && edge && !buf.is_empty() {
                    buf.remove(0);
                }
                let ch = buf.first().copied().unwrap_or(0);
                self.output(c, 4, Value::from_u64(7, (ch & 0x7f) as u64));
                self.output(c, 3, Value::from_bit(Bit::from_bool(ch != 0)));
            }
            Kind::Tty => {
                let clr = self.bit_in(c, 0);
                let clk = self.bit_in(c, 1);
                let write = self.bit_in(c, 2);
                let data = self.input(c, 3);
                let cols = a.cols.max(1) as usize;
                let CompState::Tty {
                    done,
                    row,
                    cur,
                    last_clk,
                } = &mut self.state[self.sidx[c] as usize]
                else {
                    return;
                };
                let edge = Self::trigger(last_clk, clk, a.falling, false);
                if clr == Bit::One {
                    done.iter_mut().for_each(|r| r.clear());
                    cur.clear();
                    *row = 0;
                } else if write != Bit::Zero && edge {
                    let ch = if data.is_fully_defined() {
                        (data.val & 0x7f) as u8
                    } else {
                        b'?'
                    };
                    tty_add(done, row, cur, ch, cols);
                }
            }
            Kind::LedMatrix => {
                let (rows, cols) = (a.rows.max(1) as usize, a.cols.max(1) as usize);
                let persist = self.ticks as i64 + a.persist as i64;
                let inputs: Vec<Value> = match a.matrix_input {
                    1 => (0..rows).map(|i| self.input(c, i)).collect(),
                    2 => vec![self.input(c, 0), self.input(c, 1)],
                    _ => (0..cols).map(|i| self.input(c, i)).collect(),
                };
                let CompState::Matrix { grid, persist_to } = &mut self.state[self.sidx[c] as usize]
                else {
                    return;
                };
                let mut set = |idx: usize, val: Bit| {
                    if grid[idx] == Bit::One {
                        persist_to[idx] = persist - 1;
                    }
                    grid[idx] = val;
                    if val == Bit::One {
                        persist_to[idx] = persist;
                    }
                };
                match a.matrix_input {
                    1 => {
                        // row i: bit 0 is the rightmost cell
                        for (i, v) in inputs.iter().enumerate() {
                            for k in 0..cols {
                                set((i + 1) * cols - 1 - k, v.bit(k as u8));
                            }
                        }
                    }
                    2 => {
                        let (colv, rowv) = (inputs[0], inputs[1]);
                        let mut loc = 0;
                        for i in (0..rows).rev() {
                            let whole = rowv.bit(i as u8);
                            for j in 0..cols {
                                let val = match whole {
                                    Bit::One => colv.bit(j as u8),
                                    Bit::Zero => Bit::Zero,
                                    _ => Bit::X,
                                };
                                set(loc, val);
                                loc += 1;
                            }
                        }
                    }
                    _ => {
                        // column i: bit 0 is the bottom cell
                        for (i, v) in inputs.iter().enumerate() {
                            for k in 0..rows {
                                set((rows - 1 - k) * cols + i, v.bit(k as u8));
                            }
                        }
                    }
                }
            }
            _ => {}
        }
    }

    /// RAM, following Logisim's `Ram.propagate` (clear pin, then line-enable or
    /// byte-enable behaviour).
    fn eval_ram(&mut self, c: usize, a: &crate::component::Attrs) {
        let w = a.width;
        let m = MemLayout::of(Kind::Ram, a);
        if let Some(ic) = m.clr() {
            if self.bit_in(c, ic) == Bit::One {
                if let CompState::Ram { mem, .. } = &mut self.state[self.sidx[c] as usize] {
                    *mem = MemImage::default();
                }
                for i in 0..m.n_dout {
                    let v = if m.separate {
                        Value::zero(w)
                    } else {
                        Value::floating(w)
                    };
                    self.output(c, m.dout(i), v);
                }
                return;
            }
        }
        let addr = self.input(c, 0);
        let good = addr.to_u64();
        let clk = m.clk().map(|i| self.bit_in(c, i)).unwrap_or(Bit::Z);
        let we = m.we().map(|i| self.bit_in(c, i)).unwrap_or(Bit::Zero);
        let oe = m.oe().map(|i| self.bit_in(c, i)).unwrap_or(Bit::One);
        if m.line_mode {
            let lines = m.n_le.max(1);
            let misaligned = good.is_some_and(|ad| ad % lines as u64 != 0) && !a.misaligned;
            let din: Vec<Value> = (0..lines).map(|i| self.input(c, m.din(i))).collect();
            let le: Vec<Bit> = (0..lines)
                .map(|i| {
                    if m.n_le > 1 {
                        self.bit_in(c, m.le(i))
                    } else {
                        Bit::One
                    }
                })
                .collect();
            let CompState::Ram { mem, last_clk } = &mut self.state[self.sidx[c] as usize] else {
                return;
            };
            let triggered = Self::trigger(last_clk, clk, a.falling, a.level);
            if triggered && we == Bit::One && !misaligned {
                if let Some(ad) = good {
                    for i in 0..lines {
                        if lines > 1 && le[i] == Bit::Zero {
                            continue;
                        }
                        mem.set(ad + i as u64, to_long(&din[i]) & mask(w));
                    }
                }
            }
            let enabled = m.separate || oe != Bit::Zero;
            let outs: Vec<Value> = (0..lines)
                .map(|i| match good {
                    Some(ad) if enabled && !misaligned => {
                        Value::from_u64(w, mem.get(ad + i as u64))
                    }
                    Some(_) if enabled => Value::error(w),
                    None if enabled && addr.has_error() => Value::error(w),
                    _ => Value::floating(w),
                })
                .collect();
            for (i, v) in outs.into_iter().enumerate() {
                self.output(c, m.dout(i), v);
            }
            return;
        }
        let din = self.input(c, m.din(0));
        let be: Vec<Bit> = (0..m.n_be).map(|i| self.bit_in(c, m.be(i))).collect();
        let CompState::Ram { mem, last_clk } = &mut self.state[self.sidx[c] as usize] else {
            return;
        };
        let edge = !a.level && Self::trigger(last_clk, clk, a.falling, false);
        let we_async =
            a.level && ((!a.falling && we == Bit::One) || (a.falling && we == Bit::Zero));
        let we_trig = we_async || (edge && we == Bit::One);
        let old = good.map(|ad| mem.get(ad)).unwrap_or(0);
        let mut new = old;
        if let Some(ad) = good {
            if we_trig {
                let d = to_long(&din) & mask(w);
                if be.is_empty() {
                    new = d;
                } else {
                    for (i, &b) in be.iter().enumerate() {
                        if b == Bit::One {
                            let byte = 0xffu64 << (i * 8);
                            new = (new & !byte) | (d & byte);
                        }
                    }
                }
                mem.set(ad, new & mask(w));
            }
        }
        let sep = m.separate;
        let out: Option<Value> = if oe == Bit::Zero {
            if !sep || a.bus == RamBus::SeparateControlled {
                Some(Value::floating(w))
            } else {
                None
            }
        } else if addr.has_error() {
            Some(Value::error(w))
        } else if good.is_none() {
            Some(Value::floating(w))
        } else if a.level || a.async_read {
            Some(Value::from_u64(w, new))
        } else if edge {
            Some(Value::from_u64(
                w,
                if a.read_after_write { new } else { old },
            ))
        } else {
            None
        };
        if let Some(v) = out {
            self.output(c, m.dout(0), v);
        }
    }

    /// Shift register, following Logisim's `ShiftRegister.propagate`.
    fn eval_shift_register(&mut self, c: usize, a: &crate::component::Attrs) {
        let len = a.length.max(1) as usize;
        let (clk, sh, clr) = (self.bit_in(c, 2), self.bit_in(c, 1), self.bit_in(c, 3));
        let ld = if a.parallel {
            self.bit_in(c, 5)
        } else {
            Bit::Zero
        };
        let input = self.input(c, 0);
        let loads: Vec<Value> = if a.parallel && ld == Bit::One {
            (0..len).map(|i| self.input(c, 6 + 2 * i)).collect()
        } else {
            vec![]
        };
        let CompState::ShiftReg {
            vals,
            pos,
            last_clk,
        } = &mut self.state[self.sidx[c] as usize]
        else {
            return;
        };
        let edge = Self::trigger(last_clk, clk, a.falling, false);
        let n = vals.len();
        let push = |vals: &mut Vec<Value>, pos: &mut usize, v: Value| {
            vals[*pos] = v;
            *pos = if *pos + 1 >= n { 0 } else { *pos + 1 };
        };
        if clr == Bit::One {
            vals.iter_mut().for_each(|v| *v = Value::zero(a.width));
            *pos = 0;
        } else if edge {
            if !loads.is_empty() {
                vals.iter_mut().for_each(|v| *v = Value::zero(a.width));
                *pos = 0;
                for i in (0..len).rev() {
                    push(vals, pos, loads[i]);
                }
            } else if sh != Bit::Zero {
                push(vals, pos, input);
            }
        }
        // stage k counted from the output end
        let get = |k: usize| vals[(*pos + k) % n];
        let out = get(0);
        let stages: Vec<Value> = if a.parallel {
            let count = if a.classic { len } else { len - 1 };
            (0..count).map(|i| get(len - 1 - i)).collect()
        } else {
            vec![]
        };
        self.output(c, 4, out);
        for (i, v) in stages.into_iter().enumerate() {
            self.output(c, 6 + 2 * i + 1, v);
        }
    }

    /// Type characters into a keyboard component (Enter = newline, backspace = 8).
    pub fn keyboard_type(&mut self, inst: u32, comp: usize, text: &str) {
        let Some(f) = self.flat(inst, comp) else {
            return;
        };
        let cap = self.design.comps[f].attrs.buflen.max(1) as usize;
        if let Some(CompState::Keyboard { buf, .. }) = self.state_mut(f) {
            for ch in text.chars() {
                let b = match ch {
                    '\r' | '\n' => b'\n',
                    c if (c as u32) < 128 => c as u8,
                    _ => b'?',
                };
                if buf.len() < cap {
                    buf.push(b);
                }
            }
            self.mark_dirty(f as u32);
            self.propagate();
        }
    }

    /// Characters waiting in a keyboard's buffer.
    pub fn keyboard_buffer(&self, inst: u32, comp: usize) -> String {
        match self.state_in(inst, comp) {
            CompState::Keyboard { buf, .. } => buf.iter().map(|&b| b as char).collect(),
            _ => String::new(),
        }
    }
}

/// Logisim's `TtyState.add`.
fn tty_add(done: &mut [String], row: &mut usize, cur: &mut String, ch: u8, cols: usize) {
    let commit = |done: &mut [String], row: &mut usize, cur: &mut String| {
        if done.is_empty() {
            cur.clear();
            return;
        }
        if *row >= done.len() {
            done.rotate_left(1);
            let last = done.len() - 1;
            done[last] = std::mem::take(cur);
        } else {
            done[*row] = std::mem::take(cur);
            *row += 1;
        }
    };
    match ch {
        12 => {
            *row = 0;
            cur.clear();
            done.iter_mut().for_each(|r| r.clear());
        }
        8 => {
            cur.pop();
        }
        b'\n' | b'\r' => commit(done, row, cur),
        c if c >= 0x20 && c != 0x7f => {
            if cur.chars().count() == cols {
                commit(done, row, cur);
            }
            cur.push(c as char);
        }
        _ => {}
    }
}

fn not_bit(b: Bit) -> Bit {
    match b {
        Bit::Zero => Bit::One,
        Bit::One => Bit::Zero,
        x => x,
    }
}

trait PinValue {
    fn buffered_or_zero(self) -> Value;
}
impl PinValue for Value {
    /// Pins always drive a defined value; floating bits become 0.
    fn buffered_or_zero(self) -> Value {
        Value {
            width: self.width,
            val: self.val & self.defined(),
            z: 0,
            x: 0,
        }
    }
}
