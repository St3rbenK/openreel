mod app;
mod app_paths;
mod autocaption;
mod captions;
mod effects;
mod export;
mod media;
mod model;
mod project_io;
mod text_render;
mod update;

use app::OpenReelApp;
use egui::IconData;

fn load_window_icon() -> Option<IconData> {
    let bytes = include_bytes!("../packaging/icons/256x256.png");
    let image = image::load_from_memory(bytes).ok()?.to_rgba8();
    let (width, height) = image.dimensions();
    Some(IconData {
        rgba: image.into_raw(),
        width,
        height,
    })
}

fn main() -> eframe::Result<()> {
    let mut viewport = egui::ViewportBuilder::default()
        .with_title("OpenReel")
        .with_inner_size([1440.0, 900.0])
        .with_min_inner_size([1120.0, 720.0]);
    if let Some(icon) = load_window_icon() {
        viewport = viewport.with_icon(icon);
    }

    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };

    let startup_paths: Vec<std::path::PathBuf> = std::env::args_os()
        .skip(1)
        .map(std::path::PathBuf::from)
        .filter(|path| path.exists())
        .collect();

    eframe::run_native(
        "OpenReel",
        options,
        Box::new(move |cc| Ok(Box::new(OpenReelApp::new(cc, startup_paths)))),
    )
}
