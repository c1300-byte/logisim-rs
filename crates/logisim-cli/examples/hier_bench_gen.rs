//! Generate a hierarchical, gate-level benchmark: N 8-bit counters, each a
//! subcircuit `cnt8` built from eight `fa` (full adder) subcircuit instances.
//! Output pin `q0` shows counter 0. Run it with `logisim-cli bench FILE --ticks N`.
//!
//! usage: cargo run --example hier_bench_gen -- OUT.circ [COUNTERS]

use logisim_core::component::PortDir;
use logisim_core::{Circuit, Component, Dir, Kind, Project, Pt};

fn tunnel(c: &mut Circuit, at: Pt, label: &str, width: u8) {
    let mut t = Component::new(Kind::Tunnel, at);
    t.attrs.label = label.into();
    t.attrs.width = width;
    c.components.push(t);
}

fn pin(c: &mut Circuit, at: Pt, label: &str, width: u8, output: bool) {
    let mut p = Component::new(Kind::Pin, at);
    p.attrs.label = label.into();
    p.attrs.width = width;
    p.attrs.output = output;
    p.attrs.facing = if output { Dir::West } else { Dir::East };
    c.components.push(p);
    tunnel(c, at, label, width);
}

/// Add `k` with a tunnel on each named port.
fn hook(c: &mut Circuit, k: Component, map: &[(&str, &str)]) {
    for pt in k.ports() {
        if let Some((_, sig)) = map.iter().find(|(n, _)| *n == pt.name) {
            tunnel(c, k.loc.add(pt.off), sig, pt.width.max(1));
        }
    }
    c.components.push(k);
}

fn full_adder() -> Circuit {
    let mut c = Circuit::new("fa");
    pin(&mut c, Pt::new(40, 40), "a", 1, false);
    pin(&mut c, Pt::new(40, 100), "b", 1, false);
    pin(&mut c, Pt::new(40, 160), "cin", 1, false);
    pin(&mut c, Pt::new(600, 40), "s", 1, true);
    pin(&mut c, Pt::new(600, 160), "cout", 1, true);
    let gate = |kind, x, y| Component::new(kind, Pt::new(x, y));
    hook(
        &mut c,
        gate(Kind::Xor, 240, 60),
        &[("in0", "a"), ("in1", "b"), ("out", "x1")],
    );
    hook(
        &mut c,
        gate(Kind::Xor, 400, 60),
        &[("in0", "x1"), ("in1", "cin"), ("out", "s")],
    );
    hook(
        &mut c,
        gate(Kind::And, 240, 200),
        &[("in0", "a"), ("in1", "b"), ("out", "c1")],
    );
    hook(
        &mut c,
        gate(Kind::And, 240, 300),
        &[("in0", "x1"), ("in1", "cin"), ("out", "c2")],
    );
    hook(
        &mut c,
        gate(Kind::Or, 400, 260),
        &[("in0", "c1"), ("in1", "c2"), ("out", "cout")],
    );
    c
}

/// Instance of `name`, with its subcircuit shape filled in from `p`.
fn instance(p: &Project, name: &str, loc: Pt) -> Component {
    let mut q = p.clone();
    let mut k = Component::new(Kind::Subcircuit, loc);
    k.attrs.circuit = name.into();
    q.circuits[0].components.push(k);
    q.refresh_subcircuits();
    q.circuits[0].components.pop().unwrap()
}

fn port_names(k: &Component) -> Vec<(String, PortDir)> {
    k.ports().into_iter().map(|p| (p.name, p.dir)).collect()
}

fn counter8(p: &Project) -> Circuit {
    let mut c = Circuit::new("cnt8");
    pin(&mut c, Pt::new(40, 40), "clk", 1, false);
    pin(&mut c, Pt::new(1400, 40), "q", 8, true);
    let reg = Component::new(Kind::Register, Pt::new(200, 120));
    let mut reg = reg;
    reg.attrs.width = 8;
    for (i, spec) in reg.ports().iter().enumerate() {
        let at = reg.loc.add(spec.off);
        match i {
            0 => tunnel(&mut c, at, "d", 8),
            1 => tunnel(&mut c, at, "clk", 1),
            4 => tunnel(&mut c, at, "q", 8),
            _ => {}
        }
    }
    c.components.push(reg);
    for (bus, bit, x) in [("q", "q", 300), ("d", "s", 1200)] {
        let mut sp = Component::new(Kind::Splitter, Pt::new(x, 400));
        sp.attrs.width = 8;
        sp.attrs.fanout = 8;
        sp.attrs.bit_end = (1..=8).collect();
        sp.normalize();
        tunnel(&mut c, sp.loc, bus, 8);
        for e in 1..=8u8 {
            tunnel(
                &mut c,
                sp.loc.add(sp.splitter_end(e)),
                &format!("{bit}{}", e - 1),
                1,
            );
        }
        c.components.push(sp);
    }
    let mut one = Component::new(Kind::Constant, Pt::new(400, 100));
    one.attrs.value = 1;
    tunnel(&mut c, one.loc, "c0", 1);
    c.components.push(one);
    let mut zero = Component::new(Kind::Constant, Pt::new(400, 140));
    zero.attrs.value = 0;
    tunnel(&mut c, zero.loc, "zero", 1);
    c.components.push(zero);
    for i in 0..8 {
        let k = instance(p, "fa", Pt::new(600 + 60 * (i % 2), 160 + 120 * i));
        let names = port_names(&k);
        let mut map: Vec<(String, String)> = vec![];
        for (n, _) in &names {
            let sig = match n.as_str() {
                "a" => format!("q{i}"),
                "b" => "zero".into(),
                "cin" => format!("c{i}"),
                "s" => format!("s{i}"),
                "cout" => format!("c{}", i + 1),
                _ => continue,
            };
            map.push((n.clone(), sig));
        }
        let m: Vec<(&str, &str)> = map.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
        hook(&mut c, k, &m);
    }
    c
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let out = args.get(1).expect("OUT.circ");
    let n: i32 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(256);
    let mut p = Project {
        circuits: vec![full_adder()],
        main: 0,
        ..Default::default()
    };
    p.refresh_subcircuits();
    let cnt = counter8(&p);
    p.circuits.push(cnt);
    p.refresh_subcircuits();
    let mut main = Circuit::new("main");
    main.components
        .push(Component::new(Kind::Clock, Pt::new(40, 40)));
    tunnel(&mut main, Pt::new(40, 40), "clk", 1);
    pin(&mut main, Pt::new(40, 200), "q0", 8, true);
    let mut q = p.clone();
    q.circuits.insert(0, Circuit::new("tmp"));
    for i in 0..n {
        let k = instance(
            &q,
            "cnt8",
            Pt::new(400 + 300 * (i % 32), 200 + 200 * (i / 32)),
        );
        let q_sig = if i == 0 {
            "q0".to_string()
        } else {
            format!("n{i}")
        };
        hook(&mut main, k, &[("clk", "clk"), ("q", &q_sig)]);
    }
    p.circuits.insert(0, main);
    p.refresh_subcircuits();
    std::fs::write(out, logisim_circ::save(&p)).unwrap();
}
