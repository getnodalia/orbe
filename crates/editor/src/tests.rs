use super::*;
use orbe_math::Vec2;

fn editor() -> Editor {
    Editor::new().unwrap()
}

#[test]
fn adding_names_and_selects_nodes() {
    let mut e = editor();
    let root = e.tree().root();
    let a = e.add_node(root, "Sprite2D").unwrap();
    let b = e.add_node(root, "Sprite2D").unwrap();
    assert_eq!(e.tree().node(a).unwrap().name(), "Sprite");
    assert_eq!(e.tree().node(b).unwrap().name(), "Sprite2");
    assert_eq!(e.selection(), Some(b));
    assert!(e.is_modified());
}

#[test]
fn undo_and_redo_walk_the_history() {
    let mut e = editor();
    let root = e.tree().root();
    let a = e.add_node(root, "Node2D").unwrap();
    e.rename(a, "Player").unwrap();
    e.remove_node(a).unwrap();
    assert_eq!(e.tree().len(), 1);
    assert!(e.undo());
    assert_eq!(e.tree().node(a).unwrap().name(), "Player");
    assert!(e.undo());
    assert_eq!(e.tree().node(a).unwrap().name(), "Node");
    assert!(e.redo());
    assert_eq!(e.tree().node(a).unwrap().name(), "Player");
    // A new edit drops what could be redone.
    e.rename(a, "Hero").unwrap();
    assert!(!e.can_redo());
    while e.undo() {}
    assert_eq!(e.tree().len(), 1);
    assert!(!e.undo());
}

#[test]
fn failed_edits_change_nothing() {
    let mut e = editor();
    let root = e.tree().root();
    let a = e.add_node(root, "Node2D").unwrap();
    let steps = e.undo.len();
    assert!(e.rename(a, "bad/name").is_err());
    assert!(e.remove_node(root).is_err());
    assert!(e.reparent(a, a).is_err());
    assert!(e.set_property_text(a, "x", "vec2(").is_err());
    assert!(e.set_property(a, "not valid", Variant::Nil).is_err());
    assert_eq!(e.undo.len(), steps);
    assert_eq!(e.tree().len(), 2);
}

#[test]
fn dragging_a_value_is_one_undo_step() {
    let mut e = editor();
    let root = e.tree().root();
    let a = e.add_node(root, "Node2D").unwrap();
    for x in 0..50 {
        e.set_property(a, "position", Variant::Vec2(Vec2::new(x as f32, 0.0)))
            .unwrap();
    }
    e.set_property(a, "scale", Variant::Float(2.0)).unwrap();
    assert!(e.undo()); // scale
    assert_eq!(e.tree().property(a, "scale"), None);
    assert!(e.undo()); // all of position
    assert_eq!(e.tree().property(a, "position"), None);
}

#[test]
fn property_text_uses_the_scene_syntax() {
    let mut e = editor();
    let root = e.tree().root();
    e.set_property_text(root, "position", " vec2(3, 4) ")
        .unwrap();
    assert_eq!(
        e.tree().property(root, "position"),
        Some(&Variant::Vec2(Vec2::new(3.0, 4.0)))
    );
    assert!(e.remove_property(root, "position").unwrap());
    assert!(!e.remove_property(root, "position").unwrap());
}

#[test]
fn duplicate_copies_the_subtree_with_new_names() {
    let mut e = editor();
    let root = e.tree().root();
    let a = e.add_node(root, "Node2D").unwrap();
    e.set_property(a, "hp", Variant::Int(3)).unwrap();
    let child = e.add_node(a, "Sprite2D").unwrap();
    e.set_property(child, "z", Variant::Int(1)).unwrap();
    let copy = e.duplicate(a).unwrap();
    assert_ne!(copy, a);
    assert_eq!(e.tree().node(copy).unwrap().name(), "Node2");
    assert_eq!(e.tree().property(copy, "hp"), Some(&Variant::Int(3)));
    let copied_child = e.tree().child_named(copy, "Sprite").unwrap();
    assert_eq!(e.tree().property(copied_child, "z"), Some(&Variant::Int(1)));
    assert_eq!(e.tree().len(), 5);
    assert!(e.duplicate(root).is_err());
    assert!(e.undo());
    assert_eq!(e.tree().len(), 3);
}

#[test]
fn removing_a_selected_node_selects_its_parent_and_undo_keeps_a_valid_selection() {
    let mut e = editor();
    let root = e.tree().root();
    let a = e.add_node(root, "Node2D").unwrap();
    let b = e.add_node(a, "Node2D").unwrap();
    e.remove_node(b).unwrap();
    assert_eq!(e.selection(), Some(a));
    e.select(Some(b));
    assert_eq!(e.selection(), None);
    e.undo();
    e.undo();
    assert!(e.selection().is_some());
}

#[test]
fn duplicating_keeps_names_with_spaces() {
    let mut e = editor();
    let root = e.tree().root();
    let a = e.add_node(root, "Node2D").unwrap();
    e.rename(a, "My Node").unwrap();
    let copy = e.duplicate(a).unwrap();
    assert_eq!(e.tree().node(copy).unwrap().name(), "My Node2");
}

#[test]
fn history_is_bounded() {
    let mut e = editor();
    let root = e.tree().root();
    for i in 0..(MAX_HISTORY + 50) {
        e.set_property(root, "n", Variant::Int(i as i64)).unwrap();
        e.rename(root, "Root").unwrap_or(());
        e.add_node(root, "Node").ok();
        e.select(Some(root));
        e.remove_property(root, "n").unwrap();
    }
    assert!(e.undo.len() <= MAX_HISTORY);
}

#[test]
fn the_size_of_the_screen_is_not_a_change_to_save() {
    let mut e = editor();
    let before = (e.is_modified(), e.revision());
    let screen = orbe_math::Vec2::new(320.0, 180.0);
    e.set_screen(screen);
    assert_eq!(e.tree().screen(), screen);
    assert_eq!(e.is_modified(), before.0);
    assert_ne!(e.revision(), before.1, "it is drawn anew");
    let now = e.revision();
    e.set_screen(screen);
    assert_eq!(e.revision(), now);
    e.add_node(e.tree().root(), "Node2D").unwrap();
    e.set_screen(orbe_math::Vec2::new(640.0, 360.0));
    assert!(e.is_modified(), "what was not saved still is not");
}

#[test]
fn save_and_open_round_trip_and_track_unsaved_work() {
    let dir = std::env::temp_dir().join(format!("orbe-editor-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("scene.orbe");
    let mut e = editor();
    let root = e.tree().root();
    let a = e.add_node(root, "Sprite2D").unwrap();
    e.set_property_text(a, "position", "vec2(1, 2)").unwrap();
    assert!(e.is_modified());
    e.save(&path).unwrap();
    assert!(!e.is_modified());
    assert!(!dir.join("scene.orbe.tmp").exists());
    e.rename(a, "Moved").unwrap();
    assert!(e.is_modified());

    let mut other = editor();
    other.open(&path).unwrap();
    assert!(!other.is_modified());
    assert!(!other.can_undo());
    assert_eq!(other.to_text(), std::fs::read_to_string(&path).unwrap());
    let sprite = other
        .tree()
        .child_named(other.tree().root(), "Sprite")
        .unwrap();
    assert_eq!(
        other.tree().property(sprite, "position"),
        Some(&Variant::Vec2(Vec2::new(1.0, 2.0)))
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn hostile_files_are_errors_not_crashes() {
    let mut e = editor();
    assert!(e.open_text("garbage").is_err());
    assert!(e
        .open_text("orbe_scene 1\nnode \"A\" \"Node2D\" parent \"nope\"\n")
        .is_err());
    assert!(e.open(Path::new("/definitely/not/here.orbe")).is_err());
    assert!(e.save(Path::new("/definitely/not/here/x.orbe")).is_err());
    // The scene survived every failure.
    assert_eq!(e.tree().len(), 1);
}

#[test]
fn a_finished_gesture_does_not_merge_with_the_next_one() {
    let mut e = editor();
    let root = e.tree().root();
    let set = |e: &mut Editor, x: f32| {
        e.set_property(root, "position", Variant::Vec2(Vec2::new(x, 0.0)))
            .unwrap();
    };
    set(&mut e, 1.0);
    set(&mut e, 2.0);
    e.end_gesture();
    set(&mut e, 3.0);
    set(&mut e, 4.0);
    assert!(e.undo());
    assert_eq!(
        e.tree().property(root, "position"),
        Some(&Variant::Vec2(Vec2::new(2.0, 0.0)))
    );
    assert!(e.undo());
    assert!(e.tree().property(root, "position").is_none());
}

#[test]
fn connecting_writes_the_function_and_the_wire_as_one_step() {
    let mut e = editor();
    let root = e.tree().root();
    let button = e.add_node(root, "Button").unwrap();
    let wire = orbe_scene::Connection {
        once: false,
        binds: Vec::new(),
        signal: "pressed".into(),
        target: "..".into(),
        function: "open".into(),
    };
    e.connect(
        button,
        wire.clone(),
        Some((root, "fn open() {\n}\n".into())),
    )
    .unwrap();
    assert_eq!(
        orbe_scene::connections(e.tree(), button),
        std::slice::from_ref(&wire)
    );
    assert!(e.tree().property(root, "script").is_some());
    assert!(e.undo());
    assert!(orbe_scene::connections(e.tree(), button).is_empty());
    assert!(e.tree().property(root, "script").is_none());
    assert!(e.redo());
    e.disconnect(button, 0).unwrap();
    assert!(e
        .tree()
        .property(button, orbe_scene::CONNECTIONS_KEY)
        .is_none());
}

#[test]
fn a_chain_of_nodes_is_one_step_and_keeps_what_is_there() {
    let mut e = editor();
    let root = e.tree().root();
    let held = e.add_named(root, "Node2D", "Held").unwrap();
    let path = [
        ("Body".to_string(), "Node2D".to_string()),
        ("Skin".to_string(), "Sprite2D".to_string()),
    ];
    let skin = e.add_chain(held, &path).unwrap();
    assert_eq!(e.selection(), Some(skin));
    assert_eq!(e.tree().path_of(skin).unwrap(), "Held/Body/Skin");
    assert_eq!(e.add_chain(held, &path).unwrap(), skin);
    assert_eq!(e.tree().len(), 4);
    assert!(e.undo());
    assert!(e.undo());
    assert_eq!(e.tree().len(), 2);
}

#[test]
fn a_copied_node_is_pasted_here_or_in_another_scene() {
    let mut e = Editor::new().unwrap();
    let root = e.tree().root();
    let a = e.add_node(root, "Node2D").unwrap();
    e.add_node(a, "Sprite2D").unwrap();
    let text = e.copy_text(a).unwrap();
    assert!(e.paste_text(root, &text).unwrap());
    let pasted = e.selection().unwrap();
    assert_ne!(pasted, a);
    assert_eq!(e.tree().node(pasted).unwrap().children().len(), 1);
    assert!(e.undo());
    let mut other = Editor::new().unwrap();
    let there = other.tree().root();
    assert!(other.paste_text(there, &text).unwrap());
    assert!(!other.paste_text(there, "hello").unwrap());
    assert!(!other.paste_text(there, &other.to_text()).unwrap());
}

#[test]
fn several_nodes_are_picked_copied_duplicated_and_removed_together() {
    let mut e = Editor::new().unwrap();
    let root = e.tree().root();
    let a = e.add_node(root, "Node2D").unwrap();
    let inner = e.add_node(a, "Node2D").unwrap();
    let b = e.add_node(root, "Sprite2D").unwrap();
    let c = e.add_node(root, "Sprite2D").unwrap();
    e.select(Some(a));
    e.toggle(inner);
    e.toggle(b);
    e.toggle(root);
    assert_eq!((e.selected_count(), e.selection()), (4, Some(root)));
    // The root and what is inside another picked node are left to it.
    assert_eq!(e.picked(), vec![a, b]);
    e.toggle(root);
    assert_eq!(e.selected_count(), 3);
    let text = e.copy_picked_text().unwrap();
    e.duplicate_picked().unwrap();
    assert_eq!((e.tree().len(), e.picked().len()), (8, 2));
    assert!(e.undo());
    assert_eq!(e.tree().len(), 5);
    assert!(e.paste_text(c, &text).unwrap());
    assert_eq!(e.tree().node(c).unwrap().children().len(), 2);
    e.select(Some(b));
    e.toggle(c);
    e.set_picked_text("visible", "false").unwrap();
    assert_eq!(e.tree().property(b, "visible"), Some(&Variant::Bool(false)));
    assert_eq!(e.tree().property(c, "visible"), Some(&Variant::Bool(false)));
    e.remove_picked().unwrap();
    assert_eq!(e.tree().len(), 3);
    assert!(e.undo());
    assert_eq!(e.tree().len(), 8);
    e.select(Some(root));
    assert!(e.remove_picked().is_err());
}

#[test]
fn moving_several_nodes_is_one_undo_step() {
    let mut e = editor();
    let root = e.tree().root();
    let a = e.add_node(root, "Node2D").unwrap();
    let b = e.add_node(root, "Node2D").unwrap();
    for x in [1.0, 2.0] {
        let at = Variant::Vec2(Vec2::new(x, 0.0));
        e.set_positions(&[(a, at.clone()), (b, at)]).unwrap();
    }
    assert!(e.undo());
    assert_eq!(e.tree().property(a, "position"), None);
    assert_eq!(e.tree().property(b, "position"), None);
}

#[test]
fn a_batch_is_one_step_and_a_failed_one_leaves_nothing() -> Result<(), EditError> {
    let mut editor = Editor::new()?;
    let root = editor.tree().root();
    editor.batch(|e| {
        let a = e.add_node(root, "Node2D")?;
        e.rename(a, "Player")
    })?;
    assert_eq!(editor.undo_depth(), 1);
    let before = editor.to_text();
    let failed: Result<(), EditError> = editor.batch(|e| {
        e.add_node(root, "Node2D")?;
        Err(EditError::NoSelection)
    });
    assert!(failed.is_err());
    assert_eq!(editor.to_text(), before);
    assert_eq!(editor.undo_depth(), 1);
    assert!(editor.undo());
    assert_eq!(editor.tree().len(), 1);
    Ok(())
}

#[test]
fn a_renamed_piece_keeps_its_cells_in_one_step() {
    use orbe_tiles::grid::{self, Grid, Placed};
    let mut e = Editor::from_tree(SceneTree::new("Root", "Node3D").unwrap());
    let root = e.tree().root();
    let map = e.add_named(root, grid::KIND, "Map").unwrap();
    let wall = e.add_named(map, grid::PIECE_KIND, "Wall").unwrap();
    let placed = |piece: &str| {
        let piece = piece.to_string();
        Grid::from([((1, 0, 2), Placed { piece, turns: 3 })])
    };
    e.set_property(map, orbe_tiles::CELLS, grid::encode(&placed("Wall")))
        .unwrap();
    e.rename(wall, "Tower").unwrap();
    assert_eq!(grid::cells(e.tree(), map), placed("Tower"));
    e.undo();
    let wall = e.tree().child_named(e.tree().root(), "Map").unwrap();
    assert_eq!(grid::cells(e.tree(), wall), placed("Wall"));
}
