// SPDX-License-Identifier: MIT
//! The loading banner: Orbe's portrait beside Thomas Cole's *The Titan's Goblet* while the window
//! gets ready. The Nodalia apps share it (`nodalia-splash`).

use crate::i18n::{language, tr};
use crate::settings::Settings;
use nodalia_splash::{Colors, Splash};
use nodalia_theme::for_egui::color;
use nodalia_theme::{Accent, Mode};

const BACKDROP: &[u8] = include_bytes!("../../../assets/splash/orbe.jpg");
const ICON: &[u8] =
    include_bytes!("../../../misc/logo/hicolor/128x128/apps/dev.danielmiguelt.Orbe.png");
/// Who painted the picture, as the banner prints it.
const CREDIT: &str = "Thomas Cole, 1833";

/// The banner in the person's theme, or `None` when they switched it off.
pub fn banner(ctx: &egui::Context, settings: &Settings) -> Option<Splash> {
    if !settings.loading_banner {
        return None;
    }
    let dark = match settings.theme {
        egui::ThemePreference::Dark => true,
        egui::ThemePreference::Light => false,
        egui::ThemePreference::System => ctx.system_theme() != Some(egui::Theme::Light),
    };
    let p = if dark { Mode::Dark } else { Mode::Light }.palette_with(Accent::Orbe);
    let colors = Colors::new(
        color(p.surface_window),
        color(p.surface_panel),
        color(p.text_primary),
        color(p.text_secondary),
        color(p.accent_default),
        color(p.control_track),
    );
    let mut splash = Splash::new("Orbe", env!("CARGO_PKG_VERSION"), colors)
        .with_status(&tr("Starting…"))
        .with_backdrop_jpeg(BACKDROP)
        .with_credit(CREDIT);
    if let Ok(icon) = orbe_image::decode_png(ICON) {
        splash = splash.with_icon_rgba(icon.rgba, icon.width, icon.height);
    }
    let folder = Settings::default_path().and_then(|p| Some(p.parent()?.to_path_buf()));
    splash = splash.with_home(folder, &["studio.ini"], language());
    if settings.banner_stay > 0 {
        splash = splash.with_min_visible(std::time::Duration::from_secs(settings.banner_stay));
    }
    Some(splash)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_banner_shows_until_it_is_switched_off() {
        let ctx = egui::Context::default();
        assert!(banner(&ctx, &Settings::default()).is_some());
        let off = Settings {
            loading_banner: false,
            ..Settings::default()
        };
        assert!(banner(&ctx, &off).is_none());
    }
}
