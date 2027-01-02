// SPDX-License-Identifier: MIT
//! Orbe's editor: it opens, edits, plays and exports games, drawn with Orbe's own renderer.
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
mod bends;
mod chrome;
mod coats;
mod colors;
mod curves;
mod dialogs;
mod emitters;
mod export;
mod export_page;
mod flock;
mod foreign;
mod gizmo;
mod gizmo3d;
mod glyph;
mod grips;
mod grips3d;
mod guides3d;
mod history;
mod i18n;
mod inspector;
mod instances;
#[cfg(target_os = "linux")]
mod linux_menu;
mod live;
mod looks;
mod menu;
mod models;
mod named;
mod physical;
mod picker;
mod pickers;
mod plants;
mod play;
mod players;
mod project_page;
mod reach;
mod rename;
mod settings;
mod solid;
mod splash;
mod themes;
mod together;
mod vehicle;
mod view3d;
mod viewport;
mod water;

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
                println!("Orbe {}", orbe_core::VERSION);
                return ExitCode::SUCCESS;
            }
            "--help" | "-h" => {
                println!("Usage: orbe [scene.orb | project.orb | project folder]\n       orbe --mcp   connect an AI agent to the open window (turn it on in Preferences)");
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
    let viewport = chrome::frame(
        egui::ViewportBuilder::default()
            .with_title("Orbe")
            .with_app_id("dev.danielmiguelt.Orbe")
            .with_icon(icon.window_icon())
            .with_inner_size([1280.0, 800.0])
            .with_min_inner_size([800.0, 500.0]),
        chrome::NDL_CONTROLS_POSSIBLE && settings.ndl_controls,
    );
    let renderer = orbe_gpu::Renderer::from_env();
    let result = orbe_screen::run("Orbe", renderer, viewport, move |cc| {
        // Before the splash, which writes in them too.
        cc.egui_ctx.set_fonts(app::fonts());
        // Number fields and sliders follow the system's decimal mark.
        cc.egui_ctx
            .options_mut(|o| o.decimal_separator = nodalia_region::system().decimal);
        let banner = splash::banner(&cc.egui_ctx, &settings);
        if let Err(e) = icon.install(&cc.egui_ctx) {
            eprintln!("orbe-studio: the chosen icon could not be shown: {e}");
        }
        let window = cc.wgpu_render_state.clone();
        let load = move |ctx: &egui::Context, ()| {
            Window(app::Studio::new(ctx).map(|mut studio| {
                studio.show_on(orbe_screen::Screen::new(renderer, window));
                studio.configure(settings, settings_path);
                studio.install_global_menu();
                studio.enable_assistant();
                if let Some(path) = &open {
                    studio.open_path(path);
                } else {
                    studio.at_home = true;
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
    });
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
    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let row = egui::Rangef::new(0.0, app::BAR_HEIGHT);
        frame.set_traffic_lights_position(ui.ctx(), row, 14.0);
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
