//! Painting components, wires and values with egui.

use eframe::egui::{self, Align2, Color32, FontId, Mesh, Pos2, Rect, Shape, Stroke, Vec2};
use logisim_core::component::{Component, Kind};
use logisim_core::geom::{Dir, Pt};
use logisim_core::sim::CompState;
use logisim_core::subcirc::AppearShape;
use logisim_core::value::{Bit, Value};

/// World → screen transform.
#[derive(Clone, Copy, Debug)]
pub struct Xf {
    pub origin: Pos2,
    pub zoom: f32,
}

impl Xf {
    pub fn pt(&self, p: Pt) -> Pos2 {
        self.f(p.x as f32, p.y as f32)
    }
    pub fn f(&self, x: f32, y: f32) -> Pos2 {
        Pos2::new(self.origin.x + x * self.zoom, self.origin.y + y * self.zoom)
    }
    pub fn to_world(&self, p: Pos2) -> (f32, f32) {
        (
            (p.x - self.origin.x) / self.zoom,
            (p.y - self.origin.y) / self.zoom,
        )
    }
    pub fn rect(&self, r: logisim_core::Rect) -> Rect {
        Rect::from_min_max(self.pt(r.min()), self.pt(r.max()))
    }
    pub fn s(&self, v: f32) -> f32 {
        v * self.zoom
    }
}

#[derive(Clone, Copy)]
pub struct Palette {
    pub bg: Color32,
    pub grid: Color32,
    pub ink: Color32,
    pub body: Color32,
    pub one: Color32,
    pub zero: Color32,
    pub floating: Color32,
    pub error: Color32,
    pub bus: Color32,
    pub conflict: Color32,
    pub select: Color32,
    pub text: Color32,
}

impl Palette {
    pub fn dark() -> Palette {
        Palette {
            bg: Color32::from_rgb(0x1b, 0x1d, 0x22),
            grid: Color32::from_rgb(0x3a, 0x3e, 0x47),
            ink: Color32::from_rgb(0xd8, 0xdc, 0xe4),
            body: Color32::from_rgb(0x26, 0x2a, 0x33),
            one: Color32::from_rgb(0x3d, 0xdc, 0x6a),
            zero: Color32::from_rgb(0x1f, 0x7a, 0x3a),
            floating: Color32::from_rgb(0x4c, 0x8d, 0xff),
            error: Color32::from_rgb(0xff, 0x52, 0x52),
            bus: Color32::from_rgb(0xb8, 0xc2, 0xd6),
            conflict: Color32::from_rgb(0xff, 0x9f, 0x1c),
            select: Color32::from_rgb(0x56, 0xb6, 0xff),
            text: Color32::from_rgb(0xe8, 0xea, 0xee),
        }
    }
    pub fn light() -> Palette {
        Palette {
            bg: Color32::WHITE,
            grid: Color32::from_rgb(0xc4, 0xc8, 0xcf),
            ink: Color32::from_rgb(0x16, 0x18, 0x1d),
            body: Color32::from_rgb(0xfb, 0xfb, 0xfd),
            one: Color32::from_rgb(0x00, 0xc8, 0x00),
            zero: Color32::from_rgb(0x00, 0x64, 0x00),
            floating: Color32::from_rgb(0x28, 0x5c, 0xf0),
            error: Color32::from_rgb(0xe0, 0x18, 0x18),
            bus: Color32::from_rgb(0x20, 0x24, 0x2c),
            conflict: Color32::from_rgb(0xf0, 0x80, 0x00),
            select: Color32::from_rgb(0x1a, 0x7c, 0xe8),
            text: Color32::from_rgb(0x16, 0x18, 0x1d),
        }
    }

    /// Wire colour for a value, Logisim style.
    pub fn value(&self, v: Option<Value>) -> Color32 {
        match v {
            None => self.ink,
            Some(v) if v.width == 1 => match v.bit(0) {
                Bit::One => self.one,
                Bit::Zero => self.zero,
                Bit::Z => self.floating,
                Bit::X => self.error,
            },
            Some(v) if v.has_error() => self.error,
            Some(v) if v.is_fully_floating() => self.floating,
            Some(_) => self.bus,
        }
    }
}

/// Values the painter needs from the simulator for one component.
pub struct CompView<'a> {
    pub ports: Vec<Option<Value>>,
    pub state: Option<&'a CompState>,
    pub connected: Vec<bool>,
    /// Simulator clock tick (LED matrix persistence).
    pub tick: u64,
    /// The keyboard has the typing focus.
    pub focused: bool,
}

/// Rotate a local east-facing float offset.
fn rot(d: Dir, x: f32, y: f32) -> (f32, f32) {
    match d {
        Dir::East => (x, y),
        Dir::West => (-x, -y),
        Dir::North => (y, -x),
        Dir::South => (-y, x),
    }
}

struct Ctx<'a> {
    p: &'a egui::Painter,
    xf: Xf,
    loc: Pt,
    facing: Dir,
    pal: Palette,
    alpha: f32,
}

impl Ctx<'_> {
    fn local(&self, x: f32, y: f32) -> Pos2 {
        let (rx, ry) = rot(self.facing, x, y);
        self.xf.f(self.loc.x as f32 + rx, self.loc.y as f32 + ry)
    }
    fn abs(&self, x: f32, y: f32) -> Pos2 {
        self.xf.f(self.loc.x as f32 + x, self.loc.y as f32 + y)
    }
    fn c(&self, c: Color32) -> Color32 {
        if self.alpha >= 1.0 {
            c
        } else {
            c.gamma_multiply(self.alpha)
        }
    }
    fn stroke(&self) -> Stroke {
        Stroke::new(self.xf.s(1.6).max(1.0), self.c(self.pal.ink))
    }
    fn line(&self, a: Pos2, b: Pos2, color: Color32, w: f32) {
        self.p
            .line_segment([a, b], Stroke::new(self.xf.s(w).max(1.0), self.c(color)));
    }
    /// Filled outline from a star-shaped polygon (fan triangulated around `center`).
    fn fill_outline(&self, pts: &[Pos2], center: Pos2) {
        let mut mesh = Mesh::default();
        let col = self.c(self.pal.body);
        mesh.colored_vertex(center, col);
        for &q in pts {
            mesh.colored_vertex(q, col);
        }
        let n = pts.len() as u32;
        for i in 0..n {
            mesh.add_triangle(0, 1 + i, 1 + (i + 1) % n);
        }
        self.p.add(Shape::mesh(mesh));
        let mut closed = pts.to_vec();
        closed.push(pts[0]);
        self.p.add(Shape::line(closed, self.stroke()));
    }
    fn rect_body(&self, r: logisim_core::Rect) {
        let rr = self.xf.rect(r.translate(self.loc));
        self.p.rect(
            rr,
            self.xf.s(2.0),
            self.c(self.pal.body),
            self.stroke(),
            egui::StrokeKind::Inside,
        );
    }
    fn text(&self, at: Pos2, s: &str, size: f32, align: Align2) {
        if self.xf.zoom * size < 4.0 {
            return;
        }
        self.p.text(
            at,
            align,
            s,
            FontId::proportional(self.xf.s(size)),
            self.c(self.pal.text),
        );
    }
    fn mono(&self, at: Pos2, s: &str, size: f32, color: Color32) {
        if self.xf.zoom * size < 4.0 {
            return;
        }
        self.p.text(
            at,
            Align2::CENTER_CENTER,
            s,
            FontId::monospace(self.xf.s(size)),
            self.c(color),
        );
    }
    fn bubble(&self, x: f32, y: f32) {
        let c = self.local(x, y);
        self.p
            .circle(c, self.xf.s(4.5), self.c(self.pal.body), self.stroke());
    }
}

fn quad(p0: (f32, f32), p1: (f32, f32), p2: (f32, f32), n: usize) -> Vec<(f32, f32)> {
    (0..=n)
        .map(|i| {
            let t = i as f32 / n as f32;
            let u = 1.0 - t;
            (
                u * u * p0.0 + 2.0 * u * t * p1.0 + t * t * p2.0,
                u * u * p0.1 + 2.0 * u * t * p1.1 + t * t * p2.1,
            )
        })
        .collect()
}

/// Draw a component. `alpha` < 1 draws a ghost (placement preview).
pub fn component(
    p: &egui::Painter,
    xf: Xf,
    comp: &Component,
    view: &CompView,
    pal: Palette,
    alpha: f32,
) {
    let a = &comp.attrs;
    let cx = Ctx {
        p,
        xf,
        loc: comp.loc,
        facing: if comp.kind.has_facing() {
            a.facing
        } else {
            Dir::East
        },
        pal,
        alpha,
    };
    let ports = comp.ports();
    let pv = |i: usize| view.ports.get(i).copied().flatten();

    match comp.kind {
        k if k.is_gate() => {
            let size = a.size as f32;
            let neg_out = matches!(k, Kind::Nand | Kind::Nor | Kind::Xnor);
            let xr = if neg_out { -10.0 } else { 0.0 };
            let xl = xr - size;
            let h = size;
            let hh = h / 2.0;
            // input stubs and the input "bar" for gates taller than their body
            let n = a.inputs as usize;
            let mut ymin = -hh;
            let mut ymax = hh;
            for i in 0..n {
                let off = ports[i].off;
                let (lx, ly) = rot_inv(cx.facing, off.x as f32, off.y as f32);
                ymin = ymin.min(ly);
                ymax = ymax.max(ly);
                let neg = (a.negate >> i) & 1 == 1;
                let edge = match k {
                    Kind::Or | Kind::Nor | Kind::Xor | Kind::Xnor => xl + or_back(ly, hh, size),
                    _ => xl,
                };
                let start = if neg { lx + 10.0 } else { lx };
                if start < edge {
                    cx.line(
                        cx.local(start, ly),
                        cx.local(edge, ly),
                        pal.value(pv(i)),
                        1.6,
                    );
                }
                if neg {
                    cx.bubble(lx + 5.0, ly);
                }
            }
            if ymin < -hh || ymax > hh {
                let x = match k {
                    Kind::Xor | Kind::Xnor => xl - 10.0,
                    _ => xl,
                };
                cx.line(cx.local(x, ymin), cx.local(x, ymax), pal.ink, 1.6);
            }
            match k {
                Kind::And | Kind::Nand => {
                    let xm = xr - hh;
                    let mut pts = vec![cx.local(xl, -hh), cx.local(xm, -hh)];
                    for i in 0..=24 {
                        let t =
                            -std::f32::consts::FRAC_PI_2 + std::f32::consts::PI * i as f32 / 24.0;
                        pts.push(cx.local(xm + hh * t.cos(), hh * t.sin()));
                    }
                    pts.push(cx.local(xl, hh));
                    cx.fill_outline(&pts, cx.local(xl + size * 0.45, 0.0));
                }
                _ => {
                    let mut loc_pts = quad((xl, -hh), (xr - size * 0.35, -hh), (xr, 0.0), 16);
                    loc_pts.extend(
                        quad((xr, 0.0), (xr - size * 0.35, hh), (xl, hh), 16)
                            .into_iter()
                            .skip(1),
                    );
                    loc_pts.extend(
                        quad((xl, hh), (xl + size * 0.3, 0.0), (xl, -hh), 12)
                            .into_iter()
                            .skip(1),
                    );
                    let pts: Vec<Pos2> = loc_pts.iter().map(|&(x, y)| cx.local(x, y)).collect();
                    cx.fill_outline(&pts, cx.local(xl + size * 0.55, 0.0));
                    if matches!(k, Kind::Xor | Kind::Xnor) {
                        let back: Vec<Pos2> = quad(
                            (xl - 10.0, hh),
                            (xl - 10.0 + size * 0.3, 0.0),
                            (xl - 10.0, -hh),
                            12,
                        )
                        .iter()
                        .map(|&(x, y)| cx.local(x, y))
                        .collect();
                        p.add(Shape::line(back, cx.stroke()));
                    }
                }
            }
            if neg_out {
                cx.bubble(-5.0, 0.0);
            }
        }
        Kind::Not | Kind::Buffer => {
            let len = if k_is(comp, Kind::Not) {
                a.size as f32
            } else {
                20.0
            };
            let tip = if comp.kind == Kind::Not { -10.0 } else { 0.0 };
            let pts = [
                cx.local(-len, -8.0),
                cx.local(tip, 0.0),
                cx.local(-len, 8.0),
            ];
            cx.fill_outline(&pts, cx.local((tip - len) / 2.0 - 2.0, 0.0));
            if comp.kind == Kind::Not {
                cx.bubble(-5.0, 0.0);
            }
        }
        Kind::Pin => {
            let r = comp.offset_bounds();
            let rr = xf.rect(r.translate(comp.loc));
            let rounding = if a.output {
                if a.width == 1 {
                    rr.width() / 2.0
                } else {
                    xf.s(6.0)
                }
            } else {
                0.0
            };
            p.rect(
                rr,
                rounding,
                cx.c(pal.body),
                cx.stroke(),
                egui::StrokeKind::Inside,
            );
            let v = match view.state {
                Some(CompState::Pin(v)) => Some(*v),
                _ => pv(0),
            };
            if let Some(v) = v {
                draw_bits(&cx, rr, v, pal);
            }
            label(&cx, comp, rr);
        }
        Kind::Probe => {
            let rr = xf.rect(comp.bounds());
            p.rect(
                rr,
                xf.s(6.0),
                cx.c(pal.body),
                Stroke::new(xf.s(1.0), cx.c(pal.grid)),
                egui::StrokeKind::Inside,
            );
            if let Some(v) = pv(0) {
                if v.width > 1 && v.width as u32 * 10 > rr.width() as u32 {
                    // probes adapt to the wire; show wide values in hex
                    let txt = if v.to_u64().is_some() {
                        format!("0x{}", v.to_hex_string())
                    } else {
                        v.to_bin_string()
                    };
                    let at = rr.left_center() + Vec2::new(xf.s(3.0), 0.0);
                    p.text(
                        at,
                        Align2::LEFT_CENTER,
                        txt,
                        FontId::monospace(xf.s(10.0)),
                        cx.c(pal.value(Some(v))),
                    );
                } else {
                    draw_bits(&cx, rr, v, pal);
                }
            }
            label(&cx, comp, rr);
        }
        Kind::Constant => {
            let rr = xf.rect(comp.bounds());
            let v = Value::from_u64(a.width, a.value);
            let s = v.to_hex_string();
            cx.mono(rr.center(), &s, 11.0, pal.value(Some(v)));
        }
        Kind::Clock => {
            let rr = xf.rect(comp.bounds()).shrink(xf.s(2.0));
            p.rect(
                rr,
                xf.s(2.0),
                cx.c(pal.body),
                cx.stroke(),
                egui::StrokeKind::Inside,
            );
            let high = matches!(view.state, Some(CompState::Clock(true)));
            let col = if high { pal.one } else { pal.zero };
            let w = rr.width();
            let (x0, y0, y1) = (
                rr.left() + w * 0.18,
                rr.top() + w * 0.3,
                rr.bottom() - w * 0.3,
            );
            let xs = [x0, x0 + w * 0.32, x0 + w * 0.64];
            let wave = vec![
                Pos2::new(x0, y1),
                Pos2::new(xs[0], y0),
                Pos2::new(xs[1], y0),
                Pos2::new(xs[1], y1),
                Pos2::new(xs[2], y1),
                Pos2::new(xs[2], y0),
            ];
            p.add(Shape::line(wave, Stroke::new(xf.s(1.6), cx.c(col))));
            label(&cx, comp, rr);
        }
        Kind::Led => {
            let rr = xf.rect(comp.bounds());
            let on = pv(0).map(|v| v.bit(0));
            let fill = match on {
                Some(Bit::One) => Color32::from_rgb(0xff, 0x40, 0x40),
                Some(Bit::Zero) => Color32::from_rgb(0x50, 0x18, 0x18),
                _ => Color32::from_gray(0x70),
            };
            p.circle(
                rr.center(),
                rr.width() / 2.0 - xf.s(1.0),
                cx.c(fill),
                cx.stroke(),
            );
            if on == Some(Bit::One) {
                p.circle_filled(
                    rr.center(),
                    rr.width() * 0.75,
                    cx.c(Color32::from_rgba_unmultiplied(0xff, 0x40, 0x40, 40)),
                );
            }
            label(&cx, comp, rr);
        }
        Kind::Tunnel => {
            let rr = xf.rect(comp.bounds());
            let tip = xf.pt(comp.loc);
            let t = xf.s(7.0);
            let pts: Vec<Pos2> = match a.facing {
                Dir::East => vec![
                    tip,
                    Pos2::new(rr.right() - t, rr.top()),
                    rr.left_top(),
                    rr.left_bottom(),
                    Pos2::new(rr.right() - t, rr.bottom()),
                ],
                Dir::West => vec![
                    tip,
                    Pos2::new(rr.left() + t, rr.bottom()),
                    rr.right_bottom(),
                    rr.right_top(),
                    Pos2::new(rr.left() + t, rr.top()),
                ],
                Dir::North => vec![
                    tip,
                    Pos2::new(rr.right(), rr.top() + t),
                    rr.right_bottom(),
                    rr.left_bottom(),
                    Pos2::new(rr.left(), rr.top() + t),
                ],
                Dir::South => vec![
                    tip,
                    Pos2::new(rr.left(), rr.bottom() - t),
                    rr.left_top(),
                    rr.right_top(),
                    Pos2::new(rr.right(), rr.bottom() - t),
                ],
            };
            cx.fill_outline(&pts, rr.center());
            let c = match a.facing {
                Dir::East => rr.center() - Vec2::new(t / 2.0, 0.0),
                Dir::West => rr.center() + Vec2::new(t / 2.0, 0.0),
                Dir::North => rr.center() + Vec2::new(0.0, t / 2.0),
                Dir::South => rr.center() - Vec2::new(0.0, t / 2.0),
            };
            cx.text(c, &a.label, 10.0, Align2::CENTER_CENTER);
        }
        Kind::Splitter => {
            let d = a.facing.unit();
            let (dx, dy) = (d.x as f32, d.y as f32);
            let perp = |p: Pt| -> f32 {
                if dx != 0.0 {
                    p.y as f32
                } else {
                    p.x as f32
                }
            };
            let mut lo = 0.0f32;
            let mut hi = 0.0f32;
            for e in 1..=a.fanout {
                let ep = comp.splitter_end(e);
                lo = lo.min(perp(ep));
                hi = hi.max(perp(ep));
                let s = Pt::new(ep.x - d.x * 10, ep.y - d.y * 10);
                cx.line(
                    cx.abs(s.x as f32, s.y as f32),
                    cx.abs(ep.x as f32, ep.y as f32),
                    pal.value(pv(e as usize)),
                    1.6,
                );
                let bits = comp.splitter_bits(e);
                if xf.zoom >= 1.8 && !bits.is_empty() {
                    let txt = bit_range(&bits);
                    let galley = p.layout_no_wrap(
                        txt,
                        FontId::proportional(xf.s(7.0)),
                        cx.c(pal.text.gamma_multiply(0.75)),
                    );
                    // Text sits just "above" the end line, between spine and port.
                    let shape = if dx != 0.0 {
                        let x = if dx > 0.0 {
                            s.x as f32 + 1.5
                        } else {
                            ep.x as f32 + 1.5
                        };
                        egui::epaint::TextShape::new(
                            cx.abs(x, ep.y as f32 - 1.0) - Vec2::new(0.0, galley.size().y),
                            galley,
                            pal.text,
                        )
                    } else {
                        let y = if dy > 0.0 {
                            ep.y as f32 - 1.5
                        } else {
                            s.y as f32 - 1.5
                        };
                        egui::epaint::TextShape::new(
                            cx.abs(ep.x as f32 - 1.0 - 0.0, y) - Vec2::new(galley.size().y, 0.0),
                            galley,
                            pal.text,
                        )
                        .with_angle(-std::f32::consts::FRAC_PI_2)
                    };
                    p.add(shape);
                }
            }
            let (a0, a1) = if dx != 0.0 {
                ((10.0 * dx, lo), (10.0 * dx, hi))
            } else {
                ((lo, 10.0 * dy), (hi, 10.0 * dy))
            };
            cx.line(cx.abs(a0.0, a0.1), cx.abs(a1.0, a1.1), pal.ink, 3.0);
            cx.line(
                cx.abs(0.0, 0.0),
                cx.abs(10.0 * dx, 10.0 * dy),
                pal.value(pv(0)),
                3.0,
            );
        }
        Kind::Ground => {
            let (b0, b1) = (cx.local(0.0, 0.0), cx.local(6.0, 0.0));
            cx.line(b0, b1, pal.ink, 1.6);
            for (i, half) in [7.0f32, 4.5, 2.0].iter().enumerate() {
                let x = 6.0 + i as f32 * 3.5;
                cx.line(cx.local(x, -half), cx.local(x, *half), pal.ink, 1.6);
            }
        }
        Kind::Power => {
            cx.line(cx.local(0.0, 0.0), cx.local(8.0, 0.0), pal.ink, 1.6);
            let pts = [cx.local(8.0, -7.0), cx.local(15.0, 0.0), cx.local(8.0, 7.0)];
            cx.fill_outline(&pts, cx.local(10.0, 0.0));
        }
        Kind::Mux => {
            stubs(&cx, comp, &ports, view, pal);
            let r = comp.offset_bounds().translate(comp.loc);
            let rr = xf.rect(r.expand(-3));
            let lean = xf
                .s(if a.select == 1 { 10.0 } else { 20.0 })
                .min(rr.height().min(rr.width()) / 3.0);
            let pts = match a.facing {
                Dir::East => [
                    rr.left_top(),
                    rr.right_top() + Vec2::new(0.0, lean),
                    rr.right_bottom() - Vec2::new(0.0, lean),
                    rr.left_bottom(),
                ],
                Dir::West => [
                    rr.left_top() + Vec2::new(0.0, lean),
                    rr.right_top(),
                    rr.right_bottom(),
                    rr.left_bottom() - Vec2::new(0.0, lean),
                ],
                Dir::North => [
                    rr.left_top() + Vec2::new(lean, 0.0),
                    rr.right_top() - Vec2::new(lean, 0.0),
                    rr.right_bottom(),
                    rr.left_bottom(),
                ],
                Dir::South => [
                    rr.left_top(),
                    rr.right_top(),
                    rr.right_bottom() - Vec2::new(lean, 0.0),
                    rr.left_bottom() + Vec2::new(lean, 0.0),
                ],
            };
            cx.fill_outline(&pts, rr.center());
            cx.text(rr.center(), "MUX", 8.0, Align2::CENTER_CENTER);
        }
        Kind::Adder => {
            stubs(&cx, comp, &ports, view, pal);
            cx.rect_body(logisim_core::Rect::new(-40, -20, 40, 40));
            cx.text(cx.abs(-20.0, 0.0), "+", 18.0, Align2::CENTER_CENTER);
        }
        Kind::DFlipFlop => {
            let body = if a.classic {
                logisim_core::Rect::new(-30, -10, 30, 40)
            } else {
                logisim_core::Rect::new(0, 0, 40, 60)
            };
            ff_box(
                &cx,
                comp,
                &ports,
                view,
                pal,
                body,
                &["D", "", "Q", "nQ", "R", "S"],
            );
            if let Some(CompState::FlipFlop { q, .. }) = view.state {
                let c = xf.rect(body.translate(comp.loc)).center();
                cx.mono(
                    c,
                    &q.as_char().to_string(),
                    10.0,
                    pal.value(Some(Value::from_bit(*q))),
                );
            }
        }
        Kind::Register => {
            let body = if a.classic {
                logisim_core::Rect::new(-30, -20, 30, 40)
            } else {
                logisim_core::Rect::new(10, 10, 40, 70)
            };
            ff_box(
                &cx,
                comp,
                &ports,
                view,
                pal,
                body,
                &["D", "", "clr", "en", "Q"],
            );
            if let Some(CompState::Register { q, .. }) = view.state {
                let rr = xf.rect(body.translate(comp.loc));
                cx.mono(rr.center(), &q.to_hex_string(), 9.0, pal.text);
            }
            if !a.classic {
                let rr = xf.rect(body.translate(comp.loc));
                cx.text(
                    Pos2::new(rr.center().x, rr.top() + xf.s(7.0)),
                    "REG",
                    7.0,
                    Align2::CENTER_CENTER,
                );
            }
        }
        Kind::Text => {
            let rr = xf.rect(comp.bounds());
            cx.text(rr.center(), &a.text, 11.0, Align2::CENTER_CENTER);
        }
        _ if draw_more(&cx, comp, &ports, view) => {}
        _ => {
            // Foreign / unsupported: dashed placeholder with its name.
            let rr = xf.rect(comp.bounds());
            let dash = Shape::dashed_line(
                &[
                    rr.left_top(),
                    rr.right_top(),
                    rr.right_bottom(),
                    rr.left_bottom(),
                    rr.left_top(),
                ],
                Stroke::new(xf.s(1.2), cx.c(pal.conflict)),
                xf.s(4.0),
                xf.s(3.0),
            );
            p.extend(dash);
            let name = a.foreign.as_ref().map(|f| f.1.as_str()).unwrap_or("?");
            cx.text(rr.center(), name, 8.0, Align2::CENTER_CENTER);
        }
    }

    // Unconnected port markers.
    if alpha >= 1.0 && xf.zoom >= 0.6 && !matches!(comp.kind, Kind::Text) {
        for (i, port) in ports.iter().enumerate() {
            if !view.connected.get(i).copied().unwrap_or(false) {
                let at = xf.pt(comp.loc.add(port.off));
                let col = if port.width > 1 {
                    pal.bus
                } else {
                    pal.value(pv(i))
                };
                p.circle_stroke(
                    at,
                    xf.s(2.2),
                    Stroke::new(xf.s(1.0), col.gamma_multiply(0.8)),
                );
            }
        }
    }
}

fn k_is(c: &Component, k: Kind) -> bool {
    c.kind == k
}

/// Inverse of `rot`, to read a world offset back in local (east-facing) coordinates.
fn rot_inv(d: Dir, x: f32, y: f32) -> (f32, f32) {
    match d {
        Dir::East => (x, y),
        Dir::West => (-x, -y),
        Dir::North => (-y, x),
        Dir::South => (y, -x),
    }
}

/// How far the concave back of an OR-shaped gate sits to the right at height `y`.
fn or_back(y: f32, hh: f32, size: f32) -> f32 {
    let t = (y / hh).clamp(-1.0, 1.0);
    size * 0.15 * (1.0 - t * t)
}

fn bit_range(bits: &[u8]) -> String {
    let lo = *bits.first().unwrap();
    let hi = *bits.last().unwrap();
    if bits.len() == 1 {
        lo.to_string()
    } else if (hi - lo) as usize + 1 == bits.len() {
        format!("{hi}-{lo}")
    } else {
        bits.iter()
            .rev()
            .map(|b| b.to_string())
            .collect::<Vec<_>>()
            .join(",")
    }
}

fn draw_bits(cx: &Ctx, rr: Rect, v: Value, pal: Palette) {
    if v.width == 1 {
        cx.mono(
            rr.center(),
            &v.bit(0).as_char().to_string(),
            12.0,
            pal.value(Some(v)),
        );
        return;
    }
    let (cw, rh) = bit_cell(rr, v.width as usize);
    for i in 0..v.width as usize {
        // LSB at the bottom right, rows of eight.
        let x = rr.right() - cw * ((i % 8) as f32 + 1.0);
        let y = rr.bottom() - rh * ((i / 8) as f32 + 0.5);
        let b = v.bit(i as u8);
        cx.mono(
            Pos2::new(x, y),
            &b.as_char().to_string(),
            10.0,
            pal.value(Some(Value::from_bit(b))),
        );
    }
}

fn bit_cell(rr: Rect, w: usize) -> (f32, f32) {
    let cols = w.min(8);
    let rows = w.div_ceil(8);
    (rr.width() / (cols as f32 + 1.0), rr.height() / rows as f32)
}

/// Bit index under a screen position inside an input pin (for poking).
pub fn pin_bit_at(comp: &Component, xf: Xf, pos: Pos2) -> Option<u8> {
    let rr = xf.rect(comp.bounds());
    if !rr.contains(pos) {
        return None;
    }
    let w = comp.attrs.width as usize;
    if w == 1 {
        return Some(0);
    }
    let (cw, rh) = bit_cell(rr, w);
    let row = ((rr.bottom() - pos.y) / rh).floor().max(0.0) as usize;
    let col = ((rr.right() - pos.x) / cw - 1.0).round().clamp(0.0, 7.0) as usize;
    let bit = row * 8 + col;
    (bit < w).then_some(bit as u8)
}

fn label(cx: &Ctx, comp: &Component, rr: Rect) {
    if comp.attrs.label.is_empty() {
        return;
    }
    let at = Pos2::new(rr.center().x, rr.top() - cx.xf.s(2.0));
    cx.text(at, &comp.attrs.label, 10.0, Align2::CENTER_BOTTOM);
}

/// Lines from ports lying outside a component's body to the body edge.
fn stubs(
    cx: &Ctx,
    comp: &Component,
    ports: &[logisim_core::PortSpec],
    view: &CompView,
    pal: Palette,
) {
    let body = match comp.kind {
        Kind::Mux => comp.offset_bounds().expand(-3),
        Kind::Adder => logisim_core::Rect::new(-40, -20, 40, 40),
        _ => comp.offset_bounds(),
    };
    for (i, pt) in ports.iter().enumerate() {
        let (x, y) = (pt.off.x, pt.off.y);
        let cxp = x.clamp(body.x, body.x + body.w);
        let cyp = y.clamp(body.y, body.y + body.h);
        if (cxp, cyp) != (x, y) {
            let w = if pt.width > 1 { 2.4 } else { 1.6 };
            cx.line(
                cx.abs(x as f32, y as f32),
                cx.abs(cxp as f32, cyp as f32),
                pal.value(view.ports.get(i).copied().flatten()),
                w,
            );
        }
    }
}

fn ff_box(
    cx: &Ctx,
    comp: &Component,
    ports: &[logisim_core::PortSpec],
    view: &CompView,
    pal: Palette,
    body: logisim_core::Rect,
    names: &[&str],
) {
    let a = &comp.attrs;
    for (i, pt) in ports.iter().enumerate() {
        let (x, y) = (pt.off.x, pt.off.y);
        let cxp = x.clamp(body.x, body.x + body.w);
        let cyp = y.clamp(body.y, body.y + body.h);
        if (cxp, cyp) != (x, y) {
            let w = if pt.width > 1 { 2.4 } else { 1.6 };
            cx.line(
                cx.abs(x as f32, y as f32),
                cx.abs(cxp as f32, cyp as f32),
                pal.value(view.ports.get(i).copied().flatten()),
                w,
            );
        }
    }
    cx.rect_body(body);
    for (i, pt) in ports.iter().enumerate() {
        let (x, y) = (
            pt.off.x.clamp(body.x, body.x + body.w),
            pt.off.y.clamp(body.y, body.y + body.h),
        );
        let inward = (
            if x == body.x {
                1.0
            } else if x == body.x + body.w {
                -1.0
            } else {
                0.0
            },
            if y == body.y {
                1.0
            } else if y == body.y + body.h {
                -1.0
            } else {
                0.0
            },
        );
        if pt.name == "clk" {
            // clock triangle on the body edge
            let (ix, iy) = inward;
            let (px, py) = (-iy, ix);
            let base = |s: f32| cx.abs(x as f32 + px * s, y as f32 + py * s);
            let tip = cx.abs(x as f32 + ix * 7.0, y as f32 + iy * 7.0);
            let tri = vec![base(-5.0), tip, base(5.0)];
            cx.p.add(Shape::line(tri, cx.stroke()));
            if a.falling {
                cx.p.circle_stroke(
                    cx.abs(x as f32 - ix * 4.0, y as f32 - iy * 4.0),
                    cx.xf.s(3.0),
                    cx.stroke(),
                );
            }
            continue;
        }
        let name = if names.is_empty() {
            pt.name.as_str()
        } else {
            names.get(i).copied().unwrap_or("")
        };
        if !name.is_empty() && !a.classic {
            let at = cx.abs(x as f32 + inward.0 * 8.0, y as f32 + inward.1 * 7.0);
            if name == "nQ" {
                cx.text(at, "Q", 7.5, Align2::CENTER_CENTER);
                let (hw, up) = (cx.xf.s(2.6), cx.xf.s(5.2));
                cx.p.line_segment(
                    [at + Vec2::new(-hw, -up), at + Vec2::new(hw, -up)],
                    Stroke::new(cx.xf.s(0.8), cx.c(cx.pal.text)),
                );
            } else {
                cx.text(at, name, 7.5, Align2::CENTER_CENTER);
            }
        }
    }
}

/// Draw a wire segment coloured by its value.
pub fn wire(
    p: &egui::Painter,
    xf: Xf,
    a: Pt,
    b: Pt,
    v: Option<Value>,
    conflict: bool,
    pal: Palette,
) {
    let bus = v.map(|v| v.width > 1).unwrap_or(false);
    let col = if conflict { pal.conflict } else { pal.value(v) };
    let w = if bus { 4.0 } else { 2.6 };
    p.line_segment([xf.pt(a), xf.pt(b)], Stroke::new(xf.s(w).max(1.2), col));
}

/// Junction dot.
pub fn junction(p: &egui::Painter, xf: Xf, at: Pt, v: Option<Value>, pal: Palette) {
    let bus = v.map(|v| v.width > 1).unwrap_or(false);
    let r = if bus { 4.5 } else { 3.6 };
    p.circle_filled(xf.pt(at), xf.s(r).max(2.0), pal.value(v));
}

/// Small preview of a component kind for the palette.
pub fn icon(p: &egui::Painter, rect: Rect, kind: Kind, pal: Palette) {
    let mut comp = Component::new(kind, Pt::new(0, 0));
    if kind.is_gate() {
        comp.attrs.size = 30;
    }
    if kind == Kind::Text {
        comp.attrs.text = "Aa".into();
    }
    let b = comp.offset_bounds();
    let zoom = (rect.width() / (b.w.max(10) as f32 + 8.0))
        .min(rect.height() / (b.h.max(10) as f32 + 8.0))
        .min(0.9);
    let c = Pos2::new(b.x as f32 + b.w as f32 / 2.0, b.y as f32 + b.h as f32 / 2.0);
    let xf = Xf {
        origin: rect.center() - Vec2::new(c.x * zoom, c.y * zoom),
        zoom,
    };
    let view = CompView {
        ports: vec![],
        state: None,
        connected: vec![true; 64],
        tick: 0,
        focused: false,
    };
    component(p, xf, &comp, &view, pal, 1.0);
}

// ---------------------------------------------------------------------------
// Components added in milestone 2

/// Segments (a..g) lit for each hex digit, bit 0 = a.
const HEX_SEGS: [u8; 16] = [
    0x3f, 0x06, 0x5b, 0x4f, 0x66, 0x6d, 0x7d, 0x07, 0x7f, 0x6f, 0x77, 0x7c, 0x39, 0x5e, 0x79, 0x71,
];

/// Trapezoid inside `rr`, narrowed by `lean` on the side `narrow` faces.
fn trapezoid(rr: Rect, narrow: Dir, lean: f32) -> [Pos2; 4] {
    match narrow {
        Dir::East => [
            rr.left_top(),
            rr.right_top() + Vec2::new(0.0, lean),
            rr.right_bottom() - Vec2::new(0.0, lean),
            rr.left_bottom(),
        ],
        Dir::West => [
            rr.left_top() + Vec2::new(0.0, lean),
            rr.right_top(),
            rr.right_bottom(),
            rr.left_bottom() - Vec2::new(0.0, lean),
        ],
        Dir::North => [
            rr.left_top() + Vec2::new(lean, 0.0),
            rr.right_top() - Vec2::new(lean, 0.0),
            rr.right_bottom(),
            rr.left_bottom(),
        ],
        Dir::South => [
            rr.left_top(),
            rr.right_top(),
            rr.right_bottom() - Vec2::new(lean, 0.0),
            rr.left_bottom() + Vec2::new(lean, 0.0),
        ],
    }
}

fn opposite(d: Dir) -> Dir {
    match d {
        Dir::East => Dir::West,
        Dir::West => Dir::East,
        Dir::North => Dir::South,
        Dir::South => Dir::North,
    }
}

/// Draw one seven-segment digit inside `rr`; `seg(i)` says whether segment i (a..g, dp) is lit.
fn seven_seg(cx: &Ctx, rr: Rect, seg: impl Fn(usize) -> Option<bool>, dp: bool) {
    let p = cx.p;
    p.rect(
        rr,
        cx.xf.s(2.0),
        cx.c(Color32::from_rgb(0x14, 0x14, 0x14)),
        cx.stroke(),
        egui::StrokeKind::Inside,
    );
    let on = Color32::from_rgb(0xff, 0x30, 0x30);
    let off = Color32::from_rgb(0x3a, 0x16, 0x16);
    let unk = Color32::from_gray(0x55);
    let col = |i: usize| match seg(i) {
        Some(true) => on,
        Some(false) => off,
        None => unk,
    };
    let (l, t) = (rr.left() + rr.width() * 0.22, rr.top() + rr.height() * 0.12);
    let (r, b) = (
        rr.right() - rr.width() * 0.28,
        rr.bottom() - rr.height() * 0.15,
    );
    let m = (t + b) / 2.0;
    let w = cx.xf.s(3.0).max(1.0);
    let segs = [
        (Pos2::new(l, t), Pos2::new(r, t)),
        (Pos2::new(r, t), Pos2::new(r, m)),
        (Pos2::new(r, m), Pos2::new(r, b)),
        (Pos2::new(l, b), Pos2::new(r, b)),
        (Pos2::new(l, m), Pos2::new(l, b)),
        (Pos2::new(l, t), Pos2::new(l, m)),
        (Pos2::new(l, m), Pos2::new(r, m)),
    ];
    for (i, (a, bb)) in segs.iter().enumerate() {
        let shrink = (*bb - *a).normalized() * w * 0.6;
        p.line_segment([*a + shrink, *bb - shrink], Stroke::new(w, cx.c(col(i))));
    }
    if dp {
        p.circle_filled(
            Pos2::new(rr.right() - rr.width() * 0.12, b),
            w * 0.7,
            cx.c(col(7)),
        );
    }
}

fn draw_more(
    cx: &Ctx,
    comp: &Component,
    ports: &[logisim_core::PortSpec],
    view: &CompView,
) -> bool {
    let (p, xf, pal) = (cx.p, cx.xf, cx.pal);
    let a = &comp.attrs;
    let pv = |i: usize| view.ports.get(i).copied().flatten();
    let body = comp.offset_bounds();
    let rr_body = xf.rect(body.translate(comp.loc));
    match comp.kind {
        k if k.is_arith_box() => {
            stubs(cx, comp, ports, view, pal);
            cx.rect_body(logisim_core::Rect::new(-40, -20, 40, 40));
            let sym = match k {
                Kind::Subtractor => "−",
                Kind::Multiplier => "×",
                Kind::Divider => "÷",
                Kind::Negator => "-x",
                Kind::Comparator => "<=>",
                Kind::BitExtender => "ext",
                Kind::Shifter => ["<<", ">>", ">>>", "rol", "ror"][a.shift.min(4) as usize],
                _ => "+",
            };
            let size = if sym.chars().count() > 1 { 11.0 } else { 18.0 };
            cx.text(cx.abs(-20.0, 0.0), sym, size, Align2::CENTER_CENTER);
            if k == Kind::Comparator && xf.zoom >= 0.8 {
                for (y, t) in [(-10.0, ">"), (0.0, "="), (10.0, "<")] {
                    cx.text(cx.abs(-5.0, y), t, 7.0, Align2::CENTER_CENTER);
                }
            }
            if k == Kind::BitExtender && xf.zoom >= 0.8 {
                cx.text(
                    cx.abs(-20.0, 11.0),
                    &format!("{}>{}", a.in_width, a.width),
                    7.0,
                    Align2::CENTER_CENTER,
                );
            }
        }
        Kind::Demux | Kind::Decoder => {
            stubs(cx, comp, ports, view, pal);
            let rr = xf.rect(body.translate(comp.loc).expand(-3));
            let lean = xf.s(10.0).min(rr.height().min(rr.width()) / 3.0);
            // narrow side faces the single input (opposite the outputs)
            let pts = trapezoid(rr, opposite(a.facing), lean);
            cx.fill_outline(&pts, rr.center());
            cx.text(
                rr.center(),
                if comp.kind == Kind::Demux {
                    "DMX"
                } else {
                    "DEC"
                },
                7.0,
                Align2::CENTER_CENTER,
            );
        }
        Kind::PriorityEncoder | Kind::BitSelector => {
            stubs(cx, comp, ports, view, pal);
            let r = if comp.kind == Kind::BitSelector {
                body.expand(-5)
            } else {
                body
            };
            let rr = xf.rect(r.translate(comp.loc));
            p.rect(
                rr,
                xf.s(2.0),
                cx.c(pal.body),
                cx.stroke(),
                egui::StrokeKind::Inside,
            );
            cx.text(
                rr.center(),
                if comp.kind == Kind::PriorityEncoder {
                    "Pri"
                } else {
                    "Sel"
                },
                8.0,
                Align2::CENTER_CENTER,
            );
        }
        Kind::ControlledBuffer | Kind::ControlledInverter => {
            let len = comp.controlled_len() as f32;
            let inv = comp.kind == Kind::ControlledInverter;
            let tip = if inv { -10.0 } else { 0.0 };
            let x0 = -len + 10.0;
            let pts = [cx.local(x0, -9.0), cx.local(tip, 0.0), cx.local(x0, 9.0)];
            cx.fill_outline(&pts, cx.local((tip + x0) / 2.0 - 2.0, 0.0));
            if inv {
                cx.bubble(-5.0, 0.0);
            }
            // input stub and control line
            cx.line(
                cx.local(-len, 0.0),
                cx.local(x0, 0.0),
                pal.value(pv(1)),
                1.6,
            );
            if let Some(en) = ports.get(2) {
                let (lx, ly) = rot_inv(cx.facing, en.off.x as f32, en.off.y as f32);
                cx.line(
                    cx.local(lx, ly),
                    cx.local(lx, ly * 0.45),
                    pal.value(pv(2)),
                    1.6,
                );
            }
        }
        k if k.is_flip_flop() => {
            let body = if a.classic {
                logisim_core::Rect::new(-30, -10, 30, 40)
            } else {
                logisim_core::Rect::new(0, 0, 40, 60)
            };
            ff_box(cx, comp, ports, view, pal, body, &[]);
            if let Some(CompState::FlipFlop { q, .. }) = view.state {
                let c = xf.rect(body.translate(comp.loc)).center();
                cx.mono(
                    c,
                    &q.as_char().to_string(),
                    10.0,
                    pal.value(Some(Value::from_bit(*q))),
                );
            }
        }
        Kind::Counter => {
            ff_box(cx, comp, ports, view, pal, body, &[]);
            if let Some(CompState::Counter { q, .. }) = view.state {
                cx.mono(rr_body.center(), &q.to_hex_string(), 10.0, pal.text);
            }
            cx.text(
                Pos2::new(rr_body.center().x, rr_body.top() + xf.s(7.0)),
                &format!("CTR {:x}", a.max),
                6.5,
                Align2::CENTER_CENTER,
            );
        }
        Kind::Rom | Kind::Ram => {
            ff_box(cx, comp, ports, view, pal, body, &[]);
            let title = format!(
                "{} {}×{}",
                if comp.kind == Kind::Rom { "ROM" } else { "RAM" },
                1u64 << a.addr_width,
                a.width
            );
            cx.text(
                Pos2::new(rr_body.center().x, rr_body.top() + xf.s(9.0)),
                &title,
                9.0,
                Align2::CENTER_CENTER,
            );
            // a few words of contents
            let mem = match view.state {
                Some(CompState::Ram { mem, .. }) => Some(mem),
                _ if comp.kind == Kind::Rom => Some(&*a.contents),
                _ => None,
            };
            if let Some(mem) = mem {
                if xf.zoom >= 0.7 {
                    let digits = (a.width as usize).div_ceil(4);
                    let per_row = (16 / digits.max(1)).clamp(1, 4);
                    let addr = pv(0).and_then(|v| v.to_u64()).unwrap_or(0);
                    let start = addr / per_row as u64 * per_row as u64;
                    let start = start.saturating_sub(per_row as u64);
                    let n = 1u64 << a.addr_width;
                    for row in 0..3u64 {
                        let base = start + row * per_row as u64;
                        if base >= n {
                            break;
                        }
                        let mut line =
                            format!("{:0w$x}", base, w = (a.addr_width as usize).div_ceil(4));
                        for c in 0..per_row as u64 {
                            if base + c < n {
                                line.push(' ');
                                line.push_str(&format!("{:0w$x}", mem.get(base + c), w = digits));
                            }
                        }
                        let hot = (base..base + per_row as u64).contains(&addr);
                        let at = Pos2::new(
                            rr_body.center().x,
                            rr_body.top() + xf.s(26.0 + 12.0 * row as f32),
                        );
                        cx.mono(at, &line, 8.5, if hot { pal.select } else { pal.text });
                    }
                }
            }
        }
        Kind::Subcircuit => {
            let Some(shape) = &a.sub else { return false };
            let map = |q: Pt| a.facing.rotate(shape.anchor_facing.unrotate(q));
            stubs(cx, comp, ports, view, pal);
            if shape.shapes.is_empty() {
                p.rect(
                    rr_body,
                    xf.s(2.0),
                    cx.c(pal.body),
                    cx.stroke(),
                    egui::StrokeKind::Inside,
                );
            } else {
                for s in &shape.shapes {
                    match s {
                        AppearShape::Rect { r, filled } | AppearShape::Ellipse { r, filled } => {
                            let r0 = map(Pt::new(r.x, r.y));
                            let r1 = map(Pt::new(r.x + r.w, r.y + r.h));
                            let rr =
                                xf.rect(logisim_core::Rect::from_pts(r0, r1).translate(comp.loc));
                            let fill = if *filled {
                                cx.c(pal.ink)
                            } else {
                                cx.c(pal.body)
                            };
                            if matches!(s, AppearShape::Rect { .. }) {
                                p.rect(rr, 0.0, fill, cx.stroke(), egui::StrokeKind::Inside);
                            } else {
                                p.add(Shape::ellipse_filled(rr.center(), rr.size() / 2.0, fill));
                                p.add(Shape::ellipse_stroke(
                                    rr.center(),
                                    rr.size() / 2.0,
                                    cx.stroke(),
                                ));
                            }
                        }
                        AppearShape::Poly { pts, closed } => {
                            let mut v: Vec<Pos2> =
                                pts.iter().map(|&q| xf.pt(comp.loc.add(map(q)))).collect();
                            if *closed && !v.is_empty() {
                                v.push(v[0]);
                            }
                            p.add(Shape::line(v, cx.stroke()));
                        }
                        AppearShape::Text { at, text } => {
                            cx.text(
                                xf.pt(comp.loc.add(map(*at))),
                                text,
                                10.0,
                                Align2::CENTER_CENTER,
                            );
                        }
                    }
                }
            }
            if shape.shapes.is_empty() {
                // port labels just inside the body
                if xf.zoom >= 0.8 {
                    for (i, sp) in shape.ports.iter().enumerate() {
                        if sp.label.is_empty() {
                            continue;
                        }
                        let off = ports.get(i).map(|q| q.off).unwrap_or(map(sp.off));
                        let at = xf.pt(comp.loc.add(off));
                        let q = at.clamp(rr_body.min, rr_body.max);
                        // inward direction from the nearest body edge
                        let d = [
                            (
                                q.x - rr_body.left(),
                                Vec2::new(1.0, 0.0),
                                Align2::LEFT_CENTER,
                            ),
                            (
                                rr_body.right() - q.x,
                                Vec2::new(-1.0, 0.0),
                                Align2::RIGHT_CENTER,
                            ),
                            (q.y - rr_body.top(), Vec2::new(0.0, 1.0), Align2::CENTER_TOP),
                            (
                                rr_body.bottom() - q.y,
                                Vec2::new(0.0, -1.0),
                                Align2::CENTER_BOTTOM,
                            ),
                        ];
                        let (_, dir, align) = d
                            .iter()
                            .copied()
                            .min_by(|x, y| x.0.total_cmp(&y.0))
                            .unwrap();
                        let at = q;
                        cx.text(at + dir * xf.s(3.0), &sp.label, 7.5, align);
                    }
                }
                let name_at = Pos2::new(rr_body.center().x, rr_body.bottom() - xf.s(7.0));
                let at = if rr_body.height() > xf.s(30.0) {
                    name_at
                } else {
                    rr_body.center()
                };
                cx.text(at, &a.circuit, 8.5, Align2::CENTER_CENTER);
            }
        }
        Kind::Button => {
            let pressed = matches!(view.state, Some(CompState::Button(true)));
            let rr = rr_body.shrink(xf.s(2.0));
            let off = if pressed { xf.s(2.0) } else { 0.0 };
            if !pressed {
                p.rect_filled(
                    rr.translate(Vec2::splat(xf.s(2.0))),
                    xf.s(2.0),
                    cx.c(pal.grid),
                );
            }
            p.rect(
                rr.translate(Vec2::splat(off)),
                xf.s(2.0),
                cx.c(if pressed {
                    pal.one.gamma_multiply(0.6)
                } else {
                    pal.body
                }),
                cx.stroke(),
                egui::StrokeKind::Inside,
            );
            label(cx, comp, rr_body);
        }
        Kind::DipSwitch => {
            p.rect(
                rr_body,
                xf.s(2.0),
                cx.c(Color32::from_rgb(0x2a, 0x55, 0xb0)),
                cx.stroke(),
                egui::StrokeKind::Inside,
            );
            let bits = match view.state {
                Some(CompState::Dip(b)) => *b,
                _ => 0,
            };
            for (i, sp) in dip_switch_rects(comp, xf).into_iter().enumerate() {
                p.rect_filled(sp, xf.s(1.0), cx.c(Color32::from_gray(0xee)));
                let on = (bits >> i) & 1 == 1;
                let knob = if matches!(a.facing, Dir::North | Dir::South) {
                    let h = sp.height() / 2.0;
                    let top = if on == (a.facing == Dir::North) {
                        sp.top()
                    } else {
                        sp.top() + h
                    };
                    Rect::from_min_size(Pos2::new(sp.left(), top), Vec2::new(sp.width(), h))
                } else {
                    let w = sp.width() / 2.0;
                    let left = if on == (a.facing == Dir::West) {
                        sp.left()
                    } else {
                        sp.left() + w
                    };
                    Rect::from_min_size(Pos2::new(left, sp.top()), Vec2::new(w, sp.height()))
                };
                p.rect_filled(knob, xf.s(1.0), cx.c(Color32::from_gray(0x30)));
            }
            let _ = ports;
        }
        Kind::SevenSegment => {
            let rr = xf.rect(logisim_core::Rect::new(0, 0, 30, 60).translate(comp.loc));
            let active_low = a.active_low;
            let lit = |v: Option<Value>| -> Option<bool> {
                match v.map(|v| v.bit(0)) {
                    Some(Bit::One) => Some(!active_low),
                    Some(Bit::Zero) => Some(active_low),
                    _ => None,
                }
            };
            if a.bus_input {
                let v = pv(0);
                seven_seg(
                    cx,
                    rr,
                    |i| v.and_then(|v| lit(Some(Value::from_bit(v.bit(i as u8))))),
                    a.dp,
                );
            } else {
                seven_seg(cx, rr, |i| lit(pv(i)), a.dp);
            }
        }
        Kind::HexDigit => {
            let rr = xf.rect(
                logisim_core::Rect::new(-15, -60, 40, 60)
                    .translate(comp.loc)
                    .expand(-1),
            );
            let v = pv(0).and_then(|v| v.to_u64());
            let dp = pv(1).map(|v| v.bit(0) == Bit::One);
            seven_seg(
                cx,
                rr,
                |i| {
                    if i == 7 {
                        dp
                    } else {
                        v.map(|n| (HEX_SEGS[(n & 15) as usize] >> i) & 1 == 1)
                    }
                },
                a.dp,
            );
        }
        Kind::ShiftRegister => {
            ff_box(cx, comp, ports, view, pal, body, &[]);
            let len = a.length.max(1) as usize;
            cx.text(
                Pos2::new(rr_body.center().x, rr_body.top() + xf.s(7.0)),
                &format!("SRG{len}"),
                if a.classic { 6.0 } else { 8.0 },
                Align2::CENTER_CENTER,
            );
            if let Some(CompState::ShiftReg { vals, pos, .. }) = view.state {
                let n = vals.len();
                // stage i (0 = next to the input) is the (len-1-i)-th from the output end
                let stage = |i: usize| vals[(*pos + n - 1 - i) % n];
                if a.classic {
                    if a.width <= 4 && xf.zoom >= 0.8 {
                        for i in 0..n {
                            let at = cx.abs(20.0 + 10.0 * i as f32, 0.0);
                            cx.mono(at, &stage(i).to_hex_string(), 7.0, pal.text);
                        }
                    }
                } else {
                    for i in 0..n {
                        let y = 80.0 + 20.0 * i as f32 + if i == 0 { 0.0 } else { 0.0 };
                        let at = cx.abs(70.0, y + 10.0);
                        cx.mono(
                            at,
                            &stage(i).to_hex_string(),
                            9.0,
                            pal.value(Some(stage(i))),
                        );
                    }
                }
            }
        }
        Kind::Random => {
            ff_box(cx, comp, ports, view, pal, body, &[]);
            cx.text(
                Pos2::new(rr_body.center().x, rr_body.top() + xf.s(7.0)),
                "RNG",
                7.0,
                Align2::CENTER_CENTER,
            );
            if let Some(v) = pv(0) {
                cx.mono(rr_body.center(), &v.to_hex_string(), 9.0, pal.text);
            }
        }
        Kind::Keyboard => {
            p.rect(
                rr_body,
                xf.s(3.0),
                cx.c(pal.body),
                cx.stroke(),
                egui::StrokeKind::Inside,
            );
            if view.focused {
                p.rect_stroke(
                    rr_body.expand(xf.s(2.0)),
                    xf.s(4.0),
                    Stroke::new(2.0_f32, cx.c(pal.select)),
                    egui::StrokeKind::Outside,
                );
            }
            let text: String = match view.state {
                Some(CompState::Keyboard { buf, .. }) => buf
                    .iter()
                    .map(|&b| match b {
                        b'\n' => '¶',
                        8 => '‹',
                        c if c < 0x20 => '·',
                        c => c as char,
                    })
                    .collect(),
                _ => String::new(),
            };
            let shown = if text.is_empty() {
                if view.focused {
                    "type here…".to_string()
                } else {
                    String::new()
                }
            } else {
                // as much of the start of the buffer as fits
                let fit = ((rr_body.width() - xf.s(16.0)) / xf.s(7.0)).max(1.0) as usize;
                text.chars().take(fit).collect()
            };
            if xf.zoom * 10.0 >= 4.0 {
                p.text(
                    Pos2::new(rr_body.left() + xf.s(6.0), rr_body.center().y),
                    Align2::LEFT_CENTER,
                    shown,
                    FontId::monospace(xf.s(10.0)),
                    cx.c(if text.is_empty() {
                        pal.ink.gamma_multiply(0.4)
                    } else {
                        pal.text
                    }),
                );
            }
            stubs(cx, comp, ports, view, pal);
        }
        Kind::Tty => {
            p.rect(
                rr_body,
                xf.s(5.0),
                cx.c(Color32::from_rgb(0x10, 0x16, 0x12)),
                cx.stroke(),
                egui::StrokeKind::Inside,
            );
            let rows = a.rows.max(1) as usize;
            let (lines, (crow, ccol)) = match view.state {
                Some(st) => st.tty_lines(rows),
                None => (vec![String::new(); rows], (0, 0)),
            };
            let green = Color32::from_rgb(0x6c, 0xf0, 0x8c);
            let size = xf.s(11.0);
            if size >= 4.0 {
                let x0 = rr_body.left() + xf.s(6.0);
                for (r, line) in lines.iter().enumerate() {
                    let y = rr_body.top() + xf.s(6.0 + 15.0 * r as f32 + 7.5);
                    p.text(
                        Pos2::new(x0, y),
                        Align2::LEFT_CENTER,
                        line,
                        FontId::monospace(size),
                        cx.c(green),
                    );
                }
                // cursor
                let cx0 = x0 + xf.s(7.0 * ccol as f32);
                let cy = rr_body.top() + xf.s(6.0 + 15.0 * crow as f32);
                p.rect_filled(
                    Rect::from_min_size(
                        Pos2::new(cx0, cy + xf.s(2.0)),
                        Vec2::new(xf.s(6.0), xf.s(11.0)),
                    ),
                    0.0,
                    cx.c(green.gamma_multiply(0.5)),
                );
            }
            stubs(cx, comp, ports, view, pal);
        }
        Kind::LedMatrix => {
            let (rows, cols) = (a.rows.max(1) as usize, a.cols.max(1) as usize);
            p.rect_filled(rr_body, xf.s(1.0), cx.c(Color32::from_gray(0x18)));
            for r in 0..rows {
                for c in 0..cols {
                    let bit = view
                        .state
                        .map(|st| st.matrix_cell(r * cols + c, view.tick))
                        .unwrap_or(Bit::Z);
                    let col = match bit {
                        Bit::One => Color32::from_rgb(0x3d, 0xf0, 0x5a),
                        Bit::Zero => Color32::from_gray(0x50),
                        Bit::X => Color32::from_rgb(0xd0, 0x40, 0x40),
                        Bit::Z => Color32::from_gray(0x38),
                    };
                    let cell = Rect::from_min_size(
                        rr_body.min + Vec2::new(xf.s(10.0 * c as f32), xf.s(10.0 * r as f32)),
                        Vec2::splat(xf.s(10.0)),
                    );
                    match a.dot_shape {
                        0 => {
                            p.circle_filled(cell.center(), xf.s(4.0), cx.c(col));
                        }
                        2 => {
                            p.rect_filled(cell.shrink(xf.s(2.0)), 0.0, cx.c(col));
                        }
                        _ => {
                            p.rect_filled(cell.shrink(xf.s(0.5)), 0.0, cx.c(col));
                        }
                    }
                }
            }
            p.rect_stroke(rr_body, xf.s(1.0), cx.stroke(), egui::StrokeKind::Inside);
            label(cx, comp, rr_body);
        }
        _ => return false,
    }
    true
}

/// Screen rectangles of the switches of a DIP switch, in switch order.
pub fn dip_switch_rects(comp: &Component, xf: Xf) -> Vec<Rect> {
    comp.ports()
        .iter()
        .map(|pt| {
            // each switch sits beside its port, inside the body
            let at = comp.loc.add(pt.off);
            let (dx, dy) = match comp.attrs.facing {
                Dir::North => (0, 1),
                Dir::South => (0, -1),
                Dir::East => (-1, 0),
                Dir::West => (1, 0),
            };
            let c = Pt::new(at.x + dx * 20, at.y + dy * 20);
            let (w, h) = if dx == 0 { (6, 22) } else { (22, 6) };
            Rect::from_center_size(xf.pt(c), Vec2::new(xf.s(w as f32), xf.s(h as f32)))
        })
        .collect()
}
