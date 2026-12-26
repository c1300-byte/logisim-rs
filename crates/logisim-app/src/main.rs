//! Logisim-RS: a fast circuit editor and simulator compatible with Logisim-Evolution files.

mod analysis_ui;
mod app;
mod draw;
mod hexedit;
mod props;

fn main() -> eframe::Result<()> {
    let file = std::env::args_os().nth(1).map(std::path::PathBuf::from);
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
        Box::new(move |cc| Ok(Box::new(app::App::new(cc, file)))),
    )
}
