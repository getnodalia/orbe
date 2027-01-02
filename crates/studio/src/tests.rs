use crate::app::tiles::TileTool;
use crate::app::{Action, Dock, Studio};
use crate::viewport::Taken;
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
fn returning_home_keeps_the_edited_scene() {
    let (ctx, mut s) = studio();
    s.at_home = true;
    frame(&ctx, &mut s);
    s.at_home = false;
    s.apply(Action::Add("Node2D"));
    s.at_home = true;
    frame(&ctx, &mut s);
    s.apply(Action::OpenFile("missing.orb".into()));
    assert!(s.at_home);
    assert!(s.editor.is_modified());
    assert_eq!(s.editor.tree().len(), 2);
    assert!(s.status().is_some_and(|(_, error)| error));
}

#[test]
fn preference_pages_keep_the_same_frame() {
    use crate::app::Dialog;
    let (ctx, mut app) = studio();
    app.set_assistant(nodalia_assistant::Assistant::with_settings(
        Default::default(),
        std::sync::Arc::new(|| {}),
    ));
    app.at_home = true;
    app.apply(Action::ShowDialog(Some(Dialog::Preferences)));
    let kind = std::mem::discriminant(&Dialog::Preferences);
    let id = egui::Id::unique(("orbe-dialog", kind));
    let small = egui::vec2(800.0, 500.0);
    for size in [small, egui::vec2(1440.0, 900.0)] {
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, size);
        let mut initial = None;
        for page in ["look", "layout", "banner", "assistant", "look"] {
            app.preference_state.page = page.to_owned();
            for tick in 0..3 {
                let input = egui::RawInput {
                    screen_rect: Some(screen),
                    ..Default::default()
                };
                let mut out = ctx.run_ui(input, |ui| app.show(ui));
                out.textures_delta.clear();
                // Allow sizing only on opening, never on a page change.
                if initial.is_none() && tick < 2 {
                    continue;
                }
                assert!(matches!(app.dialog, Some(Dialog::Preferences)));
                let rect = ctx.memory(|m| m.area_rect(id)).expect("Preferences");
                assert!(screen.contains_rect(rect), "{page} at {size:?}: {rect:?}");
                assert_eq!(rect, *initial.get_or_insert(rect), "page {page}");
            }
        }
    }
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
    for dialog in [
        Dialog::About,
        Dialog::Preferences,
        Dialog::Shortcuts,
        Dialog::Export,
    ] {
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
    let ctx = Context::default();
    // Drawn at the size it is shown, so its thin strokes survive in the title bar.
    assert_eq!(Studio::logo(&ctx, 24.0).map(|t| t.size()), Some([24, 24]));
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
    s.configure(crate::settings::Settings::default(), Some(path.clone()));
    s.apply(Action::SetTheme(egui::ThemePreference::Light));
    s.apply(Action::SetNdlControls(false));
    s.apply(Action::SetInterfaceScale(125));
    frame(&ctx, &mut s);
    assert!(s.status().is_none());
    let (ctx2, mut again) = studio();
    again.configure(Settings::load(&path), None);
    frame(&ctx2, &mut again);
    assert_eq!(again.settings().theme, egui::ThemePreference::Light);
    assert!(!again.settings().ndl_controls);
    assert_eq!(again.settings().scale, 125);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_view_menu_hides_and_swaps_the_docks_and_they_stay_that_way() {
    use crate::app::Dock;
    use crate::settings::Settings;
    let dir = std::env::temp_dir().join(format!("orbe-studio-docks-{}", std::process::id()));
    let path = dir.join("studio.ini");
    let (ctx, mut s) = studio();
    s.configure(crate::settings::Settings::default(), Some(path.clone()));
    s.apply(Action::Dock(Dock::Scene));
    s.apply(Action::Dock(Dock::Performance));
    assert!(s.settings().performance);
    s.apply(Action::Dock(Dock::Swap));
    frame(&ctx, &mut s);
    let kept = Settings::load(&path);
    assert!(!kept.scene_dock && kept.inspector && kept.docks_swapped);
    // One of the two still shows: "only the view" hides both, and again brings both back.
    s.apply(Action::Dock(Dock::OnlyView));
    frame(&ctx, &mut s);
    assert!(!s.settings().scene_dock && !s.settings().inspector);
    s.apply(Action::Dock(Dock::OnlyView));
    frame(&ctx, &mut s);
    assert!(s.settings().scene_dock && s.settings().inspector);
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
    // Dragging over nothing moves nothing, and there is nothing to complain about.
    s.apply(Action::MoveBy(Vec2::new(1.0, 1.0)));
    assert!(!s.status().is_some_and(|(_, error)| error));
    assert_eq!(s.editor.tree().property(parent, "position"), None);
    assert_eq!(s.editor.tree().property(child, "position"), None);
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

fn answering(path: Option<std::path::PathBuf>) -> crate::picker::Launcher {
    Box::new(move |_, _, _| {
        let (sender, receiver) = std::sync::mpsc::channel();
        sender.send(path.clone()).unwrap();
        receiver
    })
}

#[test]
fn the_file_dialog_opens_and_saves_without_blocking() {
    use crate::picker::Browse;
    let dir = std::env::temp_dir().join(format!("orbe-studio-dialog-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (ctx, mut s) = studio();
    s.apply(Action::Add("Sprite2D"));
    // Saving a scene with no file asks where, and a name without an extension gets one.
    s.set_launcher(answering(Some(dir.join("level"))));
    s.apply(Action::SaveOrAsk);
    frame(&ctx, &mut s);
    let saved = dir.join("level.orb");
    assert!(saved.is_file(), "{:?}", s.status());
    // Opening another scene through the dialog replaces the current one.
    let (ctx2, mut other) = studio();
    other.set_launcher(answering(Some(saved.clone())));
    other.apply(Action::Browse(Browse::Open));
    frame(&ctx2, &mut other);
    assert_eq!(other.editor.tree().len(), 2);
    // Closing the dialog changes nothing and is not an error.
    let (ctx3, mut cancelled) = studio();
    cancelled.set_launcher(answering(None));
    cancelled.apply(Action::Browse(Browse::Open));
    frame(&ctx3, &mut cancelled);
    assert!(cancelled.status().is_none());
    assert_eq!(cancelled.editor.tree().len(), 1);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_dialog_that_never_answers_blocks_nothing_and_opens_only_once() {
    use crate::picker::Browse;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    let (ctx, mut s) = studio();
    let launched = Arc::new(AtomicUsize::new(0));
    let seen = launched.clone();
    s.set_launcher(Box::new(move |_, _, _| {
        seen.fetch_add(1, Ordering::SeqCst);
        std::sync::mpsc::channel().1
    }));
    s.apply(Action::Browse(Browse::Open));
    s.apply(Action::Browse(Browse::Save));
    frame(&ctx, &mut s);
    frame(&ctx, &mut s);
    assert_eq!(launched.load(Ordering::SeqCst), 1);
}

fn frame_with(ctx: &Context, studio: &mut Studio, events: Vec<egui::Event>) {
    let mut output = ctx.run_ui(
        RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1280.0, 800.0),
            )),
            events,
            ..RawInput::default()
        },
        |ui| studio.show(ui),
    );
    output.textures_delta.clear();
}

fn key(key: egui::Key, pressed: bool) -> egui::Event {
    egui::Event::Key {
        key,
        physical_key: Some(key),
        pressed,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    }
}

/// A studio whose root runs a script that walks right while "ui_right" is held.
fn walker() -> (Context, Studio) {
    use orbe_core::Variant;
    use orbe_math::Vec2;
    let (ctx, mut s) = studio();
    let root = s.editor.tree().root();
    s.editor
        .set_property(root, "position", Variant::Vec2(Vec2::ZERO))
        .unwrap();
    s.editor
        .set_property(
            root,
            "script",
            Variant::Str(
                "fn _process(dt) {\n let p = get(\".\", \"position\")\n \
                 set(\".\", \"position\", p + vec2(axis(\"ui_left\", \"ui_right\") * 100 * dt, 0))\n}"
                    .into(),
            ),
        )
        .unwrap();
    (ctx, s)
}

fn root_x(tree: &orbe_scene::SceneTree) -> f32 {
    match tree.property(tree.root(), "position") {
        Some(orbe_core::Variant::Vec2(v)) => v.x,
        _ => f32::NAN,
    }
}

#[test]
fn the_game_runs_on_a_copy_and_the_scene_stays_as_it_was() {
    let (ctx, mut s) = walker();
    let revision = s.editor.revision();
    s.apply(Action::Play);
    frame_with(&ctx, &mut s, vec![key(egui::Key::ArrowRight, true)]);
    for _ in 0..10 {
        frame(&ctx, &mut s);
    }
    let played = s.play.as_ref().map(|p| root_x(p.tree()));
    assert!(
        played.is_some_and(|x| x > 1.0),
        "the game walked: {played:?}"
    );
    assert_eq!(root_x(s.editor.tree()), 0.0);
    assert_eq!(s.editor.revision(), revision);
    s.apply(Action::Stop);
    assert!(s.play.is_none());
    frame(&ctx, &mut s);
    assert_eq!(root_x(s.editor.tree()), 0.0);
}

#[test]
fn a_game_that_closes_itself_gives_the_editor_back() {
    let (ctx, mut s) = studio();
    let root = s.editor.tree().root();
    let script = orbe_core::Variant::from("fn _process(dt) {\n  print(\"bye\")\n  quit()\n}\n");
    s.editor.set_property(root, "script", script).unwrap();
    s.apply(Action::Play);
    for _ in 0..3 {
        frame(&ctx, &mut s);
    }
    assert!(s.play.is_none());
    assert_eq!(s.last_log(), ["bye"]);
}

#[test]
fn releasing_the_key_stops_the_walk() {
    let (ctx, mut s) = walker();
    s.apply(Action::Play);
    frame_with(&ctx, &mut s, vec![key(egui::Key::ArrowRight, true)]);
    frame_with(&ctx, &mut s, vec![key(egui::Key::ArrowRight, false)]);
    let before = s.play.as_ref().map(|p| root_x(p.tree()));
    for _ in 0..5 {
        frame(&ctx, &mut s);
    }
    assert_eq!(s.play.as_ref().map(|p| root_x(p.tree())), before);
}

#[test]
fn the_scene_cannot_be_edited_while_it_plays() {
    let (ctx, mut s) = walker();
    s.apply(Action::Play);
    frame(&ctx, &mut s);
    s.apply(Action::Add("Sprite2D"));
    assert!(s.status().is_some_and(|(_, error)| error));
    assert_eq!(s.editor.tree().len(), 1);
    s.apply(Action::Stop);
    s.apply(Action::Add("Sprite2D"));
    assert_eq!(s.editor.tree().len(), 2);
}

#[test]
fn f5_toggles_the_game_and_opening_a_scene_stops_it() {
    let (ctx, mut s) = walker();
    frame_with(&ctx, &mut s, vec![key(egui::Key::F5, true)]);
    assert!(s.play.is_some());
    frame_with(&ctx, &mut s, vec![key(egui::Key::F5, true)]);
    assert!(s.play.is_none());
    s.apply(Action::Play);
    s.open_path("/definitely/not/here.orbe");
    assert!(s.play.is_none());
}

#[test]
fn a_failing_script_is_reported_and_the_game_keeps_running() {
    use orbe_core::Variant;
    let (ctx, mut s) = studio();
    let root = s.editor.tree().root();
    s.editor
        .set_property(
            root,
            "script",
            Variant::Str("fn _process(dt) { nope() }".into()),
        )
        .unwrap();
    s.apply(Action::Play);
    frame(&ctx, &mut s);
    assert!(s.status().is_some_and(|(_, error)| error));
    frame(&ctx, &mut s);
    assert!(s.play.is_some());
}

#[test]
fn the_handles_rotate_and_scale_the_selection_and_each_drag_is_one_step() {
    use crate::gizmo::Kind;
    use orbe_core::Variant;
    use orbe_math::Vec2;
    let (ctx, mut s) = studio();
    s.apply(Action::Add("ColorRect"));
    let n = s.editor.selection().unwrap();
    s.apply(Action::SetProperty("size".into(), "vec2(40, 40)".into()));
    s.apply(Action::SetProperty(
        "position".into(),
        "vec2(10, 10)".into(),
    ));
    s.editor.end_gesture();
    frame(&ctx, &mut s);
    let origin = Vec2::new(10.0, 10.0);
    s.apply(Action::GizmoBegin(Kind::Rotate, Vec2::new(60.0, 10.0)));
    for step in 1..=4 {
        let a = step as f32 * std::f32::consts::FRAC_PI_8;
        s.apply(Action::GizmoTo(Vec2::new(
            origin.x + 50.0 * a.cos(),
            origin.y + 50.0 * a.sin(),
        )));
    }
    s.apply(Action::EndDrag);
    let turned = match s.editor.tree().property(n, "rotation") {
        Some(Variant::Float(f)) => *f as f32,
        other => panic!("{other:?}"),
    };
    assert!((turned - std::f32::consts::FRAC_PI_2).abs() < 1e-4);
    s.apply(Action::GizmoBegin(Kind::Scale, Vec2::new(60.0, 10.0)));
    s.apply(Action::GizmoTo(Vec2::new(10.0, 110.0)));
    s.apply(Action::EndDrag);
    assert_eq!(
        s.editor.tree().property(n, "scale"),
        Some(&Variant::Vec2(Vec2::new(2.0, 2.0)))
    );
    frame(&ctx, &mut s);
    // Two drags, two steps back.
    s.apply(Action::Undo);
    assert!(s.editor.tree().property(n, "scale").is_none());
    s.apply(Action::Undo);
    assert!(s.editor.tree().property(n, "rotation").is_none());
    assert!(s.status().is_none() || s.status().is_some_and(|(_, e)| !e));
}

#[test]
fn a_handle_drag_that_cannot_start_or_a_playing_game_changes_nothing() {
    use crate::gizmo::Kind;
    use orbe_math::Vec2;
    let (_ctx, mut s) = studio();
    let before = s.editor.revision();
    // On the node's own origin there is no direction or ratio to follow.
    s.apply(Action::GizmoBegin(Kind::Scale, Vec2::ZERO));
    s.apply(Action::GizmoTo(Vec2::new(9.0, 9.0)));
    s.apply(Action::EndDrag);
    assert_eq!(s.editor.revision(), before);
    s.apply(Action::Play);
    s.apply(Action::GizmoBegin(Kind::Scale, Vec2::new(5.0, 5.0)));
    assert!(s.status().is_some_and(|(_, error)| error));
}

/// A folder holding the logo as `art/logo.png`, and a scene with one sprite that names it.
fn sprite_project(name: &str, texture: &str) -> (std::path::PathBuf, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("orbe-studio-{name}-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("art")).unwrap();
    std::fs::write(
        dir.join("art/logo.png"),
        include_bytes!("../../../misc/logo/hicolor/128x128/apps/dev.danielmiguelt.Orbe.png"),
    )
    .unwrap();
    let scene = dir.join("level.orbe");
    let mut editor = orbe_editor::Editor::new().unwrap();
    let sprite = editor.add_node(editor.tree().root(), "Sprite2D").unwrap();
    editor
        .set_property(sprite, "texture", orbe_core::Variant::Str(texture.into()))
        .unwrap();
    editor.save(&scene).unwrap();
    (dir, scene)
}

fn wait_for_images(ctx: &Context, s: &mut Studio) {
    for _ in 0..400 {
        frame(ctx, s);
        if s.assets.pending() == 0 {
            frame(ctx, s);
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    panic!("the images never arrived");
}

#[test]
fn a_sprite_gets_its_image_from_the_project_folder() {
    let (dir, scene) = sprite_project("sprite", "res://art/logo.png");
    let (ctx, mut s) = studio();
    frame(&ctx, &mut s);
    let before = s.viewport_key();
    s.open_path(&scene.to_string_lossy());
    assert!(s.status().is_some_and(|(_, error)| !error));
    wait_for_images(&ctx, &mut s);
    assert!(s.assets.textures().get("res://art/logo.png").is_some());
    assert_ne!(s.viewport_key(), before);
    assert!(s.status().is_some_and(|(_, error)| !error));
    // The picture was drawn again once the image arrived, and it is not asked for again.
    let key = s.viewport_key();
    frame(&ctx, &mut s);
    assert_eq!(s.viewport_key(), key);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_plain_path_is_read_beside_the_scene() {
    let (dir, scene) = sprite_project("plain", "art/logo.png");
    let (ctx, mut s) = studio();
    s.open_path(&scene.to_string_lossy());
    wait_for_images(&ctx, &mut s);
    assert!(s.assets.textures().get("art/logo.png").is_some());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_missing_or_hostile_image_is_reported_once_and_does_not_stop_the_view() {
    for texture in ["res://art/missing.png", "res://../../etc/passwd.png"] {
        let (dir, scene) = sprite_project("missing", texture);
        let (ctx, mut s) = studio();
        s.open_path(&scene.to_string_lossy());
        wait_for_images(&ctx, &mut s);
        let (message, error) = s.status().map(|(m, e)| (m.to_string(), e)).unwrap();
        assert!(error && message.contains(texture), "{message}");
        s.apply(Action::Select(s.editor.tree().root()));
        frame(&ctx, &mut s);
        assert!(s.assets.textures().get(texture).is_none());
        std::fs::remove_dir_all(dir).unwrap();
    }
}

#[test]
fn a_scene_without_a_file_cannot_load_images_and_says_so() {
    let (ctx, mut s) = studio();
    s.apply(Action::Add("Sprite2D"));
    s.apply(Action::SetProperty(
        "texture".into(),
        "\"res://art/logo.png\"".into(),
    ));
    frame(&ctx, &mut s);
    assert!(s
        .status()
        .is_some_and(|(m, e)| e && m.contains("save the scene")));
}

#[test]
fn the_game_uses_the_input_map_of_the_project_around_the_scene() {
    let dir = std::env::temp_dir().join(format!("orbe-studio-project-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join(orbe_project::FILE_NAME),
        "orbe_project 1\nname = \"Walk\"\n[input]\nui_right = Key:J\n",
    )
    .unwrap();
    let (ctx, mut s) = walker();
    let scene = dir.join("level.orbe");
    s.editor.save(&scene).unwrap();
    s.open_path(&scene.to_string_lossy());
    assert_eq!(s.project.name, "Walk");
    assert!(s.status().is_some_and(|(_, error)| !error));
    s.apply(Action::Play);
    // The arrow no longer walks; the project's own key does.
    frame_with(&ctx, &mut s, vec![key(egui::Key::ArrowRight, true)]);
    for _ in 0..5 {
        frame(&ctx, &mut s);
    }
    assert_eq!(s.play.as_ref().map(|p| root_x(p.tree())), Some(0.0));
    frame_with(&ctx, &mut s, vec![key(egui::Key::J, true)]);
    for _ in 0..10 {
        frame(&ctx, &mut s);
    }
    assert!(s.play.as_ref().is_some_and(|p| root_x(p.tree()) > 1.0));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_broken_project_file_is_reported_and_the_defaults_are_used() {
    let dir = std::env::temp_dir().join(format!("orbe-studio-badproject-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join(orbe_project::FILE_NAME),
        "orbe_project 1\nname = 3\n",
    )
    .unwrap();
    let (_ctx, mut s) = studio();
    let scene = dir.join("level.orbe");
    s.editor.save(&scene).unwrap();
    s.open_path(&scene.to_string_lossy());
    assert!(s.status().is_some_and(|(m, e)| e && m.contains("line 2")));
    assert_eq!(s.project, orbe_project::Project::default());
    std::fs::remove_dir_all(dir).unwrap();
}

/// A studio holding a 3D scene: a box on a floor.
fn space_studio() -> (Context, Studio) {
    let (ctx, mut s) = studio();
    s.apply(Action::Add("Node3D"));
    let root = s.editor.tree().root();
    let node = s.editor.tree().node(root).map(|n| n.children().to_vec());
    let parent = node.and_then(|c| c.first().copied()).unwrap();
    s.apply(Action::Select(parent));
    s.apply(Action::Add("MeshInstance3D"));
    s.apply(Action::SetProperty("mesh".into(), "\"cube\"".into()));
    (ctx, s)
}

fn pointer(pos: egui::Pos2) -> egui::Event {
    egui::Event::PointerMoved(pos)
}

fn button(pos: egui::Pos2, pressed: bool) -> egui::Event {
    egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    }
}

#[test]
fn a_3d_scene_is_drawn_in_space_through_the_editor_camera() {
    let (ctx, mut s) = space_studio();
    frame(&ctx, &mut s);
    let key = s.viewport_key().unwrap();
    assert!(matches!(key.5, Taken::Space(..)), "drawn in space");
    // A flat scene is not.
    let (ctx2, mut flat) = studio();
    frame(&ctx2, &mut flat);
    assert!(matches!(flat.viewport_key().unwrap().5, Taken::Plane(_)));
}

#[test]
fn dragging_in_the_view_turns_the_camera_and_never_edits_the_scene() {
    let (ctx, mut s) = space_studio();
    frame(&ctx, &mut s);
    let before = s.orbit;
    let revision = s.editor.revision();
    // Off the middle, where the selection's arrows are.
    let from = s.view_rect.unwrap().center() + egui::vec2(-150.0, 120.0);
    frame_with(&ctx, &mut s, vec![pointer(from)]);
    frame_with(&ctx, &mut s, vec![button(from, true)]);
    for step in 1..=4 {
        let to = from + egui::vec2(20.0 * step as f32, 0.0);
        frame_with(&ctx, &mut s, vec![pointer(to)]);
    }
    frame_with(
        &ctx,
        &mut s,
        vec![button(from + egui::vec2(80.0, 0.0), false)],
    );
    assert_ne!(s.orbit, before, "the camera moved");
    assert_eq!(s.editor.revision(), revision, "the scene did not");
    // The picture follows the camera.
    frame(&ctx, &mut s);
    assert_eq!(
        s.viewport_key().unwrap().5,
        Taken::Space(s.orbit.stamp(), true, false)
    );
}

#[test]
fn clicking_a_mesh_in_space_selects_it_and_clicking_the_sky_does_not() {
    let (ctx, mut s) = space_studio();
    let mesh = s.editor.selection().unwrap();
    let root = s.editor.tree().root();
    s.apply(Action::Select(root));
    frame(&ctx, &mut s);
    let revision = s.editor.revision();
    let centre = s.view_rect.unwrap().center();
    frame_with(&ctx, &mut s, vec![pointer(centre)]);
    frame_with(&ctx, &mut s, vec![button(centre, true)]);
    frame_with(&ctx, &mut s, vec![button(centre, false)]);
    assert_eq!(s.editor.selection(), Some(mesh), "the cube in the middle");
    assert_eq!(s.editor.revision(), revision, "picking is not an edit");
    // Near the view's own corner, below the tool buttons, wherever the bars above put the view.
    let corner = s.view_rect.unwrap().min + egui::vec2(24.0, 90.0);
    frame_with(&ctx, &mut s, vec![pointer(corner)]);
    frame_with(&ctx, &mut s, vec![button(corner, true)]);
    frame_with(&ctx, &mut s, vec![button(corner, false)]);
    assert_ne!(s.editor.selection(), Some(mesh), "empty space");
}

#[test]
fn dragging_an_arrow_moves_the_selection_along_one_axis_as_one_undo_step() {
    let (ctx, mut s) = space_studio();
    let mesh = s.editor.selection().unwrap();
    frame(&ctx, &mut s);
    let rect = s.view_rect.unwrap();
    let camera = s.orbit.camera();
    let aspect = rect.width() / rect.height();
    let (origin, tips) = crate::gizmo3d::arrows(s.editor.tree(), mesh, &camera).unwrap();
    let screen = |w| {
        let (u, v) = camera.project(w, aspect).unwrap();
        rect.min + egui::vec2(u * rect.width(), v * rect.height())
    };
    let (o, tip) = (screen(origin), screen(tips[0]));
    let grab = o + (tip - o) * 0.6;
    let step = (tip - o).normalized() * 24.0;
    let revision = s.editor.revision();
    frame_with(&ctx, &mut s, vec![pointer(grab)]);
    frame_with(&ctx, &mut s, vec![button(grab, true)]);
    let camera_before = s.orbit;
    for n in 1..=3 {
        frame_with(&ctx, &mut s, vec![pointer(grab + step * n as f32)]);
    }
    frame_with(&ctx, &mut s, vec![button(grab + step * 3.0, false)]);
    assert_eq!(s.orbit, camera_before, "the camera stayed put");
    let position = match s.editor.tree().property(mesh, "position") {
        Some(orbe_core::Variant::Vec3(v)) => *v,
        other => panic!("{other:?}"),
    };
    assert!(position.x > 0.2, "{position:?}");
    assert!(
        position.y.abs() < 1e-3 && position.z.abs() < 1e-3,
        "{position:?}"
    );
    assert!(s.editor.revision() > revision);
    s.apply(Action::Undo);
    assert!(
        !matches!(s.editor.tree().property(mesh, "position"),
            Some(orbe_core::Variant::Vec3(v)) if v.x.abs() > 1e-6),
        "one undo takes the whole drag back"
    );
}

#[test]
fn a_game_that_asks_for_a_sound_in_an_unsaved_scene_says_to_save_and_stops_cleanly() {
    let (ctx, mut s) = studio();
    s.apply(Action::Add("AudioStreamPlayer"));
    s.apply(Action::SetProperty("stream".into(), "\"boom.wav\"".into()));
    s.apply(Action::SetProperty("autoplay".into(), "true".into()));
    s.apply(Action::Play);
    frame(&ctx, &mut s);
    frame(&ctx, &mut s);
    let (message, problem) = s.status().expect("the request is reported");
    assert!(problem && message.contains("save the scene"), "{message}");
    assert!(
        s.speaker.is_none(),
        "no output is opened for a sound that cannot be found"
    );
    s.apply(Action::Stop);
    assert!(s.speaker.is_none());
}

#[test]
fn the_tool_decides_what_dragging_a_handle_does_and_choosing_one_never_edits() {
    let (ctx, mut s) = space_studio();
    let mesh = s.editor.selection().unwrap();
    frame(&ctx, &mut s);
    let revision = s.editor.revision();
    s.apply(Action::Tool3(crate::gizmo3d::Tool::Scale));
    assert_eq!(
        s.editor.revision(),
        revision,
        "choosing a tool is not an edit"
    );
    let rect = s.view_rect.unwrap();
    let camera = s.orbit.camera();
    let aspect = rect.width() / rect.height();
    let (origin, tips) = crate::gizmo3d::arrows(s.editor.tree(), mesh, &camera).unwrap();
    let screen = |w| {
        let (u, v) = camera.project(w, aspect).unwrap();
        rect.min + egui::vec2(u * rect.width(), v * rect.height())
    };
    let (o, tip) = (screen(origin), screen(tips[0]));
    let grab = o + (tip - o) * 0.5;
    let drag_to = o + (tip - o) * 0.9;
    frame_with(&ctx, &mut s, vec![pointer(grab)]);
    frame_with(&ctx, &mut s, vec![button(grab, true)]);
    frame_with(&ctx, &mut s, vec![pointer(drag_to)]);
    frame_with(&ctx, &mut s, vec![pointer(drag_to + egui::vec2(0.5, 0.0))]);
    frame_with(&ctx, &mut s, vec![button(drag_to, false)]);
    let scale = match s.editor.tree().property(mesh, "scale") {
        Some(orbe_core::Variant::Vec3(v)) => *v,
        other => panic!("{other:?}"),
    };
    assert!(scale.x > 1.3, "{scale:?}");
    assert!(
        (scale.y - 1.0).abs() < 1e-3 && (scale.z - 1.0).abs() < 1e-3,
        "{scale:?}"
    );
    assert!(
        !matches!(s.editor.tree().property(mesh, "position"),
            Some(orbe_core::Variant::Vec3(v)) if v.x.abs() > 1e-6),
        "the node was not moved"
    );
}

#[test]
fn the_menus_of_a_scene_in_space_are_moved_over_it() {
    let (ctx, mut s) = space_studio();
    let mesh = s.editor.selection().unwrap();
    frame(&ctx, &mut s);
    let Taken::Space(_, free, over) = s.viewport_key().unwrap().5 else {
        panic!("not in space");
    };
    assert!(free && !over, "no menus yet");
    s.apply(Action::Select(s.editor.tree().root()));
    s.apply(Action::Add("ColorRect"));
    let menu = s.editor.selection().unwrap();
    s.apply(Action::SetProperty("size".into(), "vec2(80, 60)".into()));
    let orbit = s.orbit;
    frame(&ctx, &mut s);
    frame(&ctx, &mut s);
    let Taken::Space(_, free, over) = s.viewport_key().unwrap().5 else {
        panic!("not in space");
    };
    assert!(!free && over, "seen as in the game, with the menus over it");
    // It is dragged on the plane of the screen, and the camera stays.
    let place = |s: &Studio| s.editor.tree().property(menu, "position").cloned();
    let before = place(&s);
    let menu_at = s.shown.unwrap().corner;
    let from = egui::pos2(menu_at.x + 20.0, menu_at.y + 15.0);
    frame_with(&ctx, &mut s, vec![pointer(from)]);
    frame_with(&ctx, &mut s, vec![button(from, true)]);
    for step in 1..=4 {
        let to = from + egui::vec2(20.0 * step as f32, 10.0);
        frame_with(&ctx, &mut s, vec![pointer(to)]);
    }
    let end = from + egui::vec2(80.0, 10.0);
    frame_with(&ctx, &mut s, vec![button(end, false)]);
    assert_ne!(place(&s), before);
    assert_eq!(s.orbit, orbit);
    // Picking what is in space goes back to it.
    s.apply(Action::Select(mesh));
    frame(&ctx, &mut s);
    frame(&ctx, &mut s);
    let Taken::Space(_, free, over) = s.viewport_key().unwrap().5 else {
        panic!("not in space");
    };
    assert!(free && !over);
}

#[test]
fn a_running_game_in_space_shows_its_menus_and_they_are_pressed_where_they_are() {
    let (ctx, mut s) = space_studio();
    s.apply(Action::Select(s.editor.tree().root()));
    s.apply(Action::Add("Label"));
    s.apply(Action::Play);
    frame(&ctx, &mut s);
    assert!(matches!(
        s.viewport_key().unwrap().5,
        Taken::Space(_, _, true)
    ));
    let corner = s.view_rect.unwrap().min;
    // A window smaller than the game's shows it smaller.
    let shown = s.shown.unwrap();
    let at = orbe_math::Vec2::new(corner.x + 30.0 / shown.scale, corner.y + 20.0 / shown.scale);
    let (_, world) = shown.under(at);
    assert!(
        (world.x - 30.0).abs() < 1.0 && (world.y - 20.0).abs() < 1.0,
        "{world:?}"
    );
}

#[test]
fn a_game_in_space_uses_the_scenes_camera_and_the_view_cannot_be_dragged() {
    let (ctx, mut s) = space_studio();
    s.apply(Action::Select(s.editor.tree().root()));
    s.apply(Action::Add("Camera3D"));
    s.apply(Action::Play);
    frame(&ctx, &mut s);
    assert!(
        matches!(s.viewport_key(), Some(k) if k.5 == Taken::Space(s.orbit.stamp(), false, true))
    );
    let before = s.orbit;
    let from = egui::pos2(610.0, 430.0);
    frame_with(&ctx, &mut s, vec![pointer(from)]);
    frame_with(&ctx, &mut s, vec![button(from, true)]);
    frame_with(&ctx, &mut s, vec![pointer(egui::pos2(700.0, 430.0))]);
    assert_eq!(s.orbit, before);
}

#[test]
fn the_project_window_edits_and_saves_the_settings_next_to_the_scene() {
    use crate::app::Dialog;
    let (ctx, mut s) = studio();
    s.project.name = "Moon".into();
    s.apply(Action::ShowDialog(Some(Dialog::Project)));
    frame(&ctx, &mut s);
    assert_eq!(s.draft.name, "Moon", "opening the window fills the fields");

    // Without a scene on disk there is no folder to save into.
    s.apply(Action::SaveProject);
    assert!(matches!(s.status(), Some((_, true))));

    let folder =
        std::env::temp_dir().join(format!("orbe-studio-project-window-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    s.path_text = folder.join("main.orbe").to_string_lossy().into_owned();
    std::fs::create_dir_all(folder.join("art")).unwrap();
    for name in ["art/moon.png", "sun.svg", "notes.txt"] {
        std::fs::write(folder.join(name), b"x").unwrap();
    }
    s.apply(Action::ShowDialog(None));
    s.apply(Action::ShowDialog(Some(Dialog::Project)));
    frame(&ctx, &mut s);
    assert_eq!(s.draft.pictures, ["res://art/moon.png", "res://sun.svg"]);
    s.draft.icon = "res://sun.svg".into();
    s.draft.name = "Sun".into();
    s.draft.new_action = "jump".into();
    s.draft.add_action();
    if let Some(last) = s.draft.actions.last_mut() {
        last.1 = "Key:Space".into();
    }
    s.apply(Action::SaveProject);
    assert!(matches!(s.status(), Some((_, false))), "{:?}", s.status());
    assert_eq!(s.project.name, "Sun");
    let saved = orbe_project::Project::load(&folder).unwrap().unwrap();
    assert_eq!(saved.name, "Sun");
    assert_eq!(saved.icon.as_deref(), Some("res://sun.svg"));
    assert!(saved.input.actions().any(|a| a == "jump"));

    // A bad field is reported and leaves the saved project alone.
    s.draft.dead_zone = f32::NAN;
    s.apply(Action::SaveProject);
    assert!(matches!(s.status(), Some((_, true))));
    assert_eq!(s.project.name, "Sun");
    std::fs::remove_dir_all(&folder).ok();
}

#[test]
fn the_inspector_edits_typed_values_as_one_undo_step_and_resets_to_the_default() {
    use orbe_core::Variant;
    use orbe_math::Vec3;
    let (ctx, mut s) = studio();
    s.apply(Action::Add("MeshInstance3D"));
    let node = s.editor.selection().unwrap();
    frame(&ctx, &mut s);
    s.apply(Action::SetValue(
        "position".into(),
        Variant::Vec3(Vec3::new(1.0, 0.0, 0.0)),
    ));
    s.apply(Action::SetValue(
        "position".into(),
        Variant::Vec3(Vec3::new(2.0, 0.0, 0.0)),
    ));
    s.apply(Action::EndDrag);
    s.apply(Action::SetValue(
        "position".into(),
        Variant::Vec3(Vec3::new(3.0, 0.0, 0.0)),
    ));
    assert_eq!(
        s.editor.tree().property(node, "position"),
        Some(&Variant::Vec3(Vec3::new(3.0, 0.0, 0.0)))
    );
    // The two sets before the drag ended are one step, the one after is another.
    s.apply(Action::Undo);
    assert_eq!(
        s.editor.tree().property(node, "position"),
        Some(&Variant::Vec3(Vec3::new(2.0, 0.0, 0.0)))
    );
    s.apply(Action::Undo);
    assert_eq!(s.editor.tree().property(node, "position"), None);
    s.apply(Action::Redo);
    s.apply(Action::RemoveProperty("position".into()));
    assert_eq!(s.editor.tree().property(node, "position"), None);
    frame(&ctx, &mut s);
    // Nothing selected: the value is refused and said so.
    s.apply(Action::Deselect);
    s.apply(Action::SetValue("position".into(), Variant::Nil));
    assert!(s.status().is_some_and(|(_, error)| error));
}

#[test]
fn the_inspector_draws_every_kind_of_node_even_with_properties_of_another_type() {
    use orbe_core::Variant;
    let (ctx, mut s) = studio();
    for kind in orbe_editor::NODE_KINDS {
        s.apply(Action::Add(kind));
        s.apply(Action::SetValue(
            "position".into(),
            Variant::Str("odd".into()),
        ));
        s.apply(Action::SetValue("scale".into(), Variant::Bool(true)));
        s.apply(Action::SetValue("visible".into(), Variant::Float(2.0)));
        frame(&ctx, &mut s);
        // Drawing all of them again for each is quadratic, and a terrain fills the view.
        s.apply(Action::Delete);
    }
}

#[test]
fn every_node_class_can_be_added_drawn_in_the_inspector_saved_and_read_back() {
    let (ctx, mut s) = studio();
    let mut added = 0;
    for class in orbe_classes::instantiable() {
        s.apply(Action::Add(class.name));
        // Drawing the whole tree each time is quadratic; every eighth class is enough to draw them all
        // as the selected node.
        if added % 8 == 0 {
            frame(&ctx, &mut s);
        }
        added += 1;
    }
    assert_eq!(added, orbe_classes::instantiable().count());
    let text = s.editor.to_text();
    let back = orbe_scene::SceneTree::from_text(&text).unwrap();
    let kinds = |t: &orbe_scene::SceneTree| {
        t.subtree(t.root())
            .into_iter()
            .filter_map(|h| t.node(h).map(|n| n.kind().to_string()))
            .collect::<Vec<_>>()
    };
    assert_eq!(kinds(&back), kinds(s.editor.tree()));
    assert!(kinds(&back).len() > 200);
}

#[test]
fn exporting_needs_a_saved_scene_and_the_player_and_says_which_is_missing() {
    use crate::app::Dialog;
    use orbe_export::Target;
    let (ctx, mut s) = studio();
    s.apply(Action::ExportGame);
    let (message, is_error) = s.status().unwrap();
    assert!(is_error);
    assert_eq!(message, "Save the scene before exporting the game");
    assert_eq!(s.dialog, None);
    // With a scene file named the systems are offered. There is no player beside the test
    // program, and that is what is said to be missing.
    s.path_text = "/tmp/some/level.orbe".into();
    s.apply(Action::ExportGame);
    assert_eq!(s.dialog, Some(Dialog::Export));
    s.apply(Action::ExportFor(Target::host().unwrap()));
    let (message, is_error) = s.status().unwrap();
    assert!(
        is_error && message.starts_with("The player is missing"),
        "{message}"
    );
    // The same for a web page, whose player is a page of its own.
    s.apply(Action::ExportFor(Target::Web));
    let (message, is_error) = s.status().unwrap();
    assert!(
        is_error && message.ends_with("orbe-player.html"),
        "{message}"
    );
    assert!(matches!(s.export_note, Some((Target::Web, _, true))));
    frame(&ctx, &mut s);
}

#[test]
fn the_window_draws_its_own_menus_when_no_top_bar_took_them() {
    let (ctx, mut s) = studio();
    // Nothing exported to a desktop bar: the window must offer File, Edit and Game itself, or
    // "Export game" could not be reached at all.
    assert!(s.wants_menu_bar());
    frame(&ctx, &mut s);
    frame(&ctx, &mut s);
}

#[test]
fn a_rectangle_can_be_added_edited_and_is_drawn() {
    use orbe_core::Variant;
    let (ctx, mut s) = studio();
    s.apply(Action::Add("ColorRect"));
    let rect = s.editor.selection().unwrap();
    s.apply(Action::SetProperty("size".into(), "vec2(40, 20)".into()));
    s.apply(Action::SetProperty(
        "color".into(),
        "Color(1, 0, 0, 1)".into(),
    ));
    frame(&ctx, &mut s);
    assert!(matches!(
        s.editor.tree().property(rect, "size"),
        Some(Variant::Vec2(_))
    ));
    // The renderer draws it: one item in the draw list, so a game can be made of rectangles.
    let list = orbe_render::build_draw_list(s.editor.tree());
    assert_eq!(list.items.len(), 1);
}

#[test]
fn a_scene_made_for_another_engine_opens_as_a_new_scene_beside_it() {
    let (ctx, mut s) = studio();
    let folder = std::env::temp_dir().join(format!("orbe-studio-import-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    let from = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../import/tests/data/t.scn");
    let file = folder.join("level.scn");
    std::fs::copy(from, &file).unwrap();

    s.open_path(&file.to_string_lossy());
    frame(&ctx, &mut s);
    assert!(matches!(s.status(), Some((_, false))), "{:?}", s.status());
    assert!(s.editor.tree().len() >= 2, "the nodes were read");
    // The converted scene is saved beside the original and never over it.
    assert_eq!(s.path_text, folder.join("level.orb").to_string_lossy());

    // A scene already there is not overwritten without asking.
    std::fs::write(folder.join("level.orb"), "keep").unwrap();
    s.open_path(&file.to_string_lossy());
    assert!(s.path_text.is_empty());

    // A broken file is an error and leaves the open scene as it was.
    let bad = folder.join("bad.tscn");
    std::fs::write(&bad, "nothing").unwrap();
    let before = s.editor.tree().len();
    s.open_path(&bad.to_string_lossy());
    assert!(matches!(s.status(), Some((_, true))));
    assert_eq!(s.editor.tree().len(), before);
    let _ = std::fs::remove_dir_all(folder);
}

fn tiles_in(s: &Studio) -> orbe_tiles::Cells {
    let layer = s.editor.selection().unwrap();
    orbe_tiles::cells(s.editor.tree(), layer)
}

#[test]
fn a_stroke_paints_and_erases_and_is_one_undo_step() {
    let (ctx, mut s) = studio();
    s.apply(Action::Add("TileMapLayer"));
    s.apply(Action::TileTool(TileTool::Brush));
    s.apply(Action::Brush(2, 1));
    let paint = |from, to, erase| Action::Paint { from, to, erase };
    s.apply(paint((0, 0), (0, 0), false));
    s.apply(paint((0, 0), (3, 0), false));
    s.apply(Action::EndDrag);
    assert_eq!(tiles_in(&s).len(), 4);
    assert_eq!(tiles_in(&s).get(&(3, 0)), Some(&(2, 1)));
    s.apply(paint((1, 0), (2, 0), true));
    s.apply(Action::EndDrag);
    assert_eq!(tiles_in(&s).len(), 2);
    s.apply(Action::Undo);
    assert_eq!(tiles_in(&s).len(), 4);
    s.apply(Action::Undo);
    assert!(tiles_in(&s).is_empty());
    frame(&ctx, &mut s);
}

#[test]
fn a_tile_does_the_same_in_every_layer_of_its_sheet() {
    use orbe_core::Variant;
    use orbe_math::Vec2;
    use orbe_tiles::rules::{Blocks, Rule, Rules};
    let (ctx, mut s) = studio();
    let sheet = || Action::SetValue("texture".into(), Variant::Str("res://ground.png".into()));
    s.apply(Action::Add("TileMapLayer"));
    s.apply(sheet());
    let first = s.editor.selection().unwrap();
    s.apply(Action::TileTool(TileTool::Brush));
    let slope = Rule {
        blocks: Blocks::Inside(vec![Vec2::new(1.0, 0.0), Vec2::ONE, Vec2::new(0.0, 1.0)]),
        ..Rule::default()
    };
    s.apply(Action::TileRules(vec![((2, 0), slope.clone())]));
    s.apply(Action::EndDrag);
    assert!(orbe_tiles::is_solid(s.editor.tree(), first));
    // A layer given the sheet later knows what its tiles do, and a change goes to both.
    s.apply(Action::Add("TileMapLayer"));
    s.apply(sheet());
    let second = s.editor.selection().unwrap();
    assert_ne!(first, second);
    let of = |s: &Studio, h| Rules::of(s.editor.tree(), h).get((2, 0)).cloned();
    assert_eq!(of(&s, second), Some(slope.clone()));
    let named = Rule {
        name: "grass".into(),
        ..slope.clone()
    };
    s.apply(Action::TileRules(vec![((2, 0), named.clone())]));
    s.apply(Action::EndDrag);
    assert_eq!(of(&s, first), Some(named.clone()));
    assert_eq!(of(&s, second), Some(named));
    s.apply(Action::Undo);
    assert_eq!(of(&s, first), Some(slope));
    // A plain tile leaves nothing behind.
    s.apply(Action::TileRules(vec![((2, 0), Rule::default())]));
    assert_eq!(s.editor.tree().property(first, "tile_rules"), None);
    frame(&ctx, &mut s);
}

#[test]
fn a_brush_with_a_terrain_picks_its_edges() {
    use orbe_tiles::rules::Rules;
    let (ctx, mut s) = studio();
    s.apply(Action::Add("TileMapLayer"));
    s.apply(Action::TileTool(TileTool::Rectangle));
    let mut rules = Rules::default();
    rules.block((0, 0), 1);
    let all = rules.all().map(|(tile, rule)| (tile, rule.clone()));
    s.apply(Action::TileRules(all.collect()));
    s.apply(Action::Brush(1, 1));
    let paint = |to, erase| Action::PaintBox {
        from: (0, 0),
        to,
        erase,
    };
    s.apply(paint((3, 2), false));
    let tiles = tiles_in(&s);
    assert_eq!(tiles.get(&(0, 0)), Some(&(0, 0)));
    assert_eq!(tiles.get(&(2, 1)), Some(&(1, 1)));
    assert_eq!(tiles.get(&(3, 2)), Some(&(2, 2)));
    // What is left after erasing a column gets edges of its own.
    s.apply(paint((0, 2), true));
    assert_eq!(tiles_in(&s).get(&(1, 1)), Some(&(0, 1)));
    // Tile by tile, the picked one goes down as it is.
    s.tiles.exact = true;
    s.apply(paint((3, 2), false));
    assert!(tiles_in(&s).values().all(|tile| *tile == (1, 1)));
    frame(&ctx, &mut s);
}

#[test]
fn a_box_and_a_bucket_are_one_undo_step_each() {
    let (ctx, mut s) = studio();
    s.apply(Action::Add("TileMapLayer"));
    s.apply(Action::TileTool(TileTool::Rectangle));
    s.apply(Action::PaintBox {
        from: (0, 0),
        to: (2, 2),
        erase: false,
    });
    s.apply(Action::EndDrag);
    assert_eq!(tiles_in(&s).len(), 9);
    s.apply(Action::Brush(1, 0));
    s.apply(Action::Fill {
        at: (1, 1),
        erase: false,
    });
    s.apply(Action::EndDrag);
    assert!(tiles_in(&s).values().all(|tile| *tile == (1, 0)));
    s.apply(Action::Fill {
        at: (0, 0),
        erase: true,
    });
    s.apply(Action::EndDrag);
    assert!(tiles_in(&s).is_empty());
    s.apply(Action::Undo);
    assert_eq!(tiles_in(&s).len(), 9);
    s.apply(Action::Undo);
    assert!(tiles_in(&s).values().all(|tile| *tile == (0, 0)));
    frame(&ctx, &mut s);
}

#[test]
fn a_dropped_node_moves_in_one_undo_step() {
    let (ctx, mut s) = studio();
    let root = s.editor.tree().root();
    s.apply(Action::Add("Node2D"));
    let holder = s.editor.selection().unwrap();
    s.apply(Action::Select(root));
    s.apply(Action::Add("Sprite2D"));
    let sprite = s.editor.selection().unwrap();
    let parent = |s: &Studio| s.editor.tree().node(sprite).and_then(|n| n.parent());
    s.apply(Action::Drop {
        node: sprite,
        onto: holder,
        drop: crate::app::outline::Drop::Into,
    });
    assert_eq!(parent(&s), Some(holder));
    s.apply(Action::Undo);
    assert_eq!(parent(&s), Some(root));
    frame(&ctx, &mut s);
}

#[test]
fn dragging_with_ctrl_keeps_to_the_grid() {
    let (ctx, mut s) = studio();
    s.apply(Action::Add("Node2D"));
    let h = s.editor.selection().unwrap();
    frame(&ctx, &mut s);
    s.snapping = true;
    let at = |s: &Studio| match s.editor.tree().property(h, "position") {
        Some(orbe_core::Variant::Vec2(v)) => *v,
        _ => orbe_math::Vec2::ZERO,
    };
    // Small steps add up until they reach the next line of the grid.
    for _ in 0..3 {
        s.apply(Action::MoveBy(orbe_math::Vec2::new(3.0, 0.0)));
    }
    assert_eq!(at(&s), orbe_math::Vec2::new(8.0, 0.0));
    s.apply(Action::EndDrag);
    s.snapping = false;
    s.apply(Action::MoveBy(orbe_math::Vec2::new(1.0, 0.0)));
    assert_eq!(at(&s), orbe_math::Vec2::new(9.0, 0.0));
}

#[test]
fn several_nodes_turn_together_in_one_step() {
    use crate::gizmo::Kind;
    use orbe_core::Variant;
    use orbe_math::Vec2;
    let (_, mut s) = studio();
    s.apply(Action::Add("Sprite2D"));
    let a = s.editor.selection().unwrap();
    s.apply(Action::Select(s.editor.tree().root()));
    s.apply(Action::Add("Sprite2D"));
    let b = s.editor.selection().unwrap();
    s.editor
        .set_property(b, "position", Variant::Vec2(Vec2::new(20.0, 0.0)))
        .unwrap();
    s.editor
        .set_property(a, "position", Variant::Vec2(Vec2::ZERO))
        .unwrap();
    s.editor.select_all_of(&[a, b]);
    let steps = s.editor.undo_depth();
    let middle = Vec2::new(10.0, 0.0);
    s.apply(Action::FlockBegin {
        kind: Kind::Rotate,
        middle,
        pointer: Vec2::new(30.0, 0.0),
    });
    s.apply(Action::GizmoTo(Vec2::new(20.0, 10.0)));
    s.apply(Action::GizmoTo(Vec2::new(10.0, 20.0)));
    s.apply(Action::EndDrag);
    let place = |s: &Studio, h| match s.editor.tree().property(h, "position") {
        Some(Variant::Vec2(v)) => *v,
        other => panic!("{other:?}"),
    };
    assert!((place(&s, a) - Vec2::new(10.0, -10.0)).length() < 1e-3);
    assert!((place(&s, b) - Vec2::new(10.0, 10.0)).length() < 1e-3);
    assert_eq!(s.editor.undo_depth(), steps + 1);
    s.apply(Action::Undo);
    assert_eq!(place(&s, a), Vec2::ZERO);
    // With the drag over, the pointer turns nothing.
    s.apply(Action::GizmoTo(Vec2::new(99.0, 0.0)));
    assert_eq!(place(&s, a), Vec2::ZERO);
}

#[test]
fn several_nodes_are_picked_and_changed_together() {
    let (ctx, mut s) = studio();
    s.apply(Action::Add("Node2D"));
    let a = s.editor.selection().unwrap();
    let root = s.editor.tree().root();
    s.apply(Action::Select(root));
    s.apply(Action::Add("Node2D"));
    let b = s.editor.selection().unwrap();
    s.apply(Action::Select(root));
    s.apply(Action::Add("Node2D"));
    let c = s.editor.selection().unwrap();
    s.apply(Action::Select(c));
    s.apply(Action::SelectRange(a));
    assert_eq!(s.editor.selected_count(), 3);
    s.apply(Action::Toggle(b));
    s.apply(Action::SetProperty("visible".into(), "false".into()));
    frame(&ctx, &mut s);
    let off = Some(&orbe_core::Variant::Bool(false));
    assert_eq!(s.editor.tree().property(a, "visible"), off);
    assert_eq!(s.editor.tree().property(c, "visible"), off);
    assert_eq!(s.editor.tree().property(b, "visible"), None);
    // Dragging one of them takes both.
    s.apply(Action::Drop {
        node: a,
        onto: b,
        drop: crate::app::outline::Drop::Into,
    });
    assert_eq!(s.editor.tree().node(b).unwrap().children(), [a, c]);
    s.apply(Action::Delete);
    assert_eq!(s.editor.tree().len(), 2);
    s.apply(Action::Undo);
    assert_eq!(s.editor.tree().len(), 4);
}

#[test]
fn a_node_is_copied_cut_and_pasted() {
    let (ctx, mut s) = studio();
    let root = s.editor.tree().root();
    s.apply(Action::PasteNode(None));
    s.apply(Action::Add("Sprite2D"));
    s.apply(Action::CopyNode);
    s.apply(Action::Select(root));
    s.apply(Action::PasteNode(None));
    let held = |s: &Studio| s.editor.tree().node(root).map(|n| n.children().len());
    assert_eq!(held(&s), Some(2));
    s.apply(Action::CutNode);
    assert_eq!(held(&s), Some(1));
    s.apply(Action::Select(root));
    s.apply(Action::PasteNode(Some("not a node".to_string())));
    assert_eq!(held(&s), Some(1));
    frame(&ctx, &mut s);
}

#[test]
fn painting_needs_a_selected_tile_layer() {
    let (_ctx, mut s) = studio();
    s.apply(Action::Add("Node2D"));
    let node = s.editor.selection().unwrap();
    s.apply(Action::Paint {
        from: (0, 0),
        to: (5, 5),
        erase: false,
    });
    assert_eq!(s.editor.tree().property(node, "cells"), None);
}

#[test]
fn dragging_in_the_view_paints_tiles_without_moving_the_layer() {
    let (ctx, mut s) = studio();
    s.apply(Action::Add("TileMapLayer"));
    s.apply(Action::SetProperty(
        "color".into(),
        "color(1, 0, 0, 1)".into(),
    ));
    s.apply(Action::TileTool(TileTool::Brush));
    for _ in 0..3 {
        frame_with(&ctx, &mut s, Vec::new());
    }
    let start = s.view_rect.unwrap().center();
    let button = |pos, pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    let end = start + egui::vec2(120.0, 0.0);
    frame_with(&ctx, &mut s, vec![egui::Event::PointerMoved(start)]);
    frame_with(&ctx, &mut s, vec![button(start, true)]);
    frame_with(&ctx, &mut s, vec![egui::Event::PointerMoved(end)]);
    frame_with(&ctx, &mut s, vec![button(end, false)]);
    frame_with(&ctx, &mut s, Vec::new());
    let layer = s.editor.selection().unwrap();
    assert!(tiles_in(&s).len() > 3, "{:?}", tiles_in(&s));
    assert_eq!(s.editor.tree().property(layer, "position"), None);
    s.apply(Action::Undo);
    assert!(tiles_in(&s).is_empty());
}

#[test]
fn b_paints_and_v_moves_while_the_pointer_is_over_the_view() {
    let (ctx, mut s) = studio();
    s.apply(Action::Add("TileMapLayer"));
    s.apply(Action::SetProperty(
        "color".into(),
        "color(1, 0, 0, 1)".into(),
    ));
    for _ in 0..3 {
        frame_with(&ctx, &mut s, Vec::new());
    }
    let over = s.view_rect.unwrap().center();
    frame_with(&ctx, &mut s, vec![egui::Event::PointerMoved(over)]);
    frame_with(&ctx, &mut s, vec![key(egui::Key::B, true)]);
    assert!(s.painting_layer().is_some());
    frame_with(&ctx, &mut s, vec![key(egui::Key::B, false)]);
    frame_with(&ctx, &mut s, vec![key(egui::Key::V, true)]);
    assert!(s.painting_layer().is_none());
}

#[test]
fn a_running_game_keeps_tab_and_the_arrows() {
    let (ctx, mut s) = studio();
    s.apply(Action::Add("SpinBox"));
    let node = s.editor.selection().unwrap();
    s.apply(Action::Play);
    for _ in 0..3 {
        frame_with(&ctx, &mut s, Vec::new());
    }
    use egui::Key;
    for k in [Key::Tab, Key::ArrowUp, Key::ArrowUp, Key::ArrowDown] {
        frame_with(&ctx, &mut s, vec![key(k, true)]);
        frame_with(&ctx, &mut s, vec![key(k, false)]);
    }
    let value = |s: &Studio| {
        let tree = s.play.as_ref().unwrap().tree();
        tree.property(node, "value").cloned()
    };
    assert_eq!(value(&s), Some(orbe_core::Variant::Float(1.0)));
    s.apply(Action::Stop);
    frame_with(&ctx, &mut s, Vec::new());
    assert!(ctx.memory(|m| m.focused().is_none()));
}

#[test]
fn a_text_of_the_game_is_clicked_copied_and_undone() {
    use orbe_core::Variant;
    use orbe_math::Vec2;
    let (ctx, mut s) = studio();
    s.apply(Action::Add("LineEdit"));
    let h = s.editor.selection().unwrap();
    let set = |s: &mut Studio, k: &str, v: Variant| s.editor.set_property(h, k, v).unwrap();
    set(&mut s, "size", Variant::Vec2(Vec2::new(200.0, 36.0)));
    set(&mut s, "text", Variant::from("one"));
    frame(&ctx, &mut s);
    s.apply(Action::Play);
    frame(&ctx, &mut s);
    // The pointer comes and presses in one frame.
    let shown = s.shown.unwrap();
    let pos = egui::pos2(
        shown.corner.x + 100.0 / shown.scale,
        shown.corner.y + 10.0 / shown.scale,
    );
    let press = |pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    let chord = |k| egui::Event::Key {
        key: k,
        physical_key: Some(k),
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::COMMAND | egui::Modifiers::CTRL,
    };
    let text = |s: &Studio| {
        let tree = s.play.as_ref().unwrap().tree();
        tree.property(h, "text").cloned()
    };
    frame_with(
        &ctx,
        &mut s,
        vec![egui::Event::PointerMoved(pos), press(true)],
    );
    frame_with(&ctx, &mut s, vec![press(false)]);
    frame_with(&ctx, &mut s, vec![egui::Event::Text("!".into())]);
    assert_eq!(text(&s), Some(Variant::from("one!")));
    let control = egui::Modifiers::COMMAND | egui::Modifiers::CTRL;
    let mut held = |mut events: Vec<egui::Event>| {
        events.insert(0, egui::Event::ModifiersChanged(control));
        let input = RawInput {
            events,
            ..RawInput::default()
        };
        let mut output = ctx.run_ui(input, |ui| s.show(ui));
        output.textures_delta.clear();
        (text(&s), output.platform_output.commands)
    };
    // The keys are the game's, not the editor's.
    assert_eq!(held(vec![chord(egui::Key::Z)]).0, Some("one".into()));
    held(vec![chord(egui::Key::A)]);
    let (left, commands) = held(vec![egui::Event::Cut]);
    assert_eq!(left, Some("".into()));
    assert!(commands.contains(&egui::OutputCommand::CopyText("one".into())));
    assert!(s.status().is_none_or(|(_, error)| !error));
}

/// A glTF triangle strip of `triangles` triangles, its numbers in `shape.bin` beside it.
fn write_model(folder: &std::path::Path, triangles: u32) {
    let corners = triangles + 2;
    let mut bin = Vec::new();
    for i in 0..corners {
        for v in [i as f32 / 2.0, (i % 2) as f32, 0.0] {
            bin.extend(v.to_le_bytes());
        }
    }
    std::fs::write(folder.join("shape.bin"), &bin).unwrap();
    let n = bin.len();
    let gltf = format!(
        r#"{{"asset":{{"version":"2.0"}},"buffers":[{{"uri":"shape.bin","byteLength":{n}}}],
        "bufferViews":[{{"buffer":0,"byteLength":{n}}}],
        "accessors":[{{"bufferView":0,"componentType":5126,"count":{corners},"type":"VEC3"}}],
        "meshes":[{{"primitives":[{{"mode":5,"attributes":{{"POSITION":0}}}}]}}]}}"#
    );
    std::fs::write(folder.join("shape.gltf"), gltf).unwrap();
}

#[test]
fn a_model_is_loaded_and_loaded_again_when_it_is_written_again() {
    let dir = std::env::temp_dir().join(format!("orbe-studio-model-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("art")).unwrap();
    write_model(&dir.join("art"), 1);
    let scene = dir.join("level.orbe");
    let mut editor = orbe_editor::Editor::new().unwrap();
    let mesh = editor
        .add_node(editor.tree().root(), "MeshInstance3D")
        .unwrap();
    editor
        .set_property(
            mesh,
            "mesh",
            orbe_core::Variant::Str("art/shape.gltf".into()),
        )
        .unwrap();
    editor.save(&scene).unwrap();
    let (ctx, mut s) = studio();
    s.open_path(&scene.to_string_lossy());
    wait_for_images(&ctx, &mut s);
    let triangles = |s: &Studio| {
        let model = s.assets.models().get("art/shape.gltf").unwrap();
        model.parts[0].mesh.indices().len() / 3
    };
    assert_eq!(triangles(&s), 1);
    let before = s.viewport_key();
    // Saved again, as from another program, and noticed without touching the editor.
    write_model(&dir.join("art"), 2);
    std::thread::sleep(std::time::Duration::from_millis(1100));
    frame(&ctx, &mut s);
    wait_for_images(&ctx, &mut s);
    assert_eq!(triangles(&s), 2);
    assert_ne!(s.viewport_key(), before);
    std::fs::remove_dir_all(dir).unwrap();
}

#[derive(Debug)]
struct Dropped(std::path::PathBuf);

impl egui::DroppedFile for Dropped {
    fn path(&self) -> &std::path::Path {
        &self.0
    }

    fn bytes(&self) -> Result<Vec<u8>, String> {
        std::fs::read(&self.0).map_err(|e| e.to_string())
    }
}

#[test]
fn a_dropped_model_file_becomes_a_mesh_of_the_project() {
    let dir = std::env::temp_dir().join(format!("orbe-studio-drop-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("game")).unwrap();
    std::fs::write(dir.join("vase.glb"), b"not read here").unwrap();
    let dropped = |ctx: &Context, s: &mut Studio| {
        let mut output = ctx.run_ui(
            RawInput {
                dropped_files: vec![std::sync::Arc::new(Dropped(dir.join("vase.glb")))],
                ..RawInput::default()
            },
            |ui| s.show(ui),
        );
        output.textures_delta.clear();
    };
    let (ctx, mut s) = studio();
    frame(&ctx, &mut s);
    // Without a saved scene there is no project to copy it into.
    let before = s.editor.tree().len();
    dropped(&ctx, &mut s);
    assert_eq!(s.editor.tree().len(), before);
    assert!(s.failed());

    let scene = dir.join("game/level.orbe");
    orbe_editor::Editor::new().unwrap().save(&scene).unwrap();
    s.open_path(&scene.to_string_lossy());
    dropped(&ctx, &mut s);
    let mesh = s.editor.selection().unwrap();
    let node = s.editor.tree().node(mesh).unwrap();
    assert_eq!(node.name(), "vase");
    assert_eq!(
        node.properties().get("mesh"),
        Some(&orbe_core::Variant::Str("res://models/vase.glb".into()))
    );
    assert!(dir.join("game/models/vase.glb").is_file());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn the_files_panel_lists_folders_first_and_hides_dot_files() {
    use crate::app::files::{list, Kind};
    let folder = std::env::temp_dir().join(format!("orbe-studio-files-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(folder.join("art")).unwrap();
    for name in [
        "b.orbe",
        "a.png",
        "ship.glb",
        "notes.txt",
        "step.OGG",
        "title.ttf",
        ".hidden",
        "b.bak",
    ] {
        std::fs::write(folder.join(name), b"x").unwrap();
    }
    let (entries, more) = list(&folder);
    let seen: Vec<(&str, Kind)> = entries.iter().map(|e| (e.name.as_str(), e.kind)).collect();
    assert_eq!(
        seen,
        [
            ("art", Kind::Folder),
            ("a.png", Kind::Image),
            ("b.orbe", Kind::Scene),
            ("notes.txt", Kind::Other),
            ("ship.glb", Kind::Model),
            ("step.OGG", Kind::Sound),
            ("title.ttf", Kind::Font),
        ]
    );
    assert!(!more);
    let _ = std::fs::remove_dir_all(folder);
}

#[test]
fn files_of_the_project_are_added_and_opening_never_drops_unsaved_work() {
    let (ctx, mut s) = studio();
    let folder = std::env::temp_dir().join(format!("orbe-studio-open-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("hero.png"), b"x").unwrap();
    let scene = folder.join("level.orbe");

    s.path_text = scene.to_string_lossy().into_owned();
    s.apply(Action::Save);
    assert_eq!(s.document_title(), "level.orbe");

    s.apply(Action::AddImage(folder.join("hero.png")));
    let sprite = s.editor.selection().unwrap();
    assert_eq!(
        s.editor.tree().property(sprite, "texture"),
        Some(&orbe_core::Variant::Str("res://hero.png".into()))
    );

    // The new sprite is not saved yet, so another scene is not opened over it.
    s.apply(Action::OpenFile(scene.clone()));
    assert!(s.failed(), "{:?}", s.status());
    assert_eq!(s.editor.tree().len(), 2);

    s.apply(Action::Save);
    s.apply(Action::OpenFile(scene));
    assert!(!s.failed(), "{:?}", s.status());
    frame(&ctx, &mut s);
    let _ = std::fs::remove_dir_all(folder);
}

#[test]
fn what_the_game_printed_stays_after_it_stops() {
    let (ctx, mut s) = studio();
    s.apply(Action::SetProperty(
        "script".into(),
        "\"fn _ready() { print(\\\"hello\\\"); }\"".into(),
    ));
    s.apply(Action::Play);
    frame(&ctx, &mut s);
    frame(&ctx, &mut s);
    s.apply(Action::Stop);
    assert_eq!(s.last_log(), ["hello"]);
}

#[test]
fn a_scene_that_will_not_open_is_never_saved_over() {
    let dir = std::env::temp_dir().join(format!("orbe-studio-broken-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let good = dir.join("good.orbe");
    let broken = dir.join("broken.orbe");
    let (_, mut s) = studio();
    s.path_text = good.to_string_lossy().into_owned();
    s.apply(Action::Save);
    std::fs::write(&broken, "not a scene").unwrap();
    s.path_text = broken.to_string_lossy().into_owned();
    s.apply(Action::Open);
    assert!(s.status().is_some_and(|(_, error)| error));
    s.apply(Action::SaveOrAsk);
    assert_eq!(std::fs::read_to_string(&broken).unwrap(), "not a scene");
    assert_eq!(s.path_text, good.to_string_lossy());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_scene_goes_inside_another_and_plays() {
    let dir = std::env::temp_dir().join(format!("orbe-studio-inside-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("enemies")).unwrap();
    std::fs::write(dir.join("project.orbe"), "orbe_project 1\nname = \"G\"\n").unwrap();
    let enemy = "orbe_scene 1\nnode \"Enemy\" \"Area2D\"\n\
                 node \"Body\" \"Sprite2D\" parent \".\"\ntexture = \"enemy.png\"\n";
    std::fs::write(dir.join("enemies/enemy.orbe"), enemy).unwrap();
    let level = dir.join("level.orbe");
    std::fs::write(&level, "orbe_scene 1\nnode \"Level\" \"Node2D\"\n").unwrap();

    let (ctx, mut s) = studio();
    s.open_path(&level.to_string_lossy());
    s.apply(Action::AddScene(dir.join("enemies/enemy.orbe")));
    frame(&ctx, &mut s);
    let root = s.editor.tree().root();
    let held = s.editor.tree().find(root, "Enemy").unwrap();
    let node = s.editor.tree().node(held).unwrap();
    assert_eq!(node.kind(), "Area2D");
    assert_eq!(
        node.properties().get("instance"),
        Some(&orbe_core::Variant::from("res://enemies/enemy.orbe"))
    );
    // The scene keeps only the reference; the running game has its children.
    assert_eq!(s.editor.tree().len(), 2);
    s.apply(Action::Play);
    frame(&ctx, &mut s);
    let game = s.playing_tree().unwrap();
    let body = game.find(game.root(), "Enemy/Body").unwrap();
    assert_eq!(
        game.node(body).unwrap().properties().get("texture"),
        Some(&orbe_core::Variant::from("res://enemies/enemy.png"))
    );
    s.apply(Action::Stop);

    // What the held scene brings is changed here by giving it a place in this one.
    let inner = {
        let copy = s.filled().unwrap();
        copy.find(copy.root(), "Enemy/Body").unwrap()
    };
    assert!(s.editor.tree().node(inner).is_none());
    s.apply(Action::Override(inner));
    let own = s.editor.selection().unwrap();
    assert_eq!(s.editor.tree().path_of(own).unwrap(), "Enemy/Body");
    assert!(s.editor.tree().node(own).unwrap().properties().is_empty());
    s.apply(Action::Undo);
    assert_eq!(s.editor.tree().len(), 2);

    // A file dropped on a node of the tree goes under it.
    s.apply(Action::DropFile(dir.join("enemies/enemy.orbe"), root));
    assert_eq!(s.editor.tree().len(), 3, "{:?}", s.status());
    s.apply(Action::Undo);
    assert_eq!(s.editor.tree().len(), 2);

    // A new scene can take after one, and follows it.
    s.apply(Action::Save);
    s.apply(Action::DeriveScene(dir.join("enemies/enemy.orbe")));
    frame(&ctx, &mut s);
    assert!(s.path_text.ends_with("enemy_2.orb"), "{:?}", s.status());
    let copy = s.filled().unwrap();
    assert!(copy.find(copy.root(), "Body").is_some());
    assert_eq!(s.editor.tree().len(), 1);
    s.apply(Action::Play);
    frame(&ctx, &mut s);
    let game = s.playing_tree().unwrap();
    assert!(game.find(game.root(), "Body").is_some());
    s.apply(Action::Stop);
    s.path_text = level.to_string_lossy().into_owned();
    s.apply(Action::Open);
    frame(&ctx, &mut s);

    // A scene cannot go inside itself.
    s.apply(Action::AddScene(level.clone()));
    assert!(s.status().is_some_and(|(_, error)| error));
    assert_eq!(s.editor.tree().len(), 2);
    let _ = std::fs::remove_dir_all(dir);
}

/// The script of the selected node, as the scene keeps it.
fn script_of(s: &Studio) -> String {
    let h = s.editor.selection().unwrap();
    match s.editor.tree().property(h, "script") {
        Some(orbe_core::Variant::Str(code)) => code.clone(),
        other => format!("{other:?}"),
    }
}

#[test]
fn a_script_is_written_in_its_own_editor_and_undo_stays_in_it() {
    let (ctx, mut s) = studio();
    s.apply(Action::Add("Sprite2D"));
    let h = s.editor.selection().unwrap();
    s.apply(Action::SetScript(h, "fn _ready() {}".to_string()));
    s.apply(Action::ShowScript(true));
    frame(&ctx, &mut s);
    ctx.memory_mut(|m| m.request_focus(crate::app::script::code_id(h)));
    frame(&ctx, &mut s);
    // The cursor goes before the closing brace, and Enter indents the line.
    frame_with(&ctx, &mut s, vec![key(egui::Key::End, true)]);
    frame_with(&ctx, &mut s, vec![key(egui::Key::ArrowLeft, true)]);
    frame_with(&ctx, &mut s, vec![key(egui::Key::Enter, true)]);
    frame(&ctx, &mut s);
    frame_with(&ctx, &mut s, vec![egui::Event::Text("x = 1".to_string())]);
    frame(&ctx, &mut s);
    assert_eq!(script_of(&s), "fn _ready() {\n    x = 1}");

    // Undo is the text's own while it is written: the node stays.
    let mut undo = key(egui::Key::Z, true);
    if let egui::Event::Key { modifiers, .. } = &mut undo {
        *modifiers = egui::Modifiers::COMMAND;
    }
    let nodes = s.editor.tree().len();
    frame_with(&ctx, &mut s, vec![undo]);
    frame(&ctx, &mut s);
    assert_eq!(s.editor.tree().len(), nodes);
    assert_eq!(s.editor.selection(), Some(h));

    // The game is shown while it runs, and the script comes back after.
    s.apply(Action::Play);
    frame(&ctx, &mut s);
    assert!(s.view_rect.is_some());
    s.apply(Action::Stop);
    frame(&ctx, &mut s);
    assert!(s.view_rect.is_none());
}

#[test]
fn a_node_without_a_script_and_a_broken_one_both_draw() {
    let (ctx, mut s) = studio();
    s.apply(Action::ShowScript(true));
    frame(&ctx, &mut s);
    s.apply(Action::Add("Node2D"));
    let h = s.editor.selection().unwrap();
    frame(&ctx, &mut s);
    s.apply(Action::SetScript(h, "fn oops( {\n".to_string()));
    frame(&ctx, &mut s);
    assert!(!s.failed());
    s.apply(Action::Deselect);
    frame(&ctx, &mut s);
}

#[test]
fn a_signal_is_connected_from_the_inspector_and_runs_in_the_game() {
    let (ctx, mut s) = studio();
    s.apply(Action::Add("Button"));
    let button = s.editor.selection().unwrap();
    let root = s.editor.tree().root();
    s.apply(Action::Connect(
        button,
        orbe_scene::Connection {
            once: false,
            binds: Vec::new(),
            signal: "pressed".into(),
            target: "..".into(),
            function: "open".into(),
        },
        Some((root, "fn open() {\n    print(\"open\")\n}\n".into())),
    ));
    frame(&ctx, &mut s);
    assert!(s.status().is_none_or(|(_, error)| !error));
    assert_eq!(orbe_scene::connections(s.editor.tree(), button).len(), 1);
    s.apply(Action::Undo);
    assert!(orbe_scene::connections(s.editor.tree(), button).is_empty());
}

#[test]
fn an_animation_is_keyed_previewed_and_undone() {
    use orbe_core::Variant;
    let (ctx, mut s) = studio();
    s.apply(Action::Add("Node2D"));
    let door = s.editor.selection().unwrap();
    s.apply(Action::Deselect);
    s.apply(Action::Add("AnimationPlayer"));
    let player = s.editor.selection().unwrap();
    frame(&ctx, &mut s);
    assert_eq!(s.timeline.player(), Some(player));
    let path = crate::app::timeline::path_from(s.editor.tree(), player, door).unwrap();
    let mut clip = orbe_anim::Clip::new(2.0);
    clip.set_key(
        &path,
        "position",
        0.0,
        Variant::Vec2(orbe_math::Vec2::new(0.0, 0.0)),
    );
    clip.set_key(
        &path,
        "position",
        2.0,
        Variant::Vec2(orbe_math::Vec2::new(100.0, 0.0)),
    );
    let clips = std::collections::BTreeMap::from([("open".to_string(), clip.write())]);
    s.apply(Action::SetAnimations(player, Variant::Dict(clips), false));
    frame(&ctx, &mut s);
    assert_eq!(s.timeline.animation, "open");
    s.timeline.preview = true;
    s.timeline.time = 1.0;
    let tree = s.editor.tree();
    let posed = s.timeline.posed(tree, None, &ctx).unwrap();
    let shown = posed.find(posed.root(), &path).unwrap();
    assert_eq!(
        posed.property(shown, "position"),
        Some(&Variant::Vec2(orbe_math::Vec2::new(50.0, 0.0)))
    );
    // The preview is only a view: the scene keeps what it had.
    assert_ne!(
        tree.property(door, "position"),
        posed.property(shown, "position")
    );
    frame(&ctx, &mut s);
    s.apply(Action::Undo);
    assert!(crate::app::timeline::clips(s.editor.tree(), player).is_empty());
    assert!(!s.timeline.preview);
    frame(&ctx, &mut s);
}

#[test]
fn a_key_is_dragged_and_bent_in_the_curves_of_an_animation() {
    use orbe_anim::{Clip, Side};
    use orbe_core::Variant;
    let (ctx, mut s) = studio();
    s.apply(Action::Add("Node2D"));
    s.apply(Action::Deselect);
    s.apply(Action::Add("AnimationPlayer"));
    let player = s.editor.selection().unwrap();
    let mut clip = Clip::new(2.0);
    for (time, turn) in [(0.0, 0.0), (1.0, 1.0), (2.0, 0.0)] {
        clip.set_key("Node2D", "rotation", time, Variant::Float(turn));
    }
    let clips = std::collections::BTreeMap::from([("spin".to_string(), clip.write())]);
    s.apply(Action::SetAnimations(player, Variant::Dict(clips), false));
    s.timeline.graph.open = true;
    frame(&ctx, &mut s);
    frame(&ctx, &mut s);
    let now = |s: &Studio| {
        let clips = crate::app::timeline::clips(s.editor.tree(), player);
        Clip::read(&clips["spin"]).unwrap()
    };
    let area = ctx
        .read_response(egui::Id::unique("timeline-curves"))
        .unwrap()
        .rect;
    // The middle key is the highest: 1 of what goes from -0.15 to 1.15.
    let sheet = area.shrink2(egui::vec2(6.0, 12.0));
    let key = egui::pos2(
        sheet.center().x,
        sheet.bottom() - sheet.height() * 1.15 / 1.3,
    );
    let drag = |s: &mut Studio, from: egui::Pos2, to: egui::Pos2| {
        for events in [
            vec![pointer(from)],
            vec![button(from, true)],
            vec![pointer(from.lerp(to, 0.5))],
            vec![pointer(to)],
            vec![button(to, false)],
            Vec::new(),
        ] {
            frame_with(&ctx, s, events);
        }
    };
    drag(&mut s, key, key + egui::vec2(0.0, sheet.height() / 2.6));
    let read = now(&s);
    assert_eq!(read.lanes()[0].times().nth(1), Some(1.0));
    let Some(Variant::Float(turn)) = read.lanes()[0].value(1).cloned() else {
        panic!("{read:?}")
    };
    assert!((turn - 0.5).abs() < 0.02, "{turn}");
    // One drag is one step to undo, and so is bending it.
    s.apply(Action::Undo);
    assert_eq!(now(&s).lanes()[0].value(1), Some(&Variant::Float(1.0)));
    frame(&ctx, &mut s);
    let across = f64::from(sheet.width()) / 2.0;
    let up = f64::from(sheet.height()) / 1.3;
    let way = egui::vec2(across as f32, -up as f32).normalized() * -40.0;
    drag(&mut s, key + way, key - egui::vec2(60.0, 0.0));
    let lane = now(&s).lanes()[0].clone();
    assert_eq!(lane.interpolation(), "cubic");
    let Some(Variant::Float(steep)) = lane.slope(1, Side::Into) else {
        panic!("{lane:?}")
    };
    assert!(steep.abs() < 0.05, "{steep}");
    s.apply(Action::Undo);
    assert_eq!(now(&s).lanes()[0].interpolation(), "linear");
}

#[test]
fn the_states_of_a_model_are_written_shown_and_undone() {
    use orbe_core::Variant;
    use orbe_runtime::States;
    let (ctx, mut s) = studio();
    s.apply(Action::Add("MeshInstance3D"));
    let hero = s.editor.selection().unwrap();
    frame(&ctx, &mut s);
    // A mesh without states does not open them by itself.
    assert_eq!(s.states.model(), None);
    s.apply(Action::ShowStates(hero));
    frame(&ctx, &mut s);
    assert_eq!(s.states.model(), Some(hero));
    let states = crate::app::states::propose(&["idle", "walk", "run", "jump"]);
    s.apply(Action::SetStates(hero, states.clone(), false));
    assert_eq!(States::of(s.editor.tree(), hero), Some(states.clone()));
    assert_eq!(
        s.editor.tree().property(hero, "model_animation"),
        Some(&Variant::Str("idle".into()))
    );
    frame(&ctx, &mut s);
    // Each thing that can be picked draws its side.
    for picked in [
        crate::app::states::Picked::State("walk".into()),
        crate::app::states::Picked::Change(0),
        crate::app::states::Picked::Change(99),
        crate::app::states::Picked::State("gone".into()),
    ] {
        s.states.picked = picked;
        frame(&ctx, &mut s);
    }
    assert_eq!(States::of(s.editor.tree(), hero), Some(states));
    s.apply(Action::Undo);
    assert_eq!(States::of(s.editor.tree(), hero), None);
    // Another node closes them, and going back opens them only if there are any.
    s.apply(Action::Redo);
    s.apply(Action::Deselect);
    s.apply(Action::Add("Node3D"));
    frame(&ctx, &mut s);
    assert_eq!(s.states.model(), None);
    s.apply(Action::Select(hero));
    frame(&ctx, &mut s);
    assert_eq!(s.states.model(), Some(hero));
}

#[test]
fn a_state_dragged_into_a_group_belongs_to_it() {
    use orbe_runtime::{Group, State, States};
    let (ctx, mut s) = studio();
    s.apply(Action::Add("MeshInstance3D"));
    let hero = s.editor.selection().unwrap();
    let mut states = crate::app::states::propose(&["idle", "walk"]);
    states.states.insert(
        "ground".into(),
        State {
            group: Some(Group::default()),
            at: orbe_math::Vec2::new(420.0, 0.0),
            ..State::default()
        },
    );
    s.apply(Action::SetStates(hero, states, false));
    for _ in 0..3 {
        frame(&ctx, &mut s);
    }
    let of = |name: &str| egui::Id::unique(("states-box", name));
    let middle = |name: &str| ctx.read_response(of(name)).unwrap().rect.center();
    let (from, to) = (middle("walk"), middle("ground"));
    frame_with(&ctx, &mut s, vec![pointer(from), button(from, true)]);
    frame_with(&ctx, &mut s, vec![pointer(from.lerp(to, 0.5))]);
    frame_with(&ctx, &mut s, vec![pointer(to)]);
    frame_with(&ctx, &mut s, vec![button(to, false)]);
    frame(&ctx, &mut s);
    let now = States::of(s.editor.tree(), hero).unwrap();
    assert_eq!(now.states["walk"].within, "ground");
    assert_eq!(now.states["idle"].within, "");
    // Each side is drawn, and taking it back is one step.
    for name in ["ground", "walk"] {
        s.states.picked = crate::app::states::Picked::State(name.into());
        frame(&ctx, &mut s);
    }
    s.apply(Action::Undo);
    let was = States::of(s.editor.tree(), hero).unwrap();
    assert_eq!(was.states["walk"].within, "");
    assert_eq!(was.states["walk"].at, orbe_math::Vec2::new(182.0, 0.0));
}

#[test]
fn what_stops_a_script_in_the_game_is_marked_in_its_code() {
    let (ctx, mut s) = studio();
    s.apply(Action::Add("Node2D"));
    let h = s.editor.selection().unwrap();
    s.apply(Action::SetScript(
        h,
        "fn _ready() {\n    nothing()\n}\n".to_string(),
    ));
    s.apply(Action::Play);
    for _ in 0..3 {
        frame(&ctx, &mut s);
    }
    s.apply(Action::Stop);
    assert_eq!(s.run_errors.len(), 1);
    s.apply(Action::ShowScript(true));
    frame(&ctx, &mut s);
    assert_eq!(s.run_errors.len(), 1);
}

#[test]
fn a_breakpoint_holds_the_running_game_until_told_to_go_on() {
    let (ctx, mut s) = studio();
    s.apply(Action::Select(s.editor.tree().root()));
    let code = "let n = 0\nfn _process(delta) {\n    n += 1\n}\n";
    let value = orbe_core::Variant::Str(code.to_string()).to_text();
    s.apply(Action::SetProperty("script".into(), value));
    let node = s.editor.tree().path_of(s.editor.tree().root()).unwrap();
    s.script
        .breakpoints
        .insert(node.clone(), [(3, String::new())].into());
    s.apply(Action::Play);
    frame(&ctx, &mut s);
    frame(&ctx, &mut s);
    let held = s.debugger.held.clone().unwrap();
    assert_eq!((held.node, held.stop.line()), (node, 3));
    assert_eq!(held.stop.steps[0].calls[0].variables[0].0, "delta");
    // Nothing moves while it is held: the same stop is still there.
    let frames = s.play.as_ref().unwrap().frames();
    frame(&ctx, &mut s);
    assert_eq!(s.play.as_ref().unwrap().frames(), frames);
    s.script.breakpoints.clear();
    frame_with(&ctx, &mut s, vec![key(egui::Key::F8, true)]);
    frame(&ctx, &mut s);
    assert!(s.debugger.held.is_none());
    assert!(s.play.as_ref().unwrap().frames() > frames);
    s.apply(Action::Stop);
}

#[test]
fn breakpoints_come_back_with_their_scene_and_follow_their_node() {
    let dir = std::env::temp_dir().join(format!("orbe-studio-marks-{}", std::process::id()));
    let ini = dir.join("cfg").join("studio.ini");
    std::fs::create_dir_all(&dir).unwrap();
    let scene = |name: &str, node: &str| {
        let text = format!(
            "orbe_scene 1\n\nnode \"World\" \"Node2D\"\n\nnode \"{node}\" \"Node2D\" parent \".\"\nscript = \"let a = 1\\nlet b = 2\\nlet c = 3\"\n"
        );
        let file = dir.join(name);
        std::fs::write(&file, text).unwrap();
        file.to_string_lossy().into_owned()
    };
    let (one, two) = (scene("one.orb", "Hero"), scene("two.orb", "Foe"));
    let start = |open: &str| {
        let (ctx, mut s) = studio();
        s.configure(crate::settings::Settings::default(), Some(ini.clone()));
        s.open_path(open);
        frame(&ctx, &mut s);
        (ctx, s)
    };
    let lines = |s: &Studio| s.script.breakpoints.clone();
    let mark = |node: &str| -> orbe_runtime::Breakpoints {
        [(node.to_string(), [(2, "a > 0".to_string())].into())].into()
    };
    let (ctx, mut s) = start(&one);
    s.script.breakpoints = mark("Hero");
    frame(&ctx, &mut s);
    // Another scene has its own, and going back brings these.
    s.open_path(&two);
    assert!(lines(&s).is_empty());
    s.script.breakpoints = mark("Foe");
    s.open_path(&one);
    assert_eq!(lines(&s), mark("Hero"));
    // Under another name, and back when that is undone.
    frame(&ctx, &mut s);
    let root = s.editor.tree().root();
    let hero = s.editor.tree().find(root, "Hero").unwrap();
    s.apply(Action::Select(hero));
    s.apply(Action::Rename("Champion".into()));
    frame(&ctx, &mut s);
    assert_eq!(lines(&s), mark("Champion"));
    s.apply(Action::Undo);
    frame(&ctx, &mut s);
    assert_eq!(lines(&s), mark("Hero"));
    s.apply(Action::Redo);
    frame(&ctx, &mut s);
    s.apply(Action::Save);
    // The editor closed and opened again.
    let (_, s) = start(&one);
    assert_eq!(lines(&s), mark("Champion"));
    let (_, s) = start(&two);
    assert_eq!(lines(&s), mark("Foe"));
    // A line the script no longer has is let go.
    let kept = dir.join("cfg").join("breakpoints.txt");
    std::fs::write(&kept, format!("{two}\tFoe\t40\t\n{two}\tGone\t1\t\n")).unwrap();
    let (_, s) = start(&two);
    assert!(lines(&s).is_empty());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn the_inspector_names_the_root_of_the_scene_just_opened() {
    let dir = std::env::temp_dir().join(format!("orbe-studio-names-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (ctx, mut s) = studio();
    for name in ["First", "Second"] {
        let file = dir.join(format!("{name}.orb"));
        std::fs::write(
            &file,
            format!("orbe_scene 1\n\nnode \"{name}\" \"Node2D\"\n"),
        )
        .unwrap();
        s.open_path(&file.to_string_lossy());
        s.apply(Action::Select(s.editor.tree().root()));
        frame(&ctx, &mut s);
        assert_eq!(s.shown_name(), name);
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A running game whose root has `code`, held at `line`.
fn held_at(code: &str, line: u32) -> (egui::Context, Studio) {
    let (ctx, mut s) = studio();
    s.apply(Action::Select(s.editor.tree().root()));
    let root = s.editor.tree().root();
    s.apply(Action::SetScript(root, code.to_string()));
    let node = s.editor.tree().path_of(root).unwrap();
    if line > 0 {
        let lines = [(line, String::new())].into();
        s.script.breakpoints.insert(node, lines);
    }
    s.apply(Action::Play);
    frame(&ctx, &mut s);
    frame(&ctx, &mut s);
    (ctx, s)
}

#[test]
fn the_keys_step_over_into_and_out_of_functions() {
    let code = "fn half(n) {\n    return n / 2\n}\nfn _process(delta) {\n    let a = half(8)\n    let b = a\n}\n";
    let (ctx, mut s) = held_at(code, 5);
    s.debugger.watched = vec!["n * 10".into(), "a".into(), "a +".into()];
    let mut go = |shift: bool, code| {
        let mut event = key(code, true);
        if let egui::Event::Key { modifiers, .. } = &mut event {
            modifiers.shift = shift;
        }
        frame_with(&ctx, &mut s, vec![event]);
        let held = s.debugger.held.as_ref().unwrap();
        held.stop.steps[held.step].line()
    };
    use egui::Key::{F10, F11};
    assert_eq!(go(false, F11), 2);
    assert_eq!(go(true, F11), 6);
    assert_eq!(go(true, F10), 2);
    assert_eq!(go(true, F10), 5);
    assert_eq!(go(false, F10), 6);
    // There is no line after the last one.
    assert_eq!(go(false, F10), 6);
    // The game itself can be looked at too.
    s.debugger.held.as_mut().unwrap().code = false;
    frame(&ctx, &mut s);
    assert!(s.debugger.held.is_some());
}

#[test]
fn a_script_that_fails_holds_the_game_once_where_it_did() {
    let code = "fn _process(delta) {\n    let list = [1]\n    let n = list[4]\n}\n";
    let (ctx, mut s) = held_at(code, 0);
    let held = s.debugger.held.clone().unwrap();
    assert_eq!(held.stop.steps[held.step].line(), 3);
    assert!(held.stop.error.is_some());
    let stop = held.stop.clone();
    s.apply(Action::Debug(crate::app::debug::Go::On));
    s.debugger.hold(held.node.clone(), stop.clone(), false);
    assert!(s.debugger.held.is_none());
    // Asked for with a breakpoint, it does every time.
    s.debugger.hold(held.node, stop, true);
    assert!(s.debugger.held.is_some());
    s.apply(Action::Stop);
    assert!(s.debugger.held.is_none());
    assert_eq!(s.run_errors.len(), 1);
    frame(&ctx, &mut s);
}

#[test]
fn a_mesh_is_made_solid_with_a_still_body_of_its_shape() {
    let (ctx, mut s) = studio();
    s.apply(Action::Add("MeshInstance3D"));
    let mesh = s.editor.selection().unwrap();
    s.apply(Action::SetProperty("mesh".into(), "\"cube\"".into()));
    s.apply(Action::MakeSolid(mesh));
    let body = s.editor.selection().unwrap();
    let tree = s.editor.tree();
    assert_eq!(tree.node(body).unwrap().kind(), "StaticBody3D");
    assert!(crate::solid::has_body(tree, mesh));
    match tree.property(body, "faces") {
        Some(orbe_core::Variant::Array(corners)) => assert_eq!(corners.len(), 36),
        other => panic!("{other:?}"),
    }
    frame(&ctx, &mut s);
    s.apply(Action::Undo);
    assert!(!crate::solid::has_body(s.editor.tree(), mesh));
    s.apply(Action::Add("MeshInstance3D"));
    let bare = s.editor.selection().unwrap();
    s.apply(Action::SetProperty("mesh".into(), "\"\"".into()));
    s.apply(Action::MakeSolid(bare));
    assert!(s.status().is_some_and(|(_, error)| error));
}

#[test]
fn a_vehicle_gets_four_wheels_its_size_and_a_script_that_drives_it() {
    let (ctx, mut s) = studio();
    s.apply(Action::Add("VehicleBody3D"));
    let car = s.editor.selection().unwrap();
    s.apply(Action::SetProperty(
        "size".into(),
        "vec3(1.6, 0.6, 3.2)".into(),
    ));
    s.apply(Action::SetProperty("mass".into(), "800.0".into()));
    s.apply(Action::SetProperty(
        "position".into(),
        "vec3(0, 1.5, 0)".into(),
    ));
    let code = crate::app::script::starter("VehicleBody3D").to_string();
    s.apply(Action::SetScript(car, code));
    s.apply(Action::AddWheels(car));
    assert_eq!(s.editor.selection(), Some(car));
    assert!(crate::vehicle::rolls(s.editor.tree(), car));
    frame(&ctx, &mut s);
    let tree = s.editor.tree();
    let wheels = tree.node(car).unwrap().children().to_vec();
    assert_eq!(wheels.len(), 4);
    let guides = crate::guides3d::guides(tree);
    assert!(wheels.iter().all(|w| guides.iter().any(|g| g.node == *w)));

    let mut game = tree.clone();
    let floor = game
        .add_child(game.root(), "Floor", "StaticBody3D")
        .unwrap();
    for (key, value) in [
        ("size", "vec3(200, 1, 200)"),
        ("position", "vec3(0, -0.5, 0)"),
    ] {
        let value = orbe_core::Variant::parse(value).unwrap();
        game.set_property(floor, key, value).unwrap();
    }
    let input = orbe_project::default_input();
    let mut game = orbe_runtime::Game::new(game, input);
    let place = |g: &orbe_runtime::Game| match g.tree().property(car, "position") {
        Some(orbe_core::Variant::Vec3(v)) => *v,
        other => panic!("{other:?}"),
    };
    for _ in 0..180 {
        game.update(1.0 / 60.0);
    }
    let rest = place(&game);
    assert!(
        rest.y > 0.4 && rest.y < 1.2 && rest.z.abs() < 0.05,
        "{rest:?}"
    );
    let up = orbe_input::key_code("ArrowUp").unwrap();
    game.handle(orbe_input::Event::Button {
        input: orbe_input::Input::Key(up),
        down: true,
    });
    for _ in 0..120 {
        game.update(1.0 / 60.0);
    }
    assert!(game.failures().is_empty(), "{:?}", game.failures());
    let driven = place(&game);
    assert!(driven.z > 3.0 && driven.x.abs() < 0.2, "{driven:?}");
    s.apply(Action::Undo);
    assert!(!crate::vehicle::rolls(s.editor.tree(), car));
}

#[test]
fn a_project_or_its_folder_opens_the_main_scene() {
    let folder = std::env::temp_dir().join(format!("orbe-main-scene-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let project = folder.join("project.orbe");
    std::fs::write(
        &project,
        "orbe_project 1\nmain_scene = \"res://level.orbe\"\n",
    )
    .unwrap();
    let level = folder.join("level.orbe");
    assert_eq!(crate::app::main_scene_of(&folder), Ok(Some(level.clone())));
    assert_eq!(crate::app::main_scene_of(&project), Ok(Some(level.clone())));
    assert_eq!(crate::app::main_scene_of(&level), Ok(None));
    // The current project file opens the same way, and wins over the older one.
    let current = folder.join("project.orb");
    std::fs::write(
        &current,
        "orbe_project 1\nmain_scene = \"res://start.orb\"\n",
    )
    .unwrap();
    let start = folder.join("start.orb");
    assert_eq!(crate::app::main_scene_of(&current), Ok(Some(start.clone())));
    assert_eq!(crate::app::main_scene_of(&folder), Ok(Some(start)));
    std::fs::remove_file(&current).unwrap();
    std::fs::write(
        &project,
        "orbe_project 1\nmain_scene = \"res://../x.orbe\"\n",
    )
    .unwrap();
    assert!(crate::app::main_scene_of(&folder).is_err());
    std::fs::write(&project, "orbe_project 1\n").unwrap();
    assert!(crate::app::main_scene_of(&folder).is_err());
    std::fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn a_portable_copy_keeps_its_settings_beside_itself() {
    let folder = std::env::temp_dir().join(format!("orbe-portable-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    assert_eq!(crate::settings::portable_folder(&folder), None);
    std::fs::write(folder.join("_sc_"), "").unwrap();
    assert_eq!(
        crate::settings::portable_folder(&folder),
        Some(folder.join("data"))
    );
    std::fs::remove_dir_all(&folder).unwrap();
}

/// A new scene with an empty grid selected and the brush in hand.
fn grid_scene() -> (Context, Studio, orbe_core::Handle<orbe_scene::Node>) {
    let (ctx, mut s) = studio();
    s.apply(Action::Add("GridMap"));
    let map = s.editor.selection().unwrap();
    s.apply(Action::TileTool(TileTool::Brush));
    (ctx, s, map)
}

#[test]
fn a_grid_is_painted_filled_and_erased_piece_by_piece() {
    use crate::app::pieces::Act;
    use orbe_tiles::grid;
    let (ctx, mut s, map) = grid_scene();
    let (from, to) = ((0, 0, 0), (2, 0, 2));
    s.apply(Action::Grid(Act::Box {
        from,
        to,
        erase: false,
    }));
    s.apply(Action::EndDrag);
    assert_eq!(grid::cells(s.editor.tree(), map).len(), 9);

    // A new piece is the brush at once, turned, and fills only what the same piece holds.
    s.apply(Action::Grid(Act::Add));
    let piece = s.editor.selection().unwrap();
    assert!(grid::is_piece(s.editor.tree(), piece));
    assert_eq!(s.painting_grid(), Some(map));
    s.apply(Action::Grid(Act::Turn));
    let at = (1, 0, 1);
    s.apply(Action::Grid(Act::Fill { at, erase: false }));
    s.apply(Action::EndDrag);
    let name = s.editor.tree().node(piece).unwrap().name().to_string();
    let cells = grid::cells(s.editor.tree(), map);
    assert!(cells.values().all(|c| c.piece == name && c.turns == 1));

    // Another floor is a map of its own.
    let (from, to) = ((0, 1, 0), (4, 1, 0));
    s.apply(Action::Grid(Act::Line {
        from,
        to,
        erase: false,
    }));
    s.apply(Action::EndDrag);
    assert_eq!(grid::cells(s.editor.tree(), map).len(), 14);
    s.apply(Action::Grid(Act::Fill { at, erase: true }));
    s.apply(Action::EndDrag);
    assert_eq!(grid::cells(s.editor.tree(), map).len(), 5);
    s.apply(Action::Undo);
    assert_eq!(grid::cells(s.editor.tree(), map).len(), 14);
    for _ in 0..4 {
        frame(&ctx, &mut s);
    }

    // Nothing brings back the cells of a piece that is gone.
    s.apply(Action::Delete);
    s.apply(Action::Select(map));
    let (from, to) = ((9, 0, 9), (9, 0, 9));
    s.apply(Action::Grid(Act::Line {
        from,
        to,
        erase: false,
    }));
    assert_eq!(grid::cells(s.editor.tree(), map).len(), 1);
}

#[test]
fn an_open_space_and_a_box_too_large_are_refused() {
    use crate::app::pieces::Act;
    let (_, mut s, map) = grid_scene();
    let at = (5, 0, 5);
    s.apply(Action::Grid(Act::Fill { at, erase: false }));
    assert!(s.status().is_some_and(|(_, error)| error));
    let (from, to) = ((-100_000, 0, 0), (100_000, 0, 100));
    s.apply(Action::Grid(Act::Box {
        from,
        to,
        erase: false,
    }));
    assert!(s.status().is_some_and(|(_, error)| error));
    assert!(orbe_tiles::grid::cells(s.editor.tree(), map).is_empty());
    s.apply(Action::Tool3(crate::gizmo3d::Tool::Move));
    assert_eq!(s.painting_grid(), None);
}

#[test]
fn particles_move_in_the_view_and_the_scene_does_not_change() {
    let (ctx, mut s) = studio();
    s.apply(Action::Add("CPUParticles2D"));
    let before = s.editor.revision();
    frame(&ctx, &mut s);
    let first = s.live.stamp();
    // A slow view is not drawn for every frame.
    for _ in 0..60 {
        frame(&ctx, &mut s);
    }
    assert!(s.live.any());
    assert_ne!(s.live.stamp(), first);
    assert_eq!(s.editor.revision(), before);
    let h = s.editor.selection().unwrap();
    assert!(s.editor.tree().property(h, "emitter_time").is_none());
}

#[test]
fn a_change_in_the_inspector_reaches_every_picked_node_that_has_it() {
    use orbe_core::Variant;
    let (ctx, mut s) = studio();
    let root = s.editor.tree().root();
    let mut add = |kind| {
        s.apply(Action::Select(root));
        s.apply(Action::Add(kind));
        s.editor.selection().unwrap()
    };
    let (a, b, plain) = (add("Sprite2D"), add("ColorRect"), add("Node"));
    let at = |x, y| Variant::Vec2(orbe_math::Vec2::new(x, y));
    s.editor.set_property(a, "position", at(3.0, 4.0)).unwrap();
    s.editor
        .set_property(b, "position", at(30.0, 40.0))
        .unwrap();
    s.apply(Action::Select(b));
    s.apply(Action::Toggle(plain));
    s.apply(Action::Toggle(a));
    assert_eq!(s.editor.selected_count(), 3);
    assert_eq!(s.editor.selection(), Some(a));
    frame(&ctx, &mut s);
    s.apply(Action::SetValue("position".into(), at(3.0, 9.0)));
    frame(&ctx, &mut s);
    let place = |s: &Studio, h| s.editor.tree().property(h, "position").cloned();
    assert_eq!(place(&s, a), Some(at(3.0, 9.0)));
    assert_eq!(place(&s, b), Some(at(30.0, 9.0)));
    assert_eq!(place(&s, plain), None);
    // One undo takes all of it back.
    s.apply(Action::Undo);
    assert_eq!(place(&s, a), Some(at(3.0, 4.0)));
    assert_eq!(place(&s, b), Some(at(30.0, 40.0)));
    s.apply(Action::RemoveProperty("position".into()));
    assert_eq!((place(&s, a), place(&s, b)), (None, None));
    s.apply(Action::Undo);
    assert_eq!(place(&s, b), Some(at(30.0, 40.0)));
}

#[test]
fn a_file_let_go_on_the_view_goes_in_the_scene_at_that_place_in_one_step() {
    use crate::app::placing::Spot;
    use orbe_core::Variant;
    let (ctx, mut s) = studio();
    let folder = std::env::temp_dir().join(format!("orbe-studio-place-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    for name in ["hero.png", "step.wav", "notes.txt"] {
        std::fs::write(folder.join(name), b"x").unwrap();
    }
    s.path_text = folder.join("level.orb").to_string_lossy().into_owned();
    s.apply(Action::Save);

    let at = orbe_math::Vec2::new(120.0, 80.0);
    s.apply(Action::PlaceFile(folder.join("hero.png"), Spot::Flat(at)));
    let sprite = s.editor.selection().unwrap();
    let tree = s.editor.tree();
    assert_eq!(tree.node(sprite).unwrap().kind(), "Sprite2D");
    assert_eq!(tree.property(sprite, "position"), Some(&Variant::Vec2(at)));
    s.apply(Action::Undo);
    assert_eq!(s.editor.tree().len(), 1, "one step takes it all back");

    let there = orbe_math::Vec3::new(1.0, 0.0, -2.0);
    s.apply(Action::PlaceFile(
        folder.join("step.wav"),
        Spot::Space(there),
    ));
    let sound = s.editor.selection().unwrap();
    let tree = s.editor.tree();
    assert_eq!(tree.node(sound).unwrap().kind(), "AudioStreamPlayer3D");
    assert_eq!(
        tree.property(sound, "position"),
        Some(&Variant::Vec3(there))
    );

    // A picture stands on the floor instead of sinking to its middle.
    std::fs::write(
        folder.join("card.svg"),
        "<svg xmlns='http://www.w3.org/2000/svg' width='100' height='100'><rect width='100' height='100'/></svg>",
    )
    .unwrap();
    s.apply(Action::PlaceFile(
        folder.join("card.svg"),
        Spot::Floor(there),
    ));
    let card = s.editor.selection().unwrap();
    let nodes = s.editor.tree().len();
    for _ in 0..200 {
        frame(&ctx, &mut s);
        std::thread::sleep(std::time::Duration::from_millis(5));
        if s.editor.tree().property(card, "position") != Some(&Variant::Vec3(there)) {
            break;
        }
    }
    match s.editor.tree().property(card, "position") {
        Some(Variant::Vec3(at)) => assert!((at.y - 0.5).abs() < 0.02 && at.x == 1.0, "{at:?}"),
        other => panic!("{other:?}"),
    }
    s.apply(Action::Undo);
    assert_eq!(s.editor.tree().len(), nodes - 1, "still one step");

    let before = s.editor.tree().len();
    s.apply(Action::PlaceFile(folder.join("notes.txt"), Spot::Flat(at)));
    assert_eq!(s.editor.tree().len(), before);
    let _ = std::fs::remove_dir_all(folder);
}

#[test]
fn what_a_probe_sees_comes_into_the_view_by_itself() {
    let (ctx, mut s) = space_studio();
    s.apply(Action::Select(s.editor.tree().root()));
    s.apply(Action::Add("ReflectionProbe"));
    frame(&ctx, &mut s);
    assert!(s.view_waits_for_probes());
    for _ in 0..2000 {
        if !s.view_waits_for_probes() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
        frame(&ctx, &mut s);
    }
    assert!(!s.view_waits_for_probes());
    // Nothing has changed since, so none looks again, and a game starts with what it saw.
    frame(&ctx, &mut s);
    assert!(!s.view_waits_for_probes());
    s.apply(Action::Play);
    frame(&ctx, &mut s);
    assert!(!s.view_waits_for_probes());
}

#[test]
fn the_mixer_changes_the_buses_of_the_project_and_takes_it_back() {
    use orbe_project::Project;
    use orbe_speaker::{Bus, Effect, Unit, MASTER};
    let folder = std::env::temp_dir().join(format!("orbe-mixer-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    Project::default().save(&folder).unwrap();
    let (ctx, mut s) = studio();
    s.path_text = folder.join("game.orb").to_string_lossy().into_owned();
    s.apply(Action::Add("AudioStreamPlayer"));
    let sound = s.editor.selection().unwrap();
    s.editor
        .set_property(sound, "bus", orbe_core::Variant::Str("Steps".into()))
        .unwrap();
    s.apply(Action::Dock(Dock::Mixer));
    frame(&ctx, &mut s);
    frame(&ctx, &mut s);
    let names = |s: &Studio| -> Vec<String> { s.desk().into_iter().map(|b| b.name).collect() };
    // The bus a sound names is there before the project knows of it, and the inspector offers it.
    assert_eq!(names(&s), [MASTER, "Steps"]);
    assert_eq!(crate::app::mixer::names(&ctx), ["Steps"]);
    let mut music = Bus::new("Music");
    music.effects = Effect::ALL.map(Unit::new).to_vec();
    music.into = "Steps".into();
    s.change_desk(vec![music.clone()]);
    s.mixer.picked = "Music".into();
    // The pointer is up: what was changed is kept.
    frame(&ctx, &mut s);
    frame(&ctx, &mut s);
    let saved = || Project::load(&folder).unwrap().unwrap().buses;
    assert_eq!(saved(), [music.clone()]);
    // A whole drag is one change.
    for volume in [0.9, 0.8, 0.7] {
        music.volume = volume;
        s.change_desk(vec![music.clone()]);
    }
    s.end_desk_change();
    assert_eq!(saved()[0].volume, 0.7);
    s.undo_desk();
    assert_eq!(saved()[0].volume, 1.0);
    s.undo_desk();
    assert!(saved().is_empty());
    s.apply(Action::Dock(Dock::Mixer));
    frame(&ctx, &mut s);
    assert!(!s.mixer.open);
    std::fs::remove_dir_all(&folder).unwrap();
}

/// A studio with a 100 by 80 rectangle at 200, 150, seen on a plane, and it.
fn flat_studio() -> (Context, Studio, orbe_core::Handle<orbe_scene::Node>) {
    let (ctx, mut s) = studio();
    s.apply(Action::Add("ColorRect"));
    let node = s.editor.selection().unwrap();
    for (key, value) in [("size", "vec2(100, 80)"), ("position", "vec2(200, 150)")] {
        s.apply(Action::SetProperty(key.into(), value.into()));
    }
    frame(&ctx, &mut s);
    frame(&ctx, &mut s);
    (ctx, s, node)
}

/// Where a point of the scene is on the screen.
fn seen(s: &Studio, x: f32, y: f32) -> egui::Pos2 {
    let at = s.shown.unwrap().on_screen(orbe_math::Vec2::new(x, y));
    egui::pos2(at.x, at.y)
}

#[test]
fn the_flat_view_shows_the_whole_screen_of_the_game_and_goes_nearer() {
    let (ctx, mut s, node) = flat_studio();
    let view = s.view_rect.unwrap();
    assert!(view.contains(seen(&s, 0.0, 0.0)) && view.contains(seen(&s, 1152.0, 648.0)));
    // The wheel goes nearer to what is under the pointer.
    let at = seen(&s, 250.0, 190.0);
    let wheel = |unit, y| egui::Event::MouseWheel {
        unit,
        delta: egui::vec2(0.0, y),
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Unknown,
        modifiers: egui::Modifiers::NONE,
    };
    let before = s.shown.unwrap().scale;
    frame_with(&ctx, &mut s, vec![pointer(at)]);
    frame_with(&ctx, &mut s, vec![wheel(egui::MouseWheelUnit::Line, 3.0)]);
    frame_with(&ctx, &mut s, Vec::new());
    assert!(s.shown.unwrap().scale < before * 0.8);
    assert!((seen(&s, 250.0, 190.0) - at).length() < 1.0);
    // Two fingers on a pad move it.
    frame_with(&ctx, &mut s, vec![wheel(egui::MouseWheelUnit::Point, 25.0)]);
    frame_with(&ctx, &mut s, Vec::new());
    let moved = seen(&s, 250.0, 190.0) - at;
    assert!((moved - egui::vec2(0.0, 25.0)).length() < 1.0, "{moved:?}");
    // What is there is picked where it is now.
    s.apply(Action::Deselect);
    let on = seen(&s, 290.0, 220.0);
    frame_with(&ctx, &mut s, vec![pointer(on)]);
    frame_with(&ctx, &mut s, vec![button(on, true)]);
    frame_with(&ctx, &mut s, vec![button(on, false)]);
    assert_eq!(s.editor.selection(), Some(node));
    // Another scene is seen whole again.
    let folder = std::env::temp_dir().join(format!("orbe-sight-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let other = folder.join("other.orb");
    std::fs::write(&other, "orbe_scene 1\nnode \"Other\" \"Node2D\"\n").unwrap();
    s.open_path(other.to_str().unwrap());
    frame(&ctx, &mut s);
    assert!((s.shown.unwrap().scale - before).abs() < 1e-3);
    std::fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn a_drag_with_space_or_the_middle_button_moves_the_view_and_nothing_in_it() {
    let (ctx, mut s, node) = flat_studio();
    let place = |s: &Studio| s.editor.tree().property(node, "position").cloned();
    let before = place(&s);
    let space = |pressed| egui::Event::Key {
        key: egui::Key::Space,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    };
    for middle in [false, true] {
        let from = seen(&s, 250.0, 190.0);
        let press = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: match middle {
                true => egui::PointerButton::Middle,
                false => egui::PointerButton::Primary,
            },
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        frame_with(&ctx, &mut s, vec![pointer(from)]);
        frame_with(&ctx, &mut s, vec![space(!middle), press(from, true)]);
        for step in 1..=4 {
            let to = from + egui::vec2(15.0 * step as f32, 5.0 * step as f32);
            frame_with(&ctx, &mut s, vec![pointer(to)]);
        }
        // The key may be let go first.
        let end = from + egui::vec2(60.0, 20.0);
        frame_with(&ctx, &mut s, vec![space(false)]);
        frame_with(&ctx, &mut s, vec![press(end, false)]);
        frame_with(&ctx, &mut s, Vec::new());
        let moved = seen(&s, 250.0, 190.0) - from;
        assert!((moved - egui::vec2(60.0, 20.0)).length() < 1.5, "{moved:?}");
        assert_eq!(place(&s), before);
    }
    // F looks at what is picked, and at all of the screen when nothing is.
    let key = |pressed| egui::Event::Key {
        key: egui::Key::F,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    };
    let view = s.view_rect.unwrap();
    for picked in [true, false] {
        if !picked {
            s.apply(Action::Deselect);
        }
        frame_with(&ctx, &mut s, vec![pointer(view.center())]);
        frame_with(&ctx, &mut s, vec![key(true), key(false)]);
        frame_with(&ctx, &mut s, Vec::new());
        let middle = match picked {
            true => seen(&s, 250.0, 190.0),
            false => seen(&s, 576.0, 324.0),
        };
        assert!(
            (middle - view.center()).length() < 2.0,
            "{picked} {middle:?}"
        );
    }
}

#[test]
fn a_node_held_to_an_edge_starts_there_and_it_is_one_step_back() {
    let (_, mut s, node) = flat_studio();
    let full = orbe_core::Variant::Int(15);
    s.apply(Action::SetValue("anchors_preset".into(), full));
    let of = |s: &Studio, key: &str| s.editor.tree().property(node, key).cloned();
    assert_eq!(of(&s, "position"), None);
    let layout = orbe_ui::layout(s.editor.tree());
    let rect = layout.get(node).unwrap();
    assert_eq!(rect.size, orbe_math::Vec2::new(1152.0, 648.0));
    s.apply(Action::Undo);
    assert_eq!(
        of(&s, "position"),
        Some(orbe_core::Variant::Vec2(orbe_math::Vec2::new(200.0, 150.0)))
    );
    assert_eq!(of(&s, "anchors_preset"), None);
}

#[test]
fn a_game_that_adds_bars_is_played_whole_with_its_shape() {
    let (ctx, mut s, _) = flat_studio();
    s.project.screen = orbe_project::Screen {
        width: 320,
        height: 320,
        grows: orbe_project::Grows::Fit,
        full: false,
    };
    s.apply(Action::Play);
    frame(&ctx, &mut s);
    frame(&ctx, &mut s);
    assert_eq!(s.shown.unwrap().size, (320, 320));
    let picture = s.view_rect.unwrap();
    assert!((picture.width() - picture.height()).abs() < 1.0);
    let screen = s.play.as_ref().unwrap().tree().screen();
    assert_eq!(screen, orbe_math::Vec2::new(320.0, 320.0));
}

/// A new scene with a flat terrain selected and the brush that raises in hand.
fn terrain_scene() -> (Context, Studio, orbe_core::Handle<orbe_scene::Node>) {
    let (ctx, mut s) = studio();
    s.apply(Action::Add("Terrain3D"));
    let ground = s.editor.selection().unwrap();
    s.apply(Action::Ground(crate::app::ground::Act::Take(Some(
        crate::app::ground::Brush::Raise,
    ))));
    (ctx, s, ground)
}

#[test]
fn a_stroke_shapes_the_ground_and_is_one_step_back() {
    use crate::app::ground::Act;
    use orbe_land::{Stroke, Tool};
    use orbe_math::Vec3;
    let (ctx, mut s, ground) = terrain_scene();
    let high = |s: &Studio| orbe_land::of(s.editor.tree(), ground).height(Vec3::ZERO, 128.0);
    let dab = Stroke {
        at: Vec3::ZERO,
        radius: 10.0,
        tool: Tool::Raise(2.0),
    };
    for _ in 0..3 {
        s.apply(Action::Ground(Act::Dab(vec![dab])));
    }
    s.apply(Action::EndDrag);
    assert!((high(&s).unwrap() - 6.0).abs() < 0.1);
    s.apply(Action::Undo);
    assert_eq!(high(&s), Some(0.0));

    // A layer takes the brush that lays it, and the move tools put the brushes away.
    s.apply(Action::Ground(Act::Layer(2)));
    assert_eq!(s.ground.layer, 2);
    assert!(s.works_in_space());
    for _ in 0..3 {
        frame(&ctx, &mut s);
    }
    s.apply(Action::Tool3(crate::gizmo3d::Tool::Move));
    assert!(!s.works_in_space());
    for _ in 0..3 {
        frame(&ctx, &mut s);
    }
}

#[test]
fn a_brush_opens_holes_and_closes_them() {
    use crate::app::ground::{Act, Brush};
    use orbe_land::{Stroke, Tool};
    use orbe_math::Vec3;
    let (ctx, mut s, ground) = terrain_scene();
    let hole = |s: &Studio| orbe_land::of(s.editor.tree(), ground).is_hole(Vec3::ZERO, 128.0);
    let dab = |tool: Tool| {
        let (at, radius) = (Vec3::ZERO, 10.0);
        Action::Ground(Act::Dab(vec![Stroke { at, radius, tool }]))
    };
    s.apply(Action::Ground(Act::Take(Some(Brush::Open))));
    s.apply(dab(Tool::Open));
    s.apply(Action::EndDrag);
    assert!(hole(&s));
    for _ in 0..3 {
        frame(&ctx, &mut s);
    }
    s.apply(dab(Tool::Close));
    s.apply(Action::EndDrag);
    assert!(!hole(&s));
    s.apply(Action::Undo);
    assert!(hole(&s));
}

#[test]
fn a_landscape_is_made_rained_on_and_taken_back() {
    use crate::app::ground::Act;
    use orbe_land::Form;
    let (_, mut s, ground) = terrain_scene();
    s.editor
        .set_property(ground, "detail", 64_i64.into())
        .unwrap();
    s.editor.end_gesture();
    let now = |s: &Studio| orbe_land::print_of(s.editor.tree(), ground);
    let flat = now(&s);
    for form in Form::ALL {
        s.ground.form = form;
        s.apply(Action::Ground(Act::Make));
        s.apply(Action::EndDrag);
        let made = now(&s);
        assert_ne!(made, flat);
        s.apply(Action::Ground(Act::Rain));
        s.apply(Action::EndDrag);
        assert_ne!(now(&s), made);
        s.apply(Action::Undo);
        assert_eq!(now(&s), made);
        s.apply(Action::Undo);
        assert_eq!(now(&s), flat);
        assert!(!s.status().is_some_and(|(_, error)| error));
    }
}

#[test]
fn plants_are_sown_over_a_terrain_and_changed_with_all_that_goes_with_them() {
    use crate::app::ground::Act;
    use orbe_land::{Plant, Scatter};
    let (ctx, mut s, ground) = terrain_scene();
    s.apply(Action::Ground(Act::Plants));
    assert!(s.shaping().is_none());
    for plant in Plant::ALL {
        s.apply(Action::Ground(Act::Sow(plant)));
        let h = s.editor.selection().unwrap();
        assert_eq!(orbe_land::sown_on(s.editor.tree(), h), Some(ground));
        assert_eq!(Scatter::of(s.editor.tree(), h).plant, plant);
        // The ground is still at hand.
        assert_eq!(s.terrain_here(), Some(ground));
        frame(&ctx, &mut s);
        // A second press picks the same one.
        s.editor.select(Some(ground));
        s.apply(Action::Ground(Act::Sow(plant)));
        assert_eq!(s.editor.selection(), Some(h));
    }
    let count = |s: &Studio| s.editor.tree().node(ground).unwrap().children().len();
    assert_eq!(count(&s), Plant::ALL.len());

    // Another plant grows its own way, in one step back.
    let h = s.editor.selection().unwrap();
    let solid = |s: &Studio| s.editor.tree().property(h, "use_collision") == Some(&true.into());
    assert!(solid(&s));
    s.editor.end_gesture();
    let before = Scatter::of(s.editor.tree(), h);
    s.apply(Action::SetValue("plant".into(), 0_i64.into()));
    assert!(!solid(&s));
    assert_eq!(Scatter::of(s.editor.tree(), h).density, 1200.0);
    s.apply(Action::Undo);
    assert_eq!(Scatter::of(s.editor.tree(), h), before);
    s.apply(Action::Undo);
    assert_eq!(count(&s), Plant::ALL.len() - 1);
    assert!(!s.status().is_some_and(|(_, error)| error));
}

#[test]
fn water_turns_into_another_kind_in_one_step_and_keeps_its_size() {
    use orbe_land::Water;
    let (ctx, mut s) = studio();
    s.apply(Action::Add("Water3D"));
    let h = s.editor.selection().unwrap();
    let now = |s: &Studio| Water::of(s.editor.tree(), h);
    assert_eq!(now(&s), Water::default());
    let size = orbe_math::Vec2::new(30.0, 12.0);
    s.apply(Action::SetValue(
        "size".into(),
        orbe_core::Variant::Vec2(size),
    ));
    s.editor.end_gesture();
    let lake = now(&s);
    let mut seen = vec![lake];
    for kind in 1..6_i64 {
        s.apply(Action::SetValue("water".into(), kind.into()));
        s.editor.end_gesture();
        let turned = now(&s);
        assert_eq!((turned.size, turned.depth), (size, 10.0));
        assert!(!seen.contains(&turned), "{kind}");
        seen.push(turned);
        frame(&ctx, &mut s);
    }
    s.apply(Action::Undo);
    assert_eq!(now(&s), seen[4]);
    // Back to a lake, all is as it was.
    s.apply(Action::SetValue("water".into(), 0_i64.into()));
    assert_eq!(now(&s), lake);
    assert!(!s.status().is_some_and(|(_, error)| error));

    // Its guide goes from the surface to the bottom.
    let guides = crate::guides3d::guides(s.editor.tree());
    let ends = crate::guides3d::points(&guides);
    let low = ends.iter().map(|p| p.y).fold(f32::MAX, f32::min);
    let high = ends.iter().map(|p| p.y).fold(f32::MIN, f32::max);
    assert!(
        (low + 10.0).abs() < 1e-3 && high.abs() < 1e-3,
        "{low} {high}"
    );
}

#[test]
fn every_plant_has_a_picture_of_itself() {
    use orbe_land::Plant;
    let none = orbe_math::Color::new(0.0, 0.0, 0.0, 0.0);
    let green = [orbe_render3d::LEAF, orbe_render3d::OTHER];
    for plant in Plant::ALL {
        let scene = orbe_render3d::portrait(plant, green);
        let image = orbe_render3d::render3d(&scene, 48, 48, none).unwrap();
        let pixels = image.pixels().as_chunks::<4>().0;
        let drawn = pixels.iter().filter(|p| p[3] > 128).count();
        assert!((48..48 * 40).contains(&drawn), "{plant:?} {drawn}");
        // None of it is cut by the edge.
        let edge = (0..48).flat_map(|i| [i, 47 * 48 + i, i * 48, i * 48 + 47]);
        assert!(edge.into_iter().all(|i| pixels[i][3] < 8), "{plant:?}");
    }
}

#[test]
fn holding_the_button_over_a_terrain_raises_it() {
    use egui::{pos2, Event, Modifiers, PointerButton};
    let (ctx, mut s, ground) = terrain_scene();
    let go = |s: &mut Studio, events: Vec<Event>| {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                pos2(0.0, 0.0),
                egui::vec2(1400.0, 900.0),
            )),
            events,
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| s.show(ui));
        out.textures_delta.clear();
    };
    for _ in 0..3 {
        go(&mut s, Vec::new());
    }
    let pos = pos2(700.0, 450.0);
    let button = |pressed| Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::default(),
    };
    go(&mut s, vec![Event::PointerMoved(pos)]);
    go(&mut s, vec![button(true)]);
    for _ in 0..6 {
        go(&mut s, Vec::new());
    }
    go(&mut s, vec![button(false)]);
    go(&mut s, Vec::new());
    assert!(!orbe_land::of(s.editor.tree(), ground).is_bare());
    s.apply(Action::Undo);
    assert!(orbe_land::of(s.editor.tree(), ground).is_bare());
}

#[test]
fn a_picture_gives_a_terrain_its_heights() {
    let dir = std::env::temp_dir().join(format!("orbe-studio-heights-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    // A square of numbers that rises from left to right.
    let side = 65_usize;
    let rise = |i: usize| ((i % side) as f32 / (side - 1) as f32 * 65_535.0) as u16;
    let raw: Vec<u8> = (0..side * side)
        .flat_map(|i| rise(i).to_le_bytes())
        .collect();
    std::fs::write(dir.join("rise.raw"), raw).unwrap();
    std::fs::write(dir.join("words.png"), b"not a picture").unwrap();
    let (ctx, mut s, ground) = terrain_scene();
    s.ground.tall = 30.0;
    s.set_launcher(answering(Some(dir.join("rise.raw"))));
    s.apply(Action::Browse(crate::picker::Browse::Heights));
    frame(&ctx, &mut s);
    let land = orbe_land::of(s.editor.tree(), ground);
    let most = land.cells() as isize;
    assert!(land.point(0, 9) < 0.2 && land.point(most, 9) > 29.8);
    assert!(s.status().is_none());
    s.apply(Action::EndDrag);
    // One step takes it back, and what is no picture changes nothing and says so.
    s.apply(Action::Heights(dir.join("words.png")));
    assert!(s.status().is_some_and(|(_, error)| error));
    assert_eq!(*orbe_land::of(s.editor.tree(), ground), *land);
    s.apply(Action::Undo);
    assert!(orbe_land::of(s.editor.tree(), ground).is_bare());
    let _ = std::fs::remove_dir_all(&dir);
}
