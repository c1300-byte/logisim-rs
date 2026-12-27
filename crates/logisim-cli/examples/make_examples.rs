//! Write the example circuits shipped in `examples/`.
//!
//! usage: cargo run --example make_examples -- OUT_DIR

use std::sync::Arc;

use logisim_core::{Circuit, Component, Dir, Kind, MemImage, Project, Pt};

fn p(x: i32, y: i32) -> Pt {
    Pt::new(x, y)
}

fn pin(c: &mut Circuit, at: Pt, label: &str, width: u8, output: bool, facing: Dir) {
    let mut k = Component::new(Kind::Pin, at);
    k.attrs.label = label.into();
    k.attrs.width = width;
    k.attrs.output = output;
    k.attrs.facing = facing;
    c.components.push(k);
}

fn wires(c: &mut Circuit, path: &[(i32, i32)]) {
    for w in path.windows(2) {
        c.add_wire(p(w[0].0, w[0].1), p(w[1].0, w[1].1));
    }
}

fn half_adder() -> Circuit {
    let mut c = Circuit::new("half_adder");
    pin(&mut c, p(60, 100), "a", 1, false, Dir::East);
    pin(&mut c, p(60, 180), "b", 1, false, Dir::East);
    c.components.push(Component::new(Kind::Xor, p(260, 120))); // in (200,100) (200,140)
    c.components.push(Component::new(Kind::And, p(260, 220))); // in (210,200) (210,240)
    pin(&mut c, p(340, 120), "sum", 1, true, Dir::West);
    pin(&mut c, p(340, 220), "carry", 1, true, Dir::West);
    wires(&mut c, &[(60, 100), (200, 100)]);
    wires(&mut c, &[(120, 100), (120, 240), (210, 240)]);
    wires(&mut c, &[(60, 180), (160, 180)]);
    wires(&mut c, &[(160, 140), (160, 200), (210, 200)]);
    wires(&mut c, &[(160, 140), (200, 140)]);
    wires(&mut c, &[(260, 120), (340, 120)]);
    wires(&mut c, &[(260, 220), (340, 220)]);
    c
}

fn counter() -> Circuit {
    let mut c = Circuit::new("counter4");
    let mut reg = Component::new(Kind::Register, p(400, 200)); // D(400,230) clk(400,270) clr(430,290) Q(460,230)
    reg.attrs.width = 4;
    reg.attrs.label = "count_reg".into();
    c.components.push(reg);
    let mut add = Component::new(Kind::Adder, p(380, 230)); // a(340,220) b(340,240) sum(380,230)
    add.attrs.width = 4;
    c.components.push(add);
    let mut one = Component::new(Kind::Constant, p(320, 240));
    one.attrs.width = 4;
    one.attrs.value = 1;
    c.components.push(one);
    c.components.push(Component::new(Kind::Clock, p(360, 270)));
    pin(&mut c, p(430, 330), "reset", 1, false, Dir::North);
    pin(&mut c, p(560, 230), "count", 4, true, Dir::West);
    let mut probe = Component::new(Kind::Led, p(560, 280));
    probe.attrs.label = "msb".into();
    c.components.push(probe);
    let mut split = Component::new(Kind::Splitter, p(500, 230));
    split.attrs.width = 4;
    split.attrs.fanout = 4;
    split.attrs.bit_end = vec![1, 2, 3, 4];
    split.attrs.facing = Dir::South; // ends at (540..510, 250)
    c.components.push(split);
    wires(&mut c, &[(380, 230), (400, 230)]);
    wires(
        &mut c,
        &[
            (460, 230),
            (480, 230),
            (480, 160),
            (320, 160),
            (320, 220),
            (340, 220),
        ],
    );
    wires(&mut c, &[(320, 240), (340, 240)]);
    wires(&mut c, &[(480, 230), (560, 230)]);
    wires(&mut c, &[(360, 270), (400, 270)]);
    wires(&mut c, &[(430, 290), (430, 330)]);
    // MSB of the count to an LED via the splitter's last end.
    let msb = c
        .components
        .last()
        .unwrap()
        .loc
        .add(c.components.last().unwrap().splitter_end(4));
    wires(&mut c, &[(msb.x, msb.y), (msb.x, 280), (560, 280)]);
    c
}

/// A tunnel whose tip sits on `at`, pointing toward the port it connects.
fn tun(c: &mut Circuit, at: Pt, label: &str, width: u8, facing: Dir) {
    let mut t = Component::new(Kind::Tunnel, at);
    t.attrs.label = label.into();
    t.attrs.width = width;
    t.attrs.facing = facing;
    c.components.push(t);
}

/// Put a tunnel on every port of component `k` named in `map` (port name → signal).
fn hook(c: &mut Circuit, k: Component, map: &[(&str, &str)]) {
    for pt in k.ports() {
        if let Some((_, sig)) = map.iter().find(|(n, _)| *n == pt.name) {
            let at = k.loc.add(pt.off);
            let facing = if pt.dir == logisim_core::component::PortDir::Out {
                Dir::West
            } else {
                Dir::East
            };
            // adaptive-width ports (probes) take the signal's width from its other tunnels
            let w = if pt.width == 0 {
                c.components
                    .iter()
                    .find(|t| t.kind == Kind::Tunnel && t.attrs.label == *sig)
                    .map(|t| t.attrs.width)
                    .unwrap_or(1)
            } else {
                pt.width
            };
            tun(c, at, sig, w, facing);
        }
    }
    c.components.push(k);
}

/// Full adder built from two instances of `half_adder`.
fn full_adder() -> Project {
    let mut c = Circuit::new("full_adder");
    let mut p = Project {
        circuits: vec![],
        main: 0,
        ..Default::default()
    };
    for (i, l) in ["a", "b", "cin"].iter().enumerate() {
        let at = Pt::new(80, 100 + 60 * i as i32);
        pin(&mut c, at, l, 1, false, Dir::East);
        tun(&mut c, at, l, 1, Dir::West);
    }
    for (i, l) in ["sum", "cout"].iter().enumerate() {
        let at = Pt::new(620, 120 + 80 * i as i32);
        pin(&mut c, at, l, 1, true, Dir::West);
        tun(&mut c, at, l, 1, Dir::East);
    }
    p.circuits = vec![c, half_adder()];
    p.refresh_subcircuits();
    let mut ha = |loc: Pt, map: &[(&str, &str)]| {
        let mut k = Component::new(Kind::Subcircuit, loc);
        k.attrs.circuit = "half_adder".into();
        k.attrs.label = String::new();
        let mut q = p.clone();
        q.circuits[0].components.push(k.clone());
        q.refresh_subcircuits();
        let k = q.circuits[0].components.pop().unwrap();
        let mut c0 = std::mem::take(&mut p.circuits[0]);
        hook(&mut c0, k, map);
        p.circuits[0] = c0;
    };
    ha(
        Pt::new(300, 120),
        &[("a", "a"), ("b", "b"), ("sum", "s1"), ("carry", "c1")],
    );
    ha(
        Pt::new(300, 260),
        &[("a", "s1"), ("b", "cin"), ("sum", "sum"), ("carry", "c2")],
    );
    let or = Component::new(Kind::Or, Pt::new(540, 340));
    hook(
        &mut p.circuits[0],
        or,
        &[("in0", "c1"), ("in1", "c2"), ("out", "cout")],
    );
    p.refresh_subcircuits();
    p
}

/// Counter → ROM → 7-segment display, plus a RAM, a button and DIP switches.
fn memory_demo() -> Project {
    let mut c = Circuit::new("main");
    let mut clk = Component::new(Kind::Clock, Pt::new(80, 80));
    clk.attrs.label = "clk".into();
    hook(&mut c, clk, &[("clk", "clk")]);
    let mut ctr = Component::new(Kind::Counter, Pt::new(160, 140));
    ctr.attrs.width = 4;
    ctr.attrs.max = 15;
    ctr.attrs.label = "digit".into();
    hook(&mut c, ctr, &[("clk", "clk"), ("Q", "addr")]);
    // segment patterns for 0-F (bit 0 = segment a)
    let segs = [
        0x3f, 0x06, 0x5b, 0x4f, 0x66, 0x6d, 0x7d, 0x07, 0x7f, 0x6f, 0x77, 0x7c, 0x39, 0x5e, 0x79,
        0x71,
    ];
    let mut rom = Component::new(Kind::Rom, Pt::new(360, 100));
    rom.attrs.addr_width = 4;
    rom.attrs.width = 7;
    rom.attrs.label = "font".into();
    rom.attrs.contents = Arc::new(MemImage::from_words(&segs));
    hook(&mut c, rom, &[("A", "addr"), ("D", "segs")]);
    let mut seg = Component::new(Kind::SevenSegment, Pt::new(700, 100));
    seg.attrs.bus_input = true;
    hook(&mut c, seg, &[("segs", "segs")]);
    let hex = Component::new(Kind::HexDigit, Pt::new(820, 220));
    hook(&mut c, hex, &[("hex", "addr")]);
    // RAM: write the DIP switch value at the counter address while "store" is held
    let mut ram = Component::new(Kind::Ram, Pt::new(360, 340));
    ram.attrs.addr_width = 4;
    ram.attrs.width = 4;
    ram.attrs.label = "scratch".into();
    hook(
        &mut c,
        ram,
        &[
            ("A", "addr"),
            ("Din", "din"),
            ("Dout", "dout"),
            ("we", "store"),
            ("oe", "one"),
            ("clk", "clk"),
        ],
    );
    let mut one = Component::new(Kind::Constant, Pt::new(120, 440));
    one.attrs.value = 1;
    hook(&mut c, one, &[("out", "one")]);
    let mut btn = Component::new(Kind::Button, Pt::new(120, 500));
    btn.attrs.label = "store".into();
    hook(&mut c, btn, &[("out", "store")]);
    let mut dip = Component::new(Kind::DipSwitch, Pt::new(100, 620));
    dip.attrs.count = 4;
    let mut sp = Component::new(Kind::Splitter, Pt::new(260, 540));
    sp.attrs.width = 4;
    sp.attrs.fanout = 4;
    sp.attrs.bit_end = vec![1, 2, 3, 4];
    sp.attrs.facing = Dir::West;
    sp.normalize();
    for (e, pt) in (1..=4).zip(dip.ports()) {
        let from = dip.loc.add(pt.off);
        let to = sp.loc.add(sp.splitter_end(e));
        // up from the switch, then across to the splitter end
        wires(&mut c, &[(from.x, from.y), (from.x, to.y), (to.x, to.y)]);
    }
    c.components.push(dip);
    hook(&mut c, sp, &[("bus", "din")]);
    let mut probe = Component::new(Kind::Probe, Pt::new(720, 420));
    probe.attrs.facing = Dir::West;
    hook(&mut c, probe, &[("in", "dout")]);
    let mut led = Component::new(Kind::Led, Pt::new(720, 500));
    led.attrs.label = "storing".into();
    hook(&mut c, led, &[("in", "store")]);
    let mut t = Component::new(Kind::Text, Pt::new(420, 40));
    t.attrs.text =
        "Run the clock (Ctrl+K). Set the DIP switches and hold the button to store.".into();
    c.components.push(t);
    Project {
        circuits: vec![c],
        main: 0,
        ..Default::default()
    }
}

/// Keyboard echoed to a TTY, a shift register scrolling across an LED matrix,
/// and a random generator on a hex display.
fn io_demo() -> Project {
    let mut c = Circuit::new("main");
    let mut clk = Component::new(Kind::Clock, Pt::new(60, 60));
    clk.attrs.label = "clk".into();
    hook(&mut c, clk, &[("clk", "clk")]);
    // keyboard → TTY: each clock edge moves one waiting character to the screen
    let kb = Component::new(Kind::Keyboard, Pt::new(100, 200));
    hook(
        &mut c,
        kb,
        &[
            ("clk", "clk"),
            ("read", "avail"),
            ("avail", "avail"),
            ("data", "char"),
        ],
    );
    let mut tty = Component::new(Kind::Tty, Pt::new(420, 300));
    tty.attrs.rows = 6;
    tty.attrs.cols = 32;
    hook(
        &mut c,
        tty,
        &[("clk", "clk"), ("write", "avail"), ("data", "char")],
    );
    // shift register feeding the columns of an LED matrix
    let mut sr = Component::new(Kind::ShiftRegister, Pt::new(100, 420));
    sr.attrs.width = 7;
    sr.attrs.length = 5;
    sr.attrs.classic = true;
    sr.normalize();
    let mut map: Vec<(String, String)> = vec![
        ("clk".into(), "clk".into()),
        ("in".into(), "col_in".into()),
        ("out".into(), "c4".into()),
    ];
    for i in 0..4 {
        map.push((format!("q{i}"), format!("c{i}")));
    }
    let m: Vec<(&str, &str)> = map.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
    hook(&mut c, sr, &m);
    // the pattern fed in comes from a ROM indexed by a counter
    let mut cnt = Component::new(Kind::Counter, Pt::new(80, 560));
    cnt.attrs.width = 3;
    cnt.attrs.max = 7;
    hook(&mut c, cnt, &[("clk", "clk"), ("Q", "step")]);
    let mut rom = Component::new(Kind::Rom, Pt::new(280, 560));
    rom.attrs.addr_width = 3;
    rom.attrs.width = 7;
    rom.attrs.contents = Arc::new(MemImage::from_words(&[
        0x08, 0x14, 0x22, 0x41, 0x22, 0x14, 0x08, 0x00,
    ]));
    hook(&mut c, rom, &[("A", "step"), ("D", "col_in")]);
    let mut mx = Component::new(Kind::LedMatrix, Pt::new(640, 520));
    mx.attrs.cols = 5;
    mx.attrs.rows = 7;
    mx.attrs.dot_shape = 0;
    mx.normalize();
    let ports = mx.ports();
    for (i, pt) in ports.iter().enumerate() {
        tun(&mut c, mx.loc.add(pt.off), &format!("c{i}"), 7, Dir::North);
    }
    c.components.push(mx);
    // random numbers on a hex display
    let mut rnd = Component::new(Kind::Random, Pt::new(820, 360));
    rnd.attrs.width = 4;
    rnd.attrs.seed = 42;
    hook(&mut c, rnd, &[("clk", "clk"), ("out", "rnd")]);
    let hex = Component::new(Kind::HexDigit, Pt::new(1000, 520));
    hook(&mut c, hex, &[("hex", "rnd")]);
    let mut t = Component::new(Kind::Text, Pt::new(520, 40));
    t.attrs.text = "Run the clock (Ctrl+K). Poke the keyboard (Ctrl+1, click it) and type.".into();
    c.components.push(t);
    Project {
        circuits: vec![c],
        main: 0,
        ..Default::default()
    }
}

fn main() {
    let dir = std::env::args().nth(1).expect("OUT_DIR");
    std::fs::create_dir_all(&dir).unwrap();
    for (name, p) in [
        ("full_adder", full_adder()),
        ("memory_demo", memory_demo()),
        ("io_demo", io_demo()),
    ] {
        std::fs::write(format!("{dir}/{name}.circ"), logisim_circ::save(&p)).unwrap();
    }
    for (name, c) in [("half_adder", half_adder()), ("counter4", counter())] {
        let p = Project {
            circuits: vec![c],
            main: 0,
            ..Default::default()
        };
        std::fs::write(format!("{dir}/{name}.circ"), logisim_circ::save(&p)).unwrap();
    }
}
