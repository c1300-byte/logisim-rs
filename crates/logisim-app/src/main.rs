//! Logisim-RS: a fast circuit editor and simulator compatible with Logisim-Evolution files.
//!
//! usage: logisim-rs [FILE.circ] [--test VECTOR.txt]
//!        logisim-rs FILE.circ --export OUT.svg|OUT.png [--circuit NAME] [--scale N]

mod analysis_ui;
mod app;
mod draw;
mod export;
mod hexedit;
mod props;
mod testvec_ui;
mod waveform;

use std::path::PathBuf;

fn main() -> eframe::Result<()> {
    let mut file: Option<PathBuf> = None;
    let mut test: Option<PathBuf> = None;
    let mut export: Option<PathBuf> = None;
    let mut circuit: Option<String> = None;
    let mut scale = 2.0f32;
    let mut args = std::env::args_os().skip(1);
    while let Some(a) = args.next() {
        match a.to_str() {
            Some("--test") => test = args.next().map(PathBuf::from),
            Some("--export") => export = args.next().map(PathBuf::from),
            Some("--circuit") => circuit = args.next().and_then(|s| s.into_string().ok()),
            Some("--scale") => {
                scale = args
                    .next()
                    .and_then(|s| s.to_str().and_then(|s| s.parse().ok()))
                    .unwrap_or(2.0)
            }
            _ => file = Some(PathBuf::from(a)),
        }
    }
    if let Some(out) = export {
        // headless: draw the circuit to an image and exit
        let Some(f) = file else {
            eprintln!("error: --export needs a .circ file");
            std::process::exit(2);
        };
        if let Err(e) = export::export_file(&f, circuit.as_deref(), &out, scale) {
            eprintln!("error: {e}");
            std::process::exit(1);
        }
        return Ok(());
    }
    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_inner_size([1280.0, 820.0])
            .with_min_inner_size([640.0, 400.0])
            .with_title("Logisim-RS"),
        ..Default::default()
    };
    eframe::run_native(
        "Logisim-RS",
        options,
        Box::new(move |cc| {
            let mut app = app::App::new(cc, file);
            if let Some(t) = test {
                app.open_testvec_path(t);
            }
            Ok(Box::new(app))
        }),
    )
}
