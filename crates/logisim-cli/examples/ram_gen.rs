//! A RAM with a 24-bit address that stores at the top address (memory-use test).
use logisim_core::{Circuit, Component, Dir, Kind, Project, Pt};
fn tunnel(c: &mut Circuit, at: Pt, label: &str, width: u8) {
    let mut t = Component::new(Kind::Tunnel, at);
    t.attrs.label = label.into();
    t.attrs.width = width;
    c.components.push(t);
}
fn main() {
    let out = std::env::args().nth(1).expect("OUT.circ");
    let mut c = Circuit::new("main");
    let mut clk = Component::new(Kind::Clock, Pt::new(40, 40));
    clk.attrs.label = "clk".into();
    c.components.push(clk);
    tunnel(&mut c, Pt::new(40, 40), "clk", 1);
    let mut ram = Component::new(Kind::Ram, Pt::new(400, 200));
    ram.attrs.addr_width = 24;
    ram.attrs.width = 8;
    ram.normalize();
    for spec in ram.ports() {
        let at = ram.loc.add(spec.off);
        let sig = match spec.name.as_str() {
            "A" => "addr",
            "Din" => "din",
            "Dout" => "dout",
            "we" | "oe" => "one",
            "clk" => "clk",
            _ => continue,
        };
        tunnel(&mut c, at, sig, spec.width.max(1));
    }
    c.components.push(ram);
    for (sig, w, v, y) in [
        ("addr", 24u8, 0xff_ffffu64, 400),
        ("din", 8, 0x5a, 460),
        ("one", 1, 1, 520),
    ] {
        let mut k = Component::new(Kind::Constant, Pt::new(100, y));
        k.attrs.width = w;
        k.attrs.value = v;
        c.components.push(k);
        tunnel(&mut c, Pt::new(100, y), sig, w);
    }
    let mut o = Component::new(Kind::Pin, Pt::new(700, 400));
    o.attrs.output = true;
    o.attrs.width = 8;
    o.attrs.label = "dout".into();
    o.attrs.facing = Dir::West;
    c.components.push(o);
    tunnel(&mut c, Pt::new(700, 400), "dout", 8);
    let p = Project {
        circuits: vec![c],
        main: 0,
        ..Default::default()
    };
    std::fs::write(out, logisim_circ::save(&p)).unwrap();
}
