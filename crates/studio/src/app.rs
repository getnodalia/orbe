// SPDX-License-Identifier: MIT
//! The editor window: a top bar, the scene tree, the game view and the inspector.

use crate::assets::{self, Assets};
use crate::assistant::NARROW;
use crate::bends::Change;
use crate::chrome;
use crate::flock::{self, Flock};
use crate::gizmo::{self, Drag, Kind};
use crate::gizmo3d::{self, Axis, Held as Held3, Tool};
use crate::glyph;
use crate::grips::{self, Grip};
use crate::grips3d;
use crate::guides3d;
use crate::i18n::{tr, tr_with};
use crate::inspector;
use crate::picker::{self, Browse, Launcher};
use crate::pickers;
use crate::play::{self, Play};
use crate::settings::Settings;
use crate::solid;
use crate::together;
use crate::view3d::{self, Orbit};
use crate::viewport::{Scene, View, Viewport};
use crate::{reach, vehicle};
use egui::{
    pos2, Align, Context, Frame, Key, Layout, Margin, Modifiers, Rect, RichText, TextEdit,
    TextureHandle, Ui, UiBuilder,
};
use nodalia_theme::creator::{self as cr, layout, Look};
use nodalia_theme::for_egui::{self, color, Appearance};
use nodalia_theme::{icons, Accent, Mode};
use orbe_core::{Handle, Variant};
use orbe_editor::Editor;
use orbe_export::Target;
use orbe_math::{Color, Vec2};
use orbe_project::Project;
use orbe_render3d::When;
use orbe_runtime::{SoundChange, States};
use orbe_scene::{Node, SceneTree};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::mpsc::Receiver;
use std::time::Instant;

mod boxing;
mod compass;
pub(crate) mod debug;
pub(crate) mod files;
pub(crate) mod ground;
mod groups;
mod home;
mod marks;
mod menus;
pub(crate) mod mixer;
mod mixpad;
mod motion;
pub(crate) mod outline;
mod output;
pub(crate) mod paint;
pub(crate) mod pieces;
pub(crate) mod placing;
mod profiler;
pub(crate) mod script;
mod sight;
mod signals;
pub(crate) mod snap;
mod space;
pub(crate) mod states;
pub(crate) mod themes;
mod thumbs;
mod tile_rules;
pub(crate) mod tiles;
pub(crate) mod timeline;

/// What the View menu does to the panels around the view.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dock {
    /// Show or hide the scene tree and the files.
    Scene,
    /// Show or hide the inspector.
    Inspector,
    /// Trade the sides of the two.
    Swap,
    /// Hide both, or bring both back.
    OnlyView,
    /// Show or hide the speed of the running game.
    Performance,
    /// Open or close the sound buses.
    Mixer,
}

/// Something the person asked for, collected while drawing and applied afterwards.
#[derive(Debug, PartialEq)]
pub enum Action {
    Select(Handle<Node>),
    /// Pick a node besides those picked, or let it go.
    Toggle(Handle<Node>),
    /// Pick these nodes, and no others.
    SelectMany(Vec<Handle<Node>>),
    /// Pick every node between the selected one and this one in the tree.
    SelectRange(Handle<Node>),
    Deselect,
    /// Move the selected node by a distance in the world.
    MoveBy(Vec2),
    Add(&'static str),
    /// Give a mesh a still body of its own shape, which things stand on and bump into.
    MakeSolid(Handle<Node>),
    /// Four wheels for a vehicle.
    AddWheels(Handle<Node>),
    /// Stands the feet of a model on the ground.
    StandUp(Handle<Node>),
    Delete,
    Duplicate,
    Undo,
    Redo,
    Open,
    /// Start dragging a rotate or scale handle with the pointer at this world point.
    GizmoBegin(Kind, Vec2),
    /// The same for all the picked nodes, about `middle`.
    FlockBegin {
        kind: Kind,
        middle: Vec2,
        pointer: Vec2,
    },
    /// The pointer of a handle or grip drag is now at this world point.
    GizmoTo(Vec2),
    /// Start dragging a grip of the selection's shape with the pointer at this world point.
    GripBegin(Grip, Vec2),
    /// Bends or straightens the picked path.
    Bend(crate::bends::Change),
    /// Take a point out of the selection's polygon or line.
    RemovePoint(usize),
    /// A drag, of a handle or of the node itself, is over.
    EndDrag,
    /// Start dragging an arrow of the selection in space, with the pointer's ray at this.
    ArrowBegin(Axis, orbe_render3d::Ray),
    /// Start dragging a grip of the shape of this node, with the pointer's ray at this.
    Grip3Begin(Handle<Node>, grips3d::Place, orbe_render3d::Ray),
    /// Choose what dragging a handle in space does.
    Tool3(Tool),
    /// The pointer's ray of an arrow drag is now this.
    ArrowTo(orbe_render3d::Ray),
    /// Run a copy of the scene as a game.
    Play,
    /// Stop the game.
    Stop,
    Save,
    /// Save, asking where first when the scene has no file yet.
    SaveOrAsk,
    /// Write the project settings being edited to the project's project file.
    SaveProject,
    /// Ask for a file with the system's dialog, then open or save there.
    Browse(Browse),
    /// Show the systems the game can be exported for, once it can be.
    ExportGame,
    /// Export the game for a system: checks it can be, then asks where to write it.
    ExportFor(Target),
    /// Write the game exported for a system to this file.
    ExportTo(Target, PathBuf),
    Rename(String),
    SetProperty(String, String),
    /// Write the script of a node.
    SetScript(Handle<Node>, String),
    /// Moves among the lines that ran where the game is held.
    Debug(debug::Go),
    /// Connect a signal of a node, with the listener's script if it had to gain the function.
    Connect(
        Handle<Node>,
        orbe_scene::Connection,
        Option<(Handle<Node>, String)>,
    ),
    /// Take away one of a node's connections.
    Disconnect(Handle<Node>, usize),
    /// Show the selected node's script in place of the game view, or the view again.
    ShowScript(bool),
    /// Set a property of the selected node to a value the inspector built.
    SetValue(String, Variant),
    RemoveProperty(String),
    /// Choose whether a drag in the view paints tiles or moves the layer.
    TileTool(tiles::TileTool),
    /// Paint a grid, or change what it is painted with.
    Grid(pieces::Act),
    /// Shape a terrain.
    Ground(ground::Act),
    /// Pick the tile of the sheet to paint.
    Brush(u16, u16),
    /// Paint, or erase, the cells on the line from one to another.
    Paint {
        from: (i32, i32),
        to: (i32, i32),
        erase: bool,
    },
    /// Copy the selected node, or take it out of the scene as well.
    CopyNode,
    CutNode,
    /// Paste inside the selected node: the given text, or the node last copied.
    PasteNode(Option<String>),
    /// Give the selected node's name the keyboard.
    RenameNode,
    /// Move a node to where it was dropped in the scene tree.
    Drop {
        node: Handle<Node>,
        onto: Handle<Node>,
        drop: outline::Drop,
    },
    /// Changes what tiles of the selected layer's sheet do.
    TileRules(tile_rules::Changes),
    /// Paint or erase the box between two cells of the selected tile layer.
    PaintBox {
        from: (i32, i32),
        to: (i32, i32),
        erase: bool,
    },
    /// Paint or erase the patch under a cell of the selected tile layer.
    Fill {
        at: (i32, i32),
        erase: bool,
    },
    ShowDialog(Option<Dialog>),
    /// Write one of the examples as a new paint and lay it on what is picked.
    NewPaint(usize),
    /// Open the paint a property names, or the one in a file, under the view.
    EditPaint(String),
    OpenPaint(PathBuf),
    ClosePaint,
    /// Write one of the ready-made themes as a new file and give it to the control that is picked.
    NewTheme(&'static str),
    /// Open the theme a property names, or the one in a file, under the view.
    EditTheme(String),
    OpenTheme(PathBuf),
    CloseTheme,
    /// Undo what was done to the open theme, or do it again.
    TurnTheme(bool),
    /// Give a theme to the whole game; an empty path is none.
    WearTheme(String),
    /// Show, hide or move the panels around the view.
    Dock(Dock),
    /// Put the model file in the scene as a new mesh.
    AddModel(PathBuf),
    /// Put another scene inside this one.
    AddScene(PathBuf),
    /// Give the terrain the heights of a picture.
    Heights(PathBuf),
    /// Add a scene, model or picture of the Files panel under a node.
    DropFile(PathBuf, Handle<Node>),
    /// Put a file of the Files panel in the scene where it was let go on the view.
    PlaceFile(PathBuf, placing::Spot),
    /// Make a scene that takes after this one, and open it.
    DeriveScene(PathBuf),
    /// Put the picture file in the scene as a new sprite.
    AddImage(PathBuf),
    /// Put a player of the sound file in the scene.
    AddSound(PathBuf),
    /// Hear the sound that a property names, from its start.
    Listen(String),
    /// Open a scene picked among the project's files.
    /// Give a file of the project another name.
    RenameFile(PathBuf, String),
    MoveFile(PathBuf, PathBuf),
    OpenFile(PathBuf),
    /// Write the animations of a player; true while a key is being dragged, so that the whole
    /// drag is one undo step.
    SetAnimations(Handle<Node>, Variant, bool),
    /// Choose which animation a player starts with the game; empty for none.
    SetAutoplay(Handle<Node>, String),
    /// Show the timeline of a player.
    ShowTimeline(Handle<Node>),
    /// Show the animation states of a model.
    ShowStates(Handle<Node>),
    /// Write the animation states of a model; true while something is being dragged.
    SetStates(Handle<Node>, States, bool),
    /// Selects a node a held scene brings, giving it a place in this one.
    Override(Handle<Node>),
    SetTheme(egui::ThemePreference),
    SetInterfaceScale(u16),
    SetNdlControls(bool),
    SetLoadingBanner(bool),
    SetBannerStay(u64),
}

impl Action {
    /// Whether the action changes the scene being edited.
    fn edits(&self) -> bool {
        matches!(
            self,
            Action::Select(_)
                | Action::SelectMany(_)
                | Action::Toggle(_)
                | Action::SelectRange(_)
                | Action::Deselect
                | Action::MoveBy(_)
                | Action::GizmoBegin(..)
                | Action::FlockBegin { .. }
                | Action::GizmoTo(_)
                | Action::GripBegin(..)
                | Action::Bend(_)
                | Action::RemovePoint(_)
                | Action::EndDrag
                | Action::ArrowBegin(..)
                | Action::Grip3Begin(..)
                | Action::ArrowTo(_)
                | Action::Add(_)
                | Action::MakeSolid(_)
                | Action::AddWheels(_)
                | Action::StandUp(_)
                | Action::Override(_)
                | Action::AddModel(_)
                | Action::AddScene(_)
                | Action::AddImage(_)
                | Action::AddSound(_)
                | Action::DropFile(..)
                | Action::PlaceFile(..)
                | Action::OpenFile(_)
                | Action::NewPaint(_)
                | Action::NewTheme(_)
                | Action::RenameFile(..)
                | Action::MoveFile(..)
                | Action::Delete
                | Action::Drop { .. }
                | Action::Duplicate
                | Action::CutNode
                | Action::PasteNode(_)
                | Action::Undo
                | Action::Redo
                | Action::Rename(_)
                | Action::SetProperty(..)
                | Action::SetScript(..)
                | Action::Connect(..)
                | Action::Disconnect(..)
                | Action::SetAnimations(..)
                | Action::SetStates(..)
                | Action::SetAutoplay(..)
                | Action::SetValue(..)
                | Action::RemoveProperty(_)
                | Action::Paint { .. }
                | Action::TileRules(_)
                | Action::PaintBox { .. }
                | Action::Fill { .. }
        )
    }
}

/// A window the hamburger menu opens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dialog {
    About,
    Preferences,
    Shortcuts,
    Project,
    Export,
}

/// The editor.
pub struct Studio {
    pub(crate) at_home: bool,
    history: crate::history::History,
    pub(crate) preference_state: nodalia_theme::engineering::preferences::State,
    pub(crate) editor: Editor,
    pub(crate) path_text: String,
    /// The file the scene in the editor came from or was last saved to.
    opened: String,
    /// The open scene with the scenes its nodes hold filled in.
    preview: crate::instances::Preview,
    /// The scene's particles, moving while it is edited.
    pub(crate) live: crate::live::Live,
    /// The animation states under the view.
    pub(crate) states: states::Panel,
    status: Option<(String, bool)>,
    /// The message last drawn and when it first appeared, so a success can fade.
    status_seen: Option<(String, f64)>,
    viewport: Viewport,
    /// The images the scene names.
    pub(crate) assets: Assets,
    /// The editor's camera in a 3D scene.
    pub(crate) orbit: Orbit,
    /// Whether the camera has been pointed at the 3D scene being shown.
    space_framed: bool,
    /// Where the 2D view looks.
    pub(crate) sight: sight::Sight,
    /// Whether the menus of a scene in space are laid out in the view, instead of its space, and
    /// the node that was picked when that was last decided.
    menus: bool,
    menus_for: Option<Handle<Node>>,
    /// What was let go on the floor of the view and has yet to stand on it.
    landing: Option<placing::Landing>,
    /// The 3D scene as of an editor revision, for picking and outlining.
    space_scene: Option<((u64, u64), orbe_render3d::Scene3d, Vec<guides3d::Guide>)>,
    /// The game's settings: those of the project file above the open scene, or the defaults.
    pub(crate) project: Project,
    /// The project settings window's fields.
    pub(crate) draft: crate::project_page::Draft,
    name_buf: String,
    /// The node last copied, as text, and the text still to be put on the system's clipboard.
    clipboard: Option<String>,
    to_system: Option<String>,
    /// Whether the name in the inspector should take the keyboard.
    renaming_node: bool,
    /// What is typed in the Add node search box.
    add_query: String,
    name_for: Option<Handle<Node>>,
    /// The lines the game stops at, kept between sessions.
    pub(crate) marks: marks::Marks,
    /// The connection being made in the inspector.
    wiring: Option<signals::Wiring>,
    /// The group name being typed in the inspector.
    group_draft: String,
    /// The animation being edited under the view.
    pub(crate) timeline: timeline::Timeline,
    editing: Option<(String, String)>,
    new_key: String,
    new_value: String,
    pub(crate) dialog: Option<Dialog>,
    /// Whether Orbe draws the window's frame and controls itself (Linux only).
    pub(crate) ndl_controls: bool,
    interface_scale: u16,
    /// Whether the next start shows the loading banner.
    pub(crate) loading_banner: bool,
    /// How many seconds the banner stays at least.
    pub(crate) banner_stay: u64,
    scene_dock: bool,
    inspector_dock: bool,
    docks_swapped: bool,
    /// Whether the speed of the running game is shown.
    performance: bool,
    /// Seconds a frame and a game step take, smoothed.
    pace: (f64, f64),
    /// What the last frames and scripts cost, for the performance card.
    profiler: profiler::Profiler,
    /// Where the files panel is looking.
    pub(crate) files: files::Files,
    pub(crate) assistant_rt: crate::assistant::Runtime,
    /// Whether Ctrl is held, so that dragging in the view keeps to round numbers.
    pub(crate) snapping: bool,
    /// Where a node dragged in the view would be without rounding.
    free: Vec<(Handle<Node>, Vec2)>,
    /// Where in the view a box being dragged to pick nodes began.
    boxing: Option<egui::Pos2>,
    /// Whether the output panel shows the game's lines.
    output_open: bool,
    /// What the last game printed, kept after it stops.
    last_log: Vec<String>,
    /// What stopped scripts the last time the game ran.
    pub(crate) run_errors: Vec<script::RunError>,
    ctx: Context,
    settings_path: Option<PathBuf>,
    launcher: Launcher,
    pub(crate) waiting: Option<(Browse, Receiver<Option<PathBuf>>)>,
    /// An export in progress, and where its answer will arrive.
    pub(crate) exporting: Option<crate::export::Exporting>,
    /// How the last export ended, for its window to say.
    pub(crate) export_note: Option<crate::export_page::Note>,
    /// The game running in the game view, if any.
    pub(crate) play: Option<Play>,
    /// Where the running game is held, and what is watched there.
    pub(crate) debugger: debug::Debugger,
    /// The sound output of the running game, opened when it first asks for a sound.
    pub(crate) speaker: Option<orbe_speaker::Speaker>,
    /// The sound buses, when they are open.
    pub(crate) mixer: mixer::Mixer,
    /// The paint being written under the view.
    pub(crate) paint: paint::Desk,
    /// The theme being made under the view.
    pub(crate) looks: themes::Desk,
    /// The theme files of the project.
    pub(crate) themes: crate::themes::Store,
    /// Buses set while there is no sound output yet.
    buses: Vec<orbe_speaker::Bus>,
    /// Where the game view was last drawn, to tell whether the pointer is over it.
    pub(crate) view_rect: Option<Rect>,
    /// How the scene is shown there.
    pub(crate) shown: Option<orbe_render::Shown>,
    /// The pointer over the game being tried.
    mouse: orbe_screen::Mouse,
    /// Whether Escape took the pointer back from the game that holds it.
    pointer_back: bool,
    /// The tile paint tool.
    pub(crate) tiles: tiles::TilePaint,
    pub(crate) pieces: pieces::PiecePaint,
    pub(crate) ground: ground::Ground,
    /// The script of the selected node, when it is open in the middle.
    pub(crate) script: script::ScriptEditor,
    /// The rotate or scale handle being dragged.
    gizmo: Option<Drag>,
    /// Several nodes being turned or stretched together.
    flock: Option<Flock>,
    /// The drag of a grip of its shape.
    grip: Option<grips::Drag>,
    /// An arrow of the selection being dragged in space.
    gizmo3: Option<gizmo3d::Held>,
    /// What dragging a handle of the selection in space does.
    tool3: Tool,
    /// The menus exported to the desktop's top bar (Linux, when it has one to show them).
    #[cfg(target_os = "linux")]
    global_menu: Option<crate::linux_menu::GlobalMenu>,
}

/// Height of the top bar.
pub(crate) const BAR_HEIGHT: f32 = 48.0;

/// Height of the menu bar, when the window draws its own menus.
const MENU_BAR_HEIGHT: f32 = 30.0;

fn mode_of(ctx: &Context) -> Mode {
    if ctx.theme() == egui::Theme::Dark {
        Mode::Dark
    } else {
        Mode::Light
    }
}

/// The interface's fonts: Nodalia Arco (Arco Mono for code), with egui's own behind them for the
/// signs they lack.
pub fn fonts() -> egui::FontDefinitions {
    let mut fonts = nodalia_theme::engineering::font_definitions();
    nodalia_arco::install!(egui, fonts, UI);
    fonts
}

impl Studio {
    /// A new, empty scene.
    pub fn new(ctx: &Context) -> Result<Studio, orbe_editor::EditError> {
        ctx.set_fonts(fonts());
        for_egui::apply_system(
            ctx,
            &Appearance {
                accent: Accent::Orbe,
                ..Appearance::default()
            },
        );
        let assets = Assets::new(ctx);
        let mut editor = Editor::new()?;
        editor.set_letters(assets.textures().letters());
        Ok(Studio {
            at_home: false,
            history: crate::history::History::default(),
            preference_state: Default::default(),
            editor,
            path_text: String::new(),
            opened: String::new(),
            preview: Default::default(),
            live: Default::default(),
            states: Default::default(),
            status: None,
            status_seen: None,
            viewport: Viewport::default(),
            assets,
            project: Project::default(),
            draft: crate::project_page::Draft::default(),
            orbit: Orbit::default(),
            space_framed: false,
            sight: Default::default(),
            menus: false,
            menus_for: None,
            landing: None,
            space_scene: None,
            name_buf: String::new(),
            clipboard: None,
            to_system: None,
            renaming_node: false,
            add_query: String::new(),
            name_for: None,
            marks: marks::Marks::default(),
            wiring: None,
            group_draft: String::new(),
            timeline: Default::default(),
            editing: None,
            new_key: String::new(),
            new_value: String::new(),
            dialog: None,
            ndl_controls: chrome::NDL_CONTROLS_POSSIBLE,
            interface_scale: 100,
            loading_banner: true,
            banner_stay: 0,
            scene_dock: true,
            inspector_dock: true,
            docks_swapped: false,
            performance: false,
            pace: (0.0, 0.0),
            profiler: Default::default(),
            files: files::Files::default(),
            assistant_rt: Default::default(),
            snapping: false,
            free: Vec::new(),
            boxing: None,
            output_open: false,
            last_log: Vec::new(),
            run_errors: Vec::new(),
            ctx: ctx.clone(),
            settings_path: None,
            launcher: picker::system(),
            waiting: None,
            exporting: None,
            export_note: None,
            play: None,
            debugger: Default::default(),
            speaker: None,
            mixer: Default::default(),
            paint: Default::default(),
            looks: Default::default(),
            themes: Default::default(),
            buses: Vec::new(),
            view_rect: None,
            shown: None,
            mouse: Default::default(),
            pointer_back: false,
            tiles: tiles::TilePaint::default(),
            pieces: pieces::PiecePaint::default(),
            ground: ground::Ground::default(),
            script: Default::default(),
            gizmo: None,
            flock: None,
            grip: None,
            gizmo3: None,
            tool3: Tool::Move,
            #[cfg(target_os = "linux")]
            global_menu: None,
        })
    }

    /// Orbe's mark at `points`, drawn at that size so it stays sharp; made once per size.
    pub(crate) fn logo(ctx: &Context, points: f32) -> Option<TextureHandle> {
        nodalia_app_icon::texture(
            ctx,
            &nodalia_app_icon::apps::ORBE,
            nodalia_app_icon::Style::Face,
            points,
        )
    }

    /// Exports the menus to the desktop's top bar. Only where there is a bar that can show them
    /// (Linux, on Wayland with Nodalix's registrar); anywhere else it does nothing.
    pub fn install_global_menu(&mut self) {
        #[cfg(target_os = "linux")]
        {
            let ctx = self.ctx.clone();
            let wayland = std::env::var_os("WAYLAND_DISPLAY").is_some_and(|v| !v.is_empty());
            self.global_menu = crate::linux_menu::install(
                std::sync::Arc::new(move || ctx.request_repaint()),
                wayland,
            );
        }
    }

    /// Takes the saved choices and keeps saving later ones to `path` (none: they are not kept).
    pub fn configure(&mut self, settings: Settings, path: Option<PathBuf>) {
        self.ctx.set_theme(settings.theme);
        self.set_interface_scale(settings.scale);
        self.ndl_controls = settings.ndl_controls && chrome::NDL_CONTROLS_POSSIBLE;
        self.loading_banner = settings.loading_banner;
        self.banner_stay = settings.banner_stay;
        self.scene_dock = settings.scene_dock;
        self.inspector_dock = settings.inspector;
        self.docks_swapped = settings.docks_swapped;
        self.performance = settings.performance;
        self.settings_path = path;
        self.history = crate::history::History::load(self.settings_folder());
    }

    /// The choices as they stand now.
    pub fn settings(&self) -> Settings {
        Settings {
            theme: self.ctx.options(|o| o.theme_preference),
            ndl_controls: self.ndl_controls,
            scale: self.interface_scale,
            loading_banner: self.loading_banner,
            banner_stay: self.banner_stay,
            scene_dock: self.scene_dock,
            inspector: self.inspector_dock,
            docks_swapped: self.docks_swapped,
            performance: self.performance,
        }
    }

    fn set_interface_scale(&mut self, percent: u16) {
        if crate::settings::SCALES.contains(&percent) {
            self.interface_scale = percent;
            self.ctx.set_zoom_factor(f32::from(percent) / 100.0);
        }
    }

    fn arrange(&mut self, dock: Dock) -> Result<(), orbe_editor::EditError> {
        match dock {
            Dock::Scene => self.scene_dock = !self.scene_dock,
            Dock::Inspector => self.inspector_dock = !self.inspector_dock,
            Dock::Swap => self.docks_swapped = !self.docks_swapped,
            Dock::Performance => self.performance = !self.performance,
            Dock::Mixer => {
                self.mixer.open = !self.mixer.open;
                return Ok(());
            }
            Dock::OnlyView => {
                let back = !(self.scene_dock || self.inspector_dock);
                self.scene_dock = back;
                self.inspector_dock = back;
            }
        }
        self.persist()
    }

    /// Keeps the choices; a failure is reported but never stops the editor.
    fn persist(&mut self) -> Result<(), orbe_editor::EditError> {
        match &self.settings_path {
            Some(path) => self
                .settings()
                .save(path)
                .map_err(|e| orbe_editor::EditError::Io(e.to_string())),
            None => Ok(()),
        }
    }

    /// Replaces the file dialog (tests answer without a window).
    #[cfg(test)]
    pub(crate) fn set_launcher(&mut self, launcher: Launcher) {
        self.launcher = launcher;
    }

    /// Acts on the file dialog's answer once it has come.
    fn poll_dialog(&mut self, actions: &mut Vec<Action>) {
        let Some((kind, receiver)) = &self.waiting else {
            return;
        };
        let kind = *kind;
        match receiver.try_recv() {
            Ok(Some(path)) => {
                self.waiting = None;
                if let Browse::Export(target) = kind {
                    actions.push(Action::ExportTo(target, path));
                    return;
                }
                if kind == Browse::Model {
                    actions.push(Action::AddModel(path));
                    return;
                }
                if kind == Browse::Instance {
                    actions.push(Action::AddScene(path));
                    return;
                }
                if kind == Browse::Heights {
                    actions.push(Action::Heights(path));
                    return;
                }
                if kind == Browse::Open && self.at_home {
                    actions.push(Action::OpenFile(path));
                    return;
                }
                let path = match kind {
                    Browse::Open => path,
                    Browse::Save => picker::with_scene_extension(path),
                    _ => return,
                };
                self.path_text = path.to_string_lossy().into_owned();
                actions.push(match kind {
                    Browse::Open => Action::Open,
                    _ => Action::Save,
                });
            }
            Ok(None) | Err(std::sync::mpsc::TryRecvError::Disconnected) => self.waiting = None,
            Err(std::sync::mpsc::TryRecvError::Empty) => {}
        }
    }

    /// The folder with the editor's settings, when it has one.
    pub(crate) fn settings_folder(&self) -> Option<&Path> {
        self.settings_path.as_deref().and_then(Path::parent)
    }

    /// Reports how the export in progress ended, once it has.
    fn poll_export(&mut self) {
        let Some(exporting) = &self.exporting else {
            return;
        };
        let outcome = match exporting.outcome.try_recv() {
            Ok(outcome) => outcome,
            Err(std::sync::mpsc::TryRecvError::Empty) => return,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => Err(tr("The export stopped")),
        };
        let target = exporting.target;
        self.exporting = None;
        match outcome {
            Ok((file, files)) => {
                let size = format!(" ({files} {})", tr("files"));
                let all = tr_with("Exported {}", &file.display().to_string());
                // The window is narrow, and the folder is the one just chosen in it.
                let name = file.file_name().unwrap_or_default().to_string_lossy();
                self.say_export(target, tr_with("Exported {}", &name), false);
                self.status = Some((all + &size, false));
            }
            Err(e) => self.say_export(target, e, true),
        }
    }

    /// Says how an export went, in the status bar and in the window of the exports.
    fn say_export(&mut self, target: Target, text: String, failed: bool) {
        self.status = Some((text.clone(), failed));
        self.export_note = Some((target, text, failed));
    }

    /// Opens `path` at start-up.
    pub fn open_path(&mut self, path: &str) {
        self.path_text = path.to_string();
        self.apply(Action::Open);
    }

    /// Draws one frame and applies what the person did.
    pub fn show(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let ctx = &ctx;
        let look = Look::new(mode_of(ctx).palette_with(Accent::Orbe));
        let mut actions = Vec::new();
        self.poll_dialog(&mut actions);
        self.poll_export();
        self.tick_assistant(ctx);
        if self.at_home {
            self.home_frame(ui, &look, &mut actions);
            for action in actions {
                self.apply(action);
            }
            return;
        }
        // Models dropped on the window go into the scene.
        let dropped = ctx.input(|i| i.raw.dropped_files.clone());
        actions.extend(
            dropped
                .into_iter()
                .map(|f| f.path().to_path_buf())
                .filter(|p| crate::models::is_model(p))
                .map(Action::AddModel),
        );
        #[cfg(target_os = "linux")]
        if let Some(menu) = &self.global_menu {
            actions.extend(
                menu.take()
                    .into_iter()
                    .map(crate::menu::MenuCommand::action),
            );
        }
        self.shortcuts(ctx, &mut actions);
        self.snapping = ctx.input(|i| i.modifiers.command);
        self.node_keys(ctx, &mut actions);
        self.follow_marks();
        self.run_play(ctx);
        self.land();
        self.top_bar(ui, &look, &mut actions);
        if self.wants_menu_bar() {
            self.menu_bar(ui, &look, &mut actions);
        }
        if self.scene_dock {
            self.scene_panel(ui, &look, &mut actions);
        }
        if self.assistant_panel(ui, &look) {
            actions.push(Action::ShowDialog(Some(Dialog::Preferences)));
        }
        // In a narrow window the chat takes the inspector's place: with both, the game view
        // is too small to see what the assistant builds.
        if self.inspector_dock
            && !(self.assistant_is_open() && ui.ctx().content_rect().width() < NARROW)
        {
            self.inspector_panel(ui, &look, &mut actions);
        }
        self.center_panel(ui, &look, &mut actions);
        self.dialogs(ctx, &look, &mut actions);
        if self.ndl_controls || nodalia_caption::WANTED {
            chrome::resize_edges(ui, ui.max_rect());
        }
        for action in actions {
            self.apply(action);
        }
        if let Some(text) = self.to_system.take() {
            ctx.copy_text(text);
        }
    }

    fn shortcuts(&self, ctx: &Context, actions: &mut Vec<Action>) {
        // In a running game they undo what is written in it.
        // The script has its own undo while it is being written.
        let writing = self.script.open && self.script.focused || self.paint.focused;
        let undoes = !writing && (self.play.is_none() || ctx.text_edit_focused());
        // Over the theme that is open they undo what was done to it.
        let theme = self.theme_open() && self.looks.over && !ctx.text_edit_focused();
        ctx.input_mut(|i| {
            if theme
                && (i.consume_key(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z)
                    || i.consume_key(Modifiers::COMMAND, Key::Y))
            {
                actions.push(Action::TurnTheme(true));
            } else if theme && i.consume_key(Modifiers::COMMAND, Key::Z) {
                actions.push(Action::TurnTheme(false));
            }
            if undoes
                && (i.consume_key(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z)
                    || i.consume_key(Modifiers::COMMAND, Key::Y))
            {
                actions.push(Action::Redo);
            } else if undoes && i.consume_key(Modifiers::COMMAND, Key::Z) {
                actions.push(Action::Undo);
            }
            if i.consume_key(Modifiers::COMMAND | Modifiers::SHIFT, Key::S) {
                actions.push(Action::Browse(Browse::Save));
            } else if i.consume_key(Modifiers::COMMAND, Key::S) {
                actions.push(Action::SaveOrAsk);
            }
            if i.consume_key(Modifiers::COMMAND, Key::O) {
                actions.push(Action::Browse(Browse::Open));
            }
            if self.debugger.held.is_some() {
                for (held, key, go) in [
                    (Modifiers::SHIFT, Key::F10, debug::Go::Back),
                    (Modifiers::SHIFT, Key::F11, debug::Go::Out),
                    (Modifiers::NONE, Key::F10, debug::Go::Over),
                    (Modifiers::NONE, Key::F11, debug::Go::Into),
                    (Modifiers::NONE, Key::F8, debug::Go::On),
                ] {
                    if i.consume_key(held, key) {
                        actions.push(Action::Debug(go));
                    }
                }
            }
            if i.consume_key(Modifiers::NONE, Key::F5) {
                actions.push(if self.play.is_some() {
                    Action::Stop
                } else {
                    Action::Play
                });
            }
        });
    }

    /// The keys that act on the selected node, when nothing is being typed.
    fn node_keys(&self, ctx: &Context, actions: &mut Vec<Action>) {
        if self.play.is_some() || ctx.egui_wants_keyboard_input() || self.dialog.is_some() {
            return;
        }
        ctx.input_mut(|i| {
            for event in &i.events {
                match event {
                    egui::Event::Copy => actions.push(Action::CopyNode),
                    egui::Event::Cut => actions.push(Action::CutNode),
                    egui::Event::Paste(text) => {
                        actions.push(Action::PasteNode(Some(text.clone())));
                    }
                    _ => {}
                }
            }
            if i.consume_key(Modifiers::COMMAND, Key::D) {
                actions.push(Action::Duplicate);
            }
            if i.consume_key(Modifiers::NONE, Key::Delete) {
                actions.push(Action::Delete);
            }
            if i.consume_key(Modifiers::NONE, Key::F2) {
                actions.push(Action::RenameNode);
            }
            if i.consume_key(Modifiers::COMMAND, Key::Num1) {
                actions.push(Action::Dock(Dock::Scene));
            }
            if i.consume_key(Modifiers::COMMAND, Key::Num2) {
                actions.push(Action::Dock(Dock::Inspector));
            }
            if i.consume_key(Modifiers::COMMAND | Modifiers::SHIFT, Key::F) {
                actions.push(Action::Dock(Dock::OnlyView));
            }
        });
    }

    fn copy_node(&mut self) -> Result<(), orbe_editor::EditError> {
        let text = self.editor.copy_picked_text()?;
        self.clipboard = Some(text.clone());
        self.to_system = Some(text);
        Ok(())
    }

    fn paste_node(&mut self, text: Option<String>) -> Result<(), orbe_editor::EditError> {
        let parent = self
            .editor
            .selection()
            .unwrap_or_else(|| self.editor.tree().root());
        let Some(text) = text.or_else(|| self.clipboard.clone()) else {
            self.status = Some((tr("There is no node to paste"), true));
            return Ok(());
        };
        if !self.editor.paste_text(parent, &text)? {
            self.status = Some((tr("There is no node to paste"), true));
        }
        Ok(())
    }

    /// Does `action`; a failure becomes the status message.
    pub fn apply(&mut self, action: Action) {
        if self.play.is_some() && action.edits() {
            self.status = Some((tr("Stop the game to edit the scene"), true));
            return;
        }
        let selected = self.editor.selection();
        // A change to the scene shows the scene again, not a moment of an animation.
        if action.edits()
            && !matches!(
                action,
                Action::Select(_)
                    | Action::SelectMany(_)
                    | Action::Toggle(_)
                    | Action::SelectRange(_)
                    | Action::Deselect
                    | Action::EndDrag
                    | Action::SetAnimations(..)
                    | Action::SetAutoplay(..)
            )
        {
            self.timeline.leave_preview();
        }
        let result: Result<(), orbe_editor::EditError> = match action {
            Action::SetAnimations(player, value, dragging) => {
                if !dragging {
                    self.editor.end_gesture();
                }
                let r = self
                    .editor
                    .set_property(player, timeline::ANIMATIONS_KEY, value);
                if !dragging {
                    self.editor.end_gesture();
                }
                r
            }
            Action::SetAutoplay(player, name) => {
                if name.is_empty() {
                    self.editor.remove_property(player, "autoplay").map(|_| ())
                } else {
                    self.editor
                        .set_property(player, "autoplay", Variant::Str(name))
                }
            }
            Action::ShowStates(model) => {
                self.states.open(model);
                Ok(())
            }
            Action::SetStates(model, states, dragging) => {
                if !dragging {
                    self.editor.end_gesture();
                }
                let r = self.editor.set_properties(model, states::written(&states));
                if !dragging {
                    self.editor.end_gesture();
                }
                r
            }
            Action::ShowTimeline(player) => {
                self.timeline.open(player);
                Ok(())
            }
            Action::GizmoBegin(kind, pointer) => {
                let copy = self.preview.tree();
                let tree = copy.as_deref().unwrap_or(self.editor.tree());
                self.gizmo = selected.and_then(|h| Drag::begin(kind, tree, h, pointer));
                Ok(())
            }
            Action::FlockBegin {
                kind,
                middle,
                pointer,
            } => {
                let nodes = flock::held(&self.editor);
                let copy = self.preview.tree();
                let tree = copy.as_deref().unwrap_or(self.editor.tree());
                self.flock = Flock::begin(kind, tree, &nodes, middle, pointer);
                Ok(())
            }
            Action::GizmoTo(pointer) if self.flock.is_some() => {
                let stepped = self.snapping;
                let flock = self.flock.as_mut();
                let values = flock.map(|f| f.update(pointer, stepped));
                self.editor.set_each(values.unwrap_or_default())
            }
            Action::GizmoTo(pointer) => {
                let values = if let Some(drag) = self.grip.as_mut() {
                    drag.update(pointer)
                } else {
                    let drag = self.gizmo.as_mut();
                    drag.and_then(|d| d.update(pointer)).into_iter().collect()
                };
                let values = match self.snapping {
                    true => values
                        .into_iter()
                        .map(|(key, value)| (key, snap::rounded(key, value)))
                        .collect(),
                    false => values,
                };
                match selected {
                    Some(h) => self.editor.set_properties(h, values),
                    None => Ok(()),
                }
            }
            Action::GripBegin(grip, pointer) => {
                let copy = self.preview.tree();
                let tree = copy.as_deref().unwrap_or(self.editor.tree());
                self.grip = selected.and_then(|h| grips::Drag::begin(grip, tree, h, pointer));
                Ok(())
            }
            Action::RemovePoint(i) => {
                let copy = self.preview.tree();
                let tree = copy.as_deref().unwrap_or(self.editor.tree());
                let less = selected.and_then(|h| Some((h, grips::without(tree, h, i)?)));
                self.editor.end_gesture();
                match less {
                    Some((h, values)) => self.editor.set_properties(h, values),
                    None => Ok(()),
                }
            }
            Action::Bend(change) => {
                let copy = self.preview.tree();
                let tree = copy.as_deref().unwrap_or(self.editor.tree());
                let bent = selected.and_then(|h| {
                    let mut bends = crate::bends::Bends::of(tree, h)?;
                    bends.change(change);
                    Some((h, bends.values()))
                });
                self.editor.end_gesture();
                let done = match bent {
                    Some((h, values)) => self.editor.set_properties(h, values),
                    None => Ok(()),
                };
                self.editor.end_gesture();
                done
            }
            Action::ArrowBegin(axis, ray) => {
                let mode = self.tool3;
                let copy = self.preview.tree();
                let tree = copy.as_deref().unwrap_or(self.editor.tree());
                self.gizmo3 = match together::held(&self.editor).as_slice() {
                    [h] => gizmo3d::Drag::begin(tree, *h, mode, axis, &ray)
                        .map(|drag| Held3::One(*h, drag)),
                    all => together::Group::begin(tree, all, mode, axis, &ray).map(Held3::Several),
                };
                Ok(())
            }
            Action::Grip3Begin(node, place, ray) => {
                let copy = self.preview.tree();
                let tree = copy.as_deref().unwrap_or(self.editor.tree());
                self.gizmo3 = grips3d::Drag::begin(tree, node, &place, &ray).map(Held3::Grip);
                Ok(())
            }
            Action::Tool3(mode) => {
                self.tool3 = mode;
                self.gizmo3 = None;
                self.tiles.tool = tiles::TileTool::Move;
                self.ground.brush = None;
                self.ground.plants = false;
                Ok(())
            }
            Action::ArrowTo(ray) => match self.gizmo3.as_mut() {
                Some(Held3::Several(group)) => {
                    let values = group.update(&ray, self.snapping);
                    self.editor.set_each(values)
                }
                Some(Held3::Grip(drag)) => {
                    let values = drag.update(&ray, self.snapping);
                    self.editor.set_properties(drag.node(), values)
                }
                Some(Held3::One(h, drag)) => match drag.update(&ray) {
                    Some((key, value)) => {
                        let value = match self.snapping {
                            true => snap::rounded(key, value),
                            false => value,
                        };
                        self.editor.set_property(*h, key, value)
                    }
                    None => Ok(()),
                },
                None => Ok(()),
            },
            Action::TileTool(tool) => {
                self.tiles.tool = tool;
                self.tiles.stroke = None;
                Ok(())
            }
            Action::Grid(act) => self.paint_grid(act),
            Action::Ground(act) => self.shape_ground(act),
            Action::Brush(x, y) => {
                self.tiles.brush = (x, y);
                Ok(())
            }
            Action::Paint { from, to, erase } => self.paint_tiles(from, to, erase),
            Action::TileRules(changes) => self.change_tiles(changes),
            Action::PaintBox { from, to, erase } => self.box_tiles(from, to, erase),
            Action::Fill { at, erase } => self.fill_tiles(at, erase),
            Action::EndDrag => {
                self.free.clear();
                self.tiles.stroke = None;
                self.pieces.drop_stroke();
                self.ground.drop_stroke();
                self.gizmo = None;
                self.flock = None;
                self.grip = None;
                self.gizmo3 = None;
                self.editor.end_gesture();
                Ok(())
            }
            Action::Play => {
                self.pace = (0.0, 0.0);
                self.profiler = Default::default();
                self.gizmo = None;
                self.flock = None;
                self.grip = None;
                self.gizmo3 = None;
                self.speaker = None;
                // Nothing set by the last run carries into this one.
                self.buses.clear();
                self.run_errors.clear();
                self.debugger.begin();
                let scenes = crate::instances::loader(self.scene_file().as_deref());
                let mut play = Play::start(
                    self.editor.tree(),
                    self.project.input.clone(),
                    scenes,
                    &self.project.autoload,
                );
                play.set_screen(self.editor.tree().screen());
                play.set_letters(self.assets.textures().letters());
                play.set_themes(self.themes.themes());
                play.set_buses(&self.project.buses);
                if let Some(folder) = orbe_runtime::save_folder(&self.project.name) {
                    play.set_save_folder(folder);
                }
                self.status = play
                    .physics_problems()
                    .first()
                    .map(|problem| (problem.clone(), true));
                match self.game_words() {
                    Ok(Some(words)) => play.set_words(words, crate::i18n::language()),
                    Ok(None) => {}
                    Err(e) => self.status = Some((e, true)),
                }
                self.play = Some(play);
                self.viewport.forget();
                Ok(())
            }
            Action::Stop => {
                self.debugger.begin();
                if let Some(play) = self.play.take() {
                    self.last_log = play.log().to_vec();
                    self.run_errors = script::run_errors(self.editor.tree(), play.failures());
                }
                self.speaker = None;
                self.viewport.forget();
                Ok(())
            }
            Action::Select(h) => {
                self.editor.select(Some(h));
                Ok(())
            }
            Action::Toggle(h) => {
                self.editor.toggle(h);
                Ok(())
            }
            Action::SelectRange(to) => {
                self.select_range(to);
                Ok(())
            }
            Action::Deselect => {
                self.editor.select(None);
                Ok(())
            }
            Action::Override(inner) => {
                let tree = self.editor.tree();
                let found = self
                    .preview
                    .tree()
                    .and_then(|copy| crate::instances::chain(tree, &copy, inner));
                match found {
                    Some((parent, path)) => self.editor.add_chain(parent, &path).map(|_| ()),
                    None => Ok(()),
                }
            }
            Action::MoveBy(delta) => match selected {
                // Every picked node goes along; the root alone moves by itself.
                Some(h) => {
                    let mut nodes = self.editor.picked();
                    if nodes.is_empty() || self.editor.selected_count() < 2 {
                        nodes = vec![h];
                    }
                    self.move_nodes(&nodes, delta)
                }
                None => Ok(()),
            },
            Action::SelectMany(nodes) => {
                self.editor.select_all_of(&nodes);
                Ok(())
            }
            Action::Add(kind) => {
                let parent = selected.unwrap_or_else(|| self.editor.tree().root());
                match (self.editor.add_node(parent, kind), grips::fresh(kind)) {
                    (Ok(h), Some((key, value))) => self.editor.begin_with(h, key, value),
                    (added, _) => added.map(|_| ()),
                }
            }
            Action::MakeSolid(mesh) => {
                self.make_solid(mesh);
                Ok(())
            }
            Action::AddWheels(body) => {
                self.add_wheels(body);
                Ok(())
            }
            Action::StandUp(model) => {
                self.stand_up(model);
                Ok(())
            }
            Action::AddImage(file) => {
                self.add_image(&file);
                return;
            }
            Action::AddSound(file) => {
                self.add_sound(&file);
                return;
            }
            Action::Listen(stream) => {
                self.listen(stream);
                return;
            }
            Action::NewPaint(example) => {
                self.new_paint(example);
                return;
            }
            Action::EditPaint(value) => {
                self.edit_paint(&value);
                return;
            }
            Action::OpenPaint(file) => {
                self.open_paint(file);
                return;
            }
            Action::ClosePaint => {
                self.close_paint();
                return;
            }
            Action::NewTheme(name) => {
                self.new_theme(name);
                return;
            }
            Action::EditTheme(value) => {
                self.edit_theme(&value);
                return;
            }
            Action::OpenTheme(file) => {
                self.open_theme(file);
                return;
            }
            Action::CloseTheme => {
                self.close_theme();
                return;
            }
            Action::TurnTheme(forward) => {
                self.turn_theme(forward);
                return;
            }
            Action::WearTheme(path) => {
                self.wear_theme(&path);
                return;
            }
            Action::OpenFile(file) => {
                self.open_file(&file);
                return;
            }
            Action::MoveFile(file, folder) => {
                self.move_file(&file, &folder);
                return;
            }
            Action::RenameFile(file, name) => {
                self.rename_file(&file, &name);
                return;
            }
            Action::AddScene(file) => {
                self.add_scene(&file);
                Ok(())
            }
            Action::DeriveScene(file) => {
                self.derive_scene(&file);
                return;
            }
            Action::DropFile(file, onto) => {
                self.editor.select(Some(onto));
                match files::Kind::of(&file, file.is_dir()) {
                    files::Kind::Scene => self.add_scene(&file),
                    files::Kind::Model => self.add_model(&file),
                    files::Kind::Image => self.add_image(&file),
                    files::Kind::Sound => self.add_sound(&file),
                    files::Kind::Paint => self.lay_paint(&file),
                    files::Kind::Theme => self.lay_theme(&file),
                    _ => {}
                }
                return;
            }
            Action::PlaceFile(file, spot) => {
                self.place_file(&file, spot);
                return;
            }
            Action::AddModel(file) => {
                self.add_model(&file);
                Ok(())
            }
            Action::Drop { node, onto, drop } => self.drop_node(node, onto, drop),
            Action::Delete => self.editor.remove_picked(),
            Action::CopyNode => self.copy_node(),
            Action::Dock(dock) => self.arrange(dock),
            Action::CutNode => self.copy_node().and_then(|()| self.editor.remove_picked()),
            Action::PasteNode(text) => self.paste_node(text),
            Action::RenameNode => {
                self.renaming_node = true;
                Ok(())
            }
            Action::Duplicate => self.editor.duplicate_picked(),
            Action::Undo => {
                self.editor.undo();
                Ok(())
            }
            Action::Redo => {
                self.editor.redo();
                Ok(())
            }
            Action::Open => {
                self.play = None;
                self.speaker = None;
                let mut path = PathBuf::from(self.path_text.trim());
                match main_scene_of(&path) {
                    Ok(Some(scene)) => {
                        self.path_text = scene.display().to_string();
                        path = scene;
                    }
                    Ok(None) => {}
                    Err(e) => {
                        self.status = Some((e, true));
                        return;
                    }
                }
                if crate::foreign::is_foreign(&path) {
                    self.import_scene(&path);
                    return;
                }
                self.leave_marks();
                let r = self.editor.open(&path);
                if r.is_ok() {
                    self.forget_name_field();
                    self.bring_marks(&path);
                    self.status = Some((tr_with("Opened {}", &self.path_text), false));
                    self.set_scene_file(&path);
                } else {
                    self.keep_the_open_file(&path);
                }
                r
            }
            Action::SaveOrAsk => {
                if self.path_text.trim().is_empty() {
                    return self.apply(Action::Browse(Browse::Save));
                }
                return self.apply(Action::Save);
            }
            Action::Heights(path) => {
                self.read_heights(&path);
                return;
            }
            Action::Browse(kind) => {
                if self.waiting.is_none() {
                    let near = Some(PathBuf::from(self.path_text.trim()))
                        .filter(|p| !p.as_os_str().is_empty());
                    let receiver = (self.launcher)(kind, near, &self.ctx);
                    self.waiting = Some((kind, receiver));
                }
                Ok(())
            }
            Action::ExportGame => {
                if self.path_text.trim().is_empty() {
                    self.status = Some((tr("Save the scene before exporting the game"), true));
                    return;
                }
                self.export_note = None;
                return self.apply(Action::ShowDialog(Some(Dialog::Export)));
            }
            Action::ExportFor(target) => {
                match crate::export::player_for(target, self.settings_folder()) {
                    Ok(_) => return self.apply(Action::Browse(Browse::Export(target))),
                    Err(e) => self.say_export(target, e, true),
                }
                return;
            }
            Action::ExportTo(target, out) => {
                let out = target.with_extension(out);
                let scene = PathBuf::from(self.path_text.trim());
                let Some(root) = assets::project_root(&scene) else {
                    self.status = Some((tr("Save the scene before exporting the game"), true));
                    return;
                };
                match crate::export::player_for(target, self.settings_folder()) {
                    Ok(player) => {
                        self.exporting =
                            Some(crate::export::start(target, root, player, out, &self.ctx));
                        self.export_note = None;
                        self.status = Some((tr("Exporting the game"), false));
                    }
                    Err(e) => self.say_export(target, e, true),
                }
                return;
            }
            Action::Save => {
                let path = PathBuf::from(self.path_text.trim());
                let r = self.editor.save(&path);
                if r.is_ok() {
                    self.status = Some((tr_with("Saved {}", &self.path_text), false));
                    self.set_scene_file(&path);
                    self.save_marks(&path);
                }
                r
            }
            Action::Rename(name) => match selected {
                Some(h) => self.editor.rename(h, &name),
                None => Err(orbe_editor::EditError::NoSelection),
            },
            Action::SetProperty(key, text) => self.editor.set_picked_text(&key, &text),
            Action::SetScript(h, code) => {
                self.editor
                    .set_property(h, script::SCRIPT_KEY, Variant::Str(code))
            }
            Action::Connect(h, connection, code) => self.editor.connect(h, connection, code),
            Action::Disconnect(h, index) => self.editor.disconnect(h, index),
            Action::Debug(go) => {
                self.debugger.go(go);
                Ok(())
            }
            Action::ShowScript(open) => {
                self.script.open = open;
                self.script.focused = false;
                Ok(())
            }
            Action::SetValue(key, value) => match selected {
                Some(h) => {
                    let copy = self.preview.tree();
                    let tree = copy.as_deref().unwrap_or(self.editor.tree());
                    let others = self.editor.also_picked();
                    let mut all = together::spread(tree, h, &others, &key, &value);
                    all.insert(0, (h, value));
                    let mut values = Vec::new();
                    if key == "texture" {
                        let known = self.known_tiles(h, &all);
                        values.extend(known.map(|rules| (h, orbe_tiles::rules::RULES, rules)));
                    }
                    for (h, value) in all {
                        let also = match &value {
                            Variant::Str(shape) if key == "shape" => {
                                grips::reshaped(tree, h, shape).into_iter().collect()
                            }
                            Variant::Int(n) if key == "plant" => crate::plants::turned(tree, h, *n),
                            Variant::Int(n) if key == "water" => crate::water::turned(tree, h, *n),
                            _ => Vec::new(),
                        };
                        values.push((h, key.as_str(), value));
                        values.extend(also.into_iter().map(|(k, v)| (h, k, v)));
                    }
                    if key == "anchors_preset" && value_of(&values) != Some(-1) {
                        // Held to another edge, it starts there.
                        let nodes: Vec<Handle<Node>> = values.iter().map(|v| v.0).collect();
                        self.editor.set_and_clear(values, &nodes, &orbe_ui::PLACING)
                    } else if others.is_empty() {
                        let own = values.into_iter().map(|(_, k, v)| (k, v)).collect();
                        self.editor.set_properties(h, own)
                    } else {
                        self.editor.set_each(values)
                    }
                }
                None => Err(orbe_editor::EditError::NoSelection),
            },
            Action::RemoveProperty(key) => self.editor.remove_picked_property(&key),
            Action::SaveProject => {
                self.save_project();
                Ok(())
            }
            Action::ShowDialog(dialog) => {
                if dialog == Some(Dialog::Project) && self.dialog != dialog {
                    self.draft = crate::project_page::Draft::of(&self.project);
                    let scene = PathBuf::from(self.path_text.trim());
                    if let Some(root) =
                        assets::project_root(&scene).filter(|_| !scene.as_os_str().is_empty())
                    {
                        self.draft.pictures = files::pictures(&root);
                        self.draft.themes = self.themes.paths().map(str::to_owned).collect();
                        self.draft.root = Some(root);
                    }
                }
                self.dialog = dialog;
                Ok(())
            }
            Action::SetTheme(preference) => {
                self.ctx.set_theme(preference);
                self.persist()
            }
            Action::SetInterfaceScale(percent) => {
                self.set_interface_scale(percent);
                self.persist()
            }
            Action::SetNdlControls(on) => {
                self.ndl_controls = on && chrome::NDL_CONTROLS_POSSIBLE;
                let decorated = !(self.ndl_controls || nodalia_caption::WANTED);
                self.ctx
                    .send_viewport_cmd(egui::ViewportCommand::Decorations(decorated));
                self.persist()
            }
            Action::SetLoadingBanner(on) => {
                self.loading_banner = on;
                self.persist()
            }
            Action::SetBannerStay(seconds) => {
                self.banner_stay = seconds;
                self.persist()
            }
        };
        if let Err(e) = result {
            self.status = Some((e.to_string(), true));
        }
    }

    /// Writes the project settings being edited next to the scene's project folder.
    fn save_project(&mut self) {
        let scene = PathBuf::from(self.path_text.trim());
        let Some(root) = assets::project_root(&scene).filter(|_| !scene.as_os_str().is_empty())
        else {
            self.status = Some((
                tr("Save the scene first, so the project has a folder"),
                true,
            ));
            return;
        };
        let saved = self
            .draft
            .project()
            .and_then(|project| project.save(&root).map(|file| (project, file)));
        self.status = Some(match saved {
            Ok((project, file)) => {
                self.project = project;
                (tr_with("Saved {}", &file.display().to_string()), false)
            }
            Err(e) => (e.to_string(), true),
        });
    }

    /// Opens a scene made for another engine as a new Orbe scene. It is saved beside the original
    /// and never over it; the images are found from the original's folders.
    fn import_scene(&mut self, path: &Path) {
        match crate::foreign::read(path) {
            Ok(imported) => {
                self.leave_marks();
                self.editor = Editor::from_tree(imported.tree);
                self.forget_name_field();
                // It has no file of its own until it is saved.
                self.bring_marks(Path::new(""));
                self.path_text = crate::foreign::native_path(path)
                    .map(|p| p.to_string_lossy().into_owned())
                    .unwrap_or_default();
                self.set_scene_file(path);
                let name = path.display().to_string();
                let mut text = tr_with("Imported {}", &name);
                if imported.notes > 0 {
                    text += &format!(" ({} {})", imported.notes, tr("notes"));
                }
                self.status = Some((text, false));
            }
            Err(e) => {
                self.status = Some((e, true));
                self.keep_the_open_file(path);
            }
        }
    }

    /// After `path` could not be opened: the scene on screen still belongs to its own file, so
    /// saving must not write over the one that failed. A file that does not exist yet keeps the
    /// name, to be created by saving.
    fn keep_the_open_file(&mut self, path: &Path) {
        if path.exists() {
            self.path_text = self.opened.clone();
        }
    }

    /// The name the inspector shows for the selected node.
    #[cfg(test)]
    pub(crate) fn shown_name(&self) -> &str {
        &self.name_buf
    }

    /// The running game's scene, while one runs.
    #[cfg(test)]
    pub(crate) fn playing_tree(&self) -> Option<&orbe_scene::SceneTree> {
        self.play.as_ref().map(Play::tree)
    }

    /// Whether a window other than Preferences is open, where an edit from outside would land
    /// in the middle of the person's own.
    pub(crate) fn in_the_middle_of_something(&self) -> bool {
        self.dialog.is_some_and(|d| d != Dialog::Preferences)
    }

    /// Has the inspector read the selected node's name again.
    pub(crate) fn forget_name_field(&mut self) {
        self.name_for = None;
    }

    /// The file the scene on screen is saved in.
    pub(crate) fn scene_file(&self) -> Option<PathBuf> {
        Some(PathBuf::from(&self.opened)).filter(|p| !p.as_os_str().is_empty())
    }

    /// Puts the scene saved in `file` inside the open one, as a node that holds it.
    fn add_scene(&mut self, file: &Path) {
        let held = match self.scene_file() {
            Some(scene) => crate::instances::describe(&scene, file),
            None => Err(tr("Save the scene to see its project's files")),
        };
        let parent = self
            .editor
            .selection()
            .unwrap_or_else(|| self.editor.tree().root());
        let added = held.and_then(|(value, name, kind)| {
            let node = self
                .editor
                .add_named(parent, &kind, &name)
                .map_err(|e| e.to_string())?;
            self.editor
                .begin_with(node, orbe_scene::INSTANCE_KEY, Variant::Str(value.clone()))
                .map_err(|e| e.to_string())?;
            Ok(value)
        });
        self.space_framed = false;
        self.status = Some(match added {
            Ok(value) => (tr_with("Added {}", &value), false),
            Err(e) => (e, true),
        });
    }

    /// Tells the editor which file the scene is in: its images and its project settings are read
    /// from the folders around it.
    /// Adds a mesh that shows the model in `file`, copying it into the project if it is outside.
    fn add_model(&mut self, file: &Path) {
        let value = match self.assets.root() {
            Some(root) => crate::models::bring(root, file),
            None => Err(tr(
                "Save the scene first, so the model has a project to go in",
            )),
        };
        // With a piece of a grid selected, the model is one more piece.
        let parent = self
            .grid_here()
            .or(self.editor.selection())
            .unwrap_or_else(|| self.editor.tree().root());
        let base = file.file_stem().and_then(|s| s.to_str()).unwrap_or("Model");
        let added = value.and_then(|value| {
            let node = self
                .editor
                .add_named(parent, "MeshInstance3D", base)
                .map_err(|e| e.to_string())?;
            self.editor
                .begin_with(node, "mesh", orbe_core::Variant::Str(value.clone()))
                .map_err(|e| e.to_string())?;
            Ok(value)
        });
        // The camera frames the scene again, so the new model is seen.
        self.space_framed = false;
        self.status = Some(match added {
            Ok(value) => (tr_with("Added {}", &value), false),
            Err(e) => (e, true),
        });
    }

    /// Whether the message on show is a failure.
    #[cfg(test)]
    pub(crate) fn failed(&self) -> bool {
        self.status.as_ref().is_some_and(|(_, error)| *error)
    }

    fn set_scene_file(&mut self, path: &Path) {
        self.at_home = false;
        self.history.remember(path);
        self.opened = self.path_text.clone();
        self.assets.set_scene(Some(path));
        let loaded = assets::project_root(path)
            .map(|root| Project::load(&root))
            .unwrap_or(Ok(None));
        self.project = match loaded {
            Ok(project) => project.unwrap_or_default(),
            Err(e) => {
                self.status = Some((e.to_string(), true));
                Project::default()
            }
        };
    }

    /// Feeds the keyboard and the mouse buttons to the running game and advances it one frame.
    fn run_play(&mut self, ctx: &Context) {
        if self.play.is_none() && self.speaker.is_some() {
            // A sound heard from the inspector may turn out not to be readable.
            self.play_sounds(Vec::new());
        }
        let Some(game) = &mut self.play else {
            self.mouse.release(ctx);
            return;
        };
        // Held at a breakpoint until told to go on.
        if self.debugger.held.is_some() {
            self.mouse.release(ctx);
            return;
        }
        game.set_breakpoints(self.script.breakpoints.clone());
        // Only a text field of the editor keeps the keyboard from the game.
        let typing = ctx.text_edit_focused();
        let pointer = ctx.input(|i| i.pointer.latest_pos());
        let over = self
            .view_rect
            .zip(pointer)
            .is_some_and(|(rect, pos)| rect.contains(pos));
        // Escape gives the pointer back to the editor until the game is clicked again.
        let (mode, shape) = game.pointer();
        let captured = mode == orbe_input::MouseMode::Captured;
        let (escape, click) =
            ctx.input(|i| (i.key_pressed(egui::Key::Escape), i.pointer.any_pressed()));
        if escape || !mode.is_held() {
            self.pointer_back = escape && mode.is_held();
        } else if click && over {
            self.pointer_back = false;
        }
        let has = !self.pointer_back;
        self.mouse.show(ctx, mode, shape, over, has);
        if self.mouse.is_captured() {
            let by = self.mouse.moved(ctx);
            if by != Vec2::ZERO {
                game.handle(orbe_input::Event::MouseMoved(by));
            }
        }
        // Before the buttons, so that a click lands where it was made; and out of the view too
        // while one is held, for what is dragged there.
        let held = ctx.input(|i| i.pointer.any_down());
        if let (Some(shown), Some(pos)) =
            (&self.shown, pointer.filter(|_| (over || held) && !captured))
        {
            let (pixel, world) = shown.under(Vec2::new(pos.x, pos.y));
            game.mouse_at(pixel);
            game.point_at(world);
        }
        if let Some(shown) = &self.shown {
            game.see(shown.seen());
        }
        game.read_pads();
        let mut copied = None;
        let dt = ctx.input(|i| {
            for event in &i.events {
                match event {
                    egui::Event::Key {
                        key,
                        pressed,
                        repeat: false,
                        ..
                    } if !typing || !*pressed => game.handle(orbe_input::Event::Button {
                        input: orbe_input::Input::Key(play::key_code(*key)),
                        down: *pressed,
                    }),
                    egui::Event::ModifiersChanged(m) => {
                        game.hold(m.shift, m.ctrl, m.alt, m.mac_cmd);
                    }
                    egui::Event::Copy if !typing => copied = game.copy(),
                    egui::Event::Cut if !typing => copied = game.cut(),
                    egui::Event::Text(text) | egui::Event::Paste(text) if !typing => {
                        game.type_text(text);
                    }
                    egui::Event::PointerButton {
                        button, pressed, ..
                    } if over || !*pressed => game.handle(orbe_input::Event::Button {
                        input: orbe_input::Input::MouseButton(match button {
                            egui::PointerButton::Primary => 0,
                            egui::PointerButton::Secondary => 1,
                            egui::PointerButton::Middle => 2,
                            egui::PointerButton::Extra1 => 3,
                            egui::PointerButton::Extra2 => 4,
                        }),
                        down: *pressed,
                    }),
                    egui::Event::MouseWheel { unit, delta, .. } if over => {
                        game.turn_wheel(orbe_runtime::wheel_units(
                            delta.x,
                            delta.y,
                            *unit == egui::MouseWheelUnit::Point,
                        ));
                    }
                    _ => {}
                }
            }
            // Also when the window lost the keyboard and nothing said so.
            let m = i.modifiers;
            game.hold(m.shift, m.ctrl, m.alt, m.mac_cmd);
            f64::from(i.stable_dt)
        });
        if let Some(text) = copied {
            ctx.copy_text(text);
        }
        let assets = &self.assets;
        game.know_models(assets.generation(), assets.models());
        let textures = self.assets.textures();
        game.know_pictures(textures.sizes());
        game.set_profiling(self.performance);
        let began = std::time::Instant::now();
        game.step(dt, &|tree, h, text| {
            orbe_render::letter_widths(tree, textures, h, text)
        });
        let took = began.elapsed().as_secs_f64();
        let smooth = |was: f64, now: f64| {
            if was > 0.0 {
                was * 0.95 + now * 0.05
            } else {
                now
            }
        };
        self.pace = (smooth(self.pace.0, dt), smooth(self.pace.1, took));
        if self.performance {
            self.profiler.record(dt, took, &game.take_profile());
        }
        if let Some((node, stop)) = game.take_stop() {
            let lines = self.script.breakpoints.get(&node);
            let asked = lines.is_some_and(|l| l.contains_key(&stop.line()));
            self.debugger.hold(node, stop, asked);
        }
        let news = game.news();
        self.buses.extend(game.take_buses());
        let sounds = game.take_sounds();
        let changes = game.take_sound_changes();
        let held = game.held_sounds();
        game.vibrate();
        let quits = game.quits();
        for link in game.take_links() {
            ctx.open_url(egui::OpenUrl::new_tab(link));
        }
        if let Some(news) = news {
            self.status = Some((news, true));
        }
        self.set_buses();
        self.play_sounds(sounds);
        if let Some(speaker) = &self.speaker {
            for change in changes {
                match change {
                    SoundChange::Heard { voice, heard } => speaker.change(voice, heard),
                    SoundChange::Stop { voice, fade } => speaker.stop(voice, fade),
                };
            }
            speaker.hold(&held);
            if let Some(game) = &mut self.play {
                while let Some(voice) = speaker.ended() {
                    game.sound_ended(voice);
                }
                game.hear_buses(speaker.levels());
            }
        }
        if quits {
            self.apply(Action::Stop);
        }
        ctx.request_repaint();
    }

    /// Tells the sound output of the buses that changed, once there is one.
    fn set_buses(&mut self) {
        if let Some(speaker) = &self.speaker {
            for bus in self.buses.drain(..) {
                speaker.set_bus(bus);
            }
        }
    }

    /// The words of the project's translations files, or why they cannot be had.
    fn game_words(&self) -> Result<Option<orbe_runtime::Translations>, String> {
        let Some(value) = &self.project.translations else {
            return Ok(None);
        };
        let mut read = Vec::new();
        for name in orbe_project::translation_files(value) {
            let extension = if name.to_ascii_lowercase().ends_with(".po") {
                "po"
            } else {
                "csv"
            };
            let file = self.assets.resolve(name, extension, "translations")?;
            let size = std::fs::metadata(&file).map_err(|e| format!("{name}: {e}"))?;
            if size.len() > 4 * 1024 * 1024 {
                return Err(format!("{name}: the translations file is too large"));
            }
            let text = std::fs::read_to_string(&file).map_err(|e| format!("{name}: {e}"))?;
            read.push((name, text));
        }
        let files: Vec<(&str, &str)> = read.iter().map(|(n, t)| (*n, t.as_str())).collect();
        orbe_runtime::Translations::read(&files)
            .map(Some)
            .map_err(|e| format!("{value}: {e}"))
    }

    /// Plays the sound `stream` names once, in place of the one that was being heard. A game that
    /// is being played keeps the sound output for itself.
    fn listen(&mut self, stream: String) {
        if self.play.is_some() {
            return;
        }
        self.speaker = None;
        self.buses = self.project.buses.clone();
        self.expect_sound();
        let bus = self
            .editor
            .selection()
            .and_then(|h| self.editor.tree().property(h, "bus"));
        let bus = match bus {
            Some(Variant::Str(bus)) => bus.clone(),
            _ => String::new(),
        };
        self.play_sounds(vec![orbe_runtime::SoundRequest {
            node: tr("Listen"),
            stream,
            voice: 0,
            heard: orbe_runtime::Heard::default(),
            fade_in: 0.0,
            looping: false,
            bus,
        }]);
    }

    /// Tells the game that is played that a sound is over.
    fn sound_ended(&mut self, voice: u64) {
        if let Some(game) = &mut self.play {
            game.sound_ended(voice);
        }
    }

    /// Starts the sounds a game asked for, opening the sound output the first time; whatever
    /// goes wrong shows in the status line.
    fn play_sounds(&mut self, sounds: Vec<orbe_runtime::SoundRequest>) {
        for request in sounds {
            let lower = request.stream.to_ascii_lowercase();
            let extension = ["ogg", "mp3"]
                .into_iter()
                .find(|e| lower.rsplit_once('.').is_some_and(|(_, x)| x == *e))
                .unwrap_or("wav");
            let file =
                match self
                    .assets
                    .resolve(&request.stream, extension, "WAV, Ogg and MP3 sounds")
                {
                    Ok(file) => file,
                    Err(e) => {
                        self.status = Some((format!("{}: {e}", request.node), true));
                        self.sound_ended(request.voice);
                        continue;
                    }
                };
            if self.speaker.is_none() {
                match orbe_speaker::Speaker::open() {
                    Ok(speaker) => {
                        self.speaker = Some(speaker);
                        self.set_buses();
                        self.hear_only();
                    }
                    Err(e) => {
                        self.status = Some((e, true));
                        self.sound_ended(request.voice);
                        continue;
                    }
                }
            }
            if let Some(speaker) = &self.speaker {
                let how = orbe_speaker::How {
                    voice: request.voice,
                    heard: request.heard,
                    fade_in: request.fade_in,
                    looping: request.looping,
                    bus: request.bus,
                    tag: request.node,
                };
                speaker.play(file, how);
            }
        }
        if let Some(problem) = self.speaker.as_ref().and_then(|s| s.problem()) {
            self.status = Some((problem, true));
        }
    }

    /// Moves `nodes` by `delta` (world units): each position changes by that much as seen from
    /// its parent, so the nodes follow the pointer whatever their ancestors' scale or rotation.
    fn move_nodes(
        &mut self,
        nodes: &[Handle<Node>],
        delta: Vec2,
    ) -> Result<(), orbe_editor::EditError> {
        let copy = self.preview.tree();
        let tree = copy.as_deref().unwrap_or(self.editor.tree());
        // Small moves add up in the unrounded place until they reach the next step of the grid.
        let mut free = Vec::with_capacity(nodes.len());
        let mut places = Vec::with_capacity(nodes.len());
        for &node in nodes {
            let parent = orbe_render::parent_world(tree, node);
            let Some(inverse) = parent.inverse() else {
                continue;
            };
            let step = inverse.apply_vector(delta);
            let held = self.free.iter().find(|(h, _)| *h == node);
            let current = match (held, tree.property(node, "position")) {
                (Some((_, at)), _) => *at,
                (None, Some(Variant::Vec2(v))) if v.is_finite() => *v,
                (None, _) => Vec2::ZERO,
            };
            let next = Vec2::new(current.x + step.x, current.y + step.y);
            if !next.is_finite() {
                continue;
            }
            free.push((node, next));
            let next = match self.snapping {
                true => snap::place(next),
                false => next,
            };
            places.push((node, Variant::Vec2(next)));
        }
        self.free = free;
        self.editor.set_positions(&places)
    }

    /// What the last game printed.
    #[cfg(test)]
    pub(crate) fn last_log(&self) -> &[String] {
        &self.last_log
    }

    /// The text of the status message and whether it reports a problem.
    #[cfg(test)]
    pub fn status(&self) -> Option<(&str, bool)> {
        self.status.as_ref().map(|(m, e)| (m.as_str(), *e))
    }

    /// Shows the game view on `screen`, which knows the window it is in.
    pub fn show_on(&mut self, screen: orbe_screen::Screen) {
        self.viewport = Viewport::new(screen);
    }

    fn top_bar(&mut self, ui: &mut Ui, look: &Look, actions: &mut Vec<Action>) {
        let p = &look.palette;
        let ndl = self.ndl_controls;
        let mode = mode_of(ui.ctx());
        egui::Panel::top("top-bar")
            .show_separator_line(false)
            .exact_size(BAR_HEIGHT)
            .frame(Frame::NONE.fill(color(p.surface_window)))
            .show(ui, |ui| {
                let bar = ui.max_rect();
                if chrome::drags_window(ndl) {
                    chrome::drag_area(ui, bar);
                }
                let controls_left = ndl && chrome::side() == nodalia_theme::titlebar::Side::Left;
                let gap = 12.0;
                let right = if nodalia_caption::WANTED {
                    nodalia_caption::WIDTH + gap
                } else if ndl && !controls_left {
                    chrome::CONTROLS_WIDTH
                } else {
                    gap
                };
                let left = if controls_left {
                    chrome::CONTROLS_WIDTH + gap
                } else {
                    gap + chrome::leading_inset()
                };
                let inner = Rect::from_min_max(
                    pos2(bar.left() + left, bar.top()),
                    pos2(bar.right() - right, bar.bottom()),
                );
                ui.scope_builder(
                    UiBuilder::new()
                        .max_rect(inner)
                        .layout(Layout::left_to_right(Align::Center)),
                    |ui| self.bar_row(ui, look, actions),
                );
                if nodalia_caption::WANTED {
                    chrome::caption(ui, bar);
                } else if ndl {
                    chrome::controls(ui, bar, p, mode);
                }
            });
    }

    /// Whether the window draws the File, Edit and Game menus itself: only where no top bar took
    /// them (macOS and Windows, and Linux without Nodalix's registrar).
    pub fn wants_menu_bar(&self) -> bool {
        #[cfg(target_os = "linux")]
        if let Some(menu) = &self.global_menu {
            return !menu.is_shown();
        }
        true
    }

    /// A slim row of menus under the top bar. The Orbe menu is left out: its three entries are in
    /// the hamburger menu.
    fn menu_bar(&mut self, ui: &mut Ui, look: &Look, actions: &mut Vec<Action>) {
        egui::Panel::top("menu-bar")
            .show_separator_line(false)
            .exact_size(MENU_BAR_HEIGHT)
            .frame(
                Frame::NONE
                    .fill(color(look.palette.surface_window))
                    .inner_margin(Margin::symmetric(12, 0)),
            )
            .show(ui, |ui| {
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 2.0;
                    for (title, entries) in crate::menu::tree().into_iter().skip(1) {
                        let head = menu_title(ui, look, &title);
                        egui::Popup::menu(&head).show(|ui| {
                            ui.set_min_width(200.0);
                            ui.spacing_mut().item_spacing.y = 2.0;
                            for entry in entries {
                                match entry {
                                    crate::menu::MenuEntry::Separator => {
                                        ui.separator();
                                    }
                                    crate::menu::MenuEntry::Item(label, command) => {
                                        if menu_item(ui, look, &label).clicked() {
                                            actions.push(command.action());
                                            ui.close();
                                        }
                                    }
                                }
                            }
                        });
                    }
                });
            });
    }

    fn bar_row(&mut self, ui: &mut Ui, look: &Look, actions: &mut Vec<Action>) {
        let menu = menu_button(ui, look, &tr("Main menu"));
        egui::Popup::menu(&menu).show(|ui| {
            ui.set_min_width(220.0);
            ui.spacing_mut().item_spacing.y = 2.0;
            for (dialog, icon, label) in [
                (Dialog::Preferences, "settings", tr("Preferences")),
                (Dialog::Shortcuts, "keyboard", tr("Keyboard shortcuts")),
                (Dialog::About, "info", tr_with("About {}", "Orbe")),
            ] {
                if menu_row(ui, look, icon, &label).clicked() {
                    actions.push(Action::ShowDialog(Some(dialog)));
                    ui.close();
                }
            }
        });
        ui.add_space(4.0);
        if let Some(logo) = Self::logo(ui.ctx(), 24.0) {
            ui.add(egui::Image::new(&logo).fit_to_exact_size(egui::vec2(24.0, 24.0)));
        }
        ui.label(RichText::new("Orbe").strong().size(16.0));
        ui.add_space(8.0);
        if self.at_home {
            return;
        }
        let idle = self.waiting.is_none();
        let can_leave = idle && self.play.is_none();
        if glyph::button(ui, look, "home", "", &tr("Home"), can_leave, false).clicked() {
            self.at_home = true;
        }
        if glyph::button(ui, look, "open", "", &tr("Open"), idle, false).clicked() {
            actions.push(Action::Browse(Browse::Open));
        }
        if glyph::button(ui, look, "save", "", &tr("Save"), idle, false).clicked() {
            actions.push(Action::SaveOrAsk);
        }
        ui.add_space(8.0);
        let (undo, redo) = (self.editor.can_undo(), self.editor.can_redo());
        if glyph::button(ui, look, "undo", "", &tr("Undo"), undo, false).clicked() {
            actions.push(Action::Undo);
        }
        if glyph::button(ui, look, "redo", "", &tr("Redo"), redo, false).clicked() {
            actions.push(Action::Redo);
        }
        ui.add_space(8.0);
        if glyph::button(ui, look, "settings", "", &tr("Project"), true, false).clicked() {
            actions.push(Action::ShowDialog(Some(Dialog::Project)));
        }
        // Play sits at the right end, and what is being edited in the middle of what is left.
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.add_space(8.0);
            if self.play.is_some() {
                if glyph::button(ui, look, "stop", &tr("Stop"), "", true, false).clicked() {
                    actions.push(Action::Stop);
                }
            } else if glyph::button(ui, look, "play", &tr("Play"), "", true, true).clicked() {
                actions.push(Action::Play);
            }
            if self.assistant_offered() {
                ui.add_space(4.0);
                self.assistant_button(ui, look);
            }
            ui.with_layout(
                Layout::centered_and_justified(egui::Direction::LeftToRight),
                |ui| self.title(ui, look),
            );
        });
    }

    /// The name of the scene on show and of its game, with a dot while there is work unsaved.
    fn title(&self, ui: &mut Ui, look: &Look) {
        let p = &look.palette;
        let text = self.document_title();
        let font = egui::FontId::new(13.5, look.medium.clone());
        let ink = color(p.text_secondary);
        let width = ui
            .painter()
            .layout_no_wrap(text.clone(), font.clone(), ink)
            .size()
            .x;
        let response =
            ui.add(egui::Label::new(RichText::new(text).font(font).color(ink)).truncate());
        // Painted beside the centred name: the fonts have no dot character to write it with.
        if self.editor.is_modified() {
            let rect = response.rect;
            let x = (rect.center().x - width / 2.0 - 10.0).max(rect.left() + 4.0);
            ui.painter()
                .circle_filled(egui::pos2(x, rect.center().y), 3.5, ink);
            response.on_hover_text(tr("Unsaved changes"));
        }
    }

    /// "level.orb — My game", or "Untitled" before the scene has a file.
    pub(crate) fn document_title(&self) -> String {
        let file = Path::new(self.path_text.trim())
            .file_name()
            .and_then(|n| n.to_str())
            .map_or_else(|| tr("Untitled scene"), str::to_string);
        // A scene with no project file has only the default name, which says nothing.
        let unnamed = Project::default().name;
        match self.project.name.trim() {
            name if name.is_empty() || name == unnamed => file,
            name => format!("{file} — {name}"),
        }
    }

    fn island_frame(look: &Look) -> Frame {
        cr::island(look)
            .outer_margin(Margin::same(4))
            .inner_margin(Margin::same(10))
    }

    fn scene_panel(&mut self, ui: &mut Ui, look: &Look, actions: &mut Vec<Action>) {
        let side = if self.docks_swapped {
            egui::Panel::right("scene")
        } else {
            egui::Panel::left("scene")
        };
        side.show_separator_line(false)
            .default_size(260.0)
            .frame(Frame::NONE.fill(color(look.palette.surface_window)))
            .show(ui, |ui| {
                egui::Panel::bottom("files")
                    .show_separator_line(false)
                    .resizable(true)
                    .default_size((ui.available_height() * 0.4).max(160.0))
                    .size_range(120.0..=(ui.available_height() - 200.0).max(120.0))
                    .frame(Frame::NONE)
                    .show(ui, |ui| {
                        Self::island_frame(look).show(ui, |ui| {
                            ui.set_min_size(ui.available_size());
                            self.files(ui, look, actions);
                        });
                    });
                Self::island_frame(look).show(ui, |ui| {
                    ui.set_min_size(ui.available_size());
                    ui.label(
                        RichText::new(tr("Scene"))
                            .font(egui::FontId::new(13.5, look.strong.clone())),
                    );
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        let add = glyph::button(ui, look, "plus", &tr("Add node"), "", true, false);
                        egui::Popup::menu(&add).show(|ui| {
                            ui.set_width(240.0);
                            ui.spacing_mut().item_spacing.y = 2.0;
                            let search = ui.add(
                                TextEdit::singleline(&mut self.add_query)
                                    .align(egui::Align2::LEFT_CENTER)
                                    .hint_text(tr("Search nodes"))
                                    .desired_width(240.0),
                            );
                            if !search.has_focus() && self.add_query.is_empty() {
                                search.request_focus();
                            }
                            ui.add_space(4.0);
                            let query = self.add_query.trim().to_lowercase();
                            egui::ScrollArea::vertical()
                                .max_height(380.0)
                                .show(ui, |ui| {
                                    // First, so it is found without scrolling the list.
                                    if query.is_empty() && model_row(ui, look).clicked() {
                                        actions.push(Action::Browse(Browse::Model));
                                        ui.close();
                                    }
                                    let held = tr("Another scene…");
                                    if query.is_empty()
                                        && kind_row(ui, look, orbe_scene::PLACEHOLDER_KIND, &held)
                                            .clicked()
                                    {
                                        actions.push(Action::Browse(Browse::Instance));
                                        ui.close();
                                    }
                                    for (family, title) in [
                                        (orbe_classes::Family::Plain, tr("General")),
                                        (orbe_classes::Family::Flat, tr("2D")),
                                        (orbe_classes::Family::Space, tr("3D")),
                                        (orbe_classes::Family::Interface, tr("Interface")),
                                    ] {
                                        let kinds: Vec<&'static str> = orbe_classes::instantiable()
                                            .filter(|c| orbe_classes::family(c.name) == family)
                                            .map(|c| c.name)
                                            .filter(|n| {
                                                query.is_empty()
                                                    || n.to_lowercase().contains(&query)
                                            })
                                            .collect();
                                        if kinds.is_empty() {
                                            continue;
                                        }
                                        menu_heading(ui, look, &title);
                                        for kind in kinds {
                                            if node_row(ui, look, kind).clicked() {
                                                actions.push(Action::Add(kind));
                                                ui.close();
                                            }
                                        }
                                    }
                                });
                        });
                        if glyph::button(ui, look, "copy", "", &tr("Duplicate"), true, false)
                            .clicked()
                        {
                            actions.push(Action::Duplicate);
                        }
                        if glyph::button(ui, look, "delete", "", &tr("Delete"), true, false)
                            .clicked()
                        {
                            actions.push(Action::Delete);
                        }
                    });
                    ui.add_space(6.0);
                    let copy = self.filled();
                    egui::ScrollArea::vertical().show(ui, |ui| {
                        let own = self.editor.tree();
                        let tree = copy.as_deref().unwrap_or(own);
                        for h in tree.subtree(tree.root()) {
                            let Some(node) = tree.node(h) else { continue };
                            let depth = tree.depth(h).unwrap_or(0);
                            let place = match own.node(h) {
                                None => glyph::Place::Inner,
                                Some(n)
                                    if n.properties().contains_key(orbe_scene::INSTANCE_KEY) =>
                                {
                                    glyph::Place::Holder
                                }
                                Some(_) => glyph::Place::Own,
                            };
                            let row = glyph::tree_row(
                                ui,
                                look,
                                depth,
                                node.kind(),
                                node.name(),
                                self.editor.is_selected(h),
                                place,
                            );
                            let own_node = place != glyph::Place::Inner;
                            if let Some((node, onto, drop)) =
                                self.outline_drag(ui, look, &row, h, own_node)
                            {
                                actions.push(Action::Drop { node, onto, drop });
                            }
                            if let Some(file) = self.file_over_row(ui, look, &row, own_node) {
                                actions.push(Action::DropFile(file, h));
                            }
                            if own_node {
                                let picked = self.editor.is_selected(h);
                                row.context_menu(|ui| node_menu(ui, h, picked, actions));
                            }
                            if row.clicked() {
                                let held = ui.input(|i| i.modifiers);
                                actions.push(match place {
                                    glyph::Place::Inner => Action::Override(h),
                                    _ if held.command => Action::Toggle(h),
                                    _ if held.shift => Action::SelectRange(h),
                                    _ => Action::Select(h),
                                });
                            }
                        }
                    });
                });
            });
    }

    fn inspector_panel(&mut self, ui: &mut Ui, look: &Look, actions: &mut Vec<Action>) {
        let side = if self.docks_swapped {
            egui::Panel::left("inspector")
        } else {
            egui::Panel::right("inspector")
        };
        side.show_separator_line(false)
            .default_size(340.0)
            .frame(Frame::NONE.fill(color(look.palette.surface_window)))
            .show(ui, |ui| {
                Self::island_frame(look).show(ui, |ui| {
                    ui.set_min_size(ui.available_size());
                    ui.label(
                        RichText::new(tr("Inspector"))
                            .font(egui::FontId::new(13.5, look.strong.clone())),
                    );
                    ui.add_space(6.0);
                    self.inspector(ui, look, actions);
                });
            });
    }

    fn inspector(&mut self, ui: &mut Ui, look: &Look, actions: &mut Vec<Action>) {
        let p = &look.palette;
        let Some(h) = self.editor.selection() else {
            ui.add_space(24.0);
            ui.vertical_centered(|ui| {
                ui.label(RichText::new(tr("Nothing is selected")).color(color(p.text_secondary)));
                ui.add_space(2.0);
                ui.label(
                    RichText::new(tr("Pick a node in the scene or in the view"))
                        .size(12.0)
                        .color(color(p.text_tertiary)),
                );
            });
            return;
        };
        let copy = self.filled();
        let own = self.editor.tree();
        // What the node is with what its scene brings, and what this scene says of it.
        let tree = copy
            .as_deref()
            .filter(|c| c.node(h).is_some())
            .unwrap_or(own);
        let (Some(node), Some(mine)) = (tree.node(h), own.node(h)) else {
            return;
        };
        if self.name_for != Some(h) {
            self.name_for = Some(h);
            self.name_buf = node.name().to_string();
            self.editing = None;
        }
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            let (tile, _) = ui.allocate_exact_size(egui::vec2(40.0, 40.0), egui::Sense::hover());
            ui.painter().rect_filled(
                tile,
                egui::CornerRadius::same(12),
                color(p.control_bg_hover),
            );
            let (icon, category) = glyph::node_icon(node.kind());
            glyph::paint(
                ui,
                Rect::from_center_size(tile.center(), egui::vec2(24.0, 24.0)),
                icon,
                category.ink(p).unwrap_or(color(p.text_secondary)),
            );
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                let name = ui.add(
                    TextEdit::singleline(&mut self.name_buf)
                        .align(egui::Align2::LEFT_CENTER)
                        .font(egui::FontId::new(15.0, look.strong.clone()))
                        .desired_width(f32::INFINITY),
                );
                if std::mem::take(&mut self.renaming_node) {
                    name.request_focus();
                }
                if name.lost_focus() {
                    if self.name_buf != node.name() {
                        actions.push(Action::Rename(self.name_buf.clone()));
                    }
                    self.name_for = None;
                }
                let unique = node.properties().get(orbe_scene::UNIQUE_KEY);
                let kind = match unique {
                    Some(Variant::Bool(true)) => format!("{} · %{}", node.kind(), node.name()),
                    _ => node.kind().to_string(),
                };
                ui.label(RichText::new(kind).size(12.0).color(color(p.text_tertiary)));
            });
        });
        if self.editor.selected_count() > 1 {
            ui.add_space(6.0);
            let count = self.editor.selected_count().to_string();
            ui.label(
                RichText::new(tr_with(
                    "{} nodes picked: a change reaches all that have it",
                    &count,
                ))
                .size(12.0)
                .color(color(p.text_tertiary)),
            );
        }
        if let Some(Variant::Str(value)) = mine.properties().get(orbe_scene::INSTANCE_KEY) {
            ui.add_space(10.0);
            ui.label(
                RichText::new(tr("Scene inside"))
                    .font(egui::FontId::new(13.0, look.strong.clone())),
            );
            ui.horizontal(|ui| {
                let file = self
                    .scene_file()
                    .and_then(|scene| crate::instances::file_of(&scene, value));
                if glyph::button(ui, look, "layers", &tr("Open"), "", file.is_some(), false)
                    .clicked()
                {
                    actions.extend(file.map(Action::OpenFile));
                }
                let shown = value.strip_prefix("res://").unwrap_or(value);
                ui.add(
                    egui::Label::new(RichText::new(shown).color(color(p.text_secondary)))
                        .truncate(),
                );
            });
        }
        ui.add_space(10.0);
        let scripted = mine.properties().contains_key(script::SCRIPT_KEY);
        let held = node.properties().contains_key(script::SCRIPT_KEY);
        let label = if scripted {
            tr("Edit script")
        } else if held {
            tr("Write its own script")
        } else {
            tr("New script")
        };
        ui.horizontal_wrapped(|ui| {
            if glyph::button(ui, look, "code", &label, "", self.play.is_none(), false).clicked() {
                if !scripted {
                    actions.push(Action::SetScript(
                        h,
                        script::starter(node.kind()).to_string(),
                    ));
                }
                actions.push(Action::ShowScript(true));
            }
            if node.kind() == "MeshInstance3D"
            && !solid::has_body(tree, h)
            // The grid of a piece is what is stood on.
            && !orbe_tiles::grid::is_piece(tree, h)
            && glyph::button(
                ui,
                look,
                "square",
                &tr("Make solid"),
                "",
                self.play.is_none(),
                false,
            )
            .clicked()
            {
                actions.push(Action::MakeSolid(h));
            }
            if node.kind() == vehicle::BODY
                && !vehicle::rolls(tree, h)
                && glyph::button(
                    ui,
                    look,
                    "plus",
                    &tr("Add wheels"),
                    "",
                    self.play.is_none(),
                    false,
                )
                .clicked()
            {
                actions.push(Action::AddWheels(h));
            }
            if let Some(bends) = crate::bends::Bends::of(tree, h) {
                let idle = self.play.is_none();
                let (icon, name, about) = if bends.bent() {
                    ("polyline", "Straighten", "Takes the handles of every point away")
                } else {
                    (
                        "spline",
                        "Bend",
                        "Gives every point handles to shape the curve with; a double click does it with one",
                    )
                };
                if glyph::button(ui, look, icon, &tr(name), &tr(about), idle, false).clicked() {
                    actions.push(Action::Bend(Change::All(!bends.bent())));
                }
            }
            if node.kind() == "AnimationPlayer"
                && glyph::button(ui, look, "play", &tr("Timeline"), "", true, false).clicked()
            {
                actions.push(Action::ShowTimeline(h));
            }
            let animated = node.kind() == "MeshInstance3D"
                && matches!(tree.property(h, "mesh"), Some(Variant::Str(path))
                if self.assets.models().get(path).is_some_and(|m| !m.rig.clips.is_empty()));
            let walks = node.kind() == "MeshInstance3D"
                && !reach::stands(tree, h)
                && matches!(tree.property(h, "mesh"), Some(Variant::Str(path))
                if self.assets.models().get(path).is_some_and(|m| !m.rig.feet().is_empty()));
            if walks
                && glyph::button(
                    ui,
                    look,
                    "arrow-down",
                    &tr("Feet on the ground"),
                    &tr("Each foot goes to the ground under it, on stairs and slopes"),
                    self.play.is_none(),
                    false,
                )
                .clicked()
            {
                actions.push(Action::StandUp(h));
            }
            if animated
                && glyph::button(ui, look, "play", &tr("Animation states"), "", true, false)
                    .clicked()
            {
                actions.push(Action::ShowStates(h));
            }
        });
        ui.add_space(8.0);
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                // These are about a bone of what they hang from.
                let holds = match node.kind() {
                    "BoneAttachment3D" | reach::LIMB | reach::LOOK | reach::SWING => node.parent(),
                    kind if orbe_render3d::is_guard(kind) => {
                        let spring = node.parent().and_then(|p| tree.node(p));
                        spring.and_then(Node::parent)
                    }
                    _ => None,
                };
                let holds = holds.unwrap_or(h);
                let file = match tree.property(holds, "mesh") {
                    Some(Variant::Str(path)) => path.as_str(),
                    _ => "",
                };
                let model = self.assets.models().get(file);
                let lent = self.assets.models().lent(file).iter();
                let strange = lent.filter(|(_, did)| did.clips == 0);
                let others = self.editor.also_picked();
                let names = model.map_or_else(Default::default, |m| inspector::Names {
                    others: Vec::new(),
                    strange: strange.map(|(file, _)| file.as_str()).collect(),
                    paint: None,
                    project: None,
                    clips: m.rig.clips.iter().map(|c| c.name.as_str()).collect(),
                    bones: m.rig.node_names().filter(|n| !n.is_empty()).collect(),
                });
                let project = match (self.assets.root(), self.assets.folder()) {
                    (Some(root), Some(folder)) => Some(pickers::Project {
                        root,
                        folder,
                        files: std::cell::RefCell::new(&mut self.files),
                    }),
                    _ => None,
                };
                let paint = match tree.property(h, orbe_render3d::PAINT) {
                    Some(Variant::Str(file)) => self.assets.models().get(file),
                    _ => None,
                };
                let names = inspector::Names {
                    others,
                    project,
                    paint: paint.and_then(|m| Some(&*m.coat.as_ref()?.paint)),
                    ..names
                };
                inspector::show(ui, look, (own, tree), h, node.kind(), &names, actions);
                signals::show(
                    ui,
                    look,
                    own,
                    h,
                    &mut self.wiring,
                    self.play.is_none(),
                    actions,
                );
                groups::show(
                    ui,
                    look,
                    own,
                    h,
                    &mut self.group_draft,
                    self.play.is_none(),
                    actions,
                );
                let known = inspector::known(node.kind(), h == tree.root());
                let extras: Vec<(String, String)> = mine
                    .properties()
                    .iter()
                    // Groups have their own section above.
                    .filter(|(k, _)| !groups::KEYS.contains(&k.as_str()))
                    // The scene a node holds has its own row above.
                    .filter(|(k, _)| k.as_str() != orbe_scene::INSTANCE_KEY)
                    .filter(|(k, _)| !known.contains(&k.as_str()))
                    // Animations are edited in the timeline.
                    .filter(|(k, _)| {
                        !(k.as_str() == timeline::ANIMATIONS_KEY
                            && node.kind() == "AnimationPlayer")
                    })
                    // Where the physics has the points of a soft body.
                    .filter(|(k, _)| k.as_str() != "soft_points")
                    // The states of a model have their own panel.
                    .filter(|(k, _)| {
                        !(node.kind() == "MeshInstance3D"
                            && [orbe_runtime::STATES, orbe_runtime::STATE].contains(&k.as_str()))
                    })
                    // Connections have their own section.
                    .filter(|(k, _)| k.as_str() != orbe_scene::CONNECTIONS_KEY)
                    // The script has its own editor.
                    .filter(|(k, _)| k.as_str() != script::SCRIPT_KEY)
                    // A layer's tiles are edited by painting them, not as a line of numbers.
                    .filter(|(k, _)| {
                        let painted = orbe_tiles::is_layer(node.kind())
                            || node.kind() == orbe_tiles::grid::KIND;
                        !(painted
                            && [orbe_tiles::CELLS, orbe_tiles::rules::RULES].contains(&k.as_str()))
                    })
                    .map(|(k, v)| (k.clone(), v.to_text()))
                    .collect();
                if !extras.is_empty() {
                    ui.add_space(8.0);
                    ui.label(
                        RichText::new(tr("More properties"))
                            .font(egui::FontId::new(13.0, look.strong.clone())),
                    );
                    ui.add_space(4.0);
                }
                for (key, value) in extras {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(&key).color(color(p.text_secondary)));
                        if glyph::button(ui, look, "close", "", &tr("Remove"), true, false)
                            .clicked()
                        {
                            actions.push(Action::RemoveProperty(key.clone()));
                        }
                    });
                    let mut text = match &self.editing {
                        Some((k, t)) if *k == key => t.clone(),
                        _ => value.clone(),
                    };
                    let r = ui.add(
                        TextEdit::singleline(&mut text)
                            .align(egui::Align2::LEFT_CENTER)
                            .desired_width(f32::INFINITY),
                    );
                    if r.has_focus() || r.changed() {
                        self.editing = Some((key.clone(), text.clone()));
                    }
                    if r.lost_focus() {
                        if text != value {
                            actions.push(Action::SetProperty(key.clone(), text));
                        }
                        self.editing = None;
                    }
                }
                ui.add_space(12.0);
                ui.label(
                    RichText::new(tr("Add property"))
                        .font(egui::FontId::new(13.0, look.strong.clone())),
                );
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    let each =
                        ((ui.available_width() - 28.0 - layout::BUTTON_HEIGHT) / 2.0).max(40.0);
                    ui.add(
                        TextEdit::singleline(&mut self.new_key)
                            .align(egui::Align2::LEFT_CENTER)
                            .hint_text(tr("Name"))
                            .desired_width(each),
                    );
                    ui.add(
                        TextEdit::singleline(&mut self.new_value)
                            .align(egui::Align2::LEFT_CENTER)
                            .hint_text(tr("Value"))
                            .desired_width(each),
                    );
                    let add = glyph::button(
                        ui,
                        look,
                        "plus",
                        "",
                        &tr("Add property"),
                        !self.new_key.is_empty(),
                        false,
                    );
                    if add.clicked() {
                        actions.push(Action::SetProperty(
                            std::mem::take(&mut self.new_key),
                            std::mem::take(&mut self.new_value),
                        ));
                    }
                });
            });
    }

    /// The open scene with the scenes its nodes hold filled in, brought up to date; `None` while
    /// playing or when no node holds one.
    pub(crate) fn filled(&mut self) -> Option<std::rc::Rc<orbe_scene::SceneTree>> {
        if self.play.is_some() {
            return None;
        }
        let scene = self.scene_file();
        let revision = self.editor.revision();
        let (copy, problems) = self
            .preview
            .refresh(self.editor.tree(), revision, scene.as_deref());
        if let Some(problem) = problems.into_iter().next() {
            self.status = Some((problem, true));
        }
        copy
    }

    /// What stops and starts what moves in the scene, at the end of the row.
    fn particle_buttons(&mut self, ui: &mut Ui, look: &Look) {
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let again = tr("Start from the beginning");
            if glyph::button(ui, look, "refresh", "", &again, true, false).clicked() {
                self.live.restart();
                self.live.running = true;
            }
            let (icon, hint) = match self.live.running {
                true => ("pause", "Pause the movement"),
                false => ("play", "Play the movement"),
            };
            if glyph::button(ui, look, icon, "", &tr(hint), true, false).clicked() {
                self.live.running = !self.live.running;
            }
        });
    }

    /// The scene with its particles, and the picked model, where they are now, while it is edited
    /// and has any.
    fn moving_particles(
        &mut self,
        shown: Option<&SceneTree>,
        ctx: &egui::Context,
    ) -> Option<Rc<SceneTree>> {
        if self.play.is_some() || self.script.open {
            return None;
        }
        let tree = shown.unwrap_or(self.editor.tree());
        let of = (self.editor.revision(), self.preview.generation());
        let (now, focused) = ctx.input(|i| (i.time, i.focused));
        let live = {
            let models = self.assets.models();
            let picked = self.editor.selection();
            let lean = self.states.lean(tree);
            self.live.at(
                tree,
                of,
                (picked, self.states.shown(), &lean),
                orbe_render3d::flows(tree, models) || orbe_tiles::rules::any_moves(tree),
                &|| models.clip_lengths(),
                now,
            )?
        };
        // Nothing moves behind another window.
        if self.live.running && focused {
            ctx.request_repaint_after(self.live.wait());
        }
        Some(live)
    }

    fn center_panel(&mut self, ui: &mut Ui, look: &Look, actions: &mut Vec<Action>) {
        let p = &look.palette;
        let (width, height) = self.project.screen.size();
        self.editor.set_screen(Vec2::new(width, height));
        self.editor.set_letters(self.assets.textures().letters());
        let common = self.project.theme.as_deref();
        if let Some(problem) = self.themes.follow(self.assets.root(), common) {
            self.status = Some((problem, true));
        }
        self.editor.set_themes(self.themes.themes());
        // What the view draws while editing: held scenes are filled in.
        let shown = self.filled();
        self.timeline.follow(&self.editor);
        self.states.follow(&self.editor);
        self.note_buses(ui.ctx());
        let still = self.editor.revision() + (self.preview.generation() << 32);
        let live = self.moving_particles(shown.as_deref(), ui.ctx());
        let posed = match &self.play {
            None => self.timeline.posed(
                self.editor.tree(),
                live.as_deref().or(shown.as_deref()),
                ui.ctx(),
            ),
            Some(_) => None,
        };
        let previewing = posed.is_some();
        egui::CentralPanel::default()
            .frame(Frame::NONE.fill(color(p.surface_window)))
            .show(ui, |ui| {
                let timeline = self.timeline.player().filter(|_| self.play.is_none());
                // An id each, so the height of one is not remembered by the others.
                let mixer = self.mixer.open;
                let paint = self.paint.open.is_some() && !mixer;
                let theme = self.theme_open() && !mixer && !paint;
                let states = self.states.model().is_some() && !mixer && !paint && !theme;
                let timeline = timeline.filter(|_| !mixer && !paint && !theme);
                let panel = if mixer {
                    egui::Panel::bottom("mixer")
                        .resizable(true)
                        .default_size(340.0)
                        .size_range(260.0..=560.0)
                } else if paint {
                    egui::Panel::bottom("paint")
                        .resizable(true)
                        .default_size(330.0)
                        .size_range(180.0..=640.0)
                } else if theme {
                    egui::Panel::bottom("theme")
                        .resizable(true)
                        .default_size(360.0)
                        .size_range(220.0..=640.0)
                } else if states {
                    egui::Panel::bottom("states")
                        .resizable(true)
                        .default_size(330.0)
                        .size_range(200.0..=560.0)
                } else if timeline.is_some() && self.timeline.graph.open {
                    // Curves want more height than rows.
                    egui::Panel::bottom("timeline-curves")
                        .resizable(true)
                        .default_size(360.0)
                        .size_range(220.0..=600.0)
                } else if timeline.is_some() {
                    egui::Panel::bottom("timeline")
                        .resizable(true)
                        .default_size(230.0)
                        .size_range(150.0..=460.0)
                } else if self.output_open {
                    egui::Panel::bottom("output-open")
                        .resizable(true)
                        .default_size(180.0)
                        .size_range(120.0..=420.0)
                } else {
                    egui::Panel::bottom("output")
                        .resizable(false)
                        .exact_size(62.0)
                };
                let panel = panel.show_separator_line(false).frame(Frame::NONE);
                panel.show(ui, |ui| {
                    Self::island_frame(look).show(ui, |ui| {
                        ui.set_min_size(ui.available_size());
                        if mixer {
                            self.mixer_panel(ui, look, actions);
                        } else if paint {
                            self.paint_panel(ui, look, actions);
                        } else if theme {
                            self.theme_panel(ui, look, actions);
                        } else if states {
                            self.states_panel(ui, look, actions);
                        } else if timeline.is_some() {
                            self.timeline_panel(ui, look, actions);
                        } else {
                            self.output(ui, look, actions);
                        }
                    });
                });
                Self::island_frame(look).show(ui, |ui| {
                    ui.set_min_size(ui.available_size());
                    // A running game is watched, not written.
                    let writing = self.script.open && self.play.is_none();
                    let held = self.held_code();
                    let reads = self.debugger.held.as_ref().is_some_and(|h| h.code);
                    let reading = held.filter(|_| reads);
                    let holds = self.debugger.held.is_some();
                    ui.horizontal(|ui| {
                        for (icon, label, script) in
                            [("view", tr("Game view"), false), ("code", tr("Script"), true)]
                        {
                            let on = (writing || reading.is_some()) == script;
                            let usable = self.play.is_none() || holds || !script;
                            if glyph::button(ui, look, icon, &label, "", usable, on).clicked() {
                                match &mut self.debugger.held {
                                    Some(held) => held.code = script,
                                    None => actions.push(Action::ShowScript(script)),
                                }
                            }
                        }
                        ui.add_space(6.0);
                        let both = !writing && self.play.is_none() && self.follow_menus();
                        if both {
                            let on = self.menus;
                            if glyph::button(ui, look, "layers", &tr("Interface"), "", true, on).clicked() {
                                self.menus = !on;
                            }
                        }
                        if !writing && self.play.is_none() && !(both && self.menus) && view3d::is_space(shown.as_deref().unwrap_or(self.editor.tree())) {
                            // What stops and starts the movement goes after it.
                            let after = if live.is_some() { 88.0 } else { 0.0 };
                            ui.scope(|ui| {
                            ui.set_max_width((ui.available_width() - after).max(0.0));
                            ui.add(egui::Label::new(
                                RichText::new(tr(if self.works_in_space() {
                                    "Drag to paint, right-drag to turn, scroll to zoom"
                                } else {
                                    "Drag to turn, Shift-drag to slide, Ctrl-drag to pick, scroll to zoom"
                                }))
                                .color(color(p.text_tertiary)),
                            ).truncate());
                            });
                        }
                        if live.is_some() {
                            self.particle_buttons(ui, look);
                        }
                        if let Some(play) = &self.play {
                            ui.label(
                                RichText::new(format!("{} · {:.1} s", tr("Playing"), play.time()))
                                    .color(color(p.text_tertiary)),
                            );
                            if self.performance && self.pace.0 > 0.0 {
                                let tree = play.tree();
                                let text = format!(
                                    "{:.0} fps · {:.1} ms · {} {:.1} ms · {} {}",
                                    1.0 / self.pace.0,
                                    self.pace.0 * 1000.0,
                                    tr("game"),
                                    self.pace.1 * 1000.0,
                                    tree.subtree(tree.root()).len(),
                                    tr("nodes"),
                                );
                                ui.label(RichText::new(text).color(color(p.text_tertiary)));
                            }
                        }
                    });
                    ui.add_space(6.0);
                    if let Some(code) = reading {
                        self.view_rect = None;
                        self.shown = None;
                        self.held_view(ui, look, &code);
                        return;
                    }
                    if writing {
                        self.view_rect = None;
                        self.shown = None;
                        self.script_view(ui, look, actions);
                        return;
                    }
                    let mut size = ui.available_size();
                    let strip = self.tile_strip_height();
                    if strip > 0.0 {
                        size.y = (size.y - strip - ui.spacing().item_spacing.y).max(1.0);
                    }
                    let ppp = ui.ctx().pixels_per_point();
                    let area = Rect::from_min_size(ui.cursor().min, size);
                    // The running game is shown as in a window; while it is edited, its screen
                    // is somewhere in the view, with the world around it.
                    let own = self.project.screen;
                    let view_size = size;
                    let fitted = self.play.is_some().then(|| own.fitted(size.x, size.y));
                    let (w, h) = fitted.map_or((size.x as u32, size.y as u32), |f| f.size);
                    if let Some(play) = &mut self.play {
                        play.set_screen(Vec2::new(w as f32, h as f32));
                        play.set_letters(self.assets.textures().letters());
                        play.set_themes(self.themes.themes());
                    }
                    let ppp = match fitted {
                        Some(f) => ppp * f.shown.0 / w.max(1) as f32,
                        None => ppp,
                    };
                    let size = fitted.map_or(size, |f| egui::vec2(f.shown.0, f.shown.1));
                    let c = p.surface_sunken;
                    let linear = |v: u8| {
                        let s = f32::from(v) / 255.0;
                        if s <= 0.04045 {
                            s / 12.92
                        } else {
                            ((s + 0.055) / 1.055).powf(2.4)
                        }
                    };
                    // The renderer takes linear colours and encodes its picture for the screen.
                    let clear = Color::new(linear(c.r), linear(c.g), linear(c.b), 1.0);
                    let playing = self.play.is_some();
                    let revision = match &self.play {
                        Some(play) => play.frames(),
                        None => {
                            let still = match live {
                                Some(_) => still ^ self.live.stamp(),
                                None => still,
                            };
                            match previewing {
                                // Every moment of an animation is a picture of its own.
                                true => still ^ self.timeline.stamp(),
                                false => still,
                            }
                        }
                    };
                    let tree = match &self.play {
                        Some(play) => play.tree(),
                        None => posed
                            .as_ref()
                            .or(live.as_deref())
                            .or(shown.as_deref())
                            .unwrap_or(self.editor.tree()),
                    };
                    // A running game may change its images, so it is looked at twice a second.
                    let stamp = if playing {
                        revision / 30 * 2 + 1
                    } else if previewing {
                        revision * 2
                    } else {
                        still * 2
                    };
                    if let Some(problem) = self.assets.refresh(tree, stamp).into_iter().next() {
                        self.status = Some((problem, true));
                    }
                    let textures = self.assets.textures();
                    let camera = orbe_render::scene_camera(tree, textures);
                    let ctx = ui.ctx().clone();
                    let generation = self.assets.generation();
                    let in_space = view3d::is_space(tree);
                    // The menus of a scene in space are laid out as on a plane, over its picture.
                    let menus = in_space && !playing && self.menus;
                    let space = in_space && !menus;
                    if !space {
                        self.space_framed &= in_space;
                    } else if !self.space_framed {
                        // Framed again once the models have arrived.
                        self.space_framed = !self.assets.loading();
                        let scene = orbe_render3d::build_scene3d_with(tree, self.assets.models());
                        let shapes = guides3d::points(&guides3d::guides(tree));
                        self.orbit.open(&scene, shapes);
                    }
                    let screen = own.size();
                    let edits_flat = !playing && !space;
                    if edits_flat {
                        self.sight.settle(view_size, egui::vec2(screen.0, screen.1));
                    }
                    let sight = self.sight;
                    let design = (screen.0 as u32, screen.1 as u32);
                    let on_plane = !in_space;
                    // Over a scene in space only the screen itself is drawn, as the game does.
                    let ((w, h), (across, down), ppp) = match (edits_flat, on_plane) {
                        (true, true) => (design, (w, h), ppp),
                        (true, false) => (design, design, ppp * sight.scale),
                        _ => ((w, h), (w, h), ppp),
                    };
                    let scene = Scene {
                        tree,
                        revision,
                        textures,
                        models: self.assets.models(),
                        generation,
                        view: if in_space {
                            View::Space {
                                orbit: &self.orbit,
                                free: !playing && !menus,
                                over: playing || menus,
                                when: match &self.play {
                                    Some(play) => When::Playing(play.scene_number()),
                                    None => When::Editing,
                                },
                            }
                        } else {
                            View::Flat(edits_flat.then_some(crate::viewport::Placed {
                                size: design,
                                scale: sight.scale,
                                corner: (sight.corner.x, sight.corner.y),
                            }))
                        },
                        density: ppp,
                        time: match &self.play {
                            Some(play) => play.time(),
                            None => self.live.time(),
                        } as f32,
                    };
                    let started = Instant::now();
                    let picture = self.viewport.picture(&ctx, scene, across, down, clear);
                    self.live.took(started.elapsed());
                    let Some(texture) = picture else {
                        return;
                    };
                    let at = fitted.map_or((0.0, 0.0), |f| f.corner);
                    if at != (0.0, 0.0) {
                        ui.painter()
                            .rect_filled(area, 10.0, egui::Color32::BLACK);
                    }
                    let place = Rect::from_min_size(area.min + egui::vec2(at.0, at.1), size);
                    // Where the screen of the game is, and how large.
                    let seen_at = match edits_flat {
                        true => Rect::from_min_size(
                            place.min + sight.corner,
                            egui::vec2(screen.0, screen.1) * sight.scale,
                        ),
                        false => place,
                    };
                    let response = if edits_flat && !on_plane {
                        ui.painter().rect_filled(place, 10.0, color(c));
                        let all = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
                        ui.painter_at(place).image(
                            texture.id,
                            seen_at,
                            all,
                            egui::Color32::WHITE,
                        );
                        ui.allocate_rect(place, egui::Sense::click_and_drag())
                    } else {
                        ui.put(
                            place,
                            egui::Image::new(texture)
                                .corner_radius(10.0)
                                .fit_to_exact_size(size)
                                .sense(egui::Sense::click_and_drag()),
                        )
                    };
                    self.view_rect = Some(response.rect);
                    let shown_at = orbe_render::Shown {
                        corner: Vec2::new(seen_at.min.x, seen_at.min.y),
                        scale: scale_of(seen_at.size(), w),
                        camera: camera.filter(|_| playing || !space),
                        size: (w, h),
                    };
                    self.shown = Some(shown_at);
                    play::hold_keyboard(&response, playing);
                    if !playing && tree.subtree(tree.root()).len() <= 1 {
                        empty_hint(ui, look, response.rect);
                    }
                    if space && !playing {
                        // Moving particles are picked where they are when still: making the
                        // scene anew for each of their moments would cost as much as drawing it.
                        let (revision, tree) = match (previewing, &live) {
                            (false, Some(_)) => {
                                (still, shown.as_deref().unwrap_or(self.editor.tree()))
                            }
                            _ => (revision, tree),
                        };
                        let cached = matches!(&self.space_scene, Some((r, ..)) if *r == (revision, generation));
                        if !cached {
                            self.space_scene = Some((
                                (revision, generation),
                                orbe_render3d::build_scene3d_with(tree, self.assets.models()),
                                [
                                    guides3d::guides(tree),
                                    guides3d::guards(tree, self.assets.models()),
                                ]
                                .concat(),
                            ));
                        }
                    }
                    if space {
                        // In space a drag moves the camera and a click picks the mesh under it.
                        if playing {
                            space::paint_bare(ui, look, response.rect, tree, &self.orbit);
                            self.debug_card(ui.ctx(), look, response.rect);
                            self.performance_card(ui.ctx(), look, response.rect);
                        } else {
                            self.space_input(ui, look, &response, size, actions);
                            compass::show(ui, look, response.rect, &mut self.orbit);
                            self.piece_strip(ui, look, actions);
                            self.ground_strip(ui, look, actions);
                        }
                        return;
                    }
                    // While the view itself is moved, the pointer does nothing else.
                    let slides = !playing && self.sight.input(ui, &response);
                    let response = match slides {
                        true => ui.interact(
                            response.rect,
                            response.id.with("still"),
                            egui::Sense::hover(),
                        ),
                        false => response,
                    };
                    self.tile_keys(ui, &response, actions);
                    if self.painting_layer().is_some() {
                        self.tile_view(ui, look, &response, &shown_at, actions);
                        self.tile_buttons(ui, look, response.rect, actions);
                        self.sight.buttons(ui, look, response.rect);
                        self.tile_strip(ui, look, actions);
                        return;
                    }
                    // Pixels of the picture per point on screen.
                    let scale = shown_at.scale;
                    let corner = seen_at.min;
                    let to_pixel = |pos: egui::Pos2| {
                        let rel = pos - corner;
                        Vec2::new(rel.x * scale, rel.y * scale)
                    };
                    // A node of a canvas layer is edited where it is on the screen.
                    let scene_camera = camera;
                    let seen = shown.as_deref().unwrap_or(self.editor.tree());
                    let fixed = self.editor.selection().is_some_and(|sel| {
                        orbe_ui::canvas_layer(seen, sel).is_some()
                    });
                    let camera = camera.filter(|_| !fixed);
                    let to_world = |pos: egui::Pos2| {
                        orbe_render::image_to_world(camera, w, h, to_pixel(pos))
                    };
                    if let Some((file, true)) = self.file_over_view(ui, look, &response, false) {
                        if let Some(pos) = ui.input(|i| i.pointer.interact_pos()) {
                            let at = orbe_render::image_to_world(scene_camera, w, h, to_pixel(pos));
                            let rounds = ui.input(|i| i.modifiers.command);
                            let at = if rounds { snap::place(at) } else { at };
                            actions.push(Action::PlaceFile(file, placing::Spot::Flat(at)));
                        }
                    }
                    let live_guides = if playing {
                        orbe_render::bare_guides(tree, textures)
                    } else {
                        Vec::new()
                    };
                    let to_screen = |world: Vec2| {
                        let img = orbe_render::world_to_image(camera, w, h, world);
                        corner + egui::vec2(img.x / scale, img.y / scale)
                    };
                    if playing {
                        // A body draws nothing of its own, so the running game would show an
                        // empty view for a scene made of bodies: their guides follow them.
                        let whole = ui.clip_rect();
                        ui.set_clip_rect(whole.intersect(response.rect));
                        for (_, guide) in &live_guides {
                            paint_guide(ui, look, guide, "", &to_screen, false);
                        }
                        ui.set_clip_rect(whole);
                        self.debug_card(ui.ctx(), look, response.rect);
                            self.performance_card(ui.ctx(), look, response.rect);
                        return;
                    }
                    // Where the screen of the game ends.
                    ui.painter_at(response.rect).rect_stroke(
                        seen_at,
                        0.0,
                        egui::Stroke::new(1.0, color(p.text_tertiary).gamma_multiply(0.6)),
                        egui::StrokeKind::Outside,
                    );
                    if self.snapping {
                        boxing::grid(&ui.painter_at(response.rect), look, &to_world, &to_screen);
                    }
                    // While a moment of an animation is shown, no handles: they are of the scene.
                    let selection = self.editor.selection().filter(|_| !previewing);
                    let outline = selection.and_then(|sel| {
                        orbe_render::outline(seen, textures, sel)
                            .map(|corners| (sel, corners))
                    });
                    // Several picked nodes have the handles of the group instead of their own.
                    let group: Vec<Handle<Node>> = match selection {
                        Some(_) => flock::held(&self.editor),
                        None => Vec::new(),
                    };
                    let around = group
                        .iter()
                        .flat_map(|h| {
                            orbe_render::outline(seen, textures, *h).unwrap_or_else(|| {
                                vec![orbe_render::world_transform(seen, *h).apply(Vec2::ZERO)]
                            })
                        })
                        .map(|c| {
                            let at = to_screen(c);
                            Vec2::new(at.x, at.y)
                        })
                        .collect::<Vec<Vec2>>();
                    let around = flock::handles(&around, 26.0);
                    // What of its own shape can be held, in screen points.
                    let held_by: Vec<(Grip, egui::Pos2)> = match selection {
                        Some(sel) if outline.is_some() && around.is_none() => {
                            let world = orbe_render::world_transform(seen, sel);
                            grips::grips(seen, sel)
                                .into_iter()
                                .map(|(grip, at)| (grip, to_screen(world.apply(at))))
                                .collect()
                        }
                        _ => Vec::new(),
                    };
                    let held_by = roomy(held_by);
                    // The origin, the scale handle and the rotate handle, in screen points.
                    let marks = outline.as_ref().and_then(|(sel, corners)| {
                        // A layer of tiles is moved, not turned or stretched, and a control
                        // inside a container goes where the container puts it.
                        let tree = seen;
                        let node = tree.node(*sel);
                        let contained = node
                            .and_then(|n| n.parent())
                            .and_then(|p| tree.node(p))
                            .is_some_and(|p| orbe_classes::is_a(p.kind(), "Container"));
                        if contained || node.is_some_and(|n| orbe_tiles::is_layer(n.kind())) {
                            return None;
                        }
                        let world = orbe_render::world_transform(seen, *sel);
                        let origin = world.apply(Vec2::ZERO);
                        let up = world.apply_vector(Vec2::new(0.0, -1.0));
                        let o = to_screen(origin);
                        let u = to_screen(Vec2::new(origin.x + up.x, origin.y + up.y));
                        let on_screen: Vec<Vec2> = corners
                            .iter()
                            .map(|c| {
                                let s = to_screen(*c);
                                Vec2::new(s.x, s.y)
                            })
                            .collect();
                        gizmo::handles(
                            Vec2::new(o.x, o.y),
                            Vec2::new(u.x - o.x, u.y - o.y),
                            &on_screen,
                            26.0,
                        )
                        .map(|(far, turn)| (o, pos2(far.x, far.y), pos2(turn.x, turn.y)))
                    });
                    let marks = match around {
                        Some(([_, far], middle, turn)) => {
                            let at = |v: Vec2| pos2(v.x, v.y);
                            Some((at(middle), at(far), at(turn)))
                        }
                        None => marks,
                    };
                    let scales = held_by.is_empty();
                    let grip_at = |pos: egui::Pos2| {
                        held_by
                            .iter()
                            .map(|(grip, at)| (*grip, (*at - pos).length()))
                            .filter(|(_, d)| *d <= 10.0)
                            .min_by(|a, b| {
                                let rank = |g: &Grip| matches!(g, Grip::Insert(_));
                                rank(&a.0).cmp(&rank(&b.0)).then(a.1.total_cmp(&b.1))
                            })
                            .map(|(grip, _)| grip)
                    };
                    let grabbed = |pos: egui::Pos2| {
                        if let Some(grip) = grip_at(pos) {
                            return Some(Held::Grip(grip));
                        }
                        marks.and_then(|(_, far, turn)| {
                            if (pos - turn).length() <= 10.0 {
                                Some(Held::Handle(Kind::Rotate))
                            } else if scales && (pos - far).length() <= 10.0 {
                                Some(Held::Handle(Kind::Scale))
                            } else {
                                None
                            }
                        })
                    };
                    if response.hover_pos().and_then(grabbed).is_some() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
                    }
                    let mut on_handle =
                        self.gizmo.is_some() || self.grip.is_some() || self.flock.is_some();
                    if response.secondary_clicked() {
                        let at = response.interact_pointer_pos().and_then(grip_at);
                        match at {
                            Some(Grip::Point(i)) => actions.push(Action::RemovePoint(i)),
                            Some(Grip::Handle(pole)) => {
                                actions.push(Action::Bend(Change::Clear(pole)));
                            }
                            _ => {}
                        }
                    }
                    if response.double_clicked() {
                        let at = response.interact_pointer_pos().and_then(grip_at);
                        if let Some(Grip::Point(i)) = at {
                            actions.push(Action::Bend(Change::Turn(i)));
                        }
                    }
                    if response.drag_started() {
                        let press = ui.input(|i| i.pointer.press_origin());
                        if let Some((held, pos)) = press.and_then(|pos| Some((grabbed(pos)?, pos)))
                        {
                            let at = to_world(pos);
                            actions.push(match held {
                                Held::Handle(kind) => match (around, marks) {
                                    (Some(_), Some((middle, _, _))) => Action::FlockBegin {
                                        kind,
                                        middle: to_world(middle),
                                        pointer: at,
                                    },
                                    _ => Action::GizmoBegin(kind, at),
                                },
                                Held::Grip(grip) if ui.input(|i| i.modifiers.alt) => {
                                    Action::GripBegin(grip.apart(), at)
                                }
                                Held::Grip(grip) => Action::GripBegin(grip, at),
                            });
                            on_handle = true;
                        }
                    } else if response.clicked()
                        && response.interact_pointer_pos().and_then(grabbed).is_some()
                    {
                        on_handle = true;
                    }
                    let picks = response.clicked() || response.drag_started();
                    if let (true, false, Some(pos)) =
                        (picks, on_handle, response.interact_pointer_pos())
                    {
                        let tree = self.editor.tree();
                        let copy = shown.as_deref().unwrap_or(tree);
                        let pixel = to_pixel(pos);
                        let world = orbe_render::image_to_world(scene_camera, w, h, pixel);
                        let hit = orbe_render::pick(copy, textures, world, pixel)
                            .and_then(|hit| crate::instances::owner(tree, copy, hit))
                            .map(|hit| {
                            // A body goes by its shapes: only a second click gets to one of them.
                            if response.double_clicked() || selection == Some(hit) {
                                hit
                            } else {
                                body_of(tree, hit).unwrap_or(hit)
                            }
                        });
                        let adds = response.clicked() && ui.input(|i| i.modifiers.command);
                        match hit {
                            Some(node) if adds => actions.push(Action::Toggle(node)),
                            None if adds => {}
                            // A drag on a picked node keeps the others picked and moves all.
                            Some(node)
                                if response.drag_started() && self.editor.is_selected(node) => {}
                            Some(node) => actions.push(Action::Select(node)),
                            None => {
                                if response.drag_started() {
                                    self.boxing = ui.input(|i| i.pointer.press_origin());
                                }
                                actions.push(Action::Deselect);
                            }
                        }
                    }
                    if let Some(from) = self.boxing {
                        let on_view = |node: Handle<Node>, world: Vec2| {
                            // A canvas layer stays put whatever the camera does.
                            let by = match orbe_ui::canvas_layer(seen, node) {
                                Some(_) => None,
                                None => scene_camera,
                            };
                            let img = orbe_render::world_to_image(by, w, h, world);
                            corner + egui::vec2(img.x / scale, img.y / scale)
                        };
                        if let Some(end) = response.interact_pointer_pos() {
                            let area = Rect::from_two_pos(from, end);
                            boxing::paint(&ui.painter_at(response.rect), area, look);
                            if response.drag_stopped() {
                                let found = boxing::inside(seen, textures, area, &on_view);
                                actions.push(Action::SelectMany(found));
                            }
                        }
                        if !response.dragged() {
                            self.boxing = None;
                        }
                    } else if response.dragged() {
                        let holds =
                            self.gizmo.is_some() || self.grip.is_some() || self.flock.is_some();
                        match (holds, response.interact_pointer_pos()) {
                            (true, Some(pos)) => actions.push(Action::GizmoTo(to_world(pos))),
                            _ if on_handle => {}
                            _ => {
                                let d = response.drag_delta();
                                let pixels = Vec2::new(d.x * scale, d.y * scale);
                                actions.push(Action::MoveBy(orbe_render::image_delta_to_world(
                                    camera, pixels,
                                )));
                            }
                        }
                    }
                    if response.drag_stopped() {
                        actions.push(Action::EndDrag);
                    }
                    // Bodies and cameras draw nothing, so a quiet guide shows where they are.
                    let whole = ui.clip_rect();
                    ui.set_clip_rect(whole.intersect(response.rect));
                    let copy = shown.as_deref().unwrap_or(self.editor.tree());
                    for (node, guide) in orbe_render::guides(copy) {
                        let chosen = Some(node) == selection;
                        // A chosen node is drawn below, and a sign keeps its sign.
                        if !chosen || matches!(guide, orbe_render::Guide::Mark { .. }) {
                            let kind = copy.node(node).map_or("", |n| n.kind());
                            paint_guide(ui, look, &guide, kind, &to_screen, true);
                        }
                    }
                    // A reference rectangle shows its border here even when the game hides it.
                    for node in copy.subtree(copy.root()) {
                        if copy.node(node).map(|n| n.kind()) != Some("ReferenceRect") {
                            continue;
                        }
                        if let Some(corners) = orbe_render::outline(copy, textures, node) {
                            let rgba = match copy.property(node, "border_color") {
                                Some(Variant::Color(c)) => [c.r, c.g, c.b, c.a],
                                _ => [1.0, 0.0, 0.0, 1.0],
                            };
                            let [r, g, b, a] = rgba.map(|v| (v.clamp(0.0, 1.0) * 255.0) as u8);
                            let stroke = egui::Stroke::new(
                                1.0,
                                egui::Color32::from_rgba_unmultiplied(r, g, b, a),
                            );
                            let points = corners.iter().map(|c| to_screen(*c)).collect();
                            ui.painter()
                                .add(egui::epaint::PathShape::closed_line(points, stroke));
                        }
                    }
                    ui.set_clip_rect(whole);
                    // The other picked nodes are outlined too, without handles.
                    if self.editor.selected_count() > 1 && !previewing {
                        let painter = ui.painter_at(response.rect);
                        let accent = color(p.accent_default);
                        for node in seen.subtree(seen.root()) {
                            if Some(node) == selection || !self.editor.is_selected(node) {
                                continue;
                            }
                            if let Some(corners) = orbe_render::outline(seen, textures, node) {
                                let points = corners.iter().map(|c| to_screen(*c)).collect();
                                let stroke = egui::Stroke::new(1.5, accent);
                                painter
                                    .add(egui::epaint::PathShape::closed_line(points, stroke));
                            }
                        }
                    }
                    if let Some((sel, corners)) = &outline {
                        let accent = color(p.accent_default);
                        // Handles of a large node may lie outside the view: keep them in it.
                        let painter = ui.painter_at(response.rect);
                        let mut lines = grips::strokes(seen, *sel);
                        if lines.is_empty() {
                            lines.push((corners.clone(), true));
                        }
                        for (points, closed) in lines {
                            let points = points.iter().map(|c| to_screen(*c)).collect();
                            let stroke = egui::Stroke::new(2.0, accent);
                            painter.add(if closed {
                                egui::epaint::PathShape::closed_line(points, stroke)
                            } else {
                                egui::epaint::PathShape::line(points, stroke)
                            });
                        }
                        if let Some((origin, far, turn)) = marks.filter(|_| around.is_none()) {
                            let edge = egui::Stroke::new(2.0, color(p.surface_window));
                            painter.line_segment([origin, turn], egui::Stroke::new(1.5, accent));
                            painter.circle(origin, 3.0, accent, edge);
                            painter.circle(turn, 6.0, accent, edge);
                            if scales {
                                knob(&painter, far, 11.0, accent, edge);
                            }
                        }
                        let window = color(p.surface_window);
                        for (grip, at) in &held_by {
                            let thin = egui::Stroke::new(1.5, accent);
                            match grip {
                                // Where there is no point yet: a small hollow dot.
                                Grip::Insert(_) => {
                                    painter.circle(*at, 3.5, window, thin);
                                }
                                Grip::Handle(pole) => {
                                    let from = held_by
                                        .iter()
                                        .find(|(g, _)| *g == Grip::Point(pole.point));
                                    if let Some((_, from)) = from {
                                        painter.line_segment([*from, *at], thin);
                                    }
                                }
                                _ => {}
                            }
                        }
                        for (grip, at) in &held_by {
                            let rim = egui::Stroke::new(2.0, window);
                            match grip {
                                Grip::Insert(_) => {}
                                Grip::Handle(_) => {
                                    painter.circle(*at, 5.5, accent, rim);
                                }
                                _ => knob(&painter, *at, 10.0, accent, rim),
                            }
                        }
                    }
                    if let (Some((sides, _, _)), Some((middle, far, turn))) = (around, marks) {
                        let painter = ui.painter_at(response.rect);
                        let accent = color(p.accent_default);
                        let edge = egui::Stroke::new(2.0, color(p.surface_window));
                        let thin = egui::Stroke::new(1.5, accent);
                        let hand = response.interact_pointer_pos();
                        if let (Some(flock), Some(hand)) = (&self.flock, hand) {
                            // The box changes as they turn: what stays is their middle.
                            let middle = to_screen(flock.middle());
                            painter.line_segment([middle, hand], thin);
                            painter.circle(middle, 3.0, accent, edge);
                        } else {
                            let [low, high] = sides.map(|v| pos2(v.x, v.y));
                            let area = Rect::from_min_max(low, high);
                            let faint = egui::Stroke::new(1.0, accent.gamma_multiply(0.6));
                            painter.rect_stroke(area, 0.0, faint, egui::StrokeKind::Middle);
                            painter.line_segment([area.center_top(), turn], thin);
                            painter.circle(middle, 3.0, accent, edge);
                            painter.circle(turn, 6.0, accent, edge);
                            knob(&painter, far, 11.0, accent, edge);
                        }
                    }
                    let looks = response.hovered()
                        && !ui.ctx().egui_wants_keyboard_input()
                        && ui.input(|i| i.key_pressed(egui::Key::F) && !i.modifiers.any())
                        && self.tile_layer().is_none();
                    if looks {
                        let points: Vec<Vec2> = around_all(seen, textures, &self.editor)
                            .into_iter()
                            .map(|at| orbe_render::world_to_image(camera, w, h, at))
                            .collect();
                        self.sight.look_over(response.rect.size(), &points);
                        ui.ctx().request_repaint();
                    }
                    self.tile_buttons(ui, look, response.rect, actions);
                    self.sight.buttons(ui, look, response.rect);
                });
            });
    }
}

/// The corners of the picked nodes, but the root, and of all they hold.
fn around_all(tree: &SceneTree, textures: &orbe_render::Textures, editor: &Editor) -> Vec<Vec2> {
    let picked = tree
        .subtree(tree.root())
        .into_iter()
        .filter(|node| *node != tree.root() && editor.is_selected(*node));
    let all = picked.flat_map(|node| tree.subtree(node));
    all.filter_map(|node| orbe_render::outline(tree, textures, node))
        .flatten()
        .collect()
}

/// What a press in the view holds on to.
enum Held {
    Handle(Kind),
    Grip(Grip),
}

/// A square to drag.
fn knob(
    painter: &egui::Painter,
    at: egui::Pos2,
    size: f32,
    fill: egui::Color32,
    edge: egui::Stroke,
) {
    let square = Rect::from_center_size(at, egui::vec2(size, size));
    let round = egui::CornerRadius::same(2);
    painter.rect(square, round, fill, edge, egui::StrokeKind::Inside);
}

/// The grips without the ones that add a point where there is no room between two others.
fn roomy(all: Vec<(Grip, egui::Pos2)>) -> Vec<(Grip, egui::Pos2)> {
    let points: Vec<egui::Pos2> = all
        .iter()
        .filter(|(g, _)| matches!(g, Grip::Point(_)))
        .map(|(_, at)| *at)
        .collect();
    all.into_iter()
        .filter(|(g, at)| match g {
            Grip::Insert(i) => points.get(*i).is_none_or(|p| (*p - *at).length() >= 14.0),
            _ => true,
        })
        .collect()
}

/// The body or area the collision shape `node` belongs to.
fn body_of(tree: &orbe_scene::SceneTree, node: Handle<Node>) -> Option<Handle<Node>> {
    let shape = tree.node(node)?;
    let parent = shape.parent()?;
    let owns = orbe_collision::has_shapes(tree.node(parent)?.kind());
    (orbe_collision::is_shape(shape.kind()) && owns).then_some(parent)
}

/// Paints one guide quietly: a shape, a ray, or (with `marks`) the sign of a node of `kind`.
fn paint_guide(
    ui: &Ui,
    look: &Look,
    guide: &orbe_render::Guide,
    kind: &str,
    to_screen: &dyn Fn(Vec2) -> egui::Pos2,
    marks: bool,
) {
    use orbe_render::Guide;
    let p = &look.palette;
    let ink = color(p.text_secondary);
    let line = egui::Stroke::new(1.0, ink.gamma_multiply(0.7));
    let fill = ink.gamma_multiply(0.08);
    let active = match guide {
        Guide::Shape { active, .. } | Guide::Ray { active, .. } => *active,
        Guide::Mark { .. } if !marks => return,
        Guide::Mark { .. } => true,
    };
    for (points, closed) in guide.lines() {
        let points: Vec<egui::Pos2> = points.iter().map(|c| to_screen(*c)).collect();
        if !active {
            // What does not count is only hinted at.
            let mut around = points.clone();
            around.extend(points.first().filter(|_| *closed));
            ui.painter()
                .extend(egui::Shape::dashed_line(&around, line, 4.0, 4.0));
        } else if *closed {
            let mut shape = egui::epaint::PathShape::closed_line(points.clone(), line);
            if matches!(guide, Guide::Shape { .. }) && convex(&points) {
                shape.fill = fill;
            }
            ui.painter().add(shape);
        } else {
            ui.painter()
                .add(egui::epaint::PathShape::line(points, line));
        }
    }
    if let Guide::Mark { at, .. } = guide {
        let chip = Rect::from_center_size(to_screen(*at), egui::vec2(24.0, 24.0));
        ui.painter().rect(
            chip,
            egui::CornerRadius::same(8),
            color(p.surface_window),
            line,
            egui::StrokeKind::Inside,
        );
        glyph::paint(ui, chip.shrink(5.0), glyph::node_icon(kind).0, ink);
    }
}

/// Whether an outline turns the same way all along, which is what can be filled.
fn convex(points: &[egui::Pos2]) -> bool {
    let next = |n: usize| points.iter().cycle().skip(n);
    let mut turns = points.iter().zip(next(1)).zip(next(2)).map(|((a, b), c)| {
        let (u, v) = (*b - *a, *c - *b);
        u.x * v.y - u.y * v.x
    });
    let left = turns.clone().any(|t| t > 1e-3);
    !(left && turns.any(|t| t < -1e-3))
}

/// The whole number the first of `values` is.
fn value_of(values: &[(Handle<Node>, &str, Variant)]) -> Option<i64> {
    match values.first() {
        Some((_, _, Variant::Int(i))) => Some(*i),
        _ => None,
    }
}

/// Pixels of the picture per point on screen, for a picture `w` pixels wide shown `size` large.
fn scale_of(size: egui::Vec2, w: u32) -> f32 {
    if size.x > 0.0 {
        w as f32 / size.x
    } else {
        1.0
    }
}

/// What the view says while the scene holds nothing but its root: where to start.
fn empty_hint(ui: &Ui, look: &Look, area: Rect) {
    let p = &look.palette;
    let painter = ui.painter();
    let centre = area.center();
    painter.text(
        pos2(centre.x, centre.y - 10.0),
        egui::Align2::CENTER_CENTER,
        tr("Empty scene"),
        egui::FontId::new(18.0, look.strong.clone()),
        color(p.text_secondary),
    );
    painter.text(
        pos2(centre.x, centre.y + 16.0),
        egui::Align2::CENTER_CENTER,
        tr("Use Add node to start building your game."),
        egui::FontId::new(13.0, look.medium.clone()),
        color(p.text_tertiary),
    );
}

/// One row of the main menu: an icon, the label, and a soft fill under the pointer.
fn menu_row(ui: &mut Ui, look: &Look, icon: &str, label: &str) -> egui::Response {
    let p = &look.palette;
    let (rect, response) = ui.allocate_exact_size(egui::vec2(220.0, 32.0), egui::Sense::click());
    if response.hovered() || response.has_focus() {
        ui.painter().rect_filled(
            rect,
            egui::CornerRadius::same(layout::CONTROL_RADIUS),
            color(p.control_bg_hover),
        );
    }
    let icon_rect = Rect::from_center_size(
        pos2(rect.left() + 18.0, rect.center().y),
        egui::vec2(16.0, 16.0),
    );
    if let Some(glyph) = icons::get(icon) {
        icons::paint(
            ui.painter(),
            icon_rect,
            glyph,
            icons::Style::bold(color(p.text_secondary)),
        );
    }
    ui.painter().text(
        pos2(rect.left() + 36.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        label,
        egui::FontId::new(13.5, look.medium.clone()),
        color(p.text_primary),
    );
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
    response
}

/// A small heading over a group of rows in a menu.
fn menu_heading(ui: &mut Ui, look: &Look, title: &str) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(220.0, 24.0), egui::Sense::hover());
    ui.painter().text(
        pos2(rect.left() + 12.0, rect.bottom() - 4.0),
        egui::Align2::LEFT_BOTTOM,
        title,
        egui::FontId::new(12.0, look.medium.clone()),
        color(look.palette.text_secondary),
    );
}

/// A row of the Add node menu: the kind's icon in its family's colour, then its name, on a pill
/// that lights up under the pointer.
fn node_row(ui: &mut Ui, look: &Look, kind: &str) -> egui::Response {
    kind_row(ui, look, kind, kind)
}

/// The row that asks for a model file, at the top of the Add node menu.
fn model_row(ui: &mut Ui, look: &Look) -> egui::Response {
    kind_row(ui, look, "MeshInstance3D", &tr("3D model from a file…"))
}

/// A row with the icon of `kind` and `label`.
fn kind_row(ui: &mut Ui, look: &Look, kind: &str, label: &str) -> egui::Response {
    let p = &look.palette;
    let (rect, response) = ui.allocate_exact_size(egui::vec2(220.0, 30.0), egui::Sense::click());
    if response.hovered() || response.has_focus() {
        ui.painter().rect_filled(
            rect,
            egui::CornerRadius::same(layout::CONTROL_RADIUS),
            color(p.control_bg_hover),
        );
    }
    let (name, category) = glyph::node_icon(kind);
    glyph::paint(
        ui,
        Rect::from_center_size(
            pos2(rect.left() + 20.0, rect.center().y),
            egui::vec2(16.0, 16.0),
        ),
        name,
        category.ink(p).unwrap_or(color(p.text_secondary)),
    );
    ui.painter().text(
        pos2(rect.left() + 38.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        label,
        egui::FontId::new(13.5, look.medium.clone()),
        color(p.text_primary),
    );
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
    response
}

/// A menu's title in the menu bar: text on a soft pill that lights up when hovered or open.
fn menu_title(ui: &mut Ui, look: &Look, title: &str) -> egui::Response {
    let p = &look.palette;
    let font = egui::FontId::new(13.5, look.medium.clone());
    let galley = ui
        .painter()
        .layout_no_wrap(title.to_string(), font, color(p.text_primary));
    let size = egui::vec2(galley.size().x + 20.0, 24.0);
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
    if response.hovered()
        || response.has_focus()
        || egui::Popup::is_id_open(ui.ctx(), egui::Popup::default_response_id(&response))
    {
        ui.painter().rect_filled(
            rect,
            egui::CornerRadius::same(10),
            color(p.control_bg_hover),
        );
    }
    ui.painter().galley(
        pos2(rect.left() + 10.0, rect.center().y - galley.size().y / 2.0),
        galley,
        color(p.text_primary),
    );
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, title));
    response
}

/// One entry of a menu in the menu bar: text only, like the rows of the hamburger menu without
/// their icon.
fn menu_item(ui: &mut Ui, look: &Look, label: &str) -> egui::Response {
    let p = &look.palette;
    let (rect, response) = ui.allocate_exact_size(egui::vec2(200.0, 30.0), egui::Sense::click());
    if response.hovered() || response.has_focus() {
        ui.painter().rect_filled(
            rect,
            egui::CornerRadius::same(layout::CONTROL_RADIUS),
            color(p.control_bg_hover),
        );
    }
    ui.painter().text(
        pos2(rect.left() + 12.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        label,
        egui::FontId::new(13.5, look.medium.clone()),
        color(p.text_primary),
    );
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
    response
}

/// The hamburger button at the left of the top bar.
fn menu_button(ui: &mut Ui, look: &Look, label: &str) -> egui::Response {
    let size = 28.0;
    let (rect, response) = ui.allocate_exact_size(egui::vec2(size, size), egui::Sense::click());
    let p = &look.palette;
    let fill = if response.hovered() {
        color(p.control_bg_hover)
    } else {
        egui::Color32::TRANSPARENT
    };
    ui.painter()
        .rect_filled(rect, egui::CornerRadius::same(10), fill);
    if response.has_focus() {
        ui.painter().rect_stroke(
            rect.expand(2.0),
            egui::CornerRadius::same(12),
            egui::Stroke::new(2.0, color(p.border_focus)),
            egui::StrokeKind::Outside,
        );
    }
    if let Some(icon) = icons::get("menu") {
        icons::paint(
            ui.painter(),
            rect.shrink(6.0),
            icon,
            icons::Style::bold(color(p.text_secondary)),
        );
    }
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
    response.on_hover_text(label)
}

/// The scene to open for a project: `path` is its `project.orb` (or `project.orbe`) or the
/// folder holding it.
/// `None` when `path` is something else, to be opened as it is.
pub(crate) fn main_scene_of(path: &Path) -> Result<Option<PathBuf>, String> {
    let folder = if path.is_dir() {
        path
    } else if path
        .file_name()
        .and_then(|n| n.to_str())
        .is_some_and(orbe_project::is_file_name)
    {
        path.parent().unwrap_or(path)
    } else {
        return Ok(None);
    };
    // A bare file name has an empty parent: the folder is the current one.
    let folder = if folder.as_os_str().is_empty() {
        Path::new(".")
    } else {
        folder
    };
    let project = orbe_project::Project::load(folder).map_err(|e| e.to_string())?;
    let scene = project
        .and_then(|p| p.main_scene)
        .ok_or_else(|| tr("This folder has no project with a main scene"))?;
    let relative = Path::new(scene.strip_prefix("res://").unwrap_or(&scene));
    if !relative
        .components()
        .all(|c| matches!(c, std::path::Component::Normal(_)))
    {
        return Err(tr("The main scene is outside the project"));
    }
    Ok(Some(folder.join(relative)))
}

#[cfg(test)]
impl Studio {
    /// Whether the view waits for what its probes see.
    pub(crate) fn view_waits_for_probes(&self) -> bool {
        self.viewport.looking()
    }

    /// What the game view was last drawn for.
    pub(crate) fn viewport_key(&self) -> Option<crate::viewport::Key> {
        self.viewport.key()
    }
}

/// What the secondary button offers on a row of the scene tree.
fn node_menu(ui: &mut Ui, h: Handle<Node>, picked: bool, actions: &mut Vec<Action>) {
    let choices = [
        ("Rename", Action::RenameNode),
        ("Cut", Action::CutNode),
        ("Copy", Action::CopyNode),
        ("Paste inside", Action::PasteNode(None)),
        ("Duplicate", Action::Duplicate),
        ("Delete", Action::Delete),
    ];
    for (label, action) in choices {
        if ui.button(tr(label)).clicked() {
            // On one of several picked nodes the menu acts on all of them.
            let one = matches!(action, Action::RenameNode | Action::PasteNode(_));
            if one || !picked {
                actions.push(Action::Select(h));
            }
            actions.push(action);
            ui.close();
        }
    }
}
