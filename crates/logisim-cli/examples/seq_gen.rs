//! Random *clocked* circuits for differential testing against Logisim-Evolution.
//!
//! Sequential parts (registers, counters, flip-flops, RAM) share one clock; their data
//! inputs read arbitrary signals, so feedback goes through storage only (no
//! combinational loops). A small register counter raises `halt` after a fixed number of
//! cycles, so `logisim-evolution -tty table` and `logisim-cli run` stop at the same point.
//!
//! usage: cargo run --example seq_gen -- OUT_DIR COUNT [SEED]

use logisim_core::component::RamBus;
use logisim_core::{Circuit, Component, Dir, Kind, PortDir, Project, Pt};

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
    fn pick<T: Copy>(&mut self, v: &[T]) -> T {
        v[self.below(v.len() as u64) as usize]
    }
    fn chance(&mut self, pct: u64) -> bool {
        self.below(100) < pct
    }
}

struct B {
    c: Circuit,
    signals: Vec<(String, u8)>,
    slot: i32,
    /// Inputs to connect at the end: (tunnel location, width).
    pending: Vec<(Pt, u8)>,
}

impl B {
    fn loc(&mut self) -> Pt {
        let i = self.slot;
        self.slot += 1;
        Pt::new(200 + (i % 8) * 300, 300 + (i / 8) * 300)
    }
    fn tunnel(&mut self, at: Pt, label: &str, width: u8) {
        let mut t = Component::new(Kind::Tunnel, at);
        t.attrs.label = label.into();
        t.attrs.width = width;
        self.c.components.push(t);
    }
    fn sig(&mut self, w: u8) -> String {
        let n = format!("s{}", self.signals.len());
        self.signals.push((n.clone(), w));
        n
    }
    fn constant(&mut self, rng: &mut Rng, w: u8) -> String {
        let at = self.loc();
        let mut k = Component::new(Kind::Constant, at);
        k.attrs.width = w;
        k.attrs.value = rng.next();
        self.c.components.push(k);
        let s = self.sig(w);
        self.tunnel(at, &s, w);
        s
    }
    fn existing(&mut self, rng: &mut Rng, w: u8) -> String {
        let c: Vec<String> = self
            .signals
            .iter()
            .filter(|s| s.1 == w)
            .map(|s| s.0.clone())
            .collect();
        if c.is_empty() || rng.chance(10) {
            self.constant(rng, w)
        } else {
            c[rng.below(c.len() as u64) as usize].clone()
        }
    }
}

fn circuit(rng: &mut Rng) -> Circuit {
    let mut b = B {
        c: Circuit::new("main"),
        signals: vec![],
        slot: 0,
        pending: vec![],
    };
    // clock
    let mut clk = Component::new(Kind::Clock, Pt::new(40, 40));
    clk.attrs.high = 1 + rng.below(2) as u32;
    clk.attrs.low = 1 + rng.below(2) as u32;
    // SEQ_RISING_ONLY: one plain clock and rising edges only, so a cycle-based
    // model of the exported Verilog can be compared step by step
    let rising_only = std::env::var_os("SEQ_RISING_ONLY").is_some();
    if rising_only {
        clk.attrs.high = 1;
        clk.attrs.low = 1;
    }
    b.c.components.push(clk);
    b.tunnel(Pt::new(40, 40), "clk", 1);

    // 1. sequential parts: outputs become signals now, inputs are wired at the end
    for _ in 0..3 + rng.below(5) {
        let kind = rng.pick(&[
            Kind::Register,
            Kind::Counter,
            Kind::DFlipFlop,
            Kind::TFlipFlop,
            Kind::JkFlipFlop,
            Kind::SrFlipFlop,
            Kind::Ram,
            Kind::ShiftRegister,
            Kind::Random,
            Kind::Ram,
            Kind::ShiftRegister,
        ]);
        let at = b.loc();
        let mut k = Component::new(kind, at);
        let a = &mut k.attrs;
        a.classic = rng.chance(50);
        a.falling = rng.chance(30) && !rising_only;
        a.width = rng.pick(&[1u8, 2, 3, 4]);
        match kind {
            Kind::Counter => {
                a.max = rng.next() & logisim_core::value::mask(a.width);
                a.on_goal = rng.below(4) as u8;
            }
            Kind::Ram => {
                a.addr_width = rng.pick(&[2u8, 3]);
                // asynchronous read is combinational (addr → data): could form loops
                a.async_read = false;
                a.read_after_write = rng.chance(50);
                a.bus = RamBus::Separate;
                match rng.below(3) {
                    0 => {
                        // line enables with a multi-word line
                        a.line_enables = true;
                        a.line = rng.pick(&[1u8, 2, 4]);
                        a.misaligned = rng.chance(50);
                        a.bus = if rng.chance(50) {
                            RamBus::Separate
                        } else {
                            RamBus::Bidir
                        };
                    }
                    1 => {
                        a.byte_enables = true;
                        a.width = rng.pick(&[9u8, 12, 16]);
                    }
                    _ => {}
                }
            }
            Kind::ShiftRegister => {
                a.length = 1 + rng.below(6) as u8;
                a.parallel = rng.chance(60);
            }
            Kind::Random => {
                a.width = rng.pick(&[3u8, 8, 16, 40]);
                a.seed = if rng.chance(20) {
                    -(1 + rng.below(9999) as i64)
                } else {
                    1 + rng.below(99999) as i64
                };
            }
            _ => {}
        }
        k.normalize();
        let ports = k.ports();
        for (pi, p) in ports.iter().enumerate() {
            let pt = at.add(p.off);
            let name = p.name.as_str();
            if p.dir == PortDir::Out {
                // a counter's carry depends combinationally on its up/down input
                if name == "carry" {
                    continue;
                }
                let s = b.sig(p.width);
                b.tunnel(pt, &s, p.width);
            } else if name == "clk" {
                b.tunnel(pt, "clk", 1);
            } else if matches!(name, "R" | "S" | "clr") {
                // asynchronous resets stay unconnected (timing-sensitive otherwise)
                let _ = pi;
            } else {
                b.pending.push((pt, p.width));
            }
        }
        b.c.components.push(k);
    }
    // 2. some combinational logic on top
    for _ in 0..3 + rng.below(6) {
        let kind = rng.pick(&[
            Kind::And,
            Kind::Or,
            Kind::Xor,
            Kind::Not,
            Kind::Adder,
            Kind::Mux,
            Kind::Comparator,
            Kind::Splitter,
        ]);
        let at = b.loc();
        let mut k = Component::new(kind, at);
        k.attrs.width = rng.pick(&[1u8, 2, 3, 4]);
        if kind == Kind::Splitter {
            k.attrs.width = rng.pick(&[2u8, 3, 4]);
            k.attrs.fanout = 2;
        }
        if kind.has_facing() {
            k.attrs.facing = rng.pick(&[Dir::East, Dir::West, Dir::North, Dir::South]);
        }
        k.normalize();
        let ports = k.ports();
        for (pi, p) in ports.iter().enumerate() {
            let out = if kind == Kind::Splitter {
                pi > 0
            } else {
                p.dir == PortDir::Out
            };
            let pt = at.add(p.off);
            if !out {
                let s = b.existing(rng, p.width);
                b.tunnel(pt, &s, p.width);
            }
        }
        for (pi, p) in ports.iter().enumerate() {
            let out = if kind == Kind::Splitter {
                pi > 0
            } else {
                p.dir == PortDir::Out
            };
            if out {
                let s = b.sig(p.width);
                b.tunnel(at.add(p.off), &s, p.width);
            }
        }
        b.c.components.push(k);
    }
    // 3. sequential inputs read anything
    for (pt, w) in std::mem::take(&mut b.pending) {
        let s = b.existing(rng, w);
        b.tunnel(pt, &s, w);
    }
    // 4. outputs
    let outs: Vec<(String, u8)> = b.signals.clone();
    for (k, (s, w)) in outs.iter().enumerate().filter(|(i, _)| i % 2 == 0).take(8) {
        let at = b.loc();
        let mut p = Component::new(Kind::Pin, at);
        p.attrs.output = true;
        p.attrs.width = *w;
        p.attrs.label = format!("o{k}");
        b.c.components.push(p);
        b.tunnel(at, s, *w);
    }
    // 5. halt after N rising edges: 6-bit register counter + comparator
    let n = 10 + rng.below(30);
    let base = Pt::new(200, 3000);
    let mut reg = Component::new(Kind::Register, base);
    reg.attrs.width = 6;
    let rp = reg.ports();
    b.tunnel(base.add(rp[0].off), "h_next", 6);
    b.tunnel(base.add(rp[1].off), "clk", 1);
    b.tunnel(base.add(rp[4].off), "h_q", 6);
    b.c.components.push(reg);
    let add_at = Pt::new(500, 3000);
    let mut add = Component::new(Kind::Adder, add_at);
    add.attrs.width = 6;
    let ap = add.ports();
    b.tunnel(add_at.add(ap[0].off), "h_q", 6);
    b.tunnel(add_at.add(ap[2].off), "h_next", 6);
    b.c.components.push(add);
    let mut one = Component::new(Kind::Constant, Pt::new(500, 3200));
    one.attrs.width = 6;
    b.c.components.push(one);
    b.tunnel(Pt::new(500, 3200), "h_one", 6);
    b.tunnel(add_at.add(ap[1].off), "h_one", 6);
    let cmp_at = Pt::new(800, 3000);
    let mut cmp = Component::new(Kind::Comparator, cmp_at);
    cmp.attrs.width = 6;
    cmp.attrs.mode = 1;
    let cp = cmp.ports();
    b.tunnel(cmp_at.add(cp[0].off), "h_q", 6);
    let mut lim = Component::new(Kind::Constant, Pt::new(800, 3200));
    lim.attrs.width = 6;
    lim.attrs.value = n;
    b.c.components.push(lim);
    b.tunnel(Pt::new(800, 3200), "h_lim", 6);
    b.tunnel(cmp_at.add(cp[1].off), "h_lim", 6);
    b.tunnel(cmp_at.add(cp[3].off), "halt_s", 1);
    b.c.components.push(cmp);
    let mut halt = Component::new(Kind::Pin, Pt::new(1000, 3000));
    halt.attrs.output = true;
    halt.attrs.label = "halt".into();
    b.c.components.push(halt);
    b.tunnel(Pt::new(1000, 3000), "halt_s", 1);
    b.c
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let dir = args.get(1).expect("OUT_DIR");
    let count: u32 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(10);
    let seed: u64 = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(99);
    std::fs::create_dir_all(dir).unwrap();
    for i in 0..count {
        let mut rng = Rng(seed ^ ((i as u64 + 1).wrapping_mul(0x9e3779b97f4a7c15)));
        for _ in 0..4 {
            rng.next();
        }
        let p = Project {
            circuits: vec![circuit(&mut rng)],
            main: 0,
            ..Default::default()
        };
        std::fs::write(format!("{dir}/seq{i:03}.circ"), logisim_circ::save(&p)).unwrap();
    }
}
