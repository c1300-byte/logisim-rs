//! Logisim-RS core: circuit model, netlist extraction and event-driven simulation.
//!
//! Component geometry and semantics follow Logisim-Evolution
//! (<https://github.com/logisim-evolution/logisim-evolution>, GPL-3.0).

pub mod analysis;
pub mod circuit;
pub mod component;
pub mod design;
pub mod geom;
pub mod mem;
pub mod netlist;
pub mod sim;
pub mod subcirc;
pub mod testvec;
pub mod value;
pub mod wires;

pub use circuit::{Circuit, Project};
pub use component::{Attrs, Component, Kind, PortDir, PortSpec, RamBus, SplitAppear};
pub use design::Design;
pub use geom::{Dir, Pt, Rect, Wire};
pub use mem::MemImage;
pub use netlist::Netlist;
pub use sim::{CompState, Simulator};
pub use subcirc::{Appearance, SubShape};
pub use value::{Bit, Value};

#[cfg(test)]
mod tests {
    use super::*;

    fn pin(c: &mut Circuit, loc: Pt, output: bool, label: &str, width: u8) -> usize {
        let mut p = Component::new(Kind::Pin, loc);
        p.attrs.output = output;
        p.attrs.label = label.into();
        p.attrs.width = width;
        if output {
            p.attrs.facing = Dir::West;
        }
        c.components.push(p);
        c.components.len() - 1
    }

    /// Half adder: XOR + AND fed by two input pins.
    fn half_adder() -> (Circuit, [usize; 4]) {
        let mut c = Circuit::new("ha");
        let a = pin(&mut c, Pt::new(20, 40), false, "a", 1);
        let b = pin(&mut c, Pt::new(20, 120), false, "b", 1);
        c.components
            .push(Component::new(Kind::Xor, Pt::new(200, 60))); // inputs at (140,40),(140,80)
        c.components
            .push(Component::new(Kind::And, Pt::new(200, 140))); // inputs at (150,120),(150,160)
        let s = pin(&mut c, Pt::new(260, 60), true, "s", 1);
        let co = pin(&mut c, Pt::new(260, 140), true, "c", 1);
        for (p, q) in [
            ((20, 40), (140, 40)),
            ((100, 40), (100, 160)),
            ((100, 160), (150, 160)),
            ((20, 120), (150, 120)),
            ((120, 120), (120, 80)),
            ((120, 80), (140, 80)),
            ((200, 60), (260, 60)),
            ((200, 140), (260, 140)),
        ] {
            c.add_wire(Pt::new(p.0, p.1), Pt::new(q.0, q.1));
        }
        (c, [a, b, s, co])
    }

    #[test]
    fn half_adder_truth_table() {
        let (c, [a, b, s, co]) = half_adder();
        let nl = Netlist::build(&c);
        assert!(nl.conflicts.is_empty());
        let mut sim = Simulator::for_circuit(&c);
        for (x, y) in [(0, 0), (0, 1), (1, 0), (1, 1)] {
            sim.set_pin(a, Value::from_u64(1, x));
            sim.set_pin(b, Value::from_u64(1, y));
            assert_eq!(sim.port_value(s, 0).to_u64(), Some(x ^ y), "sum {x}{y}");
            assert_eq!(sim.port_value(co, 0).to_u64(), Some(x & y), "carry {x}{y}");
        }
    }

    #[test]
    fn toggle_flip_flop_divides_clock() {
        // D flip-flop (classic appearance) with nQ fed back to D, clocked.
        let mut c = Circuit::new("t");
        let mut ff = Component::new(Kind::DFlipFlop, Pt::new(100, 100));
        ff.attrs.classic = true; // D (60,120) clk (60,100) Q (100,100) nQ (100,120)
        c.components.push(ff);
        c.components
            .push(Component::new(Kind::Clock, Pt::new(40, 100)));
        c.add_wire(Pt::new(40, 100), Pt::new(60, 100));
        for (p, q) in [
            ((100, 120), (120, 120)),
            ((120, 120), (120, 150)),
            ((120, 150), (50, 150)),
            ((50, 150), (50, 120)),
            ((50, 120), (60, 120)),
        ] {
            c.add_wire(Pt::new(p.0, p.1), Pt::new(q.0, q.1));
        }
        let _nl = Netlist::build(&c);
        let mut sim = Simulator::for_circuit(&c);
        let mut seen = Vec::new();
        for _ in 0..8 {
            sim.tick();
            seen.push(sim.port_value(0, 2).to_u64().unwrap());
        }
        assert_eq!(seen, vec![1, 1, 0, 0, 1, 1, 0, 0]);
    }

    #[test]
    fn splitter_and_tunnel_route_bits() {
        // 2-bit pin → splitter → bit 1 → tunnel "x" … tunnel "x" → output pin.
        let mut c = Circuit::new("s");
        let i = pin(&mut c, Pt::new(100, 80), false, "x", 2);
        c.components
            .push(Component::new(Kind::Splitter, Pt::new(150, 80)));
        c.add_wire(Pt::new(100, 80), Pt::new(150, 80));
        let mut t1 = Component::new(Kind::Tunnel, Pt::new(200, 70));
        t1.attrs.label = "x1".into();
        c.components.push(t1);
        c.add_wire(Pt::new(170, 70), Pt::new(200, 70));
        let mut t2 = Component::new(Kind::Tunnel, Pt::new(300, 200));
        t2.attrs.label = "x1".into();
        c.components.push(t2);
        let o = pin(&mut c, Pt::new(350, 200), true, "y", 1);
        c.add_wire(Pt::new(300, 200), Pt::new(350, 200));
        let _nl = Netlist::build(&c);
        let mut sim = Simulator::for_circuit(&c);
        sim.set_pin(i, Value::from_u64(2, 0b10));
        assert_eq!(sim.port_value(o, 0).to_u64(), Some(1));
        sim.set_pin(i, Value::from_u64(2, 0b01));
        assert_eq!(sim.port_value(o, 0).to_u64(), Some(0));
    }

    #[test]
    fn ring_oscillator_is_detected() {
        // AND(en, feedback) → NOT → feedback. Stable when en = 0, oscillates when en = 1.
        let mut c = Circuit::new("osc");
        let en = pin(&mut c, Pt::new(100, 80), false, "en", 1);
        c.components
            .push(Component::new(Kind::And, Pt::new(200, 100))); // in (150,80) (150,120)
        c.components
            .push(Component::new(Kind::Not, Pt::new(260, 100))); // in (230,100)
        c.add_wire(Pt::new(100, 80), Pt::new(150, 80));
        c.add_wire(Pt::new(200, 100), Pt::new(230, 100));
        for (p, q) in [
            ((260, 100), (270, 100)),
            ((270, 100), (270, 150)),
            ((270, 150), (140, 150)),
            ((140, 150), (140, 120)),
            ((140, 120), (150, 120)),
        ] {
            c.add_wire(Pt::new(p.0, p.1), Pt::new(q.0, q.1));
        }
        let _nl = Netlist::build(&c);
        let mut sim = Simulator::for_circuit(&c);
        assert!(!sim.oscillating);
        sim.set_pin(en, Value::from_bool(true));
        assert!(sim.oscillating);
        sim.set_pin(en, Value::from_bool(false));
        assert!(!sim.oscillating);
    }

    #[test]
    fn conflicting_drivers_give_error() {
        let mut c = Circuit::new("x");
        let mut k0 = Component::new(Kind::Constant, Pt::new(50, 50));
        k0.attrs.value = 0;
        c.components.push(k0);
        c.components
            .push(Component::new(Kind::Constant, Pt::new(50, 100)));
        c.add_wire(Pt::new(50, 50), Pt::new(80, 50));
        c.add_wire(Pt::new(80, 50), Pt::new(80, 100));
        c.add_wire(Pt::new(80, 100), Pt::new(50, 100));
        let _nl = Netlist::build(&c);
        let sim = Simulator::for_circuit(&c);
        assert_eq!(sim.port_value(0, 0).bit(0), Bit::X);
    }
}
