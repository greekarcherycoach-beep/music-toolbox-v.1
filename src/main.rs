#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod analysis;
mod app;
mod audio;
mod convert;
mod covers;
mod dups;
mod enrich;
mod genres;
mod jobs;
mod library;
mod online;
#[cfg(test)]
mod pipeline_test;
mod rename;
mod tabs;
mod tags;
mod theme;
mod util;
mod widgets;

fn main() -> eframe::Result {
    // TLS provider για τις online αναζητήσεις (ring: χωρίς εξαρτήσεις C++/NASM)
    #[allow(deprecated)]
    let _ = rustls::crypto::ring::default_provider().install_default();
    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_title("Music Toolbox")
            .with_inner_size([1320.0, 820.0])
            .with_min_inner_size([980.0, 620.0])
            .with_icon(theme::app_icon())
            .with_drag_and_drop(true),
        ..Default::default()
    };
    eframe::run_native("Music Toolbox", options, Box::new(|cc| Ok(Box::new(app::App::new(cc)))))
}
