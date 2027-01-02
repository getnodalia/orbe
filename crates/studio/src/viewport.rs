// SPDX-License-Identifier: MIT
//! The game view: the scene drawn by Orbe's own renderer into a texture.

use egui::Context;
use orbe_gpu::{Renderer, Subject};
use orbe_math::{Color, Vec2};
use orbe_render::{build_draw_list_at, Textures, MAX_DIMENSION};
use orbe_render3d::{Models, Probes, When};
use orbe_scene::SceneTree;
use orbe_screen::Screen;

use crate::view3d::{self, Orbit};

/// Largest side of the picture, in pixels; a bigger view is drawn smaller and stretched.
const MAX_SIDE: u32 = 2048;

/// What a picture was drawn for: the scene's revision, the images' generation, the size and the
/// clear colour with the density.
pub type Key = (u64, u64, u32, u32, [u32; 5], Taken);

/// What a picture is taken of: a part of a plane, or space through a camera.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Taken {
    Plane(Option<Placed>),
    Space(u64, bool, bool),
}

/// Where the screen of a game is in a picture that shows the world around it too.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placed {
    /// The screen's width and height.
    pub size: (u32, u32),
    /// How much larger it is shown.
    pub scale: f32,
    /// Where it starts.
    pub corner: (f32, f32),
}

/// How a scene is looked at.
#[derive(Clone, Copy)]
pub enum View<'a> {
    /// On a plane, through the scene's own 2D camera: the picture is what the game shows, or has
    /// its screen in it.
    Flat(Option<Placed>),
    /// In space, through the scene's 3D camera, or through `orbit` when `free` is set or the scene
    /// has none.
    Space {
        /// The editor's camera.
        orbit: &'a Orbit,
        /// Whether the editor's camera is used even when the scene has one.
        free: bool,
        /// Whether the scene's 2D nodes are drawn over it, as the game shows them.
        over: bool,
        /// Whether it is edited or played, which says when its reflection probes look.
        when: When,
    },
}

/// What is drawn: a scene, the images it names, and how often each of them changed.
#[derive(Clone, Copy)]
pub struct Scene<'a> {
    pub tree: &'a SceneTree,
    pub revision: u64,
    pub textures: &'a Textures,
    pub models: &'a Models,
    pub generation: u64,
    pub view: View<'a>,
    /// Pixels of the picture for each of the scene's.
    pub density: f32,
    /// Seconds that have passed for the paints that move.
    pub time: f32,
}

/// A cached picture of the scene.
pub struct Viewport {
    screen: Screen,
    drawn: Option<Key>,
    probes: Probes,
}

/// How fine letters are drawn when they are seen `scale` times larger: in few steps, so that they
/// are not drawn anew at each moment of going nearer.
fn letters(scale: f32) -> f32 {
    if scale == 1.0 {
        return scale;
    }
    ((scale.log2() * 2.0).ceil() / 2.0).exp2()
}

impl Default for Viewport {
    fn default() -> Self {
        Viewport::new(Screen::new(Renderer::from_env(), None))
    }
}

impl Viewport {
    /// A viewport shown on `screen`.
    pub fn new(screen: Screen) -> Viewport {
        Viewport {
            screen,
            drawn: None,
            probes: Probes::default(),
        }
    }

    /// The picture of `tree` at `width` x `height` pixels, redrawn only when `revision`, the
    /// `generation` of `textures` or the size changed. `None` when the scene cannot be drawn at that size.
    pub fn picture(
        &mut self,
        ctx: &Context,
        scene: Scene,
        width: u32,
        height: u32,
        clear: Color,
    ) -> Option<egui::load::SizedTexture> {
        let Scene {
            tree,
            revision,
            textures,
            models,
            generation,
            view,
            density,
            time,
        } = scene;
        let width = width.clamp(1, MAX_SIDE.min(MAX_DIMENSION));
        let height = height.clamp(1, MAX_SIDE.min(MAX_DIMENSION));
        let finest = MAX_SIDE as f32 / width.max(height) as f32;
        let density = density.min(finest).max(1.0);
        let fine = |side: u32| ((side as f32 * density).round() as u32).max(1);
        let (across, down) = (fine(width), fine(height));
        let key = (
            revision,
            generation,
            width,
            height,
            [
                clear.r.to_bits(),
                clear.g.to_bits(),
                clear.b.to_bits(),
                clear.a.to_bits(),
                density.to_bits(),
            ],
            match view {
                View::Flat(placed) => Taken::Plane(placed),
                View::Space {
                    orbit, free, over, ..
                } => Taken::Space(orbit.stamp(), free, over),
            },
        );
        // What the probes saw since the last picture is worth another one.
        if self.probes.news() {
            self.drawn = None;
        }
        if self.drawn != Some(key) {
            let list = || {
                let mut textures = textures.clone();
                let placed = match view {
                    View::Flat(placed) => placed,
                    View::Space { .. } => None,
                };
                match placed {
                    Some(at) => {
                        let scale = at.scale * density;
                        let corner = Vec2::new(at.corner.0 * density, at.corner.1 * density);
                        textures.set_density(letters(scale));
                        build_draw_list_at(tree, &textures, time).placed(
                            at.size,
                            scale,
                            corner,
                            (across, down),
                        )
                    }
                    None => {
                        textures.set_density(density);
                        build_draw_list_at(tree, &textures, time).magnified(width, height, density)
                    }
                }
            };
            let drawn = match view {
                View::Flat(_) => {
                    let list = list();
                    let what = Subject::Flat(&list);
                    self.screen.draw(ctx, what, across, down, clear)
                }
                View::Space {
                    orbit,
                    free,
                    over,
                    when,
                } => {
                    let mut scene = view3d::prepare_with(tree, models, orbit, free);
                    scene.time = time;
                    // Whoever edits sees through the water.
                    if !free {
                        orbe_render3d::dive(tree, &mut scene);
                    }
                    self.probes.look(&mut scene, when);
                    let list = if over { list() } else { Default::default() };
                    let what = if list.items.is_empty() {
                        Subject::Space(&scene)
                    } else {
                        Subject::Both(&scene, &list)
                    };
                    self.screen.draw(ctx, what, across, down, clear)
                }
            };
            if !drawn {
                return None;
            }
            self.drawn = Some(key);
        }
        if self.probes.busy() {
            ctx.request_repaint_after(std::time::Duration::from_millis(30));
        }
        self.screen.picture()
    }

    /// Forgets the picture, so the next one is drawn whatever the revision.
    pub fn forget(&mut self) {
        self.drawn = None;
    }

    /// Whether its probes are looking around.
    #[cfg(test)]
    pub fn looking(&self) -> bool {
        self.probes.busy()
    }

    /// What the picture was last drawn for.
    #[cfg(test)]
    pub fn key(&self) -> Option<Key> {
        self.drawn
    }
}
