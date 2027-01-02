// SPDX-License-Identifier: MIT
//! The project's files, under the scene tree: browse the folder `res://` means, open a scene
//! with a double click, or put a model or an image into the scene.

use super::thumbs::Thumbs;
use super::*;
use std::rc::Rc;
use std::time::{Duration, Instant, SystemTime};

/// The most entries a folder shows; a folder with more says so.
const SHOWN: usize = 500;
/// How long a listing is trusted before the folder is read again.
const FRESH: Duration = Duration::from_secs(2);

/// What a file is, as far as the editor can use it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Kind {
    Folder,
    Scene,
    Model,
    Image,
    Sound,
    Font,
    /// A surface written as an `orbe_paint`.
    Paint,
    /// What the controls look like.
    Theme,
    Other,
}

impl Kind {
    pub(crate) fn of(path: &Path, folder: bool) -> Kind {
        if folder {
            return Kind::Folder;
        }
        let extension = path
            .extension()
            .and_then(|e| e.to_str())
            .map(str::to_ascii_lowercase);
        match extension.as_deref() {
            Some(e)
                if orbe_scene::is_scene_extension(e)
                    && !path
                        .file_name()
                        .and_then(|n| n.to_str())
                        .is_some_and(orbe_project::is_file_name) =>
            {
                Kind::Scene
            }
            Some("tscn" | "scn") => Kind::Scene,
            Some("png" | "jpg" | "jpeg" | "webp" | "svg") => Kind::Image,
            Some("wav" | "ogg" | "mp3") => Kind::Sound,
            Some("ttf" | "otf") => Kind::Font,
            Some(orbe_paint::EXTENSION) => Kind::Paint,
            Some(orbe_scene::THEME_EXTENSION) => Kind::Theme,
            _ if crate::models::is_model(path) => Kind::Model,
            _ => Kind::Other,
        }
    }

    pub(crate) fn icon(self) -> &'static str {
        match self {
            Kind::Folder => "folder",
            Kind::Scene => "layers",
            Kind::Model => "cube",
            Kind::Image => "image",
            Kind::Sound => "volume",
            Kind::Font => "text",
            Kind::Paint => "palette",
            Kind::Theme => "brush",
            Kind::Other => "file",
        }
    }
}

/// One entry of the folder on show.
#[derive(Clone, Debug)]
pub(crate) struct Entry {
    pub(crate) path: PathBuf,
    pub(crate) name: String,
    pub(crate) kind: Kind,
    /// When an image was last written, so its thumbnail follows it.
    written: Option<SystemTime>,
}

/// Most files offered to pick one from, and most folders looked in for them.
const PICTURES: usize = 300;

/// The images of the project at `root` as `res://` paths, in order of their paths.
pub(crate) fn pictures(root: &Path) -> Vec<String> {
    of_kind(root, Kind::Image)
}

/// The files of `kind` of the project at `root` as `res://` paths, in order of their paths.
fn of_kind(root: &Path, kind: Kind) -> Vec<String> {
    let mut found: Vec<String> = crate::rename::folders(root)
        .iter()
        .take(PICTURES)
        .flat_map(|folder| list(folder).0)
        .filter(|entry| entry.kind == kind)
        .filter_map(|entry| {
            let below = entry.path.strip_prefix(root).ok()?;
            let parts: Option<Vec<&str>> = below.iter().map(|part| part.to_str()).collect();
            Some(format!("res://{}", parts?.join("/")))
        })
        .take(PICTURES)
        .collect();
    found.sort();
    found
}

/// Where the panel is looking.
#[derive(Default)]
pub(crate) struct Files {
    /// The folder on show, below the project's root.
    below: PathBuf,
    pub(super) listed: Option<(PathBuf, Instant, Vec<Entry>, bool)>,
    /// The file being given another name, and what has been typed.
    renaming: Option<Naming>,
    thumbs: Thumbs,
    /// The files last offered to pick from, and when the project was looked through for them.
    offered: Option<(Kind, PathBuf, Instant, Rc<[String]>)>,
}

impl Files {
    /// The files of `kind` of the project at `root` as `res://` paths, looked for now and then.
    pub(crate) fn offer(&mut self, root: &Path, kind: Kind) -> Rc<[String]> {
        if let Some((of, at, when, found)) = &self.offered {
            if *of == kind && at == root && when.elapsed() < FRESH {
                return found.clone();
            }
        }
        let found: Rc<[String]> = of_kind(root, kind).into();
        self.offered = Some((kind, root.to_path_buf(), Instant::now(), found.clone()));
        found
    }

    /// The small picture of the image at `path`, once it is made.
    pub(crate) fn thumbnail(&mut self, ctx: &egui::Context, path: &Path) -> Option<TextureHandle> {
        let written = std::fs::metadata(path).ok()?.modified().ok()?;
        self.thumbs.get(ctx, path, written)
    }
}

/// A name being typed for a file.
struct Naming {
    path: PathBuf,
    name: String,
    /// The field has not been given the keyboard yet.
    fresh: bool,
}

/// Folders first, then by name; names starting with a dot are left out. The flag says whether
/// the folder had more than is shown.
pub(crate) fn list(folder: &Path) -> (Vec<Entry>, bool) {
    let Ok(read) = std::fs::read_dir(folder) else {
        return (Vec::new(), false);
    };
    let mut entries = Vec::new();
    let mut more = false;
    for entry in read.flatten() {
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        // Dot files and the editor's backups are not the person's files.
        if name.starts_with('.') || name.ends_with(".bak") {
            continue;
        }
        if entries.len() >= SHOWN {
            more = true;
            break;
        }
        let path = entry.path();
        let kind = Kind::of(&path, path.is_dir());
        let written = (kind == Kind::Image)
            .then(|| entry.metadata().ok()?.modified().ok())
            .flatten();
        entries.push(Entry {
            path,
            name,
            kind,
            written,
        });
    }
    entries.sort_by(|a, b| {
        (a.kind != Kind::Folder, a.name.to_lowercase())
            .cmp(&(b.kind != Kind::Folder, b.name.to_lowercase()))
    });
    (entries, more)
}

/// The most triangles a mesh can be made solid with: they are written into the scene file.
const MAX_SOLID_TRIANGLES: usize = 100_000;

impl Studio {
    /// The files island.
    pub(super) fn files(&mut self, ui: &mut Ui, look: &Look, actions: &mut Vec<Action>) {
        let p = &look.palette;
        let root = self.assets.root().map(Path::to_path_buf);
        ui.horizontal(|ui| {
            ui.label(RichText::new(tr("Files")).font(egui::FontId::new(13.5, look.strong.clone())));
            if !self.files.below.as_os_str().is_empty() {
                ui.label(
                    RichText::new(self.files.below.display().to_string())
                        .size(12.0)
                        .color(color(p.text_tertiary)),
                );
            }
        });
        ui.add_space(4.0);
        let Some(root) = root else {
            ui.label(
                RichText::new(tr("Save the scene to see its project's files"))
                    .color(color(p.text_tertiary)),
            );
            return;
        };
        let mut folder = root.join(&self.files.below);
        if !folder.is_dir() {
            self.files.below = PathBuf::new();
            folder = root;
        }
        let stale = self
            .files
            .listed
            .as_ref()
            .is_none_or(|(of, at, ..)| *of != folder || at.elapsed() > FRESH);
        if stale {
            let (entries, more) = list(&folder);
            self.files.listed = Some((folder.clone(), Instant::now(), entries, more));
        }
        let Some((_, _, entries, more)) = &self.files.listed else {
            return;
        };
        let mut into = None;
        let mut renaming = self.files.renaming.take();
        // Without a project file every folder is its own project, and moving would break paths.
        let project = self
            .assets
            .root()
            .filter(|r| r.join(orbe_project::FILE_NAME).is_file())
            .map(Path::to_path_buf);
        egui::ScrollArea::vertical()
            .id_salt("files")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if !self.files.below.as_os_str().is_empty() {
                    let back = file_row(ui, look, "chevron-left", &tr("Back"), true, None);
                    if back.clicked() {
                        into = self.files.below.parent().map(Path::to_path_buf);
                    }
                    // A file let go on Back goes up a folder.
                    if let (Some(project), Some(up)) = (&project, folder.parent()) {
                        let held = back.dnd_hover_payload::<PathBuf>();
                        if held.is_some_and(|f| movable(&f, up, project)) {
                            outline(ui, look, back.rect);
                            if let Some(file) = back.dnd_release_payload::<PathBuf>() {
                                actions.push(Action::MoveFile((*file).clone(), up.to_path_buf()));
                            }
                        }
                    }
                }
                for entry in entries {
                    if let Some(naming) = renaming.as_mut().filter(|n| n.path == entry.path) {
                        let field = ui.add(
                            egui::TextEdit::singleline(&mut naming.name)
                                .align(egui::Align2::LEFT_CENTER)
                                .desired_width(ui.available_width()),
                        );
                        if std::mem::take(&mut naming.fresh) {
                            field.request_focus();
                        } else if field.lost_focus() {
                            if ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                                actions.push(Action::RenameFile(
                                    naming.path.clone(),
                                    naming.name.clone(),
                                ));
                            }
                            renaming = None;
                        }
                        continue;
                    }
                    let usable = entry.kind != Kind::Other;
                    // Only rows that show ask for their picture.
                    let thumb = entry
                        .written
                        .filter(|_| {
                            let next = ui.available_rect_before_wrap().top();
                            next < ui.clip_rect().bottom()
                                && next + layout::NAV_ROW > ui.clip_rect().top()
                        })
                        .and_then(|when| self.files.thumbs.get(ui.ctx(), &entry.path, when));
                    let row = file_row(ui, look, entry.kind.icon(), &entry.name, usable, thumb);
                    // A file is dragged to the scene tree to add it, or onto a folder to move it.
                    row.dnd_set_drag_payload(entry.path.clone());
                    if let Some(project) = &project {
                        if entry.kind == Kind::Folder {
                            let held = row.dnd_hover_payload::<PathBuf>();
                            if held.is_some_and(|f| movable(&f, &entry.path, project)) {
                                outline(ui, look, row.rect);
                                if let Some(file) = row.dnd_release_payload::<PathBuf>() {
                                    actions.push(Action::MoveFile(
                                        (*file).clone(),
                                        entry.path.clone(),
                                    ));
                                }
                            }
                        }
                    }
                    let row = match entry.kind {
                        Kind::Scene => row.on_hover_text(tr("Double-click to open")),
                        Kind::Model | Kind::Image | Kind::Sound => {
                            row.on_hover_text(tr("Double-click to add to the scene"))
                        }
                        Kind::Paint | Kind::Theme => row.on_hover_text(tr("Double-click to open")),
                        Kind::Folder | Kind::Font | Kind::Other => row,
                    };
                    row.context_menu(|ui| {
                        if entry.kind == Kind::Scene
                            && ui.button(tr("Put it in the open scene")).clicked()
                        {
                            actions.push(Action::AddScene(entry.path.clone()));
                            ui.close();
                        }
                        if entry.kind == Kind::Scene
                            && ui.button(tr("New scene based on this one")).clicked()
                        {
                            actions.push(Action::DeriveScene(entry.path.clone()));
                            ui.close();
                        }
                        if let Some(project) = &project {
                            ui.menu_button(tr("Move to"), |ui| {
                                for folder in crate::rename::folders(project) {
                                    // Not where it already is, nor inside itself.
                                    if entry.path.parent() == Some(&folder)
                                        || folder.starts_with(&entry.path)
                                    {
                                        continue;
                                    }
                                    let name = folder.strip_prefix(project).map_or_else(
                                        |_| folder.display().to_string(),
                                        |below| format!("res://{}", below.display()),
                                    );
                                    if ui.button(name).clicked() {
                                        actions.push(Action::MoveFile(entry.path.clone(), folder));
                                        ui.close();
                                    }
                                }
                            });
                        }
                        if ui.button(tr("Rename")).clicked() {
                            renaming = Some(Naming {
                                path: entry.path.clone(),
                                name: entry.name.clone(),
                                fresh: true,
                            });
                            ui.close();
                        }
                    });
                    match entry.kind {
                        Kind::Folder if row.clicked() => {
                            into = Some(self.files.below.join(&entry.name));
                        }
                        Kind::Scene if row.double_clicked() => {
                            actions.push(Action::OpenFile(entry.path.clone()));
                        }
                        Kind::Paint if row.double_clicked() => {
                            actions.push(Action::OpenPaint(entry.path.clone()));
                        }
                        Kind::Theme if row.double_clicked() => {
                            actions.push(Action::OpenTheme(entry.path.clone()));
                        }
                        Kind::Model if row.double_clicked() => {
                            actions.push(Action::AddModel(entry.path.clone()));
                        }
                        Kind::Image if row.double_clicked() => {
                            actions.push(Action::AddImage(entry.path.clone()));
                        }
                        Kind::Sound if row.double_clicked() => {
                            actions.push(Action::AddSound(entry.path.clone()));
                        }
                        _ => {}
                    }
                }
                if let Some(file) = egui::DragAndDrop::payload::<PathBuf>(ui.ctx()) {
                    carried(ui.ctx(), look, &file);
                }
                if *more {
                    ui.label(
                        RichText::new(tr("This folder has more files than are shown"))
                            .color(color(p.text_tertiary)),
                    );
                }
            });
        self.files.renaming = renaming;
        if let Some(below) = into {
            self.files.below = below;
        }
    }

    /// Renames a project file and reads the open scene again if it now says something else. A
    /// scene with unsaved changes would overwrite what the rename wrote, so it is saved first.
    pub(super) fn rename_file(&mut self, file: &Path, name: &str) {
        self.relocate_file(file, "Renamed; {} scenes updated", |root| {
            crate::rename::rename(root, file, name)
        });
    }

    /// Moves a project file into another folder of the project.
    pub(super) fn move_file(&mut self, file: &Path, folder: &Path) {
        self.relocate_file(file, "Moved; {} scenes updated", |root| {
            crate::rename::move_into(root, file, folder)
        });
    }

    fn relocate_file(
        &mut self,
        file: &Path,
        said: &'static str,
        put: impl FnOnce(&Path) -> Result<crate::rename::Renamed, String>,
    ) {
        if self.editor.is_modified() {
            self.status = Some((tr("Save the scene before renaming or moving files"), true));
            return;
        }
        let Some(root) = self.assets.root().map(Path::to_path_buf) else {
            return;
        };
        let open = PathBuf::from(&self.opened);
        let done = put(&root);
        self.files.listed = None;
        match done {
            Ok(done) => {
                self.move_marks(file, &done.to);
                if let Some(paint) = &mut self.paint.open {
                    paint.moved(file, &done.to);
                }
                self.themes.hurry();
                self.theme_moved(file, &done.to);
                let now = open
                    .strip_prefix(file)
                    .map(|rest| {
                        if rest.as_os_str().is_empty() {
                            done.to.clone()
                        } else {
                            done.to.join(rest)
                        }
                    })
                    .unwrap_or(open);
                if now.is_file() {
                    self.open_file(&now);
                }
                self.status = Some((tr_with(said, &done.updated.to_string()), false));
            }
            Err(e) => self.status = Some((e, true)),
        }
    }

    /// Adds a sprite that shows the picture in `file`.
    pub(super) fn add_image(&mut self, file: &Path) {
        self.add_with(file, "Sprite2D", "texture");
    }

    /// Adds a player of the sound in `file`.
    pub(super) fn add_sound(&mut self, file: &Path) {
        self.add_with(file, "AudioStreamPlayer", "stream");
    }

    /// Adds a node of `kind`, named after `file`, whose property `key` names the file.
    pub(super) fn add_with(&mut self, file: &Path, kind: &'static str, key: &str) {
        let value = match self.assets.root() {
            Some(root) => crate::models::bring(root, file),
            None => Err(tr("Save the scene to see its project's files")),
        };
        let parent = self
            .editor
            .selection()
            .unwrap_or_else(|| self.editor.tree().root());
        let base = file.file_stem().and_then(|s| s.to_str()).unwrap_or(kind);
        let added = value.and_then(|value| {
            let node = self
                .editor
                .add_named(parent, kind, base)
                .map_err(|e| e.to_string())?;
            self.editor
                .begin_with(node, key, Variant::Str(value.clone()))
                .map_err(|e| e.to_string())?;
            Ok(value)
        });
        self.status = Some(match added {
            Ok(value) => (tr_with("Added {}", &value), false),
            Err(e) => (e, true),
        });
    }

    /// Gives the mesh a still body of its own shape, as a child, so what moves in the game stands
    /// on it and bumps into it.
    pub(super) fn make_solid(&mut self, mesh: Handle<Node>) {
        let triangles =
            orbe_render3d::node_triangles(self.editor.tree(), mesh, self.assets.models());
        let problem = if triangles.is_empty() {
            Some(tr("This mesh has nothing to make solid"))
        } else if triangles.len() > MAX_SOLID_TRIANGLES {
            Some(tr("This mesh is too detailed to make solid"))
        } else {
            None
        };
        if let Some(problem) = problem {
            self.status = Some((problem, true));
            return;
        }
        let faces = Variant::Array(triangles.into_iter().flatten().map(Variant::Vec3).collect());
        let added = self
            .editor
            .add_named(mesh, "StaticBody3D", "Solid")
            .and_then(|body| {
                self.editor
                    .begin_with(body, "shape", Variant::Str("concave".into()))?;
                self.editor.begin_with(body, "faces", faces)
            });
        if let Err(e) = added {
            self.status = Some((e.to_string(), true));
        }
    }

    /// Puts four wheels on the vehicle `body`, and leaves it picked.
    pub(super) fn add_wheels(&mut self, body: Handle<Node>) {
        let added = crate::vehicle::wheels(self.editor.tree(), body)
            .map_err(Into::into)
            .and_then(|set| self.editor.add_branches(body, &set));
        self.editor.select(Some(body));
        if let Err(e) = added {
            self.status = Some((e.to_string(), true));
        }
    }

    /// Adds what stands the feet of the model `h` on the ground.
    pub(super) fn stand_up(&mut self, h: Handle<Node>) {
        let file = match self.editor.tree().property(h, "mesh") {
            Some(Variant::Str(file)) => file.as_str(),
            _ => "",
        };
        let model = self.assets.models().get(file);
        let feet = model.map_or_else(Vec::new, |m| m.rig.feet());
        let added = crate::reach::feet(&feet)
            .map_err(Into::into)
            .and_then(|set| self.editor.add_branches(h, &set));
        self.editor.select(Some(h));
        if let Err(e) = added {
            self.status = Some((e.to_string(), true));
        }
    }

    /// Makes a scene that takes after `base` and opens it, unless that would lose unsaved work.
    pub(super) fn derive_scene(&mut self, base: &Path) {
        if self.editor.is_modified() {
            self.status = Some((tr("Save the scene before opening another one"), true));
            return;
        }
        match crate::instances::derive(base) {
            Ok(file) => self.open_file(&file),
            Err(e) => self.status = Some((e, true)),
        }
    }

    /// The file dragged over a tree row that would be added under it, and where it was let go.
    pub(crate) fn file_over_row(
        &self,
        ui: &Ui,
        look: &Look,
        row: &egui::Response,
        own: bool,
    ) -> Option<PathBuf> {
        if !own || self.play.is_some() {
            return None;
        }
        let file = row.dnd_hover_payload::<PathBuf>()?;
        if !matches!(
            Kind::of(&file, file.is_dir()),
            Kind::Scene | Kind::Model | Kind::Image | Kind::Sound | Kind::Paint
        ) {
            return None;
        }
        outline(ui, look, row.rect);
        row.dnd_release_payload::<PathBuf>()
            .map(|file| (*file).clone())
    }

    /// Opens a scene picked among the project's files, unless that would lose unsaved work.
    pub(super) fn open_file(&mut self, file: &Path) {
        if self.editor.is_modified() {
            self.status = Some((tr("Save the scene before opening another one"), true));
            return;
        }
        self.path_text = file.to_string_lossy().into_owned();
        self.apply(Action::Open);
    }
}

/// Whether `file` can be moved into `folder`: not where it already is, nor inside itself.
fn movable(file: &Path, folder: &Path, project: &Path) -> bool {
    file.starts_with(project) && file.parent() != Some(folder) && !folder.starts_with(file)
}

/// Marks the row a dragged thing would go into.
pub(crate) fn outline(ui: &Ui, look: &Look, rect: Rect) {
    ui.painter().rect_stroke(
        rect.shrink(1.0),
        egui::CornerRadius::same(layout::CONTROL_RADIUS),
        egui::Stroke::new(2.0, color(look.palette.accent_default)),
        egui::StrokeKind::Inside,
    );
}

/// The name of the file being dragged, beside the pointer.
fn carried(ctx: &egui::Context, look: &Look, file: &Path) {
    let Some(at) = ctx.input(|i| i.pointer.interact_pos()) else {
        return;
    };
    let name = file.file_name().map(|n| n.to_string_lossy().into_owned());
    let layer = egui::LayerId::new(egui::Order::Tooltip, egui::Id::unique("carried file"));
    let painter = ctx.layer_painter(layer);
    let galley = painter.layout_no_wrap(
        name.unwrap_or_default(),
        egui::FontId::new(13.0, look.medium.clone()),
        color(look.palette.text_primary),
    );
    let back = Rect::from_min_size(
        at + egui::vec2(12.0, 6.0),
        galley.size() + egui::vec2(16.0, 8.0),
    );
    painter.rect_filled(
        back,
        egui::CornerRadius::same(layout::CONTROL_RADIUS),
        color(look.palette.control_bg_hover),
    );
    painter.galley(
        back.min + egui::vec2(8.0, 4.0),
        galley,
        color(look.palette.text_primary),
    );
}

/// One file: its icon, then its name, filled softly under the pointer.
pub(crate) fn file_row(
    ui: &mut Ui,
    look: &Look,
    icon: &str,
    name: &str,
    usable: bool,
    thumb: Option<TextureHandle>,
) -> egui::Response {
    let p = &look.palette;
    let (rect, response) = ui.allocate_exact_size(
        egui::vec2(ui.available_width(), layout::NAV_ROW),
        egui::Sense::click_and_drag(),
    );
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, usable, name));
    if usable && response.hovered() {
        ui.painter().rect_filled(
            rect,
            egui::CornerRadius::same(layout::CONTROL_RADIUS),
            color(p.control_bg_hover),
        );
    }
    let ink = if usable {
        color(p.text_primary)
    } else {
        color(p.text_tertiary)
    };
    let icon_rect = Rect::from_min_size(
        pos2(rect.left() + 10.0, rect.center().y - glyph::SIZE / 2.0),
        egui::vec2(glyph::SIZE, glyph::SIZE),
    );
    match thumb {
        // The picture itself, a little larger than an icon, in the same place.
        Some(picture) => {
            let size = picture.size_vec2();
            let side = icon_rect.width() + 4.0;
            let size = size * (side / size.x.max(size.y).max(1.0));
            // On a grey of its own, so a white picture is seen on a white panel.
            ui.painter().rect_filled(
                Rect::from_center_size(icon_rect.center(), egui::Vec2::splat(side)),
                egui::CornerRadius::same(5),
                egui::Color32::from_gray(128).gamma_multiply(0.45),
            );
            ui.painter().image(
                picture.id(),
                Rect::from_center_size(icon_rect.center(), size),
                Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                egui::Color32::WHITE,
            );
        }
        None => glyph::paint(ui, icon_rect, icon, color(p.text_secondary)),
    }
    let left = icon_rect.right() + 8.0;
    let mut job = egui::text::LayoutJob::simple_singleline(
        name.to_owned(),
        egui::FontId::new(13.0, look.medium.clone()),
        ink,
    );
    job.wrap = egui::text::TextWrapping::truncate_at_width((rect.right() - 8.0 - left).max(0.0));
    let galley = ui.painter().layout_job(job);
    ui.painter().galley(
        pos2(left, rect.center().y - galley.size().y / 2.0),
        galley,
        ink,
    );
    response
}
