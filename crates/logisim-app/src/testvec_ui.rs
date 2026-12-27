//! Test vector window: load a Logisim test-vector file, run it against a circuit,
//! and show each row as passed or failed.

use eframe::egui::{self, Color32, RichText};
use logisim_core::testvec::{self, Cell, Report, TestVector};
use logisim_core::Project;
use std::path::PathBuf;

pub struct TestVecWin {
    pub path: Option<PathBuf>,
    vector: Option<TestVector>,
    /// Circuit index the vector runs against.
    pub circuit: usize,
    report: Option<Report>,
    err: Option<String>,
    only_failed: bool,
}

impl TestVecWin {
    pub fn new(circuit: usize) -> TestVecWin {
        TestVecWin {
            path: None,
            vector: None,
            circuit,
            report: None,
            err: None,
            only_failed: false,
        }
    }

    pub fn load(&mut self, path: PathBuf) {
        self.report = None;
        match std::fs::read_to_string(&path)
            .map_err(|e| e.to_string())
            .and_then(|t| TestVector::parse(&t))
        {
            Ok(v) => {
                self.vector = Some(v);
                self.err = None;
            }
            Err(e) => {
                self.vector = None;
                self.err = Some(e);
            }
        }
        self.path = Some(path);
    }

    pub fn run(&mut self, project: &Project) {
        let Some(v) = &self.vector else { return };
        match testvec::run(project, self.circuit.min(project.circuits.len() - 1), v) {
            Ok(r) => {
                self.report = Some(r);
                self.err = None;
            }
            Err(e) => {
                self.report = None;
                self.err = Some(e);
            }
        }
    }

    /// Short status for the status bar.
    pub fn summary(&self) -> Option<String> {
        self.report
            .as_ref()
            .map(|r| format!("Test vector: {} passed, {} failed", r.passed, r.failed))
    }

    pub fn show(&mut self, ctx: &egui::Context, open: &mut bool, project: &Project) {
        egui::Window::new("Test vector")
            .open(open)
            .default_size([620.0, 460.0])
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    if ui.button("Load…").clicked() {
                        if let Some(p) = rfd::FileDialog::new()
                            .add_filter("Test vector", &["txt", "tv", "vec"])
                            .add_filter("All files", &["*"])
                            .pick_file()
                        {
                            self.load(p);
                            self.run(project);
                        }
                    }
                    let can_run = self.vector.is_some();
                    if ui
                        .add_enabled(can_run, egui::Button::new("Run"))
                        .on_hover_text("Run again against the circuit as it is now")
                        .clicked()
                    {
                        if let Some(p) = self.path.clone() {
                            self.load(p); // pick up edits to the file too
                        }
                        self.run(project);
                    }
                    ui.label("Circuit:");
                    let before = self.circuit;
                    egui::ComboBox::from_id_salt("tv_circuit")
                        .selected_text(
                            project
                                .circuits
                                .get(self.circuit)
                                .map(|c| c.name.as_str())
                                .unwrap_or("?"),
                        )
                        .show_ui(ui, |ui| {
                            for (i, c) in project.circuits.iter().enumerate() {
                                ui.selectable_value(&mut self.circuit, i, &c.name);
                            }
                        });
                    if before != self.circuit {
                        self.run(project);
                    }
                    ui.checkbox(&mut self.only_failed, "Failed rows only");
                });
                if let Some(p) = &self.path {
                    ui.label(RichText::new(p.display().to_string()).weak().small());
                }
                if let Some(e) = &self.err {
                    ui.colored_label(Color32::from_rgb(0xe0, 0x50, 0x50), e);
                }
                let Some(v) = &self.vector else {
                    if self.err.is_none() {
                        ui.add_space(8.0);
                        ui.label(
                            "Load a Logisim test-vector file: a header line naming pins \
                             (e.g. `a b sel[2] out[4]`), then one row of values per test. \
                             Input pins are driven, the other columns are checked. \
                             Use x for don't-care bits, <DC> for a whole value, and \
                             <set>/<seq> columns to run rows in sequence with clock ticks.",
                        );
                    }
                    return;
                };
                if let Some(r) = &self.report {
                    let col = if r.failed == 0 {
                        Color32::from_rgb(0x3c, 0xb0, 0x5a)
                    } else {
                        Color32::from_rgb(0xe0, 0x50, 0x50)
                    };
                    ui.label(
                        RichText::new(format!("{} passed, {} failed", r.passed, r.failed))
                            .color(col)
                            .strong(),
                    );
                }
                ui.separator();
                let fail_bg = Color32::from_rgba_unmultiplied(0xe0, 0x50, 0x50, 60);
                let has_seq = v.rows.iter().any(|r| r.seq != 0);
                egui::ScrollArea::both()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        egui::Grid::new("tv_grid").striped(true).show(ui, |ui| {
                            ui.strong("#");
                            ui.strong("");
                            if has_seq {
                                ui.strong("set");
                                ui.strong("seq");
                            }
                            for (n, w) in v.names.iter().zip(&v.widths) {
                                ui.strong(if *w > 1 {
                                    format!("{n}[{w}]")
                                } else {
                                    n.clone()
                                });
                            }
                            ui.end_row();
                            for (ri, row) in v.rows.iter().enumerate() {
                                let fails = self.report.as_ref().and_then(|r| r.rows.get(ri));
                                if self.only_failed && fails.is_none_or(|f| f.is_empty()) {
                                    continue;
                                }
                                ui.label(RichText::new(format!("{}", ri + 1)).weak());
                                match fails {
                                    None => ui.label(""),
                                    Some(f) if f.is_empty() => {
                                        ui.colored_label(Color32::from_rgb(0x3c, 0xb0, 0x5a), "✔")
                                    }
                                    Some(_) => {
                                        ui.colored_label(Color32::from_rgb(0xe0, 0x50, 0x50), "✖")
                                    }
                                };
                                if has_seq {
                                    ui.label(row.set.to_string());
                                    ui.label(if row.seq == 0 {
                                        "–".into()
                                    } else {
                                        row.seq.to_string()
                                    });
                                }
                                for (ci, cell) in row.cells.iter().enumerate() {
                                    let text = match cell {
                                        Cell::DontCare => "<DC>".to_string(),
                                        Cell::Float => "<float>".to_string(),
                                        Cell::Val(x) => testvec::show_expected(x),
                                    };
                                    match fails.and_then(|f| f.iter().find(|f| f.column == ci)) {
                                        Some(f) => {
                                            let got = testvec::show(&f.got);
                                            egui::Frame::new().fill(fail_bg).show(ui, |ui| {
                                                ui.label(RichText::new(&got).monospace())
                                                    .on_hover_text(format!(
                                                        "expected {}, got {got}",
                                                        f.expected
                                                    ));
                                            });
                                        }
                                        None => {
                                            ui.label(RichText::new(text).monospace());
                                        }
                                    }
                                }
                                ui.end_row();
                            }
                        });
                    });
            });
    }
}
