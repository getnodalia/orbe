// SPDX-License-Identifier: MIT
//! Orbe's Rust editor. Early: it opens, edits and saves `.orbe` scenes and draws them with Orbe's
//! own renderer. It does not replace the C++ editor yet.
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::unimplemented,
    clippy::todo,
    clippy::unreachable
)]
#![cfg_attr(windows, windows_subsystem = "windows")]
#![allow(missing_docs)]

mod app;
mod assets;
mod chrome;
mod dialogs;
mod export;
mod foreign;
mod gizmo;
mod gizmo3d;
mod glyph;
mod i18n;
mod inspector;
#[cfg(target_os = "linux")]
mod linux_menu;
mod menu;
mod picker;
mod play;
mod project_page;
mod settings;
mod view3d;
mod viewport;

use std::process::ExitCode;

fn main() -> ExitCode {
    let mut open = None;
    for arg in std::env::args().skip(1) {
        match arg.as_str() {
            "--version" | "-V" => {
                println!("orbe-studio {}", env!("CARGO_PKG_VERSION"));
                return ExitCode::SUCCESS;
            }
            "--help" | "-h" => {
                println!("Usage: orbe-studio [scene.orbe]");
                return ExitCode::SUCCESS;
            }
            path => open = Some(path.to_string()),
        }
    }
    let settings_path = settings::Settings::default_path();
    let settings = settings_path
        .as_deref()
        .map_or_else(settings::Settings::default, settings::Settings::load);
    let options = eframe::NativeOptions {
        viewport: chrome::frame(
            egui::ViewportBuilder::default()
                .with_title("Orbe")
                .with_app_id("dev.danielmiguelt.Orbe")
                .with_inner_size([1280.0, 800.0])
                .with_min_inner_size([800.0, 500.0]),
            chrome::NDL_CONTROLS_POSSIBLE && settings.ndl_controls,
        ),
        ..Default::default()
    };
    let result = eframe::run_native(
        "Orbe",
        options,
        Box::new(move |cc| {
            let mut studio = app::Studio::new(&cc.egui_ctx)?;
            studio.configure(settings, settings_path);
            studio.install_global_menu();
            if let Some(path) = &open {
                studio.open_path(path);
            }
            Ok(Box::new(Window(studio)))
        }),
    );
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("orbe-studio: {e}");
            ExitCode::FAILURE
        }
    }
}

struct Window(app::Studio);

impl eframe::App for Window {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.0.show(ui);
    }
}

#[cfg(test)]
mod tests;
