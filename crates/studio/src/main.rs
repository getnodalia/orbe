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
mod assistant;
mod chrome;
mod curves;
mod dialogs;
mod export;
mod foreign;
mod gizmo;
mod gizmo3d;
mod glyph;
mod grips;
mod guides3d;
mod i18n;
mod inspector;
mod instances;
#[cfg(target_os = "linux")]
mod linux_menu;
mod menu;
mod models;
mod physical;
mod picker;
mod play;
mod project_page;
mod rename;
mod settings;
mod solid;
mod splash;
mod view3d;
mod viewport;

use std::process::ExitCode;

fn main() -> ExitCode {
    // `--mcp` is a pipe to the window that is already open: nothing else starts.
    if let Some(piped) = assistant::agent_pipe() {
        return match piped {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("orbe-studio --mcp: {e}");
                ExitCode::FAILURE
            }
        };
    }
    let mut open = None;
    for arg in std::env::args().skip(1) {
        match arg.as_str() {
            "--version" | "-V" => {
                println!("orbe-studio {}", env!("CARGO_PKG_VERSION"));
                return ExitCode::SUCCESS;
            }
            "--help" | "-h" => {
                println!("Usage: orbe-studio [scene.orbe]\n       orbe-studio --mcp   connect an AI agent to the open window (turn it on in Preferences)");
                return ExitCode::SUCCESS;
            }
            path => open = Some(path.to_string()),
        }
    }
    let settings_path = settings::Settings::default_path();
    let settings = settings_path
        .as_deref()
        .map_or_else(settings::Settings::default, settings::Settings::load);
    let icon = app_icon();
    let options = eframe::NativeOptions {
        viewport: chrome::frame(
            egui::ViewportBuilder::default()
                .with_title("Orbe")
                .with_app_id("dev.danielmiguelt.Orbe")
                .with_icon(icon.window_icon())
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
            let mut fonts = egui::FontDefinitions::default();
            nodalia_arco::install!(egui, fonts, UI);
            cc.egui_ctx.set_fonts(fonts);
            // Number fields and sliders follow the system's decimal mark.
            cc.egui_ctx
                .options_mut(|o| o.decimal_separator = nodalia_region::system().decimal);
            let banner = splash::banner(&cc.egui_ctx, &settings);
            if let Err(e) = icon.install(&cc.egui_ctx) {
                eprintln!("orbe-studio: the chosen icon could not be shown: {e}");
            }
            let load = move |ctx: &egui::Context, ()| {
                Window(app::Studio::new(ctx).map(|mut studio| {
                    studio.configure(settings, settings_path);
                    studio.install_global_menu();
                    studio.enable_assistant();
                    if let Some(path) = &open {
                        studio.open_path(path);
                    }
                    studio
                }))
            };
            Ok(Box::new(nodalia_splash::Boot::start(
                &cc.egui_ctx,
                banner,
                |_| (),
                load,
            )))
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

/// Orbe's icon in the drawing the person chose in Preferences.
fn app_icon() -> nodalia_app_icon::Chooser {
    let folder = settings::Settings::default_path().and_then(|p| Some(p.parent()?.to_path_buf()));
    nodalia_app_icon::Chooser::load(&nodalia_app_icon::apps::ORBE, folder)
}

/// The editor, or why it could not start.
struct Window(Result<app::Studio, orbe_editor::EditError>);

impl eframe::App for Window {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        match &mut self.0 {
            Ok(studio) => studio.show(ui),
            Err(e) => {
                ui.centered_and_justified(|ui| ui.label(e.to_string()));
            }
        }
    }
}

#[cfg(test)]
mod tests;
