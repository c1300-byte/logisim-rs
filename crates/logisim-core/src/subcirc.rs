//! Subcircuit appearances: where an instance's ports go.
//!
//! These follow Logisim-Evolution's `DefaultClassicAppearance`,
//! `DefaultEvolutionAppearance`, `DefaultHolyCrossAppearance` and custom (`<appear>`)
//! appearances exactly, so subcircuit instances in existing files connect correctly.

use crate::circuit::Circuit;
use crate::component::Kind;
use crate::geom::{Dir, Pt, Rect};

/// Which default appearance a circuit uses when placed as a subcircuit.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Appearance {
    /// Box with pins on all four sides by pin facing (old Logisim; default when unspecified).
    #[default]
    Classic,
    /// Inputs left, outputs right, 20 px apart (Logisim-Evolution's default).
    Evolution,
    /// "Holy Cross" box, 10 px apart (attribute value `evolution`).
    HolyCross,
    /// Hand-drawn `<appear>` section.
    Custom,
}

impl Appearance {
    pub fn attr_value(self) -> &'static str {
        match self {
            Appearance::Classic => "classic",
            Appearance::Evolution => "logisim_evolution",
            Appearance::HolyCross => "evolution",
            Appearance::Custom => "custom",
        }
    }
    pub fn parse(s: &str) -> Appearance {
        match s {
            "logisim_evolution" => Appearance::Evolution,
            "evolution" => Appearance::HolyCross,
            "custom" => Appearance::Custom,
            _ => Appearance::Classic,
        }
    }
}

/// A drawing element of a custom appearance (anchor-relative once in a `SubShape`).
#[derive(Clone, Debug, PartialEq)]
pub enum AppearShape {
    Rect { r: Rect, filled: bool },
    Ellipse { r: Rect, filled: bool },
    Poly { pts: Vec<Pt>, closed: bool },
    Text { at: Pt, text: String },
}

#[derive(Clone, Debug, PartialEq)]
pub struct CustomPort {
    pub loc: Pt,
    /// Location of the pin inside the circuit this port stands for.
    pub pin: Pt,
    pub input: bool,
}

/// A parsed `<appear>` section.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct CustomAppearance {
    pub anchor: Option<(Pt, Dir)>,
    pub ports: Vec<CustomPort>,
    pub shapes: Vec<AppearShape>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SubPort {
    /// Offset from the anchor, for an instance facing `anchor_facing`.
    pub off: Pt,
    /// Location of the corresponding pin in the subcircuit.
    pub pin_loc: Pt,
    pub input: bool,
    pub width: u8,
    pub label: String,
}

/// How an instance of a circuit looks and connects.
#[derive(Clone, Debug, PartialEq)]
pub struct SubShape {
    pub name: String,
    pub anchor_facing: Dir,
    pub ports: Vec<SubPort>,
    /// Body rectangle relative to the anchor (for `anchor_facing`).
    pub body: Rect,
    /// Custom drawing, relative to the anchor.
    pub shapes: Vec<AppearShape>,
    pub appearance: Appearance,
}

struct PinInfo {
    loc: Pt,
    facing: Dir,
    output: bool,
    width: u8,
    label: String,
}

/// Logisim's `Location.create(x, y, true)`: snap to the half grid (Java int division).
fn snap5(v: i32) -> i32 {
    (v / 5) * 5
}

fn sort_vertical(v: &mut [PinInfo]) {
    v.sort_by_key(|p| (p.loc.y, p.loc.x));
}
fn sort_horizontal(v: &mut [PinInfo]) {
    v.sort_by_key(|p| (p.loc.x, p.loc.y));
}

fn port_of(p: &PinInfo, at: Pt, anchor: Pt) -> SubPort {
    SubPort {
        off: Pt::new(snap5(at.x) - anchor.x, snap5(at.y) - anchor.y),
        pin_loc: p.loc,
        input: !p.output,
        width: p.width,
        label: p.label.clone(),
    }
}

const HOLY_CROSS_WIDTHS: [i32; 95] = [
    3, 4, 5, 8, 6, 10, 9, 3, 4, 4, 5, 8, 3, 4, 3, 3, 6, 6, 6, 6, 6, 6, 6, 6, 6, 6, 3, 3, 8, 8, 8,
    5, 11, 7, 7, 8, 8, 7, 6, 8, 8, 3, 3, 7, 6, 9, 8, 8, 7, 8, 7, 7, 5, 8, 7, 9, 6, 7, 6, 4, 3, 4,
    8, 5, 5, 6, 6, 5, 6, 6, 4, 6, 6, 2, 2, 5, 2, 10, 6, 6, 6, 6, 4, 5, 4, 6, 6, 8, 6, 6, 5, 6, 3,
    6, 8,
];

fn holy_cross_text_width(s: &str) -> i32 {
    s.chars()
        .map(|c| {
            if (' '..='}').contains(&c) {
                HOLY_CROSS_WIDTHS
                    .get((c as u32 - 32) as usize)
                    .copied()
                    .unwrap_or(8)
            } else {
                8
            }
        })
        .sum()
}

/// Compute the port layout of `c` when used as a subcircuit.
pub fn compute_shape(c: &Circuit) -> SubShape {
    let pins: Vec<PinInfo> = c
        .components
        .iter()
        .filter(|k| k.kind == Kind::Pin)
        .map(|k| PinInfo {
            loc: k.loc,
            facing: k.attrs.facing,
            output: k.attrs.output,
            width: k.attrs.width,
            label: k.attrs.label.clone(),
        })
        .collect();
    match c.appearance {
        Appearance::Custom if c.custom.is_some() => custom_shape(c, pins),
        Appearance::Evolution | Appearance::Custom => evolution_shape(c, pins),
        Appearance::HolyCross => holy_cross_shape(c, pins),
        Appearance::Classic => classic_shape(c, pins),
    }
}

fn classic_shape(c: &Circuit, pins: Vec<PinInfo>) -> SubShape {
    let (mut north, mut south, mut east, mut west) = (vec![], vec![], vec![], vec![]);
    for p in pins {
        // A pin facing east sits on the west edge of the box, and so on.
        match p.facing {
            Dir::East => west.push(p),
            Dir::West => east.push(p),
            Dir::North => south.push(p),
            Dir::South => north.push(p),
        }
    }
    sort_horizontal(&mut north);
    sort_horizontal(&mut south);
    sort_vertical(&mut east);
    sort_vertical(&mut west);
    let (nn, ns, ne, nw) = (
        north.len() as i32,
        south.len() as i32,
        east.len() as i32,
        west.len() as i32,
    );
    let max_vert = nn.max(ns);
    let max_horz = ne.max(nw);
    let offset = |facing: i32, opposite: i32, max_others: i32| -> i32 {
        let max_this = facing.max(opposite);
        let max_offs = match max_this {
            0 | 1 => {
                if max_others == 0 {
                    15
                } else {
                    10
                }
            }
            2 => 10,
            _ => {
                if max_others == 0 {
                    5
                } else {
                    10
                }
            }
        };
        max_offs + 10 * ((max_this - facing) / 2)
    };
    let dim = |max_this: i32, max_others: i32| -> i32 {
        if max_this < 3 {
            30
        } else if max_others == 0 {
            10 * max_this
        } else {
            10 * max_this + 10
        }
    };
    let offs_n = offset(nn, ns, max_horz);
    let offs_s = offset(ns, nn, max_horz);
    let offs_e = offset(ne, nw, max_vert);
    let offs_w = offset(nw, ne, max_vert);
    let width = dim(max_vert, max_horz);
    let height = dim(max_horz, max_vert);
    let (ax, ay) = if ne > 0 {
        (width, offs_e)
    } else if nn > 0 {
        (offs_n, 0)
    } else if nw > 0 {
        (0, offs_w)
    } else if ns > 0 {
        (offs_s, height)
    } else {
        (0, 0)
    };
    let rx = ((50 + ax) / 10) * 10;
    let ry = ((50 + ay) / 10) * 10;
    let anchor = Pt::new(snap5(rx + ax), snap5(ry + ay));
    let mut ports = vec![];
    for (i, p) in west.iter().enumerate() {
        ports.push(port_of(p, Pt::new(rx, ry + offs_w + 10 * i as i32), anchor));
    }
    for (i, p) in east.iter().enumerate() {
        ports.push(port_of(
            p,
            Pt::new(rx + width, ry + offs_e + 10 * i as i32),
            anchor,
        ));
    }
    for (i, p) in north.iter().enumerate() {
        ports.push(port_of(p, Pt::new(rx + offs_n + 10 * i as i32, ry), anchor));
    }
    for (i, p) in south.iter().enumerate() {
        ports.push(port_of(
            p,
            Pt::new(rx + offs_s + 10 * i as i32, ry + height),
            anchor,
        ));
    }
    SubShape {
        name: c.name.clone(),
        anchor_facing: Dir::East,
        ports,
        body: Rect::new(rx - anchor.x, ry - anchor.y, width, height),
        shapes: vec![],
        appearance: Appearance::Classic,
    }
}

fn split_io(pins: Vec<PinInfo>) -> (Vec<PinInfo>, Vec<PinInfo>) {
    let (mut east, mut west): (Vec<PinInfo>, Vec<PinInfo>) =
        pins.into_iter().partition(|p| p.output);
    sort_vertical(&mut east);
    sort_vertical(&mut west);
    (east, west)
}

fn evolution_shape(c: &Circuit, pins: Vec<PinInfo>) -> SubShape {
    let max_l = pins
        .iter()
        .filter(|p| !p.output)
        .map(|p| p.label.encode_utf16().count() as i32 * 8)
        .max()
        .unwrap_or(0);
    let max_r = pins
        .iter()
        .filter(|p| p.output)
        .map(|p| p.label.encode_utf16().count() as i32 * 8)
        .max()
        .unwrap_or(0);
    let (east, west) = split_io(pins);
    let (ne, nw) = (east.len() as i32, west.len() as i32);
    let max_vert = ne.max(nw);
    let dy = 20;
    let title = c.name.encode_utf16().count() as i32 * 8;
    let text_width = if c.fixed_box {
        25 * 8
    } else {
        (max_l + max_r + 35).max(title + 15)
    };
    let thight = 20;
    let width = (text_width / 10) * 10 + 20;
    let height = if max_vert > 0 {
        max_vert * dy + thight
    } else {
        10 + thight
    };
    let (ax, ay) = if ne > 0 {
        (width, 10)
    } else if nw > 0 {
        (0, 10)
    } else {
        (0, 0)
    };
    let rx = 50 + (9 - (ax + 9) % 10);
    let ry = 50 + (9 - (ay + 9) % 10);
    let anchor = Pt::new(snap5(rx + ax), snap5(ry + ay));
    let mut ports = vec![];
    for (i, p) in west.iter().enumerate() {
        ports.push(port_of(p, Pt::new(rx, ry + 10 + dy * i as i32), anchor));
    }
    for (i, p) in east.iter().enumerate() {
        ports.push(port_of(
            p,
            Pt::new(rx + width, ry + 10 + dy * i as i32),
            anchor,
        ));
    }
    SubShape {
        name: c.name.clone(),
        anchor_facing: Dir::East,
        ports,
        body: Rect::new(rx + 10 - anchor.x, ry - anchor.y, width - 20, height),
        shapes: vec![],
        appearance: Appearance::Evolution,
    }
}

fn holy_cross_shape(c: &Circuit, pins: Vec<PinInfo>) -> SubShape {
    let max_l = pins
        .iter()
        .filter(|p| !p.output)
        .map(|p| holy_cross_text_width(&p.label))
        .max()
        .unwrap_or(0);
    let max_r = pins
        .iter()
        .filter(|p| p.output)
        .map(|p| holy_cross_text_width(&p.label))
        .max()
        .unwrap_or(0);
    let (east, west) = split_io(pins);
    let (ne, nw) = (east.len() as i32, west.len() as i32);
    let max_horz = ne.max(nw);
    let mut width = 2 * 5 + max_l + max_r + 15;
    width = 100.max((width + 9) / 10 * 10);
    let height = 40.max(10 * max_horz + 30 + 5);
    let (ax, ay) = if ne > 0 {
        (width, 30)
    } else if nw > 0 {
        (0, 30)
    } else {
        (0, 0)
    };
    let rx = 50 + (9 - (ax + 9) % 10);
    let ry = 50 + (9 - (ay + 9) % 10);
    let anchor = Pt::new(snap5(rx + ax), snap5(ry + ay));
    let mut ports = vec![];
    for (i, p) in west.iter().enumerate() {
        ports.push(port_of(p, Pt::new(rx, ry + 30 + 10 * i as i32), anchor));
    }
    for (i, p) in east.iter().enumerate() {
        ports.push(port_of(
            p,
            Pt::new(rx + width, ry + 30 + 10 * i as i32),
            anchor,
        ));
    }
    SubShape {
        name: c.name.clone(),
        anchor_facing: Dir::East,
        ports,
        body: Rect::new(rx - anchor.x, ry - anchor.y, width, height),
        shapes: vec![],
        appearance: Appearance::HolyCross,
    }
}

fn custom_shape(c: &Circuit, pins: Vec<PinInfo>) -> SubShape {
    let ca = c.custom.as_ref().unwrap();
    let (anchor, facing) = ca.anchor.unwrap_or((Pt::new(0, 0), Dir::East));
    let mut used = vec![false; pins.len()];
    let mut ports = vec![];
    for cp in &ca.ports {
        if let Some(i) = (0..pins.len())
            .find(|&i| !used[i] && pins[i].loc == cp.pin && pins[i].output != cp.input)
        {
            used[i] = true;
            let p = &pins[i];
            ports.push(SubPort {
                off: cp.loc.sub(anchor),
                pin_loc: p.loc,
                input: !p.output,
                width: p.width,
                label: p.label.clone(),
            });
        }
    }
    let shift = |q: Pt| q.sub(anchor);
    let shapes: Vec<AppearShape> = ca
        .shapes
        .iter()
        .map(|s| match s {
            AppearShape::Rect { r, filled } => AppearShape::Rect {
                r: r.translate(Pt::new(-anchor.x, -anchor.y)),
                filled: *filled,
            },
            AppearShape::Ellipse { r, filled } => AppearShape::Ellipse {
                r: r.translate(Pt::new(-anchor.x, -anchor.y)),
                filled: *filled,
            },
            AppearShape::Poly { pts, closed } => AppearShape::Poly {
                pts: pts.iter().map(|&q| shift(q)).collect(),
                closed: *closed,
            },
            AppearShape::Text { at, text } => AppearShape::Text {
                at: shift(*at),
                text: text.clone(),
            },
        })
        .collect();
    let mut body: Option<Rect> = None;
    let mut grow = |r: Rect| body = Some(body.map(|b| b.union(r)).unwrap_or(r));
    for s in &shapes {
        match s {
            AppearShape::Rect { r, .. } | AppearShape::Ellipse { r, .. } => grow(*r),
            AppearShape::Poly { pts, .. } => {
                for q in pts {
                    grow(Rect::new(q.x, q.y, 0, 0));
                }
            }
            AppearShape::Text { .. } => {}
        }
    }
    for p in &ports {
        grow(Rect::new(p.off.x, p.off.y, 0, 0));
    }
    SubShape {
        name: c.name.clone(),
        anchor_facing: facing,
        ports,
        body: body.unwrap_or(Rect::new(-20, -20, 40, 40)),
        shapes,
        appearance: Appearance::Custom,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::component::Component;

    fn pin(c: &mut Circuit, x: i32, y: i32, output: bool, label: &str) {
        let mut p = Component::new(Kind::Pin, Pt::new(x, y));
        p.attrs.output = output;
        p.attrs.label = label.into();
        if output {
            p.attrs.facing = Dir::West;
        }
        c.components.push(p);
    }

    #[test]
    fn evolution_layout() {
        let mut c = Circuit::new("adder");
        c.appearance = Appearance::Evolution;
        c.fixed_box = true;
        pin(&mut c, 100, 100, false, "a");
        pin(&mut c, 100, 200, false, "b");
        pin(&mut c, 400, 150, true, "s");
        let s = compute_shape(&c);
        // anchor on the east side at the first output; inputs 220 to the left, 20 apart
        let offs: Vec<Pt> = s.ports.iter().map(|p| p.off).collect();
        assert_eq!(
            offs,
            vec![Pt::new(-220, 0), Pt::new(-220, 20), Pt::new(0, 0)]
        );
    }

    #[test]
    fn classic_layout() {
        let mut c = Circuit::new("x");
        c.appearance = Appearance::Classic;
        pin(&mut c, 100, 100, false, "a");
        pin(&mut c, 100, 200, false, "b");
        pin(&mut c, 400, 150, true, "s");
        let s = compute_shape(&c);
        let offs: Vec<Pt> = s.ports.iter().map(|p| p.off).collect();
        assert_eq!(offs, vec![Pt::new(-30, 0), Pt::new(-30, 10), Pt::new(0, 0)]);
    }
}
