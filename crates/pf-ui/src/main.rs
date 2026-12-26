#![cfg_attr(
    all(not(debug_assertions), target_os = "windows"),
    windows_subsystem = "windows"
)]

mod app;
mod i18n;
mod icons;
mod preview;
mod theme;

use app::PointerForgeApp;
use pf_core::AppPaths;
use std::path::PathBuf;

fn native_options(renderer: eframe::Renderer) -> eframe::NativeOptions {
    eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("PointerForge")
            .with_inner_size([1040.0, 650.0])
            .with_min_inner_size([860.0, 560.0]),
        renderer,
        ..Default::default()
    }
}

fn data_dir_arg() -> Option<PathBuf> {
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        if arg == "--data-dir" {
            return args.next().map(PathBuf::from);
        }
        if let Some(value) = arg.strip_prefix("--data-dir=") {
            return Some(PathBuf::from(value));
        }
    }
    None
}

fn main() -> eframe::Result<()> {
    let force_glow = std::env::args().any(|arg| arg == "--renderer=glow");
    let paths = data_dir_arg().map(AppPaths::at);
    if force_glow {
        let paths = paths.clone();
        return eframe::run_native(
            "PointerForge",
            native_options(eframe::Renderer::Glow),
            Box::new(move |cc| Ok(Box::new(PointerForgeApp::new(cc, paths)))),
        );
    }

    let fallback_paths = paths.clone();
    match eframe::run_native(
        "PointerForge",
        native_options(eframe::Renderer::Wgpu),
        Box::new(move |cc| Ok(Box::new(PointerForgeApp::new(cc, paths)))),
    ) {
        Ok(()) => Ok(()),
        Err(err) => {
            eprintln!("wgpu renderer failed ({err}); retrying with glow");
            eframe::run_native(
                "PointerForge",
                native_options(eframe::Renderer::Glow),
                Box::new(move |cc| Ok(Box::new(PointerForgeApp::new(cc, fallback_paths)))),
            )
        }
    }
}
