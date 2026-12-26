//! Keeping wires attached when components move or rotate.
//!
//! A wire with one end on a moved port is re-routed from its fixed end to the
//! port's new position: straight if they line up, otherwise as a Z (or L) shape
//! that keeps the original direction at both ends. A wire with both ends moved by
//! the same amount is simply translated.

use std::collections::{HashMap, HashSet};

use crate::circuit::Circuit;
use crate::geom::{Pt, Wire, GRID};

fn snap_mid(a: i32, b: i32) -> i32 {
    let m = (a + b) as f32 / 2.0;
    (m / GRID as f32).round() as i32 * GRID
}

/// Route from `from` to `to`, starting horizontally if `horizontal`.
fn route(from: Pt, to: Pt, horizontal: bool) -> Vec<Wire> {
    let mut pts = vec![from];
    if horizontal {
        if from.y != to.y {
            let xm = snap_mid(from.x, to.x);
            pts.push(Pt::new(xm, from.y));
            pts.push(Pt::new(xm, to.y));
        }
    } else if from.x != to.x {
        let ym = snap_mid(from.y, to.y);
        pts.push(Pt::new(from.x, ym));
        pts.push(Pt::new(to.x, ym));
    }
    pts.push(to);
    pts.dedup();
    pts.windows(2)
        .map(|w| Wire::new(w[0], w[1]))
        .filter(|w| !w.is_empty())
        .collect()
}

/// Re-route wires whose endpoints sit on points that moved (`moves`: old → new).
/// Wires listed in `translated` were moved explicitly by `delta` and are left alone.
pub fn stretch(c: &mut Circuit, moves: &HashMap<Pt, Pt>, translated: &HashSet<usize>) {
    if moves.is_empty() {
        return;
    }
    let mut out: Vec<Wire> = Vec::with_capacity(c.wires.len());
    for (i, w) in c.wires.iter().enumerate() {
        if translated.contains(&i) {
            out.push(*w);
            continue;
        }
        let na = moves.get(&w.a).copied();
        let nb = moves.get(&w.b).copied();
        match (na, nb) {
            (None, None) => out.push(*w),
            (Some(a2), Some(b2)) if a2.sub(w.a) == b2.sub(w.b) => out.push(Wire::new(a2, b2)),
            (Some(a2), Some(b2)) => out.extend(route(a2, b2, w.is_horizontal())),
            (Some(a2), None) => out.extend(route(w.b, a2, w.is_horizontal())),
            (None, Some(b2)) => out.extend(route(w.a, b2, w.is_horizontal())),
        }
    }
    c.wires = out;
}

/// Move components and wires by `delta`, dragging attached wires along.
pub fn move_selection(c: &mut Circuit, comps: &[usize], wires: &[usize], delta: Pt) {
    let mut moves: HashMap<Pt, Pt> = HashMap::new();
    let still: HashSet<Pt> = c
        .components
        .iter()
        .enumerate()
        .filter(|(i, _)| !comps.contains(i))
        .flat_map(|(_, k)| k.port_locs())
        .collect();
    for &i in comps {
        for p in c.components[i].port_locs() {
            // A point shared with a component that stays put does not move.
            if !still.contains(&p) {
                moves.insert(p, p.add(delta));
            }
        }
        c.components[i].loc = c.components[i].loc.add(delta);
    }
    let translated: HashSet<usize> = wires.iter().copied().collect();
    for &i in wires {
        let w = c.wires[i];
        // ends of moved wires drag other wires attached there too
        for p in [w.a, w.b] {
            if !still.contains(&p) {
                moves.entry(p).or_insert(p.add(delta));
            }
        }
        c.wires[i] = Wire::new(w.a.add(delta), w.b.add(delta));
    }
    stretch(c, &moves, &translated);
    c.normalize_wires();
}

/// Apply `change` to component `i` (e.g. rotate it) and drag its wires to the new ports.
pub fn change_with_wires(
    c: &mut Circuit,
    i: usize,
    change: impl FnOnce(&mut crate::component::Component),
) {
    let before = c.components[i].port_locs();
    change(&mut c.components[i]);
    let after = c.components[i].port_locs();
    if before.len() != after.len() {
        return;
    }
    let still: HashSet<Pt> = c
        .components
        .iter()
        .enumerate()
        .filter(|(j, _)| *j != i)
        .flat_map(|(_, k)| k.port_locs())
        .collect();
    let moves: HashMap<Pt, Pt> = before
        .into_iter()
        .zip(after)
        .filter(|(a, b)| a != b && !still.contains(a))
        .collect();
    stretch(c, &moves, &HashSet::new());
    c.normalize_wires();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::component::{Component, Kind};

    #[test]
    fn wire_follows_moved_gate() {
        let mut c = Circuit::new("t");
        c.components
            .push(Component::new(Kind::And, Pt::new(200, 100))); // inputs (150,80) (150,120)
        c.add_wire(Pt::new(50, 80), Pt::new(150, 80));
        move_selection(&mut c, &[0], &[], Pt::new(0, 40));
        // the wire still ends on the moved input
        assert!(c
            .wires
            .iter()
            .any(|w| w.a == Pt::new(150, 120) || w.b == Pt::new(150, 120)));
        assert!(c
            .wires
            .iter()
            .any(|w| w.a == Pt::new(50, 80) || w.b == Pt::new(50, 80)));
        assert!(c.wires.iter().all(|w| w.is_axis_aligned()));
        // and stays connected end to end
        let nl = crate::netlist::Netlist::build(&c);
        assert_eq!(
            nl.point_bundle[&Pt::new(50, 80)],
            nl.point_bundle[&Pt::new(150, 120)]
        );
    }
}
