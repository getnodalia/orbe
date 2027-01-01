// SPDX-License-Identifier: MIT
//! Reads a scene tree into what the 3D rasteriser draws.

use crate::coat::{self, paint_paths};
use crate::csg_scene;
use crate::decal::Decal;
use crate::environment::{self, Environment};
use crate::land::Land;
use crate::light::{warmth, FarLight, Light, LightKind};
use crate::mesh::Mesh;
use crate::mist::Cloud;
use crate::model::{is_model_path, lenders, Blend, Model3d, ModelPart, Models, Skin};
use crate::probe::{self, Probe, MAX_PROBES};
use crate::projector::Projector;
use crate::reach;
use crate::scatter;
use crate::shape::{laid_out, Shape};
use crate::soft;
use crate::terrain;
use crate::water;
use crate::words;
use orbe_collision::space::{local_transform, vector};
use orbe_core::{Handle, Variant};
use orbe_gltf::{Over, Play, Root, Since};
use orbe_math::{Color, Mat4, Quat, Vec3};
use orbe_render::Texture;
use orbe_scene::{Node, SceneTree};
use orbe_tiles::grid;
use std::collections::BTreeMap;
use std::f32::consts::FRAC_PI_2;
use std::sync::Arc;

/// Most objects one scene may draw; later ones are ignored.
pub const MAX_OBJECTS: usize = 65_536;
/// How much of the world a flat `Camera3D` shows from bottom to top when it does not say.
pub const TALL: f32 = 10.0;

/// Metallic/roughness surface parameters.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Material {
    /// Base colour in linear light. Its alpha counts for a surface that is cut or see-through.
    pub albedo: Color,
    /// `0.0` for a dielectric, `1.0` for a metal.
    pub metallic: f32,
    /// `0.0` mirror-like to `1.0` fully rough.
    pub roughness: f32,
    /// Shown in its own colour, whatever the lights.
    pub unlit: bool,
    /// Light the surface gives off by itself, in linear light, added to what reaches it.
    pub emission: Color,
}

impl Default for Material {
    fn default() -> Self {
        Material {
            albedo: Color::new(0.8, 0.8, 0.8, 1.0),
            metallic: 0.0,
            roughness: 0.5,
            unlit: false,
            emission: Color::new(0.0, 0.0, 0.0, 1.0),
        }
    }
}

/// How an object turns to whoever looks.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Facing {
    /// It only turns about the vertical, so it stays standing.
    pub upright: bool,
    /// It only turns about its own up side, as a ribbon does.
    pub along: bool,
    /// How far it is turned in its own plane, in radians.
    pub turn: f32,
    /// It does not turn at all: it only keeps its size.
    pub still: bool,
    /// It is as large in the picture however far it is. How many times its own size it has been
    /// made for that, or 0 when it is not.
    pub same: f32,
}

/// How many layers there are: what lights and cameras pick things by.
pub const LAYERS: u32 = 20;

/// Every layer.
pub const ALL_LAYERS: u32 = (1 << LAYERS) - 1;

/// Whether an object is seen and whether it throws a shadow.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Casts {
    /// It throws no shadow.
    Off,
    /// It is seen and throws a shadow.
    #[default]
    On,
    /// Only its shadow is seen.
    Only,
}

/// Which lights and cameras take an object into account.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Showing {
    /// The layers it is on, one bit each.
    pub layers: u32,
    /// Its shadow.
    pub casts: Casts,
}

impl Default for Showing {
    fn default() -> Self {
        Showing {
            layers: 1,
            casts: Casts::On,
        }
    }
}

impl Showing {
    /// Whether a camera that sees the layers `mask` sees it.
    pub fn seen_by(&self, mask: u32) -> bool {
        self.layers & mask != 0 && self.casts != Casts::Only
    }

    /// Whether it throws a shadow of a light whose shadows are of the layers `mask`.
    pub fn shades(&self, mask: u32) -> bool {
        self.layers & mask != 0 && self.casts != Casts::Off
    }
}

/// One mesh placed in the world.
#[derive(Clone, Debug, PartialEq)]
pub struct Object {
    /// The geometry.
    pub mesh: Arc<Mesh>,
    /// Local to world transform.
    pub world: Mat4,
    /// The surface.
    pub material: Material,
    /// The colour picture and how the surface is cut and culled.
    pub skin: Skin,
    /// The scene node it was read from, when it came from one.
    pub source: Option<Handle<Node>>,
    /// How it turns to the camera, when it does.
    pub facing: Option<Facing>,
    /// Which lights and cameras take it into account.
    pub showing: Showing,
}

impl Object {
    /// The eight corners of the box around the mesh, in world space.
    pub fn box_corners(&self) -> [Vec3; 8] {
        let (low, high) = self.mesh.bounds();
        let at = |i: usize| {
            self.world.transform_point(Vec3::new(
                if i & 1 == 0 { low.x } else { high.x },
                if i & 2 == 0 { low.y } else { high.y },
                if i & 4 == 0 { low.z } else { high.z },
            ))
        };
        [at(0), at(1), at(2), at(3), at(4), at(5), at(6), at(7)]
    }

    /// The box around all that the object may take, once its paint has moved it as far as it does
    /// when that is known.
    pub fn reached_corners(&self) -> [Vec3; 8] {
        let corners = self.box_corners();
        let coat = self.skin.coat.as_ref().filter(|c| c.moves());
        let Some(by) = coat.map(|c| c.reach).filter(|r| *r > 0.0 && r.is_finite()) else {
            return corners;
        };
        let all = corners.iter();
        let (low, high) = all.fold((corners[0], corners[0]), |(low, high), p| {
            (
                Vec3::new(low.x.min(p.x), low.y.min(p.y), low.z.min(p.z)),
                Vec3::new(high.x.max(p.x), high.y.max(p.y), high.z.max(p.z)),
            )
        });
        let side = |bit: usize, i: usize, low: f32, high: f32| {
            if i & bit == 0 {
                low - by
            } else {
                high + by
            }
        };
        std::array::from_fn(|i| {
            Vec3::new(
                side(1, i, low.x, high.x),
                side(2, i, low.y, high.y),
                side(4, i, low.z, high.z),
            )
        })
    }
}

/// A camera that looks down its own -Z axis.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera3d {
    /// Camera to world transform.
    pub world: Mat4,
    /// Field of view from the bottom of the picture to its top, in radians.
    pub fov_y: f32,
    /// How much of the world fits from the bottom of the picture to its top, for a camera that
    /// shows things as large wherever they stand; `fov_y` is then only for the sky.
    pub tall: Option<f32>,
    /// Whether `fov_y` and `tall` are measured from side to side instead, so that what is seen to
    /// the sides stays the same whatever the shape of the picture.
    pub keep_width: bool,
    /// How far to the right and up the middle of the picture is from straight ahead, one unit away
    /// from the camera. Nothing for a flat camera.
    pub shift: [f32; 2],
    /// How far a flat camera was drawn back from where it is taken to stand, so that nothing it
    /// shows is cut. What depends on the distance is measured from there.
    pub drawn_back: f32,
    /// Distance of the near plane.
    pub near: f32,
    /// Distance of the far plane.
    pub far: f32,
    /// The layers it sees, one bit each.
    pub layers: u32,
}

impl Default for Camera3d {
    fn default() -> Self {
        Camera3d {
            world: Mat4::IDENTITY,
            fov_y: 70f32.to_radians(),
            tall: None,
            keep_width: false,
            shift: [0.0; 2],
            drawn_back: 0.0,
            near: 0.05,
            far: 4000.0,
            layers: ALL_LAYERS,
        }
    }
}

/// A 3D scene ready to paint.
#[derive(Clone, Debug, PartialEq)]
pub struct Scene3d {
    /// Everything with geometry.
    pub objects: Vec<Object>,
    /// The lights, of which the first [`crate::MAX_LIGHTS`] shine.
    pub lights: Vec<Light>,
    /// What is laid on the surfaces, the later ones over the earlier ones.
    pub decals: Vec<Decal>,
    /// The clouds, of which the nearest [`crate::MAX_CLOUDS`] show.
    pub clouds: Vec<Cloud>,
    /// The active camera; without one nothing is drawn.
    pub camera: Option<Camera3d>,
    /// Light that reaches every surface from every direction.
    pub ambient: Color,
    /// The sky, the fog and the rest of what surrounds the scene.
    pub environment: Environment,
    /// An equirectangular picture drawn in place of the sky's colours, when it shows one.
    pub panorama: Option<Arc<Texture>>,
    /// Where it is looked at from all around, for what shiny things show and the light that
    /// surfaces throw at one another. They do nothing until [`crate::Probes`] has looked.
    pub probes: Vec<Probe>,
    /// How long it has been going, in seconds, for the paints that change by themselves.
    pub time: f32,
}

impl Default for Scene3d {
    fn default() -> Self {
        Scene3d {
            objects: Vec::new(),
            lights: Vec::new(),
            decals: Vec::new(),
            clouds: Vec::new(),
            camera: None,
            ambient: Color::new(0.1, 0.1, 0.1, 1.0),
            environment: Environment::default(),
            panorama: None,
            probes: Vec::new(),
            time: 0.0,
        }
    }
}

fn number(v: &Variant) -> Option<f32> {
    let n = match v {
        Variant::Int(i) => *i as f32,
        Variant::Float(f) => *f as f32,
        _ => return None,
    };
    n.is_finite().then_some(n)
}

pub(crate) fn color(tree: &SceneTree, h: Handle<Node>, key: &str) -> Option<Color> {
    match tree.property(h, key)? {
        Variant::Color(c) if [c.r, c.g, c.b, c.a].iter().all(|x| x.is_finite()) => Some(*c),
        _ => None,
    }
}

pub(crate) fn float(tree: &SceneTree, h: Handle<Node>, key: &str) -> Option<f32> {
    tree.property(h, key).and_then(number)
}

pub(crate) fn finite(m: &Mat4) -> bool {
    m.cols.iter().flatten().all(|v| v.is_finite())
}

/// Most lights a scene is read with; [`crate::by_distance`] picks those that shine.
const MAX_READ_LIGHTS: usize = 8192;

/// All of a picture.
const WHOLE: [f32; 4] = [0.0, 0.0, 1.0, 1.0];

/// The built-in shape a node's `mesh` names.
fn shape_of(tree: &SceneTree, h: Handle<Node>) -> Option<Shape> {
    let grid = tree.node(h).is_some_and(|n| n.kind() == "GridMap");
    let kind = match tree.property(h, "mesh") {
        Some(Variant::Str(kind)) => kind.as_str(),
        // A grid map with no shape of its own is made of blocks that fill its cells.
        None if grid => {
            let size = vector(tree, h, "cell_size").unwrap_or(Vec3::new(2.0, 2.0, 2.0));
            return Some(Shape::Block(size));
        }
        _ => return None,
    };
    let radius = float(tree, h, "radius").unwrap_or(0.5);
    let height = float(tree, h, "height").unwrap_or(2.0);
    Some(match kind {
        "cube" | "box" => Shape::Block(vector(tree, h, "size").unwrap_or(Vec3::ONE)),
        "plane" => {
            let size = vector(tree, h, "size").unwrap_or(Vec3::new(1.0, 0.0, 1.0));
            Shape::Plane(size.x, size.z)
        }
        "quad" => {
            let size = vector(tree, h, "size").unwrap_or(Vec3::ONE);
            Shape::Rectangle(size.x, size.y, WHOLE)
        }
        "sphere" => Shape::Ball(radius),
        "capsule" => Shape::Capsule(radius, height),
        "cylinder" => {
            let top = float(tree, h, "top_radius").unwrap_or(radius);
            Shape::Cylinder(top, radius, height)
        }
        "cone" => Shape::Cylinder(0.0, radius, height),
        "ring" => Shape::Ring(
            float(tree, h, "inner_radius").unwrap_or(0.5),
            float(tree, h, "outer_radius").unwrap_or(1.0),
        ),
        "prism" => Shape::Prism(
            vector(tree, h, "size").unwrap_or(Vec3::ONE),
            float(tree, h, "ridge").unwrap_or(0.5),
        ),
        _ => return None,
    })
}

/// The built-in shape a node's `mesh` names, as triangles.
pub(crate) fn mesh_of(tree: &SceneTree, h: Handle<Node>) -> Option<Arc<Mesh>> {
    shape_of(tree, h)?.mesh()
}

/// How much of the world a `Camera3D` shows from bottom to top when its `projection` is flat (1).
fn tall_of(tree: &SceneTree, h: Handle<Node>) -> Option<f32> {
    let flat = float(tree, h, "projection").is_some_and(|p| p == 1.0);
    let size = float(tree, h, "size").filter(|s| *s > 0.0);
    flat.then(|| size.unwrap_or(TALL))
}

/// What a `Camera3D` that stands at `world` sees the scene through.
pub fn camera_of(tree: &SceneTree, h: Handle<Node>, world: Mat4) -> Camera3d {
    let d = Camera3d::default();
    let mut fov_y = float(tree, h, "fov")
        .filter(|f| *f > 1.0 && *f < 179.0)
        .map_or(d.fov_y, f32::to_radians);
    let near = float(tree, h, "near")
        .filter(|n| *n > 0.0)
        .unwrap_or(d.near);
    let far = float(tree, h, "far")
        .filter(|f| *f > near)
        .unwrap_or(d.far.max(near * 2.0));
    let mut shift = [0.0; 2];
    if float(tree, h, "projection") == Some(OFF_CENTRE) {
        // Both are told as they are on the near plane.
        if let Some(Variant::Vec2(off)) = tree.property(h, "frustum_offset") {
            shift = [off.x, off.y].map(|v| if v.is_finite() { v / near } else { 0.0 });
        }
        if let Some(size) = float(tree, h, "size").filter(|s| *s > 0.0 && s.is_finite()) {
            fov_y = (2.0 * (size / near / 2.0).atan()).clamp(0.001, 179f32.to_radians());
        }
    }
    let moved = |key| float(tree, h, key).filter(|v| v.is_finite()).unwrap_or(0.0);
    let aside = Vec3::new(moved("h_offset"), moved("v_offset"), 0.0);
    Camera3d {
        world: world * Mat4::from_translation(aside),
        fov_y,
        tall: tall_of(tree, h),
        keep_width: float(tree, h, "keep_aspect") == Some(0.0),
        shift,
        drawn_back: 0.0,
        near,
        far,
        layers: layers(tree, h, "cull_mask", ALL_LAYERS),
    }
}

/// The `projection` of a camera whose picture is not straight ahead of it.
const OFF_CENTRE: f32 = 2.0;

/// The order to draw the objects of a scene in: those that hide what is behind them as they come,
/// and then the see-through ones, from the farthest to the nearest.
pub fn drawing_order(scene: &Scene3d) -> Vec<usize> {
    let (mut first, mut last, mut small) = (Vec::new(), Vec::new(), Vec::new());
    let eye = scene.camera.as_ref().map(|c| c.world);
    let ahead = eye.map_or(Vec3::Z, |w| w.transform_vector(-Vec3::Z));
    let from = eye.map_or(Vec3::ZERO, |w| w.transform_point(Vec3::ZERO));
    for (i, object) in scene.objects.iter().enumerate() {
        if object.skin.see_through() {
            let [low, .., high] = object.box_corners();
            let away = ((low + high) * 0.5 - from).dot(ahead);
            last.push(((object.skin.over, object.skin.turn), away, i));
        } else if object.skin.passing {
            let [low, .., high] = object.box_corners();
            small.push((((low + high) * 0.5 - from).dot(ahead), i));
        } else {
            first.push(i);
        }
    }
    // Plants hide each other and the ground, so the nearest go first and little is drawn in vain.
    small.sort_by(|a, b| a.0.total_cmp(&b.0));
    first.splice(0..0, small.into_iter().map(|(_, i)| i));
    last.sort_by(|a, b| a.0.cmp(&b.0).then(b.1.total_cmp(&a.1)));
    first.extend(last.into_iter().map(|(.., i)| i));
    first
}

/// The surface a node's own properties describe.
pub(crate) fn surface_of(tree: &SceneTree, h: Handle<Node>) -> Material {
    let d = Material::default();
    Material {
        albedo: color(tree, h, "albedo").unwrap_or(d.albedo),
        metallic: float(tree, h, "metallic")
            .unwrap_or(d.metallic)
            .clamp(0.0, 1.0),
        roughness: float(tree, h, "roughness")
            .unwrap_or(d.roughness)
            .clamp(0.0, 1.0),
        unlit: is_on(tree, h, "unlit"),
        emission: glow(tree, h),
    }
}

pub(crate) fn is_on(tree: &SceneTree, h: Handle<Node>, key: &str) -> bool {
    matches!(tree.property(h, key), Some(Variant::Bool(true)))
}

/// What the `alpha_mode` of a node says of its alpha: how it is blended and where it is cut
/// (`alpha_cutoff`). When it says nothing the surface is see-through if `clear` says so.
pub(crate) fn alpha_of(tree: &SceneTree, h: Handle<Node>, clear: bool) -> (Blend, Option<f32>) {
    match string_of(tree, h, "alpha_mode") {
        Some("opaque") => (Blend::Opaque, None),
        Some("cut") => {
            let least = float(tree, h, "alpha_cutoff").unwrap_or(0.5);
            (Blend::Opaque, Some(least.clamp(0.0, 1.0)))
        }
        Some("mix") => (Blend::Mix, None),
        Some("add") => (Blend::Add, None),
        _ if clear => (Blend::Mix, None),
        _ => (Blend::Opaque, None),
    }
}

/// How far from what is solid the see-through surface of a node begins to fade.
pub(crate) fn soft_of(tree: &SceneTree, h: Handle<Node>) -> f32 {
    float(tree, h, "soft_distance").unwrap_or(0.0).max(0.0)
}

/// The layers a property names, or `usual` when it is not set.
pub(crate) fn layers(tree: &SceneTree, h: Handle<Node>, key: &str, usual: u32) -> u32 {
    match tree.property(h, key) {
        Some(Variant::Int(set)) => (*set & i64::from(ALL_LAYERS)) as u32,
        _ => usual,
    }
}

/// Which lights and cameras take what a node draws into account.
pub(crate) fn showing(tree: &SceneTree, h: Handle<Node>) -> Showing {
    Showing {
        layers: layers(tree, h, "layers", 1),
        // Shadows are always of both sides, so 1 and 2 are the same.
        casts: match tree.property(h, "cast_shadow") {
            Some(Variant::Int(0)) => Casts::Off,
            Some(Variant::Int(3)) => Casts::Only,
            // Words are there to be read: they only throw one when told to.
            None if tree.node(h).is_some_and(|n| n.kind() == "Label3D") => Casts::Off,
            _ => Casts::On,
        },
    }
}

/// Fades objects by the `transparency` of their node: 0 as they are, 1 not seen at all.
pub(crate) fn fade(tree: &SceneTree, h: Handle<Node>, objects: &mut [Object]) {
    let left = 1.0
        - float(tree, h, "transparency")
            .unwrap_or(0.0)
            .clamp(0.0, 1.0);
    if left < 1.0 {
        for object in objects {
            thin(object, left);
        }
    }
}

/// Makes an object see-through, with only `left` of it there.
pub(crate) fn thin(object: &mut Object, left: f32) {
    match &mut object.skin.coat {
        // A paint may say how much there is, so it is faded after it.
        Some(coat) => Arc::make_mut(coat).left *= left,
        None => object.material.albedo.a *= left,
    }
    object.skin.cutoff = object.skin.cutoff.map(|c| c * left);
    if !object.skin.see_through() {
        object.skin.blend = Blend::Mix;
    }
}

/// Whether a CSG node is part of the solid of the node above it.
fn inside_csg(tree: &SceneTree, h: Handle<Node>) -> bool {
    tree.node(h)
        .and_then(|n| n.parent())
        .and_then(|p| tree.node(p))
        .is_some_and(|n| csg_scene::is_csg(n.kind()))
}

/// The light a light node shines, along its -Z axis and from its place.
fn light_of(
    tree: &SceneTree,
    h: Handle<Node>,
    kind: &str,
    world: &Mat4,
    models: &Models,
) -> Option<Light> {
    let z = Vec3::new(world.cols[2][0], world.cols[2][1], world.cols[2][2]);
    let position = world.transform_point(Vec3::ZERO);
    let side = |v: Vec3| world.transform_point(v) - position;
    let or = |key: &str, d: f32| float(tree, h, key).unwrap_or(d);
    let kind = match kind {
        "OmniLight3D" => LightKind::Point {
            position,
            range: Some(or("omni_range", 5.0)).filter(|r| *r > 0.0)?,
            attenuation: or("omni_attenuation", 1.0),
        },
        "SpotLight3D" => LightKind::Spot {
            position,
            direction: (-z).normalized()?,
            range: Some(or("spot_range", 5.0)).filter(|r| *r > 0.0)?,
            attenuation: or("spot_attenuation", 1.0),
            angle: or("spot_angle", 45.0).to_radians(),
            angle_attenuation: or("spot_angle_attenuation", 1.0),
        },
        "AreaLight3D" => {
            let (w, h) = match tree.property(h, "area_size") {
                Some(Variant::Vec2(v)) if v.is_finite() => (v.x.abs(), v.y.abs()),
                _ => (1.0, 1.0),
            };
            let (right, up) = (side(Vec3::X) * (w * 0.5), side(Vec3::Y) * (h * 0.5));
            LightKind::Area {
                position,
                right,
                up,
                range: Some(or("area_range", 5.0)).filter(|r| *r > 0.0)?,
                attenuation: or("area_attenuation", 1.0),
            }
        }
        _ => LightKind::Directional {
            direction: (-z).normalized()?,
        },
    };
    // A rectangle gives off the same light whatever its size, unless told otherwise.
    let spread = tree.property(h, "area_normalize_energy") != Some(&Variant::Bool(false));
    let over = match kind {
        LightKind::Area { right, up, .. } if spread => {
            (4.0 * right.length() * up.length()).max(1e-6)
        }
        _ => 1.0,
    };
    let mut color = color(tree, h, "color").unwrap_or(Color::new(1.0, 1.0, 1.0, 1.0));
    if let Some(kelvin) = float(tree, h, "light_temperature") {
        let [r, g, b] = warmth(kelvin);
        color = Color::new(color.r * r, color.g * g, color.b * b, color.a);
    }
    let sign = if is_on(tree, h, "light_negative") {
        -1.0
    } else {
        1.0
    };
    Some(Light {
        kind,
        color,
        energy: sign * or("energy", 1.0).max(0.0) / over,
        shine: or("light_specular", 1.0),
        darkness: or("shadow_opacity", 1.0),
        mist: or("light_volumetric_fog_energy", 1.0),
        shadows: matches!(
            tree.property(h, "shadow_enabled"),
            Some(Variant::Bool(true))
        ),
        blur: or("shadow_blur", 1.0),
        layers: layers(tree, h, "light_cull_mask", ALL_LAYERS),
        casters: layers(tree, h, "shadow_caster_mask", ALL_LAYERS),
        projector: named(tree, h, "light_projector", models)
            .and_then(Model3d::picture_slide)
            .map(|slide| Projector {
                slide,
                right: side(Vec3::X),
                up: side(Vec3::Y),
            }),
        far: is_on(tree, h, "distance_fade_enabled").then(|| FarLight {
            begin: or("distance_fade_begin", 40.0),
            over: or("distance_fade_length", 10.0),
            shadow: or("distance_fade_shadow", 50.0),
        }),
    })
}

/// The model file a node's `mesh` names, if it names one.
fn model_of(tree: &SceneTree, h: Handle<Node>) -> Option<&str> {
    match tree.property(h, "mesh") {
        Some(Variant::Str(s)) if is_model_path(s) => Some(s),
        _ => None,
    }
}

/// What the node `h` at `world` draws from its `mesh`: a built-in shape, or every part of a model.
pub(crate) fn drawn(
    tree: &SceneTree,
    h: Handle<Node>,
    world: Mat4,
    models: &Models,
    land: &Land,
) -> Vec<Object> {
    let mut out = bare(tree, h, world, models, land);
    coat::wear(tree, h, models, &mut out);
    out
}

/// [`drawn`] without the paint of the node.
fn bare(
    tree: &SceneTree,
    h: Handle<Node>,
    world: Mat4,
    models: &Models,
    land: &Land,
) -> Vec<Object> {
    let Some(path) = model_of(tree, h) else {
        return shape_of(tree, h)
            .and_then(|shape| shape.tiled(tiling(tree, h)))
            .map(|mesh| Object {
                mesh,
                world,
                material: surface_of(tree, h),
                skin: pictures(tree, h, models),
                source: Some(h),
                facing: None,
                showing: Showing::default(),
            })
            .into_iter()
            .collect();
    };
    let model = models.get(path);
    let parts = model.map_or(&[][..], |m| &m.parts);
    let pose = model.and_then(|m| pose_of(tree, h, (m, models), land));
    parts
        .iter()
        .take(MAX_OBJECTS)
        .map(|part| {
            let (mesh, world) = match &pose {
                Some(pose) => pose.place(part, world),
                None => (Arc::clone(&part.mesh), world),
            };
            Object {
                mesh,
                world,
                material: part.material,
                skin: part.skin.clone(),
                source: Some(h),
                facing: None,
                showing: Showing::default(),
            }
        })
        .collect()
}

/// Where a `BoneAttachment3D` sits: on the bone `bone_name` (or node number `bone_idx`) of the
/// model its parent draws, in the pose the parent is in. `None` for any other node, and when
/// there is no such bone, so the node keeps its own transform.
pub(crate) fn bone_place(
    tree: &SceneTree,
    h: Handle<Node>,
    models: &Models,
    land: &Land,
) -> Option<Mat4> {
    let node = tree.node(h)?;
    if node.kind() != "BoneAttachment3D" {
        return None;
    }
    let parent = node.parent()?;
    let model = models.get(model_of(tree, parent)?)?;
    let bone = match tree.property(h, "bone_name") {
        Some(Variant::Str(name)) if !name.is_empty() => model.rig.node_named(name)?,
        _ => match tree.property(h, "bone_idx") {
            Some(Variant::Int(i)) => usize::try_from(*i).ok()?,
            _ => return None,
        },
    };
    let worlds = pose_of(tree, parent, (model, models), land)
        .map_or_else(|| model.rig.rest_worlds(), |pose| pose.worlds);
    worlds.get(bone).copied()
}

/// The places a `MultiMeshInstance3D` draws its mesh at: the finite `vec3`s of its `instances`.
fn places(tree: &SceneTree, h: Handle<Node>) -> impl Iterator<Item = Vec3> + '_ {
    let list = match tree.property(h, "instances") {
        Some(Variant::Array(list)) => list.as_slice(),
        _ => &[],
    };
    list.iter().filter_map(|v| match v {
        Variant::Vec3(p) if p.is_finite() => Some(*p),
        _ => None,
    })
}

/// What `make` gives for the piece of each filled cell of the grid `h`, made once for each piece,
/// with the place and the turn of the cell. Cells whose piece is not in the scene are left out.
fn in_cells<'a, T: 'a>(
    tree: &'a SceneTree,
    h: Handle<Node>,
    make: impl Fn(Handle<Node>, Mat4) -> T + 'a,
) -> impl Iterator<Item = (Mat4, Arc<T>)> + 'a {
    let size = grid::cell_size(tree, h);
    let mut made: BTreeMap<&str, Option<Arc<T>>> = BTreeMap::new();
    grid::filled(tree, h).filter_map(move |(cell, name, turns)| {
        let piece = made.entry(name).or_insert_with(|| {
            if name.is_empty() {
                return Some(Arc::new(make(h, Mat4::IDENTITY)));
            }
            let piece = tree
                .child_named(h, name)
                .filter(|&c| grid::is_piece(tree, c))?;
            Some(Arc::new(make(piece, local_transform(tree, piece))))
        });
        let place = Mat4::from_translation(grid::middle(cell, size));
        let turn = match turns {
            0 => Mat4::IDENTITY,
            n => Quat::from_axis_angle(Vec3::Y, f32::from(n) * std::f32::consts::FRAC_PI_2)
                .map_or(Mat4::IDENTITY, Mat4::from_quat),
        };
        Some((place * turn, Arc::clone(piece.as_ref()?)))
    })
}

/// What `piece` draws at the middle of a cell of its grid, which may be the piece itself: a grid's
/// own mesh is its first piece.
pub fn piece_objects(tree: &SceneTree, piece: Handle<Node>, models: &Models) -> Vec<Object> {
    let place = if grid::is_piece(tree, piece) {
        local_transform(tree, piece)
    } else {
        Mat4::IDENTITY
    };
    drawn(tree, piece, place, models, &Land::default())
}

/// The picture a node shows, if it names one.
fn picture_of(tree: &SceneTree, h: Handle<Node>) -> Option<&str> {
    string_of(tree, h, "texture")
}

/// A property that holds a path or a name, when it is not empty.
pub(crate) fn string_of<'t>(tree: &'t SceneTree, h: Handle<Node>, key: &str) -> Option<&'t str> {
    match tree.property(h, key) {
        Some(Variant::Str(s)) if !s.is_empty() => Some(s),
        _ => None,
    }
}

/// A picture a property of `h` names, once it has been read.
pub(crate) fn named<'m>(
    tree: &SceneTree,
    h: Handle<Node>,
    key: &str,
    models: &'m Models,
) -> Option<&'m Model3d> {
    match tree.property(h, key) {
        Some(Variant::Str(s)) if !s.is_empty() => models.get(s),
        _ => None,
    }
}

/// What is laid on a built-in shape: its `texture` and its `normal_map`, and how its alpha counts.
pub(crate) fn pictures(tree: &SceneTree, h: Handle<Node>, models: &Models) -> Skin {
    let clear = color(tree, h, "albedo").is_some_and(|c| c.a < 1.0);
    let (blend, cutoff) = alpha_of(tree, h, clear);
    Skin {
        blend,
        cutoff,
        soft: soft_of(tree, h),
        double_sided: is_on(tree, h, "double_sided"),
        texture: named(tree, h, "texture", models)
            .and_then(Model3d::picture_texture)
            .cloned(),
        normal: named(tree, h, "normal_map", models)
            .and_then(Model3d::picture_data)
            .map(|map| (map, 1.0)),
        ..Skin::default()
    }
}

/// The `uv_scale` and `uv_offset` of a node, when they move its pictures at all.
fn tiling(tree: &SceneTree, h: Handle<Node>) -> Option<([f32; 2], [f32; 2])> {
    let read = |key, none: f32| match tree.property(h, key) {
        Some(Variant::Vec2(v)) if v.is_finite() => [v.x, v.y],
        _ => [none, none],
    };
    let both = (read("uv_scale", 1.0), read("uv_offset", 0.0));
    (both != ([1.0, 1.0], [0.0, 0.0])).then_some(both)
}

/// How the `billboard` of a node turns it: fully (1), or only about the vertical (2).
pub(crate) fn facing(tree: &SceneTree, h: Handle<Node>) -> Option<Facing> {
    let same = is_on(tree, h, "fixed_size");
    let (still, upright) = match tree.property(h, "billboard") {
        Some(Variant::Int(1)) => (false, false),
        Some(Variant::Int(2)) => (false, true),
        _ if same => (true, false),
        _ => return None,
    };
    Some(Facing {
        upright,
        still,
        same: if same { 1.0 } else { 0.0 },
        ..Facing::default()
    })
}

/// The rectangle a `Sprite3D` draws: the frame of its picture it shows, at its size.
fn sprite(tree: &SceneTree, node: Handle<Node>, model: &Model3d, world: Mat4) -> Option<Object> {
    let part = model.parts.first()?;
    let texture = part.skin.texture.as_ref()?;
    let cells = |key| {
        float(tree, node, key)
            .unwrap_or(1.0)
            .clamp(1.0, 4096.0)
            .floor()
    };
    let (across, down) = (cells("hframes"), cells("vframes"));
    let frame = float(tree, node, "frame")
        .unwrap_or(0.0)
        .clamp(0.0, across * down - 1.0)
        .floor();
    let (w, h) = (texture.width() as f32, texture.height() as f32);
    // A shot of a run may be a rectangle of its picture instead of a cell of a sheet.
    let region = matches!(
        tree.property(node, "region_enabled"),
        Some(Variant::Bool(true))
    )
    .then(|| {
        tree.property(node, "region_rect")
            .and_then(Variant::as_rect)
    })
    .flatten()
    .filter(|r| r[2] > 0.0 && r[3] > 0.0);
    let mesh = if let Some([x, y, wide, tall]) = region {
        let part = [x / w, y / h, (x + wide) / w, (y + tall) / h].map(|v| v.clamp(0.0, 1.0));
        Shape::Rectangle(wide, tall, part).mesh()?
    } else if across > 1.0 || down > 1.0 {
        let (column, row) = (frame % across, (frame / across).floor());
        let part = [
            column / across,
            row / down,
            (column + 1.0) / across,
            (row + 1.0) / down,
        ];
        Shape::Rectangle(w / across, h / down, part).mesh()?
    } else {
        Arc::clone(&part.mesh)
    };
    let size = float(tree, node, "pixel_size")
        .filter(|s| *s > 0.0)
        .unwrap_or(0.01);
    let mesh = laid(tree, node, mesh)?;
    // Which way its front looks.
    let world = match tree.property(node, "axis") {
        Some(Variant::Int(0)) => world * turned(Vec3::Y, FRAC_PI_2),
        Some(Variant::Int(1)) => world * turned(Vec3::X, -FRAC_PI_2),
        _ => world,
    };
    // Its soft edges blend unless it asks to be cut, which `alpha_cut` does with 1 and more.
    let (blend, cutoff) = if float(tree, node, "alpha_cut").is_some_and(|cut| cut >= 1.0) {
        let least = float(tree, node, "alpha_scissor_threshold").unwrap_or(0.5);
        (Blend::Opaque, Some(least.clamp(0.0, 1.0)))
    } else {
        (Blend::Mix, None)
    };
    Some(Object {
        mesh,
        world: world * Mat4::from_scale(Vec3::new(size, size, size)),
        material: Material {
            albedo: color(tree, node, "modulate").unwrap_or(part.material.albedo),
            unlit: !is_on(tree, node, "shaded"),
            ..part.material
        },
        skin: words::over(
            tree,
            node,
            Skin {
                blend,
                cutoff,
                soft: soft_of(tree, node),
                double_sided: !matches!(
                    tree.property(node, "double_sided"),
                    Some(Variant::Bool(false))
                ),
                ..part.skin.clone()
            },
        ),
        source: Some(node),
        facing: facing(tree, node),
        showing: Showing::default(),
    })
}

fn turned(axis: Vec3, by: f32) -> Mat4 {
    Quat::from_axis_angle(axis, by).map_or(Mat4::IDENTITY, Mat4::from_quat)
}

/// The rectangle of a sprite turned over (`flip_h`, `flip_v`) and moved (`offset`, `centered`) as
/// its node says.
fn laid(tree: &SceneTree, h: Handle<Node>, mesh: Arc<Mesh>) -> Option<Arc<Mesh>> {
    let (across, down) = (is_on(tree, h, "flip_h"), is_on(tree, h, "flip_v"));
    let mut by = match tree.property(h, "offset") {
        Some(Variant::Vec2(v)) if v.is_finite() => Vec3::new(v.x, v.y, 0.0),
        _ => Vec3::ZERO,
    };
    if matches!(tree.property(h, "centered"), Some(Variant::Bool(false))) {
        by = by - mesh.bounds().0;
    }
    if !across && !down && by == Vec3::ZERO {
        return Some(mesh);
    }
    let (low, high) = (mesh.uvs().iter()).fold(([f32::MAX; 2], [f32::MIN; 2]), |(l, h), uv| {
        let [u, v] = *uv;
        ([l[0].min(u), l[1].min(v)], [h[0].max(u), h[1].max(v)])
    });
    let uvs = mesh.uvs().iter().map(|&[u, v]| {
        let u = if across { low[0] + high[0] - u } else { u };
        [u, if down { low[1] + high[1] - v } else { v }]
    });
    let moved = mesh.positions().iter().map(|p| *p + by).collect();
    Mesh::new(moved, mesh.normals().to_vec(), mesh.indices().to_vec())
        .and_then(|m| m.with_uvs(uvs.collect()))
        .ok()
        .map(Arc::new)
}

/// What a mesh gives off: its `emission` colour times `emission_energy`.
fn glow(tree: &SceneTree, h: Handle<Node>) -> Color {
    let Some(c) = color(tree, h, "emission") else {
        return Material::default().emission;
    };
    let energy = float(tree, h, "emission_energy")
        .unwrap_or(1.0)
        .clamp(0.0, 16.0);
    Color::new(c.r * energy, c.g * energy, c.b * energy, 1.0)
}

/// A moment of a model's animation.
struct Pose {
    /// Where the nodes are.
    worlds: Vec<Mat4>,
    /// How far each has moved from rest.
    moved: Vec<Mat4>,
    /// The shape key weights the clip sets, by node.
    weights: Vec<(usize, Vec<f32>)>,
    /// The weights the node's `shape_weights` sets for every shaped part, over the clip's.
    set: Option<Vec<f32>>,
}

impl Pose {
    /// The mesh and the place of `part`, in a node placed at `world`.
    fn place(&self, part: &ModelPart, world: Mat4) -> (Arc<Mesh>, Mat4) {
        let remade = |positions, normals| {
            Mesh::new(positions, normals, part.mesh.indices().to_vec())
                .and_then(|m| m.with_uvs(part.mesh.uvs().to_vec()))
                .map_or_else(|_| Arc::clone(&part.mesh), Arc::new)
        };
        let reshaped = part.shapes.as_ref().and_then(|shapes| {
            if let Some(weights) = &self.set {
                return Some(shapes.apply(weights));
            }
            let node = shapes.node?;
            let (_, weights) = self.weights.iter().find(|(n, _)| *n == node)?;
            Some(shapes.apply(weights))
        });
        if let Some(bones) = &part.bones {
            let (positions, normals) = match reshaped {
                Some((positions, normals)) => bones.apply_to(&self.worlds, &positions, &normals),
                // A skinned part with shape keys the clip leaves alone keeps the file's weights.
                None => match &part.shapes {
                    Some(shapes) => {
                        let (positions, normals) = shapes.apply(&shapes.weights);
                        bones.apply_to(&self.worlds, &positions, &normals)
                    }
                    None => bones.apply(&self.worlds),
                },
            };
            return (remade(positions, normals), world);
        }
        let moved = part.node.and_then(|n| self.moved.get(n));
        (
            reshaped.map_or_else(
                || Arc::clone(&part.mesh),
                |(positions, normals)| remade(positions, normals),
            ),
            moved.map_or(world, |moved| world * *moved),
        )
    }
}

/// The pose the node asks for: `model_animation` names the clip, `model_time` says when, and
/// `model_loop` (on by default) whether it starts again. `model_mix` is mixed into it by
/// `model_mix_amount`, or several are as the list `model_mixes` says, and `model_over` moves what hangs from the bone `model_over_from` on top.
/// The way `model_root` goes over the ground is left out, as it is the node that goes it.
/// `shape_weights` sets the shape keys, with or without a clip.
/// The nodes under it that move its bones have the last word.
fn pose_of(
    tree: &SceneTree,
    h: Handle<Node>,
    (model, models): (&Model3d, &Models),
    land: &Land,
) -> Option<Pose> {
    let set = shape_weights(tree, h);
    let text = |key: &str| string_of(tree, h, key).unwrap_or("");
    let number = |key: &str, or: f32| float(tree, h, key).unwrap_or(or);
    let looping = !matches!(tree.property(h, "model_loop"), Some(Variant::Bool(false)));
    let mixes = |list: &str, one: &str, amount: &str| match tree.property(h, list) {
        Some(Variant::Array(all)) if !all.is_empty() => mixes_of(all),
        _ => vec![(text(one), number(amount, 0.0))],
    };
    let mixed = mixes("model_mixes", "model_mix", "model_mix_amount");
    let mixed_before = mixes("model_from_mixes", "model_from_mix", "model_from_amount");
    let now = Play {
        name: text("model_animation"),
        time: number("model_time", 0.0),
        looping,
        with: &mixed,
    };
    let before = Play {
        name: text("model_from"),
        time: number("model_from_time", 0.0),
        looping,
        with: &mixed_before,
    };
    let fade = number("model_fade", 1.0);
    let over = over_of(tree, h, model);
    let root = string_of(tree, h, "model_root").map(|name| Root {
        name,
        turns: matches!(
            tree.property(h, "model_root_turns"),
            Some(Variant::Bool(true))
        ),
    });
    let before = (fade < 1.0).then_some((&before, fade));
    let look = model.rig.look(&now, before, over.as_ref(), root.as_ref());
    let (animated, weights) = match look {
        Some(look) => (Some(look.worlds), look.weights),
        None => (None, Vec::new()),
    };
    let reached = reach::pose(tree, h, (model, models), land, || {
        animated.clone().unwrap_or_else(|| model.rig.rest_worlds())
    });
    let (worlds, moved) = match reached.or(animated) {
        Some(worlds) => (worlds.clone(), model.rig.moved_from(worlds)),
        None if set.is_some() => (model.rig.rest_worlds(), Vec::new()),
        None => return None,
    };
    Some(Pose {
        worlds,
        moved,
        weights,
        set,
    })
}

/// The most animations that are mixed into another.
const MAX_MIXES: usize = 64;

/// The animations a list says are mixed in, each `[name, share]`.
fn mixes_of(all: &[Variant]) -> Vec<(&str, f32)> {
    all.iter()
        .take(MAX_MIXES)
        .filter_map(|v| match v {
            Variant::Array(pair) => match pair.as_slice() {
                [Variant::Str(name), Variant::Float(share)] => Some((name.as_str(), *share as f32)),
                _ => None,
            },
            _ => None,
        })
        .collect()
}

/// The clip a node plays on top, coming in and, when it does not repeat, going out over
/// `model_over_fade` seconds.
fn over_of<'a>(tree: &'a SceneTree, h: Handle<Node>, model: &Model3d) -> Option<Over<'a>> {
    let name = string_of(tree, h, "model_over")?;
    let clip = model.rig.clip(name)?;
    let looping = matches!(
        tree.property(h, "model_over_loop"),
        Some(Variant::Bool(true))
    );
    let number = |key: &str, or: f32| float(tree, h, key).unwrap_or(or);
    let time = number("model_over_time", 0.0);
    let fade = number("model_over_fade", 0.15);
    let mut weight = number("model_over_amount", 1.0);
    if fade > 0.0 {
        let left = if looping {
            f32::MAX
        } else {
            clip.duration - time
        };
        weight *= (time.min(left) / fade).clamp(0.0, 1.0);
    }
    Some(Over {
        name,
        time,
        looping,
        weight,
        from: string_of(tree, h, "model_over_from"),
        adds: match string_of(tree, h, "model_over_adds") {
            Some("start") => Some(Since::Start),
            Some("rest") => Some(Since::Rest),
            _ => None,
        },
    })
}

/// The numbers of a node's `shape_weights`, when it has any.
fn shape_weights(tree: &SceneTree, h: Handle<Node>) -> Option<Vec<f32>> {
    let Some(Variant::Array(items)) = tree.property(h, "shape_weights") else {
        return None;
    };
    let weights: Vec<f32> = items
        .iter()
        .take(orbe_gltf::MAX_SHAPES)
        .map(|v| match v {
            Variant::Float(f) => *f as f32,
            Variant::Int(i) => *i as f32,
            _ => 0.0,
        })
        .collect();
    (!weights.is_empty()).then_some(weights)
}

/// The model files the scene's meshes name, each once.
pub fn model_paths(tree: &SceneTree) -> std::collections::BTreeSet<&str> {
    let mut shots = std::collections::BTreeSet::new();
    let mut paths: std::collections::BTreeSet<&str> = tree
        .subtree(tree.root())
        .into_iter()
        .flat_map(|h| match tree.node(h).map(|n| n.kind()) {
            // A model brings its own pictures; a built-in shape wears those the node names.
            Some("MeshInstance3D" | "MultiMeshInstance3D" | "GridMap" | soft::KIND) => {
                match model_of(tree, h) {
                    Some(model) => [Some(model), None],
                    None => [picture_of(tree, h), string_of(tree, h, "normal_map")],
                }
            }
            Some("Sprite3D" | orbe_particles::KIND_3D | orbe_particles::GPU_KIND_3D) => {
                [picture_of(tree, h), None]
            }
            Some("WorldEnvironment") => [string_of(tree, h, "sky_panorama"), None],
            Some("Decal") => {
                let all = ["albedo", "normal", "orm", "emission"];
                shots.extend(
                    all.iter()
                        .filter_map(|part| string_of(tree, h, &format!("texture_{part}"))),
                );
                [None, None]
            }
            Some("OmniLight3D" | "SpotLight3D") => [string_of(tree, h, "light_projector"), None],
            Some(terrain::KIND) => {
                shots.extend(terrain::picture_paths(tree, h));
                [None, None]
            }
            // The shot it shows now and those it may change to.
            Some("AnimatedSprite3D") => {
                shots.extend(orbe_render::picture_paths(tree, h));
                [None, None]
            }
            Some("CSGMesh3D") if model_of(tree, h).is_some() => [model_of(tree, h), None],
            Some(kind) if csg_scene::is_csg(kind) => {
                [picture_of(tree, h), string_of(tree, h, "normal_map")]
            }
            _ => [None, None],
        })
        .flatten()
        .collect();
    paths.append(&mut shots);
    let lent = tree.subtree(tree.root()).into_iter();
    paths.extend(lent.filter_map(|h| lenders(tree, h)).flat_map(|(_, l)| l));
    let all = tree.subtree(tree.root()).into_iter();
    paths.extend(all.flat_map(|h| paint_paths(tree, h)));
    paths
}

/// Most triangles [`node_triangles`] hands out.
const MAX_GRID_TRIANGLES: usize = 500_000;

/// The triangles a node draws, in the node's own space and at rest: what a solid of the
/// same shape is made of. Empty for a node that draws nothing.
pub fn node_triangles(tree: &SceneTree, h: Handle<Node>, models: &Models) -> Vec<[Vec3; 3]> {
    if tree.node(h).is_some_and(|n| n.kind() == terrain::KIND) {
        return terrain::triangles(tree, h);
    }
    if tree.node(h).is_some_and(|n| n.kind() == orbe_land::WATER) {
        return water::triangles(tree, h);
    }
    if tree.node(h).is_some_and(|n| n.kind() == grid::KIND) {
        // A grid's triangles are those of the piece in every cell.
        return in_cells(tree, h, |piece, place| {
            let own = own_triangles(tree, piece, models).into_iter();
            own.map(|t| t.map(|p| place.transform_point(p)))
                .collect::<Vec<_>>()
        })
        .flat_map(|(place, own)| {
            let moved = |t: &[Vec3; 3]| t.map(|p| place.transform_point(p));
            own.iter().map(moved).collect::<Vec<_>>()
        })
        .take(MAX_GRID_TRIANGLES)
        .collect();
    }
    own_triangles(tree, h, models)
}

/// The triangles of the mesh the node names, once.
fn own_triangles(tree: &SceneTree, h: Handle<Node>, models: &Models) -> Vec<[Vec3; 3]> {
    let kind = tree.node(h).map_or("", |n| n.kind());
    let meshes: Vec<Arc<Mesh>> = if csg_scene::is_csg(kind) {
        let solid = csg_scene::parts(tree, h, models).into_iter();
        solid.map(|part| part.mesh).collect()
    } else {
        match model_of(tree, h) {
            Some(path) => models
                .get(path)
                .map_or(&[][..], |m| &m.parts)
                .iter()
                .map(|part| Arc::clone(&part.mesh))
                .collect(),
            None => mesh_of(tree, h).into_iter().collect(),
        }
    };
    if kind == soft::KIND {
        return soft::body(tree, h, meshes);
    }
    meshes
        .iter()
        .flat_map(|mesh| soft::triangles(mesh))
        .take(MAX_GRID_TRIANGLES)
        .collect()
}

/// Reads `tree` into a [`Scene3d`]. Hidden nodes hide their children; nodes whose transform is not
/// a finite number are skipped. The root's `ambient` colour property sets the ambient light.
pub fn build_scene3d(tree: &SceneTree) -> Scene3d {
    build_scene3d_with(tree, &Models::default())
}

/// [`build_scene3d`] for a scene whose meshes may be model files: a `mesh` naming a `.glb` or
/// `.gltf` file draws every part of that model from `models`, with the model's own materials.
/// A model that is not in `models` draws nothing.
///
/// What a `Scatter3D` sows depends on where it is seen from, so it is not there: see
/// [`crate::prepare_with`].
pub fn build_scene3d_with(tree: &SceneTree, models: &Models) -> Scene3d {
    read(tree, models).0
}

/// The scene, and what is scattered over its terrains.
pub(crate) fn read(tree: &SceneTree, models: &Models) -> (Scene3d, Vec<scatter::Field>) {
    let mut fields = Vec::new();
    let mut scene = Scene3d::default();
    let mut emitters = crate::particles::Emitters::default();
    let land = Land::default();
    if let Some(c) = color(tree, tree.root(), "ambient") {
        scene.ambient = c;
    }
    let mut surrounded = false;
    let mut stack = vec![(tree.root(), Mat4::IDENTITY)];
    while let Some((h, parent)) = stack.pop() {
        let Some(node) = tree.node(h) else { continue };
        if matches!(tree.property(h, "visible"), Some(Variant::Bool(false))) {
            continue;
        }
        let local = bone_place(tree, h, models, &land).unwrap_or_else(|| local_transform(tree, h));
        let parent = if tree.is_top_level(h) {
            Mat4::IDENTITY
        } else {
            parent
        };
        let world = parent * local;
        if !finite(&world) {
            continue;
        }
        let before = scene.objects.len();
        match node.kind() {
            // The first one in the scene rules.
            "WorldEnvironment" if !surrounded => {
                surrounded = true;
                let (environment, ambient) = environment::read(tree, h);
                scene.environment = environment;
                scene.ambient = ambient.unwrap_or(scene.ambient);
                if environment.sky.is_some() {
                    scene.panorama = named(tree, h, "sky_panorama", models)
                        .and_then(Model3d::picture_texture)
                        .cloned();
                }
            }
            // A piece of a grid is drawn in its cells.
            grid::PIECE_KIND if grid::is_piece(tree, h) => {}
            "MeshInstance3D" if orbe_land::is_seed(tree, h) => {}
            orbe_land::SCATTER => fields.push(scatter::Field {
                node: h,
                world: parent,
            }),
            "MeshInstance3D" if scene.objects.len() < MAX_OBJECTS => {
                let room = MAX_OBJECTS - scene.objects.len();
                let drawn = drawn(tree, h, world, models, &land);
                scene.objects.extend(drawn.into_iter().take(room));
            }
            soft::KIND if scene.objects.len() < MAX_OBJECTS => {
                let room = MAX_OBJECTS - scene.objects.len();
                let drawn = soft::objects(tree, h, world, models);
                scene.objects.extend(drawn.into_iter().take(room));
            }
            terrain::KIND if scene.objects.len() < MAX_OBJECTS => {
                let room = MAX_OBJECTS - scene.objects.len();
                let drawn = terrain::objects(tree, h, world, models);
                scene.objects.extend(drawn.into_iter().take(room));
            }
            orbe_land::WATER if scene.objects.len() < MAX_OBJECTS => {
                let first = scene.objects.len();
                let drawn = water::objects(tree, h, world, layers(tree, h, "layers", 1));
                scene.objects.extend(drawn);
                if let Some(drawn) = scene.objects.get_mut(first..) {
                    coat::wear(tree, h, models, drawn);
                }
            }
            crate::skid::KIND if scene.objects.len() < MAX_OBJECTS => {
                scene.objects.extend(crate::skid::marks(tree, h));
            }
            // One mesh drawn at each of the places of `instances`, sharing its triangles.
            "MultiMeshInstance3D" if scene.objects.len() < MAX_OBJECTS => {
                let base = drawn(tree, h, Mat4::IDENTITY, models, &land);
                let room = MAX_OBJECTS - scene.objects.len();
                let copies = places(tree, h).flat_map(|at| {
                    let place = world * Mat4::from_translation(at);
                    base.iter().map(move |o| Object {
                        world: place * o.world,
                        ..o.clone()
                    })
                });
                scene.objects.extend(copies.take(room));
            }
            grid::KIND if scene.objects.len() < MAX_OBJECTS => {
                let room = MAX_OBJECTS - scene.objects.len();
                let copies = in_cells(tree, h, |piece, place| {
                    drawn(tree, piece, place, models, &land)
                })
                .flat_map(|(place, own)| {
                    let place = world * place;
                    let copy = |o: &Object| Object {
                        world: place * o.world,
                        // A press on any of its cells picks the grid.
                        source: Some(h),
                        ..o.clone()
                    };
                    own.iter().map(copy).collect::<Vec<_>>()
                });
                scene.objects.extend(copies.take(room));
            }
            // The topmost node of a solid draws it whole.
            kind if csg_scene::is_csg(kind) && !inside_csg(tree, h) => {
                let room = MAX_OBJECTS.saturating_sub(scene.objects.len());
                let parts = csg_scene::parts(tree, h, models);
                let parts = parts.into_iter().take(room).map(|part| {
                    let mut object = Object {
                        mesh: match tiling(tree, part.wears) {
                            Some(how) => Arc::new(laid_out((*part.mesh).clone(), how)),
                            None => part.mesh,
                        },
                        world,
                        material: surface_of(tree, part.wears),
                        skin: pictures(tree, part.wears, models),
                        source: Some(h),
                        facing: None,
                        showing: Showing::default(),
                    };
                    coat::wear(tree, part.wears, models, std::slice::from_mut(&mut object));
                    object
                });
                scene.objects.extend(parts);
            }
            "Sprite3D" | "AnimatedSprite3D" if scene.objects.len() < MAX_OBJECTS => {
                let model = picture_of(tree, h).and_then(|p| models.get(p));
                scene
                    .objects
                    .extend(model.and_then(|m| sprite(tree, h, m, world)));
            }
            "Label3D" if scene.objects.len() < MAX_OBJECTS => {
                scene.objects.extend(words::label(tree, h, models, world));
            }
            orbe_particles::KIND_3D | orbe_particles::GPU_KIND_3D => {
                let room = MAX_OBJECTS.saturating_sub(scene.objects.len());
                scene.objects.extend(
                    emitters
                        .objects(tree, h, models, world)
                        .into_iter()
                        .take(room),
                );
            }
            "Camera3D"
                if scene.camera.is_none()
                    && !matches!(tree.property(h, "enabled"), Some(Variant::Bool(false))) =>
            {
                scene.camera = Some(camera_of(tree, h, world));
            }
            probe::KIND if scene.probes.len() < MAX_PROBES => {
                scene.probes.push(probe::read(tree, h, world));
            }
            "DirectionalLight3D" | "OmniLight3D" | "SpotLight3D" | "AreaLight3D"
                if scene.lights.len() < MAX_READ_LIGHTS =>
            {
                scene
                    .lights
                    .extend(light_of(tree, h, node.kind(), &world, models));
            }
            Cloud::KIND => scene.clouds.push(Cloud::of(tree, h, world)),
            "Decal" => scene.decals.extend(Decal::of(tree, h, world, models)),
            _ => {}
        }
        let own = scene.objects.get_mut(before..).unwrap_or(&mut []);
        if matches!(
            node.kind(),
            soft::KIND
                | terrain::KIND
                | "Sprite3D"
                | "AnimatedSprite3D"
                | orbe_particles::KIND_3D
                | orbe_particles::GPU_KIND_3D
        ) {
            coat::wear(tree, h, models, own);
        }
        fade(tree, h, own);
        let showing = showing(tree, h);
        for object in own {
            object.showing = showing;
        }
        for &child in node.children().iter().rev() {
            stack.push((child, world));
        }
    }
    (scene, fields)
}

#[cfg(test)]
mod tests {
    use super::*;
    use orbe_collision::space::{parent_transform, world_transform};
    use orbe_math::{Quat, Vec2};

    fn tree() -> (SceneTree, Handle<Node>) {
        let t = SceneTree::new("World", "Node3D").unwrap();
        let root = t.root();
        (t, root)
    }

    #[test]
    fn a_built_in_shape_wears_the_pictures_its_node_names() {
        let mut t = SceneTree::new("Root", "Node3D").unwrap();
        let root = t.root();
        let cube = t.add_child(root, "Cube", "MeshInstance3D").unwrap();
        for (key, value) in [
            ("mesh", "cube"),
            ("texture", "a.svg"),
            ("normal_map", "a.svg"),
        ] {
            t.set_property(cube, key, Variant::Str(value.into()))
                .unwrap();
        }
        assert_eq!(model_paths(&t).into_iter().collect::<Vec<_>>(), ["a.svg"]);
        let picture = br##"<svg xmlns="http://www.w3.org/2000/svg" width="2" height="2"><rect width="2" height="2" fill="#8080ff"/></svg>"##;
        let mut models = Models::default();
        models.insert(
            "a.svg",
            Model3d::read(picture, &mut |_| Err(String::new())).unwrap(),
        );
        let skin = build_scene3d_with(&t, &models).objects.remove(0).skin;
        let colour = skin.texture.unwrap().texels()[0];
        let (map, strength) = skin.normal.unwrap();
        // The relief map holds the bytes of the file, not light.
        let numbers = map.texels()[0];
        assert!((numbers[0] - 128.0 / 255.0).abs() < 1e-6 && colour[0] < 0.25);
        assert_eq!((numbers[2], strength), (1.0, 1.0));
    }

    #[test]
    fn layers_and_shadows_are_read_from_nodes() {
        let (mut t, root) = tree();
        let cube = t.add_child(root, "Cube", "MeshInstance3D").unwrap();
        let light = t.add_child(root, "Bulb", "OmniLight3D").unwrap();
        let eye = t.add_child(root, "Eye", "Camera3D").unwrap();
        t.set_property(cube, "mesh", Variant::Str("cube".into()))
            .unwrap();
        let s = build_scene3d(&t);
        assert_eq!(s.objects[0].showing, Showing::default());
        assert_eq!(
            (s.lights[0].layers, s.lights[0].casters),
            (ALL_LAYERS, ALL_LAYERS)
        );
        assert_eq!(s.camera.unwrap().layers, ALL_LAYERS);
        for (node, key, value) in [
            (cube, "layers", 6),
            (cube, "cast_shadow", 3),
            (light, "light_cull_mask", 4_294_967_295),
            (light, "shadow_caster_mask", 5),
            (eye, "cull_mask", -1),
        ] {
            t.set_property(node, key, Variant::Int(value)).unwrap();
        }
        let s = build_scene3d(&t);
        let showing = s.objects[0].showing;
        assert_eq!((showing.layers, showing.casts), (6, Casts::Only));
        assert_eq!((s.lights[0].layers, s.lights[0].casters), (ALL_LAYERS, 5));
        assert_eq!(s.camera.unwrap().layers, ALL_LAYERS);
    }

    #[test]
    fn builds_objects_camera_and_lights() {
        let (mut t, root) = tree();
        let body = t.add_child(root, "Body", "Node3D").unwrap();
        t.set_property(body, "position", Variant::Vec3(Vec3::new(1.0, 2.0, 3.0)))
            .unwrap();
        let cube = t.add_child(body, "Cube", "MeshInstance3D").unwrap();
        t.set_property(cube, "mesh", Variant::Str("cube".into()))
            .unwrap();
        t.set_property(cube, "metallic", Variant::Float(7.0))
            .unwrap();
        t.set_property(cube, "position", Variant::Vec3(Vec3::new(10.0, 0.0, 0.0)))
            .unwrap();
        let cam = t.add_child(root, "Cam", "Camera3D").unwrap();
        t.set_property(cam, "fov", Variant::Float(90.0)).unwrap();
        let sun = t.add_child(root, "Sun", "DirectionalLight3D").unwrap();
        t.set_property(sun, "energy", Variant::Float(2.0)).unwrap();
        let s = build_scene3d(&t);
        assert_eq!(s.objects.len(), 1);
        // Parent and child translations add up.
        let o = &s.objects[0];
        assert_eq!(
            o.world.transform_point(Vec3::ZERO),
            Vec3::new(11.0, 2.0, 3.0)
        );
        // Out-of-range material values are clamped.
        assert_eq!(o.material.metallic, 1.0);
        // Each object remembers its node, and its box is the mesh's box in the world.
        assert_eq!(o.source, Some(cube));
        let corners = o.box_corners();
        assert!(corners.contains(&Vec3::new(10.5, 1.5, 2.5)), "{corners:?}");
        assert!(corners.contains(&Vec3::new(11.5, 2.5, 3.5)), "{corners:?}");
        assert!((s.camera.unwrap().fov_y - 90f32.to_radians()).abs() < 1e-6);
        assert_eq!(s.lights.len(), 1);
        assert_eq!(
            s.lights[0].kind,
            LightKind::Directional {
                direction: -Vec3::Z
            }
        );
        assert_eq!(s.lights[0].energy, 2.0);
    }

    #[test]
    fn a_light_reads_its_warmth_highlights_shadow_strength_and_sign() {
        let (mut t, root) = tree();
        let h = t.add_child(root, "Lamp", "OmniLight3D").unwrap();
        for (key, value) in [
            ("light_temperature", Variant::Float(2000.0)),
            ("light_negative", Variant::Bool(true)),
            ("light_specular", Variant::Float(2.0)),
            ("shadow_opacity", Variant::Float(0.25)),
            ("energy", Variant::Float(3.0)),
        ] {
            t.set_property(h, key, value).unwrap();
        }
        let s = build_scene3d(&t);
        let lamp = &s.lights[0];
        assert_eq!((lamp.shine, lamp.darkness, lamp.energy), (2.0, 0.25, -3.0));
        assert!(lamp.color.b < 0.1 && lamp.color.r > 0.9, "{:?}", lamp.color);
    }

    #[test]
    fn bulbs_and_spotlights_throw_the_picture_they_name() {
        let (mut t, root) = tree();
        for kind in ["OmniLight3D", "SpotLight3D", "DirectionalLight3D"] {
            let light = t.add_child(root, kind, kind).unwrap();
            t.set_property(light, "light_projector", Variant::Str("a.svg".into()))
                .unwrap();
        }
        assert_eq!(model_paths(&t).into_iter().collect::<Vec<_>>(), ["a.svg"]);
        // Without the picture they are plain lights.
        assert!(build_scene3d(&t)
            .lights
            .iter()
            .all(|l| l.projector.is_none()));
        let svg = b"<svg xmlns='http://www.w3.org/2000/svg' width='4' height='2'/>";
        let mut models = Models::default();
        models.insert(
            "a.svg",
            Model3d::read(svg, &mut |_| Err(String::new())).unwrap(),
        );
        let lights = build_scene3d_with(&t, &models).lights;
        let sizes: Vec<_> = lights[..2]
            .iter()
            .map(|l| l.projector.as_ref().unwrap().slide.size())
            .collect();
        assert_eq!(sizes, [(4, 2); 2]);
        // It is made once, however often the scene is read.
        let again = build_scene3d_with(&t, &models).lights;
        let slide = |l: &Light| Arc::clone(&l.projector.as_ref().unwrap().slide);
        assert!(Arc::ptr_eq(&slide(&lights[0]), &slide(&again[1])));
    }

    #[test]
    fn world_and_parent_transforms_follow_the_chain() {
        let (mut t, root) = tree();
        let a = t.add_child(root, "A", "Node3D").unwrap();
        t.set_property(a, "position", Variant::Vec3(Vec3::new(1.0, 0.0, 0.0)))
            .unwrap();
        t.set_property(a, "scale", Variant::Vec3(Vec3::new(2.0, 2.0, 2.0)))
            .unwrap();
        let b = t.add_child(a, "B", "Node3D").unwrap();
        t.set_property(b, "position", Variant::Vec3(Vec3::new(0.0, 3.0, 0.0)))
            .unwrap();
        assert_eq!(
            world_transform(&t, b).transform_point(Vec3::ZERO),
            Vec3::new(1.0, 6.0, 0.0)
        );
        // A position is measured in the parent's space, so its transform leaves out the node's own.
        assert_eq!(
            parent_transform(&t, b).transform_point(Vec3::new(0.0, 3.0, 0.0)),
            Vec3::new(1.0, 6.0, 0.0)
        );
        assert_eq!(parent_transform(&t, root), Mat4::IDENTITY);
    }

    #[test]
    fn rotation_turns_the_light() {
        let (mut t, root) = tree();
        let sun = t.add_child(root, "Sun", "DirectionalLight3D").unwrap();
        // Pitch down 90 degrees: -Z becomes -Y.
        t.set_property(
            sun,
            "rotation",
            Variant::Vec3(Vec3::new(-std::f32::consts::FRAC_PI_2, 0.0, 0.0)),
        )
        .unwrap();
        let LightKind::Directional { direction: d } = build_scene3d(&t).lights[0].kind else {
            panic!("a sun");
        };
        assert!((d - (-Vec3::Y)).length() < 1e-5, "{d:?}");
    }

    #[test]
    fn bulbs_and_spotlights_are_read_with_their_place_and_reach() {
        let (mut t, root) = tree();
        let bulb = t.add_child(root, "Bulb", "OmniLight3D").unwrap();
        t.set_property(bulb, "position", Variant::Vec3(Vec3::new(1.0, 2.0, 0.0)))
            .unwrap();
        t.set_property(bulb, "omni_range", Variant::Float(8.0))
            .unwrap();
        t.set_property(bulb, "shadow_enabled", Variant::Bool(true))
            .unwrap();
        let spot = t.add_child(root, "Spot", "SpotLight3D").unwrap();
        t.set_property(spot, "spot_angle", Variant::Float(30.0))
            .unwrap();
        let dead = t.add_child(root, "Dead", "OmniLight3D").unwrap();
        t.set_property(dead, "omni_range", Variant::Float(-1.0))
            .unwrap();
        let lights = build_scene3d(&t).lights;
        assert_eq!(lights.len(), 2);
        assert_eq!(
            lights[0].kind,
            LightKind::Point {
                position: Vec3::new(1.0, 2.0, 0.0),
                range: 8.0,
                attenuation: 1.0
            }
        );
        assert!(lights[0].shadows && !lights[1].shadows);
        let LightKind::Spot { angle, range, .. } = lights[1].kind else {
            panic!("a spotlight");
        };
        assert!((angle - 30f32.to_radians()).abs() < 1e-6 && range == 5.0);
    }

    #[test]
    fn hidden_unknown_and_hostile_nodes_are_skipped() {
        let (mut t, root) = tree();
        let mk = |t: &mut SceneTree, name: &str| {
            let h = t.add_child(root, name, "MeshInstance3D").unwrap();
            t.set_property(h, "mesh", Variant::Str("cube".into()))
                .unwrap();
            h
        };
        let hidden = mk(&mut t, "Hidden");
        t.set_property(hidden, "visible", Variant::Bool(false))
            .unwrap();
        let nan = mk(&mut t, "Nan");
        t.set_property(
            nan,
            "position",
            Variant::Vec3(Vec3::new(f32::NAN, 0.0, 0.0)),
        )
        .unwrap();
        let odd = t.add_child(root, "Odd", "MeshInstance3D").unwrap();
        t.set_property(odd, "mesh", Variant::Str("teapot".into()))
            .unwrap();
        mk(&mut t, "Fine");
        // A non-finite position is ignored as a property, so that node still draws at the origin.
        let s = build_scene3d(&t);
        assert_eq!(s.objects.len(), 2);
        assert!(s.camera.is_none());
    }

    #[test]
    fn a_3d_emitter_is_drawn_as_small_meshes() {
        let (mut t, root) = tree();
        let p = t
            .add_child(root, "Sparks", orbe_particles::KIND_3D)
            .unwrap();
        t.set_property(p, "amount", Variant::Int(5)).unwrap();
        t.set_property(p, "explosiveness", Variant::Float(1.0))
            .unwrap();
        orbe_particles::advance(&mut t, p, 0.1, &Mat4::IDENTITY);
        let scene = build_scene3d(&t);
        assert_eq!(scene.objects.len(), 5);
        assert!(scene.objects.iter().all(|o| o.source == Some(p)));
    }

    #[test]
    fn a_camera_is_moved_aside_and_looks_past_its_middle() {
        let (mut t, root) = tree();
        let eye = t.add_child(root, "Eye", "Camera3D").unwrap();
        for (key, value) in [
            ("position", Variant::Vec3(Vec3::new(0.0, 1.0, 0.0))),
            ("h_offset", Variant::Float(2.0)),
            ("v_offset", Variant::Float(-3.0)),
            ("fov", Variant::Float(90.0)),
            ("near", Variant::Float(0.5)),
            ("keep_aspect", Variant::Int(0)),
            ("frustum_offset", Variant::Vec2(Vec2::new(0.25, 0.5))),
        ] {
            t.set_property(eye, key, value).unwrap();
        }
        let camera = |t: &SceneTree| build_scene3d(t).camera.unwrap();
        let seen = camera(&t);
        let stands = seen.world.transform_point(Vec3::ZERO);
        assert!((stands - Vec3::new(2.0, -2.0, 0.0)).length() < 1e-6);
        assert!((seen.high(2.0) - 0.5).abs() < 1e-6);
        // The shift is only for the kind of camera that has one.
        assert_eq!(seen.shift, [0.0; 2]);
        t.set_property(eye, "projection", Variant::Int(2)).unwrap();
        assert_eq!(camera(&t).shift, [0.5, 1.0]);
        // Its size is that of the near plane.
        t.set_property(eye, "size", Variant::Float(0.5)).unwrap();
        assert!((camera(&t).high(1.0) - 0.5).abs() < 1e-6);
    }

    #[test]
    fn an_emitter_covers_a_mesh_in_its_colours() {
        let (mut t, root) = tree();
        let ball = t.add_child(root, "Ball", "MeshInstance3D").unwrap();
        for (key, value) in [
            ("mesh", Variant::from("sphere")),
            ("position", Variant::Vec3(Vec3::new(5.0, 0.0, 0.0))),
            ("albedo", Variant::Color(Color::new(0.0, 0.0, 1.0, 1.0))),
        ] {
            t.set_property(ball, key, value).unwrap();
        }
        let p = t.add_child(root, "Dust", orbe_particles::KIND_3D).unwrap();
        for (key, value) in [
            ("amount", Variant::Int(80)),
            ("explosiveness", Variant::Float(1.0)),
            ("gravity", Variant::Vec3(Vec3::ZERO)),
            ("initial_velocity_min", Variant::Float(0.0)),
            ("initial_velocity_max", Variant::Float(0.0)),
            ("emission_shape", Variant::Int(7)),
            ("emission_from", Variant::from("../Ball")),
        ] {
            t.set_property(p, key, value).unwrap();
        }
        orbe_particles::advance(&mut t, p, 0.1, &Mat4::IDENTITY);
        let scene = build_scene3d(&t);
        let dust: Vec<_> = scene
            .objects
            .iter()
            .filter(|o| o.source == Some(p))
            .collect();
        assert_eq!(dust.len(), 80);
        for o in dust {
            let far = (o.world.transform_point(Vec3::ZERO) - Vec3::new(5.0, 0.0, 0.0)).length();
            assert!((0.4..0.51).contains(&far), "{far}");
            let c = o.material.albedo;
            assert!(c.b > 0.9 && c.r < 0.1, "{c:?}");
        }
    }

    #[test]
    fn a_pictured_emitter_shows_soft_rectangles_that_turn_to_the_camera() {
        let (mut t, root) = tree();
        let p = t.add_child(root, "Smoke", orbe_particles::KIND_3D).unwrap();
        for (key, value) in [
            ("amount", Variant::Int(3)),
            ("explosiveness", Variant::Float(1.0)),
            ("texture", Variant::from("puff.svg")),
            ("hframes", Variant::Int(2)),
            ("angle_min", Variant::Float(90.0)),
            ("angle_max", Variant::Float(90.0)),
        ] {
            t.set_property(p, key, value).unwrap();
        }
        assert!(model_paths(&t).contains("puff.svg"));
        let svg =
            br##"<svg width="20" height="10"><rect width="20" height="10" fill="#f00"/></svg>"##;
        let mut models = Models::default();
        models.insert(
            "puff.svg",
            Model3d::read(svg, &mut |_| Err("none".into())).unwrap(),
        );
        let left_edge = |t: &SceneTree| {
            let scene = build_scene3d_with(t, &models);
            assert_eq!(scene.objects.len(), 3);
            scene.objects[0].mesh.uvs()[0][0]
        };
        orbe_particles::advance(&mut t, p, 0.1, &Mat4::IDENTITY);
        assert_eq!(left_edge(&t), 0.0);
        orbe_particles::advance(&mut t, p, 0.6, &Mat4::IDENTITY);
        assert_eq!(left_edge(&t), 0.5, "the second frame, later in its life");
        let mut scene = build_scene3d_with(&t, &models);
        let one = &scene.objects[0];
        assert!(one.material.unlit && one.skin.blend == Blend::Mix);
        // Seen from the side, a quarter turn lays its long way up.
        let side = Camera3d {
            world: Mat4::from_quat(
                Quat::from_axis_angle(Vec3::Y, std::f32::consts::FRAC_PI_2).unwrap(),
            ),
            ..Camera3d::default()
        };
        crate::face_camera(&mut scene, &side);
        let world = scene.objects[0].world;
        assert!((world.transform_vector(Vec3::Z).x - 1.0).abs() < 1e-5);
        assert!((world.transform_vector(Vec3::X).y - 1.0).abs() < 1e-5);
    }

    #[test]
    fn alpha_is_what_the_node_says_of_it() {
        let (mut t, root) = tree();
        let cube = t.add_child(root, "Cube", "MeshInstance3D").unwrap();
        t.set_property(cube, "mesh", Variant::from("cube")).unwrap();
        let skin = |t: &SceneTree| build_scene3d(t).objects[0].skin.clone();
        assert_eq!(skin(&t).blend, Blend::Opaque);
        let glass = Variant::Color(Color::new(1.0, 1.0, 1.0, 0.3));
        t.set_property(cube, "albedo", glass).unwrap();
        assert_eq!(skin(&t).blend, Blend::Mix);
        for (mode, blend, cutoff) in [
            ("opaque", Blend::Opaque, None),
            ("cut", Blend::Opaque, Some(0.5)),
            ("add", Blend::Add, None),
        ] {
            t.set_property(cube, "alpha_mode", Variant::from(mode))
                .unwrap();
            assert_eq!((skin(&t).blend, skin(&t).cutoff), (blend, cutoff), "{mode}");
        }
        t.set_property(cube, "alpha_mode", Variant::from("opaque"))
            .unwrap();
        t.set_property(cube, "transparency", Variant::Float(0.5))
            .unwrap();
        assert_eq!(skin(&t).blend, Blend::Mix);
        assert_eq!(build_scene3d(&t).objects[0].material.albedo.a, 0.15);
    }

    #[test]
    fn an_animated_3d_sprite_reads_every_shot_and_draws_the_one_it_shows() {
        let (mut t, root) = tree();
        let p = t.add_child(root, "Fire", "AnimatedSprite3D").unwrap();
        let shot =
            |file: &str| Variant::Dict([("texture".to_string(), Variant::from(file))].into());
        let run = Variant::Dict(
            [(
                "frames".to_string(),
                Variant::Array(vec![shot("a.svg"), shot("b.svg")]),
            )]
            .into(),
        );
        t.set_property(
            p,
            "animations",
            Variant::Dict([("burn".to_string(), run)].into()),
        )
        .unwrap();
        t.set_property(p, "texture", Variant::from("b.svg"))
            .unwrap();
        assert_eq!(
            model_paths(&t).into_iter().collect::<Vec<_>>(),
            ["a.svg", "b.svg"]
        );
        let svg =
            br##"<svg width="20" height="10"><rect width="20" height="10" fill="#f00"/></svg>"##;
        let mut models = Models::default();
        models.insert(
            "b.svg",
            Model3d::read(svg, &mut |_| Err("none".into())).unwrap(),
        );
        assert_eq!(build_scene3d_with(&t, &models).objects.len(), 1);
    }

    #[test]
    fn a_3d_sprite_shows_the_frame_of_its_picture_unlit() {
        let (mut t, root) = tree();
        let p = t.add_child(root, "Sign", "Sprite3D").unwrap();
        t.set_property(p, "texture", Variant::Str("sign.svg".into()))
            .unwrap();
        t.set_property(p, "hframes", Variant::Int(2)).unwrap();
        t.set_property(p, "frame", Variant::Int(1)).unwrap();
        assert!(model_paths(&t).contains("sign.svg"));
        let svg =
            br##"<svg width="20" height="10"><rect width="20" height="10" fill="#f00"/></svg>"##;
        let model = Model3d::read(svg, &mut |_| Err("none".into())).unwrap();
        let mut models = Models::default();
        models.insert("sign.svg", model);
        let scene = build_scene3d_with(&t, &models);
        let [sprite] = &scene.objects[..] else {
            panic!()
        };
        assert!(sprite.material.unlit);
        assert_eq!(sprite.mesh.uvs().first().map(|uv| uv[0]), Some(0.5));
        let right = sprite.mesh.positions().get(1).map(|p| p.x);
        assert_eq!(right, Some(5.0), "half the picture is ten pixels wide");
    }

    #[test]
    fn a_3d_sprite_is_turned_over_moved_and_looks_along_its_axis() {
        let (mut t, root) = tree();
        let p = t.add_child(root, "Coin", "Sprite3D").unwrap();
        t.set_property(p, "texture", Variant::Str("coin.png".into()))
            .unwrap();
        let mut models = Models::default();
        let svg = br#"<svg width="4" height="2"><rect width="4" height="2"/></svg>"#;
        models.insert(
            "coin.png",
            Model3d::read(svg, &mut |_| Err("none".into())).unwrap(),
        );
        let one = |t: &SceneTree| build_scene3d_with(t, &models).objects.pop().unwrap();
        let usual = one(&t);
        for (key, value) in [
            ("flip_h", Variant::Bool(true)),
            ("offset", Variant::Vec2(orbe_math::Vec2::new(1.0, 2.0))),
            ("centered", Variant::Bool(false)),
            ("axis", Variant::Int(0)),
            ("render_priority", Variant::Int(3)),
            ("shaded", Variant::Bool(true)),
        ] {
            t.set_property(p, key, value).unwrap();
        }
        let now = one(&t);
        assert_eq!(now.mesh.bounds().0, Vec3::new(1.0, 2.0, 0.0));
        assert_eq!(now.mesh.bounds().1, Vec3::new(5.0, 4.0, 0.0));
        for (a, b) in usual.mesh.uvs().iter().zip(now.mesh.uvs()) {
            assert_eq!((1.0 - a[0], a[1]), (b[0], b[1]));
        }
        let front = now.world.transform_vector(Vec3::Z).normalized().unwrap();
        assert!((front - Vec3::X).length() < 1e-5, "{front:?}");
        assert!(!now.material.unlit);
        assert_eq!(now.skin.turn, 3);
    }

    #[test]
    fn a_3d_label_is_drawn_from_its_letters() {
        let (mut t, root) = tree();
        let p = t.add_child(root, "Name", "Label3D").unwrap();
        t.set_property(p, "text", Variant::Str("I".into())).unwrap();
        t.set_property(p, "pixel_size", Variant::Float(1.0))
            .unwrap();
        let scene = build_scene3d(&t);
        let [words] = &scene.objects[..] else {
            panic!()
        };
        assert!(words.material.unlit);
        let ys: Vec<f32> = words.mesh.positions().iter().map(|p| p.y).collect();
        assert_eq!(ys.iter().copied().fold(f32::MIN, f32::max), 3.5);
        assert_eq!(ys.iter().copied().fold(f32::MAX, f32::min), -3.5);
    }

    #[test]
    fn a_shape_gives_its_triangles_facing_out() {
        let mut t = SceneTree::new("Root", "Node3D").unwrap();
        let root = t.root();
        let cube = t.add_child(root, "Cube", "MeshInstance3D").unwrap();
        t.set_property(cube, "mesh", Variant::Str("cube".into()))
            .unwrap();
        let triangles = node_triangles(&t, cube, &Models::default());
        assert_eq!(triangles.len(), 12);
        for [a, b, c] in triangles {
            let out = (b - a).cross(c - a);
            assert!(out.dot(a + b + c) > 0.0, "{a:?} {b:?} {c:?}");
        }
        assert!(node_triangles(&t, root, &Models::default()).is_empty());
    }

    #[test]
    fn a_grid_map_draws_and_collides_by_cells() {
        let mut t = SceneTree::new("Root", "Node3D").unwrap();
        let root = t.root();
        let g = t.add_child(root, "Floor", "GridMap").unwrap();
        t.set_property(g, "mesh", Variant::Str("cube".into()))
            .unwrap();
        let cells = vec![
            Variant::Vec3(Vec3::ZERO),
            Variant::Vec3(Vec3::new(2.0, 0.0, 0.0)),
        ];
        t.set_property(g, "cells", Variant::Array(cells)).unwrap();
        let scene = build_scene3d(&t);
        let at: Vec<f32> = scene
            .objects
            .iter()
            .map(|o| o.world.transform_point(Vec3::ZERO).x)
            .collect();
        assert_eq!(at, [1.0, 5.0]);
        assert_eq!(node_triangles(&t, g, &Models::default()).len(), 24);
    }

    #[test]
    fn a_cell_draws_the_piece_it_names_turned_and_nothing_draws_a_piece_by_itself() {
        let mut t = SceneTree::new("Root", "Node3D").unwrap();
        let g = t.add_child(t.root(), "Walls", "GridMap").unwrap();
        let wall = t.add_child(g, "Wall", "MeshInstance3D").unwrap();
        let red = Color::new(1.0, 0.0, 0.0, 1.0);
        for (key, value) in [
            ("mesh", "cube".into()),
            ("position", Variant::Vec3(Vec3::X)),
            ("albedo", Variant::Color(red)),
        ] {
            t.set_property(wall, key, value).unwrap();
        }
        assert!(build_scene3d(&t).objects.is_empty());
        let cells = vec![
            Variant::Vec3(Vec3::ZERO),
            "Wall".into(),
            Variant::Vec3(Vec3::new(1.0, 0.0, 0.0)),
            "Wall".into(),
            Variant::Int(1),
            Variant::Vec3(Vec3::new(2.0, 0.0, 0.0)),
            "Missing".into(),
        ];
        t.set_property(g, "cells", Variant::Array(cells)).unwrap();
        let scene = build_scene3d(&t);
        let at: Vec<Vec3> = scene
            .objects
            .iter()
            .map(|o| o.world.transform_point(Vec3::ZERO))
            .collect();
        // One unit to the right of its cell's middle; a quarter turn to the left sends it away.
        for (got, want) in at
            .iter()
            .zip([Vec3::new(2.0, 1.0, 1.0), Vec3::new(3.0, 1.0, 0.0)])
        {
            assert!((*got - want).length() < 1e-5, "{got:?} {want:?}");
        }
        assert_eq!(at.len(), 2);
        assert!(scene.objects.iter().all(|o| o.source == Some(g)));
        assert_eq!(node_triangles(&t, g, &Models::default()).len(), 24);
        assert_eq!(piece_objects(&t, wall, &Models::default()).len(), 1);
    }

    #[test]
    fn a_built_in_shape_tiles_and_moves_its_pictures() {
        let mut t = SceneTree::new("Root", "Node3D").unwrap();
        let root = t.root();
        let wall = t.add_child(root, "Wall", "MeshInstance3D").unwrap();
        t.set_property(wall, "mesh", Variant::Str("plane".into()))
            .unwrap();
        t.set_property(
            wall,
            "uv_scale",
            Variant::Vec2(orbe_math::Vec2::new(4.0, 2.0)),
        )
        .unwrap();
        t.set_property(
            wall,
            "uv_offset",
            Variant::Vec2(orbe_math::Vec2::new(0.5, 0.0)),
        )
        .unwrap();
        let objects = drawn(
            &t,
            wall,
            Mat4::IDENTITY,
            &Models::default(),
            &Land::default(),
        );
        let uvs = objects[0].mesh.uvs();
        assert!(uvs.contains(&[4.5, 2.0]), "{uvs:?}");
        assert!(uvs.contains(&[0.5, 0.0]), "{uvs:?}");
    }

    #[test]
    fn a_multimesh_draws_one_mesh_at_each_place() {
        let mut t = SceneTree::new("Root", "Node3D").unwrap();
        let root = t.root();
        let m = t.add_child(root, "Grass", "MultiMeshInstance3D").unwrap();
        t.set_property(m, "mesh", Variant::from("cube")).unwrap();
        let places = [1.0, 4.0, 9.0].map(|x| Variant::Vec3(Vec3::new(x, 0.0, 0.0)));
        t.set_property(m, "instances", Variant::Array(places.to_vec()))
            .unwrap();
        let scene = build_scene3d(&t);
        assert_eq!(scene.objects.len(), 3);
        let at: Vec<f32> = scene
            .objects
            .iter()
            .map(|o| o.world.transform_point(Vec3::ZERO).x)
            .collect();
        assert_eq!(at, [1.0, 4.0, 9.0]);
        assert!(Arc::ptr_eq(&scene.objects[0].mesh, &scene.objects[2].mesh));
    }

    #[test]
    fn a_trail_is_ribbons_that_reach_back_from_each_particle() {
        let (mut t, root) = tree();
        let p = t
            .add_child(root, "Sparks", orbe_particles::KIND_3D)
            .unwrap();
        for (key, value) in [
            ("amount", Variant::Int(1)),
            ("emitter_time", Variant::Float(0.8)),
            ("gravity", Variant::Vec3(Vec3::ZERO)),
            ("spread", Variant::Float(0.0)),
            ("direction", Variant::Vec3(Vec3::X)),
            ("initial_velocity_min", Variant::Float(5.0)),
            ("initial_velocity_max", Variant::Float(5.0)),
        ] {
            t.set_property(p, key, value).unwrap();
        }
        let plain = build_scene3d(&t).objects;
        assert_eq!(plain.len(), 1);
        t.set_property(p, "trail_enabled", Variant::Bool(true))
            .unwrap();
        let trail = build_scene3d(&t).objects;
        assert!(trail.len() > 1, "one per stretch");
        assert!(trail.iter().all(|o| o.facing.is_some_and(|f| f.along)));
        let head = plain[0].world.transform_point(Vec3::ZERO).x;
        let back = trail
            .iter()
            .map(|o| o.world.transform_point(Vec3::ZERO).x)
            .fold(f32::MAX, f32::min);
        assert!(back < head - 0.5, "{back} {head}");
    }
}
