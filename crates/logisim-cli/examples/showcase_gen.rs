//! A compact sheet with one of each new component (for screenshots).
use logisim_core::{Circuit, Component, Kind, Project, Pt};
fn main() {
    let out = std::env::args().nth(1).expect("OUT.circ");
    let kinds = [
        Kind::Subtractor,
        Kind::Multiplier,
        Kind::Divider,
        Kind::Negator,
        Kind::Comparator,
        Kind::Shifter,
        Kind::BitExtender,
        Kind::Demux,
        Kind::Decoder,
        Kind::PriorityEncoder,
        Kind::BitSelector,
        Kind::ControlledBuffer,
        Kind::ControlledInverter,
        Kind::TFlipFlop,
        Kind::JkFlipFlop,
        Kind::SrFlipFlop,
        Kind::Button,
        Kind::DipSwitch,
        Kind::SevenSegment,
        Kind::HexDigit,
        Kind::Counter,
        Kind::Register,
    ];
    let mut c = Circuit::new("main");
    for (i, &k) in kinds.iter().enumerate() {
        let mut comp = Component::new(k, Pt::new(0, 0));
        comp.normalize();
        let b = comp.offset_bounds();
        let (col, row) = (i % 6, i / 6);
        comp.loc = Pt::new(120 + col as i32 * 130 - b.x, 80 + row as i32 * 170 - b.y);
        c.components.push(comp);
    }
    let p = Project {
        circuits: vec![c],
        main: 0,
        ..Default::default()
    };
    std::fs::write(out, logisim_circ::save(&p)).unwrap();
}
