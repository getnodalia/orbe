// SPDX-License-Identifier: MIT
//! What a game needs to run, read from its pack: the project, the first scene and the images the
//! scene names. Nothing of that opens a window, so it is tested without one; [`play`] is the window
//! it runs in and `web` the page.
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::unimplemented,
    clippy::todo,
    clippy::unreachable
)]

pub mod pace;
pub mod play;
#[cfg(target_arch = "wasm32")]
pub mod web;

use orbe_core::{ResPath, Scheme};
use orbe_export::Pack;
use orbe_project::Project;
use orbe_render::{Font, Texture, Textures, MAX_FONTS};
use orbe_render3d::{model_paths, Model3d, Models};
use orbe_runtime::{Game, Translations};
use orbe_scene::{SceneTree, Themes};
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

/// Most distinct images one game may load.
pub const MAX_IMAGES: usize = 1024;
/// Most distinct model files one game may load.
pub const MAX_MODELS: usize = 256;
/// Most scenes one game may hold.
pub const MAX_SCENES: usize = 4096;

/// Most theme files read.
const MAX_THEMES: usize = 512;

/// A game ready to run.
pub struct Content {
    /// The game's settings.
    pub project: Project,
    /// The words the project's translations file holds.
    words: Option<Translations>,
    /// The first scene.
    pub tree: SceneTree,
    /// The images the scene names, keyed by the value the scene gives.
    pub textures: Textures,
    /// How many images were loaded.
    pub images: usize,
    /// The model files the scene's meshes name.
    pub models: Models,
    /// The game's files, for what a script or a sound asks for while it runs.
    pack: Pack,
    /// Every scene of the game by its pack key, for nodes and scripts that name one.
    scenes: Rc<BTreeMap<String, SceneTree>>,
    /// The folders the first scene sits in, where a plain path starts.
    folder: Vec<String>,
    /// The theme files of the game.
    themes: std::sync::Arc<Themes>,
    /// What could not be loaded, as `what: why`; the game still runs without it.
    pub problems: Vec<String>,
}

/// The pack key a `value` of a scene in `scene_folder` names: `res://` paths start at the root and
/// plain ones at the scene's folder, and neither may leave the root.
pub fn key_for(scene_folder: &[String], value: &str) -> Option<String> {
    let full = if value.starts_with("res://") {
        value.to_string()
    } else if value.contains("://") || value.starts_with('/') {
        return None;
    } else {
        format!("res://{}/{value}", scene_folder.join("/"))
    };
    let path = ResPath::parse(&full).ok()?;
    if path.scheme() != Scheme::Res || path.segments().is_empty() {
        return None;
    }
    Some(path.segments().join("/"))
}

/// The browser's language, such as `es-ES`.
#[cfg(target_arch = "wasm32")]
fn system_locale() -> String {
    web::language()
}

/// The system's language, as `LC_ALL`, `LC_MESSAGES` or `LANG` name it.
#[cfg(not(target_arch = "wasm32"))]
fn system_locale() -> String {
    ["LC_ALL", "LC_MESSAGES", "LANG"]
        .iter()
        .find_map(|name| std::env::var(name).ok().filter(|v| !v.is_empty()))
        .unwrap_or_default()
}

impl Content {
    /// Reads the game in `pack`: its project, its main scene and that scene's images. A pack
    /// without a usable project or first scene is an error; a missing or broken image is only a
    /// problem.
    pub fn from_pack(pack: &Pack) -> Result<Content, String> {
        let project_bytes = pack
            .get(orbe_project::FILE_NAME)
            .or_else(|| pack.get(orbe_project::OLDER_FILE_NAME))
            .ok_or_else(|| format!("the game has no {}", orbe_project::FILE_NAME))?;
        let project_text =
            std::str::from_utf8(project_bytes).map_err(|_| "the project file is not text")?;
        let project = Project::from_text(project_text).map_err(|e| e.to_string())?;
        let main = project
            .main_scene
            .clone()
            .ok_or("the project has no main scene to start with")?;
        let scene_bytes = pack
            .get(&main)
            .ok_or_else(|| format!("the main scene {main} is not in the game"))?;
        let scene_text =
            std::str::from_utf8(scene_bytes).map_err(|_| format!("{main} is not text"))?;
        let mut tree = SceneTree::from_text(scene_text).map_err(|e| format!("{main}: {e}"))?;
        let folder = scene_folder(&main);
        let mut textures = orbe_screen::textures();
        let mut images = 0;
        let mut problems = Vec::new();
        let mut scenes = read_scenes(pack, &folder, &mut problems);
        // What a control looks like says which pictures and fonts it needs.
        let themes = read_themes(pack, &project, &mut problems);
        for tree in std::iter::once(&mut tree).chain(scenes.values_mut()) {
            tree.set_themes(themes.clone());
        }
        // Held and spawned scenes need their files too.
        let all: Vec<&SceneTree> = std::iter::once(&tree).chain(scenes.values()).collect();
        let wanted: BTreeSet<&str> = all
            .iter()
            .flat_map(|tree| {
                tree.subtree(tree.root())
                    .into_iter()
                    .flat_map(move |h| orbe_render::picture_paths(tree, h))
            })
            .chain(themes.pictures())
            .collect();
        for (n, value) in wanted.into_iter().enumerate() {
            if n >= MAX_IMAGES {
                problems.push("the scene names too many images".into());
                break;
            }
            match load_texture(pack, &folder, value) {
                Ok(texture) => {
                    textures.insert(value, texture);
                    images += 1;
                }
                Err(e) => problems.push(format!("{value}: {e}")),
            }
        }
        let fonts: BTreeSet<&str> = all
            .iter()
            .flat_map(|tree| {
                tree.subtree(tree.root())
                    .into_iter()
                    .filter_map(move |h| orbe_render::font(tree, h))
            })
            .collect();
        for (n, value) in fonts.into_iter().enumerate() {
            if n >= MAX_FONTS {
                problems.push("the scene names too many fonts".into());
                break;
            }
            match load_font(pack, &folder, value) {
                Ok(font) => {
                    textures.insert_font(value, font);
                }
                Err(e) => problems.push(format!("{value}: {e}")),
            }
        }
        let mut models = Models::default();
        let meshes: BTreeSet<&str> = all.iter().flat_map(|tree| model_paths(tree)).collect();
        for (n, value) in meshes.into_iter().enumerate() {
            if n >= MAX_MODELS {
                problems.push("the scene names too many models".into());
                break;
            }
            match load_model(pack, &folder, value) {
                Ok(model) => {
                    problems.extend(model.warnings.iter().map(|w| format!("{value}: {w}")));
                    model.lend_flat(value, &mut textures);
                    models.insert(value, model);
                }
                Err(e) => problems.push(format!("{value}: {e}")),
            }
        }
        models.set_fonts(textures.fonts());
        models.lend(all.iter().copied());
        let words = project.translations.as_ref().and_then(|value| {
            let read = orbe_project::translation_files(value)
                .map(|file| {
                    key_for(&folder, file)
                        .and_then(|key| pack.get(&key))
                        .ok_or_else(|| format!("{file} is not in the game"))
                        .and_then(|bytes| {
                            std::str::from_utf8(bytes)
                                .map(|text| (file, text))
                                .map_err(|_| format!("{file} is not UTF-8 text"))
                        })
                })
                .collect::<Result<Vec<_>, String>>()
                .and_then(|files| Translations::read(&files));
            match read {
                Ok(words) => Some(words),
                Err(e) => {
                    problems.push(format!("{value}: {e}"));
                    None
                }
            }
        });
        Ok(Content {
            project,
            words,
            models,
            tree,
            textures,
            images,
            pack: pack.clone(),
            scenes: Rc::new(scenes),
            folder,
            themes,
            problems,
        })
    }

    /// The scripts of every scene that cannot be read, as `scene: node: why`.
    pub fn script_problems(&self) -> Vec<String> {
        let mut out = Vec::new();
        for (path, tree) in self.scenes.iter() {
            for h in tree.subtree(tree.root()) {
                let Some(orbe_core::Variant::Str(code)) = tree.property(h, "script") else {
                    continue;
                };
                if let Err(e) = orbe_script::Script::parse(code) {
                    let node = tree.path_of(h).unwrap_or_default();
                    out.push(format!("{path}: {node}: {e}"));
                }
            }
        }
        out
    }

    /// A new game from the first scene, able to read the others.
    pub fn game(&self) -> Game {
        let scenes = Rc::clone(&self.scenes);
        let folder = self.folder.clone();
        let mut game = Game::with_globals(
            self.tree.clone(),
            self.project.input.clone(),
            Box::new(move |value| {
                let key = key_for(&folder, value).ok_or("the path must be inside the game")?;
                scenes
                    .get(&key)
                    .cloned()
                    .ok_or_else(|| "the scene is not in the game".into())
            }),
            &self.project.autoload,
        );
        game.set_model_clips(orbe_runtime::ModelClips {
            lengths: self.models.clip_lengths(),
            carrier: Some(std::sync::Arc::new(self.models.carrier())),
        });
        game.set_buses(&self.project.buses);
        game.set_themes(self.themes.clone());
        for (path, width, height) in self.textures.sizes() {
            game.set_picture_size(path, width as f32, height as f32);
        }
        if let Some(words) = &self.words {
            game.set_translations(words.clone());
        }
        game.set_locale(&system_locale());
        let models = self.models.clone();
        game.set_shaper(Box::new(move |tree, h| {
            orbe_render3d::node_triangles(tree, h, &models)
        }));
        game
    }

    /// The WAV or Ogg file a sound's `stream` value names: its name in the game and its bytes.
    pub fn sound(&self, stream: &str) -> Result<(String, &[u8]), String> {
        let key = key_for(&self.folder, stream).ok_or("the path must be inside the game")?;
        let lower = key.to_ascii_lowercase();
        if ![".wav", ".ogg", ".mp3"].iter().any(|e| lower.ends_with(e)) {
            return Err("only WAV, Ogg Vorbis and MP3 sounds are played".into());
        }
        let bytes = self.pack.get(&key).ok_or("the sound is not in the game")?;
        Ok((format!("res://{key}"), bytes))
    }
}

/// The scenes of the pack. Those outside `main`, the first scene's folder, have their file paths
/// made whole. One that cannot be read is a problem and is left out.
fn read_scenes(
    pack: &Pack,
    main: &[String],
    problems: &mut Vec<String>,
) -> BTreeMap<String, SceneTree> {
    let mut scenes = BTreeMap::new();
    let files = pack.paths().filter(|p| {
        let scene = p
            .rsplit_once('.')
            .is_some_and(|(_, e)| orbe_scene::is_scene_extension(e));
        let name = p.rsplit('/').next().unwrap_or(p);
        scene && !orbe_project::is_file_name(name)
    });
    for path in files.take(MAX_SCENES) {
        let text = pack.get(path).and_then(|b| std::str::from_utf8(b).ok());
        match text.map(SceneTree::from_text) {
            Some(Ok(mut tree)) => {
                let folder = scene_folder(&format!("res://{path}"));
                if folder != main {
                    orbe_scene::rebase(&mut tree, &folder.join("/"));
                }
                scenes.insert(path.to_string(), tree);
            }
            Some(Err(e)) => problems.push(format!("{path}: {e}")),
            None => problems.push(format!("{path}: not text")),
        }
    }
    scenes
}

/// The theme files of the pack. One that cannot be read is a problem and is left out.
fn read_themes(
    pack: &Pack,
    project: &Project,
    problems: &mut Vec<String>,
) -> std::sync::Arc<Themes> {
    let mut files = BTreeMap::new();
    let named = pack.paths().filter(|p| {
        p.rsplit_once('.')
            .is_some_and(|(_, e)| e == orbe_scene::THEME_EXTENSION)
    });
    for path in named.take(MAX_THEMES) {
        let folder = scene_folder(&format!("res://{path}")).join("/");
        let text = pack.get(path).and_then(|b| std::str::from_utf8(b).ok());
        match text.map(|text| orbe_scene::read_theme(text, &folder)) {
            Some(Ok(theme)) => {
                files.insert(format!("res://{path}"), theme);
            }
            Some(Err(e)) => problems.push(format!("{path}: {e}")),
            None => problems.push(format!("{path}: not text")),
        }
    }
    if let Some(common) = &project.theme {
        if !files.contains_key(common) {
            problems.push(format!("{common}: the theme is not in the game"));
        }
    }
    std::sync::Arc::new(Themes::new(files, project.theme.clone()))
}

/// Reads the model file `value` names, and the files it names beside itself.
fn load_model(pack: &Pack, folder: &[String], value: &str) -> Result<Model3d, String> {
    let key = key_for(folder, value).ok_or("the path must be inside the game")?;
    let bytes = pack.get(&key).ok_or("the model is not in the game")?;
    let beside = scene_folder(&format!("res://{key}"));
    Model3d::read(bytes, &mut |name| {
        let key = key_for(&beside, name).ok_or("the path must be inside the game")?;
        pack.get(&key)
            .map(<[u8]>::to_vec)
            .ok_or_else(|| "the file is not in the game".into())
    })
}

/// The folders a `res://` scene path sits in.
fn scene_folder(main: &str) -> Vec<String> {
    match ResPath::parse(main) {
        Ok(p) => {
            let mut segments = p.segments().to_vec();
            segments.pop();
            segments
        }
        Err(_) => Vec::new(),
    }
}

const IMAGE_EXTENSIONS: [&str; 4] = [".png", ".jpg", ".jpeg", ".svg"];

fn load_texture(pack: &Pack, folder: &[String], value: &str) -> Result<Texture, String> {
    let key = key_for(folder, value).ok_or("the path must be inside the game")?;
    let lower = key.to_ascii_lowercase();
    if !IMAGE_EXTENSIONS.iter().any(|e| lower.ends_with(e)) {
        return Err("only PNG and JPEG images are loaded".into());
    }
    let bytes = pack.get(&key).ok_or("the image is not in the game")?;
    Texture::from_image(bytes).map_err(|e| e.to_string())
}

fn load_font(pack: &Pack, folder: &[String], value: &str) -> Result<Font, String> {
    let key = key_for(folder, value).ok_or("the path must be inside the game")?;
    let lower = key.to_ascii_lowercase();
    if !lower.ends_with(".ttf") && !lower.ends_with(".otf") {
        return Err("only TrueType and OpenType fonts are loaded".into());
    }
    let bytes = pack.get(&key).ok_or("the font is not in the game")?;
    Font::from_bytes(bytes.to_vec()).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use orbe_core::Variant;

    fn png() -> Vec<u8> {
        include_bytes!("../../../misc/logo/hicolor/128x128/apps/dev.danielmiguelt.Orbe.png")
            .to_vec()
    }

    fn refused(pack: &Pack) -> String {
        match Content::from_pack(pack) {
            Err(e) => e,
            Ok(_) => String::new(),
        }
    }

    fn game(scene: &str) -> Pack {
        let mut p = Pack::new();
        p.insert(
            "project.orb",
            b"orbe_project 1\nname = \"G\"\nmain_scene = \"res://levels/one.orb\"\n".to_vec(),
        )
        .unwrap();
        p.insert("levels/one.orb", scene.as_bytes().to_vec())
            .unwrap();
        p.insert("art/a.png", png()).unwrap();
        p.insert("levels/b.png", png()).unwrap();
        p
    }

    fn scene_with(textures: &[&str]) -> String {
        let mut t = SceneTree::new("World", "Node2D").unwrap();
        let root = t.root();
        for (i, v) in textures.iter().enumerate() {
            let s = t.add_child(root, &format!("S{i}"), "Sprite2D").unwrap();
            t.set_property(s, "texture", Variant::from(*v)).unwrap();
        }
        t.to_text()
    }

    #[test]
    fn the_pictures_of_a_button_are_loaded_too() {
        let scene = "orbe_scene 1\n\nnode \"B\" \"TextureButton\"\n\
                     texture_normal = \"res://art/a.png\"\ntexture_hover = \"b.png\"\n";
        let c = Content::from_pack(&game(scene)).unwrap();
        assert!(c.problems.is_empty(), "{:?}", c.problems);
        assert!(c.textures.get("res://art/a.png").is_some());
        assert!(c.textures.get("b.png").is_some());
    }

    #[test]
    fn the_theme_files_come_with_the_game_and_what_they_name() {
        let mut p = game("orbe_scene 1\n\nnode \"B\" \"Button\"\n");
        p.insert(
            "project.orb",
            b"orbe_project 1\nmain_scene = \"res://levels/one.orb\"\ntheme = \"res://art/night.theme\"\n"
                .to_vec(),
        )
        .unwrap();
        let night = "orbe_theme 1\n[Button]\nfont_sizes/font_size = 31\n\
                     styles/normal = {\"picture\": \"a.png\"}\n";
        p.insert("art/night.theme", night.into()).unwrap();
        p.insert("art/bad.theme", b"what?".to_vec()).unwrap();
        let c = Content::from_pack(&p).unwrap();
        assert_eq!(c.problems.len(), 1, "{:?}", c.problems);
        assert!(c.problems.iter().all(|e| e.starts_with("art/bad.theme: ")));
        assert!(c.textures.get("res://art/a.png").is_some());
        assert_eq!(orbe_ui::font_size(&c.tree, c.tree.root()), 31.0);
        let game = c.game();
        assert_eq!(orbe_ui::font_size(game.tree(), game.tree().root()), 31.0);
    }

    #[test]
    fn a_script_that_cannot_be_read_is_told_with_its_scene_and_node() {
        let scene = |code: &str| {
            let mut t = SceneTree::new("Main", "Node2D").unwrap();
            let hero = t.add_child(t.root(), "Hero", "Node2D").unwrap();
            t.set_property(hero, "script", Variant::from(code)).unwrap();
            t.to_text()
        };
        let good = Content::from_pack(&game(&scene("let t = 0.0"))).unwrap();
        assert!(good.script_problems().is_empty());
        let bad = Content::from_pack(&game(&scene("var t = 0.0"))).unwrap();
        let told = bad.script_problems();
        assert_eq!(told.len(), 1, "{told:?}");
        assert!(
            told[0].contains("Hero") && told[0].contains("line 1"),
            "{told:?}"
        );
    }

    #[test]
    fn a_game_is_read_with_its_images_found_from_the_root_and_from_the_scene() {
        let pack = game(&scene_with(&["res://art/a.png", "b.png", "./b.png"]));
        let c = Content::from_pack(&pack).unwrap();
        assert_eq!(c.project.name, "G");
        assert!(c.problems.is_empty(), "{:?}", c.problems);
        assert!(c.textures.get("res://art/a.png").is_some());
        assert!(c.textures.get("b.png").is_some());
        assert_eq!(c.images, 3);
    }

    #[test]
    fn a_bad_image_is_a_problem_and_the_game_still_loads() {
        let pack = game(&scene_with(&[
            "res://missing.png",
            "../../x.png",
            "res://../x.png",
            "user://x.png",
            "https://x/y.png",
            "res://art/a.jpg",
        ]));
        let c = Content::from_pack(&pack).unwrap();
        assert_eq!(c.problems.len(), 6, "{:?}", c.problems);
        assert!(c.textures.get("res://missing.png").is_none());
    }

    #[test]
    fn a_pack_without_a_project_or_first_scene_is_refused_with_a_reason() {
        assert!(refused(&Pack::new()).contains("project.orb"));
        let mut p = Pack::new();
        p.insert("project.orbe", b"orbe_project 1\n".to_vec())
            .unwrap();
        assert!(refused(&p).contains("main scene"));
        p.insert(
            "project.orbe",
            b"orbe_project 1\nmain_scene = \"res://a.orbe\"\n".to_vec(),
        )
        .unwrap();
        assert!(refused(&p).contains("not in the game"));
        p.insert("a.orbe", b"garbage".to_vec()).unwrap();
        assert!(refused(&p).contains("a.orbe"));
        p.insert("a.orbe", vec![0xFF, 0xFE]).unwrap();
        assert!(!refused(&p).is_empty());
    }

    #[test]
    fn a_sound_is_found_like_an_image_and_only_wav_is_played() {
        let mut pack = game(&scene_with(&[]));
        pack.insert("levels/hit.wav", vec![1, 2, 3]).unwrap();
        pack.insert("music.ogg", vec![1]).unwrap();
        let c = Content::from_pack(&pack).unwrap();
        assert_eq!(
            c.sound("hit.wav").unwrap(),
            ("res://levels/hit.wav".to_string(), &[1u8, 2, 3][..])
        );
        assert_eq!(
            c.sound("res://levels/hit.wav").unwrap().0,
            "res://levels/hit.wav"
        );
        assert!(c.sound("music.ogg").is_err());
        assert!(c.sound("missing.wav").is_err());
        assert!(c.sound("../../x.wav").is_err());
        assert!(c.sound("user://x.wav").is_err());
    }

    #[test]
    fn a_model_and_the_file_beside_it_are_read_from_the_pack() {
        let gltf = br#"{"asset":{"version":"2.0"},"buffers":[{"uri":"t.bin","byteLength":36}],
            "bufferViews":[{"buffer":0,"byteLength":36}],
            "accessors":[{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3"}],
            "meshes":[{"primitives":[{"attributes":{"POSITION":0}}]}]}"#;
        let mut bin = Vec::new();
        for v in [0.0f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0] {
            bin.extend(v.to_le_bytes());
        }
        let mut t = SceneTree::new("World", "Node3D").unwrap();
        let root = t.root();
        for (name, mesh) in [("A", "../art/t.gltf"), ("B", "res://art/gone.glb")] {
            let n = t.add_child(root, name, "MeshInstance3D").unwrap();
            t.set_property(n, "mesh", Variant::from(mesh)).unwrap();
        }
        let mut p = game(&t.to_text());
        p.insert("art/t.gltf", gltf.to_vec()).unwrap();
        p.insert("art/t.bin", bin).unwrap();
        let c = Content::from_pack(&p).unwrap();
        let model = c.models.get("../art/t.gltf").unwrap();
        assert_eq!(model.parts.len(), 1);
        assert_eq!(c.problems.len(), 1, "{:?}", c.problems);
        assert!(c.problems[0].starts_with("res://art/gone.glb: "));
    }

    #[test]
    fn a_model_does_the_animations_of_another_file_of_the_pack() {
        let file = |clip: &str| {
            let text = r#"{"asset":{"version":"2.0"},"scene":0,"scenes":[{"nodes":[0]}],
                "nodes":[{"name":"body","mesh":0,"children":[1]},{"name":"hand"}],
                "buffers":[{"uri":"t.bin","byteLength":68}],
                "bufferViews":[{"buffer":0,"byteLength":36},
                {"buffer":0,"byteOffset":36,"byteLength":8},
                {"buffer":0,"byteOffset":44,"byteLength":24}],
                "accessors":[{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3"},
                {"bufferView":1,"componentType":5126,"count":2,"type":"SCALAR"},
                {"bufferView":2,"componentType":5126,"count":2,"type":"VEC3"}],
                "animations":[{"name":"CLIP","samplers":[{"input":1,"output":2}],
                "channels":[{"sampler":0,"target":{"node":1,"path":"translation"}}]}],
                "meshes":[{"primitives":[{"attributes":{"POSITION":0}}]}]}"#;
            text.replace("CLIP", clip).into_bytes()
        };
        let mut bin = Vec::new();
        for v in [0.0f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 2.0] {
            bin.extend(v.to_le_bytes());
        }
        bin.extend([0; 24]);
        let mut t = SceneTree::new("World", "Node3D").unwrap();
        let n = t.add_child(t.root(), "A", "MeshInstance3D").unwrap();
        t.set_property(n, "mesh", Variant::from("res://art/a.gltf"))
            .unwrap();
        let moves = Variant::Array(vec![Variant::from("res://art/wave.gltf")]);
        t.set_property(n, "model_clips", moves).unwrap();
        let mut p = game(&t.to_text());
        p.insert("art/a.gltf", file("rest")).unwrap();
        p.insert("art/wave.gltf", file("Take 001")).unwrap();
        p.insert("art/t.bin", bin).unwrap();
        let c = Content::from_pack(&p).unwrap();
        assert!(c.problems.is_empty(), "{:?}", c.problems);
        assert_eq!(c.models.clip_lengths()["res://art/a.gltf"]["wave"], 2.0);
    }

    #[test]
    fn keys_never_leave_the_game() {
        let folder = vec!["levels".to_string()];
        assert_eq!(key_for(&folder, "b.png").as_deref(), Some("levels/b.png"));
        assert_eq!(
            key_for(&folder, "../art/a.png").as_deref(),
            Some("art/a.png")
        );
        assert_eq!(key_for(&folder, "../../a.png"), None);
        assert_eq!(key_for(&folder, "/etc/passwd"), None);
        assert_eq!(key_for(&folder, "user://a"), None);
        assert_eq!(key_for(&[], "res://x/../a.png").as_deref(), Some("a.png"));
    }

    #[test]
    fn an_exported_game_loads_from_the_pack_it_carries() {
        let dir = std::env::temp_dir().join(format!("orbe-player-e2e-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let player = dir.join("player");
        std::fs::write(&player, b"not a real player").unwrap();
        let pack = game(&scene_with(&["res://art/a.png"]));
        let out = dir.join("game");
        orbe_export::export_executable(orbe_export::Target::Linux, &player, &pack, &out).unwrap();
        let carried = orbe_export::embedded_pack(&out).unwrap().unwrap();
        let c = Content::from_pack(&carried).unwrap();
        assert_eq!((c.project.name.as_str(), c.images), ("G", 1));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn held_and_spawned_scenes_play_with_their_files() {
        let main = "orbe_scene 1\nnode \"W\" \"Node2D\"\n\
                    script = \"fn _ready() { spawn(\\\"rock.orbe\\\") }\"\n\
                    node \"E\" \"Node2D\" parent \".\"\ninstance = \"res://things/e.orbe\"\n";
        let mut pack = game(main);
        pack.insert(
            "things/e.orbe",
            b"orbe_scene 1\nnode \"E\" \"Node2D\"\nnode \"S\" \"Sprite2D\" parent \".\"\n\
              texture = \"e.png\"\n"
                .to_vec(),
        )
        .unwrap();
        pack.insert("things/e.png", png()).unwrap();
        pack.insert(
            "levels/rock.orbe",
            b"orbe_scene 1\nnode \"Rock\" \"Node2D\"\n".to_vec(),
        )
        .unwrap();
        let content = Content::from_pack(&pack).unwrap();
        assert!(content.problems.is_empty(), "{:?}", content.problems);
        assert!(content.textures.get("res://things/e.png").is_some());
        let mut running = content.game();
        running.update(0.1);
        assert!(running.failures().is_empty(), "{:?}", running.failures());
        let root = running.tree().root();
        assert!(running.tree().find(root, "E/S").is_some());
        assert!(running.tree().find(root, "Rock").is_some());
    }
}
