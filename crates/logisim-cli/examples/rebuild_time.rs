//! Time how long the editor's "rebuild after an edit" takes on a design.
use logisim_core::{Design, Simulator};
use std::time::Instant;
fn main() {
    let f = std::env::args().nth(1).expect("FILE.circ");
    let (mut p, _) = logisim_circ::load(&std::fs::read_to_string(f).unwrap()).unwrap();
    p.refresh_subcircuits();
    let mut sim = Simulator::new(&p, 0);
    for _ in 0..3 {
        let t = Instant::now();
        p.refresh_subcircuits();
        let t1 = t.elapsed();
        let d = Design::build(&p, 0);
        let t2 = t.elapsed();
        sim = Simulator::with_previous(d, Some(&sim));
        let t3 = t.elapsed();
        println!(
            "refresh {:?}  design {:?}  sim {:?}  total {:?}",
            t1,
            t2 - t1,
            t3 - t2,
            t3
        );
    }
}
