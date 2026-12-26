//! Readable, synthesizable Verilog generation.
//!
//! One module per circuit, children first. The generator works from the bit-level
//! netlist, so splitters and tunnels become plain bit selects and concatenations.
//! Every component output becomes a named signal (its label when it has one) and every
//! component input is written as an expression over those signals.
//!
//! Mapping:
//! * input pins → `input`s, output pins → `output`s
//! * every Clock component → one shared `clk` input (passed down to submodules)
//! * Buttons / DIP switches → extra inputs; LEDs / displays → extra outputs.
//!   Those inside subcircuits are passed up as `<instance>_<name>` ports.
//! * gates, plexers, arithmetic → `assign`
//! * flip-flops, registers, counters, RAM → `always @(posedge …)` blocks

use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;

use logisim_core::component::{Component, Kind, RamBus};
use logisim_core::netlist::{NetId, Netlist};
use logisim_core::value::mask;
use logisim_core::{Circuit, PortDir, Project, Pt};

#[derive(Debug, Default)]
pub struct VerilogOutput {
    pub code: String,
    pub warnings: Vec<String>,
}

const KEYWORDS: &[&str] = &[
    "always",
    "and",
    "assign",
    "begin",
    "buf",
    "case",
    "default",
    "else",
    "end",
    "endcase",
    "endmodule",
    "for",
    "function",
    "if",
    "initial",
    "inout",
    "input",
    "integer",
    "module",
    "nand",
    "negedge",
    "nor",
    "not",
    "or",
    "output",
    "parameter",
    "posedge",
    "reg",
    "wire",
    "xnor",
    "xor",
    "logic",
    "signed",
    "clk",
    "genvar",
    "generate",
    "endgenerate",
    "tri",
    "supply0",
    "supply1",
];

fn sanitize(s: &str) -> String {
    let mut out: String = s
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    if out.is_empty() || out.starts_with(|c: char| c.is_ascii_digit()) {
        out.insert(0, 'n');
    }
    if KEYWORDS.contains(&out.as_str()) {
        out.push('_');
    }
    out
}

struct Names(HashSet<String>);
impl Names {
    fn new() -> Names {
        Names(
            KEYWORDS
                .iter()
                .map(|s| s.to_string())
                .chain(["clk".to_string()])
                .collect(),
        )
    }
    fn fresh(&mut self, base: &str) -> String {
        let base = sanitize(base);
        if self.0.insert(base.clone()) {
            return base;
        }
        (2..)
            .map(|i| format!("{base}_{i}"))
            .find(|n| self.0.insert(n.clone()))
            .unwrap()
    }
}

fn range(w: u8) -> String {
    if w <= 1 {
        String::new()
    } else {
        format!("[{}:0] ", w - 1)
    }
}

fn literal(width: u8, v: u64) -> String {
    let v = v & mask(width);
    if width == 1 {
        format!("1'b{v}")
    } else {
        format!("{width}'h{v:x}")
    }
}

fn zs(width: u8) -> String {
    if width == 1 {
        "1'bz".into()
    } else {
        format!("{{{width}{{1'bz}}}}")
    }
}

/// A module's interface, shared between its definition and its instantiations.
#[derive(Clone, Debug, Default)]
struct Interface {
    module: String,
    /// Pin location → port name (for matching subcircuit ports).
    pins: HashMap<Pt, String>,
    /// (name, is_input, width) in declaration order (excluding clk).
    ports: Vec<(String, bool, u8)>,
    has_clk: bool,
    /// Extra I/O ports (buttons, LEDs, …) that parents must pass up: (name, is_input, width).
    extra: Vec<(String, bool, u8)>,
}

#[derive(Clone)]
struct Signal {
    name: String,
    width: u8,
}

struct Gen<'a> {
    nl: &'a Netlist,
    driver: HashMap<NetId, (usize, u8)>,
    signals: Vec<Signal>,
    port_sig: HashMap<(usize, usize), usize>,
    warnings: Vec<String>,
    undriven_used: bool,
}

impl Gen<'_> {
    /// Expression for a vector of nets (LSB first), compressing runs into part-selects.
    fn expr(&mut self, nets: &[NetId]) -> String {
        let mut runs: Vec<(Option<usize>, u8, u8)> = Vec::new();
        for &n in nets.iter().rev() {
            let src = self.driver.get(&n).copied();
            if src.is_none() {
                self.undriven_used = true;
            }
            match (runs.last_mut(), src) {
                (Some((None, _, count)), None) => *count += 1,
                (Some((Some(rs), _, lo)), Some((s, b))) if *rs == s && *lo > 0 && b == *lo - 1 => {
                    *lo = b
                }
                (_, Some((s, b))) => runs.push((Some(s), b, b)),
                (_, None) => runs.push((None, 0, 1)),
            }
        }
        let mut parts: Vec<String> = runs
            .into_iter()
            .map(|(s, hi, lo)| match s {
                None => literal(lo, 0),
                Some(s) => {
                    let sig = &self.signals[s];
                    if sig.width == 1 || (lo == 0 && hi == sig.width - 1) {
                        sig.name.clone()
                    } else if hi == lo {
                        format!("{}[{hi}]", sig.name)
                    } else {
                        format!("{}[{hi}:{lo}]", sig.name)
                    }
                }
            })
            .collect();
        if parts.len() == 1 {
            parts.pop().unwrap()
        } else {
            format!("{{{}}}", parts.join(", "))
        }
    }

    fn input(&mut self, ci: usize, pi: usize) -> String {
        match self.nl.ports.get(ci).and_then(|p| p.get(pi)) {
            Some(pc) => {
                let nets = pc.nets.clone();
                self.expr(&nets)
            }
            None => "1'b0".into(),
        }
    }

    /// Input expression, or `dflt` if nothing is attached.
    fn input_or(&mut self, ci: usize, pi: usize, dflt: &str) -> String {
        if self.connected(ci, pi) {
            self.input(ci, pi)
        } else {
            dflt.to_string()
        }
    }

    fn connected(&self, ci: usize, pi: usize) -> bool {
        self.nl
            .ports
            .get(ci)
            .and_then(|p| p.get(pi))
            .map(|p| p.connected)
            .unwrap_or(false)
    }

    fn sig(&self, ci: usize, pi: usize) -> String {
        self.port_sig
            .get(&(ci, pi))
            .map(|&s| self.signals[s].name.clone())
            .unwrap_or_else(|| "/*?*/".into())
    }

    fn add_signal(&mut self, ci: usize, pi: usize, name: String, width: u8) {
        let id = self.signals.len();
        self.signals.push(Signal { name, width });
        self.port_sig.insert((ci, pi), id);
        for (bi, &net) in self.nl.ports[ci][pi].nets.iter().enumerate() {
            if let Some(prev) = self.driver.insert(net, (id, bi as u8)) {
                if prev.0 != id {
                    let other = self.signals[prev.0].name.clone();
                    self.warnings.push(format!(
                        "net driven by both {other} and {}; using the latter",
                        self.signals[id].name
                    ));
                }
            }
        }
    }
}

/// Short identifier prefix per kind.
fn tag(k: Kind) -> &'static str {
    match k {
        Kind::Pin => "in",
        Kind::Constant => "const",
        Kind::Ground => "gnd",
        Kind::Power => "vcc",
        Kind::DFlipFlop | Kind::TFlipFlop | Kind::JkFlipFlop | Kind::SrFlipFlop => "ff",
        Kind::Register => "reg",
        Kind::Counter => "cnt",
        Kind::Rom => "rom",
        Kind::Ram => "ram",
        Kind::And => "and",
        Kind::Or => "or",
        Kind::Nand => "nand",
        Kind::Nor => "nor",
        Kind::Xor => "xor",
        Kind::Xnor => "xnor",
        Kind::Not => "not",
        Kind::Buffer => "buf",
        Kind::ControlledBuffer | Kind::ControlledInverter => "tbuf",
        Kind::Mux => "mux",
        Kind::Demux => "demux",
        Kind::Decoder => "dec",
        Kind::PriorityEncoder => "penc",
        Kind::BitSelector => "bitsel",
        Kind::BitExtender => "ext",
        Kind::Adder => "add",
        Kind::Subtractor => "sub",
        Kind::Multiplier => "mul",
        Kind::Divider => "div",
        Kind::Negator => "neg",
        Kind::Comparator => "cmp",
        Kind::Shifter => "shift",
        Kind::Button => "btn",
        Kind::DipSwitch => "dip",
        Kind::Subcircuit => "u",
        _ => "x",
    }
}

fn ext_to(expr: &str, w: u8, signed: bool, to: u8, sign_bit: &str) -> String {
    if to <= w {
        return expr.to_string();
    }
    if signed {
        format!("{{{{{}{{{sign_bit}}}}}, {expr}}}", to - w)
    } else {
        format!("{{{}'b0, {expr}}}", to - w)
    }
}

/// Generate Verilog for `root` and every circuit it uses (children first).
pub fn project_to_verilog(p: &Project, root: usize) -> VerilogOutput {
    let mut p = p.clone();
    p.refresh_subcircuits();
    // order: post-order DFS, skipping recursion
    let mut order = vec![];
    let mut state = vec![0u8; p.circuits.len()];
    let mut warnings = vec![];
    fn visit(
        p: &Project,
        i: usize,
        state: &mut [u8],
        order: &mut Vec<usize>,
        warnings: &mut Vec<String>,
    ) {
        match state[i] {
            2 => return,
            1 => {
                warnings.push(format!("circuit {} contains itself", p.circuits[i].name));
                return;
            }
            _ => {}
        }
        state[i] = 1;
        for k in &p.circuits[i].components {
            if k.kind == Kind::Subcircuit {
                if let Some(j) = p.circuit_index(&k.attrs.circuit) {
                    visit(p, j, state, order, warnings);
                }
            }
        }
        state[i] = 2;
        order.push(i);
    }
    visit(&p, root, &mut state, &mut order, &mut warnings);
    let mut ifaces: HashMap<usize, Interface> = HashMap::new();
    let mut module_names = Names::new();
    let mut code = String::new();
    for &ci in &order {
        let (text, iface, w) = gen_module(&p, ci, &ifaces, &mut module_names);
        warnings.extend(
            w.into_iter()
                .map(|w| format!("{}: {w}", p.circuits[ci].name)),
        );
        if !code.is_empty() {
            code.push('\n');
        }
        code.push_str(&text);
        ifaces.insert(ci, iface);
    }
    let mut header = format!(
        "// Generated by Logisim-RS from circuit \"{}\".\n",
        p.circuits[root].name
    );
    for w in &warnings {
        let _ = writeln!(header, "// WARNING: {w}");
    }
    header.push('\n');
    VerilogOutput {
        code: header + &code,
        warnings,
    }
}

/// Generate Verilog for a single circuit (no subcircuits resolved).
pub fn circuit_to_verilog(c: &Circuit) -> VerilogOutput {
    let p = Project {
        circuits: vec![c.clone()],
        main: 0,
        ..Default::default()
    };
    project_to_verilog(&p, 0)
}

fn gen_module(
    p: &Project,
    ci: usize,
    ifaces: &HashMap<usize, Interface>,
    module_names: &mut Names,
) -> (String, Interface, Vec<String>) {
    let c = &p.circuits[ci];
    let nl = Netlist::build(c);
    let mut names = Names::new();
    let mut g = Gen {
        nl: &nl,
        driver: HashMap::new(),
        signals: vec![],
        port_sig: HashMap::new(),
        warnings: vec![],
        undriven_used: false,
    };
    let mut iface = Interface {
        module: module_names.fresh(&c.name),
        ..Default::default()
    };
    for pt in &nl.conflicts {
        g.warnings.push(format!("bit-width mismatch at {pt}"));
    }

    // ---- interface: pins, clocks, I/O devices, children's I/O --------------------
    let mut out_assign: Vec<(String, u8, usize, usize)> = vec![]; // (port name, width, comp, port)
    let mut counters: HashMap<&str, usize> = HashMap::new();
    let base_name = |k: &Component, counters: &mut HashMap<&str, usize>| -> String {
        if !k.attrs.label.is_empty() {
            return k.attrs.label.clone();
        }
        let t = tag(k.kind);
        let n = counters.entry(t).or_insert(0);
        *n += 1;
        format!("{t}{n}")
    };
    let mut clock_durations = HashSet::new();
    for (i, k) in c.components.iter().enumerate() {
        match k.kind {
            Kind::Pin if !k.attrs.output => {
                let name = names.fresh(&base_name(k, &mut counters));
                iface.pins.insert(k.loc, name.clone());
                iface.ports.push((name.clone(), true, k.attrs.width));
                g.add_signal(i, 0, name, k.attrs.width);
            }
            Kind::Pin => {
                let name = names.fresh(&k.label_or(&format!("out{}", out_assign.len() + 1)));
                iface.pins.insert(k.loc, name.clone());
                iface.ports.push((name.clone(), false, k.attrs.width));
                out_assign.push((name, k.attrs.width, i, 0));
            }
            Kind::Clock => {
                iface.has_clk = true;
                clock_durations.insert((k.attrs.high, k.attrs.low, k.attrs.phase));
                let id = g.signals.len();
                g.signals.push(Signal {
                    name: "clk".into(),
                    width: 1,
                });
                g.port_sig.insert((i, 0), id);
                for &net in &nl.ports[i][0].nets {
                    g.driver.insert(net, (id, 0));
                }
            }
            Kind::Button => {
                let name = names.fresh(&base_name(k, &mut counters));
                iface.extra.push((name.clone(), true, 1));
                g.add_signal(i, 0, name, 1);
            }
            Kind::DipSwitch => {
                let name = names.fresh(&base_name(k, &mut counters));
                iface.extra.push((name.clone(), true, k.attrs.count));
                for s in 0..k.attrs.count as usize {
                    g.add_signal(
                        i,
                        s,
                        if k.attrs.count == 1 {
                            name.clone()
                        } else {
                            format!("{name}[{s}]")
                        },
                        1,
                    );
                }
            }
            Kind::Led => {
                let name = names.fresh(&k.label_or(&format!("led{}", i)));
                iface.extra.push((name.clone(), false, 1));
                out_assign.push((name, 1, i, 0));
            }
            Kind::HexDigit => {
                let name = names.fresh(&k.label_or(&format!("hex{}", i)));
                iface.extra.push((name.clone(), false, 4));
                out_assign.push((name.clone(), 4, i, 0));
                if k.attrs.dp {
                    let dp = names.fresh(&format!("{name}_dp"));
                    iface.extra.push((dp.clone(), false, 1));
                    out_assign.push((dp, 1, i, 1));
                }
            }
            Kind::SevenSegment => {
                let name = names.fresh(&k.label_or(&format!("seg{}", i)));
                if k.attrs.bus_input {
                    let w = if k.attrs.dp { 8 } else { 7 };
                    iface.extra.push((name.clone(), false, w));
                    out_assign.push((name, w, i, 0));
                } else {
                    for (pi, s) in ["a", "b", "c", "d", "e", "f", "g", "dp"]
                        .iter()
                        .enumerate()
                        .take(if k.attrs.dp { 8 } else { 7 })
                    {
                        let n = names.fresh(&format!("{name}_{s}"));
                        iface.extra.push((n.clone(), false, 1));
                        out_assign.push((n, 1, i, pi));
                    }
                }
            }
            _ => {}
        }
    }
    if clock_durations.len() > 1 {
        g.warnings
            .push("clocks with different durations share one clk input".into());
    }

    // ---- name every other driving port ----------------------------------------------
    let mut inst_extra: Vec<(usize, Vec<(String, String, bool, u8)>)> = vec![]; // (comp, [(child port, our port, in, width)])
    for (i, k) in c.components.iter().enumerate() {
        match k.kind {
            Kind::Pin
            | Kind::Clock
            | Kind::Button
            | Kind::DipSwitch
            | Kind::Text
            | Kind::Tunnel
            | Kind::Splitter
            | Kind::Probe
            | Kind::Led => continue,
            Kind::Foreign => {
                let (lib, name) = k.attrs.foreign.clone().unwrap_or_default();
                g.warnings.push(format!(
                    "{name} {lib} at {} is not supported by the HDL generator and was left out",
                    k.loc
                ));
                continue;
            }
            Kind::Subcircuit => {
                let Some(child) = p.circuit_index(&k.attrs.circuit) else {
                    continue;
                };
                let Some(ci_face) = ifaces.get(&child) else {
                    continue;
                };
                if ci_face.has_clk {
                    iface.has_clk = true;
                }
                let base = names.fresh(&base_name(k, &mut counters));
                let Some(shape) = &k.attrs.sub else { continue };
                for (pi, sp) in shape.ports.iter().enumerate() {
                    if !sp.input {
                        let pname = ci_face
                            .pins
                            .get(&sp.pin_loc)
                            .cloned()
                            .unwrap_or_else(|| format!("p{pi}"));
                        g.add_signal(i, pi, names.fresh(&format!("{base}_{pname}")), sp.width);
                    }
                }
                let mut ex = vec![];
                for (n, is_in, w) in &ci_face.extra {
                    let ours = names.fresh(&format!("{base}_{n}"));
                    iface.extra.push((ours.clone(), *is_in, *w));
                    ex.push((n.clone(), ours, *is_in, *w));
                }
                inst_extra.push((i, ex));
                // remember the instance name in signal table via a pseudo-signal on port usize::MAX
                g.signals.push(Signal {
                    name: base,
                    width: 0,
                });
                g.port_sig.insert((i, usize::MAX), g.signals.len() - 1);
                continue;
            }
            _ => {}
        }
        let ports = k.ports();
        let outs: Vec<usize> = ports
            .iter()
            .enumerate()
            .filter(|(_, p)| {
                p.dir == PortDir::Out || (k.kind == Kind::Ram && p.dir == PortDir::InOut)
            })
            .map(|(i, _)| i)
            .collect();
        if outs.is_empty() {
            continue;
        }
        let base = base_name(k, &mut counters);
        for &pi in &outs {
            let name = if outs.len() == 1 {
                names.fresh(&base)
            } else {
                names.fresh(&format!("{base}_{}", ports[pi].name))
            };
            g.add_signal(i, pi, name, ports[pi].width);
        }
    }

    // ---- body -------------------------------------------------------------------------
    let mut decls = String::new();
    let mut body = String::new();
    let mut seq = String::new();
    for (i, k) in c.components.iter().enumerate() {
        let a = &k.attrs;
        let w = a.width;
        let kind = k.kind;
        match kind {
            _ if kind.is_gate() => {
                let n = a.inputs as usize;
                let mut terms = vec![];
                for j in 0..n {
                    if !g.connected(i, j) {
                        continue;
                    }
                    let e = g.input(i, j);
                    terms.push(if (a.negate >> j) & 1 == 1 {
                        format!("~{e}")
                    } else {
                        e
                    });
                }
                let out = g.sig(i, n);
                let _ = writeln!(decls, "  wire {}{out};", range(w));
                if terms.is_empty() {
                    let _ = writeln!(
                        body,
                        "  assign {out} = {}; // no inputs connected",
                        literal(w, 0)
                    );
                    continue;
                }
                let op = match kind {
                    Kind::And | Kind::Nand => " & ",
                    Kind::Or | Kind::Nor => " | ",
                    _ => " ^ ",
                };
                let core =
                    if matches!(kind, Kind::Xor | Kind::Xnor) && !a.xor_odd && terms.len() > 2 {
                        (0..terms.len())
                            .map(|x| {
                                let t: Vec<String> = terms
                                    .iter()
                                    .enumerate()
                                    .map(|(y, t)| if x == y { t.clone() } else { format!("~{t}") })
                                    .collect();
                                format!("({})", t.join(" & "))
                            })
                            .collect::<Vec<_>>()
                            .join(" | ")
                    } else {
                        terms.join(op)
                    };
                let rhs = if matches!(kind, Kind::Nand | Kind::Nor | Kind::Xnor) {
                    format!("~({core})")
                } else {
                    core
                };
                let _ = writeln!(body, "  assign {out} = {rhs};");
            }
            Kind::Not | Kind::Buffer => {
                let out = g.sig(i, 1);
                let _ = writeln!(decls, "  wire {}{out};", range(w));
                let rhs = if g.connected(i, 0) {
                    let e = g.input(i, 0);
                    if kind == Kind::Not {
                        format!("~{e}")
                    } else {
                        e
                    }
                } else {
                    literal(w, 0)
                };
                let _ = writeln!(body, "  assign {out} = {rhs};");
            }
            Kind::ControlledBuffer | Kind::ControlledInverter => {
                let out = g.sig(i, 0);
                let x = g.input(i, 1);
                let en = g.input(i, 2);
                let v = if kind == Kind::ControlledInverter {
                    format!("~{x}")
                } else {
                    x
                };
                let _ = writeln!(decls, "  wire {}{out};", range(w));
                let _ = writeln!(body, "  assign {out} = {en} ? {v} : {};", zs(w));
            }
            Kind::Constant | Kind::Ground | Kind::Power => {
                let v = match kind {
                    Kind::Constant => a.value,
                    Kind::Ground => 0,
                    _ => u64::MAX,
                };
                let out = g.sig(i, 0);
                let _ = writeln!(decls, "  wire {}{out} = {};", range(w), literal(w, v));
            }
            Kind::BitExtender => {
                let out = g.sig(i, 0);
                let x = g.input(i, 1);
                let iw = a.in_width;
                let _ = writeln!(decls, "  wire {}{out};", range(w));
                let rhs = if w <= iw {
                    if iw == 1 {
                        x
                    } else {
                        format!("{x}[{}:0]", w - 1)
                    }
                } else {
                    let fill = match a.ext {
                        0 => "1'b0".to_string(),
                        1 => "1'b1".to_string(),
                        2 => {
                            if iw == 1 {
                                x.clone()
                            } else {
                                format!("{x}[{}]", iw - 1)
                            }
                        }
                        _ => g.input(i, 2),
                    };
                    format!("{{{{{}{{{fill}}}}}, {x}}}", w - iw)
                };
                let _ = writeln!(body, "  assign {out} = {rhs};");
            }
            Kind::Mux => {
                let inputs = 1usize << a.select;
                let sel = g.input(i, inputs);
                let ins: Vec<String> = (0..inputs).map(|j| g.input(i, j)).collect();
                let out_port = k.ports().len() - 1;
                let out = g.sig(i, out_port);
                let _ = writeln!(decls, "  wire {}{out};", range(w));
                let mut rhs = if inputs == 2 {
                    format!("{sel} ? {} : {}", ins[1], ins[0])
                } else {
                    let mut s = String::new();
                    for (j, e) in ins.iter().enumerate().take(inputs - 1) {
                        let _ = write!(s, "({sel} == {}'d{j}) ? {e} :\n      ", a.select);
                    }
                    s.push_str(&ins[inputs - 1]);
                    s
                };
                if a.enable && g.connected(i, inputs + 1) {
                    let en = g.input(i, inputs + 1);
                    let off = if a.disabled_floating {
                        zs(w)
                    } else {
                        literal(w, 0)
                    };
                    rhs = format!("{en} ? ({rhs}) : {off}");
                }
                let _ = writeln!(body, "  assign {out} = {rhs};");
            }
            Kind::Demux | Kind::Decoder => {
                let outputs = 1usize << a.select;
                let dw = if kind == Kind::Decoder { 1 } else { w };
                let sel = g.input(i, outputs);
                let en = if a.enable && g.connected(i, outputs + 1) {
                    Some(g.input(i, outputs + 1))
                } else {
                    None
                };
                let data = if kind == Kind::Decoder {
                    "1'b1".to_string()
                } else {
                    g.input(i, outputs + if a.enable { 2 } else { 1 })
                };
                let other = if a.tristate { zs(dw) } else { literal(dw, 0) };
                let off = if a.disabled_floating {
                    zs(dw)
                } else {
                    literal(dw, 0)
                };
                for j in 0..outputs {
                    let out = g.sig(i, j);
                    let _ = writeln!(decls, "  wire {}{out};", range(dw));
                    let core = format!("({sel} == {}'d{j}) ? {data} : {other}", a.select);
                    let rhs = match &en {
                        Some(e) => format!("{e} ? ({core}) : {off}"),
                        None => core,
                    };
                    let _ = writeln!(body, "  assign {out} = {rhs};");
                }
            }
            Kind::PriorityEncoder => {
                let n = 1usize << a.select;
                let s = a.select;
                let ins: Vec<String> = (0..n).map(|j| g.input_or(i, j, "1'b0")).collect();
                let en = g.input_or(i, n + 1, "1'b1");
                let (out, eno, gs) = (g.sig(i, n), g.sig(i, n + 2), g.sig(i, n + 3));
                let _ = writeln!(
                    decls,
                    "  reg  {}{out};\n  reg  {gs};\n  wire {eno};",
                    range(s)
                );
                let _ = writeln!(
                    seq,
                    "  always @* begin\n    {out} = {};\n    {gs} = 1'b0;\n    if ({en}) begin",
                    literal(s, 0)
                );
                for (j, e) in ins.iter().enumerate() {
                    let _ = writeln!(
                        seq,
                        "      if ({e}) begin {out} = {}; {gs} = 1'b1; end",
                        literal(s, j as u64)
                    );
                }
                let _ = writeln!(seq, "    end\n  end");
                let _ = writeln!(body, "  assign {eno} = {en} & ~{gs};");
            }
            Kind::BitSelector => {
                let out = g.sig(i, 0);
                let data = g.input(i, 1);
                let sel = g.input(i, 2);
                let gw = a.group.max(1);
                let _ = writeln!(decls, "  wire {}{out};", range(gw));
                let _ = writeln!(body, "  assign {out} = {data} >> ({sel} * {gw});");
            }
            Kind::Adder | Kind::Subtractor => {
                let (x, y) = (g.input(i, 0), g.input(i, 1));
                let cin = g.input_or(i, 3, "1'b0");
                let (s, co) = (g.sig(i, 2), g.sig(i, 4));
                let _ = writeln!(decls, "  wire {}{s};\n  wire {co};", range(w));
                if kind == Kind::Adder {
                    let _ = writeln!(body, "  assign {{{co}, {s}}} = {x} + {y} + {cin};");
                } else {
                    let _ = writeln!(
                        body,
                        "  assign {{{co}, {s}}} = {{1'b0, {x}}} - {{1'b0, {y}}} - {cin};"
                    );
                }
            }
            Kind::Multiplier => {
                let (x, y) = (g.input(i, 0), g.input(i, 1));
                let cin = g.input_or(i, 3, &literal(w, 0));
                let (lo, hi) = (g.sig(i, 2), g.sig(i, 4));
                let (sa, sb) = (a.mode != 1, a.mode == 0);
                let w2 = w * 2;
                let msb = |e: &str| {
                    if w == 1 {
                        e.to_string()
                    } else {
                        format!("{e}[{}]", w - 1)
                    }
                };
                let ex = ext_to(&x, w, sa, w2, &msb(&x));
                let ey = ext_to(&y, w, sb, w2, &msb(&y));
                let ec = ext_to(&cin, w, sa || sb, w2, &msb(&cin));
                let _ = writeln!(decls, "  wire {}{lo};\n  wire {}{hi};", range(w), range(w));
                let _ = writeln!(body, "  assign {{{hi}, {lo}}} = {ex} * {ey} + {ec};");
            }
            Kind::Divider => {
                let (x, y) = (g.input(i, 0), g.input(i, 1));
                let (q, r) = (g.sig(i, 2), g.sig(i, 4));
                let den = names.fresh(&format!("{q}_den"));
                let _ = writeln!(
                    decls,
                    "  wire {}{q};\n  wire {}{r};\n  wire {}{den};",
                    range(w),
                    range(w),
                    range(w)
                );
                let _ = writeln!(
                    body,
                    "  assign {den} = ({y} == {}) ? {} : {y};",
                    literal(w, 0),
                    literal(w, 1)
                );
                let num = if g.connected(i, 3) {
                    format!("{{{}, {x}}}", g.input(i, 3))
                } else {
                    x.clone()
                };
                if a.mode == 1 {
                    let _ = writeln!(
                        body,
                        "  assign {q} = {num} / {den};\n  assign {r} = {num} % {den};"
                    );
                } else {
                    let _ = writeln!(body, "  assign {q} = $signed({num}) / $signed({den});\n  assign {r} = $signed({num}) % $signed({den});");
                }
            }
            Kind::Negator => {
                let out = g.sig(i, 1);
                let x = g.input(i, 0);
                let _ = writeln!(decls, "  wire {}{out};", range(w));
                let _ = writeln!(body, "  assign {out} = -{x};");
            }
            Kind::Comparator => {
                let (x, y) = (g.input(i, 0), g.input(i, 1));
                let (gt, eq, lt) = (g.sig(i, 2), g.sig(i, 3), g.sig(i, 4));
                let (ex, ey) = if a.mode == 1 {
                    (x, y)
                } else {
                    (format!("$signed({x})"), format!("$signed({y})"))
                };
                let _ = writeln!(decls, "  wire {gt};\n  wire {eq};\n  wire {lt};");
                let _ = writeln!(body, "  assign {gt} = {ex} > {ey};\n  assign {eq} = {ex} == {ey};\n  assign {lt} = {ex} < {ey};");
            }
            Kind::Shifter => {
                let (x, d) = (g.input(i, 0), g.input(i, 1));
                let out = g.sig(i, 2);
                let _ = writeln!(decls, "  wire {}{out};", range(w));
                let rhs = match a.shift {
                    1 => format!("{x} >> {d}"),
                    2 => format!("$signed({x}) >>> {d}"),
                    3 | 4 => {
                        let dd = names.fresh(&format!("{out}_amt"));
                        let sw = logisim_core::component::shift_bits(w);
                        let _ = writeln!(decls, "  wire {}{dd};", range(sw + 1));
                        let _ = writeln!(body, "  assign {dd} = ({d} >= {w}) ? {d} - {w} : {d};");
                        if a.shift == 3 {
                            format!("({x} << {dd}) | ({x} >> ({w} - {dd}))")
                        } else {
                            format!("({x} >> {dd}) | ({x} << ({w} - {dd}))")
                        }
                    }
                    _ => format!("{x} << {d}"),
                };
                let _ = writeln!(body, "  assign {out} = {rhs};");
            }
            k if k.is_flip_flop() => {
                let n = if matches!(k, Kind::JkFlipFlop | Kind::SrFlipFlop) {
                    2
                } else {
                    1
                };
                let ins: Vec<String> = (0..n).map(|j| g.input_or(i, j, "1'b0")).collect();
                let clk = g.input(i, n);
                let (q, nq) = (g.sig(i, n + 1), g.sig(i, n + 2));
                let r = g.connected(i, n + 3).then(|| g.input(i, n + 3));
                let s = g.connected(i, n + 4).then(|| g.input(i, n + 4));
                let _ = writeln!(decls, "  reg  {q} = 1'b0;\n  wire {nq};");
                let _ = writeln!(body, "  assign {nq} = ~{q};");
                let next = match k {
                    Kind::DFlipFlop => ins[0].clone(),
                    Kind::TFlipFlop => format!("{} ^ {q}", ins[0]),
                    Kind::JkFlipFlop => format!("({} & ~{q}) | (~{} & {q})", ins[0], ins[1]),
                    _ => format!("{} | (~{} & {q})", ins[0], ins[1]),
                };
                emit_seq(
                    &mut seq,
                    &mut g.warnings,
                    a.falling,
                    a.level,
                    &clk,
                    r.as_deref(),
                    s.as_deref(),
                    &q,
                    "1'b0",
                    "1'b1",
                    &format!("{q} <= {next};"),
                );
            }
            Kind::Register => {
                let q = g.sig(i, 4);
                let d = g.input(i, 0);
                let clk = g.input(i, 1);
                let clr = g.connected(i, 2).then(|| g.input(i, 2));
                let en = g.connected(i, 3).then(|| g.input(i, 3));
                let _ = writeln!(decls, "  reg  {}{q} = {};", range(w), literal(w, 0));
                let stmt = match en {
                    Some(e) => format!("if ({e}) {q} <= {d};"),
                    None => format!("{q} <= {d};"),
                };
                emit_seq(
                    &mut seq,
                    &mut g.warnings,
                    a.falling,
                    a.level,
                    &clk,
                    clr.as_deref(),
                    None,
                    &q,
                    &literal(w, 0),
                    "",
                    &stmt,
                );
            }
            Kind::Counter => {
                let q = g.sig(i, 0);
                let carry = g.sig(i, 7);
                let d = g.input_or(i, 1, &literal(w, 0));
                let clk = g.input(i, 2);
                let clr = g.connected(i, 3).then(|| g.input(i, 3));
                let ld = g.input_or(i, 4, "1'b0");
                let up = g.input_or(i, 5, "1'b1");
                let en = g.input_or(i, 6, "1'b1");
                let max = literal(w, a.max);
                let zero = literal(w, 0);
                let one = literal(w, 1);
                let _ = writeln!(decls, "  reg  {}{q} = {zero};\n  wire {carry};", range(w));
                let _ = writeln!(
                    body,
                    "  assign {carry} = {up} ? ({q} == {max}) : ({q} == {zero});"
                );
                let load = format!("(({d}) > {max} ? ({d}) & {max} : ({d}))");
                let at_goal = match a.on_goal {
                    0 => format!("{q} <= {up} ? {zero} : {max};"),
                    1 => format!("{q} <= {q};"),
                    3 => format!("{q} <= {load};"),
                    _ => format!("{q} <= {up} ? {q} + {one} : {q} - {one};"),
                };
                let stmt = format!(
                    "if ({ld}) {q} <= {load};\n    else if ({en}) begin\n      if ({q} == ({up} ? {max} : {zero})) {at_goal}\n      else {q} <= {up} ? {q} + {one} : {q} - {one};\n    end"
                );
                emit_seq(
                    &mut seq,
                    &mut g.warnings,
                    a.falling,
                    a.level,
                    &clk,
                    clr.as_deref(),
                    None,
                    &q,
                    &zero,
                    "",
                    &stmt,
                );
            }
            Kind::Rom => {
                let data = g.sig(i, 1);
                let addr = g.input(i, 0);
                let mem = names.fresh(&format!("{data}_mem"));
                let depth = 1u64 << a.addr_width;
                let _ = writeln!(
                    decls,
                    "  wire {}{data};\n  reg  {}{mem} [0:{}];",
                    range(w),
                    range(w),
                    depth - 1
                );
                let _ = writeln!(seq, "  integer {mem}_i;\n  initial begin\n    for ({mem}_i = 0; {mem}_i < {depth}; {mem}_i = {mem}_i + 1) {mem}[{mem}_i] = {};", literal(w, 0));
                for (ad, v) in a.contents.iter_nonzero() {
                    let _ = writeln!(seq, "    {mem}[{ad}] = {};", literal(w, v));
                }
                let _ = writeln!(seq, "  end");
                let _ = writeln!(body, "  assign {data} = {mem}[{addr}];");
            }
            Kind::Ram => {
                let sep = a.bus != RamBus::Bidir;
                let base = if sep { 3 } else { 2 };
                let dout = g.sig(i, 1);
                let addr = g.input(i, 0);
                let din = if sep { g.input(i, 2) } else { dout.clone() };
                let oe = g.input_or(i, base, "1'b1");
                let we = g.input_or(i, base + 1, "1'b0");
                let clk = if a.level {
                    None
                } else {
                    Some(g.input(i, base + 2))
                };
                let mem = names.fresh(&format!("{dout}_mem"));
                let rd = names.fresh(&format!("{dout}_q"));
                let depth = 1u64 << a.addr_width;
                let _ = writeln!(
                    decls,
                    "  reg  {}{mem} [0:{}];\n  reg  {}{rd} = {};\n  wire {}{dout};",
                    range(w),
                    depth - 1,
                    range(w),
                    literal(w, 0),
                    range(w)
                );
                if !a.contents.is_empty() {
                    let _ = writeln!(seq, "  initial begin");
                    for (ad, v) in a.contents.iter_nonzero() {
                        let _ = writeln!(seq, "    {mem}[{ad}] = {};", literal(w, v));
                    }
                    let _ = writeln!(seq, "  end");
                }
                if a.clear_pin {
                    g.warnings
                        .push(format!("RAM {dout}: the clear pin is not exported"));
                }
                match clk {
                    Some(clk) => {
                        let edge = if a.falling { "negedge" } else { "posedge" };
                        let _ = writeln!(
                            seq,
                            "  always @({edge} {clk}) begin\n    if ({we}) {mem}[{addr}] <= {din};"
                        );
                        if !a.async_read {
                            let rv = if a.read_after_write {
                                format!("{we} ? {din} : {mem}[{addr}]")
                            } else {
                                format!("{mem}[{addr}]")
                            };
                            let _ = writeln!(seq, "    if ({oe}) {rd} <= {rv};");
                        }
                        let _ = writeln!(seq, "  end");
                        if a.async_read {
                            let _ = writeln!(body, "  always @* {rd} = {mem}[{addr}];");
                        }
                    }
                    None => {
                        g.warnings
                            .push(format!("RAM {dout}: level-triggered writes become a latch"));
                        let lvl = if a.falling {
                            format!("~{we}")
                        } else {
                            we.clone()
                        };
                        let _ = writeln!(seq, "  always @* begin\n    if ({lvl}) {mem}[{addr}] = {din};\n    {rd} = {mem}[{addr}];\n  end");
                    }
                }
                let drive = if sep && a.bus == RamBus::Separate {
                    rd.clone()
                } else {
                    format!("{oe} ? {rd} : {}", zs(w))
                };
                let _ = writeln!(body, "  assign {dout} = {drive};");
                if !sep {
                    g.warnings.push(format!(
                        "RAM {dout}: bidirectional data bus is modelled as a tri-state wire"
                    ));
                }
            }
            Kind::Subcircuit => {
                let Some(child) = p.circuit_index(&a.circuit) else {
                    continue;
                };
                let Some(cf) = ifaces.get(&child) else {
                    continue;
                };
                let Some(shape) = a.sub.clone() else { continue };
                let inst = g
                    .port_sig
                    .get(&(i, usize::MAX))
                    .map(|&s| g.signals[s].name.clone())
                    .unwrap_or_else(|| "u".into());
                let mut conns: Vec<String> = vec![];
                if cf.has_clk {
                    conns.push(".clk(clk)".into());
                }
                for (pi, sp) in shape.ports.iter().enumerate() {
                    let pname = cf
                        .pins
                        .get(&sp.pin_loc)
                        .cloned()
                        .unwrap_or_else(|| format!("p{pi}"));
                    if sp.input {
                        let e = if g.connected(i, pi) {
                            g.input(i, pi)
                        } else {
                            literal(sp.width, 0)
                        };
                        conns.push(format!(".{pname}({e})"));
                    } else {
                        let s = g.sig(i, pi);
                        let _ = writeln!(decls, "  wire {}{s};", range(sp.width));
                        conns.push(format!(".{pname}({s})"));
                    }
                }
                if let Some((_, ex)) = inst_extra.iter().find(|(c2, _)| *c2 == i) {
                    for (child_port, ours, _, _) in ex {
                        conns.push(format!(".{child_port}({ours})"));
                    }
                }
                let _ = writeln!(
                    body,
                    "  {} {inst} (\n    {}\n  );",
                    cf.module,
                    conns.join(",\n    ")
                );
            }
            _ => {}
        }
    }
    let mut outs_txt = String::new();
    for (name, _, ci2, pi) in &out_assign {
        let e = g.input(*ci2, *pi);
        let _ = writeln!(outs_txt, "  assign {name} = {e};");
    }
    if g.undriven_used {
        g.warnings
            .push("some inputs are not driven by anything; they are tied to 0".into());
    }

    // ---- assemble ---------------------------------------------------------------
    let mut port_lines: Vec<(String, String, u8)> = vec![];
    if iface.has_clk {
        port_lines.push(("input ".into(), "clk".into(), 1));
    }
    for (n, is_in, w) in iface.ports.iter().chain(&iface.extra) {
        port_lines.push((
            if *is_in {
                "input ".into()
            } else {
                "output".into()
            },
            n.clone(),
            *w,
        ));
    }
    let pad = port_lines
        .iter()
        .map(|(_, _, w)| range(*w).len())
        .max()
        .unwrap_or(0);
    let mut code = String::new();
    let _ = writeln!(code, "module {} (", iface.module);
    let lines: Vec<String> = port_lines
        .iter()
        .map(|(d, n, w)| format!("  {d} wire {:pad$}{n}", range(*w)))
        .collect();
    let _ = writeln!(code, "{}\n);", lines.join(",\n"));
    for part in [&decls, &body, &seq, &outs_txt] {
        if !part.is_empty() {
            code.push('\n');
            code.push_str(part);
        }
    }
    code.push_str("endmodule\n");
    (code, iface, g.warnings)
}

/// Emit an edge- or level-triggered block with optional async reset / preset.
#[allow(clippy::too_many_arguments)]
fn emit_seq(
    seq: &mut String,
    warnings: &mut Vec<String>,
    falling: bool,
    level: bool,
    clk: &str,
    reset: Option<&str>,
    preset: Option<&str>,
    q: &str,
    reset_val: &str,
    preset_val: &str,
    stmt: &str,
) {
    if level {
        warnings.push(format!("{q}: level-triggered storage becomes a latch"));
        let cond = if falling {
            format!("~{clk}")
        } else {
            clk.to_string()
        };
        let _ = writeln!(seq, "  always @* begin");
        let mut pre = "    ";
        if let Some(r) = reset {
            let _ = writeln!(seq, "    if ({r}) {q} = {reset_val};");
            pre = "    else ";
        }
        if let Some(s) = preset {
            let _ = writeln!(seq, "{pre}if ({s}) {q} = {preset_val};");
            pre = "    else ";
        }
        let _ = writeln!(
            seq,
            "{pre}if ({cond}) begin\n    {}\n    end\n  end",
            stmt.replace("<=", "=")
        );
        return;
    }
    let edge = if falling { "negedge" } else { "posedge" };
    let mut sens = format!("{edge} {clk}");
    if let Some(r) = reset {
        let _ = write!(sens, " or posedge {r}");
    }
    if let Some(s) = preset {
        let _ = write!(sens, " or posedge {s}");
    }
    let _ = writeln!(seq, "  always @({sens}) begin");
    let mut pre = "    ";
    if let Some(r) = reset {
        let _ = writeln!(seq, "    if ({r}) {q} <= {reset_val};");
        pre = "    else ";
    }
    if let Some(s) = preset {
        let _ = writeln!(seq, "{pre}if ({s}) {q} <= {preset_val};");
        pre = "    else ";
    }
    if pre == "    " {
        let _ = writeln!(seq, "    {stmt}\n  end");
    } else {
        let _ = writeln!(seq, "{pre}begin\n    {stmt}\n    end\n  end");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn load(xml: &str) -> Project {
        logisim_circ::load(xml).unwrap().0
    }

    #[test]
    fn half_adder_is_two_assigns() {
        let p = load(include_str!("../../../examples/half_adder.circ"));
        let out = project_to_verilog(&p, p.main);
        assert!(out.warnings.is_empty(), "{:?}", out.warnings);
        assert!(out.code.contains("module half_adder ("));
        assert!(out.code.contains("assign xor1 = a ^ b;"));
        assert!(out.code.contains("assign sum = xor1;"));
    }

    #[test]
    fn counter_has_async_clear_register() {
        let p = load(include_str!("../../../examples/counter4.circ"));
        let out = project_to_verilog(&p, p.main);
        assert!(
            out.code
                .contains("always @(posedge clk or posedge reset) begin"),
            "{}",
            out.code
        );
        assert!(out.code.contains("if (reset) count_reg <= 4'h0;"));
        assert!(out.code.contains("assign msb = count_reg[3];"));
    }

    #[test]
    fn splitters_become_part_selects() {
        let p = load(include_str!(
            "../../../examples/splitter-unconnected-bits.circ"
        ));
        let out = project_to_verilog(&p, p.main);
        assert!(
            out.code.contains("assign y = {x[1], xor1};"),
            "{}",
            out.code
        );
    }
}
