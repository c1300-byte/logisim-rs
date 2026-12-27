//! Headless front end: useful for CI, grading scripts and FPGA flows.
//!
//! ```text
//! logisim-cli info    design.circ
//! logisim-cli table   design.circ [circuit]          # truth table over all input pins
//! logisim-cli run     design.circ [circuit] --ticks N [--set a=1,b=0x3]
//! logisim-cli verilog design.circ [circuit] [-o out.v]
//! logisim-cli bench   design.circ [circuit] [--ticks N]   # default: run until output `halt` = 1
//! logisim-cli analyze design.circ [circuit]          # minimal sum-of-products per output bit
//! logisim-cli synth   exprs.txt -o out.circ          # build a circuit from "y = a b + c'" lines
//! ```

use std::process::ExitCode;
use std::time::Instant;

use logisim_core::{Circuit, Component, Kind, Netlist, Project, Simulator, Value};

fn usage() -> ExitCode {
    eprintln!(
        "usage:\n  logisim-cli info    FILE.circ\n  logisim-cli table   FILE.circ [CIRCUIT]\n  \
         logisim-cli run     FILE.circ [CIRCUIT] --ticks N [--set name=value,...]\n  \
         logisim-cli verilog FILE.circ [CIRCUIT] [-o OUT.v]\n  logisim-cli bench   FILE.circ [CIRCUIT] [--ticks N]   (default: until output `halt` is 1)\n  \
         logisim-cli analyze FILE.circ [CIRCUIT]\n  logisim-cli synth   EXPRS.txt -o OUT.circ\n  \
         logisim-cli test    FILE.circ VECTOR.txt [--circuit CIRCUIT]   (exit code = failed rows)"
    );
    ExitCode::from(2)
}

fn load(path: &str) -> Result<Project, String> {
    let xml = std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?;
    let (p, rep) = logisim_circ::load(&xml).map_err(|e| format!("{path}: {e}"))?;
    for w in rep.warnings {
        eprintln!("warning: {w}");
    }
    Ok(p)
}

fn pick<'a>(p: &'a Project, name: Option<&str>) -> Result<(usize, &'a Circuit), String> {
    match name {
        None => Ok((p.main, &p.circuits[p.main])),
        Some(n) => p
            .circuit_index(n)
            .map(|i| (i, &p.circuits[i]))
            .ok_or_else(|| format!("no circuit named {n}")),
    }
}

fn pin_name(c: &Component, i: usize) -> String {
    if c.attrs.label.is_empty() {
        format!("pin{i}")
    } else {
        c.attrs.label.clone()
    }
}

/// Input and output pins in Logisim's canonical order (top to bottom, then left to right).
fn io(c: &Circuit) -> (Vec<usize>, Vec<usize>) {
    let mut pins: Vec<usize> = (0..c.components.len())
        .filter(|&i| c.components[i].kind == Kind::Pin)
        .collect();
    pins.sort_by_key(|&i| (c.components[i].loc.y, c.components[i].loc.x));
    let ins = pins
        .iter()
        .copied()
        .filter(|&i| !c.components[i].attrs.output)
        .collect();
    let outs = pins
        .iter()
        .copied()
        .filter(|&i| c.components[i].attrs.output)
        .collect();
    (ins, outs)
}

fn fmt(v: Value) -> String {
    v.to_bin_string()
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (Some(cmd), Some(file)) = (args.first(), args.get(1)) else {
        return usage();
    };
    let mut circuit_name: Option<&str> = None;
    let mut ticks = 0u64;
    let mut sets: Vec<(String, u64)> = vec![];
    let mut out_path: Option<&str> = None;
    let mut vector: Option<&str> = None;
    let mut i = 2;
    while i < args.len() {
        match args[i].as_str() {
            "--ticks" => {
                i += 1;
                ticks = args.get(i).and_then(|s| s.parse().ok()).unwrap_or(0);
            }
            "--set" => {
                i += 1;
                for kv in args.get(i).map(String::as_str).unwrap_or("").split(',') {
                    if let Some((k, v)) = kv.split_once('=') {
                        sets.push((k.to_string(), Value::parse_int(v).unwrap_or(0)));
                    }
                }
            }
            "-o" => {
                i += 1;
                out_path = args.get(i).map(String::as_str);
            }
            "--circuit" => {
                i += 1;
                circuit_name = args.get(i).map(String::as_str);
            }
            s if cmd == "test" && vector.is_none() && !s.starts_with('-') => vector = Some(s),
            s if circuit_name.is_none() && !s.starts_with('-') => circuit_name = Some(s),
            _ => return usage(),
        }
        i += 1;
    }
    if cmd == "synth" {
        // logisim-cli synth EXPRESSIONS.txt -o OUT.circ   ("y = a b + c'" per line)
        let src = match std::fs::read_to_string(file) {
            Ok(s) => s,
            Err(e) => {
                eprintln!("error: {file}: {e}");
                return ExitCode::FAILURE;
            }
        };
        let t = match logisim_core::analysis::table_from_exprs(&src) {
            Ok(t) => t,
            Err(e) => {
                eprintln!("error: {e}");
                return ExitCode::FAILURE;
            }
        };
        for o in 0..t.outputs.len() {
            println!(
                "{} = {}",
                t.outputs[o],
                logisim_core::analysis::sop_string(
                    &t.inputs,
                    &logisim_core::analysis::minimize(&t, o)
                )
            );
        }
        if let Some(path) = out_path {
            let c = logisim_core::analysis::build_circuit("main", &t);
            let p = Project {
                circuits: vec![c],
                main: 0,
                ..Default::default()
            };
            if let Err(e) = std::fs::write(path, logisim_circ::save(&p)) {
                eprintln!("error: {path}: {e}");
                return ExitCode::FAILURE;
            }
        }
        return ExitCode::SUCCESS;
    }
    let project = match load(file) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("error: {e}");
            return ExitCode::FAILURE;
        }
    };
    let (root, c) = match pick(&project, circuit_name) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("error: {e}");
            return ExitCode::FAILURE;
        }
    };
    match cmd.as_str() {
        "info" => {
            for (k, circ) in project.circuits.iter().enumerate() {
                let nl = Netlist::build(circ);
                println!(
                    "{}{}: {} components, {} wires, {} nets{}",
                    circ.name,
                    if k == project.main { " (main)" } else { "" },
                    circ.components.len(),
                    circ.wires.len(),
                    nl.num_nets,
                    if nl.conflicts.is_empty() {
                        String::new()
                    } else {
                        format!(", {} width conflicts", nl.conflicts.len())
                    }
                );
            }
        }
        "table" => {
            let mut sim = Simulator::new(&project, root);

            let (ins, outs) = io(c);
            let total: u32 = ins
                .iter()
                .map(|&i| c.components[i].attrs.width as u32)
                .sum();
            if total > 20 {
                eprintln!("error: {total} input bits is too many for a truth table");
                return ExitCode::FAILURE;
            }
            let names: Vec<String> = ins
                .iter()
                .chain(&outs)
                .map(|&i| pin_name(&c.components[i], i))
                .collect();
            println!("{}", names.join("\t"));
            for row in 0..(1u64 << total) {
                let mut shift = total;
                let mut cells = vec![];
                for &i in &ins {
                    let w = c.components[i].attrs.width;
                    shift -= w as u32;
                    let v = Value::from_u64(w, row >> shift);
                    sim.set_pin(i, v);
                    cells.push(fmt(v));
                }
                for &o in &outs {
                    cells.push(fmt(sim.port_value(o, 0)));
                }
                println!("{}", cells.join("\t"));
            }
        }
        "run" | "bench" => {
            let mut sim = Simulator::new(&project, root);
            let nl = Netlist::build(c);
            let (ins, outs) = io(c);
            for (k, v) in &sets {
                match ins.iter().find(|&&i| pin_name(&c.components[i], i) == *k) {
                    Some(&i) => sim.set_pin(i, Value::from_u64(c.components[i].attrs.width, *v)),
                    None => eprintln!("warning: no input pin named {k}"),
                }
            }
            if cmd == "bench" {
                // Without --ticks, run until an output pin labelled `halt` goes high
                // (the same convention as `logisim-evolution -tty`).
                let halt = outs
                    .iter()
                    .copied()
                    .find(|&o| c.components[o].attrs.label == "halt");
                if ticks == 0 && halt.is_none() {
                    eprintln!("error: give --ticks N or add an output pin labelled halt");
                    return ExitCode::FAILURE;
                }
                let t0 = Instant::now();
                let e0 = sim.events;
                if ticks == 0 {
                    let h = halt.unwrap();
                    while sim.port_value(h, 0).to_u64() != Some(1) && !sim.oscillating {
                        sim.tick();
                        ticks += 1;
                    }
                } else {
                    for _ in 0..ticks {
                        sim.tick();
                    }
                }
                let dt = t0.elapsed().as_secs_f64();
                println!(
                    "{ticks} ticks in {:.3}s ({:.0} ticks/s, {:.2}M events/s, {} nets)",
                    dt,
                    ticks as f64 / dt,
                    (sim.events - e0) as f64 / dt / 1e6,
                    nl.num_nets
                );
                return ExitCode::SUCCESS;
            }
            let names: Vec<String> = outs
                .iter()
                .map(|&i| pin_name(&c.components[i], i))
                .collect();
            println!("tick\t{}", names.join("\t"));
            // Without --ticks, run until `halt` = 1 (like `logisim-evolution -tty table`).
            let halt = outs
                .iter()
                .copied()
                .find(|&o| c.components[o].attrs.label == "halt");
            let limit = if ticks == 0 && halt.is_some() {
                1_000_000
            } else {
                ticks
            };
            let mut t = 0u64;
            loop {
                if t > 0 {
                    sim.tick();
                }
                let vals: Vec<String> = outs.iter().map(|&o| fmt(sim.port_value(o, 0))).collect();
                println!(
                    "{t}\t{}{}",
                    vals.join("\t"),
                    if sim.oscillating {
                        "\t(oscillating)"
                    } else {
                        ""
                    }
                );
                if ticks == 0
                    && halt
                        .map(|h| sim.port_value(h, 0).to_u64() == Some(1))
                        .unwrap_or(false)
                {
                    break;
                }
                t += 1;
                if t > limit || sim.oscillating {
                    break;
                }
            }
        }
        "ports" => {
            // Port locations of every component, for checking geometry against Logisim.
            for circ in &project.circuits {
                for k in &circ.components {
                    if matches!(k.kind, Kind::Text) {
                        continue;
                    }
                    let name = match k.kind {
                        Kind::Subcircuit => k.attrs.circuit.clone(),
                        Kind::Foreign => k.attrs.foreign.clone().unwrap_or_default().1,
                        kk => kk.logisim_id().1.to_string(),
                    };
                    let mut line = format!("{} {} {}:", circ.name, name, k.loc);
                    let mut ends: Vec<(logisim_core::Pt, String)> = k
                        .ports()
                        .iter()
                        .map(|p| {
                            let d = match p.dir {
                                logisim_core::PortDir::In => "i",
                                logisim_core::PortDir::Out => "o",
                                logisim_core::PortDir::InOut => "io",
                            };
                            (k.loc.add(p.off), format!("{d}w{}", p.width))
                        })
                        .collect();
                    ends.sort_by_key(|e| (e.0.x, e.0.y));
                    for (pt, d) in ends {
                        line.push_str(&format!(" {pt}{d}"));
                    }
                    println!("{line}");
                }
            }
        }
        "test" => {
            let Some(vpath) = vector else { return usage() };
            let text = match std::fs::read_to_string(vpath) {
                Ok(t) => t,
                Err(e) => {
                    eprintln!("error: {vpath}: {e}");
                    return ExitCode::FAILURE;
                }
            };
            let tv = match logisim_core::testvec::TestVector::parse(&text) {
                Ok(t) => t,
                Err(e) => {
                    eprintln!("error: {vpath}: {e}");
                    return ExitCode::FAILURE;
                }
            };
            let rep = match logisim_core::testvec::run(&project, root, &tv) {
                Ok(r) => r,
                Err(e) => {
                    eprintln!("error: {e}");
                    return ExitCode::FAILURE;
                }
            };
            for (ri, fails) in rep.rows.iter().enumerate() {
                if fails.is_empty() {
                    continue;
                }
                println!("row {} (line {}) failed:", ri + 1, tv.rows[ri].line);
                for f in fails {
                    println!(
                        "  {} = {} (expected {})",
                        tv.names[f.column],
                        logisim_core::testvec::show(&f.got),
                        f.expected
                    );
                }
            }
            println!("passed: {}, failed: {}", rep.passed, rep.failed);
            return ExitCode::from(rep.failed.min(255) as u8);
        }
        "analyze" => match logisim_core::analysis::table_of(&project, root) {
            Ok(t) => {
                for o in 0..t.outputs.len() {
                    let m = logisim_core::analysis::minimize(&t, o);
                    println!(
                        "{} = {}",
                        t.outputs[o],
                        logisim_core::analysis::sop_string(&t.inputs, &m)
                    );
                }
            }
            Err(e) => {
                eprintln!("error: {e}");
                return ExitCode::FAILURE;
            }
        },
        "verilog" => {
            let out = logisim_hdl::project_to_verilog(&project, root);
            for w in &out.warnings {
                eprintln!("warning: {w}");
            }
            match out_path {
                Some(p) => {
                    if let Err(e) = std::fs::write(p, &out.code) {
                        eprintln!("error: {p}: {e}");
                        return ExitCode::FAILURE;
                    }
                }
                None => print!("{}", out.code),
            }
        }
        _ => return usage(),
    }
    ExitCode::SUCCESS
}
