#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use costcraft_app::{App, Dialogs, data_dir};

fn main() -> eframe::Result {
    let file = std::env::args_os().nth(1).map(Into::into);
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("CostCraft")
            .with_inner_size([1440.0, 900.0])
            .with_min_inner_size([960.0, 620.0]),
        ..Default::default()
    };
    eframe::run_native(
        "CostCraft",
        options,
        Box::new(|cc| {
            Ok(Box::new(App::new(
                &cc.egui_ctx,
                &data_dir(),
                Dialogs::System,
                file,
            )))
        }),
    )
}
