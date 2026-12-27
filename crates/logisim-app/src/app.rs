//! Editor state, panels and interaction.

use std::collections::{BTreeSet, HashMap};
use std::path::PathBuf;
use std::sync::Arc;

use eframe::egui::{
    self, Align2, Color32, FontId, Key, Modifiers, PointerButton, Pos2, Rect, Sense, Stroke, Vec2,
};
use logisim_core::component::{Attrs, Component, Kind};
use logisim_core::geom::{Dir, Pt, Wire};
use logisim_core::netlist::Netlist;
use logisim_core::value::Value;
use logisim_core::wires::{change_with_wires, move_selection};
use logisim_core::{Circuit, CompState, Design, Project, Simulator};

use crate::analysis_ui::{AnalysisAction, AnalysisWin};
use crate::draw::{self, CompView, Palette, Xf};
use crate::hexedit::{HexAction, HexEdit, MemTarget};
use crate::props;
use crate::testvec_ui::TestVecWin;
use crate::waveform::Waveform;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Tool {
    Poke,
    Select,
    Wire,
    Place(Kind),
}

enum Drag {
    None,
    Pan,
    Move {
        start: (f32, f32),
        delta: Pt,
    },
    Wire {
        start: Pt,
        end: Pt,
        horiz_first: Option<bool>,
    },
    Band {
        start: Pos2,
        end: Pos2,
    },
}

enum Pending {
    New,
    Open(Option<PathBuf>),
    Quit,
}

pub struct App {
    project: Project,
    cur: usize,
    path: Option<PathBuf>,
    dirty: bool,
    nl: Arc<Netlist>,
    sim: Simulator,
    /// Circuit at the top of the simulation hierarchy.
    sim_root: usize,
    /// Component indices from `sim_root` down to the instance being viewed.
    inst_path: Vec<usize>,
    /// Design instance being viewed (0 = root).
    inst: u32,
    held_button: Option<(u32, usize)>,
    /// Keyboard component receiving typed characters (instance, component).
    kbd_focus: Option<(u32, usize)>,
    /// Wire junction dots of the circuit being viewed (recomputed after edits).
    junctions: Vec<Pt>,
    /// When the running clock last advanced.
    last_clock: Option<std::time::Instant>,
    hex: Option<HexEdit>,
    analysis: Option<AnalysisWin>,
    testvec: Option<TestVecWin>,
    wave: Option<Waveform>,
    pan: Vec2,
    zoom: f32,
    tool: Tool,
    template: Attrs,
    sel_comps: BTreeSet<usize>,
    sel_wires: BTreeSet<usize>,
    drag: Drag,
    undo: Vec<(Circuit, usize)>,
    redo: Vec<(Circuit, usize)>,
    clipboard: Option<(Vec<Component>, Vec<Wire>)>,
    running: bool,
    hz: f32,
    tick_accum: f32,
    dark: bool,
    verilog: Option<(String, String, Vec<String>)>,
    warnings: Vec<String>,
    show_warnings: bool,
    show_help: bool,
    status: String,
    hover: Option<Pt>,
    pending: Option<Pending>,
    allow_close: bool,
    title: String,
    fit_next_frame: bool,
}

const MAX_UNDO: usize = 200;

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, file: Option<PathBuf>) -> App {
        cc.egui_ctx.set_visuals(egui::Visuals::dark());
        let project = Project::new();
        let sim = Simulator::new(&project, 0);
        let nl = sim.design().netlists[0].clone();
        let mut app = App {
            project,
            cur: 0,
            path: None,
            dirty: false,
            nl,
            sim,
            sim_root: 0,
            inst_path: vec![],
            inst: 0,
            held_button: None,
            kbd_focus: None,
            junctions: vec![],
            last_clock: None,
            hex: None,
            analysis: None,
            testvec: None,
            wave: None,
            pan: Vec2::new(40.0, 40.0),
            zoom: 1.0,
            tool: Tool::Select,
            template: Attrs::default(),
            sel_comps: BTreeSet::new(),
            sel_wires: BTreeSet::new(),
            drag: Drag::None,
            undo: vec![],
            redo: vec![],
            clipboard: None,
            running: false,
            hz: 4.0,
            tick_accum: 0.0,
            dark: true,
            verilog: None,
            warnings: vec![],
            show_warnings: false,
            show_help: false,
            status: "Ready. Pick a component on the left, or drag from a port to draw a wire."
                .into(),
            hover: None,
            pending: None,
            allow_close: false,
            title: String::new(),
            fit_next_frame: false,
        };
        if let Some(f) = file {
            app.open_path(f);
        }
        app
    }

    fn pal(&self) -> Palette {
        if self.dark {
            Palette::dark()
        } else {
            Palette::light()
        }
    }

    fn circ(&self) -> &Circuit {
        &self.project.circuits[self.cur]
    }

    // ------------------------------------------------------------------ model

    /// Rebuild the simulation after an edit, keeping state where possible.
    fn rebuild(&mut self) {
        self.project.refresh_subcircuits();
        let design = Design::build(&self.project, self.sim_root);
        self.sim = Simulator::with_previous(design, Some(&self.sim));
        self.sync_view();
    }

    /// Start a fresh simulation rooted at `sim_root`.
    fn fresh_sim(&mut self) {
        self.project.refresh_subcircuits();
        self.sim = Simulator::new(&self.project, self.sim_root);
        self.held_button = None;
        self.sync_view();
    }

    /// Point the view at the instance named by `inst_path`, or the root if it is gone.
    fn sync_view(&mut self) {
        let d = self.sim.design();
        match d.instance_at(&self.inst_path) {
            Some(i) if d.insts[i as usize].circuit == self.cur => self.inst = i,
            _ => {
                self.inst_path.clear();
                self.inst = 0;
                self.cur = self.sim_root;
            }
        }
        self.nl = self.sim.design().netlists[self.cur].clone();
        self.junctions = junction_points(&self.project.circuits[self.cur]);
        if self.kbd_focus.is_some_and(|(inst, ci)| {
            inst != self.inst
                || self.project.circuits[self.cur]
                    .components
                    .get(ci)
                    .map(|k| k.kind)
                    != Some(Kind::Keyboard)
        }) {
            self.kbd_focus = None;
        }
    }

    /// Look inside subcircuit instance `ci` of the circuit being viewed.
    fn enter_instance(&mut self, ci: usize) {
        let Some(k) = self.circ().components.get(ci) else {
            return;
        };
        if k.kind != Kind::Subcircuit {
            return;
        }
        let Some(target) = self.project.circuit_index(&k.attrs.circuit) else {
            return;
        };
        let mut path = self.inst_path.clone();
        path.push(ci);
        if self.sim.design().instance_at(&path).is_none() {
            return;
        }
        self.inst_path = path;
        self.cur = target;
        self.clear_selection();
        self.sync_view();
        self.fit_next_frame = true;
        self.set_status(format!(
            "Inside {} — values shown are this instance's. Use the path bar above to go back up.",
            self.circ().name
        ));
    }

    /// Go up to depth `depth` of the current instance path.
    fn leave_to(&mut self, depth: usize) {
        self.inst_path.truncate(depth);
        let d = self.sim.design();
        let inst = d.instance_at(&self.inst_path).unwrap_or(0);
        self.cur = d.insts[inst as usize].circuit;
        self.clear_selection();
        self.sync_view();
        self.fit_next_frame = true;
        let msg = format!("Viewing {}", self.circ().name);
        self.set_status(msg);
    }

    /// Apply an undoable edit to the current circuit.
    fn edit(&mut self, f: impl FnOnce(&mut Circuit)) {
        let before = self.project.circuits[self.cur].clone();
        let c = &mut self.project.circuits[self.cur];
        f(c);
        c.normalize_wires();
        if *c == before {
            return;
        }
        self.undo.push((before, self.cur));
        if self.undo.len() > MAX_UNDO {
            self.undo.remove(0);
        }
        self.redo.clear();
        self.dirty = true;
        self.rebuild();
    }

    fn undo(&mut self) {
        if let Some((c, idx)) = self.undo.pop() {
            if idx < self.project.circuits.len() {
                let now = std::mem::replace(&mut self.project.circuits[idx], c);
                self.redo.push((now, idx));
                self.show_edited(idx);
            }
        }
    }

    fn redo(&mut self) {
        if let Some((c, idx)) = self.redo.pop() {
            if idx < self.project.circuits.len() {
                let now = std::mem::replace(&mut self.project.circuits[idx], c);
                self.undo.push((now, idx));
                self.show_edited(idx);
            }
        }
    }

    /// After undo/redo: show circuit `idx` and resimulate.
    fn show_edited(&mut self, idx: usize) {
        self.clear_selection();
        self.dirty = true;
        if idx != self.cur {
            self.cur = idx;
            self.sim_root = idx;
            self.inst_path.clear();
        }
        self.rebuild();
    }

    fn clear_selection(&mut self) {
        self.sel_comps.clear();
        self.sel_wires.clear();
    }

    fn switch_circuit(&mut self, i: usize) {
        if i != self.cur && i < self.project.circuits.len() {
            self.cur = i;
            self.sim_root = i;
            self.inst_path.clear();
            self.clear_selection();
            self.hex = None;
            self.fresh_sim();
            self.fit_next_frame = true;
        }
    }

    fn delete_selection(&mut self) {
        if self.sel_comps.is_empty() && self.sel_wires.is_empty() {
            return;
        }
        let comps: Vec<usize> = self.sel_comps.iter().rev().copied().collect();
        let wires: Vec<usize> = self.sel_wires.iter().rev().copied().collect();
        self.edit(|c| {
            for i in comps {
                c.components.remove(i);
            }
            for i in wires {
                c.wires.remove(i);
            }
        });
        self.clear_selection();
    }

    fn copy(&mut self) {
        let c = self.circ();
        let comps = self
            .sel_comps
            .iter()
            .map(|&i| c.components[i].clone())
            .collect();
        let wires = self.sel_wires.iter().map(|&i| c.wires[i]).collect();
        self.clipboard = Some((comps, wires));
    }

    fn paste(&mut self) {
        let Some((comps, wires)) = self.clipboard.clone() else {
            return;
        };
        let d = Pt::new(20, 20);
        let n0 = self.circ().components.len();
        let n = comps.len();
        let moved: Vec<Wire> = wires
            .iter()
            .map(|w| Wire::new(w.a.add(d), w.b.add(d)))
            .collect();
        self.edit(|c| {
            for mut k in comps {
                k.loc = k.loc.add(d);
                c.components.push(k);
            }
            c.wires.extend(moved.iter().copied());
        });
        self.clear_selection();
        self.sel_comps = (n0..n0 + n).collect();
        let c = self.circ();
        self.sel_wires = c
            .wires
            .iter()
            .enumerate()
            .filter(|(_, w)| moved.iter().any(|m| m.contains(w.a) && m.contains(w.b)))
            .map(|(i, _)| i)
            .collect();
        // Next paste lands further along.
        if let Some((cs, ws)) = &mut self.clipboard {
            for k in cs.iter_mut() {
                k.loc = k.loc.add(d);
            }
            for w in ws.iter_mut() {
                *w = Wire::new(w.a.add(d), w.b.add(d));
            }
        }
    }

    fn set_facing(&mut self, dir: Option<Dir>) {
        if let Tool::Place(k) = self.tool {
            if k.has_facing() {
                self.template.facing = dir.unwrap_or(self.template.facing.cw());
            }
            return;
        }
        let sel: Vec<usize> = self.sel_comps.iter().copied().collect();
        self.edit(|c| {
            for i in sel {
                if c.components[i].kind.has_facing() {
                    change_with_wires(c, i, |k| {
                        k.attrs.facing = dir.unwrap_or(k.attrs.facing.cw())
                    });
                }
            }
        });
    }

    // ------------------------------------------------------------------ files

    fn set_status(&mut self, s: impl Into<String>) {
        self.status = s.into();
    }

    fn open_path(&mut self, path: PathBuf) {
        match std::fs::read_to_string(&path)
            .map_err(|e| e.to_string())
            .and_then(|s| logisim_circ::load(&s).map_err(|e| e.to_string()))
        {
            Ok((p, rep)) => {
                self.project = p;
                self.cur = self.project.main.min(self.project.circuits.len() - 1);
                self.sim_root = self.cur;
                self.inst_path.clear();
                self.hex = None;
                self.analysis = None;
                self.testvec = None;
                self.wave = None;
                self.undo.clear();
                self.redo.clear();
                self.clear_selection();
                self.dirty = false;
                self.warnings = rep.warnings;
                self.show_warnings = !self.warnings.is_empty();
                self.fresh_sim();
                self.set_status(format!("Opened {}", path.display()));
                self.path = Some(path);
                self.fit_next_frame = true;
            }
            Err(e) => self.set_status(format!("Could not open {}: {e}", path.display())),
        }
    }

    fn pick_open(&mut self) -> Option<PathBuf> {
        rfd::FileDialog::new()
            .add_filter("Logisim circuit", &["circ"])
            .pick_file()
    }

    fn save(&mut self, save_as: bool) -> bool {
        let path = match (&self.path, save_as) {
            (Some(p), false) => p.clone(),
            _ => {
                let name = self
                    .path
                    .as_ref()
                    .and_then(|p| p.file_name())
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_else(|| "circuit.circ".into());
                match rfd::FileDialog::new()
                    .add_filter("Logisim circuit", &["circ"])
                    .set_file_name(name)
                    .save_file()
                {
                    Some(p) => p,
                    None => return false,
                }
            }
        };
        match std::fs::write(&path, logisim_circ::save(&self.project)) {
            Ok(()) => {
                self.dirty = false;
                self.set_status(format!("Saved {}", path.display()));
                self.path = Some(path);
                true
            }
            Err(e) => {
                self.set_status(format!("Could not save: {e}"));
                false
            }
        }
    }

    fn new_project(&mut self) {
        self.project = Project::new();
        self.cur = 0;
        self.path = None;
        self.dirty = false;
        self.undo.clear();
        self.redo.clear();
        self.clear_selection();
        self.warnings.clear();
        self.sim_root = 0;
        self.inst_path.clear();
        self.hex = None;
        self.analysis = None;
        self.testvec = None;
        self.wave = None;
        self.fresh_sim();
        self.pan = Vec2::new(40.0, 40.0);
        self.zoom = 1.0;
    }

    fn request(&mut self, p: Pending) {
        if self.dirty {
            self.pending = Some(p);
        } else {
            self.run_pending(p);
        }
    }

    fn run_pending(&mut self, p: Pending) {
        match p {
            Pending::New => self.new_project(),
            Pending::Open(path) => {
                if let Some(path) = path.or_else(|| self.pick_open()) {
                    self.open_path(path);
                }
            }
            Pending::Quit => self.allow_close = true,
        }
    }

    fn export_verilog(&mut self) {
        let out = logisim_hdl::project_to_verilog(&self.project, self.cur);
        self.verilog = Some((self.circ().name.clone(), out.code, out.warnings));
    }

    fn open_analysis(&mut self) {
        let name = self.circ().name.clone();
        match logisim_core::analysis::table_of(&self.project, self.cur) {
            Ok(t) => {
                let mut k = 1;
                while self
                    .project
                    .circuit_index(&format!("{name}_min{k}"))
                    .is_some()
                {
                    k += 1;
                }
                self.analysis = Some(AnalysisWin::new(t, name.clone(), format!("{name}_min{k}")));
            }
            Err(e) => self.set_status(format!("Can't analyze {name}: {e}")),
        }
    }

    fn new_analysis(&mut self) {
        let t =
            logisim_core::analysis::TruthTable::new(vec!["a".into(), "b".into()], vec!["y".into()]);
        let mut k = 1;
        while self.project.circuit_index(&format!("logic{k}")).is_some() {
            k += 1;
        }
        let mut w = AnalysisWin::new(t, "new expressions".into(), format!("logic{k}"));
        w.table.cols[0] = vec![logisim_core::value::Bit::Zero; 4];
        self.analysis = Some(w);
    }

    /// Add a circuit to the project and show it.
    fn add_circuit(&mut self, c: Circuit) {
        let mut c = c;
        let base = c.name.clone();
        let mut k = 2;
        while self.project.circuit_index(&c.name).is_some() {
            c.name = format!("{base}{k}");
            k += 1;
        }
        self.project.circuits.push(c);
        self.dirty = true;
        self.switch_circuit(self.project.circuits.len() - 1);
    }

    /// Template for placing an instance of circuit `j`.
    fn subcircuit_template(&self, j: usize) -> Attrs {
        let mut a = Kind::Subcircuit.default_attrs();
        a.circuit = self.project.circuits[j].name.clone();
        a.sub = Some(Arc::new(logisim_core::subcirc::compute_shape(
            &self.project.circuits[j],
        )));
        a
    }

    fn open_memory(&mut self, ci: usize) {
        let k = &self.circ().components[ci];
        let target = match k.kind {
            Kind::Rom => MemTarget::Rom,
            Kind::Ram => MemTarget::Ram { inst: self.inst },
            _ => return,
        };
        let title = if k.attrs.label.is_empty() {
            format!("{} {}", k.kind.display_name(), k.loc)
        } else {
            k.attrs.label.clone()
        };
        self.hex = Some(HexEdit::new(self.cur, ci, target, title));
    }

    fn fit(&mut self, area: Rect) {
        if let Some(b) = self.circ().bounds() {
            let b = b.expand(40);
            let z = (area.width() / b.w as f32)
                .min(area.height() / b.h as f32)
                .clamp(0.25, 2.5);
            self.zoom = z;
            let center = Vec2::new(
                (b.x as f32 + b.w as f32 / 2.0) * z,
                (b.y as f32 + b.h as f32 / 2.0) * z,
            );
            self.pan = area.size() / 2.0 - center;
        }
    }

    // ------------------------------------------------------------------ hit testing

    fn port_near(&self, x: f32, y: f32) -> Option<Pt> {
        let r = 7.0 / self.zoom.min(1.5);
        let c = self.circ();
        let mut best: Option<(f32, Pt)> = None;
        let mut consider = |p: Pt| {
            let d = ((p.x as f32 - x).powi(2) + (p.y as f32 - y).powi(2)).sqrt();
            if d < r && best.map(|b| d < b.0).unwrap_or(true) {
                best = Some((d, p));
            }
        };
        for k in &c.components {
            if k.kind == Kind::Text {
                continue;
            }
            for p in k.port_locs() {
                consider(p);
            }
        }
        for w in &c.wires {
            consider(w.a);
            consider(w.b);
        }
        best.map(|b| b.1)
    }

    fn wire_at(&self, x: f32, y: f32) -> Option<usize> {
        let r = 5.0 / self.zoom.min(1.5);
        self.circ()
            .wires
            .iter()
            .position(|w| w.distance_to(x, y) < r)
    }

    fn comp_at(&self, x: f32, y: f32) -> Option<usize> {
        self.circ().components.iter().rposition(|c| {
            let b = c.bounds().expand(2);
            x >= b.x as f32 && x <= (b.x + b.w) as f32 && y >= b.y as f32 && y <= (b.y + b.h) as f32
        })
    }

    // ------------------------------------------------------------------ UI

    fn keyboard(&mut self, ctx: &egui::Context) {
        let cmd = Modifiers::COMMAND;
        let cmd_shift = Modifiers::COMMAND | Modifiers::SHIFT;
        let mut i = ctx.input_mut(|i| {
            let mut acts: Vec<&'static str> = vec![];
            let mut take = |m: Modifiers, k: Key, name: &'static str| {
                if i.consume_key(m, k) {
                    acts.push(name);
                }
            };
            take(cmd_shift, Key::Z, "redo");
            take(cmd, Key::Z, "undo");
            take(cmd, Key::Y, "redo");
            take(cmd_shift, Key::S, "save_as");
            take(cmd, Key::S, "save");
            take(cmd, Key::O, "open");
            take(cmd, Key::N, "new");
            take(cmd, Key::E, "verilog");
            take(cmd, Key::K, "run");
            take(cmd, Key::T, "tick");
            take(cmd, Key::R, "reset");
            take(cmd, Key::Num1, "poke");
            take(cmd, Key::Num2, "select");
            take(cmd, Key::Num3, "wire");
            take(cmd, Key::C, "copy");
            take(cmd, Key::X, "cut");
            take(cmd, Key::V, "paste");
            take(cmd, Key::D, "dup");
            take(cmd, Key::A, "all");
            take(cmd, Key::Num0, "fit");
            acts
        });
        let text_focus = ctx.wants_keyboard_input();
        // An open hex editor takes digits and arrow keys while the pointer is over it.
        let hex_typing = self.hex.is_some()
            && ctx.memory(|m| m.focused().is_none())
            && ctx.is_pointer_over_area()
            && !ctx
                .input(|i| i.pointer.hover_pos())
                .map(|p| {
                    ctx.layer_id_at(p)
                        .map(|l| l.order == egui::Order::Background)
                        .unwrap_or(true)
                })
                .unwrap_or(true);
        // a poked keyboard component takes typed characters
        let kbd_typing = self.kbd_focus.is_some() && !text_focus;
        if let (true, Some((inst, ci))) = (kbd_typing, self.kbd_focus) {
            let (typed, esc) = ctx.input_mut(|i| {
                let mut t = String::new();
                for ev in &i.events {
                    match ev {
                        egui::Event::Text(s) => t.push_str(s),
                        egui::Event::Key {
                            key: Key::Enter,
                            pressed: true,
                            ..
                        } => t.push('\n'),
                        egui::Event::Key {
                            key: Key::Backspace,
                            pressed: true,
                            ..
                        } => t.push('\u{8}'),
                        _ => {}
                    }
                }
                let esc = i.consume_key(egui::Modifiers::NONE, Key::Escape);
                (t, esc)
            });
            if esc {
                self.kbd_focus = None;
                self.set_status("Stopped typing into the keyboard.");
            } else if !typed.is_empty() {
                self.sim.keyboard_type(inst, ci, &typed);
            }
        }
        if !text_focus && !hex_typing && !kbd_typing {
            let more = ctx.input_mut(|i| {
                let mut acts: Vec<&'static str> = vec![];
                for (k, n) in [
                    (Key::Delete, "delete"),
                    (Key::Backspace, "delete"),
                    (Key::Escape, "escape"),
                    (Key::R, "rotate"),
                    (Key::ArrowUp, "north"),
                    (Key::ArrowDown, "south"),
                    (Key::ArrowLeft, "west"),
                    (Key::ArrowRight, "east"),
                    (Key::Space, "tick"),
                ] {
                    if i.consume_key(Modifiers::NONE, k) {
                        acts.push(n);
                    }
                }
                for (k, n) in [
                    (Key::Num2, 2u8),
                    (Key::Num3, 3),
                    (Key::Num4, 4),
                    (Key::Num5, 5),
                    (Key::Num6, 6),
                    (Key::Num7, 7),
                    (Key::Num8, 8),
                    (Key::Num9, 9),
                ] {
                    if i.consume_key(Modifiers::NONE, k) {
                        acts.push(
                            [
                                "", "", "in2", "in3", "in4", "in5", "in6", "in7", "in8", "in9",
                            ][n as usize],
                        );
                    }
                }
                acts
            });
            i.extend(more);
        }
        for a in i {
            match a {
                "undo" => self.undo(),
                "redo" => self.redo(),
                "save" => {
                    self.save(false);
                }
                "save_as" => {
                    self.save(true);
                }
                "open" => self.request(Pending::Open(None)),
                "new" => self.request(Pending::New),
                "verilog" => self.export_verilog(),
                "run" => self.running = !self.running,
                "tick" => self.sim.tick(),
                "reset" => {
                    self.sim.reset();
                    self.held_button = None;
                }
                "poke" => self.tool = Tool::Poke,
                "select" => self.tool = Tool::Select,
                "wire" => self.tool = Tool::Wire,
                "copy" => self.copy(),
                "cut" => {
                    self.copy();
                    self.delete_selection();
                }
                "paste" => self.paste(),
                "dup" => {
                    self.copy();
                    self.paste();
                }
                "all" => {
                    self.sel_comps = (0..self.circ().components.len()).collect();
                    self.sel_wires = (0..self.circ().wires.len()).collect();
                }
                "fit" => self.fit_next_frame = true,
                "delete" => self.delete_selection(),
                "escape"
                    if self.tool == Tool::Select
                        && self.sel_comps.is_empty()
                        && self.sel_wires.is_empty()
                        && !self.inst_path.is_empty() =>
                {
                    let d = self.inst_path.len() - 1;
                    self.leave_to(d);
                }
                "escape" => {
                    self.tool = Tool::Select;
                    self.drag = Drag::None;
                    self.clear_selection();
                }
                "rotate" => self.set_facing(None),
                "north" => self.set_facing(Some(Dir::North)),
                "south" => self.set_facing(Some(Dir::South)),
                "west" => self.set_facing(Some(Dir::West)),
                "east" => self.set_facing(Some(Dir::East)),
                s if s.starts_with("in") => {
                    let n: u8 = s[2..].parse().unwrap_or(2);
                    if let Tool::Place(k) = self.tool {
                        if k.is_gate() {
                            self.template.inputs = n;
                        }
                    } else {
                        let sel: Vec<usize> = self.sel_comps.iter().copied().collect();
                        self.edit(|c| {
                            for i in sel {
                                if c.components[i].kind.is_gate() {
                                    c.components[i].attrs.inputs = n;
                                }
                            }
                        });
                    }
                }
                _ => {}
            }
        }
    }

    /// Open the test-vector window with a file (from the command line).
    pub fn open_testvec_path(&mut self, path: std::path::PathBuf) {
        let mut w = TestVecWin::new(self.cur);
        w.load(path);
        w.run(&self.project);
        self.testvec = Some(w);
    }

    fn export_image(&mut self) {
        let name = self.circ().name.clone();
        let Some(path) = rfd::FileDialog::new()
            .set_file_name(format!("{name}.svg"))
            .add_filter("SVG image", &["svg"])
            .add_filter("PNG image", &["png"])
            .save_file()
        else {
            return;
        };
        let scene = crate::export::Scene {
            project: &self.project,
            circuit: self.cur,
            sim: &self.sim,
            inst: self.inst,
            nl: &self.nl,
            junctions: &self.junctions,
        };
        let pal = if self.dark {
            Palette::dark()
        } else {
            Palette::light()
        };
        match crate::export::write(&scene, pal, &path, 2.0) {
            Ok(()) => self.set_status(format!("Saved {}", path.display())),
            Err(e) => self.set_status(format!("Export failed: {e}")),
        }
    }

    fn open_testvec(&mut self) {
        if self.testvec.is_some() {
            return;
        }
        let mut w = TestVecWin::new(self.cur);
        if let Some(p) = rfd::FileDialog::new()
            .add_filter("Test vector", &["txt", "tv", "vec"])
            .add_filter("All files", &["*"])
            .pick_file()
        {
            w.load(p);
            w.run(&self.project);
            if let Some(s) = w.summary() {
                self.set_status(s);
            }
        }
        self.testvec = Some(w);
    }

    fn menu(&mut self, ui: &mut egui::Ui) {
        egui::menu::bar(ui, |ui| {
            ui.menu_button("File", |ui| {
                if ui.button("New            Ctrl+N").clicked() {
                    ui.close_menu();
                    self.request(Pending::New);
                }
                if ui.button("Open…          Ctrl+O").clicked() {
                    ui.close_menu();
                    self.request(Pending::Open(None));
                }
                ui.separator();
                if ui.button("Save           Ctrl+S").clicked() {
                    ui.close_menu();
                    self.save(false);
                }
                if ui.button("Save As…  Ctrl+Shift+S").clicked() {
                    ui.close_menu();
                    self.save(true);
                }
                ui.separator();
                if ui.button("Export Verilog…  Ctrl+E").clicked() {
                    ui.close_menu();
                    self.export_verilog();
                }
                if ui
                    .button("Export image…")
                    .on_hover_text("Save this circuit as SVG or PNG, with its current values")
                    .clicked()
                {
                    ui.close_menu();
                    self.export_image();
                }
                ui.separator();
                if ui.button("Quit").clicked() {
                    ui.close_menu();
                    ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                }
            });
            ui.menu_button("Edit", |ui| {
                if ui
                    .add_enabled(
                        !self.undo.is_empty(),
                        egui::Button::new("Undo        Ctrl+Z"),
                    )
                    .clicked()
                {
                    ui.close_menu();
                    self.undo();
                }
                if ui
                    .add_enabled(
                        !self.redo.is_empty(),
                        egui::Button::new("Redo        Ctrl+Y"),
                    )
                    .clicked()
                {
                    ui.close_menu();
                    self.redo();
                }
                ui.separator();
                let has_sel = !self.sel_comps.is_empty() || !self.sel_wires.is_empty();
                if ui
                    .add_enabled(has_sel, egui::Button::new("Cut         Ctrl+X"))
                    .clicked()
                {
                    ui.close_menu();
                    self.copy();
                    self.delete_selection();
                }
                if ui
                    .add_enabled(has_sel, egui::Button::new("Copy        Ctrl+C"))
                    .clicked()
                {
                    ui.close_menu();
                    self.copy();
                }
                if ui
                    .add_enabled(
                        self.clipboard.is_some(),
                        egui::Button::new("Paste       Ctrl+V"),
                    )
                    .clicked()
                {
                    ui.close_menu();
                    self.paste();
                }
                if ui
                    .add_enabled(has_sel, egui::Button::new("Delete      Del"))
                    .clicked()
                {
                    ui.close_menu();
                    self.delete_selection();
                }
                if ui
                    .add_enabled(has_sel, egui::Button::new("Rotate      R"))
                    .clicked()
                {
                    ui.close_menu();
                    self.set_facing(None);
                }
            });
            ui.menu_button("Simulate", |ui| {
                if ui
                    .checkbox(&mut self.running, "Clock running   Ctrl+K")
                    .clicked()
                {
                    ui.close_menu();
                }
                if ui.button("Tick once        Space / Ctrl+T").clicked() {
                    ui.close_menu();
                    self.sim.tick();
                }
                if ui.button("Reset simulation  Ctrl+R").clicked() {
                    ui.close_menu();
                    self.sim.reset();
                }
                ui.separator();
                if ui
                    .button("Timing diagram…")
                    .on_hover_text("Record pins and clocks over time; export VCD")
                    .clicked()
                {
                    ui.close_menu();
                    if self.wave.is_none() {
                        let mut w = Waveform::new(&self.project, self.sim_root);
                        w.sample(&self.project, &self.sim);
                        self.wave = Some(w);
                    }
                }
            });
            ui.menu_button("Project", |ui| {
                if ui.button("Add circuit").clicked() {
                    ui.close_menu();
                    self.new_circuit();
                }
                ui.separator();
                if ui
                    .button("Analyze this circuit…")
                    .on_hover_text("Truth table and minimized expressions")
                    .clicked()
                {
                    ui.close_menu();
                    self.open_analysis();
                }
                if ui.button("Build circuit from expressions…").clicked() {
                    ui.close_menu();
                    self.new_analysis();
                }
                ui.separator();
                if ui
                    .button("Test vector…")
                    .on_hover_text("Check this circuit against a Logisim test-vector file")
                    .clicked()
                {
                    ui.close_menu();
                    self.open_testvec();
                }
            });
            ui.menu_button("View", |ui| {
                if ui.button("Zoom to fit   Ctrl+0").clicked() {
                    ui.close_menu();
                    self.fit_next_frame = true;
                }
                if ui.button("Actual size").clicked() {
                    ui.close_menu();
                    self.zoom = 1.0;
                }
                if ui.checkbox(&mut self.dark, "Dark theme").changed() {
                    ui.ctx().set_visuals(if self.dark {
                        egui::Visuals::dark()
                    } else {
                        egui::Visuals::light()
                    });
                }
            });
            ui.menu_button("Help", |ui| {
                if ui.button("Keyboard & mouse").clicked() {
                    ui.close_menu();
                    self.show_help = true;
                }
            });
        });
    }

    fn toolbar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            for (t, label, tip) in [
                (
                    Tool::Poke,
                    "👆 Poke",
                    "Change input pins while simulating (Ctrl+1)",
                ),
                (Tool::Select, "Select", "Select, move and connect (Ctrl+2)"),
                (Tool::Wire, "Wire", "Draw wires (Ctrl+3)"),
            ] {
                if ui
                    .selectable_label(self.tool == t, label)
                    .on_hover_text(tip)
                    .clicked()
                {
                    self.tool = t;
                }
            }
            if let Tool::Place(k) = self.tool {
                ui.label(egui::RichText::new(format!("Placing: {}", k.display_name())).strong());
            }
            ui.separator();
            let run_label = if self.running {
                "⏸ Pause"
            } else {
                "▶ Run clock"
            };
            if ui.button(run_label).on_hover_text("Ctrl+K").clicked() {
                self.running = !self.running;
            }
            if ui
                .button("⏭ Tick")
                .on_hover_text("Advance all clocks half a period (Space)")
                .clicked()
            {
                self.sim.tick();
            }
            if ui
                .button("⟲ Reset")
                .on_hover_text("Reset memory and inputs (Ctrl+R)")
                .clicked()
            {
                self.sim.reset();
            }
            ui.add(
                egui::DragValue::new(&mut self.hz)
                    .range(0.25..=100000.0)
                    .speed(0.5)
                    .suffix(" Hz")
                    .max_decimals(2),
            )
            .on_hover_text("Tick frequency");
            ui.label(format!("tick {}", self.sim.ticks));
            ui.separator();
            if ui
                .button("Analyze")
                .on_hover_text("Truth table and minimized expressions of this circuit")
                .clicked()
            {
                self.open_analysis();
            }
            ui.separator();
            if ui
                .button("Verilog")
                .on_hover_text("Export the current circuit as Verilog (Ctrl+E)")
                .clicked()
            {
                self.export_verilog();
            }
        });
    }

    /// Path bar shown while looking inside a subcircuit instance.
    fn path_bar(&mut self, ui: &mut egui::Ui) {
        if self.inst_path.is_empty() {
            return;
        }
        let d = self.sim.design();
        let mut crumbs = vec![];
        for depth in 0..=self.inst_path.len() {
            if let Some(i) = d.instance_at(&self.inst_path[..depth]) {
                let inst = &d.insts[i as usize];
                let name = self.project.circuits[inst.circuit].name.clone();
                let at = if inst.parent.is_some() {
                    format!(" @{}", inst.loc)
                } else {
                    String::new()
                };
                crumbs.push(format!("{name}{at}"));
            }
        }
        let mut go = None;
        ui.horizontal(|ui| {
            ui.label("Viewing instance:");
            for (depth, c) in crumbs.iter().enumerate() {
                if depth > 0 {
                    ui.label("›");
                }
                let last = depth + 1 == crumbs.len();
                if ui.selectable_label(last, c).clicked() && !last {
                    go = Some(depth);
                }
            }
            ui.label(egui::RichText::new("(Esc goes up)").weak());
        });
        if let Some(depth) = go {
            self.leave_to(depth);
        }
    }

    fn new_circuit(&mut self) {
        let mut k = self.project.circuits.len() + 1;
        while self.project.circuit_index(&format!("circuit{k}")).is_some() {
            k += 1;
        }
        self.add_circuit(Circuit::new(&format!("circuit{k}")));
    }

    fn left_panel(&mut self, ui: &mut egui::Ui) {
        ui.heading("Circuits");
        let mut switch_to = None;
        let names: Vec<String> = self
            .project
            .circuits
            .iter()
            .map(|c| c.name.clone())
            .collect();
        for (i, n) in names.iter().enumerate() {
            let label = if i == self.project.main {
                format!("{n}  ★")
            } else {
                n.clone()
            };
            if ui.selectable_label(i == self.cur, label).clicked() {
                switch_to = Some(i);
            }
        }
        if let Some(i) = switch_to {
            self.switch_circuit(i);
        }
        ui.horizontal(|ui| {
            if ui.small_button("+ New").clicked() {
                self.new_circuit();
            }
            if ui
                .small_button("★ Main")
                .on_hover_text("Make this the main circuit")
                .clicked()
            {
                self.project.main = self.cur;
                self.dirty = true;
            }
            if self.project.circuits.len() > 1
                && ui
                    .small_button("🗑")
                    .on_hover_text("Delete this circuit")
                    .clicked()
            {
                let users: Vec<String> = (0..self.project.circuits.len())
                    .filter(|&j| j != self.cur && self.project.depends_on(j, self.cur))
                    .map(|j| self.project.circuits[j].name.clone())
                    .collect();
                if !users.is_empty() {
                    self.set_status(format!(
                        "Can't delete {}: it is used in {}",
                        self.circ().name,
                        users.join(", ")
                    ));
                    return;
                }
                self.hex = None;
                self.project.circuits.remove(self.cur);
                if self.project.main >= self.cur && self.project.main > 0 {
                    self.project.main -= 1;
                }
                self.undo.clear();
                self.redo.clear();
                self.dirty = true;
                let target = self.cur.saturating_sub(1);
                self.cur = usize::MAX;
                self.switch_circuit(target);
            }
        });
        ui.horizontal(|ui| {
            ui.label("Name:");
            let mut name = self.circ().name.clone();
            if ui.text_edit_singleline(&mut name).changed()
                && !name.trim().is_empty()
                && self.project.circuit_index(&name).is_none()
            {
                // also renames every instance of it
                self.project.rename_circuit(self.cur, &name);
                self.dirty = true;
                self.rebuild();
            }
        });
        ui.separator();
        ui.heading("Components");
        let pal = self.pal();
        egui::ScrollArea::vertical().show(ui, |ui| {
            if self.project.circuits.len() > 1 {
                egui::CollapsingHeader::new("This project")
                    .default_open(true)
                    .show(ui, |ui| {
                        for j in 0..self.project.circuits.len() {
                            if j == self.cur {
                                continue;
                            }
                            let name = self.project.circuits[j].name.clone();
                            // placing it here would make a circuit contain itself
                            let recursive = self.project.depends_on(j, self.cur);
                            let selected = self.tool == Tool::Place(Kind::Subcircuit)
                                && self.template.circuit == name;
                            let resp = ui
                                .add_enabled(
                                    !recursive,
                                    egui::SelectableLabel::new(selected, format!("▣ {name}")),
                                )
                                .on_hover_text("Place an instance of this circuit")
                                .on_disabled_hover_text(
                                    "Uses this circuit, so it can't be placed here",
                                );
                            if resp.clicked() {
                                self.tool = Tool::Place(Kind::Subcircuit);
                                self.template = self.subcircuit_template(j);
                                self.clear_selection();
                            }
                        }
                    });
            }
            for (group, kinds) in Kind::PALETTE {
                egui::CollapsingHeader::new(*group)
                    .default_open(true)
                    .show(ui, |ui| {
                        for &k in *kinds {
                            let selected = self.tool == Tool::Place(k);
                            let (rect, resp) = ui.allocate_exact_size(
                                Vec2::new(ui.available_width(), 26.0),
                                Sense::click(),
                            );
                            if selected || resp.hovered() {
                                ui.painter().rect_filled(
                                    rect,
                                    4.0,
                                    ui.visuals()
                                        .widgets
                                        .hovered
                                        .weak_bg_fill
                                        .gamma_multiply(if selected { 1.6 } else { 1.0 }),
                                );
                            }
                            let icon = Rect::from_min_size(
                                rect.min + Vec2::new(4.0, 1.0),
                                Vec2::new(32.0, 24.0),
                            );
                            draw::icon(&ui.painter_at(icon), icon, k, pal);
                            ui.painter().text(
                                Pos2::new(rect.min.x + 44.0, rect.center().y),
                                Align2::LEFT_CENTER,
                                k.display_name(),
                                FontId::proportional(13.0),
                                ui.visuals().text_color(),
                            );
                            if resp.clicked() {
                                self.tool = Tool::Place(k);
                                self.template = k.default_attrs();
                                self.clear_selection();
                            }
                        }
                    });
            }
        });
    }

    fn right_panel(&mut self, ui: &mut egui::Ui) {
        if let Tool::Place(k) = self.tool {
            ui.heading(k.display_name());
            ui.label(egui::RichText::new("New components get these settings").weak());
            ui.separator();
            let mut tmp = Component {
                kind: k,
                loc: Pt::new(0, 0),
                attrs: self.template.clone(),
            };
            props::edit(ui, &mut tmp);
            tmp.normalize();
            self.template = tmp.attrs;
            return;
        }
        if self.sel_comps.len() == 1 && self.sel_wires.is_empty() {
            let i = *self.sel_comps.iter().next().unwrap();
            let mut comp = self.circ().components[i].clone();
            ui.heading(comp.kind.display_name());
            ui.label(egui::RichText::new(format!("at {}", comp.loc)).weak());
            ui.separator();
            props::edit(ui, &mut comp);
            comp.normalize();
            if comp != self.circ().components[i] {
                self.edit(|c| change_with_wires(c, i, |k| *k = comp));
            }
            let kind = self.circ().components[i].kind;
            match self.sim.state_in(self.inst, i) {
                CompState::Register { q, .. } | CompState::Counter { q, .. } => {
                    ui.separator();
                    ui.label(format!(
                        "Stored value: 0x{} ({})",
                        q.to_hex_string(),
                        q.to_u64().map(|v| v.to_string()).unwrap_or("-".into())
                    ));
                }
                _ => {}
            }
            ui.separator();
            match kind {
                Kind::Rom | Kind::Ram => {
                    if ui
                        .button("Edit contents…")
                        .on_hover_text("Hex editor (or poke the component)")
                        .clicked()
                    {
                        self.open_memory(i);
                    }
                }
                Kind::Subcircuit => {
                    if ui
                        .button("Look inside ▸")
                        .on_hover_text("Show this instance's values (double-click)")
                        .clicked()
                    {
                        self.enter_instance(i);
                    }
                    let name = self.circ().components[i].attrs.circuit.clone();
                    if let Some(j) = self.project.circuit_index(&name) {
                        if ui
                            .button("Edit circuit")
                            .on_hover_text("Open the circuit itself")
                            .clicked()
                        {
                            self.switch_circuit(j);
                        }
                    }
                }
                _ => {}
            }
            return;
        }
        if !self.sel_comps.is_empty() || !self.sel_wires.is_empty() {
            ui.heading("Selection");
            ui.label(format!(
                "{} components, {} wires",
                self.sel_comps.len(),
                self.sel_wires.len()
            ));
            ui.label(
                egui::RichText::new("R or arrow keys rotate • Del deletes • Ctrl+D duplicates")
                    .weak(),
            );
            return;
        }
        ui.heading("Circuit");
        let c = self.circ();
        ui.label(format!(
            "{} components • {} wires • {} nets",
            c.components.len(),
            c.wires.len(),
            self.nl.num_nets
        ));
        if !self.nl.conflicts.is_empty() {
            ui.colored_label(
                self.pal().conflict,
                format!(
                    "{} bit-width conflicts (orange wires)",
                    self.nl.conflicts.len()
                ),
            );
        }
        ui.separator();
        ui.label(egui::RichText::new("Appearance as a subcircuit").strong());
        let (mut app, mut fixed) = (c.appearance, c.fixed_box);
        let has_custom = c.custom.is_some();
        use logisim_core::subcirc::Appearance;
        egui::ComboBox::from_id_salt("circapp")
            .selected_text(match app {
                Appearance::Classic => "Classic Logisim",
                Appearance::Evolution => "Logisim-Evolution",
                Appearance::HolyCross => "Holy Cross",
                Appearance::Custom => "Custom",
            })
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut app, Appearance::Evolution, "Logisim-Evolution");
                ui.selectable_value(&mut app, Appearance::Classic, "Classic Logisim");
                ui.selectable_value(&mut app, Appearance::HolyCross, "Holy Cross");
                if has_custom {
                    ui.selectable_value(&mut app, Appearance::Custom, "Custom");
                }
            });
        if app == Appearance::Evolution {
            ui.checkbox(&mut fixed, "Fixed box width");
        }
        if (app, fixed) != (c.appearance, c.fixed_box) {
            self.edit(|c| {
                c.appearance = app;
                c.fixed_box = fixed;
            });
        }
        let c = self.circ();
        let users = (0..self.project.circuits.len())
            .filter(|&j| j != self.cur && self.project.depends_on(j, self.cur))
            .count();
        if users > 0 {
            ui.label(egui::RichText::new(format!("Used in {users} other circuit(s).")).weak());
        }
        let _ = c;
        ui.separator();
        ui.label(egui::RichText::new("Tips").strong());
        ui.label("• Drag from any port or wire end to draw a wire.");
        ui.label("• Right- or middle-drag pans; Ctrl+scroll or pinch zooms.");
        ui.label("• Use the Poke tool (Ctrl+1) to flip input pins.");
        ui.label("• Space ticks the clock once.");
        ui.label("• Double-click a subcircuit to look inside it.");
        ui.label("• Poke a RAM or ROM to edit its contents.");
    }

    fn status_bar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            if self.sim.oscillating {
                ui.colored_label(self.pal().error, "⚠ Oscillation: the circuit never settles");
            } else {
                ui.colored_label(self.pal().one, "Stable");
            }
            ui.separator();
            ui.label(&self.status);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if let Some(p) = self.hover {
                    ui.label(format!("{}  {:.0}%", p, self.zoom * 100.0));
                }
                if !self.warnings.is_empty()
                    && ui
                        .small_button(format!("⚠ {} warnings", self.warnings.len()))
                        .clicked()
                {
                    self.show_warnings = true;
                }
            });
        });
    }

    fn canvas(&mut self, ui: &mut egui::Ui) {
        let (resp, painter) = ui.allocate_painter(ui.available_size(), Sense::click_and_drag());
        let rect = resp.rect;
        if self.fit_next_frame {
            self.fit(rect);
            self.fit_next_frame = false;
        }
        let pal = self.pal();
        painter.rect_filled(rect, 0.0, pal.bg);

        // ---- zoom & scroll
        let (zoom_delta, scroll, hover_pos, shift) = ui.input(|i| {
            (
                i.zoom_delta(),
                i.smooth_scroll_delta,
                i.pointer.hover_pos(),
                i.modifiers.shift,
            )
        });
        if resp.hovered() {
            if let Some(hp) = hover_pos {
                if zoom_delta != 1.0 {
                    let new_zoom = (self.zoom * zoom_delta).clamp(0.1, 8.0);
                    let origin = rect.min + self.pan;
                    let world = (hp - origin) / self.zoom;
                    self.zoom = new_zoom;
                    self.pan = hp - rect.min - world * new_zoom;
                } else if scroll != Vec2::ZERO {
                    self.pan += scroll;
                }
            }
        }
        let xf = Xf {
            origin: rect.min + self.pan,
            zoom: self.zoom,
        };
        let world = |p: Pos2| xf.to_world(p);
        self.hover = hover_pos.filter(|p| rect.contains(*p)).map(|p| {
            let (x, y) = world(p);
            Pt::new(x.round() as i32, y.round() as i32).snap()
        });

        // ---- pointer interaction
        let pointer = resp.interact_pointer_pos().or(hover_pos);
        if resp.drag_started_by(PointerButton::Secondary)
            || resp.drag_started_by(PointerButton::Middle)
        {
            self.drag = Drag::Pan;
        }
        if resp.drag_started_by(PointerButton::Primary) {
            // Use where the button went down, not where the drag threshold was crossed.
            let origin = ui
                .input(|i| i.pointer.press_origin())
                .or(resp.interact_pointer_pos());
            if let Some(pp) = origin {
                let (x, y) = world(pp);
                let snapped = Pt::new(x.round() as i32, y.round() as i32).snap();
                self.drag = match self.tool {
                    Tool::Wire => Drag::Wire {
                        start: self.port_near(x, y).unwrap_or(snapped),
                        end: snapped,
                        horiz_first: None,
                    },
                    Tool::Select => {
                        if let Some(p) = self.port_near(x, y) {
                            Drag::Wire {
                                start: p,
                                end: p,
                                horiz_first: None,
                            }
                        } else if let Some(ci) = self.comp_at(x, y) {
                            if !self.sel_comps.contains(&ci) {
                                if !shift {
                                    self.clear_selection();
                                }
                                self.sel_comps.insert(ci);
                            }
                            Drag::Move {
                                start: (x, y),
                                delta: Pt::new(0, 0),
                            }
                        } else if let Some(wi) = self.wire_at(x, y) {
                            if !self.sel_wires.contains(&wi) {
                                if !shift {
                                    self.clear_selection();
                                }
                                self.sel_wires.insert(wi);
                            }
                            Drag::Move {
                                start: (x, y),
                                delta: Pt::new(0, 0),
                            }
                        } else {
                            if !shift {
                                self.clear_selection();
                            }
                            Drag::Band { start: pp, end: pp }
                        }
                    }
                    Tool::Poke => Drag::Pan,
                    Tool::Place(_) => Drag::None,
                };
            }
        }
        if resp.dragged() {
            match &mut self.drag {
                Drag::Pan => self.pan += resp.drag_delta(),
                Drag::Move { start, delta } => {
                    if let Some(pp) = pointer {
                        let (x, y) = world(pp);
                        *delta =
                            Pt::new((x - start.0).round() as i32, (y - start.1).round() as i32)
                                .snap();
                    }
                }
                Drag::Wire {
                    start,
                    end,
                    horiz_first,
                } => {
                    if let Some(pp) = pointer {
                        let (x, y) = world(pp);
                        *end = Pt::new(x.round() as i32, y.round() as i32).snap();
                        if horiz_first.is_none() && *end != *start {
                            *horiz_first = Some((end.x - start.x).abs() >= (end.y - start.y).abs());
                        }
                    }
                }
                Drag::Band { end, .. } => {
                    if let Some(pp) = pointer {
                        *end = pp;
                    }
                }
                Drag::None => {}
            }
        }
        if resp.drag_stopped() {
            match std::mem::replace(&mut self.drag, Drag::None) {
                Drag::Move { delta, .. } if delta != Pt::new(0, 0) => {
                    let comps: Vec<usize> = self.sel_comps.iter().copied().collect();
                    let wires: Vec<usize> = self.sel_wires.iter().copied().collect();
                    let moved: Vec<Wire> = wires
                        .iter()
                        .map(|&i| {
                            let w = self.circ().wires[i];
                            Wire::new(w.a.add(delta), w.b.add(delta))
                        })
                        .collect();
                    // attached wires stretch to follow
                    self.edit(|c| move_selection(c, &comps, &wires, delta));
                    let c = self.circ();
                    self.sel_wires = c
                        .wires
                        .iter()
                        .enumerate()
                        .filter(|(_, w)| moved.iter().any(|m| m.contains(w.a) && m.contains(w.b)))
                        .map(|(i, _)| i)
                        .collect();
                }
                Drag::Wire {
                    start,
                    end,
                    horiz_first,
                } if start != end => {
                    let corner = if horiz_first.unwrap_or(true) {
                        Pt::new(end.x, start.y)
                    } else {
                        Pt::new(start.x, end.y)
                    };
                    self.edit(|c| {
                        c.wires.push(Wire::new(start, corner));
                        c.wires.push(Wire::new(corner, end));
                        c.wires.retain(|w| !w.is_empty());
                    });
                    self.set_status(format!("Wire {start} to {end}"));
                }
                Drag::Band { start, end } => {
                    let (a, b) = (world(start), world(end));
                    let r = logisim_core::Rect::from_pts(
                        Pt::new(a.0 as i32, a.1 as i32),
                        Pt::new(b.0 as i32, b.1 as i32),
                    );
                    let c = self.circ();
                    let comps: Vec<usize> = c
                        .components
                        .iter()
                        .enumerate()
                        .filter(|(_, k)| r.intersects(k.bounds()))
                        .map(|(i, _)| i)
                        .collect();
                    let wires: Vec<usize> = c
                        .wires
                        .iter()
                        .enumerate()
                        .filter(|(_, w)| r.contains(w.a) && r.contains(w.b))
                        .map(|(i, _)| i)
                        .collect();
                    self.sel_comps.extend(comps);
                    self.sel_wires.extend(wires);
                }
                _ => {}
            }
        }
        if resp.clicked() {
            if let Some(pp) = resp.interact_pointer_pos() {
                let (x, y) = world(pp);
                let snapped = Pt::new(x.round() as i32, y.round() as i32).snap();
                match self.tool {
                    Tool::Place(k) => {
                        if k == Kind::Subcircuit {
                            match self.project.circuit_index(&self.template.circuit) {
                                Some(j) if !self.project.depends_on(j, self.cur) => {}
                                _ => {
                                    self.set_status("A circuit can't contain itself.");
                                    return;
                                }
                            }
                        }
                        let comp = Component {
                            kind: k,
                            loc: snapped,
                            attrs: self.template.clone(),
                        };
                        self.edit(|c| c.components.push(comp));
                        self.set_status(format!(
                            "Placed {} at {snapped} — Esc to stop placing",
                            k.display_name()
                        ));
                    }
                    Tool::Poke => self.poke(x, y, pp, xf),
                    Tool::Select | Tool::Wire => {
                        if !shift {
                            self.clear_selection();
                        }
                        if let Some(ci) = self.comp_at(x, y) {
                            if !self.sel_comps.remove(&ci) {
                                self.sel_comps.insert(ci);
                            }
                        } else if let Some(wi) = self.wire_at(x, y) {
                            if !self.sel_wires.remove(&wi) {
                                self.sel_wires.insert(wi);
                            }
                        }
                    }
                }
            }
        }
        if resp.double_clicked() && matches!(self.tool, Tool::Select | Tool::Poke) {
            if let Some(pp) = resp.interact_pointer_pos() {
                let (x, y) = world(pp);
                match self.comp_at(x, y) {
                    Some(ci) if self.circ().components[ci].kind == Kind::Subcircuit => {
                        self.enter_instance(ci)
                    }
                    // double-click an input pin pokes it, like a quick toggle
                    _ if self.tool == Tool::Select => self.poke(x, y, pp, xf),
                    _ => {}
                }
            }
        }
        // buttons are pressed while the mouse button is held (Poke tool)
        if self.tool == Tool::Poke {
            let (pressed, released) =
                ui.input(|i| (i.pointer.primary_pressed(), i.pointer.primary_released()));
            if pressed && resp.hovered() {
                if let Some(hp) = hover_pos {
                    let (x, y) = world(hp);
                    if let Some(ci) = self.comp_at(x, y) {
                        if self.circ().components[ci].kind == Kind::Button {
                            self.sim.set_button(self.inst, ci, true);
                            self.held_button = Some((self.inst, ci));
                        }
                    }
                }
            }
            if released {
                if let Some((inst, ci)) = self.held_button.take() {
                    self.sim.set_button(inst, ci, false);
                }
            }
        }

        // ---- paint
        self.paint(&painter, rect, xf, pal);

        // ---- hover info
        if let (Some(hp), Drag::None) = (hover_pos, &self.drag) {
            if rect.contains(hp) {
                let (x, y) = world(hp);
                let info = if let Some(p) = self.port_near(x, y) {
                    self.nl.point_bundle.get(&p).map(|&b| {
                        (
                            format!("{p}"),
                            self.sim.bundle_value_in(self.inst, b),
                            self.nl.bundles[b as usize].width_conflict,
                        )
                    })
                } else if let Some(wi) = self.wire_at(x, y) {
                    let b = self.nl.wire_bundle[wi];
                    Some((
                        "wire".to_string(),
                        self.sim.bundle_value_in(self.inst, b),
                        self.nl.bundles[b as usize].width_conflict,
                    ))
                } else {
                    None
                };
                if let Some((what, v, conflict)) = info {
                    resp.clone().on_hover_ui_at_pointer(|ui| {
                        ui.label(egui::RichText::new(what).weak());
                        ui.monospace(format!(
                            "{} bit{}",
                            v.width,
                            if v.width == 1 { "" } else { "s" }
                        ));
                        ui.monospace(format!("bin {}", v.to_bin_string()));
                        if v.width > 1 {
                            ui.monospace(format!("hex {}", v.to_hex_string()));
                        }
                        if let Some(n) = v.to_u64() {
                            ui.monospace(format!("dec {n}"));
                        }
                        if conflict {
                            ui.colored_label(
                                Color32::from_rgb(255, 160, 40),
                                "bit-width conflict here",
                            );
                        }
                    });
                }
            }
        }
    }

    fn poke(&mut self, x: f32, y: f32, pp: Pos2, xf: Xf) {
        self.kbd_focus = None;
        let Some(ci) = self.comp_at(x, y) else { return };
        let comp = self.circ().components[ci].clone();
        match comp.kind {
            Kind::Keyboard => {
                self.kbd_focus = Some((self.inst, ci));
                self.set_status(
                    "Typing into the keyboard — Enter and Backspace are sent too. Esc stops.",
                );
            }
            Kind::Pin if !comp.attrs.output => {
                if self.inst != 0 {
                    self.set_status(
                        "Inside a subcircuit, input pins are driven by the circuit above.",
                    );
                    return;
                }
                if let (Some(bit), CompState::Pin(v)) = (
                    draw::pin_bit_at(&comp, xf, pp),
                    self.sim.state_in(self.inst, ci).clone(),
                ) {
                    let mut nv = v;
                    nv.val ^= 1 << bit;
                    self.sim
                        .set_pin_in(self.inst, ci, Value::from_u64(v.width, nv.val));
                }
            }
            Kind::Clock => self.sim.tick(),
            Kind::DipSwitch => {
                if let Some(i) = draw::dip_switch_rects(&comp, xf)
                    .iter()
                    .position(|r| r.expand(xf.s(3.0)).contains(pp))
                {
                    self.sim.toggle_dip(self.inst, ci, i as u8);
                }
            }
            Kind::Rom | Kind::Ram => self.open_memory(ci),
            _ => {}
        }
    }

    fn paint(&self, p: &egui::Painter, rect: Rect, xf: Xf, pal: Palette) {
        let c = self.circ();
        // grid
        let step = 10.0 * xf.zoom;
        if step >= 6.0 {
            let (wx0, wy0) = xf.to_world(rect.min);
            let (wx1, wy1) = xf.to_world(rect.max);
            let every = if step < 12.0 { 5 } else { 1 };
            let mut gx = (wx0 / 10.0).floor() as i32;
            while (gx as f32) * 10.0 <= wx1 {
                if gx % every == 0 {
                    let mut gy = (wy0 / 10.0).floor() as i32;
                    while (gy as f32) * 10.0 <= wy1 {
                        if gy % every == 0 {
                            p.circle_filled(
                                xf.f(gx as f32 * 10.0, gy as f32 * 10.0),
                                (xf.zoom * 0.9).clamp(0.6, 1.4),
                                pal.grid,
                            );
                        }
                        gy += 1;
                    }
                }
                gx += 1;
            }
        }

        let move_delta = match &self.drag {
            Drag::Move { delta, .. } => *delta,
            _ => Pt::new(0, 0),
        };
        // while dragging, show the wires as they will be re-routed
        if move_delta != Pt::new(0, 0) {
            let mut pc = c.clone();
            let comps: Vec<usize> = self.sel_comps.iter().copied().collect();
            let wires: Vec<usize> = self.sel_wires.iter().copied().collect();
            move_selection(&mut pc, &comps, &wires, move_delta);
            for w in &pc.wires {
                draw::wire(p, xf, w.a, w.b, None, false, pal);
            }
        }
        // wires (only those on screen; each bundle's value is looked up once)
        let visible = rect.expand(40.0);
        let mut bundle_vals: HashMap<u32, Value> = HashMap::new();
        for (i, w) in c.wires.iter().enumerate() {
            if move_delta != Pt::new(0, 0) {
                break;
            }
            let wr = Rect::from_two_pos(xf.pt(w.a), xf.pt(w.b));
            if !visible.intersects(wr) {
                continue;
            }
            let b = self.nl.wire_bundle.get(i).copied().unwrap_or(0);
            let bundle = self.nl.bundles.get(b as usize);
            let v = bundle.filter(|bd| bd.width > 0).map(|_| {
                *bundle_vals
                    .entry(b)
                    .or_insert_with(|| self.sim.bundle_value_in(self.inst, b))
            });
            let conflict = bundle.map(|bd| bd.width_conflict).unwrap_or(false);
            let d = if self.sel_wires.contains(&i) {
                move_delta
            } else {
                Pt::new(0, 0)
            };
            if self.sel_wires.contains(&i) {
                p.line_segment(
                    [xf.pt(w.a.add(d)), xf.pt(w.b.add(d))],
                    Stroke::new(xf.s(8.0), pal.select.gamma_multiply(0.35)),
                );
            }
            draw::wire(p, xf, w.a.add(d), w.b.add(d), v, conflict, pal);
        }
        if move_delta == Pt::new(0, 0) {
            for pt in &self.junctions {
                if !visible.contains(xf.pt(*pt)) {
                    continue;
                }
                let v = self.nl.point_bundle.get(pt).map(|&b| {
                    *bundle_vals
                        .entry(b)
                        .or_insert_with(|| self.sim.bundle_value_in(self.inst, b))
                });
                draw::junction(p, xf, *pt, v, pal);
            }
        }
        // components
        for (i, k) in c.components.iter().enumerate() {
            let selected = self.sel_comps.contains(&i);
            let moved;
            let comp = if selected && move_delta != Pt::new(0, 0) {
                moved = Component {
                    loc: k.loc.add(move_delta),
                    ..k.clone()
                };
                &moved
            } else {
                k
            };
            let br = xf.rect(comp.bounds());
            if !visible.intersects(br) {
                continue;
            }
            let view = CompView {
                ports: (0..self.nl.ports.get(i).map(|v| v.len()).unwrap_or(0))
                    .map(|pi| Some(self.sim.port_value_in(self.inst, i, pi)))
                    .collect(),
                state: Some(self.sim.state_in(self.inst, i)),
                connected: self
                    .nl
                    .ports
                    .get(i)
                    .map(|v| v.iter().map(|pc| pc.connected).collect())
                    .unwrap_or_default(),
                tick: self.sim.ticks,
                focused: self.kbd_focus == Some((self.inst, i)),
            };
            draw::component(p, xf, comp, &view, pal, 1.0);
            if selected {
                p.rect_stroke(
                    br.expand(xf.s(3.0)),
                    xf.s(3.0),
                    Stroke::new(1.5_f32, pal.select),
                    egui::StrokeKind::Outside,
                );
            }
        }
        // previews
        match &self.drag {
            Drag::Wire {
                start,
                end,
                horiz_first,
            } => {
                let corner = if horiz_first.unwrap_or(true) {
                    Pt::new(end.x, start.y)
                } else {
                    Pt::new(start.x, end.y)
                };
                let s = Stroke::new(xf.s(2.6), pal.select);
                p.line_segment([xf.pt(*start), xf.pt(corner)], s);
                p.line_segment([xf.pt(corner), xf.pt(*end)], s);
                p.circle_filled(xf.pt(*end), xf.s(3.0), pal.select);
            }
            Drag::Band { start, end } => {
                let r = Rect::from_two_pos(*start, *end);
                p.rect(
                    r,
                    0.0,
                    pal.select.gamma_multiply(0.08),
                    Stroke::new(1.0_f32, pal.select),
                    egui::StrokeKind::Inside,
                );
            }
            _ => {}
        }
        if let (Tool::Place(k), Some(h)) = (self.tool, self.hover) {
            let ghost = Component {
                kind: k,
                loc: h,
                attrs: self.template.clone(),
            };
            let view = CompView {
                ports: vec![],
                state: None,
                connected: vec![],
                tick: 0,
                focused: false,
            };
            draw::component(p, xf, &ghost, &view, pal, 0.55);
        }
        // port hover highlight in wiring tools
        if matches!(self.tool, Tool::Select | Tool::Wire)
            && matches!(self.drag, Drag::None | Drag::Wire { .. })
        {
            if let Some(hp) = p
                .ctx()
                .input(|i| i.pointer.hover_pos())
                .filter(|h| rect.contains(*h))
            {
                let (x, y) = xf.to_world(hp);
                if let Some(pt) = self.port_near(x, y) {
                    p.circle_stroke(xf.pt(pt), xf.s(6.0), Stroke::new(1.5_f32, pal.select));
                }
            }
        }
        if c.components.is_empty() && c.wires.is_empty() {
            p.text(
                rect.center(),
                Align2::CENTER_CENTER,
                "Empty circuit — choose a component on the left and click to place it.\nOpen an existing Logisim-Evolution .circ with Ctrl+O, or drop one here.",
                FontId::proportional(15.0),
                pal.ink.gamma_multiply(0.5),
            );
        }
    }

    fn dialogs(&mut self, ctx: &egui::Context) {
        if let Some(pending) = &self.pending {
            let what = match pending {
                Pending::New => "starting a new project",
                Pending::Open(_) => "opening another file",
                Pending::Quit => "quitting",
            };
            let mut choice = None;
            egui::Window::new("Unsaved changes")
                .collapsible(false)
                .resizable(false)
                .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
                .show(ctx, |ui| {
                    ui.label(format!("Save your changes before {what}?"));
                    ui.horizontal(|ui| {
                        if ui.button("Save").clicked() {
                            choice = Some(0);
                        }
                        if ui.button("Don't save").clicked() {
                            choice = Some(1);
                        }
                        if ui.button("Cancel").clicked() {
                            choice = Some(2);
                        }
                    });
                });
            match choice {
                Some(0) => {
                    if self.save(false) {
                        let p = self.pending.take().unwrap();
                        self.run_pending(p);
                    }
                }
                Some(1) => {
                    self.dirty = false;
                    let p = self.pending.take().unwrap();
                    self.run_pending(p);
                }
                Some(2) => self.pending = None,
                _ => {}
            }
        }
        if let Some((name, code, warns)) = &self.verilog {
            let mut open = true;
            let (name, code, warns) = (name.clone(), code.clone(), warns.clone());
            egui::Window::new(format!("Verilog — {name}"))
                .open(&mut open)
                .default_size([640.0, 520.0])
                .show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        if ui.button("📋 Copy").clicked() {
                            ui.ctx().copy_text(code.clone());
                            self.status = "Verilog copied to clipboard".into();
                        }
                        if ui.button("💾 Save .v…").clicked() {
                            if let Some(path) = rfd::FileDialog::new()
                                .add_filter("Verilog", &["v"])
                                .set_file_name(format!("{name}.v"))
                                .save_file()
                            {
                                self.status = match std::fs::write(&path, &code) {
                                    Ok(()) => format!("Wrote {}", path.display()),
                                    Err(e) => format!("Could not write: {e}"),
                                };
                            }
                        }
                    });
                    for w in &warns {
                        ui.colored_label(Color32::from_rgb(255, 170, 60), format!("⚠ {w}"));
                    }
                    ui.separator();
                    egui::ScrollArea::both().show(ui, |ui| {
                        ui.add(
                            egui::TextEdit::multiline(&mut code.as_str())
                                .code_editor()
                                .desired_width(f32::INFINITY),
                        );
                    });
                });
            if !open {
                self.verilog = None;
            }
        }
        self.memory_window(ctx);
        if let Some(mut w) = self.wave.take() {
            let mut open = true;
            w.show(ctx, &mut open, &self.project, self.dark);
            if let Some(s) = w.status.take() {
                self.set_status(s);
            }
            if open {
                self.wave = Some(w);
            }
        }
        if let Some(mut w) = self.testvec.take() {
            let mut open = true;
            w.show(ctx, &mut open, &self.project);
            if open {
                self.testvec = Some(w);
            }
        }
        if let Some(mut w) = self.analysis.take() {
            let mut open = true;
            let act = w.show(ctx, &mut open);
            if open {
                self.analysis = Some(w);
            }
            if let Some(AnalysisAction::Build(c)) = act {
                let name = c.name.clone();
                self.add_circuit(c);
                self.set_status(format!("Built {name} from the truth table"));
            }
        }
        if self.show_warnings {
            let mut open = true;
            egui::Window::new("Warnings")
                .open(&mut open)
                .default_width(520.0)
                .show(ctx, |ui| {
                    egui::ScrollArea::vertical()
                        .max_height(300.0)
                        .show(ui, |ui| {
                            for w in &self.warnings {
                                ui.label(format!("• {w}"));
                            }
                        });
                });
            self.show_warnings = open;
        }
        if self.show_help {
            let mut open = true;
            egui::Window::new("Keyboard & mouse")
                .open(&mut open)
                .show(ctx, |ui| {
                    egui::Grid::new("help").striped(true).show(ui, |ui| {
                        for (k, d) in [
                            ("Drag from a port / wire end", "Draw a wire"),
                            ("Right / middle drag, scroll", "Pan"),
                            ("Ctrl + scroll, pinch", "Zoom"),
                            ("Ctrl+1 / Ctrl+2 / Ctrl+3", "Poke / Select / Wire tool"),
                            (
                                "R, arrow keys",
                                "Rotate selection or the component being placed",
                            ),
                            ("2 … 9", "Set number of gate inputs"),
                            ("Del / Backspace", "Delete selection"),
                            ("Ctrl+C / X / V / D", "Copy / cut / paste / duplicate"),
                            ("Ctrl+Z / Ctrl+Y", "Undo / redo"),
                            ("Space or Ctrl+T", "Tick clocks once"),
                            ("Ctrl+K", "Run / pause the clock"),
                            ("Ctrl+R", "Reset simulation"),
                            ("Ctrl+E", "Export Verilog"),
                            ("Ctrl+0", "Zoom to fit"),
                            ("Double-click input pin", "Toggle it (in Select tool)"),
                            ("Esc", "Back to Select, clear selection"),
                        ] {
                            ui.monospace(k);
                            ui.label(d);
                            ui.end_row();
                        }
                    });
                });
            self.show_help = open;
        }
    }
}

/// Points where three or more wire ends and ports meet, including at least two wires.
pub(crate) fn junction_points(c: &Circuit) -> Vec<Pt> {
    let mut ends: HashMap<Pt, (u32, u32)> = HashMap::new(); // (wire ends, ports)
    for w in &c.wires {
        ends.entry(w.a).or_default().0 += 1;
        ends.entry(w.b).or_default().0 += 1;
    }
    for k in &c.components {
        for q in k.port_locs() {
            if let Some(e) = ends.get_mut(&q) {
                e.1 += 1;
            }
        }
    }
    let mut out: Vec<Pt> = ends
        .into_iter()
        .filter(|(_, (w, ports))| *w >= 2 && w + ports >= 3)
        .map(|(p, _)| p)
        .collect();
    out.sort_by_key(|p| (p.x, p.y));
    out
}

impl App {
    fn memory_window(&mut self, ctx: &egui::Context) {
        let Some(mut he) = self.hex.take() else {
            return;
        };
        // the component may have been deleted or the view changed
        let valid = he.circuit == self.cur
            && self
                .circ()
                .components
                .get(he.comp)
                .map(|k| matches!(k.kind, Kind::Rom | Kind::Ram))
                .unwrap_or(false);
        if !valid {
            return;
        }
        let k = self.circ().components[he.comp].clone();
        if let MemTarget::Ram { inst } = he.target {
            if inst != self.inst {
                return;
            }
        }
        let ram_mem;
        let mem = match he.target {
            MemTarget::Rom => &*k.attrs.contents,
            MemTarget::Ram { inst } => match self.sim.state_in(inst, he.comp) {
                CompState::Ram { mem, .. } => {
                    ram_mem = mem.clone();
                    &ram_mem
                }
                _ => return,
            },
        };
        let live = self.sim.port_value_in(self.inst, he.comp, 0).to_u64();
        let mut open = true;
        let acts = he.show(ctx, &mut open, mem, k.attrs.addr_width, k.attrs.width, live);
        let ci = he.comp;
        for a in acts {
            match (a, he.target) {
                (HexAction::Status(s), _) => self.set_status(s),
                (HexAction::Set(addr, v), MemTarget::Rom) => self.edit(|c| {
                    Arc::make_mut(&mut c.components[ci].attrs.contents).set(addr, v);
                }),
                (HexAction::Load(img), MemTarget::Rom) => self.edit(|c| {
                    c.components[ci].attrs.contents = Arc::new(img);
                }),
                (HexAction::Set(addr, v), MemTarget::Ram { inst }) => {
                    self.sim.set_ram_word(inst, ci, addr, v)
                }
                (HexAction::Load(img), MemTarget::Ram { inst }) => self.sim.load_ram(inst, ci, img),
            }
        }
        if open {
            self.hex = Some(he);
        }
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // clock
        if self.running {
            // Tick by wall-clock time, and only wake up when the next tick is due
            // (or at most ~60 times a second), instead of redrawing continuously.
            let now = std::time::Instant::now();
            let last = self.last_clock.unwrap_or(now);
            let dt = now.duration_since(last).as_secs_f32().min(1.0);
            self.last_clock = Some(now);
            self.tick_accum += dt * self.hz;
            let mut n = 0;
            // Timers can wake us a few milliseconds early: count a tick that is
            // due within 5 ms as due now, rather than drawing an extra frame for it.
            let slack = 0.005 * self.hz;
            while self.tick_accum + slack >= 1.0 && n < 20_000 {
                self.sim.tick();
                if let Some(w) = &mut self.wave {
                    w.sample(&self.project, &self.sim);
                }
                self.tick_accum -= 1.0;
                n += 1;
            }
            self.tick_accum = self.tick_accum.max(0.0);
            if n == 20_000 {
                self.tick_accum = 0.0;
            }
            let until_next = ((1.0 - self.tick_accum) / self.hz).clamp(1.0 / 60.0, 1.0) as f64;
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(until_next));
        } else {
            self.last_clock = None;
        }
        // dropped files
        let dropped: Vec<PathBuf> = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .filter_map(|f| f.path.clone())
                .collect()
        });
        if let Some(p) = dropped.into_iter().next() {
            self.request(Pending::Open(Some(p)));
        }
        // close with unsaved changes
        if ctx.input(|i| i.viewport().close_requested()) && self.dirty && !self.allow_close {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.pending = Some(Pending::Quit);
        }
        if self.allow_close {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        let title = format!(
            "{}{} — Logisim-RS",
            if self.dirty { "• " } else { "" },
            self.path
                .as_ref()
                .and_then(|p| p.file_name())
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_else(|| "Untitled".into())
        );
        if title != self.title {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.title = title;
        }

        self.keyboard(ctx);
        egui::TopBottomPanel::top("menu").show(ctx, |ui| {
            self.menu(ui);
            self.toolbar(ui);
            self.path_bar(ui);
        });
        egui::TopBottomPanel::bottom("status").show(ctx, |ui| self.status_bar(ui));
        egui::SidePanel::left("left")
            .resizable(true)
            .default_width(210.0)
            .show(ctx, |ui| self.left_panel(ui));
        egui::SidePanel::right("props")
            .resizable(true)
            .default_width(240.0)
            .show(ctx, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| self.right_panel(ui));
            });
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE)
            .show(ctx, |ui| self.canvas(ui));
        if let Some(w) = &mut self.wave {
            if w.root != self.sim_root {
                *w = Waveform::new(&self.project, self.sim_root);
            }
            w.sample(&self.project, &self.sim);
        }
        self.dialogs(ctx);
    }
}
