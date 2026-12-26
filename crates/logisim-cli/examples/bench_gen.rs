//! Generate a sequential benchmark: N independent W-bit counters sharing one clock,
//! plus a `halt` output that goes high when counter 0 reaches all ones.
//!
//! Logisim-Evolution runs it headless with
//! `java -jar logisim-evolution.jar bench.circ -tty speed` (stops on `halt`).
//!
//! usage: cargo run --example bench_gen -- OUT.circ [COUNTERS] [WIDTH]

use logisim_core::{Circuit, Component, Kind, Project, Pt};

fn tunnel(c: &mut Circuit, at: Pt, label: &str, width: u8) {
    let mut t = Component::new(Kind::Tunnel, at);
    t.attrs.label = label.into();
    t.attrs.width = width;
    c.components.push(t);
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let out = args.get(1).expect("OUT.circ");
    let n: i32 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(32);
    let w: u8 = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(12);
    let mut c = Circuit::new("bench");
    c.components
        .push(Component::new(Kind::Clock, Pt::new(40, 40)));
    tunnel(&mut c, Pt::new(40, 40), "clk", 1);
    for i in 0..n {
        let (x, y) = (200 + (i % 8) * 200, 120 + (i / 8) * 160);
        let mut reg = Component::new(Kind::Register, Pt::new(x, y));
        reg.attrs.width = w;
        let q = format!("q{i}");
        let d = format!("d{i}");
        for (p, spec) in reg.ports().iter().enumerate() {
            let at = reg.loc.add(spec.off);
            match p {
                0 => tunnel(&mut c, at, &d, w),
                1 => tunnel(&mut c, at, "clk", 1),
                4 => tunnel(&mut c, at, &q, w),
                _ => {}
            }
        }
        c.components.push(reg);
        let mut add = Component::new(Kind::Adder, Pt::new(x + 120, y + 100));
        add.attrs.width = w;
        let mut one = Component::new(Kind::Constant, Pt::new(x + 40, y + 140));
        one.attrs.width = w;
        let ports = add.ports();
        tunnel(&mut c, add.loc.add(ports[0].off), &q, w);
        tunnel(&mut c, add.loc.add(ports[2].off), &d, w);
        // constant 1 on input b
        let b = add.loc.add(ports[1].off);
        c.add_wire(one.loc, Pt::new(b.x, one.loc.y));
        c.add_wire(Pt::new(b.x, one.loc.y), b);
        c.components.push(add);
        c.components.push(one);
    }
    // halt = AND of all bits of counter 0
    let mut sp = Component::new(Kind::Splitter, Pt::new(100, -300));
    sp.attrs.width = w;
    sp.attrs.fanout = w;
    sp.attrs.bit_end = (1..=w).collect();
    tunnel(&mut c, sp.loc, "q0", w);
    let mut and = Component::new(Kind::And, Pt::new(400, -300));
    and.attrs.inputs = w;
    and.attrs.size = 70;
    let ins = and.ports();
    for e in 1..=w {
        tunnel(&mut c, sp.loc.add(sp.splitter_end(e)), &format!("b{e}"), 1);
        tunnel(
            &mut c,
            and.loc.add(ins[e as usize - 1].off),
            &format!("b{e}"),
            1,
        );
    }
    c.components.push(sp);
    c.components.push(and);
    let mut halt = Component::new(Kind::Pin, Pt::new(460, -300));
    halt.attrs.output = true;
    halt.attrs.label = "halt".into();
    c.components.push(halt);
    c.add_wire(Pt::new(400, -300), Pt::new(460, -300));
    let p = Project {
        circuits: vec![c],
        main: 0,
        ..Default::default()
    };
    std::fs::write(out, logisim_circ::save(&p)).unwrap();
}
