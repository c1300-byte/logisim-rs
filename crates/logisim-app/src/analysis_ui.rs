//! Combinational analysis window: truth table ↔ expressions ↔ circuit.

use eframe::egui::{self, Color32, RichText, Sense, Vec2};
use logisim_core::analysis::{build_circuit, minimize, sop_string, table_from_exprs, TruthTable};
use logisim_core::value::Bit;
use logisim_core::Circuit;

#[derive(PartialEq, Clone, Copy)]
enum Tab {
    Table,
    Expressions,
    Minimized,
}

pub struct AnalysisWin {
    pub table: TruthTable,
    pub source: String,
    exprs: String,
    err: Option<String>,
    name: String,
    tab: Tab,
}

pub enum AnalysisAction {
    Build(Circuit),
}

impl AnalysisWin {
    pub fn new(table: TruthTable, source: String, name: String) -> AnalysisWin {
        let exprs = Self::exprs_of(&table);
        AnalysisWin {
            table,
            source,
            exprs,
            err: None,
            name,
            tab: Tab::Table,
        }
    }

    fn exprs_of(t: &TruthTable) -> String {
        (0..t.outputs.len())
            .map(|o| {
                format!(
                    "{} = {}",
                    t.outputs[o],
                    sop_string(&t.inputs, &minimize(t, o))
                )
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    pub fn show(&mut self, ctx: &egui::Context, open: &mut bool) -> Option<AnalysisAction> {
        let mut act = None;
        egui::Window::new(format!("Combinational analysis — {}", self.source))
            .open(open)
            .default_size([560.0, 480.0])
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut self.tab, Tab::Table, "Truth table");
                    ui.selectable_value(&mut self.tab, Tab::Expressions, "Expressions");
                    ui.selectable_value(&mut self.tab, Tab::Minimized, "Minimized");
                });
                ui.separator();
                match self.tab {
                    Tab::Table => self.table_ui(ui),
                    Tab::Expressions => {
                        ui.label(RichText::new("One output per line, e.g.  y = a b + !c   or   z = a ^ (b | c)").weak());
                        ui.label(RichText::new("AND: a b, a & b, a·b   OR: a + b, a | b   NOT: !a, ~a, a'   XOR: a ^ b").weak());
                        ui.add(
                            egui::TextEdit::multiline(&mut self.exprs)
                                .code_editor()
                                .desired_rows(8)
                                .desired_width(f32::INFINITY),
                        );
                        if ui.button("Build truth table from expressions").clicked() {
                            match table_from_exprs(&self.exprs) {
                                Ok(t) => {
                                    self.table = t;
                                    self.err = None;
                                    self.tab = Tab::Table;
                                }
                                Err(e) => self.err = Some(e),
                            }
                        }
                    }
                    Tab::Minimized => {
                        egui::Grid::new("minimized").striped(true).show(ui, |ui| {
                            for o in 0..self.table.outputs.len() {
                                ui.monospace(&self.table.outputs[o]);
                                ui.monospace(format!("= {}", sop_string(&self.table.inputs, &minimize(&self.table, o))));
                                ui.end_row();
                            }
                        });
                        if ui.small_button("Copy into the Expressions tab").clicked() {
                            self.exprs = Self::exprs_of(&self.table);
                            self.tab = Tab::Expressions;
                        }
                    }
                }
                if let Some(e) = &self.err {
                    ui.colored_label(Color32::from_rgb(255, 90, 90), e);
                }
                ui.separator();
                ui.horizontal(|ui| {
                    ui.label("New circuit name");
                    ui.text_edit_singleline(&mut self.name);
                    let ok = !self.table.outputs.is_empty() && !self.name.trim().is_empty();
                    if ui
                        .add_enabled(ok, egui::Button::new("Build circuit"))
                        .on_hover_text("Create a two-level AND/OR circuit from the minimized table")
                        .clicked()
                    {
                        act = Some(AnalysisAction::Build(build_circuit(self.name.trim(), &self.table)));
                    }
                });
            });
        act
    }

    fn table_ui(&mut self, ui: &mut egui::Ui) {
        let t = &mut self.table;
        if t.inputs.is_empty() && t.outputs.is_empty() {
            ui.label("This circuit has no input or output pins.");
            return;
        }
        ui.label(RichText::new("Click an output cell to cycle it: 0, 1, x (don't care).").weak());
        let cell = Vec2::new(34.0, 20.0);
        let font = egui::FontId::monospace(13.0);
        let header = |ui: &mut egui::Ui, s: &str| {
            let (r, _) = ui.allocate_exact_size(cell, Sense::hover());
            ui.painter().text(
                r.center(),
                egui::Align2::CENTER_CENTER,
                s,
                font.clone(),
                ui.visuals().strong_text_color(),
            );
        };
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            for n in &t.inputs {
                header(ui, n);
            }
            ui.add_space(12.0);
            for n in &t.outputs {
                header(ui, n);
            }
        });
        let rows = t.rows();
        let text = ui.visuals().text_color();
        let weak = ui.visuals().weak_text_color();
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .max_height(300.0)
            .show_rows(ui, cell.y, rows, |ui, range| {
                for r in range {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 0.0;
                        for i in 0..t.inputs.len() {
                            let (rect, _) = ui.allocate_exact_size(cell, Sense::hover());
                            let b = if t.input_bit(r, i) { "1" } else { "0" };
                            ui.painter().text(
                                rect.center(),
                                egui::Align2::CENTER_CENTER,
                                b,
                                font.clone(),
                                weak,
                            );
                        }
                        ui.add_space(12.0);
                        for o in 0..t.outputs.len() {
                            let (rect, resp) = ui.allocate_exact_size(cell, Sense::click());
                            if resp.hovered() {
                                ui.painter().rect_filled(
                                    rect,
                                    3.0,
                                    ui.visuals().widgets.hovered.weak_bg_fill,
                                );
                            }
                            let v = t.cols[o][r];
                            let s = match v {
                                Bit::Zero => "0",
                                Bit::One => "1",
                                _ => "x",
                            };
                            ui.painter().text(
                                rect.center(),
                                egui::Align2::CENTER_CENTER,
                                s,
                                font.clone(),
                                text,
                            );
                            if resp.clicked() {
                                t.cols[o][r] = match v {
                                    Bit::Zero => Bit::One,
                                    Bit::One => Bit::X,
                                    _ => Bit::Zero,
                                };
                            }
                        }
                    });
                }
            });
    }
}
