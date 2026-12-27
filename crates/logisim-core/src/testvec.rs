//! Logisim-Evolution test vectors: a text file of input values and expected outputs,
//! checked row by row against a circuit (Logisim's `TestVector` / `TestVectorEvaluator`).
//!
//! ```text
//! # comment
//! a b sel[2] out[4]
//! 0 1 01     0x5
//! 1 1 10     x1x0      # x = don't care bit
//! 0 0 00     <DC>      # whole value don't care
//! ```
//! Columns name pins (or a labelled clock; an unlabelled one is `<clk>`). Input pins
//! are driven, everything else is checked. Values are binary when they have exactly
//! the column's width in digits, else decimal (may be negative); `0x`, `0o`, `0b`
//! prefixes, `_` separators and `x` digits are allowed. `<float>` expects a floating
//! output. Optional `<set>` and `<seq>` columns group rows into sequences: within a set,
//! rows with increasing `seq` run one after another, each one clock tick apart,
//! without resetting the circuit in between.

use crate::component::Kind;
use crate::sim::Simulator;
use crate::value::{mask, Value};
use crate::Project;

#[derive(Clone, Debug, PartialEq)]
pub enum Cell {
    /// Expected or driven value; `z` bits of the value are don't-care bits.
    Val(Value),
    DontCare,
    Float,
}

#[derive(Clone, Debug)]
pub struct Row {
    pub cells: Vec<Cell>,
    pub set: u32,
    pub seq: u32,
    /// Line in the file (1-based), for messages.
    pub line: usize,
}

#[derive(Clone, Debug, Default)]
pub struct TestVector {
    pub names: Vec<String>,
    pub widths: Vec<u8>,
    pub rows: Vec<Row>,
}

/// One mismatch in a row.
#[derive(Clone, Debug)]
pub struct Failure {
    pub column: usize,
    pub expected: String,
    pub got: Value,
}

#[derive(Clone, Debug, Default)]
pub struct Report {
    /// Per row: the mismatches (empty = pass).
    pub rows: Vec<Vec<Failure>>,
    pub passed: usize,
    pub failed: usize,
}

/// Parse a value as Logisim's `Value.fromLogString` does.
pub fn parse_value(width: u8, t: &str) -> Result<Value, String> {
    let s: String = t.chars().filter(|&c| c != '_').collect();
    let radix: u32 = if s.starts_with("0x") {
        16
    } else if s.starts_with("0o") {
        8
    } else if s.starts_with("0b") {
        2
    } else if s.chars().count() == width as usize {
        2
    } else {
        10
    };
    let digits =
        if radix != 10 && (s.starts_with("0x") || s.starts_with("0o") || s.starts_with("0b")) {
            &s[2..]
        } else if radix == 10 && s.starts_with('-') {
            &s[1..]
        } else {
            &s[..]
        };
    if digits.is_empty() {
        return Err(format!("expected digits in \"{t}\""));
    }
    let (mut value, mut unknown) = (0u128, 0u128);
    for c in digits.chars() {
        let d: i32 = if c == 'x' && radix != 10 {
            -1
        } else {
            match c.to_digit(16) {
                Some(d) if d < radix => d as i32,
                _ => return Err(format!("unexpected character '{c}' in \"{t}\"")),
            }
        };
        value *= radix as u128;
        unknown *= radix as u128;
        if d < 0 {
            if radix == 10 {
                unknown += radix as u128 - 1;
            } else {
                unknown |= radix as u128 - 1;
            }
        } else if radix == 10 {
            value += d as u128;
        } else {
            value |= d as u128;
        }
        if value >> 70 != 0 {
            return Err(format!("too many bits in \"{t}\""));
        }
    }
    let w = width as u32;
    let m = mask(width) as u128;
    let v = if radix == 10 {
        let neg = s.starts_with('-');
        let signed = if neg { -(value as i128) } else { value as i128 };
        let (lo, hi) = if w >= 64 {
            (i64::MIN as i128, i64::MAX as i128)
        } else {
            (-(1i128 << (w - 1)), (1i128 << (w - 1)) - 1)
        };
        if signed < lo || signed > hi {
            return Err(format!("too many bits in \"{t}\": expected {w} bits"));
        }
        (signed as u128) & m
    } else {
        if value & !m != 0 {
            return Err(format!("too many bits in \"{t}\": expected {w} bits"));
        }
        value
    };
    let unknown = unknown & m;
    Ok(Value {
        width,
        val: (v as u64) & !(unknown as u64),
        z: unknown as u64,
        x: 0,
    })
}

impl TestVector {
    pub fn parse(text: &str) -> Result<TestVector, String> {
        let mut lines = text.lines().enumerate().filter_map(|(i, l)| {
            let l = l.split('#').next().unwrap_or("");
            let toks: Vec<&str> = l.split_whitespace().collect();
            (!toks.is_empty()).then_some((i + 1, toks))
        });
        let (_, head) = lines.next().ok_or("the test vector file is empty")?;
        let mut tv = TestVector::default();
        let (mut set_col, mut seq_col) = (None, None);
        for (i, t) in head.iter().enumerate() {
            match t.to_ascii_uppercase().as_str() {
                "<SET>" => set_col = Some(i),
                "<SEQ>" => seq_col = Some(i),
                _ => {
                    let (name, w) = match t.find('[') {
                        None => (t.to_string(), 1),
                        Some(s) => {
                            let e = t
                                .find(']')
                                .filter(|&e| e == t.len() - 1 && s > 0 && e > s + 1);
                            let e = e.ok_or_else(|| format!("bad column \"{t}\""))?;
                            let w: u32 = t[s + 1..e].parse().unwrap_or(0);
                            if !(1..=64).contains(&w) {
                                return Err(format!("bad width in \"{t}\""));
                            }
                            (t[..s].to_string(), w as u8)
                        }
                    };
                    tv.names.push(name);
                    tv.widths.push(w);
                }
            }
        }
        for (line, toks) in lines {
            let mut row = Row {
                cells: vec![],
                set: 0,
                seq: 0,
                line,
            };
            for (i, t) in toks.iter().enumerate() {
                if Some(i) == set_col || Some(i) == seq_col {
                    let n: u32 = t
                        .parse()
                        .map_err(|_| format!("line {line}: bad number \"{t}\""))?;
                    if Some(i) == set_col {
                        row.set = n;
                    } else {
                        row.seq = n;
                    }
                    continue;
                }
                let col = row.cells.len();
                if col >= tv.names.len() {
                    return Err(format!("line {line}: too many values"));
                }
                let cell = match t.to_ascii_uppercase().as_str() {
                    "<DC>" => Cell::DontCare,
                    "<FLOAT>" => Cell::Float,
                    _ => Cell::Val(
                        parse_value(tv.widths[col], t).map_err(|e| format!("line {line}: {e}"))?,
                    ),
                };
                row.cells.push(cell);
            }
            if row.cells.len() < tv.names.len() {
                return Err(format!("line {line}: not enough values"));
            }
            tv.rows.push(row);
        }
        // sets in order; sequences increasing within a set
        let (mut last_set, mut last_seq) = (0, 0);
        for r in &tv.rows {
            if r.set < last_set {
                return Err(format!("line {}: <set> numbers out of order", r.line));
            }
            if r.set == last_set && r.set > 0 && r.seq <= last_seq {
                return Err(format!("line {}: <seq> numbers out of order", r.line));
            }
            if (r.set == 0) != (r.seq == 0) {
                return Err(format!(
                    "line {}: <set> and <seq> must both be 0 or both be non-zero",
                    r.line
                ));
            }
            (last_set, last_seq) = (r.set, r.seq);
        }
        Ok(tv)
    }
}

/// How a column connects to the circuit.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Col {
    Input(usize),
    Output(usize),
    Clock(usize),
}

/// Does the computed value match the expected one (Logisim's `Value.compatible`)?
fn compatible(exp: &Value, got: &Value) -> bool {
    let m = mask(exp.width);
    exp.width == got.width
        && (got.x & m) == (exp.x & m)
        && (exp.val & !exp.z & m) == (got.val & !got.z & !exp.z & m)
        && (got.z & !exp.z & m) == 0
}

/// Format a computed value as Logisim reports it: binary, U for floating, E for error.
pub fn show(v: &Value) -> String {
    show_with(v, 'U')
}

/// Format an expected value as the file writes it: binary with x for don't-care bits.
pub fn show_expected(v: &Value) -> String {
    show_with(v, 'x')
}

fn show_with(v: &Value, unknown: char) -> String {
    (0..v.width)
        .rev()
        .map(|i| {
            if (v.x >> i) & 1 == 1 {
                'E'
            } else if (v.z >> i) & 1 == 1 {
                unknown
            } else if (v.val >> i) & 1 == 1 {
                '1'
            } else {
                '0'
            }
        })
        .collect()
}

/// Run `tv` against circuit `root` of `project`.
pub fn run(project: &Project, root: usize, tv: &TestVector) -> Result<Report, String> {
    let circ = &project.circuits[root];
    let mut cols = vec![];
    for (i, name) in tv.names.iter().enumerate() {
        let found = circ
            .components
            .iter()
            .enumerate()
            .find_map(|(ci, k)| match k.kind {
                Kind::Pin if &k.attrs.label == name => Some((ci, k)),
                Kind::Clock
                    if &k.attrs.label == name
                        || (k.attrs.label.is_empty() && name.eq_ignore_ascii_case("<clk>")) =>
                {
                    Some((ci, k))
                }
                _ => None,
            });
        let (ci, k) =
            found.ok_or_else(|| format!("no pin labelled \"{name}\" in {}", circ.name))?;
        let col = match k.kind {
            Kind::Clock => {
                if tv.widths[i] != 1 {
                    return Err(format!("clock column \"{name}\" must be 1 bit wide"));
                }
                Col::Clock(ci)
            }
            _ if k.attrs.width != tv.widths[i] => {
                return Err(format!(
                    "column \"{name}\" is {} bits wide but the pin has {}",
                    tv.widths[i], k.attrs.width
                ))
            }
            _ if k.attrs.output => Col::Output(ci),
            _ => Col::Input(ci),
        };
        cols.push(col);
    }
    let mut sim = Simulator::new(project, root);
    let mut report = Report::default();
    let (mut cur_set, mut cur_seq) = (u32::MAX, 0u32);
    for row in &tv.rows {
        let reset = row.seq == 0 || cur_seq == 0 || row.set != cur_set;
        (cur_set, cur_seq) = (row.set, row.seq);
        if reset {
            sim.reset();
        } else if !sim.oscillating {
            sim.tick();
        }
        if !sim.oscillating {
            let drive: Vec<(usize, Value)> = cols
                .iter()
                .zip(&row.cells)
                .filter_map(|(col, cell)| match (col, cell) {
                    (Col::Input(ci), Cell::Val(v)) => Some((*ci, *v)),
                    _ => None,
                })
                .collect();
            sim.set_pins(&drive);
        }
        let mut fails = vec![];
        for (c, col) in cols.iter().enumerate() {
            let ci = match col {
                Col::Input(_) => continue,
                Col::Output(ci) | Col::Clock(ci) => *ci,
            };
            let got = sim.port_value(ci, 0);
            let expected = match &row.cells[c] {
                Cell::DontCare => continue,
                Cell::Float => {
                    if sim.oscillating || got.z & mask(got.width) != mask(got.width) {
                        fails.push(Failure {
                            column: c,
                            expected: "<float>".into(),
                            got,
                        });
                    }
                    continue;
                }
                Cell::Val(v) => v,
            };
            if sim.oscillating {
                fails.push(Failure {
                    column: c,
                    expected: show_expected(expected),
                    got: Value::error(got.width),
                });
            } else if !compatible(expected, &got) {
                fails.push(Failure {
                    column: c,
                    expected: show_expected(expected),
                    got,
                });
            }
        }
        if fails.is_empty() {
            report.passed += 1;
        } else {
            report.failed += 1;
        }
        report.rows.push(fails);
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_values_like_logisim() {
        assert_eq!(parse_value(4, "0101").unwrap().val, 5);
        assert_eq!(parse_value(4, "0x5").unwrap().val, 5);
        assert_eq!(parse_value(4, "5").unwrap().val, 5);
        assert_eq!(parse_value(4, "-1").unwrap().val, 15);
        assert_eq!(parse_value(8, "0b1010_0101").unwrap().val, 0xa5);
        let v = parse_value(4, "1x0x").unwrap();
        assert_eq!((v.val, v.z), (0b1000, 0b0101));
        assert!(parse_value(4, "16").is_err());
        assert!(parse_value(4, "0x1f").is_err());
        assert!(parse_value(1, "2").is_err());
    }

    #[test]
    fn parses_header_sets_and_specials() {
        let tv = TestVector::parse(
            "# hi\n<set> <seq> a b[3] y\n0 0 1 3 <DC>\n1 1 0 0x2 x\n1 2 1 010 <float>\n",
        )
        .unwrap();
        assert_eq!(tv.names, vec!["a", "b", "y"]);
        assert_eq!(tv.widths, vec![1, 3, 1]);
        assert_eq!(tv.rows.len(), 3);
        assert_eq!((tv.rows[2].set, tv.rows[2].seq), (1, 2));
        assert_eq!(tv.rows[0].cells[2], Cell::DontCare);
        assert_eq!(tv.rows[2].cells[2], Cell::Float);
        assert!(TestVector::parse("a\n0 1\n").is_err());
    }
}
