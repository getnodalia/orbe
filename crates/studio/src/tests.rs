use crate::app::{Action, Studio};
use egui::{Context, RawInput};

fn frame(ctx: &Context, studio: &mut Studio) {
    let mut output = ctx.run_ui(
        RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1280.0, 800.0),
            )),
            ..RawInput::default()
        },
        |ui| studio.show(ui),
    );
    // Nobody uploads the textures in a test.
    output.textures_delta.clear();
}

fn studio() -> (Context, Studio) {
    let ctx = Context::default();
    let studio = Studio::new(&ctx).unwrap();
    (ctx, studio)
}

#[test]
fn a_frame_draws_without_a_window() {
    let (ctx, mut s) = studio();
    frame(&ctx, &mut s);
    frame(&ctx, &mut s);
}

#[test]
fn actions_edit_the_scene_and_report_failures() {
    let (ctx, mut s) = studio();
    s.apply(Action::Add("Sprite2D"));
    s.apply(Action::SetProperty("position".into(), "vec2(5, 6)".into()));
    s.apply(Action::Duplicate);
    frame(&ctx, &mut s);
    assert_eq!(s.editor.tree().len(), 3);
    s.apply(Action::SetProperty("position".into(), "vec2(".into()));
    assert!(s.status().is_some_and(|(_, error)| error));
    s.apply(Action::Undo);
    s.apply(Action::Undo);
    s.apply(Action::Undo);
    s.apply(Action::Undo);
    assert_eq!(s.editor.tree().len(), 1);
    s.apply(Action::Redo);
    frame(&ctx, &mut s);
    assert_eq!(s.editor.tree().len(), 2);
}

#[test]
fn deleting_the_root_or_opening_a_missing_file_is_an_error_not_a_crash() {
    let (ctx, mut s) = studio();
    s.apply(Action::Delete);
    assert!(s.status().is_some_and(|(_, error)| error));
    s.open_path("/definitely/not/here.orbe");
    assert!(s.status().is_some_and(|(_, error)| error));
    s.apply(Action::Rename("bad/name".into()));
    assert!(s.status().is_some_and(|(_, error)| error));
    frame(&ctx, &mut s);
    assert_eq!(s.editor.tree().len(), 1);
}

#[test]
fn a_scene_with_many_nodes_draws() {
    let (ctx, mut s) = studio();
    for _ in 0..60 {
        s.apply(Action::Add("Sprite2D"));
    }
    frame(&ctx, &mut s);
}

#[test]
fn every_window_of_the_menu_draws_and_closes() {
    use crate::app::Dialog;
    let (ctx, mut s) = studio();
    for dialog in [Dialog::About, Dialog::Preferences, Dialog::Shortcuts] {
        s.apply(Action::ShowDialog(Some(dialog)));
        frame(&ctx, &mut s);
        frame(&ctx, &mut s);
        assert_eq!(s.dialog, Some(dialog));
    }
    s.apply(Action::ShowDialog(None));
    frame(&ctx, &mut s);
    assert_eq!(s.dialog, None);
}

#[test]
fn the_theme_choice_lives_in_the_settings_and_takes_effect() {
    let (ctx, mut s) = studio();
    s.apply(Action::SetTheme(egui::ThemePreference::Light));
    frame(&ctx, &mut s);
    assert_eq!(
        ctx.options(|o| o.theme_preference),
        egui::ThemePreference::Light
    );
    s.apply(Action::SetTheme(egui::ThemePreference::Dark));
    frame(&ctx, &mut s);
    assert_eq!(
        ctx.options(|o| o.theme_preference),
        egui::ThemePreference::Dark
    );
}

#[test]
fn round_controls_are_drawn_on_linux_only() {
    let (ctx, mut s) = studio();
    assert_eq!(s.ndl_controls, cfg!(target_os = "linux"));
    s.apply(Action::SetNdlControls(true));
    assert_eq!(s.ndl_controls, cfg!(target_os = "linux"));
    s.apply(Action::SetNdlControls(false));
    assert!(!s.ndl_controls);
    frame(&ctx, &mut s);
}

#[test]
fn the_mark_decodes() {
    let (ctx, mut s) = studio();
    assert!(s.logo(&ctx).is_some());
}

#[test]
fn the_game_view_follows_the_theme() {
    let (ctx, mut s) = studio();
    s.apply(Action::SetTheme(egui::ThemePreference::Light));
    frame(&ctx, &mut s);
    let light = s.viewport_key();
    s.apply(Action::SetTheme(egui::ThemePreference::Dark));
    frame(&ctx, &mut s);
    frame(&ctx, &mut s);
    assert_ne!(s.viewport_key(), light);
}

#[test]
fn the_choices_are_kept_between_runs() {
    use crate::settings::Settings;
    let dir = std::env::temp_dir().join(format!("orbe-studio-keep-{}", std::process::id()));
    let path = dir.join("studio.ini");
    let (ctx, mut s) = studio();
    s.configure(Settings::default(), Some(path.clone()));
    s.apply(Action::SetTheme(egui::ThemePreference::Light));
    s.apply(Action::SetNdlControls(false));
    frame(&ctx, &mut s);
    assert!(s.status().is_none());
    let (ctx2, mut again) = studio();
    again.configure(Settings::load(&path), None);
    frame(&ctx2, &mut again);
    assert_eq!(again.settings().theme, egui::ThemePreference::Light);
    assert!(!again.settings().ndl_controls);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_folder_that_cannot_be_written_is_reported_not_fatal() {
    use crate::settings::Settings;
    let (ctx, mut s) = studio();
    s.configure(
        Settings::default(),
        Some(std::path::PathBuf::from(
            "/proc/orbe-cannot-write/studio.ini",
        )),
    );
    s.apply(Action::SetTheme(egui::ThemePreference::Dark));
    frame(&ctx, &mut s);
    assert!(s.status().is_some_and(|(_, error)| error));
}

#[test]
fn dragging_in_the_view_moves_the_selected_node_in_its_parents_space() {
    use orbe_core::Variant;
    use orbe_math::Vec2;
    let (ctx, mut s) = studio();
    s.apply(Action::Add("Node2D"));
    let parent = s.editor.selection().unwrap();
    s.apply(Action::SetProperty("scale".into(), "vec2(2, 2)".into()));
    s.apply(Action::Add("ColorRect"));
    let child = s.editor.selection().unwrap();
    s.apply(Action::MoveBy(Vec2::new(10.0, 4.0)));
    // A world distance of (10, 4) is (5, 2) in a parent drawn at twice the size.
    assert_eq!(
        s.editor.tree().property(child, "position"),
        Some(&Variant::Vec2(Vec2::new(5.0, 2.0)))
    );
    s.apply(Action::MoveBy(Vec2::new(10.0, 4.0)));
    assert_eq!(
        s.editor.tree().property(child, "position"),
        Some(&Variant::Vec2(Vec2::new(10.0, 4.0)))
    );
    // A drag is one undo step however many frames it took.
    s.apply(Action::Undo);
    assert_eq!(s.editor.tree().property(child, "position"), None);
    s.apply(Action::Select(parent));
    s.apply(Action::Deselect);
    assert_eq!(s.editor.selection(), None);
    s.apply(Action::MoveBy(Vec2::new(1.0, 1.0)));
    assert!(s.status().is_some_and(|(_, error)| error));
    frame(&ctx, &mut s);
}

#[test]
fn a_node_that_cannot_be_moved_is_left_alone() {
    use orbe_math::Vec2;
    let (ctx, mut s) = studio();
    s.apply(Action::Add("Node2D"));
    s.apply(Action::SetProperty("scale".into(), "vec2(0, 0)".into()));
    s.apply(Action::Add("Node2D"));
    s.apply(Action::MoveBy(Vec2::new(5.0, 5.0)));
    s.apply(Action::MoveBy(Vec2::new(f32::NAN, 5.0)));
    s.apply(Action::MoveBy(Vec2::new(f32::INFINITY, 5.0)));
    frame(&ctx, &mut s);
    assert!(s.status().is_none());
}
