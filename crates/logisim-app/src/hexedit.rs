//! Hex editor window for ROM contents and live RAM contents.

use eframe::egui::{self, Color32, FontId, Key, Sense, Vec2};
use logisim_core::mem::MemImage;
use logisim_core::value::mask;

/// Which memory the window edits.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MemTarget {
    /// ROM contents are a component attribute (saved in the file, undoable).
    Rom,
    /// RAM contents live in the simulator, in instance `inst`.
    Ram { inst: u32 },
}

pub struct HexEdit {
    pub circuit: usize,
    pub comp: usize,
    pub target: MemTarget,
    pub title: String,
    pub cursor: u64,
    /// Digits typed into the cell under the cursor so far.
    typed: String,
    scroll_to_cursor: bool,
}

pub enum HexAction {
    Set(u64, u64),
    Load(MemImage),
    Status(String),
}

impl HexEdit {
    pub fn new(circuit: usize, comp: usize, target: MemTarget, title: String) -> HexEdit {
        HexEdit {
            circuit,
            comp,
            target,
            title,
            cursor: 0,
            typed: String::new(),
            scroll_to_cursor: false,
        }
    }

    /// Show the window. `open` is cleared when the user closes it.
    pub fn show(
        &mut self,
        ctx: &egui::Context,
        open: &mut bool,
        mem: &MemImage,
        addr_width: u8,
        data_width: u8,
        live_addr: Option<u64>,
    ) -> Vec<HexAction> {
        let mut acts = vec![];
        let n = 1u64 << addr_width;
        let digits = (data_width as usize).div_ceil(4).max(1);
        let adigits = (addr_width as usize).div_ceil(4).max(1);
        let per_row: u64 = match digits {
            1 | 2 => 16,
            3 | 4 => 8,
            _ => 4,
        }
        .min(n);
        let rows = n.div_ceil(per_row) as usize;
        let title = format!("{} — contents", self.title);
        egui::Window::new(title)
            .id(egui::Id::new(("hexedit", self.circuit, self.comp)))
            .open(open)
            .default_size([560.0, (rows as f32 * 22.0 + 110.0).clamp(160.0, 440.0)])
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    if ui.button("📂 Open…").on_hover_text("Load a Logisim “v2.0 raw” image or a hex list").clicked() {
                        if let Some(path) = rfd::FileDialog::new().pick_file() {
                            match std::fs::read_to_string(&path)
                                .map_err(|e| e.to_string())
                                .and_then(|s| MemImage::parse_raw(&s, data_width))
                            {
                                Ok(img) => {
                                    acts.push(HexAction::Load(img));
                                    acts.push(HexAction::Status(format!("Loaded {}", path.display())));
                                }
                                Err(e) => acts.push(HexAction::Status(format!("Could not load: {e}"))),
                            }
                        }
                    }
                    if ui.button("💾 Save…").clicked() {
                        if let Some(path) = rfd::FileDialog::new().set_file_name("memory.hex").save_file() {
                            let msg = match std::fs::write(&path, mem.to_raw()) {
                                Ok(()) => format!("Wrote {}", path.display()),
                                Err(e) => format!("Could not write: {e}"),
                            };
                            acts.push(HexAction::Status(msg));
                        }
                    }
                    if ui.button("Clear").clicked() {
                        acts.push(HexAction::Load(MemImage::default()));
                    }
                    ui.separator();
                    ui.label("Go to");
                    let mut s = format!("{:0w$x}", self.cursor, w = adigits);
                    if ui.add(egui::TextEdit::singleline(&mut s).desired_width(70.0).font(egui::TextStyle::Monospace)).changed() {
                        if let Ok(a) = u64::from_str_radix(s.trim(), 16) {
                            self.cursor = a.min(n - 1);
                            self.typed.clear();
                            self.scroll_to_cursor = true;
                        }
                    }
                });
                ui.label(
                    egui::RichText::new(match self.target {
                        MemTarget::Rom => "Click a cell and type hex digits. Arrows move. ROM contents are saved with the circuit.",
                        MemTarget::Ram { .. } => "Live RAM contents. Click a cell and type hex digits. Reset clears RAM.",
                    })
                    .weak(),
                );
                ui.separator();

                // keyboard entry
                let focus_free = !ui.ctx().wants_keyboard_input();
                let over_window = ui
                    .ctx()
                    .pointer_hover_pos()
                    .and_then(|p| ui.ctx().layer_id_at(p))
                    .map(|l| l == ui.layer_id())
                    .unwrap_or(false);
                if focus_free && over_window {
                    let events = ui.input(|i| i.events.clone());
                    for ev in events {
                        match ev {
                            egui::Event::Text(t) => {
                                for ch in t.chars() {
                                    if ch.is_ascii_hexdigit() {
                                        self.typed.push(ch);
                                        let v = u64::from_str_radix(&self.typed, 16).unwrap_or(0) & mask(data_width);
                                        acts.push(HexAction::Set(self.cursor, v));
                                        if self.typed.len() >= digits {
                                            self.typed.clear();
                                            self.cursor = (self.cursor + 1).min(n - 1);
                                            self.scroll_to_cursor = true;
                                        }
                                    }
                                }
                            }
                            egui::Event::Key { key, pressed: true, .. } => {
                                let step = match key {
                                    Key::ArrowRight | Key::Tab | Key::Enter => 1i64,
                                    Key::ArrowLeft => -1,
                                    Key::ArrowDown => per_row as i64,
                                    Key::ArrowUp => -(per_row as i64),
                                    Key::PageDown => (per_row * 16) as i64,
                                    Key::PageUp => -((per_row * 16) as i64),
                                    _ => 0,
                                };
                                if step != 0 {
                                    self.typed.clear();
                                    self.cursor = (self.cursor as i64 + step).clamp(0, n as i64 - 1) as u64;
                                    self.scroll_to_cursor = true;
                                }
                                if key == Key::Backspace || key == Key::Delete {
                                    self.typed.clear();
                                    acts.push(HexAction::Set(self.cursor, 0));
                                }
                            }
                            _ => {}
                        }
                    }
                }

                let font = FontId::monospace(13.0);
                let cw = ui.fonts(|f| f.glyph_width(&font, '0'));
                let row_h = 18.0;
                let cell_w = cw * digits as f32 + 10.0;
                let mut sa = egui::ScrollArea::vertical().auto_shrink([false, false]);
                if self.scroll_to_cursor {
                    let row = (self.cursor / per_row) as f32;
                    sa = sa.vertical_scroll_offset((row * (row_h + ui.spacing().item_spacing.y) - 120.0).max(0.0));
                    self.scroll_to_cursor = false;
                }
                let text_col = ui.visuals().text_color();
                let weak = ui.visuals().weak_text_color();
                let sel_bg = ui.visuals().selection.bg_fill;
                sa.show_rows(ui, row_h, rows, |ui, range| {
                    for r in range {
                        ui.horizontal(|ui| {
                            let base = r as u64 * per_row;
                            ui.label(egui::RichText::new(format!("{:0w$x}", base, w = adigits)).font(font.clone()).color(weak));
                            ui.add_space(6.0);
                            for c in 0..per_row {
                                let a = base + c;
                                if a >= n {
                                    break;
                                }
                                let (rect, resp) = ui.allocate_exact_size(Vec2::new(cell_w, row_h), Sense::click());
                                if a == self.cursor {
                                    ui.painter().rect_filled(rect, 3.0, sel_bg);
                                } else if Some(a) == live_addr {
                                    ui.painter().rect_stroke(rect, 3.0, egui::Stroke::new(1.0_f32, Color32::from_rgb(0x56, 0xb6, 0xff)), egui::StrokeKind::Inside);
                                }
                                let v = mem.get(a) & mask(data_width);
                                let col = if v == 0 { weak } else { text_col };
                                ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, format!("{:0w$x}", v, w = digits), font.clone(), col);
                                if resp.clicked() {
                                    self.cursor = a;
                                    self.typed.clear();
                                    ui.ctx().memory_mut(|m| m.stop_text_input());
                                }
                            }
                        });
                    }
                });
            });
        acts
    }
}
