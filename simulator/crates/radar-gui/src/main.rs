#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
use eframe::egui;
use radar_gui::app::RadarApp;

fn main() -> eframe::Result {
    if std::env::args_os().any(|a| a == "--create-desktop-shortcut") {
        radar_gui::shortcut::create().map_err(|e| eframe::Error::AppCreation(e.into()))?;
        return Ok(());
    }
    let mut app = RadarApp::new().map_err(|e| eframe::Error::AppCreation(e.into()))?;
    let mut args = std::env::args_os().skip(1);
    while let Some(arg) = args.next() {
        if arg == "--scenario" {
            let path = args.next().ok_or_else(|| {
                eframe::Error::AppCreation("--scenario requires a file path".into())
            })?;
            app.open_scenario(std::path::Path::new(&path))
                .map_err(|e| eframe::Error::AppCreation(e.into()))?;
        }
    }
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1360.0, 900.0])
            .with_min_inner_size([960.0, 640.0]),
        renderer: eframe::Renderer::Glow,
        ..Default::default()
    };
    eframe::run_native(
        "FMCW Radar Simulator",
        options,
        Box::new(|_| Ok(Box::new(app))),
    )
}
