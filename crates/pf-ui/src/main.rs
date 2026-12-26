mod app;
mod i18n;
mod preview;

use app::PointerForgeApp;

fn native_options(renderer: eframe::Renderer) -> eframe::NativeOptions {
    eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("PointerForge")
            .with_inner_size([1180.0, 760.0])
            .with_min_inner_size([960.0, 640.0]),
        renderer,
        ..Default::default()
    }
}

fn main() -> eframe::Result<()> {
    let force_glow = std::env::args().any(|arg| arg == "--renderer=glow");
    if force_glow {
        return eframe::run_native(
            "PointerForge",
            native_options(eframe::Renderer::Glow),
            Box::new(|cc| Ok(Box::new(PointerForgeApp::new(cc)))),
        );
    }

    match eframe::run_native(
        "PointerForge",
        native_options(eframe::Renderer::Wgpu),
        Box::new(|cc| Ok(Box::new(PointerForgeApp::new(cc)))),
    ) {
        Ok(()) => Ok(()),
        Err(err) => {
            eprintln!("wgpu renderer failed ({err}); retrying with glow");
            eframe::run_native(
                "PointerForge",
                native_options(eframe::Renderer::Glow),
                Box::new(|cc| Ok(Box::new(PointerForgeApp::new(cc)))),
            )
        }
    }
}
