//! Directed clocked test circuits for the shift register, random generator and the
//! RAM's byte-enable and line-enable modes. Every input comes from free-running
//! counters, so all values are defined from the start: that lets the exported
//! Verilog be compared cycle by cycle (`scripts/verilog_seqcheck.py`) and the
//! simulator be compared with Logisim (`scripts/seqtest.py`, which stops at `halt`).
//!
//! usage: cargo run --example vtest_gen -- OUT_DIR

use logisim_core::component::{PortDir, RamBus};
use logisim_core::{Circuit, Component, Dir, Kind, Project, Pt};

struct B {
    c: Circuit,
    slot: i32,
    outs: usize,
}

impl B {
    fn loc(&mut self) -> Pt {
        self.slot += 1;
        Pt::new(300 + (self.slot % 6) * 400, 200 + (self.slot / 6) * 500)
    }
    fn tunnel(&mut self, at: Pt, label: &str, width: u8, facing: Dir) {
        let mut t = Component::new(Kind::Tunnel, at);
        t.attrs.label = label.into();
        t.attrs.width = width;
        t.attrs.facing = facing;
        self.c.components.push(t);
    }
    /// Place `k`, attaching a tunnel to each named port; outputs listed in `show`
    /// also get an output pin.
    fn add(&mut self, k: Component, map: &[(&str, &str)], show: &[&str]) {
        for p in k.ports() {
            let at = k.loc.add(p.off);
            if let Some((_, sig)) = map.iter().find(|(n, _)| *n == p.name) {
                let facing = if p.dir == PortDir::In {
                    Dir::East
                } else {
                    Dir::West
                };
                self.tunnel(at, sig, p.width.max(1), facing);
                if show.contains(&p.name.as_str()) {
                    self.out(sig, p.width.max(1));
                }
            }
        }
        self.c.components.push(k);
    }
    fn out(&mut self, sig: &str, width: u8) {
        let at = Pt::new(3000, 200 + 60 * self.outs as i32);
        let mut p = Component::new(Kind::Pin, at);
        p.attrs.output = true;
        p.attrs.width = width;
        p.attrs.facing = Dir::West;
        p.attrs.label = format!("o{}", self.outs);
        self.outs += 1;
        self.c.components.push(p);
        self.tunnel(at, sig, width, Dir::East);
    }
    fn counter(&mut self, name: &str, width: u8, max: u64) {
        let at = self.loc();
        let mut k = Component::new(Kind::Counter, at);
        k.attrs.width = width;
        k.attrs.max = max;
        self.add(k, &[("clk", "clk"), ("Q", name)], &[]);
    }
    fn constant(&mut self, name: &str, width: u8, v: u64) {
        let at = self.loc();
        let mut k = Component::new(Kind::Constant, at);
        k.attrs.width = width;
        k.attrs.value = v;
        self.c.components.push(k);
        self.tunnel(at, name, width, Dir::West);
    }
    /// 1-bit signal `name` = (`sig` == v).
    fn equals(&mut self, name: &str, sig: &str, width: u8, v: u64) {
        let cname = format!("{name}_k");
        self.constant(&cname, width, v);
        let at = self.loc();
        let mut k = Component::new(Kind::Comparator, at);
        k.attrs.width = width;
        k.attrs.mode = 1;
        self.add(k, &[("a", sig), ("b", &cname), ("eq", name)], &[]);
    }
}

fn base() -> B {
    let mut b = B {
        c: Circuit::new("main"),
        slot: 0,
        outs: 0,
    };
    let clk = Component::new(Kind::Clock, Pt::new(40, 40));
    b.c.components.push(clk);
    b.tunnel(Pt::new(40, 40), "clk", 1, Dir::West);
    // free-running sources
    b.counter("c1", 1, 1);
    b.counter("c3", 3, 7);
    b.counter("c4", 4, 15);
    b.counter("c16", 16, 0xffff);
    b.counter("t6", 6, 63);
    // stop after 40 rising edges
    b.equals("halt_sig", "t6", 6, 40);
    let mut h = Component::new(Kind::Pin, Pt::new(3000, 100));
    h.attrs.output = true;
    h.attrs.label = "halt".into();
    h.attrs.facing = Dir::West;
    b.c.components.push(h);
    b.tunnel(Pt::new(3000, 100), "halt_sig", 1, Dir::East);
    b
}

fn names(k: &Component) -> Vec<String> {
    k.ports().into_iter().map(|p| p.name).collect()
}

fn main() {
    let dir = std::env::args().nth(1).expect("OUT_DIR");
    std::fs::create_dir_all(&dir).unwrap();
    let mut n = 0;
    let mut save = |c: Circuit| {
        let p = Project {
            circuits: vec![c],
            main: 0,
            ..Default::default()
        };
        std::fs::write(format!("{dir}/vt{n:02}.circ"), logisim_circ::save(&p)).unwrap();
        n += 1;
    };

    // shift registers
    for classic in [false, true] {
        for parallel in [false, true] {
            let mut b = base();
            b.equals("ld", "c3", 3, 5);
            let at = b.loc();
            let mut k = Component::new(Kind::ShiftRegister, at);
            k.attrs.width = 3;
            k.attrs.length = 4;
            k.attrs.classic = classic;
            k.attrs.parallel = parallel;
            k.normalize();
            let mut map: Vec<(String, String)> = vec![
                ("in".into(), "c3".into()),
                ("sh".into(), "c1".into()),
                ("clk".into(), "clk".into()),
                ("out".into(), "srout".into()),
                ("ld".into(), "ld".into()),
            ];
            let mut show = vec!["out".to_string()];
            for nm in names(&k) {
                if let Some(i) = nm.strip_prefix('d') {
                    map.push((nm.clone(), if i == "1" { "c3".into() } else { "k5".into() }));
                }
                if nm.starts_with('q') {
                    map.push((nm.clone(), format!("sr_{nm}")));
                    show.push(nm.clone());
                }
            }
            b.constant("k5", 3, 5);
            let m: Vec<(&str, &str)> = map.iter().map(|(a, c)| (a.as_str(), c.as_str())).collect();
            let s: Vec<&str> = show.iter().map(|x| x.as_str()).collect();
            b.add(k, &m, &s);
            save(b.c);
        }
    }
    // random generators
    for (classic, width, seed) in [(false, 8u8, 1234i64), (true, 16, -77), (false, 40, 99999)] {
        let mut b = base();
        b.equals("rst", "c3", 3, 6);
        let at = b.loc();
        let mut k = Component::new(Kind::Random, at);
        k.attrs.width = width;
        k.attrs.classic = classic;
        k.attrs.seed = seed;
        b.add(
            k,
            &[
                ("clk", "clk"),
                ("next", "c1"),
                ("rst", "rst"),
                ("out", "rnd"),
            ],
            &["out"],
        );
        save(b.c);
    }
    // RAM with byte enables
    for (w, raw) in [(16u8, true), (16, false), (12, true)] {
        let mut b = base();
        b.equals("we", "c3", 3, 3);
        b.equals("be0", "c4", 4, 9);
        let at = b.loc();
        let mut k = Component::new(Kind::Ram, at);
        k.attrs.addr_width = 2;
        k.attrs.width = w;
        k.attrs.byte_enables = true;
        k.attrs.read_after_write = raw;
        k.attrs.bus = RamBus::Separate;
        k.normalize();
        let din = if w == 16 { "c16" } else { "d12" };
        if w == 12 {
            let at2 = b.loc();
            let mut sp = Component::new(Kind::BitExtender, at2);
            sp.attrs.in_width = 16;
            sp.attrs.width = 12;
            b.add(sp, &[("in", "c16"), ("out", "d12")], &[]);
        }
        let addr = "a2";
        let at3 = b.loc();
        let mut ex = Component::new(Kind::BitExtender, at3);
        ex.attrs.in_width = 3;
        ex.attrs.width = 2;
        b.add(ex, &[("in", "c3"), ("out", addr)], &[]);
        b.constant("one", 1, 1);
        b.add(
            k,
            &[
                ("A", addr),
                ("Din", din),
                ("Dout", "ramout"),
                ("oe", "one"),
                ("we", "c1"),
                ("clk", "clk"),
                ("be0", "be0"),
                ("be1", "c1"),
            ],
            &["Dout"],
        );
        save(b.c);
    }
    // RAM with line enables
    for (lines, misaligned) in [(2u8, false), (4, true), (4, false), (1, false)] {
        let mut b = base();
        let at = b.loc();
        let mut k = Component::new(Kind::Ram, at);
        k.attrs.addr_width = 3;
        k.attrs.width = 4;
        k.attrs.line_enables = true;
        k.attrs.line = lines;
        k.attrs.misaligned = misaligned;
        k.attrs.bus = RamBus::Separate;
        k.normalize();
        b.equals("le_a", "c3", 3, 2);
        let mut map: Vec<(String, String)> = vec![
            ("A".into(), "c3".into()),
            ("we".into(), "c1".into()),
            ("clk".into(), "clk".into()),
        ];
        let mut show = vec![];
        for nm in names(&k) {
            if nm.starts_with("Din") {
                map.push((nm.clone(), "c4".into()));
            } else if nm.starts_with("Dout") {
                map.push((nm.clone(), format!("r_{nm}")));
                show.push(nm.clone());
            } else if let Some(i) = nm.strip_prefix("le") {
                map.push((
                    nm.clone(),
                    if i == "0" { "le_a".into() } else { "c1".into() },
                ));
            }
        }
        let m: Vec<(&str, &str)> = map.iter().map(|(a, c)| (a.as_str(), c.as_str())).collect();
        let s: Vec<&str> = show.iter().map(|x| x.as_str()).collect();
        b.add(k, &m, &s);
        save(b.c);
    }
}
