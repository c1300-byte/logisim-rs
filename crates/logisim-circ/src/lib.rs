//! Read and write Logisim-Evolution `.circ` project files.
//!
//! Unsupported components, attributes and elements are preserved so a load/save
//! round trip does not lose work made in Logisim-Evolution.

use std::collections::HashMap;
use std::fmt::Write as _;

use logisim_core::component::{Attrs, Component, Kind, RamBus, SplitAppear};
use logisim_core::geom::Rect;
use logisim_core::geom::{Dir, Pt, Wire};
use logisim_core::mem::MemImage;
use logisim_core::subcirc::{AppearShape, Appearance, CustomAppearance, CustomPort};
use logisim_core::value::Value;
use logisim_core::{Circuit, Project};
use quick_xml::events::Event;
use quick_xml::Reader;

#[derive(Debug)]
pub struct CircError(pub String);
impl std::fmt::Display for CircError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for CircError {}

/// Warnings collected while loading (unsupported components, etc.).
#[derive(Debug, Default)]
pub struct LoadReport {
    pub warnings: Vec<String>,
}

// ----------------------------------------------------------------------- tiny DOM

#[derive(Clone, Debug, Default)]
struct Elem {
    name: String,
    attrs: Vec<(String, String)>,
    children: Vec<Node>,
}

#[derive(Clone, Debug)]
enum Node {
    El(Elem),
    Text(String),
}

impl Elem {
    fn attr(&self, k: &str) -> Option<&str> {
        self.attrs
            .iter()
            .find(|(n, _)| n == k)
            .map(|(_, v)| v.as_str())
    }
    fn elems(&self) -> impl Iterator<Item = &Elem> {
        self.children
            .iter()
            .filter_map(|n| if let Node::El(e) = n { Some(e) } else { None })
    }
    fn to_xml(&self, out: &mut String, indent: usize) {
        let pad = "  ".repeat(indent);
        let _ = write!(out, "{pad}<{}", self.name);
        for (k, v) in &self.attrs {
            let _ = write!(out, " {k}=\"{}\"", esc(v));
        }
        if self.children.is_empty() {
            out.push_str("/>\n");
            return;
        }
        let only_text = self.children.iter().all(|n| matches!(n, Node::Text(_)));
        if only_text {
            out.push('>');
            for n in &self.children {
                if let Node::Text(t) = n {
                    out.push_str(&esc(t));
                }
            }
            let _ = writeln!(out, "</{}>", self.name);
            return;
        }
        out.push_str(">\n");
        for n in &self.children {
            match n {
                Node::El(e) => e.to_xml(out, indent + 1),
                Node::Text(t) => {
                    let _ = writeln!(out, "{pad}  {}", esc(t));
                }
            }
        }
        let _ = writeln!(out, "{pad}</{}>", self.name);
    }
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn parse_dom(xml: &str) -> Result<Elem, CircError> {
    let mut r = Reader::from_str(xml);
    r.config_mut().trim_text(true);
    let mut stack: Vec<Elem> = vec![Elem {
        name: "#root".into(),
        ..Default::default()
    }];
    let start = |e: &quick_xml::events::BytesStart| -> Result<Elem, CircError> {
        let mut el = Elem {
            name: String::from_utf8_lossy(e.name().as_ref()).into_owned(),
            ..Default::default()
        };
        for a in e.attributes() {
            let a = a.map_err(|e| CircError(format!("bad attribute: {e}")))?;
            let k = String::from_utf8_lossy(a.key.as_ref()).into_owned();
            let v = a
                .unescape_value()
                .map_err(|e| CircError(format!("bad attribute value: {e}")))?
                .into_owned();
            el.attrs.push((k, v));
        }
        Ok(el)
    };
    loop {
        match r
            .read_event()
            .map_err(|e| CircError(format!("XML error at {}: {e}", r.buffer_position())))?
        {
            Event::Start(e) => stack.push(start(&e)?),
            Event::Empty(e) => {
                let el = start(&e)?;
                stack.last_mut().unwrap().children.push(Node::El(el));
            }
            Event::End(_) => {
                let el = stack
                    .pop()
                    .ok_or_else(|| CircError("unbalanced XML".into()))?;
                stack
                    .last_mut()
                    .ok_or_else(|| CircError("unbalanced XML".into()))?
                    .children
                    .push(Node::El(el));
            }
            Event::Text(t) => {
                let s = t
                    .unescape()
                    .map_err(|e| CircError(format!("bad text: {e}")))?
                    .into_owned();
                if !s.trim().is_empty() {
                    stack.last_mut().unwrap().children.push(Node::Text(s));
                }
            }
            Event::CData(t) => {
                let s = String::from_utf8_lossy(&t.into_inner()).into_owned();
                stack.last_mut().unwrap().children.push(Node::Text(s));
            }
            Event::Eof => break,
            _ => {}
        }
    }
    let root = stack
        .pop()
        .ok_or_else(|| CircError("empty document".into()))?;
    let project = root.elems().find(|e| e.name == "project").cloned();
    project.ok_or_else(|| CircError("no <project> element".into()))
}

fn parse_pt(s: &str) -> Option<Pt> {
    let s = s.trim().strip_prefix('(')?.strip_suffix(')')?;
    let (x, y) = s.split_once(',')?;
    Some(Pt::new(x.trim().parse().ok()?, y.trim().parse().ok()?))
}

// ----------------------------------------------------------------------- loading

pub fn load(xml: &str) -> Result<(Project, LoadReport), CircError> {
    let root = parse_dom(xml)?;
    let mut report = LoadReport::default();
    let mut proj = Project {
        circuits: vec![],
        main: 0,
        preserved_xml: vec![],
        libs: vec![],
    };
    let mut lib_desc: HashMap<String, String> = HashMap::new();
    let mut main_name = None;
    for e in root.elems() {
        match e.name.as_str() {
            "lib" => {
                let id = e.attr("name").unwrap_or_default().to_string();
                let desc = e.attr("desc").unwrap_or_default().to_string();
                let mut inner = String::new();
                for c in e.elems() {
                    c.to_xml(&mut inner, 2);
                }
                lib_desc.insert(id.clone(), desc.clone());
                proj.libs.push((id, desc, inner));
            }
            "main" => main_name = e.attr("name").map(str::to_string),
            "circuit" => proj.circuits.push(load_circuit(e, &lib_desc, &mut report)),
            _ => {
                let mut s = String::new();
                e.to_xml(&mut s, 1);
                proj.preserved_xml.push(s);
            }
        }
    }
    if proj.circuits.is_empty() {
        proj.circuits.push(Circuit::new("main"));
    }
    proj.refresh_subcircuits();
    for c in &proj.circuits {
        for k in &c.components {
            if k.kind == Kind::Subcircuit && proj.circuit_index(&k.attrs.circuit).is_none() {
                report.warnings.push(format!(
                    "{}: subcircuit \"{}\" at {} refers to a circuit that is not in this file",
                    c.name, k.attrs.circuit, k.loc
                ));
            }
        }
    }
    if let Some(m) = main_name {
        proj.main = proj.circuits.iter().position(|c| c.name == m).unwrap_or(0);
    }
    Ok((proj, report))
}

fn num_attr(e: &Elem, k: &str) -> Option<i32> {
    e.attr(k)
        .and_then(|v| v.trim().parse::<f64>().ok())
        .map(|v| v.round() as i32)
}

/// Parse an `<appear>` element into a custom appearance.
fn parse_appear(e: &Elem) -> CustomAppearance {
    let mut ca = CustomAppearance::default();
    let center = |el: &Elem| -> Option<Pt> {
        if let (Some(x), Some(y), Some(w), Some(h)) = (
            el.attr("x"),
            el.attr("y"),
            el.attr("width"),
            el.attr("height"),
        ) {
            let f = |v: &str| v.trim().parse::<f64>().ok();
            let (x, y, w, h) = (f(x)?, f(y)?, f(w)?, f(h)?);
            Some(Pt::new(
                (x + w / 2.0).round() as i32,
                (y + h / 2.0).round() as i32,
            ))
        } else {
            Some(Pt::new(num_attr(el, "x")?, num_attr(el, "y")?))
        }
    };
    let filled = |el: &Elem| el.attr("fill").map(|f| f != "none").unwrap_or(false);
    for el in e.elems() {
        match el.name.as_str() {
            "circ-anchor" | "circ-origin" => {
                if let Some(p) = center(el) {
                    let snapped = Pt::new((p.x / 5) * 5, (p.y / 5) * 5);
                    ca.anchor = Some((
                        snapped,
                        el.attr("facing").and_then(Dir::parse).unwrap_or(Dir::East),
                    ));
                }
            }
            "circ-port" => {
                let Some(loc) = center(el) else { continue };
                let loc = Pt::new((loc.x / 5) * 5, (loc.y / 5) * 5);
                let Some(pin) = el.attr("pin").and_then(|p| {
                    let (x, y) = p.split_once(',')?;
                    Some(Pt::new(x.trim().parse().ok()?, y.trim().parse().ok()?))
                }) else {
                    continue;
                };
                let input = match el.attr("dir") {
                    Some(d) => d == "in",
                    // backward compatibility: inputs were drawn as squares of width 8
                    None => el
                        .attr("width")
                        .and_then(|w| w.parse::<f64>().ok())
                        .map(|w| (w / 2.0).round() as i32 == 4)
                        .unwrap_or(true),
                };
                ca.ports.push(CustomPort { loc, pin, input });
            }
            "rect" => {
                if let (Some(x), Some(y), Some(w), Some(h)) = (
                    num_attr(el, "x"),
                    num_attr(el, "y"),
                    num_attr(el, "width"),
                    num_attr(el, "height"),
                ) {
                    ca.shapes.push(AppearShape::Rect {
                        r: Rect::new(x, y, w, h),
                        filled: filled(el),
                    });
                }
            }
            "ellipse" => {
                if let (Some(cx), Some(cy), Some(rx), Some(ry)) = (
                    num_attr(el, "cx"),
                    num_attr(el, "cy"),
                    num_attr(el, "rx"),
                    num_attr(el, "ry"),
                ) {
                    ca.shapes.push(AppearShape::Ellipse {
                        r: Rect::new(cx - rx, cy - ry, 2 * rx, 2 * ry),
                        filled: filled(el),
                    });
                }
            }
            "line" => {
                if let (Some(x1), Some(y1), Some(x2), Some(y2)) = (
                    num_attr(el, "x1"),
                    num_attr(el, "y1"),
                    num_attr(el, "x2"),
                    num_attr(el, "y2"),
                ) {
                    ca.shapes.push(AppearShape::Poly {
                        pts: vec![Pt::new(x1, y1), Pt::new(x2, y2)],
                        closed: false,
                    });
                }
            }
            "polyline" | "polygon" => {
                let pts: Vec<Pt> = el
                    .attr("points")
                    .unwrap_or("")
                    .split_whitespace()
                    .filter_map(|xy| {
                        let (x, y) = xy.split_once(',')?;
                        Some(Pt::new(
                            x.parse::<f64>().ok()?.round() as i32,
                            y.parse::<f64>().ok()?.round() as i32,
                        ))
                    })
                    .collect();
                if pts.len() >= 2 {
                    ca.shapes.push(AppearShape::Poly {
                        pts,
                        closed: el.name == "polygon",
                    });
                }
            }
            "text" => {
                if let (Some(x), Some(y)) = (num_attr(el, "x"), num_attr(el, "y")) {
                    ca.shapes.push(AppearShape::Text {
                        at: Pt::new(x, y),
                        text: text_of(el),
                    });
                }
            }
            _ => {}
        }
    }
    ca
}

fn load_circuit(e: &Elem, libs: &HashMap<String, String>, report: &mut LoadReport) -> Circuit {
    let mut c = Circuit::new(e.attr("name").unwrap_or("main"));
    // Files without an explicit appearance come from classic Logisim.
    c.appearance = Appearance::Classic;
    for ch in e.elems() {
        match ch.name.as_str() {
            "wire" => {
                if let (Some(a), Some(b)) = (
                    ch.attr("from").and_then(parse_pt),
                    ch.attr("to").and_then(parse_pt),
                ) {
                    if a != b && (a.x == b.x || a.y == b.y) {
                        c.wires.push(Wire::new(a, b));
                    }
                }
            }
            "a" => {
                let (Some(k), v) = (
                    ch.attr("name"),
                    ch.attr("val")
                        .map(str::to_string)
                        .unwrap_or_else(|| text_of(ch)),
                ) else {
                    continue;
                };
                match k {
                    "appearance" => c.appearance = Appearance::parse(&v),
                    "circuitnamedboxfixedsize" => c.fixed_box = v == "true",
                    "circuit" => {}
                    _ => c.circuit_attrs.push((k.to_string(), v)),
                }
            }
            "appear" => {
                c.custom = Some(parse_appear(ch));
                let mut s = String::new();
                ch.to_xml(&mut s, 2);
                c.appear_xml = Some(s);
            }
            "comp" => {
                let Some(loc) = ch.attr("loc").and_then(parse_pt) else {
                    continue;
                };
                let name = ch.attr("name").unwrap_or_default();
                let lib = ch
                    .attr("lib")
                    .map(|id| libs.get(id).cloned().unwrap_or_else(|| id.to_string()));
                let raw: Vec<(String, String)> = ch
                    .elems()
                    .filter(|a| a.name == "a")
                    .filter_map(|a| {
                        Some((
                            a.attr("name")?.to_string(),
                            a.attr("val")
                                .map(str::to_string)
                                .unwrap_or_else(|| text_of(a)),
                        ))
                    })
                    .collect();
                let parsed = match &lib {
                    None => Ok(subcircuit_from_attrs(name, loc, &raw)),
                    Some(l) => match Kind::from_logisim(l, name) {
                        Some(k) => component_from_attrs(k, loc, &raw),
                        None => Err("is not supported yet".to_string()),
                    },
                };
                let comp = match parsed {
                    Ok(comp) => comp,
                    Err(why) => {
                        let what = format!("{name} ({})", lib.clone().unwrap_or_default());
                        report.warnings.push(format!(
                            "{}: {what} at {loc} {why}; it is kept but not simulated",
                            c.name
                        ));
                        let mut a = Attrs::default();
                        a.foreign = Some((lib.unwrap_or_default(), name.to_string()));
                        a.extra = raw;
                        a.label = a
                            .extra
                            .iter()
                            .find(|(k, _)| k == "label")
                            .map(|(_, v)| v.clone())
                            .unwrap_or_default();
                        Component {
                            kind: Kind::Foreign,
                            loc,
                            attrs: a,
                        }
                    }
                };
                c.components.push(comp);
            }
            _ => {
                let mut s = String::new();
                ch.to_xml(&mut s, 2);
                c.preserved_xml.push(s);
            }
        }
    }
    c
}

fn subcircuit_from_attrs(name: &str, loc: Pt, raw: &[(String, String)]) -> Component {
    let mut a = Kind::Subcircuit.default_attrs();
    a.circuit = name.to_string();
    for (k, v) in raw {
        match k.as_str() {
            "facing" => {
                if let Some(d) = Dir::parse(v) {
                    a.facing = d;
                }
            }
            "label" => a.label = v.clone(),
            _ => a.extra.push((k.clone(), v.clone())),
        }
    }
    Component {
        kind: Kind::Subcircuit,
        loc,
        attrs: a,
    }
}

fn text_of(e: &Elem) -> String {
    e.children
        .iter()
        .filter_map(|n| {
            if let Node::Text(t) = n {
                Some(t.as_str())
            } else {
                None
            }
        })
        .collect()
}

fn component_from_attrs(
    kind: Kind,
    loc: Pt,
    raw: &[(String, String)],
) -> Result<Component, String> {
    let mut a = kind.default_attrs();
    // Components without an explicit appearance come from classic Logisim.
    if kind.has_appearance() {
        a.classic = true;
    }
    let mut contents: Option<String> = None;
    let get = |k: &str| raw.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str());
    let num = |k: &str| get(k).and_then(|v| v.trim().parse::<i64>().ok());
    // Splitter geometry must be known before its bit map is applied.
    if kind == Kind::Splitter {
        if let Some(f) = num("fanout") {
            a.fanout = f.clamp(1, 64) as u8;
        }
        if let Some(w) = num("incoming") {
            a.width = w.clamp(1, 64) as u8;
        }
        a.bit_end = Attrs::default_bit_end(a.fanout, a.width);
        // Logisim's reader gives bit0/bit1 the defaults of a *fresh* 2-bit splitter
        // (end 1 and end 2) when they are absent, regardless of the recomputed spread.
        for (i, dflt) in [(0usize, 1u8), (1, 2)] {
            if i < a.bit_end.len() && get(&format!("bit{i}")).is_none() && dflt <= a.fanout {
                a.bit_end[i] = dflt;
            }
        }
    }
    for (k, v) in raw {
        let v = v.as_str();
        let n = || v.trim().parse::<i64>().ok();
        let handled = match k.as_str() {
            "facing" if kind.has_facing() => Dir::parse(v).map(|d| a.facing = d).is_some(),
            "width" if kind != Kind::Splitter => {
                n().map(|w| a.width = w.clamp(1, 64) as u8).is_some()
            }
            "label" => {
                a.label = v.to_string();
                true
            }
            "inputs" if kind.is_gate() => n().map(|x| a.inputs = x.clamp(2, 64) as u8).is_some(),
            "size"
                if kind.is_gate()
                    || matches!(kind, Kind::Not | Kind::Mux | Kind::ControlledInverter) =>
            {
                n().map(|x| a.size = x as u8).is_some()
            }
            "xor" => {
                a.xor_odd = v == "odd";
                true
            }
            k if k.starts_with("negate") && kind.is_gate() => match k[6..].parse::<u32>() {
                Ok(i) if i < 64 => {
                    if v == "true" {
                        a.negate |= 1 << i;
                    }
                    true
                }
                _ => false,
            },
            "type" if kind == Kind::Pin => {
                a.output = v == "output";
                true
            }
            "output" if kind == Kind::Pin => {
                a.output = v == "true";
                true
            }
            "value" if kind == Kind::Constant => Value::parse_int(v).map(|x| a.value = x).is_some(),
            "highDuration" => n().map(|x| a.high = x.max(1) as u32).is_some(),
            "lowDuration" => n().map(|x| a.low = x.max(1) as u32).is_some(),
            "phaseOffset" => n().map(|x| a.phase = x.max(0) as u32).is_some(),
            "fanout" | "incoming" if kind == Kind::Splitter => true,
            "appear" if kind == Kind::Splitter => {
                a.appear = match v {
                    "right" => SplitAppear::Right,
                    "center" => SplitAppear::Center,
                    "legacy" => SplitAppear::Legacy,
                    _ => SplitAppear::Left,
                };
                true
            }
            "spacing" if kind == Kind::Splitter => {
                n().map(|x| a.spacing = x.clamp(1, 9) as u8).is_some()
            }
            k if k.starts_with("bit") && kind == Kind::Splitter => match k[3..].parse::<usize>() {
                Ok(i) if i < a.bit_end.len() => {
                    a.bit_end[i] = if v == "none" {
                        0
                    } else {
                        v.parse::<u8>().map(|e| e + 1).unwrap_or(0).min(a.fanout)
                    };
                    true
                }
                _ => false,
            },
            "select" if is_plexer(kind) => n().map(|x| a.select = x.clamp(1, 5) as u8).is_some(),
            "selloc" if is_plexer(kind) || kind == Kind::LedMatrix => {
                a.select_bl = v != "tr";
                true
            }
            "enable" if is_plexer(kind) => {
                a.enable = v == "true";
                true
            }
            "tristate" if is_plexer(kind) => {
                a.tristate = v == "true";
                true
            }
            "disabled" if is_plexer(kind) => {
                a.disabled_floating = v == "Z";
                true
            }
            "group" if kind == Kind::BitSelector => {
                n().map(|x| a.group = x.clamp(1, 64) as u8).is_some()
            }
            "appearance" if kind.has_appearance() => {
                a.classic = v == "classic";
                true
            }
            "trigger" if kind.has_appearance() || matches!(kind, Kind::Keyboard | Kind::Tty) => {
                (a.falling, a.level) = match v {
                    "falling" => (true, false),
                    "high" => (false, true),
                    "low" => (true, true),
                    _ => (false, false),
                };
                true
            }
            "mode" if matches!(kind, Kind::Comparator | Kind::Divider | Kind::Multiplier) => {
                a.mode = match v {
                    "unsigned" => 1,
                    "signedUnsigned" => 2,
                    _ => 0,
                };
                true
            }
            "shift" if kind == Kind::Shifter => {
                a.shift = match v {
                    "lr" => 1,
                    "ar" => 2,
                    "rl" => 3,
                    "rr" => 4,
                    _ => 0,
                };
                true
            }
            "in_width" if kind == Kind::BitExtender => {
                n().map(|x| a.in_width = x.clamp(1, 64) as u8).is_some()
            }
            "out_width" if kind == Kind::BitExtender => {
                n().map(|x| a.width = x.clamp(1, 64) as u8).is_some()
            }
            "type" if kind == Kind::BitExtender => {
                a.ext = match v {
                    "zero" => 0,
                    "one" => 1,
                    "input" => 3,
                    _ => 2,
                };
                true
            }
            "control" if matches!(kind, Kind::ControlledBuffer | Kind::ControlledInverter) => {
                a.control_left = v == "left";
                true
            }
            "max" if kind == Kind::Counter => Value::parse_int(v).map(|x| a.max = x).is_some(),
            "ongoal" if kind == Kind::Counter => {
                a.on_goal = match v {
                    "stay" => 1,
                    "continue" => 2,
                    "load" => 3,
                    _ => 0,
                };
                true
            }
            "addrWidth" if matches!(kind, Kind::Rom | Kind::Ram) => {
                n().map(|x| a.addr_width = x.clamp(1, 24) as u8).is_some()
            }
            "dataWidth" if matches!(kind, Kind::Rom | Kind::Ram) => {
                n().map(|x| a.width = x.clamp(1, 64) as u8).is_some()
            }
            "contents" if matches!(kind, Kind::Rom | Kind::Ram) => {
                contents = Some(v.to_string());
                true
            }
            "databus" if kind == Kind::Ram => {
                a.bus = match v {
                    "bidir" => RamBus::Bidir,
                    "bibusControlled" => RamBus::SeparateControlled,
                    _ => RamBus::Separate,
                };
                true
            }
            "asyncread" if kind == Kind::Ram => {
                a.async_read = v == "true";
                true
            }
            "readbehav" if kind == Kind::Ram => {
                a.read_after_write = v != "war";
                true
            }
            "clearpin" if kind == Kind::Ram => {
                a.clear_pin = v == "true";
                true
            }
            "enables" if kind == Kind::Ram => {
                a.line_enables = v == "line";
                true
            }
            "line" if matches!(kind, Kind::Rom | Kind::Ram) => {
                a.line = match v {
                    "dual" => 2,
                    "quad" => 4,
                    "octo" => 8,
                    _ => 1,
                };
                true
            }
            "misaligned" if matches!(kind, Kind::Rom | Kind::Ram) => {
                a.misaligned = v == "true";
                true
            }
            "byteenables" if kind == Kind::Ram => {
                a.byte_enables = v == "byteEnables";
                true
            }
            "length" if kind == Kind::ShiftRegister => {
                n().map(|x| a.length = x.clamp(1, 64) as u8).is_some()
            }
            "parallel" if kind == Kind::ShiftRegister => {
                a.parallel = v == "true";
                true
            }
            "seed" if kind == Kind::Random => n().map(|x| a.seed = x).is_some(),
            "buflen" if kind == Kind::Keyboard => {
                n().map(|x| a.buflen = x.clamp(1, 256) as u16).is_some()
            }
            "rows" if kind == Kind::Tty => n().map(|x| a.rows = x.clamp(1, 48) as u8).is_some(),
            "cols" if kind == Kind::Tty => n().map(|x| a.cols = x.clamp(1, 120) as u8).is_some(),
            "matrixrows" if kind == Kind::LedMatrix => {
                n().map(|x| a.rows = x.clamp(1, 64) as u8).is_some()
            }
            "matrixcols" if kind == Kind::LedMatrix => {
                n().map(|x| a.cols = x.clamp(1, 64) as u8).is_some()
            }
            "inputtype" if kind == Kind::LedMatrix => {
                a.matrix_input = match v {
                    "row" => 1,
                    "select" => 2,
                    _ => 0,
                };
                true
            }
            "dotshape" if kind == Kind::LedMatrix => {
                a.dot_shape = match v {
                    "circle" => 0,
                    "clusterSegment" => 2,
                    _ => 1,
                };
                true
            }
            "persist" if kind == Kind::LedMatrix => n()
                .map(|x| a.persist = x.clamp(0, u32::MAX as i64) as u32)
                .is_some(),
            "number" if kind == Kind::DipSwitch => {
                n().map(|x| a.count = x.clamp(1, 32) as u8).is_some()
            }
            "decimalPoint" if matches!(kind, Kind::SevenSegment | Kind::HexDigit) => {
                a.dp = v == "true";
                true
            }
            "inputmode" if kind == Kind::SevenSegment => {
                a.bus_input = v == "bus";
                true
            }
            "busside" if kind == Kind::SevenSegment => {
                Dir::parse(v).map(|d| a.facing = d).is_some()
            }
            "press" if kind == Kind::Button => {
                a.active_low = v == "passive";
                true
            }
            "text" if kind == Kind::Text => {
                a.text = v.to_string();
                true
            }
            _ => false,
        };
        if !handled {
            a.extra.push((k.clone(), v.to_string()));
        }
    }
    if let Some(cs) = contents {
        // the header's sizes may lag the attributes; data width from the attribute wins
        let body = cs.split_once('\n').map(|x| x.1).unwrap_or("");
        a.contents = std::sync::Arc::new(
            MemImage::parse_raw(body, a.width)
                .map_err(|e| format!("has unreadable contents ({e})"))?,
        );
    }
    let mut c = Component {
        kind,
        loc,
        attrs: a,
    };
    c.normalize();
    Ok(c)
}

/// Kinds added after the first release: we write all their attributes explicitly.
fn is_new_kind(k: Kind) -> bool {
    !matches!(
        k,
        Kind::And
            | Kind::Or
            | Kind::Nand
            | Kind::Nor
            | Kind::Xor
            | Kind::Xnor
            | Kind::Not
            | Kind::Buffer
            | Kind::Pin
            | Kind::Constant
            | Kind::Clock
            | Kind::Splitter
            | Kind::Tunnel
            | Kind::Probe
            | Kind::Ground
            | Kind::Power
            | Kind::Mux
            | Kind::Adder
            | Kind::DFlipFlop
            | Kind::Register
            | Kind::Led
            | Kind::Text
            | Kind::Foreign
            | Kind::Subcircuit
    )
}

fn line_name(n: u8) -> &'static str {
    match n {
        2 => "dual",
        4 => "quad",
        8 => "octo",
        _ => "single",
    }
}

fn is_plexer(k: Kind) -> bool {
    matches!(
        k,
        Kind::Mux | Kind::Demux | Kind::Decoder | Kind::PriorityEncoder | Kind::BitSelector
    )
}

// ----------------------------------------------------------------------- saving

fn component_attrs(c: &Component) -> Vec<(String, String)> {
    let a = &c.attrs;
    let d = c.kind.default_attrs();
    let mut v: Vec<(String, String)> = Vec::new();
    let mut put = |k: &str, val: String| v.push((k.to_string(), val));
    let k = c.kind;
    if k == Kind::Foreign {
        return a.extra.clone();
    }
    if k.has_facing() && a.facing != d.facing {
        put("facing", a.facing.name().into());
    }
    match k {
        Kind::Splitter => {
            put("fanout", a.fanout.to_string());
            put("incoming", a.width.to_string());
            if a.appear != SplitAppear::Left {
                put(
                    "appear",
                    match a.appear {
                        SplitAppear::Right => "right",
                        SplitAppear::Center => "center",
                        SplitAppear::Legacy => "legacy",
                        SplitAppear::Left => "left",
                    }
                    .into(),
                );
            }
            if a.spacing != 1 {
                put("spacing", a.spacing.to_string());
            }
            // Always write every bit: Logisim's defaults for missing bits depend on load order.
            for (i, &e) in a.bit_end.iter().enumerate() {
                put(
                    &format!("bit{i}"),
                    if e == 0 {
                        "none".into()
                    } else {
                        (e - 1).to_string()
                    },
                );
            }
        }
        Kind::BitExtender | Kind::Rom | Kind::Ram => {}
        _ if k.has_width() && (a.width != d.width || is_new_kind(k)) => {
            put("width", a.width.to_string())
        }
        _ => {}
    }
    if k.is_gate() {
        if a.inputs != d.inputs {
            put("inputs", a.inputs.to_string());
        }
        if a.size != d.size {
            put("size", a.size.to_string());
        }
        for i in 0..a.inputs {
            if (a.negate >> i) & 1 == 1 {
                put(&format!("negate{i}"), "true".into());
            }
        }
        if matches!(k, Kind::Xor | Kind::Xnor) && a.xor_odd {
            put("xor", "odd".into());
        }
    }
    match k {
        Kind::Not | Kind::Mux if a.size != d.size => put("size", a.size.to_string()),
        _ => {}
    }
    match k {
        Kind::Pin if a.output => put("type", "output".into()),
        Kind::Constant if a.value != d.value => put(
            "value",
            format!("{:#x}", a.value & logisim_core::value::mask(a.width)),
        ),
        Kind::Clock => {
            if a.high != 1 {
                put("highDuration", a.high.to_string());
            }
            if a.low != 1 {
                put("lowDuration", a.low.to_string());
            }
            if a.phase != 0 {
                put("phaseOffset", a.phase.to_string());
            }
        }
        Kind::Mux | Kind::Demux | Kind::Decoder | Kind::PriorityEncoder | Kind::BitSelector => {
            if k != Kind::BitSelector && (a.select != d.select || k != Kind::Mux) {
                put("select", a.select.to_string());
            }
            if k != Kind::PriorityEncoder && !a.select_bl {
                put("selloc", "tr".into());
            }
            if (a.enable || is_new_kind(k))
                && !matches!(k, Kind::PriorityEncoder | Kind::BitSelector)
            {
                put("enable", a.enable.to_string());
            }
            if matches!(k, Kind::Demux | Kind::Decoder) {
                put("tristate", a.tristate.to_string());
            }
            if k != Kind::BitSelector && (a.disabled_floating || k != Kind::Mux) {
                put(
                    "disabled",
                    if a.disabled_floating { "Z" } else { "0" }.into(),
                );
            }
            if k == Kind::BitSelector {
                put("group", a.group.to_string());
            }
        }
        k if k.has_appearance() => {
            put(
                "appearance",
                if a.classic {
                    "classic"
                } else {
                    "logisim_evolution"
                }
                .into(),
            );
            let trig = match (a.falling, a.level) {
                (false, false) => "rising",
                (true, false) => "falling",
                (false, true) => "high",
                (true, true) => "low",
            };
            if k != Kind::Rom && (trig != "rising" || is_new_kind(k)) {
                put("trigger", trig.into());
            }
            match k {
                Kind::ShiftRegister => {
                    put("length", a.length.to_string());
                    put("parallel", a.parallel.to_string());
                }
                Kind::Random => put("seed", a.seed.to_string()),
                Kind::Counter => {
                    put(
                        "max",
                        format!("{:#x}", a.max & logisim_core::value::mask(a.width)),
                    );
                    put(
                        "ongoal",
                        ["wrap", "stay", "continue", "load"][a.on_goal.min(3) as usize].into(),
                    );
                }
                Kind::Rom | Kind::Ram => {
                    put("addrWidth", a.addr_width.to_string());
                    put("dataWidth", a.width.to_string());
                    if k == Kind::Ram {
                        put(
                            "databus",
                            match a.bus {
                                RamBus::Separate => "bibus",
                                RamBus::Bidir => "bidir",
                                RamBus::SeparateControlled => "bibusControlled",
                            }
                            .into(),
                        );
                        put(
                            "enables",
                            if a.line_enables { "line" } else { "byte" }.into(),
                        );
                        put("clearpin", a.clear_pin.to_string());
                        if a.line_enables {
                            put("line", line_name(a.line).into());
                            put("misaligned", a.misaligned.to_string());
                        } else if a.width >= 9 && !a.level {
                            put(
                                "byteenables",
                                if a.byte_enables {
                                    "byteEnables"
                                } else {
                                    "NobyteEnables"
                                }
                                .into(),
                            );
                        }
                        if !a.level && !a.line_enables {
                            put("asyncread", a.async_read.to_string());
                            if !a.async_read {
                                put(
                                    "readbehav",
                                    if a.read_after_write { "raw" } else { "war" }.into(),
                                );
                            }
                        }
                    }
                    if k == Kind::Rom {
                        put("line", line_name(a.line).into());
                        put("misaligned", a.misaligned.to_string());
                    }
                    if k == Kind::Rom || !a.contents.is_empty() {
                        put("contents", a.contents.to_attr(a.addr_width, a.width));
                    }
                }
                _ => {}
            }
        }
        Kind::Comparator | Kind::Divider | Kind::Multiplier => {
            put(
                "mode",
                match a.mode {
                    1 => "unsigned",
                    2 => "signedUnsigned",
                    _ => "twosComplement",
                }
                .into(),
            );
        }
        Kind::Shifter => put(
            "shift",
            ["ll", "lr", "ar", "rl", "rr"][a.shift.min(4) as usize].into(),
        ),
        Kind::BitExtender => {
            put("in_width", a.in_width.to_string());
            put("out_width", a.width.to_string());
            put(
                "type",
                ["zero", "one", "sign", "input"][a.ext.min(3) as usize].into(),
            );
        }
        Kind::ControlledBuffer | Kind::ControlledInverter => {
            put(
                "control",
                if a.control_left { "left" } else { "right" }.into(),
            );
            if k == Kind::ControlledInverter {
                put("size", a.size.to_string());
            }
        }
        Kind::DipSwitch => put("number", a.count.to_string()),
        Kind::SevenSegment => {
            put("decimalPoint", a.dp.to_string());
            put(
                "inputmode",
                if a.bus_input { "bus" } else { "separate" }.into(),
            );
            put("busside", a.facing.name().into());
        }
        Kind::HexDigit => put("decimalPoint", a.dp.to_string()),
        Kind::Keyboard => {
            put("buflen", a.buflen.to_string());
            put(
                "trigger",
                if a.falling { "falling" } else { "rising" }.into(),
            );
        }
        Kind::Tty => {
            put("rows", a.rows.to_string());
            put("cols", a.cols.to_string());
            put(
                "trigger",
                if a.falling { "falling" } else { "rising" }.into(),
            );
        }
        Kind::LedMatrix => {
            put(
                "inputtype",
                ["column", "row", "select"][a.matrix_input.min(2) as usize].into(),
            );
            put("matrixcols", a.cols.to_string());
            put("matrixrows", a.rows.to_string());
            put("selloc", if a.select_bl { "bl" } else { "tr" }.into());
            put("persist", a.persist.to_string());
            put(
                "dotshape",
                ["circle", "square", "clusterSegment"][a.dot_shape.min(2) as usize].into(),
            );
        }
        Kind::Button if a.active_low => put("press", "passive".into()),
        Kind::Text => put("text", a.text.clone()),
        _ => {}
    }
    if !a.label.is_empty() {
        put("label", a.label.clone());
    }
    for (k2, val) in &a.extra {
        if !v.iter().any(|(n, _)| n == k2) {
            v.push((k2.clone(), val.clone()));
        }
    }
    v
}

pub fn save(p: &Project) -> String {
    let mut out = String::new();
    out.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"no\"?>\n");
    out.push_str("<project source=\"4.0.0\" version=\"1.0\">\n");
    out.push_str("  This file is intended to be loaded by Logisim-evolution v4.0.0(https://github.com/logisim-evolution/).\n\n");

    // Library table: keep the file's ids, add any library we now need.
    let mut libs = p.libs.clone();
    let mut need: Vec<&str> = vec![
        "#Wiring",
        "#Gates",
        "#Plexers",
        "#Arithmetic",
        "#Memory",
        "#I/O",
        "#Base",
    ];
    for c in &p.circuits {
        for comp in &c.components {
            if let Some((l, _)) = &comp.attrs.foreign {
                if !l.is_empty() && !need.contains(&l.as_str()) {
                    need.push(l);
                }
            }
        }
    }
    for d in need {
        if !libs.iter().any(|(_, desc, _)| desc == d) {
            let mut id = libs.len();
            while libs.iter().any(|(i, _, _)| *i == id.to_string()) {
                id += 1;
            }
            libs.push((id.to_string(), d.to_string(), String::new()));
        }
    }
    let lib_id: HashMap<&str, &str> = libs
        .iter()
        .map(|(i, d, _)| (d.as_str(), i.as_str()))
        .collect();
    for (id, desc, inner) in &libs {
        if inner.is_empty() {
            let _ = writeln!(out, "  <lib desc=\"{}\" name=\"{}\"/>", esc(desc), esc(id));
        } else {
            let _ = writeln!(
                out,
                "  <lib desc=\"{}\" name=\"{}\">\n{inner}  </lib>",
                esc(desc),
                esc(id)
            );
        }
    }
    let main = p
        .circuits
        .get(p.main)
        .map(|c| c.name.as_str())
        .unwrap_or("main");
    let _ = writeln!(out, "  <main name=\"{}\"/>", esc(main));
    for x in &p.preserved_xml {
        out.push_str(x);
    }
    for c in &p.circuits {
        let _ = writeln!(out, "  <circuit name=\"{}\">", esc(&c.name));
        let _ = writeln!(
            out,
            "    <a name=\"appearance\" val=\"{}\"/>",
            c.appearance.attr_value()
        );
        let _ = writeln!(out, "    <a name=\"circuit\" val=\"{}\"/>", esc(&c.name));
        let _ = writeln!(
            out,
            "    <a name=\"circuitnamedboxfixedsize\" val=\"{}\"/>",
            c.fixed_box
        );
        for (k, v) in &c.circuit_attrs {
            let _ = writeln!(out, "    <a name=\"{}\" val=\"{}\"/>", esc(k), esc(v));
        }
        if c.appearance == Appearance::Custom {
            if let Some(x) = &c.appear_xml {
                out.push_str(x);
            }
        }
        for x in &c.preserved_xml {
            out.push_str(x);
        }
        for comp in &c.components {
            let (lib, name) = match (&comp.kind, &comp.attrs.foreign) {
                (Kind::Foreign, Some((l, n))) => (l.as_str(), n.as_str()),
                (Kind::Subcircuit, _) => ("", comp.attrs.circuit.as_str()),
                (k, _) => k.logisim_id(),
            };
            let lib_attr = if lib.is_empty() {
                String::new()
            } else {
                format!(" lib=\"{}\"", esc(lib_id.get(lib).copied().unwrap_or(lib)))
            };
            let attrs = component_attrs(comp);
            let head = format!(
                "    <comp{lib_attr} loc=\"{}\" name=\"{}\"",
                comp.loc,
                esc(name)
            );
            if attrs.is_empty() {
                let _ = writeln!(out, "{head}/>");
            } else {
                let _ = writeln!(out, "{head}>");
                for (k, v) in attrs {
                    if v.contains('\n') {
                        // multi-line values (memory contents) go in element text, as Logisim writes them
                        let _ = writeln!(out, "      <a name=\"{}\">{}</a>", esc(&k), esc(&v));
                    } else {
                        let _ =
                            writeln!(out, "      <a name=\"{}\" val=\"{}\"/>", esc(&k), esc(&v));
                    }
                }
                out.push_str("    </comp>\n");
            }
        }
        for w in &c.wires {
            let _ = writeln!(out, "    <wire from=\"{}\" to=\"{}\"/>", w.a, w.b);
        }
        out.push_str("  </circuit>\n");
    }
    out.push_str("</project>\n");
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use logisim_core::{Netlist, Simulator};

    const SPLITTER: &str = r##"<?xml version="1.0" encoding="UTF-8" standalone="no"?>
<project source="4.1.0" version="1.0">
  <lib desc="#Wiring" name="0"/>
  <lib desc="#Gates" name="1"/>
  <main name="main"/>
  <circuit name="main">
    <comp lib="0" loc="(100,80)" name="Pin">
      <a name="label" val="x"/>
      <a name="width" val="2"/>
    </comp>
    <comp lib="0" loc="(150,80)" name="Splitter"/>
    <comp lib="0" loc="(150,180)" name="Splitter"/>
    <comp lib="0" loc="(240,120)" name="Pin">
      <a name="label" val="y"/>
      <a name="facing" val="west"/>
      <a name="type" val="output"/>
    </comp>
    <wire from="(100,80)" to="(130,80)"/>
    <wire from="(130,80)" to="(150,80)"/>
    <wire from="(130,80)" to="(130,180)"/>
    <wire from="(130,180)" to="(150,180)"/>
    <wire from="(170,70)" to="(200,70)"/>
    <wire from="(200,70)" to="(200,120)"/>
    <wire from="(200,120)" to="(200,170)"/>
    <wire from="(170,170)" to="(200,170)"/>
    <wire from="(200,120)" to="(240,120)"/>
  </circuit>
</project>"##;

    #[test]
    fn loads_and_simulates_logisim_file() {
        let (p, rep) = load(SPLITTER).unwrap();
        assert!(rep.warnings.is_empty(), "{:?}", rep.warnings);
        let c = &p.circuits[0];
        assert_eq!(c.components.len(), 4);
        let nl = Netlist::build(c);
        assert!(nl.conflicts.is_empty(), "{:?}", nl.conflicts);
        let mut sim = Simulator::new(&p, 0);
        sim.set_pin(0, Value::from_u64(2, 0b10));
        assert_eq!(sim.port_value(3, 0).to_u64(), Some(1));
        sim.set_pin(0, Value::from_u64(2, 0b01));
        assert_eq!(sim.port_value(3, 0).to_u64(), Some(0));
    }

    #[test]
    fn round_trip_is_stable() {
        let (p, _) = load(SPLITTER).unwrap();
        let s1 = save(&p);
        let (p2, _) = load(&s1).unwrap();
        assert_eq!(p.circuits, p2.circuits);
        assert_eq!(s1, save(&p2));
    }

    #[test]
    fn unknown_components_survive() {
        let xml = r##"<project source="3.8.0" version="1.0">
  <lib desc="#Memory" name="4"><tool name="ROM"><a name="contents">addr/data: 8 8
0
</a></tool></lib>
  <lib desc="#I/O" name="5"/>
  <circuit name="main">
    <comp lib="5" loc="(300,200)" name="Joystick"><a name="bits" val="3"/></comp>
    <comp loc="(500,200)" name="alu"/>
  </circuit>
  <circuit name="alu"/>
</project>"##;
        let (p, rep) = load(xml).unwrap();
        assert_eq!(rep.warnings.len(), 1, "{:?}", rep.warnings);
        let out = save(&p);
        assert!(out.contains("name=\"Joystick\""));
        assert!(out.contains("<a name=\"bits\" val=\"3\"/>"));
        assert!(out.contains("<comp loc=\"(500,200)\" name=\"alu\"/>"));
        assert!(out.contains("<tool name=\"ROM\">"));
    }
}

#[cfg(test)]
mod subcircuit_tests {
    use super::*;
    use logisim_core::{Appearance, Simulator};

    /// main uses two instances of a 1-bit "xor2" circuit to build a 3-input XOR.
    fn project() -> Project {
        let mut sub = Circuit::new("xor2");
        sub.appearance = Appearance::Evolution;
        let pin = |loc: Pt, out: bool, label: &str| {
            let mut p = Component::new(Kind::Pin, loc);
            p.attrs.output = out;
            p.attrs.label = label.into();
            if out {
                p.attrs.facing = Dir::West;
            }
            p
        };
        sub.components.push(pin(Pt::new(100, 100), false, "a"));
        sub.components.push(pin(Pt::new(100, 140), false, "b"));
        sub.components
            .push(Component::new(Kind::Xor, Pt::new(220, 120))); // in (160,100) (160,140)
        sub.components.push(pin(Pt::new(280, 120), true, "y"));
        sub.add_wire(Pt::new(100, 100), Pt::new(160, 100));
        sub.add_wire(Pt::new(100, 140), Pt::new(160, 140));
        sub.add_wire(Pt::new(220, 120), Pt::new(280, 120));

        let mut main = Circuit::new("main");
        for (i, y) in [(0, 100), (1, 140), (2, 300)] {
            main.components
                .push(pin(Pt::new(40, y), false, ["x", "y", "z"][i]));
        }
        let mut p = Project {
            circuits: vec![main, sub],
            main: 0,
            ..Default::default()
        };
        for at in [Pt::new(400, 100), Pt::new(700, 100)] {
            let mut s = Component::new(Kind::Subcircuit, at);
            s.attrs.circuit = "xor2".into();
            p.circuits[0].components.push(s);
        }
        p.refresh_subcircuits();
        // ports of an instance: inputs at (-W,0) and (-W,20), output at (0,0)
        let ports: Vec<Pt> = p.circuits[0].components[3].port_locs();
        let (a1, b1, y1) = (ports[0], ports[1], ports[2]);
        let ports2: Vec<Pt> = p.circuits[0].components[4].port_locs();
        let m = &mut p.circuits[0];
        m.add_wire(Pt::new(40, 100), a1);
        m.add_wire(Pt::new(40, 140), Pt::new(b1.x - 20, 140));
        m.add_wire(Pt::new(b1.x - 20, 140), Pt::new(b1.x - 20, b1.y));
        m.add_wire(Pt::new(b1.x - 20, b1.y), b1);
        m.add_wire(y1, Pt::new(y1.x + 20, y1.y));
        m.add_wire(Pt::new(y1.x + 20, y1.y), Pt::new(y1.x + 20, ports2[0].y));
        m.add_wire(Pt::new(y1.x + 20, ports2[0].y), ports2[0]);
        m.add_wire(Pt::new(40, 300), Pt::new(ports2[1].x - 20, 300));
        m.add_wire(
            Pt::new(ports2[1].x - 20, 300),
            Pt::new(ports2[1].x - 20, ports2[1].y),
        );
        m.add_wire(Pt::new(ports2[1].x - 20, ports2[1].y), ports2[1]);
        m.components
            .push(pin(Pt::new(ports2[2].x + 60, ports2[2].y), true, "out"));
        m.add_wire(ports2[2], Pt::new(ports2[2].x + 60, ports2[2].y));
        p
    }

    #[test]
    fn hierarchy_simulates_and_round_trips() {
        let p = project();
        let xml = save(&p);
        let (p2, rep) = load(&xml).unwrap();
        assert!(rep.warnings.is_empty(), "{:?}", rep.warnings);
        assert_eq!(p2.circuits[1].appearance, Appearance::Evolution);
        let out = p2.circuits[0].components.len() - 1;
        let mut sim = Simulator::new(&p2, 0);
        for v in 0..8u64 {
            for i in 0..3 {
                sim.set_pin(i, Value::from_u64(1, (v >> i) & 1));
            }
            assert_eq!(
                sim.port_value(out, 0).to_u64(),
                Some((v.count_ones() & 1) as u64),
                "v={v}"
            );
        }
        assert_eq!(sim.design().insts.len(), 3);
    }
}
