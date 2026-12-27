//! Timing diagram: records chosen signals of the simulated circuit at every clock
//! tick or input change, draws them as waveforms, and exports VCD.

use eframe::egui::{self, Align2, Color32, FontId, Pos2, Rect, Sense, Stroke, Vec2};
use logisim_core::{Kind, Project, Pt, Simulator, Value};
use std::fmt::Write as _;

/// Oldest samples are dropped beyond this many.
const MAX_SAMPLES: usize = 200_000;

#[derive(Clone)]
pub struct Signal {
    pub name: String,
    kind: Kind,
    loc: Pt,
    /// Cached component index in the root circuit (checked against kind and loc).
    idx: usize,
    pub width: u8,
    /// Value changes: (sample index, value).
    changes: Vec<(u32, Value)>,
}

impl Signal {
    fn value_at(&self, s: u32) -> Option<Value> {
        let i = self.changes.partition_point(|c| c.0 <= s);
        (i > 0).then(|| self.changes[i - 1].1)
    }
}

pub struct Waveform {
    pub root: usize,
    pub signals: Vec<Signal>,
    /// Simulator tick number of each sample.
    ticks: Vec<u64>,
    /// Index of the first kept sample (older ones were dropped).
    first: u32,
    pub recording: bool,
    last: Option<(u64, u64)>,
    /// Pixels per sample.
    zoom: f32,
    follow: bool,
    pub status: Option<String>,
}

/// Signals that can be shown: labelled pins, clocks, probes and tunnels (one per label).
fn candidates(project: &Project, root: usize) -> Vec<Signal> {
    let c = &project.circuits[root];
    let mut out: Vec<Signal> = vec![];
    for (i, k) in c.components.iter().enumerate() {
        let ok = matches!(k.kind, Kind::Pin | Kind::Clock | Kind::Probe | Kind::Tunnel);
        if !ok || (k.kind == Kind::Tunnel && k.attrs.label.is_empty()) {
            continue;
        }
        let name = if k.attrs.label.is_empty() {
            format!(
                "{}@{},{}",
                k.kind.display_name().to_lowercase(),
                k.loc.x,
                k.loc.y
            )
        } else {
            k.attrs.label.clone()
        };
        if out.iter().any(|s| s.name == name) {
            continue;
        }
        let width = if k.kind == Kind::Clock {
            1
        } else {
            k.attrs.width
        };
        out.push(Signal {
            name,
            kind: k.kind,
            loc: k.loc,
            idx: i,
            width,
            changes: vec![],
        });
    }
    // inputs first, then the rest; top to bottom
    let rank = |s: &Signal| match s.kind {
        Kind::Clock => 0,
        Kind::Pin if !c.components[s.idx].attrs.output => 1,
        Kind::Pin => 2,
        _ => 3,
    };
    out.sort_by_key(|s| (rank(s), s.loc.y, s.loc.x));
    out
}

impl Waveform {
    pub fn new(project: &Project, root: usize) -> Waveform {
        let mut signals = candidates(project, root);
        // by default: pins and clocks, but not every tunnel
        if signals.iter().any(|s| s.kind != Kind::Tunnel) {
            signals.retain(|s| s.kind != Kind::Tunnel);
        }
        signals.truncate(24);
        Waveform {
            root,
            signals,
            ticks: vec![],
            first: 0,
            recording: true,
            last: None,
            zoom: 16.0,
            follow: true,
            status: None,
        }
    }

    pub fn clear(&mut self) {
        self.ticks.clear();
        self.first = 0;
        self.last = None;
        for s in &mut self.signals {
            s.changes.clear();
        }
    }

    fn len(&self) -> u32 {
        self.first + self.ticks.len() as u32
    }

    /// Record a sample if the simulation changed since the last one.
    pub fn sample(&mut self, project: &Project, sim: &Simulator) {
        if !self.recording {
            return;
        }
        let key = (sim.ticks, sim.events);
        if self.last == Some(key) {
            return;
        }
        self.last = Some(key);
        let c = &project.circuits[self.root];
        let t = self.len();
        for s in &mut self.signals {
            let ok = c
                .components
                .get(s.idx)
                .is_some_and(|k| k.kind == s.kind && k.loc == s.loc);
            if !ok {
                match c
                    .components
                    .iter()
                    .position(|k| k.kind == s.kind && k.loc == s.loc)
                {
                    Some(i) => s.idx = i,
                    None => continue, // deleted: keep its history
                }
            }
            let mut v = sim.port_value(s.idx, 0);
            if s.kind == Kind::Clock {
                v = v.resize(1);
            }
            s.width = v.width;
            if s.changes.last().map(|c| c.1) != Some(v) {
                s.changes.push((t, v));
            }
        }
        self.ticks.push(sim.ticks);
        if self.ticks.len() > MAX_SAMPLES {
            let drop = MAX_SAMPLES / 4;
            self.ticks.drain(..drop);
            self.first += drop as u32;
            for s in &mut self.signals {
                // keep the value in force at the new first sample
                let keep = s
                    .changes
                    .partition_point(|c| c.0 <= self.first)
                    .saturating_sub(1);
                s.changes.drain(..keep);
            }
        }
    }

    /// The recording as a Value Change Dump (one time unit per sample).
    pub fn vcd(&self, circuit: &str) -> String {
        let mut out = String::new();
        let _ = writeln!(out, "$date {} $end", chrono_less_date());
        let _ = writeln!(
            out,
            "$version Logisim-RS {} $end",
            env!("CARGO_PKG_VERSION")
        );
        let _ = writeln!(
            out,
            "$comment one time unit per sample (clock tick or input change) $end"
        );
        let _ = writeln!(out, "$timescale 1ns $end");
        let _ = writeln!(out, "$scope module {} $end", vcd_name(circuit));
        let ids: Vec<String> = (0..self.signals.len()).map(vcd_id).collect();
        for (s, id) in self.signals.iter().zip(&ids) {
            let _ = writeln!(
                out,
                "$var wire {} {id} {} $end",
                s.width.max(1),
                vcd_name(&s.name)
            );
        }
        let _ = writeln!(out, "$upscope $end\n$enddefinitions $end");
        // merge all changes in time order
        let mut events: Vec<(u32, usize, Value)> = vec![];
        for (si, s) in self.signals.iter().enumerate() {
            for &(t, v) in &s.changes {
                events.push((t.max(self.first), si, v));
            }
        }
        events.sort_by_key(|e| (e.0, e.1));
        let mut cur = None;
        for (t, si, v) in events {
            if cur != Some(t) {
                let _ = writeln!(out, "#{}", t - self.first);
                cur = Some(t);
            }
            let bits: String = (0..v.width)
                .rev()
                .map(|i| {
                    if (v.x >> i) & 1 == 1 {
                        'x'
                    } else if (v.z >> i) & 1 == 1 {
                        'z'
                    } else if (v.val >> i) & 1 == 1 {
                        '1'
                    } else {
                        '0'
                    }
                })
                .collect();
            if self.signals[si].width <= 1 {
                let _ = writeln!(out, "{bits}{}", ids[si]);
            } else {
                let _ = writeln!(out, "b{bits} {}", ids[si]);
            }
        }
        let _ = writeln!(out, "#{}", self.ticks.len());
        out
    }

    pub fn show(&mut self, ctx: &egui::Context, open: &mut bool, project: &Project, dark: bool) {
        let mut win = egui::Window::new("Timing diagram")
            .open(open)
            .default_size([760.0, 320.0])
            .min_width(360.0);
        if self.signals.is_empty() {
            win = win.default_height(120.0);
        }
        win.show(ctx, |ui| {
            ui.horizontal(|ui| {
                let label = if self.recording {
                    "⏺ Recording"
                } else {
                    "⏸ Paused"
                };
                ui.toggle_value(&mut self.recording, label)
                    .on_hover_text("Record a sample at every clock tick or input change");
                if ui.button("Clear").clicked() {
                    self.clear();
                }
                ui.menu_button("Signals…", |ui| {
                    let all = candidates(project, self.root);
                    if all.is_empty() {
                        ui.label("Label some pins, clocks, probes or tunnels to show them here.");
                    }
                    egui::ScrollArea::vertical()
                        .max_height(360.0)
                        .show(ui, |ui| {
                            for cand in all {
                                let mut on = self.signals.iter().any(|s| s.name == cand.name);
                                if ui.checkbox(&mut on, &cand.name).changed() {
                                    if on {
                                        self.signals.push(cand);
                                        self.last = None;
                                    } else {
                                        self.signals.retain(|s| s.name != cand.name);
                                    }
                                }
                            }
                        });
                });
                if ui.button("Export VCD…").clicked() {
                    let name = project.circuits[self.root].name.clone();
                    if let Some(p) = rfd::FileDialog::new()
                        .set_file_name(format!("{name}.vcd"))
                        .add_filter("Value change dump", &["vcd"])
                        .save_file()
                    {
                        self.status = Some(match std::fs::write(&p, self.vcd(&name)) {
                            Ok(()) => format!("Saved {}", p.display()),
                            Err(e) => format!("Could not save: {e}"),
                        });
                    }
                }
                ui.checkbox(&mut self.follow, "Follow");
                ui.label(egui::RichText::new(format!("{} samples", self.ticks.len())).weak());
            });
            ui.separator();
            self.diagram(ui, dark);
        });
    }

    fn diagram(&mut self, ui: &mut egui::Ui, dark: bool) {
        let row_h = 26.0;
        let name_w = self
            .signals
            .iter()
            .map(|s| s.name.len() as f32 * 7.5 + if s.width > 1 { 30.0 } else { 0.0 })
            .fold(60.0f32, f32::max)
            .min(220.0);
        let avail = ui.available_size();
        let (rect, resp) = ui.allocate_exact_size(
            Vec2::new(
                avail.x,
                (row_h * self.signals.len() as f32 + 22.0).max(avail.y.min(60.0)),
            ),
            Sense::click_and_drag(),
        );
        let p = ui.painter_at(rect);
        let (bg, ink, grid) = if dark {
            (
                Color32::from_rgb(0x1b, 0x1d, 0x22),
                Color32::from_rgb(0xd8, 0xdc, 0xe4),
                Color32::from_rgb(0x30, 0x34, 0x3c),
            )
        } else {
            (
                Color32::WHITE,
                Color32::from_rgb(0x16, 0x18, 0x1d),
                Color32::from_rgb(0xe4, 0xe6, 0xea),
            )
        };
        let (one, zero) = if dark {
            (
                Color32::from_rgb(0x3c, 0xe0, 0x3c),
                Color32::from_rgb(0x1f, 0x80, 0x1f),
            )
        } else {
            (
                Color32::from_rgb(0x00, 0xb0, 0x00),
                Color32::from_rgb(0x00, 0x64, 0x00),
            )
        };
        let floating = Color32::from_rgb(0x28, 0x5c, 0xf0);
        let error = Color32::from_rgb(0xe0, 0x18, 0x18);
        p.rect_filled(rect, 0.0, bg);
        if self.signals.is_empty() {
            p.text(
                rect.center(),
                Align2::CENTER_CENTER,
                "No signals — choose some under Signals…",
                FontId::proportional(13.0),
                ink,
            );
            return;
        }
        let plot = Rect::from_min_max(Pos2::new(rect.min.x + name_w, rect.min.y), rect.max);
        let n = self.ticks.len() as f32;
        // zoom (ctrl+wheel or pinch) around the pointer; pan by dragging or wheel
        let hover = resp.hover_pos();
        let (zoom_delta, scroll) = ui.input(|i| (i.zoom_delta(), i.smooth_scroll_delta));
        let mut view_end = ui.data(|d| d.get_temp::<f32>(resp.id)).unwrap_or(n);
        let visible = plot.width() / self.zoom;
        if resp.hovered() && zoom_delta != 1.0 {
            let anchor = hover
                .map(|h| (h.x - plot.min.x) / plot.width())
                .unwrap_or(1.0)
                .clamp(0.0, 1.0);
            let at = view_end - visible * (1.0 - anchor);
            self.zoom = (self.zoom * zoom_delta).clamp(0.05, 80.0);
            let nv = plot.width() / self.zoom;
            view_end = at + nv * (1.0 - anchor);
            self.follow = false;
        }
        if resp.hovered() && scroll.x.abs() + scroll.y.abs() > 0.0 && zoom_delta == 1.0 {
            view_end -= (scroll.x + scroll.y) / self.zoom;
            self.follow = false;
        }
        if resp.dragged() {
            view_end -= resp.drag_delta().x / self.zoom;
            self.follow = false;
        }
        let visible = plot.width() / self.zoom;
        if self.follow {
            view_end = n.max(visible);
        }
        view_end = view_end.clamp(visible.min(n).max(visible), n.max(visible));
        ui.data_mut(|d| d.insert_temp(resp.id, view_end));
        let s0 = (view_end - visible).max(0.0);
        let x_of = |s: f32| plot.min.x + (s - s0) * self.zoom;
        let first = self.first;
        // grid: one line per tick label, spaced to stay readable
        let step = [
            1u32, 2, 5, 10, 20, 50, 100, 200, 500, 1000, 2000, 5000, 10000, 20000, 50000,
        ]
        .into_iter()
        .find(|&k| k as f32 * self.zoom >= 50.0)
        .unwrap_or(100000);
        let mut s = (s0 as u32 / step) * step;
        while (s as f32) <= view_end && (s as usize) < self.ticks.len() + 1 {
            let x = x_of(s as f32);
            if x >= plot.min.x {
                p.line_segment(
                    [Pos2::new(x, rect.min.y), Pos2::new(x, rect.max.y - 16.0)],
                    Stroke::new(1.0_f32, grid),
                );
                if let Some(t) = self.ticks.get(s as usize) {
                    p.text(
                        Pos2::new(x + 2.0, rect.max.y - 2.0),
                        Align2::LEFT_BOTTOM,
                        format!("t{t}"),
                        FontId::proportional(10.0),
                        grid.gamma_multiply(2.5),
                    );
                }
            }
            s += step;
        }
        let font = FontId::monospace(11.0);
        let hover_s = hover
            .filter(|h| plot.contains(*h))
            .map(|h| ((h.x - plot.min.x) / self.zoom + s0).floor());
        for (row, sig) in self.signals.iter().enumerate() {
            let y0 = rect.min.y + 4.0 + row as f32 * row_h;
            let (hi, lo) = (y0 + 3.0, y0 + row_h - 7.0);
            let mid = (hi + lo) / 2.0;
            let label = if sig.width > 1 {
                format!("{} [{}]", sig.name, sig.width)
            } else {
                sig.name.clone()
            };
            p.text(
                Pos2::new(rect.min.x + 6.0, mid),
                Align2::LEFT_CENTER,
                label,
                FontId::proportional(12.0),
                ink,
            );
            // walk the changes that overlap the view
            let a = s0.floor() as u32 + first;
            let b = (view_end.ceil() as u32 + first).min(self.len());
            let mut i = sig.changes.partition_point(|c| c.0 <= a).saturating_sub(1);
            while i < sig.changes.len() && sig.changes[i].0 < b {
                let (t0, v) = sig.changes[i];
                let t1 = sig
                    .changes
                    .get(i + 1)
                    .map(|c| c.0)
                    .unwrap_or(self.len())
                    .min(b);
                let x0 = x_of(t0.max(first).saturating_sub(first) as f32).max(plot.min.x - 2.0);
                let x1 = x_of((t1 - first) as f32).min(plot.max.x + 2.0);
                i += 1;
                if x1 <= x0 {
                    continue;
                }
                let m = logisim_core::value::mask(v.width);
                let bad = v.x & m != 0;
                let float = !bad && v.z & m != 0;
                if sig.width <= 1 {
                    let (y, col) = if bad {
                        (mid, error)
                    } else if float {
                        (mid, floating)
                    } else if v.val & 1 == 1 {
                        (hi, one)
                    } else {
                        (lo, zero)
                    };
                    p.line_segment(
                        [Pos2::new(x0, y), Pos2::new(x1, y)],
                        Stroke::new(2.0_f32, col),
                    );
                    // vertical edge to the next value
                    if let Some(nv) = sig.changes.get(i).filter(|c| c.0 < b).map(|c| c.1) {
                        let ny = if nv.x & 1 != 0 || nv.z & 1 != 0 {
                            mid
                        } else if nv.val & 1 == 1 {
                            hi
                        } else {
                            lo
                        };
                        p.line_segment(
                            [Pos2::new(x1, y), Pos2::new(x1, ny)],
                            Stroke::new(1.0_f32, col),
                        );
                    }
                } else {
                    let col = if bad {
                        error
                    } else if float {
                        floating
                    } else {
                        one
                    };
                    let e = 3.0f32.min((x1 - x0) / 2.0);
                    let pts = vec![
                        Pos2::new(x0, mid),
                        Pos2::new(x0 + e, hi),
                        Pos2::new(x1 - e, hi),
                        Pos2::new(x1, mid),
                        Pos2::new(x1 - e, lo),
                        Pos2::new(x0 + e, lo),
                    ];
                    p.add(egui::Shape::closed_line(pts, Stroke::new(1.5_f32, col)));
                    let txt = if bad || float {
                        v.to_bin_string()
                    } else {
                        format!("{:x}", v.val & m)
                    };
                    let w = txt.len() as f32 * 6.7;
                    if x1 - x0 > w + 8.0 {
                        let cx = ((x0.max(plot.min.x) + x1.min(plot.max.x)) / 2.0)
                            .clamp(x0 + w / 2.0 + 4.0, x1 - w / 2.0 - 4.0);
                        p.text(
                            Pos2::new(cx, mid),
                            Align2::CENTER_CENTER,
                            txt,
                            font.clone(),
                            ink,
                        );
                    }
                }
            }
        }
        p.line_segment(
            [
                Pos2::new(plot.min.x - 2.0, rect.min.y),
                Pos2::new(plot.min.x - 2.0, rect.max.y),
            ],
            Stroke::new(1.0_f32, grid),
        );
        // cursor with the values under it
        if let Some(hs) = hover_s.filter(|&s| s >= 0.0 && (s as usize) < self.ticks.len()) {
            let x = x_of(hs);
            p.line_segment(
                [Pos2::new(x, rect.min.y), Pos2::new(x, rect.max.y)],
                Stroke::new(1.0_f32, Color32::from_rgb(0x1a, 0x7c, 0xe8)),
            );
            let si = hs as u32 + first;
            let mut tip = format!("sample {}, tick {}", si - first, self.ticks[hs as usize]);
            for sig in &self.signals {
                if let Some(v) = sig.value_at(si) {
                    let m = logisim_core::value::mask(v.width);
                    let txt = if (v.x | v.z) & m != 0 || v.width == 1 {
                        v.to_bin_string()
                    } else {
                        format!("0x{:x} ({})", v.val & m, v.val & m)
                    };
                    let _ = write!(tip, "\n{} = {txt}", sig.name);
                }
            }
            resp.on_hover_text_at_pointer(tip);
        }
    }
}

fn vcd_id(i: usize) -> String {
    // printable ASCII 33..126, base 94
    let mut i = i;
    let mut s = String::new();
    loop {
        s.push((33 + (i % 94) as u8) as char);
        i /= 94;
        if i == 0 {
            break;
        }
    }
    s
}

fn vcd_name(s: &str) -> String {
    let t: String = s
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    if t.is_empty() {
        "_".into()
    } else {
        t
    }
}

fn chrono_less_date() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    // civil date from days since 1970 (Howard Hinnant's algorithm)
    let z = (secs / 86400) as i64 + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + if m <= 2 { 1 } else { 0 };
    let r = secs % 86400;
    format!(
        "{y:04}-{m:02}-{d:02} {:02}:{:02}:{:02} UTC",
        r / 3600,
        r / 60 % 60,
        r % 60
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn records_counter_and_writes_vcd() {
        let xml = include_str!("../../../examples/counter4.circ");
        let (project, _) = logisim_circ::load(xml).unwrap();
        let mut sim = Simulator::new(&project, project.main);
        let mut w = Waveform::new(&project, project.main);
        w.sample(&project, &sim);
        for _ in 0..40 {
            sim.tick();
            w.sample(&project, &sim);
        }
        assert_eq!(w.ticks.len(), 41);
        let vcd = w.vcd("counter4");
        if let Ok(p) = std::env::var("VCD_OUT") {
            std::fs::write(p, &vcd).unwrap();
        }
        // replay the dump: the counter counts up once per two samples (one clock cycle)
        let id = vcd
            .lines()
            .find(|l| l.starts_with("$var") && l.contains(" count "))
            .and_then(|l| l.split_whitespace().nth(3))
            .unwrap()
            .to_string();
        let mut seen = vec![];
        for l in vcd.lines() {
            if let Some(rest) = l.strip_prefix('b') {
                let mut it = rest.split_whitespace();
                let (bits, who) = (it.next().unwrap(), it.next().unwrap());
                if who == id {
                    seen.push(u32::from_str_radix(bits, 2).unwrap());
                }
            }
        }
        let expect: Vec<u32> = (0..=20).map(|k| k % 16).collect();
        assert_eq!(seen, expect);
    }

    #[test]
    fn vcd_ids_are_unique_and_printable() {
        let ids: Vec<String> = (0..10_000).map(vcd_id).collect();
        let set: std::collections::HashSet<_> = ids.iter().collect();
        assert_eq!(set.len(), ids.len());
        assert!(ids
            .iter()
            .all(|s| s.chars().all(|c| ('!'..='~').contains(&c))));
    }
}
