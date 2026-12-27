//! Export a circuit drawing as SVG or PNG.
//!
//! The circuit is drawn with the same code as the editor canvas into an off-screen
//! egui context; the resulting shapes are converted to SVG, which resvg rasterises
//! for PNG output (using egui's built-in fonts, so the result looks the same on
//! every machine).

use crate::draw::{self, CompView, Palette, Xf};
use eframe::egui::{
    self, epaint::ColorMode, Color32, LayerId, Pos2, Rect, Shape, Stroke, StrokeKind, Vec2,
};
use logisim_core::{Netlist, Project, Pt, Simulator};
use std::fmt::Write as _;
use std::path::Path;

/// Border around the drawing, in circuit units.
const MARGIN: i32 = 10;

/// What to draw: one circuit instance of a running simulation.
pub struct Scene<'a> {
    pub project: &'a Project,
    pub circuit: usize,
    pub sim: &'a Simulator,
    pub inst: u32,
    pub nl: &'a Netlist,
    pub junctions: &'a [Pt],
}

/// Draw the scene with the editor's painter code and return the shapes plus the
/// image size (circuit units; 1 unit = 1 SVG pixel).
fn shapes(scene: &Scene, pal: Palette) -> Option<(Vec<Shape>, Vec2)> {
    let c = &scene.project.circuits[scene.circuit];
    let b = c.bounds()?.expand(MARGIN);
    let size = Vec2::new(b.w as f32, b.h as f32);
    let xf = Xf {
        origin: Pos2::new(-b.x as f32, -b.y as f32),
        zoom: 1.0,
    };
    let ctx = egui::Context::default();
    let input = egui::RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size.max(Vec2::splat(64.0)))),
        ..Default::default()
    };
    // fonts are ready from the first pass on
    let out = ctx.run(input, |ctx| {
        let p = egui::Painter::new(ctx.clone(), LayerId::background(), Rect::EVERYTHING);
        let sim = scene.sim;
        for (i, w) in c.wires.iter().enumerate() {
            let bundle = scene
                .nl
                .wire_bundle
                .get(i)
                .and_then(|&bi| scene.nl.bundles.get(bi as usize).map(|bd| (bi, bd)));
            let v = bundle
                .filter(|(_, bd)| bd.width > 0)
                .map(|(bi, _)| sim.bundle_value_in(scene.inst, bi));
            let conflict = bundle.map(|(_, bd)| bd.width_conflict).unwrap_or(false);
            draw::wire(&p, xf, w.a, w.b, v, conflict, pal);
        }
        for pt in scene.junctions {
            let v = scene
                .nl
                .point_bundle
                .get(pt)
                .map(|&bi| sim.bundle_value_in(scene.inst, bi));
            draw::junction(&p, xf, *pt, v, pal);
        }
        for (i, comp) in c.components.iter().enumerate() {
            let view = CompView {
                ports: (0..scene.nl.ports.get(i).map(|v| v.len()).unwrap_or(0))
                    .map(|pi| Some(sim.port_value_in(scene.inst, i, pi)))
                    .collect(),
                state: Some(sim.state_in(scene.inst, i)),
                connected: scene
                    .nl
                    .ports
                    .get(i)
                    .map(|v| v.iter().map(|pc| pc.connected).collect())
                    .unwrap_or_default(),
                tick: sim.ticks,
                focused: false,
            };
            draw::component(&p, xf, comp, &view, pal, 1.0);
        }
    });
    let shapes = out.shapes.into_iter().map(|s| s.shape).collect();
    Some((shapes, size))
}

fn color(c: Color32) -> Option<(String, f32)> {
    let [r, g, b, a] = c.to_srgba_unmultiplied();
    (a > 0).then(|| (format!("#{r:02x}{g:02x}{b:02x}"), a as f32 / 255.0))
}

fn fill_attr(c: Color32) -> String {
    match color(c) {
        None => "fill=\"none\"".into(),
        Some((h, a)) if a >= 1.0 => format!("fill=\"{h}\""),
        Some((h, a)) => format!("fill=\"{h}\" fill-opacity=\"{a:.3}\""),
    }
}

fn stroke_attr(s: Stroke) -> String {
    match color(s.color) {
        Some((h, a)) if s.width > 0.0 => {
            let mut t = format!("stroke=\"{h}\" stroke-width=\"{}\"", num(s.width));
            if a < 1.0 {
                let _ = write!(t, " stroke-opacity=\"{a:.3}\"");
            }
            t
        }
        _ => String::new(),
    }
}

fn num(v: f32) -> String {
    let r = (v * 100.0).round() / 100.0;
    if r == r.trunc() {
        format!("{}", r as i64)
    } else {
        format!("{r}")
    }
}

fn esc(c: char, out: &mut String) {
    match c {
        '&' => out.push_str("&amp;"),
        '<' => out.push_str("&lt;"),
        '>' => out.push_str("&gt;"),
        '"' => out.push_str("&quot;"),
        _ => out.push(c),
    }
}

fn points(pts: &[Pos2]) -> String {
    let mut s = String::new();
    for (i, p) in pts.iter().enumerate() {
        if i > 0 {
            s.push(' ');
        }
        let _ = write!(s, "{},{}", num(p.x), num(p.y));
    }
    s
}

fn emit(shape: &Shape, out: &mut String) {
    match shape {
        Shape::Noop | Shape::Callback(_) => {}
        Shape::Vec(v) => v.iter().for_each(|s| emit(s, out)),
        Shape::LineSegment {
            points: [a, b],
            stroke,
        } => {
            let st = stroke_attr(*stroke);
            if !st.is_empty() {
                let _ = writeln!(
                    out,
                    "<line x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\" {st} stroke-linecap=\"round\"/>",
                    num(a.x),
                    num(a.y),
                    num(b.x),
                    num(b.y)
                );
            }
        }
        Shape::Path(p) => {
            if p.points.len() < 2 {
                return;
            }
            let col = match p.stroke.color {
                ColorMode::Solid(c) => c,
                ColorMode::UV(_) => Color32::GRAY,
            };
            let st = stroke_attr(Stroke::new(p.stroke.width, col));
            let tag = if p.closed { "polygon" } else { "polyline" };
            let fill = if p.closed {
                fill_attr(p.fill)
            } else {
                "fill=\"none\"".into()
            };
            let _ = writeln!(
                out,
                "<{tag} points=\"{}\" {fill} {st} stroke-linejoin=\"round\"/>",
                points(&p.points)
            );
        }
        Shape::Circle(c) => {
            let _ = writeln!(
                out,
                "<circle cx=\"{}\" cy=\"{}\" r=\"{}\" {} {}/>",
                num(c.center.x),
                num(c.center.y),
                num(c.radius),
                fill_attr(c.fill),
                stroke_attr(c.stroke)
            );
        }
        Shape::Ellipse(e) => {
            let _ = writeln!(
                out,
                "<ellipse cx=\"{}\" cy=\"{}\" rx=\"{}\" ry=\"{}\" {} {}/>",
                num(e.center.x),
                num(e.center.y),
                num(e.radius.x),
                num(e.radius.y),
                fill_attr(e.fill),
                stroke_attr(e.stroke)
            );
        }
        Shape::Rect(r) => {
            let w = r.stroke.width;
            let rr = match r.stroke_kind {
                StrokeKind::Inside => r.rect.shrink(w / 2.0),
                StrokeKind::Middle => r.rect,
                StrokeKind::Outside => r.rect.expand(w / 2.0),
            };
            let rad = r.corner_radius.average();
            let _ = writeln!(
                out,
                "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\"{} {} {}/>",
                num(rr.min.x),
                num(rr.min.y),
                num(rr.width().max(0.0)),
                num(rr.height().max(0.0)),
                if rad > 0.0 {
                    format!(" rx=\"{}\"", num(rad))
                } else {
                    String::new()
                },
                fill_attr(r.fill),
                stroke_attr(r.stroke)
            );
        }
        Shape::Text(t) => {
            let g = &t.galley;
            for row in &g.rows {
                // one <text> per run of glyphs with the same format
                let mut i = 0;
                while i < row.glyphs.len() {
                    let sec = row.glyphs[i].section_index;
                    let mut j = i;
                    while j < row.glyphs.len() && row.glyphs[j].section_index == sec {
                        j += 1;
                    }
                    let run = &row.glyphs[i..j];
                    i = j;
                    if run.iter().all(|gl| gl.chr.is_whitespace()) {
                        continue;
                    }
                    let fmt = &g.job.sections[sec as usize].format;
                    let col =
                        t.override_text_color
                            .unwrap_or(if fmt.color == Color32::PLACEHOLDER {
                                t.fallback_color
                            } else {
                                fmt.color
                            });
                    let mono = fmt.font_id.family == egui::FontFamily::Monospace;
                    // egui sizes fonts by ascent - descent; SVG by the em square
                    let em = fmt.font_id.size
                        * if mono {
                            2048.0 / 2384.0
                        } else {
                            1000.0 / 1121.0
                        };
                    let family = if mono {
                        "Hack, Consolas, 'DejaVu Sans Mono', monospace"
                    } else {
                        "'Ubuntu Light', Ubuntu, 'Segoe UI', Arial, sans-serif"
                    };
                    let xs: Vec<String> = run.iter().map(|gl| num(t.pos.x + gl.pos.x)).collect();
                    let y = t.pos.y + run[0].pos.y;
                    let mut text = String::new();
                    for gl in run {
                        esc(gl.chr, &mut text);
                    }
                    let _ = writeln!(
                        out,
                        "<text x=\"{}\" y=\"{}\" font-family=\"{family}\" font-size=\"{}\" {} xml:space=\"preserve\">{text}</text>",
                        xs.join(" "),
                        num(y),
                        num(em),
                        fill_attr(col)
                    );
                }
            }
        }
        Shape::Mesh(m) => {
            for tri in m.indices.chunks_exact(3) {
                let v: Vec<_> = tri.iter().map(|&k| m.vertices[k as usize]).collect();
                let pts: Vec<Pos2> = v.iter().map(|v| v.pos).collect();
                let _ = writeln!(
                    out,
                    "<polygon points=\"{}\" {}/>",
                    points(&pts),
                    fill_attr(v[0].color)
                );
            }
        }
        Shape::QuadraticBezier(q) => {
            let [a, b, c] = q.points;
            let col = match q.stroke.color {
                ColorMode::Solid(c) => c,
                ColorMode::UV(_) => Color32::GRAY,
            };
            let _ = writeln!(
                out,
                "<path d=\"M{},{} Q{},{} {},{}{}\" {} {}/>",
                num(a.x),
                num(a.y),
                num(b.x),
                num(b.y),
                num(c.x),
                num(c.y),
                if q.closed { " Z" } else { "" },
                if q.closed {
                    fill_attr(q.fill)
                } else {
                    "fill=\"none\"".into()
                },
                stroke_attr(Stroke::new(q.stroke.width, col))
            );
        }
        Shape::CubicBezier(q) => {
            let [a, b, c, d] = q.points;
            let col = match q.stroke.color {
                ColorMode::Solid(c) => c,
                ColorMode::UV(_) => Color32::GRAY,
            };
            let _ = writeln!(
                out,
                "<path d=\"M{},{} C{},{} {},{} {},{}{}\" {} {}/>",
                num(a.x),
                num(a.y),
                num(b.x),
                num(b.y),
                num(c.x),
                num(c.y),
                num(d.x),
                num(d.y),
                if q.closed { " Z" } else { "" },
                if q.closed {
                    fill_attr(q.fill)
                } else {
                    "fill=\"none\"".into()
                },
                stroke_attr(Stroke::new(q.stroke.width, col))
            );
        }
    }
}

/// The circuit as an SVG document.
pub fn svg(scene: &Scene, pal: Palette) -> Result<String, String> {
    let (shapes, size) = shapes(scene, pal).ok_or("the circuit is empty")?;
    let mut out = String::new();
    let _ = writeln!(
        out,
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{w}\" height=\"{h}\" viewBox=\"0 0 {w} {h}\">",
        w = size.x,
        h = size.y
    );
    let _ = writeln!(
        out,
        "<rect width=\"100%\" height=\"100%\" {}/>",
        fill_attr(pal.bg)
    );
    for s in &shapes {
        emit(s, &mut out);
    }
    out.push_str("</svg>\n");
    Ok(out)
}

/// Rasterise an SVG made by [`svg`] at `scale` pixels per circuit unit.
pub fn png(svg: &str, scale: f32) -> Result<Vec<u8>, String> {
    let mut opt = resvg::usvg::Options::default();
    let db = opt.fontdb_mut();
    for data in egui::FontDefinitions::default().font_data.values() {
        db.load_font_data(data.font.to_vec());
    }
    db.set_sans_serif_family("Ubuntu Light");
    db.set_monospace_family("Hack");
    let tree = resvg::usvg::Tree::from_str(svg, &opt).map_err(|e| e.to_string())?;
    let size = tree.size();
    let scale = scale.clamp(0.1, 16.0);
    let (w, h) = (
        (size.width() * scale).ceil() as u32,
        (size.height() * scale).ceil() as u32,
    );
    if w as u64 * h as u64 > 400_000_000 {
        return Err(format!(
            "the image would be {w}×{h} pixels; use a smaller scale"
        ));
    }
    let mut pixmap =
        resvg::tiny_skia::Pixmap::new(w.max(1), h.max(1)).ok_or("could not allocate the image")?;
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );
    pixmap.encode_png().map_err(|e| e.to_string())
}

/// Write the scene to `path`: PNG if the name ends in .png, otherwise SVG.
pub fn write(scene: &Scene, pal: Palette, path: &Path, scale: f32) -> Result<(), String> {
    let doc = svg(scene, pal)?;
    let is_png = path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("png"));
    let bytes = if is_png {
        png(&doc, scale)?
    } else {
        doc.into_bytes()
    };
    std::fs::write(path, bytes).map_err(|e| format!("{}: {e}", path.display()))
}

/// Headless export from the command line: load, simulate to a stable state, write.
pub fn export_file(
    file: &Path,
    circuit: Option<&str>,
    out: &Path,
    scale: f32,
) -> Result<(), String> {
    let xml = std::fs::read_to_string(file).map_err(|e| format!("{}: {e}", file.display()))?;
    let (project, _) = logisim_circ::load(&xml).map_err(|e| format!("{}: {e}", file.display()))?;
    let ci = match circuit {
        None => project.main.min(project.circuits.len().saturating_sub(1)),
        Some(n) => project
            .circuit_index(n)
            .ok_or_else(|| format!("no circuit named {n}"))?,
    };
    let sim = Simulator::new(&project, ci);
    let nl = sim.design().netlists[ci].clone();
    let junctions = crate::app::junction_points(&project.circuits[ci]);
    let scene = Scene {
        project: &project,
        circuit: ci,
        sim: &sim,
        inst: 0,
        nl: &nl,
        junctions: &junctions,
    };
    write(&scene, Palette::light(), out, scale)
}
