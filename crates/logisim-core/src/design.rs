//! Flattening a project's circuit hierarchy into one simulatable design.
//!
//! Each subcircuit instance gets its own copy of the child's nets; the instance's
//! ports are merged with the child's pins, so the simulator sees one flat set of
//! components and single-bit nets. `Instance` records let the editor look at any
//! instance's wires and components with live values.

use std::sync::Arc;

use crate::circuit::Project;
use crate::component::{Attrs, Kind, PortDir};
use crate::geom::Pt;
use crate::netlist::{NetId, Netlist};

const MAX_DEPTH: usize = 64;
const MAX_COMPONENTS: usize = 4_000_000;

/// One simulated component. Pure wiring (tunnels, splitters, text), displays and
/// pins inside subcircuits are not listed: their values come straight from the nets.
#[derive(Clone, Debug)]
pub struct FlatComp {
    pub kind: Kind,
    pub loc: Pt,
    /// Shared by every instance of the same component in the same circuit.
    pub attrs: Arc<Attrs>,
    /// First entry in `Design::ports`; the component's ports follow in order.
    pub port0: u32,
    pub nports: u16,
    /// Instance this component belongs to, and its index in that circuit.
    pub inst: u32,
    pub local: u32,
}

/// One port of a simulated component.
#[derive(Clone, Copy, Debug)]
pub struct FlatPort {
    /// First entry in `Design::port_nets`; one net per bit.
    pub net0: u32,
    pub width: u8,
    pub dir: PortDir,
    pub connected: bool,
}

/// Sentinel for "no flat component" in `Instance::comp_map`.
pub const NO_COMP: u32 = u32::MAX;

#[derive(Clone, Debug)]
pub struct Instance {
    pub circuit: usize,
    /// (parent instance, component index of the subcircuit in the parent)
    pub parent: Option<(u32, u32)>,
    /// Location of this instance's subcircuit component in its parent.
    pub loc: Pt,
    /// Local net → global net.
    pub net_map: Vec<NetId>,
    /// Local component → flat component (`NO_COMP` if not simulated).
    pub comp_map: Vec<u32>,
    /// (local subcircuit component, child instance), sorted by component.
    pub children: Vec<(u32, u32)>,
}

impl Instance {
    pub fn flat(&self, local: usize) -> Option<u32> {
        self.comp_map.get(local).copied().filter(|&f| f != NO_COMP)
    }

    pub fn child(&self, local: u32) -> Option<u32> {
        self.children
            .binary_search_by_key(&local, |&(l, _)| l)
            .ok()
            .map(|i| self.children[i].1)
    }
}

#[derive(Clone, Debug, Default)]
pub struct Design {
    pub root: usize,
    pub num_nets: usize,
    pub comps: Vec<FlatComp>,
    pub ports: Vec<FlatPort>,
    pub port_nets: Vec<NetId>,
    pub insts: Vec<Instance>,
    /// Netlist of every circuit in the project (index-aligned with `Project::circuits`).
    pub netlists: Vec<Arc<Netlist>>,
    pub warnings: Vec<String>,
}

/// Does this component compute outputs (and so need simulating)?
pub(crate) fn computes(kind: Kind, output_pin: bool, passive: bool) -> bool {
    !passive
        && !matches!(
            kind,
            Kind::Probe
                | Kind::Led
                | Kind::Tunnel
                | Kind::Splitter
                | Kind::Text
                | Kind::Foreign
                | Kind::SevenSegment
                | Kind::HexDigit
                | Kind::Subcircuit
        )
        && !(kind == Kind::Pin && output_pin)
}

struct Dsu(Vec<u32>);
impl Dsu {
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

impl Design {
    /// Build netlists for every circuit and flatten from `root`.
    pub fn build(project: &Project, root: usize) -> Design {
        let netlists = project
            .circuits
            .iter()
            .map(|c| Arc::new(Netlist::build(c)))
            .collect();
        Self::build_with(project, root, netlists)
    }

    /// Flatten using already-built netlists (the editor keeps them between edits).
    pub fn build_with(project: &Project, root: usize, netlists: Vec<Arc<Netlist>>) -> Design {
        let mut d = Design {
            root,
            netlists,
            ..Default::default()
        };
        if project.circuits.is_empty() {
            return d;
        }
        let mut unions: Vec<(NetId, NetId)> = Vec::new();
        let mut stack = vec![root];
        let mut attrs = vec![None; project.circuits.len()];
        d.expand(
            project,
            root,
            None,
            Pt::new(0, 0),
            &mut stack,
            &mut unions,
            &mut attrs,
        );
        // Merge subcircuit port nets with their pins' nets, then compact.
        let mut dsu = Dsu((0..d.num_nets as u32).collect());
        for (a, b) in unions {
            dsu.union(a, b);
        }
        let mut remap: Vec<u32> = vec![u32::MAX; d.num_nets];
        let mut next = 0u32;
        for i in 0..d.num_nets as u32 {
            let r = dsu.find(i) as usize;
            if remap[r] == u32::MAX {
                remap[r] = next;
                next += 1;
            }
            remap[i as usize] = remap[r];
        }
        for n in &mut d.port_nets {
            *n = remap[*n as usize];
        }
        for inst in &mut d.insts {
            for n in &mut inst.net_map {
                *n = remap[*n as usize];
            }
        }
        d.num_nets = next as usize;
        d
    }

    fn expand(
        &mut self,
        project: &Project,
        ci: usize,
        parent: Option<(u32, u32)>,
        loc: Pt,
        stack: &mut Vec<usize>,
        unions: &mut Vec<(NetId, NetId)>,
        attrs: &mut Vec<Option<Vec<Arc<Attrs>>>>,
    ) -> u32 {
        let circuit = &project.circuits[ci];
        let nl = self.netlists[ci].clone();
        let shared = attrs[ci]
            .get_or_insert_with(|| {
                circuit
                    .components
                    .iter()
                    .map(|k| Arc::new(k.attrs.clone()))
                    .collect()
            })
            .clone();
        let id = self.insts.len() as u32;
        let base = self.num_nets as u32;
        self.num_nets += nl.num_nets;
        let net_map: Vec<NetId> = (0..nl.num_nets as u32).map(|n| base + n).collect();
        self.insts.push(Instance {
            circuit: ci,
            parent,
            loc,
            net_map: net_map.clone(),
            comp_map: vec![NO_COMP; circuit.components.len()],
            children: Vec::new(),
        });
        for (li, comp) in circuit.components.iter().enumerate() {
            let conns = &nl.ports[li];
            match comp.kind {
                Kind::Subcircuit => {
                    let Some(child) = project.circuit_index(&comp.attrs.circuit) else {
                        self.warnings.push(format!(
                            "{}: subcircuit \"{}\" not found",
                            circuit.name, comp.attrs.circuit
                        ));
                        continue;
                    };
                    if stack.contains(&child) {
                        self.warnings.push(format!(
                            "{}: \"{}\" contains itself; that instance is ignored",
                            circuit.name, comp.attrs.circuit
                        ));
                        continue;
                    }
                    if stack.len() >= MAX_DEPTH || self.comps.len() > MAX_COMPONENTS {
                        self.warnings.push(format!(
                            "{}: design too large or too deep; \"{}\" ignored",
                            circuit.name, comp.attrs.circuit
                        ));
                        continue;
                    }
                    let Some(shape) = comp.attrs.sub.clone() else {
                        continue;
                    };
                    stack.push(child);
                    let cid = self.expand(
                        project,
                        child,
                        Some((id, li as u32)),
                        comp.loc,
                        stack,
                        unions,
                        attrs,
                    );
                    stack.pop();
                    // components are visited in order, so this stays sorted
                    self.insts[id as usize].children.push((li as u32, cid));
                    // connect instance port nets with the child's pin nets
                    let child_c = &project.circuits[child];
                    let child_nl = self.netlists[child].clone();
                    let child_map = self.insts[cid as usize].net_map.clone();
                    for (pi, sp) in shape.ports.iter().enumerate() {
                        let Some(pin_idx) = child_c
                            .components
                            .iter()
                            .position(|k| k.kind == Kind::Pin && k.loc == sp.pin_loc)
                        else {
                            continue;
                        };
                        let Some(outer) = conns.get(pi) else { continue };
                        let inner = &child_nl.ports[pin_idx][0];
                        for (a, b) in outer.nets.iter().zip(&inner.nets) {
                            unions.push((net_map[*a as usize], child_map[*b as usize]));
                        }
                    }
                }
                _ => {
                    let passive = parent.is_some() && comp.kind == Kind::Pin;
                    if !computes(comp.kind, comp.attrs.output, passive) {
                        continue;
                    }
                    let fi = self.comps.len() as u32;
                    self.insts[id as usize].comp_map[li] = fi;
                    let port0 = self.ports.len() as u32;
                    for pc in conns {
                        self.ports.push(FlatPort {
                            net0: self.port_nets.len() as u32,
                            width: pc.nets.len() as u8,
                            dir: pc.dir,
                            connected: pc.connected,
                        });
                        self.port_nets
                            .extend(pc.nets.iter().map(|&n| net_map[n as usize]));
                    }
                    self.comps.push(FlatComp {
                        kind: comp.kind,
                        loc: comp.loc,
                        attrs: shared[li].clone(),
                        port0,
                        nports: conns.len() as u16,
                        inst: id,
                        local: li as u32,
                    });
                }
            }
        }
        id
    }

    /// Global nets of a local net list in instance `inst`.
    pub fn map_nets(&self, inst: u32, nets: &[NetId]) -> Vec<NetId> {
        let m = &self.insts[inst as usize].net_map;
        nets.iter()
            .map(|&n| m.get(n as usize).copied().unwrap_or(u32::MAX))
            .collect()
    }

    /// Follow a path of subcircuit component indices from the root.
    pub fn instance_at(&self, path: &[usize]) -> Option<u32> {
        let mut cur = 0u32;
        for &c in path {
            cur = self.insts.get(cur as usize)?.child(c as u32)?;
        }
        Some(cur)
    }

    /// Locations of the subcircuit components from the root down to `inst`.
    pub fn path(&self, inst: u32) -> Vec<Pt> {
        let mut out = vec![];
        let mut i = inst;
        while let Some((p, _)) = self.insts[i as usize].parent {
            out.push(self.insts[i as usize].loc);
            i = p;
        }
        out.reverse();
        out
    }

    #[inline]
    pub fn port(&self, comp: usize, p: usize) -> &FlatPort {
        &self.ports[self.comps[comp].port0 as usize + p]
    }

    /// Global nets of port `p` of flat component `comp` (empty if out of range).
    #[inline]
    pub fn port_nets(&self, comp: usize, p: usize) -> &[NetId] {
        let c = &self.comps[comp];
        if p >= c.nports as usize {
            return &[];
        }
        let fp = &self.ports[c.port0 as usize + p];
        &self.port_nets[fp.net0 as usize..fp.net0 as usize + fp.width as usize]
    }
}
