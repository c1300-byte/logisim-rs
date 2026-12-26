//! Turn a drawn circuit into bit-level nets.
//!
//! 1. Points joined by wires form **bundles** (what the user sees as one wire / bus).
//! 2. Each bundle bit becomes a candidate net; splitters and tunnels merge bits across
//!    bundles. The result is a set of single-bit **nets** that the simulator drives.
//!
//! Splitters and tunnels therefore cost nothing at simulation time.

use std::collections::HashMap;

use crate::circuit::Circuit;
use crate::component::{Kind, PortDir};
use crate::geom::Pt;

pub type NetId = u32;
pub type BundleId = u32;

#[derive(Clone, Debug)]
pub struct Bundle {
    /// Width agreed by the attached ports (0 if nothing with a width is attached).
    pub width: u8,
    /// Net for each bit.
    pub nets: Vec<NetId>,
    /// True if two attached ports disagree about the width.
    pub width_conflict: bool,
}

#[derive(Clone, Debug)]
pub struct PortConn {
    pub bundle: BundleId,
    /// One net per bit of the port.
    pub nets: Vec<NetId>,
    /// True if anything other than this port is attached (a wire or another port).
    pub connected: bool,
    pub dir: PortDir,
}

#[derive(Clone, Debug, Default)]
pub struct Netlist {
    pub num_nets: usize,
    pub bundles: Vec<Bundle>,
    pub point_bundle: HashMap<Pt, BundleId>,
    /// Bundle of each wire (index-aligned with `Circuit::wires`).
    pub wire_bundle: Vec<BundleId>,
    /// Port connections per component (index-aligned with `Circuit::components`).
    pub ports: Vec<Vec<PortConn>>,
    /// Points where widths conflict, for the editor to highlight.
    pub conflicts: Vec<Pt>,
}

struct Dsu(Vec<u32>);
impl Dsu {
    fn new(n: usize) -> Dsu {
        Dsu((0..n as u32).collect())
    }
    fn find(&mut self, mut x: u32) -> u32 {
        while self.0[x as usize] != x {
            let p = self.0[self.0[x as usize] as usize];
            self.0[x as usize] = p;
            x = p;
        }
        x
    }
    fn union(&mut self, a: u32, b: u32) {
        let (a, b) = (self.find(a), self.find(b));
        if a != b {
            self.0[a.max(b) as usize] = a.min(b);
        }
    }
}

impl Netlist {
    pub fn build(c: &Circuit) -> Netlist {
        // ---- 1. points → bundles -------------------------------------------------
        let mut point_id: HashMap<Pt, u32> = HashMap::new();
        let mut pts: Vec<Pt> = Vec::new();
        let mut attach = |p: Pt, point_id: &mut HashMap<Pt, u32>| -> u32 {
            *point_id.entry(p).or_insert_with(|| {
                pts.push(p);
                (pts.len() - 1) as u32
            })
        };
        let comp_ports: Vec<_> = c.components.iter().map(|comp| comp.ports()).collect();
        for w in &c.wires {
            attach(w.a, &mut point_id);
            attach(w.b, &mut point_id);
        }
        for (comp, ps) in c.components.iter().zip(&comp_ports) {
            for p in ps {
                attach(comp.loc.add(p.off), &mut point_id);
            }
        }
        let mut dsu = Dsu::new(point_id.len());
        // Wires join their endpoints, plus any attachment point lying on them
        // (files written by other tools may not be split at T-junctions).
        let mut by_row: HashMap<i32, Vec<(i32, u32)>> = HashMap::new();
        let mut by_col: HashMap<i32, Vec<(i32, u32)>> = HashMap::new();
        for (&p, &id) in &point_id {
            by_row.entry(p.y).or_default().push((p.x, id));
            by_col.entry(p.x).or_default().push((p.y, id));
        }
        for v in by_row.values_mut().chain(by_col.values_mut()) {
            v.sort_unstable();
        }
        for w in &c.wires {
            let ia = point_id[&w.a];
            let ib = point_id[&w.b];
            dsu.union(ia, ib);
            let (line, lo, hi) = if w.is_horizontal() {
                (by_row.get(&w.a.y), w.a.x.min(w.b.x), w.a.x.max(w.b.x))
            } else {
                (by_col.get(&w.a.x), w.a.y.min(w.b.y), w.a.y.max(w.b.y))
            };
            if let Some(line) = line {
                let start = line.partition_point(|&(k, _)| k <= lo);
                for &(k, id) in &line[start..] {
                    if k >= hi {
                        break;
                    }
                    dsu.union(ia, id);
                }
            }
        }
        let mut bundle_of_root: HashMap<u32, BundleId> = HashMap::new();
        let mut point_bundle: HashMap<Pt, BundleId> = HashMap::new();
        for (i, &p) in pts.iter().enumerate() {
            let r = dsu.find(i as u32);
            let n = bundle_of_root.len() as BundleId;
            let b = *bundle_of_root.entry(r).or_insert(n);
            point_bundle.insert(p, b);
        }
        let nb = bundle_of_root.len();

        // ---- 2. widths --------------------------------------------------------------
        let mut width = vec![0u8; nb];
        let mut conflict = vec![false; nb];
        let mut attach_count = vec![0u32; nb];
        let mut conflicts = Vec::new();
        for w in &c.wires {
            attach_count[point_bundle[&w.a] as usize] += 2;
        }
        for (comp, ps) in c.components.iter().zip(&comp_ports) {
            for p in ps {
                let loc = comp.loc.add(p.off);
                let b = point_bundle[&loc] as usize;
                attach_count[b] += 1;
                if p.width == 0 {
                    continue;
                }
                if width[b] == 0 {
                    width[b] = p.width;
                } else if width[b] != p.width {
                    if !conflict[b] {
                        conflicts.push(loc);
                    }
                    conflict[b] = true;
                    width[b] = width[b].max(p.width);
                }
            }
        }

        // ---- 3. bits → nets -----------------------------------------------------------
        let mut base = vec![0u32; nb];
        let mut total = 0u32;
        for b in 0..nb {
            base[b] = total;
            total += width[b] as u32;
        }
        let mut bits = Dsu::new(total as usize);
        let bit = |b: BundleId, i: u8| base[b as usize] + i as u32;
        // Tunnels with the same label share all bits.
        let mut tunnels: HashMap<&str, BundleId> = HashMap::new();
        for comp in &c.components {
            match comp.kind {
                Kind::Tunnel if !comp.attrs.label.is_empty() => {
                    let b = point_bundle[&comp.loc];
                    if let Some(&other) = tunnels.get(comp.attrs.label.as_str()) {
                        let n = width[b as usize].min(width[other as usize]);
                        for i in 0..n {
                            bits.union(bit(b, i), bit(other, i));
                        }
                    } else {
                        tunnels.insert(&comp.attrs.label, b);
                    }
                }
                Kind::Splitter => {
                    let bus = point_bundle[&comp.loc];
                    for e in 1..=comp.attrs.fanout {
                        let end = point_bundle[&comp.loc.add(comp.splitter_end(e))];
                        for (k, &src) in comp.splitter_bits(e).iter().enumerate() {
                            if src < width[bus as usize] && (k as u8) < width[end as usize] {
                                bits.union(bit(bus, src), bit(end, k as u8));
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        let mut net_of_root: HashMap<u32, NetId> = HashMap::new();
        let mut bundles = Vec::with_capacity(nb);
        for b in 0..nb {
            let nets = (0..width[b])
                .map(|i| {
                    let r = bits.find(base[b] + i as u32);
                    let n = net_of_root.len() as NetId;
                    *net_of_root.entry(r).or_insert(n)
                })
                .collect();
            bundles.push(Bundle {
                width: width[b],
                nets,
                width_conflict: conflict[b],
            });
        }
        let mut num_nets = net_of_root.len();

        // ---- 4. port connections ---------------------------------------------------
        let mut ports = Vec::with_capacity(c.components.len());
        for (comp, ps) in c.components.iter().zip(&comp_ports) {
            let mut v = Vec::with_capacity(ps.len());
            for p in ps {
                let b = point_bundle[&comp.loc.add(p.off)];
                let bn = &bundles[b as usize];
                let pw = if p.width == 0 { bn.width } else { p.width };
                let nets = (0..pw)
                    .map(|i| {
                        bn.nets.get(i as usize).copied().unwrap_or_else(|| {
                            num_nets += 1;
                            (num_nets - 1) as NetId
                        })
                    })
                    .collect();
                v.push(PortConn {
                    bundle: b,
                    nets,
                    connected: attach_count[b as usize] > 1,
                    dir: p.dir,
                });
            }
            ports.push(v);
        }
        let wire_bundle = c.wires.iter().map(|w| point_bundle[&w.a]).collect();
        Netlist {
            num_nets,
            bundles,
            point_bundle,
            wire_bundle,
            ports,
            conflicts,
        }
    }
}
