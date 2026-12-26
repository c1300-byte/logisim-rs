//! Combinational analysis: truth tables, minimal sum-of-products, expression parsing,
//! and building a gate circuit from a table — Logisim's "Combinational Analysis",
//! as a library.

use std::collections::{BTreeSet, HashMap};

use crate::circuit::{Circuit, Project};
use crate::component::{Component, Kind};
use crate::geom::{Dir, Pt};
use crate::sim::Simulator;
use crate::value::{Bit, Value};

/// Maximum number of input bits analysed (2^16 rows).
pub const MAX_INPUT_BITS: usize = 16;

/// A single-bit truth table. Row `r` assigns input bit `i` the value of bit
/// `n-1-i` of `r` (first input is the most significant), as Logisim shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct TruthTable {
    pub inputs: Vec<String>,
    pub outputs: Vec<String>,
    /// `outputs[o][row]`: Zero, One, or X/Z for "don't care / undefined".
    pub cols: Vec<Vec<Bit>>,
}

impl TruthTable {
    pub fn rows(&self) -> usize {
        1usize << self.inputs.len()
    }

    pub fn new(inputs: Vec<String>, outputs: Vec<String>) -> TruthTable {
        let rows = 1usize << inputs.len();
        let cols = vec![vec![Bit::Zero; rows]; outputs.len()];
        TruthTable {
            inputs,
            outputs,
            cols,
        }
    }

    /// Input bit `i` in row `r`.
    pub fn input_bit(&self, r: usize, i: usize) -> bool {
        (r >> (self.inputs.len() - 1 - i)) & 1 == 1
    }
}

fn bit_names(label: &str, width: u8, fallback: &str) -> Vec<String> {
    let base = if label.is_empty() {
        fallback.to_string()
    } else {
        label.to_string()
    };
    if width == 1 {
        vec![base]
    } else {
        (0..width).rev().map(|b| format!("{base}{b}")).collect()
    }
}

/// Truth table of a circuit's input pins → output pins, found by simulation.
/// Multi-bit pins are split into bits (`a3 a2 a1 a0`).
pub fn table_of(project: &Project, root: usize) -> Result<TruthTable, String> {
    let c = &project.circuits[root];
    let ins: Vec<usize> = (0..c.components.len())
        .filter(|&i| c.components[i].kind == Kind::Pin && !c.components[i].attrs.output)
        .collect();
    let outs: Vec<usize> = (0..c.components.len())
        .filter(|&i| c.components[i].kind == Kind::Pin && c.components[i].attrs.output)
        .collect();
    let mut in_names = vec![];
    for (k, &i) in ins.iter().enumerate() {
        in_names.extend(bit_names(
            &c.components[i].attrs.label,
            c.components[i].attrs.width,
            &format!("in{k}"),
        ));
    }
    let mut out_names = vec![];
    for (k, &i) in outs.iter().enumerate() {
        out_names.extend(bit_names(
            &c.components[i].attrs.label,
            c.components[i].attrs.width,
            &format!("out{k}"),
        ));
    }
    if in_names.len() > MAX_INPUT_BITS {
        return Err(format!(
            "{} input bits is too many (limit {MAX_INPUT_BITS})",
            in_names.len()
        ));
    }
    if out_names.is_empty() {
        return Err("the circuit has no output pins".into());
    }
    let mut t = TruthTable::new(in_names, out_names);
    let mut sim = Simulator::new(project, root);
    let total = t.inputs.len();
    for r in 0..t.rows() {
        let mut shift = total;
        for &i in &ins {
            let w = c.components[i].attrs.width;
            shift -= w as usize;
            sim.set_pin(i, Value::from_u64(w, (r >> shift) as u64));
        }
        let mut col = 0;
        for &o in &outs {
            let v = sim.port_value(o, 0);
            for b in (0..v.width).rev() {
                t.cols[col][r] = v.bit(b);
                col += 1;
            }
        }
    }
    Ok(t)
}

// ---------------------------------------------------------------- minimisation

/// A product term: for each input, Some(true) = x, Some(false) = x', None = absent.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Implicant {
    pub value: u32,
    /// Bits that are "don't care" inside this term.
    pub dash: u32,
}

impl Implicant {
    pub fn literal(&self, n: usize, i: usize) -> Option<bool> {
        let bit = 1 << (n - 1 - i);
        if self.dash & bit != 0 {
            None
        } else {
            Some(self.value & bit != 0)
        }
    }
    fn covers(&self, m: u32) -> bool {
        (m & !self.dash) == (self.value & !self.dash)
    }
}

/// Minimal sum-of-products (Quine–McCluskey + greedy cover after essentials).
/// X/Z rows are treated as don't-cares.
pub fn minimize(t: &TruthTable, out: usize) -> Vec<Implicant> {
    let n = t.inputs.len();
    let col = &t.cols[out];
    let ones: Vec<u32> = (0..col.len())
        .filter(|&r| col[r] == Bit::One)
        .map(|r| r as u32)
        .collect();
    let dcs: Vec<u32> = (0..col.len())
        .filter(|&r| !col[r].is_defined())
        .map(|r| r as u32)
        .collect();
    if ones.is_empty() {
        return vec![];
    }
    if ones.len() + dcs.len() == col.len() {
        return vec![Implicant {
            value: 0,
            dash: (1u32 << n) - 1,
        }];
    }
    // Generate prime implicants.
    let mut current: BTreeSet<Implicant> = ones
        .iter()
        .chain(&dcs)
        .map(|&m| Implicant { value: m, dash: 0 })
        .collect();
    let mut primes: BTreeSet<Implicant> = BTreeSet::new();
    while !current.is_empty() {
        let list: Vec<Implicant> = current.iter().cloned().collect();
        let mut used = vec![false; list.len()];
        let mut next = BTreeSet::new();
        let mut by_dash: HashMap<u32, Vec<usize>> = HashMap::new();
        for (i, im) in list.iter().enumerate() {
            by_dash.entry(im.dash).or_default().push(i);
        }
        for idxs in by_dash.values() {
            for (x, &i) in idxs.iter().enumerate() {
                for &j in &idxs[x + 1..] {
                    let diff = list[i].value ^ list[j].value;
                    if diff.count_ones() == 1 {
                        used[i] = true;
                        used[j] = true;
                        next.insert(Implicant {
                            value: list[i].value & !diff,
                            dash: list[i].dash | diff,
                        });
                    }
                }
            }
        }
        for (i, im) in list.into_iter().enumerate() {
            if !used[i] {
                primes.insert(im);
            }
        }
        current = next;
    }
    let primes: Vec<Implicant> = primes.into_iter().collect();
    // Cover the ones: essentials first, then greedily by coverage, then fewest literals.
    let mut uncovered: BTreeSet<u32> = ones.iter().copied().collect();
    let mut chosen: Vec<Implicant> = vec![];
    for &m in &ones {
        let covering: Vec<&Implicant> = primes.iter().filter(|p| p.covers(m)).collect();
        if covering.len() == 1 && !chosen.contains(covering[0]) {
            chosen.push(covering[0].clone());
        }
    }
    uncovered.retain(|&m| !chosen.iter().any(|p| p.covers(m)));
    while !uncovered.is_empty() {
        let best = primes
            .iter()
            .filter(|p| !chosen.contains(p))
            .max_by_key(|p| {
                (
                    uncovered.iter().filter(|&&m| p.covers(m)).count(),
                    p.dash.count_ones(),
                )
            })
            .cloned()
            .unwrap();
        uncovered.retain(|&m| !best.covers(m));
        chosen.push(best);
    }
    chosen.sort_by_key(|p| std::cmp::Reverse(p.value & !p.dash));
    chosen
}

/// Format a sum of products, e.g. `a b' + c`.
pub fn sop_string(inputs: &[String], terms: &[Implicant]) -> String {
    if terms.is_empty() {
        return "0".into();
    }
    let n = inputs.len();
    terms
        .iter()
        .map(|t| {
            let lits: Vec<String> = (0..n)
                .filter_map(|i| {
                    t.literal(n, i).map(|pos| {
                        if pos {
                            inputs[i].clone()
                        } else {
                            format!("{}'", inputs[i])
                        }
                    })
                })
                .collect();
            if lits.is_empty() {
                "1".to_string()
            } else {
                lits.join(" ")
            }
        })
        .collect::<Vec<_>>()
        .join(" + ")
}

// ---------------------------------------------------------------- expressions

#[derive(Clone, Debug, PartialEq)]
pub enum Expr {
    Var(usize),
    Const(bool),
    Not(Box<Expr>),
    And(Box<Expr>, Box<Expr>),
    Or(Box<Expr>, Box<Expr>),
    Xor(Box<Expr>, Box<Expr>),
}

impl Expr {
    pub fn eval(&self, vars: &[bool]) -> bool {
        match self {
            Expr::Var(i) => vars[*i],
            Expr::Const(b) => *b,
            Expr::Not(e) => !e.eval(vars),
            Expr::And(a, b) => a.eval(vars) && b.eval(vars),
            Expr::Or(a, b) => a.eval(vars) || b.eval(vars),
            Expr::Xor(a, b) => a.eval(vars) ^ b.eval(vars),
        }
    }
}

struct Parser<'a> {
    toks: Vec<Tok<'a>>,
    pos: usize,
    vars: &'a mut Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Tok<'a> {
    Id(&'a str),
    Num(bool),
    Op(char),
}

fn tokenize(s: &str) -> Result<Vec<Tok<'_>>, String> {
    let mut out = vec![];
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() {
        let c = b[i] as char;
        if c.is_whitespace() {
            i += 1;
        } else if c.is_ascii_alphabetic() || c == '_' {
            let st = i;
            while i < b.len()
                && ((b[i] as char).is_ascii_alphanumeric()
                    || b[i] == b'_'
                    || b[i] == b'['
                    || b[i] == b']')
            {
                i += 1;
            }
            out.push(Tok::Id(&s[st..i]));
        } else if c == '0' || c == '1' {
            out.push(Tok::Num(c == '1'));
            i += 1;
        } else if "!~'&*|+^()·".contains(c) || s[i..].starts_with('·') {
            let ch = s[i..].chars().next().unwrap();
            out.push(Tok::Op(if ch == '·' { '&' } else { ch }));
            i += ch.len_utf8();
        } else {
            return Err(format!("unexpected character {c:?}"));
        }
    }
    Ok(out)
}

impl<'a> Parser<'a> {
    fn peek(&self) -> Option<Tok<'a>> {
        self.toks.get(self.pos).copied()
    }
    // or := xor ('|' | '+') xor ...
    fn or(&mut self) -> Result<Expr, String> {
        let mut e = self.xor()?;
        while matches!(self.peek(), Some(Tok::Op('|' | '+'))) {
            self.pos += 1;
            e = Expr::Or(Box::new(e), Box::new(self.xor()?));
        }
        Ok(e)
    }
    fn xor(&mut self) -> Result<Expr, String> {
        let mut e = self.and()?;
        while matches!(self.peek(), Some(Tok::Op('^'))) {
            self.pos += 1;
            e = Expr::Xor(Box::new(e), Box::new(self.and()?));
        }
        Ok(e)
    }
    // and := unary (('&' | '*')? unary)*   — juxtaposition also means AND
    fn and(&mut self) -> Result<Expr, String> {
        let mut e = self.unary()?;
        loop {
            match self.peek() {
                Some(Tok::Op('&' | '*')) => {
                    self.pos += 1;
                    e = Expr::And(Box::new(e), Box::new(self.unary()?));
                }
                Some(Tok::Id(_) | Tok::Num(_) | Tok::Op('(' | '!' | '~')) => {
                    e = Expr::And(Box::new(e), Box::new(self.unary()?));
                }
                _ => return Ok(e),
            }
        }
    }
    fn unary(&mut self) -> Result<Expr, String> {
        let mut e = match self.peek() {
            Some(Tok::Op('!' | '~')) => {
                self.pos += 1;
                Expr::Not(Box::new(self.unary()?))
            }
            Some(Tok::Op('(')) => {
                self.pos += 1;
                let e = self.or()?;
                if self.peek() != Some(Tok::Op(')')) {
                    return Err("missing )".into());
                }
                self.pos += 1;
                e
            }
            Some(Tok::Num(b)) => {
                self.pos += 1;
                Expr::Const(b)
            }
            Some(Tok::Id(name)) => {
                self.pos += 1;
                let i = match self.vars.iter().position(|v| v == name) {
                    Some(i) => i,
                    None => {
                        self.vars.push(name.to_string());
                        self.vars.len() - 1
                    }
                };
                Expr::Var(i)
            }
            t => return Err(format!("unexpected {t:?}")),
        };
        while self.peek() == Some(Tok::Op('\'')) {
            self.pos += 1;
            e = Expr::Not(Box::new(e));
        }
        Ok(e)
    }
}

/// Parse a Boolean expression. Variables are added to `vars` in order of appearance.
/// Operators: `!x ~x x'` (not), `& * ·` or juxtaposition (and), `^` (xor), `| +` (or).
pub fn parse_expr(s: &str, vars: &mut Vec<String>) -> Result<Expr, String> {
    let toks = tokenize(s)?;
    let mut p = Parser { toks, pos: 0, vars };
    let e = p.or()?;
    if p.pos != p.toks.len() {
        return Err(format!("unexpected {:?}", p.toks[p.pos]));
    }
    Ok(e)
}

/// Build a truth table from `name = expr` lines (one output per line).
pub fn table_from_exprs(src: &str) -> Result<TruthTable, String> {
    let mut vars = vec![];
    let mut outs = vec![];
    for (n, line) in src.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let (name, rhs) = line
            .split_once('=')
            .ok_or_else(|| format!("line {}: expected `name = expression`", n + 1))?;
        let e = parse_expr(rhs, &mut vars).map_err(|e| format!("line {}: {e}", n + 1))?;
        outs.push((name.trim().to_string(), e));
    }
    if outs.is_empty() {
        return Err("no expressions".into());
    }
    // Output names must not be used as inputs.
    if let Some(v) = vars.iter().find(|v| outs.iter().any(|(o, _)| o == *v)) {
        return Err(format!("{v} is used both as an input and an output"));
    }
    if vars.len() > MAX_INPUT_BITS {
        return Err(format!(
            "{} inputs is too many (limit {MAX_INPUT_BITS})",
            vars.len()
        ));
    }
    let mut t = TruthTable::new(vars.clone(), outs.iter().map(|o| o.0.clone()).collect());
    for r in 0..t.rows() {
        let vals: Vec<bool> = (0..vars.len()).map(|i| t.input_bit(r, i)).collect();
        for (o, (_, e)) in outs.iter().enumerate() {
            t.cols[o][r] = Bit::from_bool(e.eval(&vals));
        }
    }
    Ok(t)
}

// ---------------------------------------------------------------- circuit generation

/// Build a two-level (NOT / AND / OR) circuit implementing a truth table.
pub fn build_circuit(name: &str, t: &TruthTable) -> Circuit {
    let mut c = Circuit::new(name);
    let n = t.inputs.len();
    // Layout: input pins on the left, a true and an inverted rail per input,
    // AND gates in a column, OR gates and output pins on the right.
    let rail_x = |i: usize, inv: bool| 160 + (i as i32) * 40 + if inv { 20 } else { 0 };
    let rails_end = rail_x(n.max(1) - 1, true) + 40;
    let top = 60;
    let terms: Vec<Vec<Implicant>> = (0..t.outputs.len()).map(|o| minimize(t, o)).collect();
    let bottom = top + 60;
    for (i, name) in t.inputs.iter().enumerate() {
        let y = top - 40 * (n as i32 - i as i32);
        let mut p = Component::new(Kind::Pin, Pt::new(40, y));
        p.attrs.label = name.clone();
        c.components.push(p);
        let x = rail_x(i, false);
        c.wires
            .push(crate::geom::Wire::new(Pt::new(40, y), Pt::new(x, y)));
        c.wires
            .push(crate::geom::Wire::new(Pt::new(x, y), Pt::new(x, bottom)));
        // inverted rail: NOT gate facing south hanging off the true rail
        let xi = rail_x(i, true);
        c.wires
            .push(crate::geom::Wire::new(Pt::new(x, y), Pt::new(xi, y)));
        let mut not = Component::new(Kind::Not, Pt::new(xi, y + 30));
        not.attrs.facing = Dir::South;
        not.attrs.size = 20;
        c.components.push(not);
        c.wires
            .push(crate::geom::Wire::new(Pt::new(xi, y), Pt::new(xi, y + 10)));
        c.wires.push(crate::geom::Wire::new(
            Pt::new(xi, y + 30),
            Pt::new(xi, bottom),
        ));
    }
    let and_x = rails_end + 80;
    let max_terms = terms.iter().map(|v| v.len()).max().unwrap_or(1).max(1) as i32;
    let or_x = and_x + 90 + 10 * max_terms;
    let mut y = top + 60 + 10 * n as i32;
    let wire = |c: &mut Circuit, a: Pt, b: Pt| c.wires.push(crate::geom::Wire::new(a, b));
    for (o, oname) in t.outputs.iter().enumerate() {
        let ts = &terms[o];
        let mut and_outs = vec![];
        if ts.is_empty() {
            let mut k = Component::new(Kind::Constant, Pt::new(and_x, y));
            k.attrs.value = 0;
            c.components.push(k);
            and_outs.push(Pt::new(and_x, y));
            y += 40;
        }
        for term in ts {
            let lits: Vec<(usize, bool)> = (0..n)
                .filter_map(|i| term.literal(n, i).map(|p| (i, p)))
                .collect();
            let half = ((lits.len().max(2) as i32 * 10) / 2 / 10 + 1) * 10;
            y += half;
            if lits.is_empty() {
                c.components
                    .push(Component::new(Kind::Constant, Pt::new(and_x, y)));
            } else if lits.len() == 1 {
                let (i, pos) = lits[0];
                wire(&mut c, Pt::new(rail_x(i, !pos), y), Pt::new(and_x, y));
            } else {
                let mut g = Component::new(Kind::And, Pt::new(and_x, y));
                g.attrs.inputs = lits.len() as u8;
                let ports = g.port_locs();
                for (k, &(i, pos)) in lits.iter().enumerate() {
                    wire(&mut c, Pt::new(rail_x(i, !pos), ports[k].y), ports[k]);
                }
                c.components.push(g);
            }
            and_outs.push(Pt::new(and_x, y));
            y += half + 20;
        }
        let out_y;
        if and_outs.len() == 1 {
            out_y = and_outs[0].y;
            wire(&mut c, and_outs[0], Pt::new(or_x, out_y));
        } else {
            // Shift the OR gate until no input row coincides with another term's row,
            // so the channel wires never touch each other's ends.
            let mid = (and_outs[0].y + and_outs.last().unwrap().y) / 20 * 10;
            let mut g = Component::new(Kind::Or, Pt::new(or_x, mid));
            g.attrs.inputs = and_outs.len() as u8;
            let mut shift = 0;
            for attempt in 0..40 {
                let s = if attempt % 2 == 0 {
                    attempt / 2 * 10
                } else {
                    -(attempt / 2 + 1) * 10
                };
                g.loc = Pt::new(or_x, mid + s);
                let ports = g.port_locs();
                let clash = ports.iter().enumerate().any(|(j, p)| {
                    and_outs
                        .iter()
                        .enumerate()
                        .any(|(k, ao)| j != k && p.y == ao.y)
                });
                if !clash {
                    shift = s;
                    break;
                }
            }
            g.loc = Pt::new(or_x, mid + shift);
            let ports = g.port_locs();
            for (k, &ao) in and_outs.iter().enumerate() {
                let p = ports[k];
                let mx = and_x + 20 + 10 * k as i32;
                wire(&mut c, ao, Pt::new(mx, ao.y));
                wire(&mut c, Pt::new(mx, ao.y), Pt::new(mx, p.y));
                wire(&mut c, Pt::new(mx, p.y), p);
            }
            out_y = g.loc.y;
            c.components.push(g);
        }
        let mut p = Component::new(Kind::Pin, Pt::new(or_x + 60, out_y));
        p.attrs.output = true;
        p.attrs.facing = Dir::West;
        p.attrs.label = oname.clone();
        c.components.push(p);
        wire(&mut c, Pt::new(or_x, out_y), Pt::new(or_x + 60, out_y));
        y += 40;
    }
    // extend the rails to the bottom of the term area
    let bottom_now = y;
    for w in c.wires.iter_mut() {
        if w.b.y == bottom && w.a.x == w.b.x {
            w.b.y = bottom_now;
        }
    }
    c.wires.retain(|w| !w.is_empty());
    c.normalize_wires();
    c
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn minimizes_classic_example() {
        // f = a'b'c' + a'b c' + a b' c' + a b c' + a b c = c' + a b
        let t = table_from_exprs("f = a' b' c' + a' b c' + a b' c' + a b c' + a b c").unwrap();
        let m = minimize(&t, 0);
        assert_eq!(sop_string(&t.inputs, &m), "a b + c'");
    }

    #[test]
    fn generated_circuit_matches_table() {
        let t = table_from_exprs("s = a ^ b ^ cin\ncout = a b + a cin + b cin").unwrap();
        let c = build_circuit("adder", &t);
        let p = Project {
            circuits: vec![c],
            main: 0,
            ..Default::default()
        };
        let t2 = table_of(&p, 0).unwrap();
        assert_eq!(t2.inputs, t.inputs);
        assert_eq!(t2.cols, t.cols);
    }
}
