//! Generate random combinational circuits for differential testing against
//! Logisim-Evolution (`java -jar logisim-evolution.jar -tty table file.circ`).
//!
//! Every component port is attached to a tunnel sitting exactly on the port, so the
//! test checks port geometry, attribute I/O and logic semantics all at once.
//!
//! usage: cargo run --example fuzz_gen -- OUT_DIR COUNT [SEED]

use logisim_core::component::SplitAppear;
use logisim_core::{Circuit, Component, Dir, Kind, Project, Pt};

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

struct Builder {
    c: Circuit,
    signals: Vec<(String, u8)>,
    slot: i32,
}

impl Builder {
    fn place(&mut self, comp: Component) -> usize {
        self.c.components.push(comp);
        self.c.components.len() - 1
    }
    fn next_loc(&mut self) -> Pt {
        let i = self.slot;
        self.slot += 1;
        Pt::new(200 + (i % 8) * 250, 200 + (i / 8) * 250)
    }
    fn tunnel(&mut self, at: Pt, label: &str, width: u8) {
        let mut t = Component::new(Kind::Tunnel, at);
        t.attrs.label = label.to_string();
        t.attrs.width = width;
        self.c.components.push(t);
    }
    fn new_signal(&mut self, width: u8) -> String {
        let name = format!("s{}", self.signals.len());
        self.signals.push((name.clone(), width));
        name
    }
    /// A random existing signal of this width, or a constant if none exists.
    fn source(&mut self, rng: &mut Rng, width: u8) -> String {
        let cands: Vec<String> = self
            .signals
            .iter()
            .filter(|(_, w)| *w == width)
            .map(|(n, _)| n.clone())
            .collect();
        if !cands.is_empty() && !rng.chance(10) {
            return cands[rng.below(cands.len() as u64) as usize].clone();
        }
        let loc = self.next_loc();
        let mut k = Component::new(Kind::Constant, loc);
        k.attrs.width = width;
        k.attrs.value = rng.next();
        k.attrs.facing = rng.pick(&Dir::ALL);
        self.place(k);
        let s = self.new_signal(width);
        self.tunnel(loc, &s, width);
        s
    }
    /// Attach tunnels to every port: inputs read random signals, outputs make new ones.
    fn wire_up(&mut self, rng: &mut Rng, idx: usize) {
        // Inputs first, so a component never reads its own outputs (no combinational loops).
        let comp = self.c.components[idx].clone();
        let ports = comp.ports();
        let is_out = |p: usize| match comp.kind {
            Kind::Splitter => p > 0,
            _ => ports[p].dir == logisim_core::PortDir::Out,
        };
        for pass_outputs in [false, true] {
            for (p, spec) in ports.iter().enumerate() {
                if is_out(p) != pass_outputs {
                    continue;
                }
                let at = comp.loc.add(spec.off);
                let label = if pass_outputs {
                    self.new_signal(spec.width)
                } else {
                    self.source(rng, spec.width)
                };
                self.tunnel(at, &label, spec.width);
            }
        }
    }
}

fn random_circuit(rng: &mut Rng, name: &str, max_bits: u8, child: Option<&Circuit>) -> Circuit {
    let mut b = Builder {
        c: Circuit::new(name),
        signals: vec![],
        slot: 0,
    };
    // Inputs: at most 10 bits so Logisim's truth table stays small.
    let mut bits = 0;
    let n_in = 2 + rng.below(3);
    for i in 0..n_in {
        let w = rng.pick(&[1u8, 1, 2, 3, 4]).min(max_bits - bits).max(1);
        if bits + w > max_bits {
            break;
        }
        bits += w;
        let loc = b.next_loc();
        let mut p = Component::new(Kind::Pin, loc);
        p.attrs.width = w;
        p.attrs.label = format!(
            "i{i}{}",
            "x".repeat(rng.below(4) as usize * (child.is_none()) as usize)
        );
        p.attrs.facing = rng.pick(&Dir::ALL);
        b.place(p);
        let s = b.new_signal(w);
        b.tunnel(loc, &s, w);
    }
    let n_comp = 4 + rng.below(10);
    for _ in 0..n_comp {
        let loc = b.next_loc();
        let kind = rng.pick(&[
            Kind::And,
            Kind::Or,
            Kind::Nand,
            Kind::Nor,
            Kind::Xor,
            Kind::Xnor,
            Kind::Not,
            Kind::Buffer,
            Kind::Mux,
            Kind::Adder,
            Kind::Splitter,
            Kind::Splitter,
            Kind::Subtractor,
            Kind::Multiplier,
            Kind::Divider,
            Kind::Negator,
            Kind::Comparator,
            Kind::Shifter,
            Kind::Demux,
            Kind::Decoder,
            Kind::PriorityEncoder,
            Kind::BitSelector,
            Kind::BitExtender,
            Kind::ControlledBuffer,
            Kind::ControlledInverter,
            Kind::Rom,
        ]);
        let mut c = Component::new(kind, loc);
        let a = &mut c.attrs;
        let w = rng.pick(&[1u8, 1, 2, 3, 4]);
        a.width = w;
        if kind.has_facing() {
            a.facing = rng.pick(&Dir::ALL);
        }
        match kind {
            k if k.is_gate() => {
                a.inputs = rng.pick(&[2u8, 2, 3, 4, 5]);
                a.size = rng.pick(&[30u8, 50, 70]);
                if rng.chance(30) {
                    a.negate = rng.next() & ((1 << a.inputs) - 1);
                }
                a.xor_odd = rng.chance(50);
            }
            Kind::Not => a.size = rng.pick(&[20u8, 30]),
            Kind::ControlledInverter => {
                a.size = rng.pick(&[20u8, 30]);
                a.control_left = rng.chance(50);
            }
            Kind::ControlledBuffer => a.control_left = rng.chance(50),
            Kind::Mux | Kind::Demux | Kind::Decoder => {
                a.select = rng.pick(&[1u8, 1, 2]);
                if kind == Kind::Mux {
                    a.size = rng.pick(&[20u8, 30]);
                }
                a.select_bl = rng.chance(50);
                a.enable = rng.chance(30);
                a.tristate = kind != Kind::Mux && rng.chance(30);
                a.disabled_floating = rng.chance(30);
            }
            Kind::PriorityEncoder => {
                a.select = rng.pick(&[1u8, 2, 2]);
                a.disabled_floating = rng.chance(30);
            }
            Kind::BitSelector => {
                a.width = rng.pick(&[2u8, 3, 5, 8]);
                a.group = 1 + rng.below(a.width.min(3) as u64) as u8;
                a.select_bl = rng.chance(50);
            }
            Kind::BitExtender => {
                a.in_width = rng.pick(&[1u8, 2, 3, 4]);
                a.width = rng.pick(&[1u8, 2, 4, 6]);
                a.ext = rng.below(4) as u8;
            }
            Kind::Subtractor
            | Kind::Multiplier
            | Kind::Divider
            | Kind::Negator
            | Kind::Comparator
            | Kind::Shifter => {
                a.width = rng.pick(&[1u8, 2, 3, 4, 5]);
                a.mode = if kind == Kind::Divider {
                    0
                } else {
                    rng.below(2) as u8
                };
                a.shift = rng.below(5) as u8;
            }
            Kind::Rom => {
                a.addr_width = rng.pick(&[2u8, 3, 4]);
                a.width = rng.pick(&[1u8, 2, 3, 8]);
                a.classic = rng.chance(50);
                a.line = rng.pick(&[1u8, 1, 2, 4, 8]);
                a.misaligned = rng.chance(50);
                let mut img = logisim_core::MemImage::default();
                for ad in 0..(1u64 << a.addr_width) {
                    if rng.chance(70) {
                        img.set(ad, rng.next() & logisim_core::value::mask(a.width));
                    }
                }
                a.contents = std::sync::Arc::new(img);
            }
            Kind::Splitter => {
                a.width = rng.pick(&[2u8, 3, 4]);
                a.fanout = 1 + rng.below(a.width as u64) as u8;
                a.appear = rng.pick(&[SplitAppear::Left, SplitAppear::Right, SplitAppear::Center]);
                a.spacing = rng.pick(&[1u8, 1, 2]);
                loop {
                    let m: Vec<u8> = (0..a.width)
                        .map(|_| rng.below(a.fanout as u64 + 1) as u8)
                        .collect();
                    if (1..=a.fanout).all(|e| m.contains(&e)) {
                        a.bit_end = m;
                        break;
                    }
                }
            }
            _ => {}
        }
        c.normalize();
        let idx = b.place(c);
        b.wire_up(rng, idx);
    }
    // Subcircuit instances of `child`, in random orientations.
    if let Some(ch) = child {
        let shape = std::sync::Arc::new(logisim_core::subcirc::compute_shape(ch));
        for _ in 0..1 + rng.below(2) {
            let loc = Pt::new(200 + (b.slot % 4) * 500, 2400 + (b.slot / 4) * 500);
            b.slot += 1;
            let mut k = Component::new(Kind::Subcircuit, loc);
            k.attrs.circuit = ch.name.clone();
            k.attrs.facing = rng.pick(&Dir::ALL);
            k.attrs.sub = Some(shape.clone());
            let idx = b.place(k);
            b.wire_up(rng, idx);
        }
    }
    // Outputs: the last few signals produced.
    let n_out = 3.min(b.signals.len());
    let outs: Vec<(String, u8)> = b.signals.iter().rev().take(n_out).cloned().collect();
    for (k, (s, w)) in outs.into_iter().enumerate() {
        let loc = b.next_loc();
        let mut p = Component::new(Kind::Pin, loc);
        p.attrs.output = true;
        p.attrs.width = w;
        p.attrs.label = format!("o{k}");
        p.attrs.facing = rng.pick(&Dir::ALL);
        b.place(p);
        b.tunnel(loc, &s, w);
    }
    b.c
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let dir = args.get(1).expect("OUT_DIR");
    let count: u32 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(10);
    let seed: u64 = args
        .get(3)
        .and_then(|s| s.parse().ok())
        .unwrap_or(0x9e3779b97f4a7c15);
    std::fs::create_dir_all(dir).unwrap();
    for i in 0..count {
        let mut rng = Rng(seed ^ ((i as u64 + 1).wrapping_mul(0x2545f4914f6cdd1d)));
        for _ in 0..4 {
            rng.next();
        }
        let with_sub = i % 2 == 1;
        let child = with_sub.then(|| {
            let mut ch = random_circuit(&mut rng, "sub", 6, None);
            ch.appearance = rng.pick(&[
                logisim_core::Appearance::Classic,
                logisim_core::Appearance::Evolution,
                logisim_core::Appearance::HolyCross,
            ]);
            ch.fixed_box = rng.chance(50);
            ch
        });
        let main = random_circuit(&mut rng, "main", 10, child.as_ref());
        let mut circuits = vec![main];
        circuits.extend(child);
        let mut p = Project {
            circuits,
            main: 0,
            ..Default::default()
        };
        p.refresh_subcircuits();
        std::fs::write(format!("{dir}/fuzz{i:03}.circ"), logisim_circ::save(&p)).unwrap();
    }
}
