//! Write a "gallery" circuit with every supported component in many attribute
//! combinations (facings, appearances, sizes, …). Used to compare port geometry with
//! Logisim-Evolution (`scripts/Dump.java`) — including components that a truth table
//! cannot exercise (flip-flops, counters, RAM, I/O).
//!
//! usage: cargo run --example gallery_gen -- OUT.circ

use logisim_core::component::{RamBus, SplitAppear};
use logisim_core::{Appearance, Circuit, Component, Dir, Kind, Project, Pt};

fn main() {
    let out = std::env::args().nth(1).expect("OUT.circ");
    let mut c = Circuit::new("main");
    let mut slot = 0;
    let mut place = |c: &mut Circuit, k: Component| {
        let mut k = k;
        k.loc = Pt::new(300 + (slot % 10) * 400, 300 + (slot / 10) * 400);
        slot += 1;
        k.normalize();
        c.components.push(k);
    };
    let dirs = [Dir::East, Dir::West, Dir::North, Dir::South];
    for &kind in Kind::ALL {
        if matches!(kind, Kind::Text) {
            continue;
        }
        let base = Component::new(kind, Pt::new(0, 0));
        let mut variants: Vec<Component> = vec![];
        for &d in &dirs {
            let mut k = base.clone();
            if kind.has_facing() {
                k.attrs.facing = d;
            }
            variants.push(k);
        }
        let mut extra = vec![];
        for v in &variants {
            let mut k = v.clone();
            match kind {
                k2 if k2.is_gate() => {
                    for (inputs, size) in [(3, 30), (4, 70), (5, 50), (7, 70)] {
                        let mut g = k.clone();
                        g.attrs.inputs = inputs;
                        g.attrs.size = size;
                        g.attrs.negate = 0b101;
                        extra.push(g);
                    }
                }
                Kind::Mux | Kind::Demux | Kind::Decoder => {
                    for (sel, bl, en, size) in [
                        (2, false, true, 20),
                        (3, true, true, 30),
                        (1, false, false, 20),
                    ] {
                        let mut g = k.clone();
                        g.attrs.select = sel;
                        g.attrs.select_bl = bl;
                        g.attrs.enable = en;
                        g.attrs.size = size;
                        extra.push(g);
                    }
                }
                Kind::PriorityEncoder => {
                    let mut g = k.clone();
                    g.attrs.select = 2;
                    extra.push(g);
                }
                Kind::BitSelector => {
                    let mut g = k.clone();
                    g.attrs.select_bl = false;
                    g.attrs.width = 12;
                    g.attrs.group = 3;
                    extra.push(g);
                }
                Kind::ControlledBuffer | Kind::ControlledInverter => {
                    let mut g = k.clone();
                    g.attrs.control_left = true;
                    g.attrs.size = 20;
                    extra.push(g);
                }
                Kind::DipSwitch => {
                    let mut g = k.clone();
                    g.attrs.count = 3;
                    extra.push(g);
                }
                Kind::Splitter => {
                    for (fan, w, ap, sp) in [
                        (3, 5, SplitAppear::Right, 2),
                        (4, 4, SplitAppear::Center, 1),
                        (2, 6, SplitAppear::Legacy, 1),
                    ] {
                        let mut g = k.clone();
                        g.attrs.fanout = fan;
                        g.attrs.width = w;
                        g.attrs.appear = ap;
                        g.attrs.spacing = sp;
                        g.attrs.bit_end = logisim_core::Attrs::default_bit_end(fan, w);
                        extra.push(g);
                    }
                }
                Kind::SevenSegment => {
                    let mut g = k.clone();
                    g.attrs.dp = false;
                    extra.push(g);
                }
                _ => {}
            }
            k.attrs.label = String::new();
            let _ = &mut k;
        }
        if kind.has_appearance() {
            for v in variants.clone() {
                let mut k = v;
                k.attrs.classic = !k.attrs.classic;
                extra.push(k);
            }
        }
        match kind {
            Kind::Ram => {
                for bus in [RamBus::Separate, RamBus::Bidir] {
                    for (lvl, clr, w) in [(false, true, 1), (true, false, 8), (false, false, 16)] {
                        for classic in [false, true] {
                            let mut k = base.clone();
                            k.attrs.bus = bus;
                            k.attrs.level = lvl;
                            k.attrs.clear_pin = clr;
                            k.attrs.width = w;
                            k.attrs.classic = classic;
                            extra.push(k);
                        }
                    }
                }
                // line enables with multi-word lines, and byte enables
                for bus in [RamBus::Separate, RamBus::Bidir] {
                    for line in [1u8, 2, 4, 8] {
                        for (classic, lvl, w) in
                            [(false, false, 8u8), (true, false, 1), (false, true, 16)]
                        {
                            let mut k = base.clone();
                            k.attrs.bus = bus;
                            k.attrs.line_enables = true;
                            k.attrs.line = line;
                            k.attrs.classic = classic;
                            k.attrs.level = lvl;
                            k.attrs.width = w;
                            k.attrs.clear_pin = line == 2;
                            extra.push(k);
                        }
                    }
                    for (w, lvl, classic) in [
                        (9u8, false, false),
                        (16, false, true),
                        (32, false, false),
                        (64, false, true),
                        (16, true, false),
                    ] {
                        let mut k = base.clone();
                        k.attrs.bus = bus;
                        k.attrs.byte_enables = true;
                        k.attrs.width = w;
                        k.attrs.level = lvl;
                        k.attrs.classic = classic;
                        extra.push(k);
                    }
                }
            }
            Kind::ShiftRegister => {
                for (len, par, w) in [
                    (1u8, true, 1u8),
                    (3, true, 4),
                    (5, false, 8),
                    (12, true, 16),
                ] {
                    for classic in [false, true] {
                        let mut k = base.clone();
                        k.attrs.length = len;
                        k.attrs.parallel = par;
                        k.attrs.width = w;
                        k.attrs.classic = classic;
                        extra.push(k);
                    }
                }
            }
            Kind::Tty => {
                for (r, cl) in [(1u8, 1u8), (2, 3), (12, 40), (24, 80)] {
                    let mut k = base.clone();
                    k.attrs.rows = r;
                    k.attrs.cols = cl;
                    extra.push(k);
                }
            }
            Kind::LedMatrix => {
                for input in 0..3u8 {
                    for (r, cl) in [(1u8, 4u8), (7, 5), (8, 8), (3, 12)] {
                        for bl in [true, false] {
                            let mut k = base.clone();
                            k.attrs.matrix_input = input;
                            k.attrs.rows = r;
                            k.attrs.cols = cl;
                            k.attrs.select_bl = bl;
                            extra.push(k);
                        }
                    }
                }
            }
            Kind::Rom | Kind::Counter => {
                if kind == Kind::Rom {
                    for line in [2u8, 4, 8] {
                        for (w, classic) in [(1u8, false), (8, true), (16, false)] {
                            let mut k = base.clone();
                            k.attrs.line = line;
                            k.attrs.width = w;
                            k.attrs.classic = classic;
                            extra.push(k);
                        }
                    }
                }
                for w in [1u8, 3, 12, 20] {
                    for classic in [false, true] {
                        let mut k = base.clone();
                        k.attrs.width = w;
                        k.attrs.classic = classic;
                        extra.push(k);
                    }
                }
            }
            Kind::BitExtender => {
                let mut k = base.clone();
                k.attrs.ext = 3;
                extra.push(k);
            }
            Kind::Shifter => {
                for w in [1u8, 5, 16, 33] {
                    let mut k = base.clone();
                    k.attrs.width = w;
                    extra.push(k);
                }
            }
            _ => {}
        }
        if !kind.has_facing() {
            variants.truncate(1);
        }
        for k in variants.into_iter().chain(extra) {
            place(&mut c, k);
        }
    }
    // Subcircuits in each appearance, each facing.
    let mut subs = vec![];
    for (i, ap) in [
        Appearance::Classic,
        Appearance::Evolution,
        Appearance::HolyCross,
    ]
    .into_iter()
    .enumerate()
    {
        for fixed in [false, true] {
            let mut s = Circuit::new(&format!("sub{i}{}", fixed as u8));
            s.appearance = ap;
            s.fixed_box = fixed;
            let pins = [
                (Pt::new(100, 100), false, Dir::East, "a"),
                (Pt::new(100, 200), false, Dir::South, "carry_in"),
                (Pt::new(100, 150), false, Dir::North, "x"),
                (Pt::new(400, 120), true, Dir::West, "sum"),
                (Pt::new(400, 180), true, Dir::North, "Q"),
                (Pt::new(300, 60), false, Dir::West, "en"),
            ];
            for (loc, out, f, l) in pins {
                let mut p = Component::new(Kind::Pin, loc);
                p.attrs.output = out;
                p.attrs.facing = f;
                p.attrs.label = l.into();
                p.attrs.width = if l == "sum" { 4 } else { 1 };
                s.components.push(p);
            }
            subs.push(s);
        }
    }
    for s in &subs {
        for &d in &dirs {
            let mut k = Component::new(Kind::Subcircuit, Pt::new(0, 0));
            k.attrs.circuit = s.name.clone();
            k.attrs.facing = d;
            place(&mut c, k);
        }
    }
    let mut circuits = vec![c];
    circuits.extend(subs);
    let mut p = Project {
        circuits,
        main: 0,
        ..Default::default()
    };
    p.refresh_subcircuits();
    std::fs::write(out, logisim_circ::save(&p)).unwrap();
}
