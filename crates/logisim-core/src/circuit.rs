//! Editable circuit model: components + wires, grouped into a project.

use std::collections::{BTreeSet, HashSet};

use std::collections::HashMap;
use std::sync::Arc;

use crate::component::{Component, Kind};
use crate::geom::{Pt, Rect, Wire};
use crate::subcirc::{compute_shape, Appearance, CustomAppearance};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Circuit {
    pub name: String,
    pub components: Vec<Component>,
    pub wires: Vec<Wire>,
    /// Raw XML of elements we don't model, preserved on save.
    pub preserved_xml: Vec<String>,
    /// How instances of this circuit look (and where their ports are).
    pub appearance: Appearance,
    /// Logisim's `circuitnamedboxfixedsize` (Logisim-Evolution appearance only).
    pub fixed_box: bool,
    /// Parsed `<appear>` section, used when `appearance` is `Custom`.
    pub custom: Option<CustomAppearance>,
    /// Raw `<appear>` XML, written back when `appearance` is `Custom`.
    pub appear_xml: Option<String>,
    /// Other circuit-level `<a>` attributes (label, font, simulation frequency, …).
    pub circuit_attrs: Vec<(String, String)>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Project {
    pub circuits: Vec<Circuit>,
    pub main: usize,
    /// Raw top-level XML we don't model (`<options>`, `<toolbar>`, …), preserved on save.
    pub preserved_xml: Vec<String>,
    /// Library declarations from the source file: (id, desc, raw inner XML such as `<tool>` defaults).
    pub libs: Vec<(String, String, String)>,
}

impl Project {
    pub fn new() -> Project {
        Project {
            circuits: vec![Circuit::new("main")],
            main: 0,
            ..Default::default()
        }
    }

    pub fn circuit_index(&self, name: &str) -> Option<usize> {
        self.circuits.iter().position(|c| c.name == name)
    }

    /// Recompute every subcircuit instance's port layout from the circuit it refers to.
    /// Call after loading and after any edit that might change pins or appearance.
    /// Returns true if any instance changed.
    pub fn refresh_subcircuits(&mut self) -> bool {
        let shapes: HashMap<String, Arc<crate::subcirc::SubShape>> = self
            .circuits
            .iter()
            .map(|c| (c.name.clone(), Arc::new(compute_shape(c))))
            .collect();
        let mut changed = false;
        for c in &mut self.circuits {
            for k in &mut c.components {
                if k.kind == Kind::Subcircuit {
                    let new = shapes.get(&k.attrs.circuit).cloned();
                    if new != k.attrs.sub {
                        k.attrs.sub = new;
                        changed = true;
                    }
                }
            }
        }
        changed
    }

    /// True if circuit `idx` uses circuit `target`, directly or indirectly (or is it).
    pub fn depends_on(&self, idx: usize, target: usize) -> bool {
        let mut seen = vec![false; self.circuits.len()];
        let mut stack = vec![idx];
        while let Some(i) = stack.pop() {
            if i == target {
                return true;
            }
            if std::mem::replace(&mut seen[i], true) {
                continue;
            }
            for k in &self.circuits[i].components {
                if k.kind == Kind::Subcircuit {
                    if let Some(j) = self.circuit_index(&k.attrs.circuit) {
                        stack.push(j);
                    }
                }
            }
        }
        false
    }

    /// Rename a circuit and update every instance that refers to it.
    pub fn rename_circuit(&mut self, idx: usize, new_name: &str) {
        let old = std::mem::replace(&mut self.circuits[idx].name, new_name.to_string());
        for c in &mut self.circuits {
            for k in &mut c.components {
                if k.kind == Kind::Subcircuit && k.attrs.circuit == old {
                    k.attrs.circuit = new_name.to_string();
                }
            }
        }
        self.refresh_subcircuits();
    }
}

impl Circuit {
    pub fn new(name: &str) -> Circuit {
        Circuit {
            name: name.to_string(),
            appearance: Appearance::Evolution,
            ..Default::default()
        }
    }

    pub fn bounds(&self) -> Option<Rect> {
        let mut it = self
            .components
            .iter()
            .map(|c| c.bounds())
            .chain(self.wires.iter().map(|w| w.bounds()));
        let first = it.next()?;
        Some(it.fold(first, |a, b| a.union(b)))
    }

    /// All points where something can attach: wire endpoints and component ports.
    pub fn attachment_points(&self) -> HashSet<Pt> {
        let mut s: HashSet<Pt> = HashSet::new();
        for w in &self.wires {
            s.insert(w.a);
            s.insert(w.b);
        }
        for c in &self.components {
            s.extend(c.port_locs());
        }
        s
    }

    /// Add a wire and re-normalise the wire set.
    pub fn add_wire(&mut self, a: Pt, b: Pt) {
        if a == b {
            return;
        }
        self.wires.push(Wire::new(a, b));
        self.normalize_wires();
    }

    /// Canonicalise wires the way Logisim does:
    /// * merge overlapping/abutting collinear segments,
    /// * split segments at every point where another wire ends or a port sits,
    /// * drop zero-length and duplicate segments.
    ///
    /// Two wires that merely cross do **not** connect.
    pub fn normalize_wires(&mut self) {
        let mut ports: HashSet<Pt> = HashSet::new();
        for c in &self.components {
            ports.extend(c.port_locs());
        }
        // 1. Merge collinear segments into maximal runs, per line.
        //    Keep endpoints of every original segment as "break" candidates.
        let mut breaks: HashSet<Pt> = ports;
        let mut horiz: std::collections::BTreeMap<i32, Vec<(i32, i32)>> = Default::default();
        let mut vert: std::collections::BTreeMap<i32, Vec<(i32, i32)>> = Default::default();
        for w in &self.wires {
            if w.is_empty() {
                continue;
            }
            breaks.insert(w.a);
            breaks.insert(w.b);
            if w.is_horizontal() {
                horiz
                    .entry(w.a.y)
                    .or_default()
                    .push((w.a.x.min(w.b.x), w.a.x.max(w.b.x)));
            } else {
                vert.entry(w.a.x)
                    .or_default()
                    .push((w.a.y.min(w.b.y), w.a.y.max(w.b.y)));
            }
        }
        // Endpoints only count as breaks if some *other* line touches them or a port is there.
        // An endpoint interior to a merged run that only continued the same line is dropped.
        let mut touch: std::collections::HashMap<Pt, u8> = Default::default();
        for w in &self.wires {
            if w.is_empty() {
                continue;
            }
            let dir_bit = if w.is_horizontal() { 1 } else { 2 };
            *touch.entry(w.a).or_default() |= dir_bit;
            *touch.entry(w.b).or_default() |= dir_bit;
        }
        let merge = |segs: &mut Vec<(i32, i32)>| -> Vec<(i32, i32)> {
            segs.sort();
            let mut out: Vec<(i32, i32)> = Vec::new();
            for &(s, e) in segs.iter() {
                if let Some(last) = out.last_mut() {
                    if s <= last.1 {
                        last.1 = last.1.max(e);
                        continue;
                    }
                }
                out.push((s, e));
            }
            out
        };
        let mut new_wires: BTreeSet<(Pt, Pt)> = BTreeSet::new();
        let port_set: HashSet<Pt> = self.components.iter().flat_map(|c| c.port_locs()).collect();
        let is_break = |p: Pt, horizontal: bool| -> bool {
            if port_set.contains(&p) {
                return true;
            }
            match touch.get(&p) {
                // touched by a wire running the other way → junction / corner
                Some(&b) => b & if horizontal { 2 } else { 1 } != 0,
                None => false,
            }
        };
        for (y, mut segs) in horiz {
            for (s, e) in merge(&mut segs) {
                let mut cuts: Vec<i32> = breaks
                    .iter()
                    .filter(|p| p.y == y && p.x > s && p.x < e && is_break(**p, true))
                    .map(|p| p.x)
                    .collect();
                cuts.sort();
                cuts.dedup();
                let mut prev = s;
                for c in cuts.into_iter().chain(std::iter::once(e)) {
                    new_wires.insert((Pt::new(prev, y), Pt::new(c, y)));
                    prev = c;
                }
            }
        }
        for (x, mut segs) in vert {
            for (s, e) in merge(&mut segs) {
                let mut cuts: Vec<i32> = breaks
                    .iter()
                    .filter(|p| p.x == x && p.y > s && p.y < e && is_break(**p, false))
                    .map(|p| p.y)
                    .collect();
                cuts.sort();
                cuts.dedup();
                let mut prev = s;
                for c in cuts.into_iter().chain(std::iter::once(e)) {
                    new_wires.insert((Pt::new(x, prev), Pt::new(x, c)));
                    prev = c;
                }
            }
        }
        self.wires = new_wires
            .into_iter()
            .map(|(a, b)| Wire::new(a, b))
            .collect();
    }

    /// Index of the topmost component under `p`.
    pub fn component_at(&self, p: Pt) -> Option<usize> {
        self.components.iter().rposition(|c| c.bounds().contains(p))
    }

    pub fn has_kind(&self, k: Kind) -> bool {
        self.components.iter().any(|c| c.kind == k)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn merges_and_splits_wires() {
        let mut c = Circuit::new("t");
        c.wires.push(Wire::new(Pt::new(0, 0), Pt::new(50, 0)));
        c.wires.push(Wire::new(Pt::new(50, 0), Pt::new(100, 0)));
        c.normalize_wires();
        assert_eq!(c.wires.len(), 1, "collinear abutting wires merge");
        c.add_wire(Pt::new(30, 0), Pt::new(30, 40));
        assert_eq!(c.wires.len(), 3, "T junction splits the horizontal run");
        c.add_wire(Pt::new(70, -20), Pt::new(70, 20));
        assert_eq!(c.wires.len(), 4, "a crossing wire does not split anything");
    }
}
