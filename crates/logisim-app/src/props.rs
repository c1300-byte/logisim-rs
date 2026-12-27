//! Attribute editor for the selected component (or the component being placed).

use eframe::egui;
use logisim_core::component::{Attrs, Component, Kind, RamBus, SplitAppear};
use logisim_core::geom::Dir;
use logisim_core::value::{mask, Value};

fn row(ui: &mut egui::Ui, label: &str, add: impl FnOnce(&mut egui::Ui)) {
    ui.label(label);
    add(ui);
    ui.end_row();
}

fn facing(ui: &mut egui::Ui, d: &mut Dir) {
    egui::ComboBox::from_id_salt("facing")
        .selected_text(d.name())
        .show_ui(ui, |ui| {
            for x in [Dir::East, Dir::West, Dir::North, Dir::South] {
                ui.selectable_value(d, x, x.name());
            }
        });
}

fn option<T: PartialEq + Copy>(ui: &mut egui::Ui, id: &str, v: &mut T, opts: &[(T, &str)]) {
    let cur = opts.iter().find(|o| o.0 == *v).map(|o| o.1).unwrap_or("?");
    egui::ComboBox::from_id_salt(id)
        .selected_text(cur)
        .show_ui(ui, |ui| {
            for (o, name) in opts {
                ui.selectable_value(v, *o, *name);
            }
        });
}

fn hex_field(ui: &mut egui::Ui, v: &mut u64, width: u8) {
    let mut s = format!("{:x}", *v & mask(width));
    if ui.text_edit_singleline(&mut s).changed() {
        if let Ok(n) = u64::from_str_radix(s.trim().trim_start_matches("0x"), 16) {
            *v = n & mask(width);
        }
    }
}

fn appearance(ui: &mut egui::Ui, a: &mut Attrs) {
    row(ui, "Appearance", |ui| {
        option(
            ui,
            "app",
            &mut a.classic,
            &[(false, "Logisim-Evolution"), (true, "Classic Logisim")],
        )
    });
}

/// Edge or level trigger. `level_ok` offers the level-sensitive options.
fn trigger(ui: &mut egui::Ui, a: &mut Attrs, level_ok: bool) {
    let mut t = (a.falling, a.level);
    let mut opts = vec![
        ((false, false), "Rising edge"),
        ((true, false), "Falling edge"),
    ];
    if level_ok {
        opts.push(((false, true), "High level"));
        opts.push(((true, true), "Low level"));
    }
    row(ui, "Trigger", |ui| option(ui, "trig", &mut t, &opts));
    a.falling = t.0;
    a.level = t.1;
}

pub fn edit(ui: &mut egui::Ui, comp: &mut Component) {
    let kind = comp.kind;
    let a: &mut Attrs = &mut comp.attrs;
    if kind == Kind::Foreign {
        let (lib, name) = a.foreign.clone().unwrap_or_default();
        ui.label(format!(
            "“{name}” from {}",
            if lib.is_empty() {
                "this project (subcircuit)".into()
            } else {
                lib
            }
        ));
        ui.label(egui::RichText::new("Not simulated yet. It is kept as-is when you save, so the file still opens in Logisim-Evolution.").weak());
        if !a.extra.is_empty() {
            ui.separator();
            egui::Grid::new("foreign").striped(true).show(ui, |ui| {
                for (k, v) in &a.extra {
                    ui.label(k);
                    ui.label(v.lines().next().unwrap_or(""));
                    ui.end_row();
                }
            });
        }
        return;
    }
    egui::Grid::new("attrs")
        .num_columns(2)
        .spacing([10.0, 6.0])
        .striped(true)
        .show(ui, |ui| {
            if kind.has_facing() {
                row(ui, "Facing", |ui| facing(ui, &mut a.facing));
            }
            if kind.has_width() {
                let label = if kind == Kind::Splitter {
                    "Bit width in"
                } else {
                    "Data bits"
                };
                row(ui, label, |ui| {
                    ui.add(egui::DragValue::new(&mut a.width).range(1..=64));
                });
            }
            match kind {
                k if k.is_gate() => {
                    row(ui, "Inputs", |ui| {
                        ui.add(egui::DragValue::new(&mut a.inputs).range(2..=32));
                    });
                    row(ui, "Size", |ui| {
                        option(
                            ui,
                            "gsize",
                            &mut a.size,
                            &[(30, "Narrow"), (50, "Medium"), (70, "Wide")],
                        )
                    });
                    if matches!(k, Kind::Xor | Kind::Xnor) {
                        row(ui, "Multiple inputs", |ui| {
                            option(
                                ui,
                                "xor",
                                &mut a.xor_odd,
                                &[(false, "exactly one is 1"), (true, "odd number are 1")],
                            )
                        });
                    }
                }
                Kind::Not => row(ui, "Size", |ui| {
                    option(ui, "nsize", &mut a.size, &[(20, "Narrow"), (30, "Wide")])
                }),
                Kind::Pin => {
                    row(ui, "Direction", |ui| {
                        option(
                            ui,
                            "pindir",
                            &mut a.output,
                            &[(false, "Input"), (true, "Output")],
                        )
                    });
                }
                Kind::Constant => row(ui, "Value (hex)", |ui| {
                    let mut s = format!("{:x}", a.value & mask(a.width));
                    if ui.text_edit_singleline(&mut s).changed() {
                        if let Some(v) =
                            Value::parse_int(&format!("0x{}", s.trim_start_matches("0x")))
                        {
                            a.value = v;
                        }
                    }
                }),
                Kind::Clock => {
                    row(ui, "High duration", |ui| {
                        ui.add(
                            egui::DragValue::new(&mut a.high)
                                .range(1..=1000)
                                .suffix(" ticks"),
                        );
                    });
                    row(ui, "Low duration", |ui| {
                        ui.add(
                            egui::DragValue::new(&mut a.low)
                                .range(1..=1000)
                                .suffix(" ticks"),
                        );
                    });
                    row(ui, "Phase offset", |ui| {
                        ui.add(egui::DragValue::new(&mut a.phase).range(0..=1000));
                    });
                }
                Kind::Splitter => {
                    row(ui, "Fan out", |ui| {
                        ui.add(egui::DragValue::new(&mut a.fanout).range(1..=a.width.max(1)));
                    });
                    row(ui, "Appearance", |ui| {
                        option(
                            ui,
                            "sapp",
                            &mut a.appear,
                            &[
                                (SplitAppear::Left, "Left-handed"),
                                (SplitAppear::Right, "Right-handed"),
                                (SplitAppear::Center, "Centered"),
                                (SplitAppear::Legacy, "Legacy"),
                            ],
                        )
                    });
                    row(ui, "Spacing", |ui| {
                        ui.add(egui::DragValue::new(&mut a.spacing).range(1..=9));
                    });
                }
                Kind::Mux => {
                    row(ui, "Select bits", |ui| {
                        ui.add(egui::DragValue::new(&mut a.select).range(1..=5));
                    });
                    row(ui, "Size", |ui| {
                        option(ui, "msize", &mut a.size, &[(20, "Narrow"), (30, "Wide")])
                    });
                    row(ui, "Select location", |ui| {
                        option(
                            ui,
                            "msel",
                            &mut a.select_bl,
                            &[(true, "Bottom / left"), (false, "Top / right")],
                        )
                    });
                    row(ui, "Enable input", |ui| {
                        ui.checkbox(&mut a.enable, "");
                    });
                }
                k if k.is_flip_flop() || matches!(k, Kind::Register | Kind::Counter) => {
                    trigger(ui, a, true);
                    appearance(ui, a);
                    if k == Kind::Counter {
                        row(ui, "Maximum (hex)", |ui| hex_field(ui, &mut a.max, a.width));
                        row(ui, "On reaching goal", |ui| {
                            option(
                                ui,
                                "ongoal",
                                &mut a.on_goal,
                                &[
                                    (0, "Wrap around"),
                                    (1, "Stay at value"),
                                    (2, "Continue counting"),
                                    (3, "Load next value"),
                                ],
                            )
                        });
                    }
                }
                Kind::Rom | Kind::Ram => {
                    row(ui, "Address bits", |ui| {
                        ui.add(egui::DragValue::new(&mut a.addr_width).range(2..=24));
                    });
                    appearance(ui, a);
                    if kind == Kind::Ram {
                        row(ui, "Enables", |ui| {
                            option(
                                ui,
                                "enables",
                                &mut a.line_enables,
                                &[
                                    (false, "Byte enables / single word"),
                                    (true, "Line enables (multi-word lines)"),
                                ],
                            )
                        });
                    }
                    if kind == Kind::Rom || a.line_enables {
                        row(ui, "Words per line", |ui| {
                            option(
                                ui,
                                "line",
                                &mut a.line,
                                &[(1, "1"), (2, "2"), (4, "4"), (8, "8")],
                            )
                        });
                        if a.line > 1 {
                            row(ui, "Allow misaligned", |ui| {
                                ui.checkbox(&mut a.misaligned, "");
                            });
                        }
                    }
                    if kind == Kind::Ram && !a.line_enables && a.width >= 9 && !a.level {
                        row(ui, "Byte-enable pins", |ui| {
                            ui.checkbox(&mut a.byte_enables, "");
                        });
                    }
                    if kind == Kind::Ram {
                        row(ui, "Data interface", |ui| {
                            option(
                                ui,
                                "rambus",
                                &mut a.bus,
                                &[
                                    (RamBus::Separate, "Separate load and store ports"),
                                    (RamBus::Bidir, "One bidirectional data port"),
                                    (RamBus::SeparateControlled, "Separate, bus controlled"),
                                ],
                            )
                        });
                        trigger(ui, a, true);
                        row(ui, "Asynchronous read", |ui| {
                            ui.checkbox(&mut a.async_read, "");
                        });
                        row(ui, "Read during write", |ui| {
                            option(
                                ui,
                                "raw",
                                &mut a.read_after_write,
                                &[(false, "Old value"), (true, "New value")],
                            )
                        });
                        row(ui, "Clear pin", |ui| {
                            ui.checkbox(&mut a.clear_pin, "");
                        });
                    }
                }
                Kind::Subtractor | Kind::Adder => {}
                Kind::Multiplier | Kind::Divider | Kind::Comparator => {
                    let mut opts = vec![(0u8, "Two's complement"), (1, "Unsigned")];
                    if kind == Kind::Multiplier {
                        opts.push((2, "Signed × unsigned"));
                    }
                    row(ui, "Numeric type", |ui| {
                        option(ui, "mode", &mut a.mode, &opts)
                    });
                }
                Kind::Shifter => row(ui, "Shift type", |ui| {
                    option(
                        ui,
                        "shift",
                        &mut a.shift,
                        &[
                            (0, "Logical left"),
                            (1, "Logical right"),
                            (2, "Arithmetic right"),
                            (3, "Rotate left"),
                            (4, "Rotate right"),
                        ],
                    )
                }),
                Kind::BitExtender => {
                    row(ui, "Bit width in", |ui| {
                        ui.add(egui::DragValue::new(&mut a.in_width).range(1..=64));
                    });
                    row(ui, "Extension", |ui| {
                        option(
                            ui,
                            "ext",
                            &mut a.ext,
                            &[(0, "Zero"), (1, "One"), (2, "Sign"), (3, "From input")],
                        )
                    });
                }
                Kind::Demux | Kind::Decoder => {
                    row(ui, "Select bits", |ui| {
                        ui.add(egui::DragValue::new(&mut a.select).range(1..=5));
                    });
                    row(ui, "Select location", |ui| {
                        option(
                            ui,
                            "dsel",
                            &mut a.select_bl,
                            &[(true, "Bottom / left"), (false, "Top / right")],
                        )
                    });
                    row(ui, "Three-state", |ui| {
                        ui.checkbox(&mut a.tristate, "");
                    });
                    row(ui, "Disabled output", |ui| {
                        option(
                            ui,
                            "dout",
                            &mut a.disabled_floating,
                            &[(false, "Zero"), (true, "Floating")],
                        )
                    });
                    row(ui, "Enable input", |ui| {
                        ui.checkbox(&mut a.enable, "");
                    });
                }
                Kind::PriorityEncoder => {
                    row(ui, "Select bits", |ui| {
                        ui.add(egui::DragValue::new(&mut a.select).range(1..=5));
                    });
                    row(ui, "Disabled output", |ui| {
                        option(
                            ui,
                            "pout",
                            &mut a.disabled_floating,
                            &[(false, "Zero"), (true, "Floating")],
                        )
                    });
                }
                Kind::BitSelector => {
                    row(ui, "Output bits", |ui| {
                        ui.add(egui::DragValue::new(&mut a.group).range(1..=a.width.max(1)));
                    });
                    row(ui, "Select location", |ui| {
                        option(
                            ui,
                            "bsel",
                            &mut a.select_bl,
                            &[(true, "Bottom / left"), (false, "Top / right")],
                        )
                    });
                }
                Kind::ControlledBuffer | Kind::ControlledInverter => {
                    row(ui, "Control location", |ui| {
                        option(
                            ui,
                            "ctl",
                            &mut a.control_left,
                            &[(false, "Right-handed"), (true, "Left-handed")],
                        )
                    });
                    if kind == Kind::ControlledInverter {
                        row(ui, "Size", |ui| {
                            option(ui, "csize", &mut a.size, &[(20, "Narrow"), (30, "Wide")])
                        });
                    }
                }
                Kind::DipSwitch => row(ui, "Switches", |ui| {
                    ui.add(egui::DragValue::new(&mut a.count).range(1..=32));
                }),
                Kind::SevenSegment => {
                    row(ui, "Decimal point", |ui| {
                        ui.checkbox(&mut a.dp, "");
                    });
                    row(ui, "Bus input", |ui| {
                        ui.checkbox(&mut a.bus_input, "");
                    });
                    row(ui, "Active low", |ui| {
                        ui.checkbox(&mut a.active_low, "");
                    });
                }
                Kind::ShiftRegister => {
                    row(ui, "Stages", |ui| {
                        ui.add(egui::DragValue::new(&mut a.length).range(1..=64));
                    });
                    row(ui, "Parallel load", |ui| {
                        ui.checkbox(&mut a.parallel, "");
                    });
                    trigger(ui, a, false);
                    appearance(ui, a);
                }
                Kind::Random => {
                    row(ui, "Seed (0 = time)", |ui| {
                        ui.add(
                            egui::DragValue::new(&mut a.seed)
                                .range(i32::MIN as i64..=i32::MAX as i64),
                        );
                    });
                    trigger(ui, a, false);
                    appearance(ui, a);
                }
                Kind::Keyboard => {
                    row(ui, "Buffer length", |ui| {
                        ui.add(egui::DragValue::new(&mut a.buflen).range(1..=256));
                    });
                    trigger(ui, a, false);
                    ui.label(egui::RichText::new("Poke it, then type. Esc stops typing.").weak());
                }
                Kind::Tty => {
                    row(ui, "Rows", |ui| {
                        ui.add(egui::DragValue::new(&mut a.rows).range(1..=48));
                    });
                    row(ui, "Columns", |ui| {
                        ui.add(egui::DragValue::new(&mut a.cols).range(1..=120));
                    });
                    trigger(ui, a, false);
                }
                Kind::LedMatrix => {
                    row(ui, "Input", |ui| {
                        option(
                            ui,
                            "minput",
                            &mut a.matrix_input,
                            &[(0, "Columns"), (1, "Rows"), (2, "Select rows/columns")],
                        )
                    });
                    row(ui, "Rows", |ui| {
                        ui.add(egui::DragValue::new(&mut a.rows).range(1..=64));
                    });
                    row(ui, "Columns", |ui| {
                        ui.add(egui::DragValue::new(&mut a.cols).range(1..=64));
                    });
                    row(ui, "Inputs at", |ui| {
                        option(
                            ui,
                            "msel",
                            &mut a.select_bl,
                            &[(true, "Bottom / left"), (false, "Top / right")],
                        )
                    });
                    row(ui, "Persistence (ticks)", |ui| {
                        ui.add(egui::DragValue::new(&mut a.persist).range(0..=1_000_000));
                    });
                    row(ui, "Dot shape", |ui| {
                        option(
                            ui,
                            "mdot",
                            &mut a.dot_shape,
                            &[(0, "Circle"), (1, "Square"), (2, "Padded square")],
                        )
                    });
                }
                Kind::HexDigit => row(ui, "Decimal point", |ui| {
                    ui.checkbox(&mut a.dp, "");
                }),
                Kind::Subcircuit => row(ui, "Circuit", |ui| {
                    ui.label(&a.circuit);
                }),
                Kind::Text => row(ui, "Text", |ui| {
                    ui.text_edit_singleline(&mut a.text);
                }),
                _ => {}
            }
            if !matches!(kind, Kind::Text | Kind::Splitter) {
                row(ui, "Label", |ui| {
                    ui.text_edit_singleline(&mut a.label);
                });
            }
        });

    if kind.is_gate() && a.inputs <= 16 {
        ui.separator();
        ui.label("Negate inputs");
        ui.horizontal_wrapped(|ui| {
            for i in 0..a.inputs {
                let mut on = (a.negate >> i) & 1 == 1;
                if ui.toggle_value(&mut on, format!("{i}")).changed() {
                    a.negate ^= 1 << i;
                }
            }
        });
    }
    if kind == Kind::Splitter {
        ui.separator();
        ui.label("Bit to end");
        a.bit_end.resize(a.width as usize, 1);
        egui::Grid::new("bits")
            .num_columns(2)
            .striped(true)
            .show(ui, |ui| {
                for b in 0..a.width as usize {
                    ui.label(format!("bit {b}"));
                    let cur = a.bit_end[b];
                    let text = if cur == 0 {
                        "none".to_string()
                    } else {
                        format!("end {}", cur - 1)
                    };
                    egui::ComboBox::from_id_salt(("bit", b))
                        .selected_text(text)
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut a.bit_end[b], 0, "none");
                            for e in 1..=a.fanout {
                                ui.selectable_value(&mut a.bit_end[b], e, format!("end {}", e - 1));
                            }
                        });
                    ui.end_row();
                }
            });
        if ui.small_button("Reset to default spread").clicked() {
            a.bit_end = Attrs::default_bit_end(a.fanout, a.width);
        }
    }
}
