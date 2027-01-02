// SPDX-License-Identifier: MIT
//! What the 3D nodes of an imported scene keep as resources and as one transform, as the
//! properties Orbe's renderer and physics read.

use crate::bodies::{number, used, Resources, Values};
use crate::import::SubResource;
use crate::ramps;
use orbe_core::Variant;
use orbe_math::{Quat, Vec2, Vec3};
use orbe_scene::{Node, SceneTree};

/// The properties to set on `node`, and the names of those they take the place of.
pub(crate) fn values(node: &Node, resources: &Resources) -> (Values, Vec<&'static str>) {
    let mut set = Vec::new();
    let mut gone = Vec::new();
    if let Some(placed) = node.properties().get("transform").and_then(placement) {
        set.extend(placed);
        gone.push("transform");
    }
    let resource = |key: &str| node.properties().get(key).and_then(|v| used(v, resources));
    match node.kind() {
        "CollisionShape3D" | "ShapeCast3D" => match resource("shape") {
            Some(shape) => set.extend(shape_values(shape)),
            // Nothing to collide with, where Orbe would take a box.
            None => set.push(("disabled", Variant::Bool(true))),
        },
        "NavigationRegion2D" => set.extend(walkable("navigation_polygon", node, resources)),
        "NavigationRegion3D" => set.extend(walkable("navigation_mesh", node, resources)),
        "MeshInstance3D" | "SoftBody3D" => {
            if node.kind() == "SoftBody3D" {
                // Where it says neither, the engine it comes from has none.
                let own = |key: &str| node.properties().contains_key(key);
                if !own("pressure_coefficient") {
                    set.push(("pressure_coefficient", Variant::Float(0.0)));
                }
                set.push(("shape_stiffness", Variant::Float(0.0)));
            }
            let mesh = resource("mesh");
            set.extend(mesh.map(mesh_values).unwrap_or_default());
            let of_mesh = mesh.and_then(|m| used(m.properties.get("material")?, resources));
            let material = resource("material_override")
                .or_else(|| resource("surface_material_override/0"))
                .or(of_mesh);
            set.extend(material.map(material_values).unwrap_or_default());
        }
        "CSGBox3D" | "CSGSphere3D" | "CSGCylinder3D" | "CSGTorus3D" | "CSGPolygon3D"
        | "CSGMesh3D" => {
            set.extend(
                resource("material")
                    .map(material_values)
                    .unwrap_or_default(),
            );
            if node.kind() == "CSGMesh3D" {
                set.extend(resource("mesh").map(mesh_values).unwrap_or_default());
            }
        }
        "GPUParticles2D" | "GPUParticles3D" => {
            let flat = node.kind() == "GPUParticles2D";
            if let Some(m) = resource("process_material") {
                if m.kind == "ParticleProcessMaterial" {
                    set.extend(particle_values(m, flat, resources));
                    gone.push("process_material");
                }
            }
            if !flat {
                set.extend(particle_look(
                    resource("draw_pass_1"),
                    resource("material_override"),
                    resources,
                ));
            }
        }
        "CPUParticles3D" => set.extend(particle_look(
            resource("mesh"),
            resource("material_override"),
            resources,
        )),
        "WorldEnvironment" => {
            if let Some(environment) = resource("environment") {
                set.extend(environment_values(environment, resources));
            }
        }
        // What the cloud is like is in its material, and without one there is none.
        "FogVolume" => match resource("material") {
            Some(material) => {
                let given = |key: &str| material.properties.get(key);
                for key in ["albedo", "emission"] {
                    if let Some(Variant::Color(c)) = given(key) {
                        set.push((key, Variant::Color(c.to_linear())));
                    }
                }
                for key in ["density", "height_falloff", "edge_fade"] {
                    set.extend(
                        given(key)
                            .and_then(number)
                            .map(|n| (key, Variant::Float(n))),
                    );
                }
                gone.push("material");
            }
            None => set.push(("density", Variant::Float(0.0))),
        },
        "Camera3D" => {
            // What it says nothing of, where Orbe would take another number.
            let own = |key: &str| node.properties().contains_key(key);
            if !own("fov") {
                set.push(("fov", Variant::Float(75.0)));
            }
            if !own("size") && own("projection") {
                set.push(("size", Variant::Float(1.0)));
            }
        }
        "ReflectionProbe" => {
            // Upstream a probe sees no shadows unless told to, and Orbe's sees them.
            if !node.properties().contains_key("enable_shadows") {
                set.push(("enable_shadows", Variant::Bool(false)));
            }
            if let Some(Variant::Color(c)) = node.properties().get("ambient_color") {
                set.push(("ambient_color", Variant::Color(c.to_linear())));
            }
        }
        "DirectionalLight3D" | "OmniLight3D" | "SpotLight3D" | "AreaLight3D" => {
            if let Some(Variant::Dict(d)) = node.properties().get("light_projector") {
                if let Some(path @ Variant::Str(_)) = d.get("$ext") {
                    set.push(("light_projector", path.clone()));
                }
            }
            if let Some(Variant::Color(c)) = node.properties().get("light_color") {
                set.push(("color", Variant::Color(c.to_linear())));
                gone.push("light_color");
            }
            if let Some(energy) = node.properties().get("light_energy") {
                set.push(("energy", energy.clone()));
                gone.push("light_energy");
            }
        }
        _ => {}
    }
    (set, gone)
}

/// What an upstream emitter says about the one its particles start.
const STARTS: [&str; 6] = [
    "sub_emitter",
    "sub_emitter_mode",
    "sub_emitter_frequency",
    "sub_emitter_amount_at_end",
    "sub_emitter_amount_at_collision",
    "sub_emitter_keep_velocity",
];

/// Turns round which emitter names the other: upstream the first names the one its particles
/// start, and Orbe's second says whose particles it is born from. What Orbe cannot do the same way
/// stays as it was read.
pub(crate) fn link_emitters(tree: &mut SceneTree) {
    for from in tree.subtree(tree.root()) {
        let started = match tree.property(from, "sub_emitter") {
            Some(Variant::Str(path)) if !path.is_empty() => tree.find(from, path),
            _ => None,
        };
        let value =
            |key: &str, default: f64| tree.property(from, key).and_then(number).unwrap_or(default);
        // 1 along the way, 2 at the end, 3 on contact, which for Orbe is an end when it vanishes.
        let set = match value("sub_emitter_mode", 0.0) as i64 {
            1 => Some((
                1,
                value("sub_emitter_frequency", 4.0) * value("lifetime", 1.0),
            )),
            2 => Some((0, value("sub_emitter_amount_at_end", 1.0))),
            3 if value("collision_mode", 0.0) == 2.0 => {
                Some((0, value("sub_emitter_amount_at_collision", 1.0)))
            }
            _ => None,
        };
        let keeps = tree.property(from, "sub_emitter_keep_velocity") == Some(&Variant::Bool(true));
        let (Some(h), Some((when, amount))) = (started, set) else {
            continue;
        };
        let Some(path) = orbe_scene::relative_path(tree, h, from) else {
            continue;
        };
        for (key, v) in [
            ("born_from", Variant::Str(path)),
            ("born_when", Variant::Int(when)),
            ("amount", Variant::Int(amount.round().max(1.0) as i64)),
            (
                "born_speed_kept",
                Variant::Float(f64::from(u8::from(keeps))),
            ),
        ] {
            let _ = tree.set_property(h, key, v);
        }
        for key in STARTS {
            tree.remove_property(from, key);
        }
    }
}

/// The mesh of a 3D emitter's particles and the material on it, which is that of the node or that
/// of the mesh.
fn particle_look(
    mesh: Option<&SubResource>,
    over: Option<&SubResource>,
    resources: &Resources,
) -> Values {
    let mut set = mesh.map(mesh_values).unwrap_or_default();
    let of_mesh = mesh.and_then(|m| used(m.properties.get("material")?, resources));
    let material = over.or(of_mesh);
    set.extend(material.map(material_values).unwrap_or_default());
    let number_of = |key: &str| {
        material
            .and_then(|m| number(m.properties.get(key)?))
            .unwrap_or(0.0) as i64
    };
    // Which way it turns: 1 to the camera, 2 upright, 3 to the camera as particles do.
    let turns = match number_of("billboard_mode") {
        1 | 3 => 1,
        2 => 2,
        _ => 0,
    };
    set.push(("billboard", Variant::Int(turns)));
    if !set.iter().any(|(key, _)| *key == "unlit") {
        set.push(("unlit", Variant::Bool(false)));
    }
    for (from, to) in [
        ("particles_anim_h_frames", "hframes"),
        ("particles_anim_v_frames", "vframes"),
    ] {
        if number_of(from) > 1 {
            set.push((to, Variant::Int(number_of(from))));
        }
    }
    set
}

/// What a `ParticleProcessMaterial` says, as the settings of the emitter that uses it. It keeps
/// directions in three dimensions and pulls up to down, also for a 2D emitter.
fn particle_values(material: &SubResource, flat: bool, resources: &Resources) -> Values {
    let vector = |key: &str, default: Vec3| match material.properties.get(key) {
        Some(Variant::Vec3(v)) => *v,
        _ => default,
    };
    let in_place = |v: Vec3| {
        if flat {
            Variant::Vec2(Vec2::new(v.x, v.y))
        } else {
            Variant::Vec3(v)
        }
    };
    let as_is = |key: &'static str, default: Variant| (key, or(material, key, default));
    let number = |key: &'static str, default: f64| as_is(key, Variant::Float(default));
    let renamed = |from: &str, to: &'static str| (to, or(material, from, Variant::Float(1.0)));
    let mut set = vec![
        (
            "direction",
            in_place(vector("direction", Vec3::new(1.0, 0.0, 0.0))),
        ),
        (
            "gravity",
            in_place(vector("gravity", Vec3::new(0.0, -9.8, 0.0))),
        ),
        number("spread", 45.0),
        number("initial_velocity_min", 0.0),
        number("initial_velocity_max", 0.0),
        number("angle_min", 0.0),
        number("angle_max", 0.0),
        number("angular_velocity_min", 0.0),
        number("angular_velocity_max", 0.0),
        number("damping_min", 0.0),
        number("damping_max", 0.0),
        renamed("scale_min", "scale_amount_min"),
        renamed("scale_max", "scale_amount_max"),
        as_is("emission_shape", Variant::Int(0)),
        number("emission_sphere_radius", 1.0),
        number("emission_ring_radius", 1.0),
        number("emission_ring_inner_radius", 0.0),
        as_is(
            "color",
            Variant::Color(orbe_math::Color::new(1.0, 1.0, 1.0, 1.0)),
        ),
    ];
    for key in [
        "linear_accel_min",
        "linear_accel_max",
        "radial_accel_min",
        "radial_accel_max",
        "tangential_accel_min",
        "tangential_accel_max",
        "orbit_velocity_min",
        "orbit_velocity_max",
        "hue_variation_min",
        "hue_variation_max",
        "collision_mode",
        "collision_friction",
        "collision_bounce",
        "attractor_interaction_enabled",
        "particle_flag_align_y",
        "emission_ring_axis",
        "emission_ring_height",
        "lifetime_randomness",
        "sub_emitter_mode",
        "sub_emitter_frequency",
        "sub_emitter_amount_at_end",
        "sub_emitter_amount_at_collision",
        "sub_emitter_keep_velocity",
    ] {
        set.extend(material.properties.get(key).map(|v| (key, v.clone())));
    }
    set.extend(ramps::KEYS.into_iter().filter_map(|key| {
        let from = if key == "scale_amount_curve" {
            "scale_curve"
        } else {
            key
        };
        let resource = used(material.properties.get(from)?, resources)?;
        Some((key, ramps::read(resource, resources)?))
    }));
    let extents = vector("emission_box_extents", Vec3::ONE);
    set.push(if flat {
        ("emission_rect_extents", in_place(extents))
    } else {
        ("emission_box_extents", in_place(extents))
    });
    set
}

/// The place, turn and size of a transform: three rows of its axes and then its origin. One that
/// is squashed flat or is not numbers is no use.
/// What an `Environment` resource says, as the properties of the node that holds it. Its colours
/// are written for a screen and Orbe lights with linear ones.
fn environment_values(environment: &SubResource, resources: &Resources) -> Values {
    let properties = &environment.properties;
    let number_of = |key: &str| properties.get(key).and_then(number);
    let colour = |of: &SubResource, key: &str| match of.properties.get(key) {
        Some(Variant::Color(c)) => Some(Variant::Color(c.to_linear())),
        _ => None,
    };
    let mut set = Vec::new();
    // Background: 1 a colour, 2 a sky. Ambient source: 2 a colour.
    match number_of("background_mode").map(|m| m as i64) {
        Some(1) => {
            set.extend(colour(environment, "background_color").map(|c| ("background_color", c)))
        }
        Some(2) => {
            set.push(("sky_enabled", Variant::Bool(true)));
            let sky = properties.get("sky").and_then(|v| used(v, resources));
            let material = sky.and_then(|s| used(s.properties.get("sky_material")?, resources));
            if let Some(m) = material {
                if let Some(path @ Variant::Str(_)) = match m.properties.get("panorama") {
                    Some(Variant::Dict(d)) => d.get("$ext"),
                    _ => None,
                } {
                    set.push(("sky_panorama", path.clone()));
                }
                let from = [
                    ("sky_top_color", "sky_top_color"),
                    ("sky_horizon_color", "sky_horizon_color"),
                    ("ground_color", "ground_bottom_color"),
                ];
                set.extend(
                    from.into_iter()
                        .filter_map(|(to, key)| Some((to, colour(m, key)?))),
                );
            }
        }
        _ => {}
    }
    // A light of one colour, or none, takes nothing from the sky.
    let (share, ambient) = match number_of("ambient_light_source").map(|m| m as i64) {
        Some(1) => (
            Some(0.0),
            Some(Variant::Color(orbe_math::Color::new(0.0, 0.0, 0.0, 1.0))),
        ),
        Some(2) => (Some(0.0), colour(environment, "ambient_light_color")),
        _ => (
            number_of("ambient_light_sky_contribution"),
            colour(environment, "ambient_light_color"),
        ),
    };
    set.extend(share.map(|n| ("ambient_light_sky_contribution", Variant::Float(n))));
    set.extend(ambient.map(|c| ("ambient_light_color", c)));
    for key in [
        "fog_light_color",
        "volumetric_fog_albedo",
        "volumetric_fog_emission",
    ] {
        set.extend(colour(environment, key).map(|c| (key, c)));
    }
    for key in [
        "ambient_light_energy",
        "ssr_depth_tolerance",
        "ssao_radius",
        "ssao_intensity",
        "fog_density",
        "volumetric_fog_density",
        "volumetric_fog_emission_energy",
        "volumetric_fog_anisotropy",
        "volumetric_fog_length",
        "volumetric_fog_ambient_inject",
        "tonemap_exposure",
        "glow_intensity",
        "glow_hdr_threshold",
    ] {
        set.extend(number_of(key).map(|n| (key, Variant::Float(n))));
    }
    if let Some(mode @ Variant::Int(_)) = properties.get("tonemap_mode") {
        set.push(("tonemap_mode", mode.clone()));
    }
    for key in [
        "fog_enabled",
        "volumetric_fog_enabled",
        "glow_enabled",
        "ssao_enabled",
        "ssr_enabled",
    ] {
        if let Some(Variant::Bool(on)) = properties.get(key) {
            set.push((key, Variant::Bool(*on)));
        }
    }
    set
}

/// The surface a region uses, as what it is made of.
fn walkable(
    key: &'static str,
    node: &Node,
    resources: &Resources,
) -> Option<(&'static str, Variant)> {
    let mesh = used(node.properties().get(key)?, resources)?;
    let parts = ["vertices", "polygons", "outlines"].into_iter();
    let given = parts.filter_map(|k| Some((k.to_string(), mesh.properties.get(k)?.clone())));
    Some((key, Variant::Dict(given.collect())))
}

fn placement(value: &Variant) -> Option<Values> {
    let Variant::Dict(d) = value else { return None };
    let Some(Variant::Array(items)) = d.get("$transform3d") else {
        return None;
    };
    let n: Vec<f32> = items
        .iter()
        .map(|v| number(v).map(|n| n as f32))
        .collect::<Option<_>>()?;
    let [ax, bx, cx, ay, by, cy, az, bz, cz, x, y, z] =
        *<&[f32; 12]>::try_from(n.as_slice()).ok()?;
    let axes = [
        Vec3::new(ax, ay, az),
        Vec3::new(bx, by, bz),
        Vec3::new(cx, cy, cz),
    ];
    let [a, b, c] = axes;
    // A mirrored one is turned with all its sizes negative.
    let way = if a.cross(b).dot(c) < 0.0 { -1.0 } else { 1.0 };
    let size = Vec3::new(a.length(), b.length(), c.length()) * way;
    let angles = Quat::from_axes(a * way, b * way)?.to_euler();
    let place = Vec3::new(x, y, z);
    (place.is_finite() && size.is_finite() && angles.is_finite()).then(|| {
        let mut out = vec![("position", Variant::Vec3(place))];
        // What a file rounds is not a turn or a size anyone gave.
        if angles.length() > 1e-6 {
            out.push(("rotation", Variant::Vec3(angles)));
        }
        if (size - Vec3::ONE).length() > 1e-5 {
            out.push(("scale", Variant::Vec3(size)));
        }
        out
    })
}

fn or(r: &SubResource, key: &str, default: Variant) -> Variant {
    r.properties.get(key).cloned().unwrap_or(default)
}

fn text(name: &str) -> Variant {
    Variant::Str(name.into())
}

fn shape_values(shape: &SubResource) -> Values {
    let of = |key: &str, default: f64| or(shape, key, Variant::Float(default));
    let list = |key: &str| or(shape, key, Variant::Array(Vec::new()));
    let named = |name: &str| ("shape", text(name));
    let round = || [("radius", of("radius", 0.5)), ("height", of("height", 2.0))];
    match shape.kind.as_str() {
        "BoxShape3D" => vec![
            named("box"),
            ("size", or(shape, "size", Variant::Vec3(Vec3::ONE))),
        ],
        "SphereShape3D" => vec![named("sphere"), ("radius", of("radius", 0.5))],
        "CapsuleShape3D" => [named("capsule")].into_iter().chain(round()).collect(),
        "CylinderShape3D" => [named("cylinder")].into_iter().chain(round()).collect(),
        "ConvexPolygonShape3D" => vec![named("convex"), ("points", list("points"))],
        "ConcavePolygonShape3D" => vec![
            named("concave"),
            ("faces", turned_over(list("data"))),
            (
                "backface_collision",
                or(shape, "backface_collision", Variant::Bool(false)),
            ),
        ],
        "HeightMapShape3D" => vec![
            named("heightmap"),
            ("map_width", or(shape, "map_width", Variant::Int(2))),
            (
                "map_data",
                or(
                    shape,
                    "map_data",
                    Variant::Array(vec![Variant::Float(0.0); 4]),
                ),
            ),
        ],
        "WorldBoundaryShape3D" => {
            let (normal, distance) = shape
                .properties
                .get("plane")
                .and_then(plane)
                .unwrap_or((Vec3::Y, 0.0));
            vec![
                named("boundary"),
                ("normal", Variant::Vec3(normal)),
                ("distance", Variant::Float(distance)),
            ]
        }
        // Not a shape Orbe has: it stops nothing rather than being taken for a box.
        _ => vec![("disabled", Variant::Bool(true))],
    }
}

/// Triangles that go clockwise as seen from outside, the other way round.
fn turned_over(faces: Variant) -> Variant {
    let Variant::Array(mut corners) = faces else {
        return faces;
    };
    for face in corners.as_chunks_mut::<3>().0 {
        face.swap(1, 2);
    }
    Variant::Array(corners)
}

fn plane(v: &Variant) -> Option<(Vec3, f64)> {
    let Variant::Dict(d) = v else { return None };
    match d.get("$plane") {
        Some(Variant::Array(n)) => match n.as_slice() {
            [x, y, z, far] => {
                let part = |v: &Variant| number(v).map(|n| n as f32);
                let normal = Vec3::new(part(x)?, part(y)?, part(z)?);
                Some((normal, number(far)?))
            }
            _ => None,
        },
        _ => None,
    }
}

/// The mesh by its name and its measures. One that Orbe does not have keeps its marker, which
/// draws nothing.
fn mesh_values(mesh: &SubResource) -> Values {
    let of = |key: &str, default: f64| or(mesh, key, Variant::Float(default));
    let named = |name: &str| ("mesh", text(name));
    match mesh.kind.as_str() {
        "BoxMesh" => vec![
            named("cube"),
            ("size", or(mesh, "size", Variant::Vec3(Vec3::ONE))),
        ],
        "SphereMesh" => vec![named("sphere"), ("radius", of("radius", 0.5))],
        "QuadMesh" => {
            let size = match mesh.properties.get("size") {
                Some(Variant::Vec2(s)) => *s,
                _ => Vec2::new(1.0, 1.0),
            };
            vec![
                named("quad"),
                ("size", Variant::Vec3(Vec3::new(size.x, size.y, 1.0))),
            ]
        }
        "PlaneMesh" => {
            let size = match mesh.properties.get("size") {
                Some(Variant::Vec2(s)) => *s,
                _ => Vec2::new(2.0, 2.0),
            };
            vec![
                named("plane"),
                ("size", Variant::Vec3(Vec3::new(size.x, 0.0, size.y))),
            ]
        }
        "CapsuleMesh" => vec![
            named("capsule"),
            ("radius", of("radius", 0.5)),
            ("height", of("height", 2.0)),
        ],
        "CylinderMesh" => vec![
            named("cylinder"),
            ("radius", of("bottom_radius", 0.5)),
            ("top_radius", of("top_radius", 0.5)),
            ("height", of("height", 2.0)),
        ],
        "TorusMesh" => vec![
            named("ring"),
            ("inner_radius", of("inner_radius", 0.5)),
            ("outer_radius", of("outer_radius", 1.0)),
        ],
        "PrismMesh" => vec![
            named("prism"),
            ("size", or(mesh, "size", Variant::Vec3(Vec3::ONE))),
            ("ridge", of("left_to_right", 0.5)),
        ],
        _ => Vec::new(),
    }
}

fn material_values(material: &SubResource) -> Values {
    if !matches!(
        material.kind.as_str(),
        "StandardMaterial3D" | "ORMMaterial3D"
    ) {
        return Vec::new();
    }
    let albedo = match material.properties.get("albedo_color") {
        Some(Variant::Color(c)) => c.to_linear(),
        _ => orbe_math::Color::new(1.0, 1.0, 1.0, 1.0),
    };
    let mut values = vec![
        ("albedo", Variant::Color(albedo)),
        ("metallic", or(material, "metallic", Variant::Float(0.0))),
        ("roughness", or(material, "roughness", Variant::Float(1.0))),
    ];
    let choice = |key: &str| {
        let read = material.properties.get(key).and_then(number);
        read.map_or(0, |n| n as i64)
    };
    // Whether it is seen through: 1 by its alpha, 2 cut, 3 and 4 in between, which blending is.
    let through = choice("transparency");
    if choice("blend_mode") == 1 {
        values.push(("alpha_mode", text("add")));
    } else if through == 2 {
        values.push(("alpha_mode", text("cut")));
        values.push((
            "alpha_cutoff",
            or(material, "alpha_scissor_threshold", Variant::Float(0.5)),
        ));
    } else if through > 0 {
        values.push(("alpha_mode", text("mix")));
    } else if albedo.a < 1.0 || material.properties.contains_key("albedo_texture") {
        values.push(("alpha_mode", text("opaque")));
    }
    if material.properties.get("proximity_fade_enabled") == Some(&Variant::Bool(true)) {
        values.push((
            "soft_distance",
            or(material, "proximity_fade_distance", Variant::Float(1.0)),
        ));
    }
    if material.properties.get("shading_mode").and_then(number) == Some(0.0) {
        values.push(("unlit", Variant::Bool(true)));
    }
    if choice("cull_mode") == 2 {
        values.push(("double_sided", Variant::Bool(true)));
    }
    if material.properties.get("emission_enabled") == Some(&Variant::Bool(true)) {
        if let Some(Variant::Color(c)) = material.properties.get("emission") {
            values.push(("emission", Variant::Color(c.to_linear())));
        }
        if let Some(energy) = material.properties.get("emission_energy_multiplier") {
            values.push(("emission_energy", energy.clone()));
        }
    }
    // The first two of its three numbers tile and move the pictures.
    for (from, to) in [("uv1_scale", "uv_scale"), ("uv1_offset", "uv_offset")] {
        if let Some(Variant::Vec3(v)) = material.properties.get(from) {
            values.push((to, Variant::Vec2(orbe_math::Vec2::new(v.x, v.y))));
        }
    }
    let relief = material.properties.get("normal_enabled") == Some(&Variant::Bool(true));
    for (from, to, wanted) in [
        ("albedo_texture", "texture", true),
        ("normal_texture", "normal_map", relief),
    ] {
        // A file of its own is written as a marker that holds its path.
        let file = match material.properties.get(from) {
            Some(Variant::Dict(d)) => d.get("$ext"),
            _ => None,
        };
        if let Some(path @ Variant::Str(_)) = file.filter(|_| wanted) {
            values.push((to, path.clone()));
        }
    }
    values
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{import_scene, resources_to_properties};
    use orbe_math::Color;
    use orbe_scene::SceneTree;

    fn scene(text: &str) -> SceneTree {
        let text = format!("[gd_scene format=3]\n{text}");
        let mut s = import_scene(&text).unwrap();
        assert!(s.warnings.is_empty(), "{:?}", s.warnings);
        resources_to_properties(&mut s.tree, &s.sub_resources);
        s.tree
    }

    fn got(t: &SceneTree, path: &str, key: &str) -> Option<Variant> {
        t.property(t.find(t.root(), path)?, key).cloned()
    }

    fn vector(t: &SceneTree, path: &str, key: &str) -> Vec3 {
        match got(t, path, key) {
            Some(Variant::Vec3(v)) => v,
            other => panic!("{path} {key}: {other:?}"),
        }
    }

    #[test]
    fn the_pictures_of_a_material_come_with_it() {
        let t = scene(
            "[ext_resource type=\"Texture2D\" path=\"res://wall.png\" id=\"1\"]\n\
             [ext_resource type=\"Texture2D\" path=\"res://bumps.png\" id=\"2\"]\n\
             [sub_resource type=\"StandardMaterial3D\" id=\"m\"]\n\
             albedo_texture = ExtResource(\"1\")\nnormal_enabled = true\n\
             normal_texture = ExtResource(\"2\")\n\
             [sub_resource type=\"BoxMesh\" id=\"b\"]\n\
             [node name=\"R\" type=\"Node3D\"]\n\
             [node name=\"Wall\" type=\"MeshInstance3D\" parent=\".\"]\n\
             mesh = SubResource(\"b\")\nsurface_material_override/0 = SubResource(\"m\")\n",
        );
        assert_eq!(
            got(&t, "Wall", "texture"),
            Some(Variant::Str("res://wall.png".into()))
        );
        assert_eq!(
            got(&t, "Wall", "normal_map"),
            Some(Variant::Str("res://bumps.png".into()))
        );
    }

    #[test]
    fn a_transform_becomes_a_place_a_turn_and_a_size() {
        // Thirty degrees down around x, twice as large along y, and a mirrored one.
        let t = scene(
            "[node name=\"Root\" type=\"Node3D\"]\n\
             [node name=\"Cam\" type=\"Camera3D\" parent=\".\"]\n\
             transform = Transform3D(1, 0, 0, 0, 1.7320508, 0.5, 0, -1, 0.8660254, 4, 5, 6)\n\
             [node name=\"Mirror\" type=\"Node3D\" parent=\".\"]\n\
             transform = Transform3D(-1, 0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0)\n\
             [node name=\"Flat\" type=\"Node3D\" parent=\".\"]\n\
             transform = Transform3D(0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 2, 3)\n\
             [node name=\"Plain\" type=\"Node3D\" parent=\".\"]\n\
             transform = Transform3D(1, 0, 0, 0, 1, 0, 0, 0, 1, 7, 0, 0)\n",
        );
        assert_eq!(vector(&t, "Cam", "position"), Vec3::new(4.0, 5.0, 6.0));
        let turn = vector(&t, "Cam", "rotation");
        assert!((turn - Vec3::X * -30f32.to_radians()).length() < 1e-5);
        let size = vector(&t, "Cam", "scale");
        assert!((size - Vec3::new(1.0, 2.0, 1.0)).length() < 1e-5);
        assert_eq!(got(&t, "Cam", "transform"), None);
        // Mirroring x is half a turn around x with everything the other way round.
        assert!((vector(&t, "Mirror", "scale") + Vec3::ONE).length() < 1e-5);
        let half = vector(&t, "Mirror", "rotation");
        let turn = Quat::from_euler(half).unwrap();
        assert!((turn.rotate(Vec3::Y) + Vec3::Y).length() < 1e-5);
        assert!((turn.rotate(Vec3::X) - Vec3::X).length() < 1e-5);
        assert!(matches!(
            got(&t, "Flat", "transform"),
            Some(Variant::Dict(_))
        ));
        assert_eq!(got(&t, "Plain", "rotation"), None);
        assert_eq!(got(&t, "Plain", "scale"), None);
    }

    #[test]
    fn solid_shapes_land_on_the_nodes() {
        let kinds = [
            ("BoxShape3D", "size = Vector3(1, 2, 3)\n"),
            ("SphereShape3D", ""),
            ("CapsuleShape3D", "radius = 0.3\n"),
            ("CylinderShape3D", "height = 4.0\n"),
            (
                "ConvexPolygonShape3D",
                "points = PackedVector3Array(0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0, 1)\n",
            ),
            (
                "ConcavePolygonShape3D",
                "data = PackedVector3Array(0, 0, 0, 1, 0, 0, 0, 0, 1)\n",
            ),
            (
                "HeightMapShape3D",
                "map_width = 3\nmap_data = PackedFloat32Array(0, 1, 2, 3, 4, 5)\n",
            ),
            ("WorldBoundaryShape3D", "plane = Plane(1, 0, 0, 2)\n"),
            ("SeparationRayShape3D", ""),
        ];
        let mut text = String::new();
        for (kind, more) in kinds {
            text += &format!("[sub_resource type=\"{kind}\" id=\"{kind}\"]\n{more}");
        }
        text += "[node name=\"Root\" type=\"StaticBody3D\"]\n";
        for (kind, _) in kinds {
            text += &format!("[node name=\"{kind}\" type=\"CollisionShape3D\" parent=\".\"]\nshape = SubResource(\"{kind}\")\n");
        }
        text += "[node name=\"Empty\" type=\"CollisionShape3D\" parent=\".\"]\n";
        let t = scene(&text);
        let named = |kind: &str| match got(&t, kind, "shape") {
            Some(Variant::Str(s)) => s,
            other => format!("{other:?}"),
        };
        let names = [
            "box",
            "sphere",
            "capsule",
            "cylinder",
            "convex",
            "concave",
            "heightmap",
            "boundary",
        ];
        for ((kind, _), name) in kinds.iter().zip(names) {
            assert_eq!(named(kind), name);
        }
        let float = |n: f64| Some(Variant::Float(n));
        assert_eq!(vector(&t, "BoxShape3D", "size"), Vec3::new(1.0, 2.0, 3.0));
        assert_eq!(got(&t, "SphereShape3D", "radius"), float(0.5));
        assert_eq!(got(&t, "CapsuleShape3D", "radius"), float(0.3));
        assert_eq!(got(&t, "CapsuleShape3D", "height"), float(2.0));
        assert_eq!(got(&t, "CylinderShape3D", "height"), float(4.0));
        assert_eq!(
            got(&t, "ConcavePolygonShape3D", "faces"),
            Some(Variant::Array(vec![
                Variant::Vec3(Vec3::ZERO),
                Variant::Vec3(Vec3::Z),
                Variant::Vec3(Vec3::X),
            ]))
        );
        assert_eq!(
            got(&t, "HeightMapShape3D", "map_width"),
            Some(Variant::Int(3))
        );
        assert_eq!(vector(&t, "WorldBoundaryShape3D", "normal"), Vec3::X);
        assert_eq!(got(&t, "WorldBoundaryShape3D", "distance"), float(2.0));
        for left in ["SeparationRayShape3D", "Empty"] {
            assert_eq!(got(&t, left, "disabled"), Some(Variant::Bool(true)));
        }
    }

    #[test]
    fn bodies_meshes_materials_and_lights_keep_their_look() {
        let t = scene(
            "[sub_resource type=\"PhysicsMaterial\" id=\"rubber\"]\nbounce = 0.8\n\
             [sub_resource type=\"StandardMaterial3D\" id=\"red\"]\nalbedo_color = Color(1, 0.5, 0, 1)\n\
             [sub_resource type=\"StandardMaterial3D\" id=\"steel\"]\nmetallic = 1.0\nroughness = 0.2\n\
             [sub_resource type=\"CylinderMesh\" id=\"cone\"]\nmaterial = SubResource(\"red\")\ntop_radius = 0.0\n\
             [sub_resource type=\"PlaneMesh\" id=\"floor\"]\nsize = Vector2(8, 6)\n\
             [sub_resource type=\"TorusMesh\" id=\"ring\"]\nouter_radius = 2.0\n\
             [sub_resource type=\"PrismMesh\" id=\"roof\"]\nleft_to_right = 0.25\n\
             [sub_resource type=\"RibbonTrailMesh\" id=\"ribbon\"]\n\
             [node name=\"Root\" type=\"Node3D\"]\n\
             [node name=\"Ball\" type=\"RigidBody3D\" parent=\".\"]\nphysics_material_override = SubResource(\"rubber\")\n\
             [node name=\"Cone\" type=\"MeshInstance3D\" parent=\".\"]\nmesh = SubResource(\"cone\")\n\
             [node name=\"Floor\" type=\"MeshInstance3D\" parent=\".\"]\nmesh = SubResource(\"floor\")\nsurface_material_override/0 = SubResource(\"steel\")\n\
             [node name=\"Ring\" type=\"MeshInstance3D\" parent=\".\"]\nmesh = SubResource(\"ring\")\n\
             [node name=\"Roof\" type=\"MeshInstance3D\" parent=\".\"]\nmesh = SubResource(\"roof\")\n\
             [node name=\"Ribbon\" type=\"MeshInstance3D\" parent=\".\"]\nmesh = SubResource(\"ribbon\")\n\
             [node name=\"Sun\" type=\"DirectionalLight3D\" parent=\".\"]\nlight_energy = 2.0\nlight_color = Color(1, 1, 0, 1)\n",
        );
        let float = |n: f64| Some(Variant::Float(n));
        assert_eq!(got(&t, "Ball", "friction"), float(1.0));
        assert_eq!(got(&t, "Ball", "restitution"), float(0.8));
        assert_eq!(got(&t, "Ball", "linear_damp"), float(0.1));
        assert_eq!(got(&t, "Ball", "angular_damp"), float(0.1));
        assert_eq!(got(&t, "Cone", "mesh"), Some(text("cylinder")));
        assert_eq!(got(&t, "Cone", "top_radius"), float(0.0));
        assert_eq!(got(&t, "Cone", "roughness"), float(1.0));
        let warm = Color::new(1.0, 0.5, 0.0, 1.0).to_linear();
        assert_eq!(got(&t, "Cone", "albedo"), Some(Variant::Color(warm)));
        assert_eq!(vector(&t, "Floor", "size"), Vec3::new(8.0, 0.0, 6.0));
        assert_eq!(got(&t, "Floor", "metallic"), float(1.0));
        assert_eq!(got(&t, "Ring", "mesh"), Some(text("ring")));
        assert_eq!(got(&t, "Ring", "inner_radius"), float(0.5));
        assert_eq!(got(&t, "Ring", "outer_radius"), float(2.0));
        assert_eq!(got(&t, "Roof", "mesh"), Some(text("prism")));
        assert_eq!(got(&t, "Roof", "ridge"), float(0.25));
        assert!(matches!(got(&t, "Ribbon", "mesh"), Some(Variant::Dict(_))));
        assert_eq!(got(&t, "Sun", "energy"), float(2.0));
        assert_eq!(got(&t, "Sun", "light_color"), None);
    }

    #[test]
    fn a_soft_body_keeps_its_mesh_and_takes_no_fullness_it_did_not_have() {
        let t = scene(
            "[sub_resource type=\"StandardMaterial3D\" id=\"steel\"]\nmetallic = 1.0\n\
             [sub_resource type=\"PlaneMesh\" id=\"cloth\"]\nmaterial = SubResource(\"steel\")\nsize = Vector2(3, 4)\n\
             [node name=\"Root\" type=\"Node3D\"]\n\
             [node name=\"Cloth\" type=\"SoftBody3D\" parent=\".\"]\nmesh = SubResource(\"cloth\")\ntotal_mass = 0.2\n\
             [node name=\"Ball\" type=\"SoftBody3D\" parent=\".\"]\npressure_coefficient = 0.5\n",
        );
        let float = |n: f64| Some(Variant::Float(n));
        assert_eq!(got(&t, "Cloth", "mesh"), Some(text("plane")));
        assert_eq!(vector(&t, "Cloth", "size"), Vec3::new(3.0, 0.0, 4.0));
        assert_eq!(got(&t, "Cloth", "metallic"), float(1.0));
        assert_eq!(got(&t, "Cloth", "total_mass"), float(0.2));
        assert_eq!(got(&t, "Cloth", "pressure_coefficient"), float(0.0));
        assert_eq!(got(&t, "Ball", "pressure_coefficient"), float(0.5));
        assert_eq!(got(&t, "Ball", "shape_stiffness"), float(0.0));
    }

    #[test]
    fn bulbs_and_spotlights_keep_their_colour_energy_and_reach() {
        let t = scene(
            "[ext_resource type=\"Texture2D\" path=\"res://glass.png\" id=\"1\"]\n\
             [node name=\"Root\" type=\"Node3D\"]\n\
             [node name=\"Bulb\" type=\"OmniLight3D\" parent=\".\"]\n\
             light_projector = ExtResource(\"1\")\n\
             light_energy = 3.0\n\
             light_color = Color(1, 0, 0, 1)\n\
             omni_range = 7.0\n\
             shadow_enabled = true\n",
        );
        assert_eq!(got(&t, "Bulb", "energy"), Some(Variant::Float(3.0)));
        assert_eq!(
            got(&t, "Bulb", "color"),
            Some(Variant::Color(Color::new(1.0, 0.0, 0.0, 1.0)))
        );
        assert_eq!(got(&t, "Bulb", "light_energy"), None);
        assert_eq!(
            got(&t, "Bulb", "light_projector"),
            Some(Variant::Str("res://glass.png".into()))
        );
        assert_eq!(got(&t, "Bulb", "omni_range"), Some(Variant::Float(7.0)));
        assert_eq!(got(&t, "Bulb", "shadow_enabled"), Some(Variant::Bool(true)));
    }

    #[test]
    fn a_camera_keeps_what_its_file_leaves_out() {
        let tree = scene(
            "[gd_scene format=3]\n\n\
             [node name=\"R\" type=\"Node3D\"]\n\n\
             [node name=\"Deep\" type=\"Camera3D\" parent=\".\"]\n\n\
             [node name=\"Flat\" type=\"Camera3D\" parent=\".\"]\n\
             projection = 1\nfov = 50.0\n",
        );
        let of = |name: &str, key: &str| {
            let camera = tree.child_named(tree.root(), name).unwrap();
            tree.property(camera, key).cloned()
        };
        assert_eq!(of("Deep", "fov"), Some(Variant::Float(75.0)));
        assert_eq!(of("Deep", "size"), None);
        assert_eq!(of("Flat", "fov"), Some(Variant::Float(50.0)));
        assert_eq!(of("Flat", "size"), Some(Variant::Float(1.0)));
    }

    #[test]
    fn a_probe_sees_no_shadows_unless_its_file_says_so() {
        let t = scene(
            "[node name=\"Root\" type=\"Node3D\"]\n\
             [node name=\"Plain\" type=\"ReflectionProbe\" parent=\".\"]\n\
             ambient_color = Color(0.5, 0, 0, 1)\n\
             [node name=\"Full\" type=\"ReflectionProbe\" parent=\".\"]\n\
             enable_shadows = true\n",
        );
        let shadows = |node| got(&t, node, "enable_shadows");
        assert_eq!(shadows("Plain"), Some(Variant::Bool(false)));
        assert_eq!(shadows("Full"), Some(Variant::Bool(true)));
        let colour = Color::new(0.5, 0.0, 0.0, 1.0).to_linear();
        let kept = got(&t, "Plain", "ambient_color");
        assert_eq!(kept, Some(Variant::Color(colour)));
    }

    #[test]
    fn fog_with_a_body_comes_with_its_clouds() {
        let t = scene(
            "[sub_resource type=\"FogMaterial\" id=\"m\"]\n\
             density = 3.0\n\
             albedo = Color(0.5, 1, 1, 1)\n\
             height_falloff = 0.5\n\
             [sub_resource type=\"Environment\" id=\"e\"]\n\
             volumetric_fog_enabled = true\n\
             volumetric_fog_density = 0.02\n\
             volumetric_fog_albedo = Color(0.5, 1, 1, 1)\n\
             volumetric_fog_length = 30.0\n\
             [node name=\"Root\" type=\"Node3D\"]\n\
             [node name=\"World\" type=\"WorldEnvironment\" parent=\".\"]\n\
             environment = SubResource(\"e\")\n\
             [node name=\"Cloud\" type=\"FogVolume\" parent=\".\"]\n\
             size = Vector3(4, 1, 4)\n\
             material = SubResource(\"m\")\n\
             [node name=\"Bare\" type=\"FogVolume\" parent=\".\"]\n",
        );
        let colour = Some(Variant::Color(Color::new(0.5, 1.0, 1.0, 1.0).to_linear()));
        for (node, key, value) in [
            ("World", "volumetric_fog_enabled", Some(Variant::Bool(true))),
            (
                "World",
                "volumetric_fog_density",
                Some(Variant::Float(0.02)),
            ),
            ("World", "volumetric_fog_albedo", colour.clone()),
            ("World", "volumetric_fog_length", Some(Variant::Float(30.0))),
            ("Cloud", "density", Some(Variant::Float(3.0))),
            ("Cloud", "albedo", colour),
            ("Cloud", "height_falloff", Some(Variant::Float(0.5))),
            ("Cloud", "material", None),
            ("Bare", "density", Some(Variant::Float(0.0))),
        ] {
            assert_eq!(got(&t, node, key), value, "{node} {key}");
        }
    }

    #[test]
    fn a_world_environment_keeps_its_sky_and_fog() {
        let t = scene(
            "[sub_resource type=\"ProceduralSkyMaterial\" id=\"m\"]\n\
             sky_top_color = Color(0, 0, 1, 1)\n\
             ground_bottom_color = Color(0, 1, 0, 1)\n\
             [sub_resource type=\"Sky\" id=\"s\"]\n\
             sky_material = SubResource(\"m\")\n\
             [sub_resource type=\"Environment\" id=\"e\"]\n\
             background_mode = 2\n\
             sky = SubResource(\"s\")\n\
             fog_enabled = true\n\
             fog_density = 0.05\n\
             ambient_light_source = 1\n\
             ambient_light_color = Color(1, 1, 1, 1)\n\
             ssao_enabled = true\n\
             ssr_enabled = true\n\
             ssao_radius = 0.5\n\
             [node name=\"Root\" type=\"Node3D\"]\n\
             [node name=\"World\" type=\"WorldEnvironment\" parent=\".\"]\n\
             environment = SubResource(\"e\")\n",
        );
        let colour = |key| got(&t, "World", key);
        assert_eq!(colour("sky_enabled"), Some(Variant::Bool(true)));
        assert_eq!(
            colour("sky_top_color"),
            Some(Variant::Color(Color::new(0.0, 0.0, 1.0, 1.0)))
        );
        assert_eq!(
            colour("ground_color"),
            Some(Variant::Color(Color::new(0.0, 1.0, 0.0, 1.0)))
        );
        assert_eq!(got(&t, "World", "fog_density"), Some(Variant::Float(0.05)));
        assert_eq!(got(&t, "World", "ssao_enabled"), Some(Variant::Bool(true)));
        assert_eq!(got(&t, "World", "ssr_enabled"), Some(Variant::Bool(true)));
        assert_eq!(got(&t, "World", "ssao_radius"), Some(Variant::Float(0.5)));
        // Its light from all around is switched off, whatever colour is left written.
        assert_eq!(
            colour("ambient_light_color"),
            Some(Variant::Color(Color::new(0.0, 0.0, 0.0, 1.0)))
        );
        assert_eq!(
            got(&t, "World", "ambient_light_sky_contribution"),
            Some(Variant::Float(0.0))
        );
    }

    #[test]
    fn a_panorama_sky_keeps_its_picture() {
        let t = scene(
            "[ext_resource type=\"Texture2D\" path=\"res://sky.png\" id=\"1\"]\n\
             [sub_resource type=\"PanoramaSkyMaterial\" id=\"m\"]\n\
             panorama = ExtResource(\"1\")\n\
             [sub_resource type=\"Sky\" id=\"s\"]\n\
             sky_material = SubResource(\"m\")\n\
             [sub_resource type=\"Environment\" id=\"e\"]\n\
             background_mode = 2\n\
             sky = SubResource(\"s\")\n\
             [node name=\"Root\" type=\"Node3D\"]\n\
             [node name=\"World\" type=\"WorldEnvironment\" parent=\".\"]\n\
             environment = SubResource(\"e\")\n",
        );
        let picture = Variant::Str("res://sky.png".into());
        assert_eq!(got(&t, "World", "sky_panorama"), Some(picture));
    }

    #[test]
    fn a_see_through_material_and_the_look_of_particles_come_along() {
        let t = scene(
            "[ext_resource type=\"Texture2D\" path=\"res://puff.png\" id=\"1\"]\n\
             [sub_resource type=\"StandardMaterial3D\" id=\"smoke\"]\ntransparency = 1\n\
             proximity_fade_enabled = true\nproximity_fade_distance = 0.4\n\
             shading_mode = 0\nbillboard_mode = 3\nparticles_anim_h_frames = 4\n\
             particles_anim_v_frames = 2\nalbedo_texture = ExtResource(\"1\")\n\
             [sub_resource type=\"QuadMesh\" id=\"q\"]\nmaterial = SubResource(\"smoke\")\n\
             size = Vector2(0.5, 0.25)\n\
             [sub_resource type=\"StandardMaterial3D\" id=\"leaf\"]\ntransparency = 2\n\
             alpha_scissor_threshold = 0.3\ncull_mode = 2\n\
             [sub_resource type=\"StandardMaterial3D\" id=\"ray\"]\nblend_mode = 1\n\
             [sub_resource type=\"BoxMesh\" id=\"b\"]\n\
             [node name=\"Root\" type=\"Node3D\"]\n\
             [node name=\"Smoke\" type=\"GPUParticles3D\" parent=\".\"]\n\
             draw_pass_1 = SubResource(\"q\")\n\
             [node name=\"Leaf\" type=\"MeshInstance3D\" parent=\".\"]\n\
             mesh = SubResource(\"b\")\nmaterial_override = SubResource(\"leaf\")\n\
             [node name=\"Ray\" type=\"MeshInstance3D\" parent=\".\"]\n\
             mesh = SubResource(\"b\")\nmaterial_override = SubResource(\"ray\")\n",
        );
        for (path, key, value) in [
            ("Smoke", "mesh", Variant::from("quad")),
            ("Smoke", "size", Variant::Vec3(Vec3::new(0.5, 0.25, 1.0))),
            ("Smoke", "texture", Variant::from("res://puff.png")),
            ("Smoke", "alpha_mode", Variant::from("mix")),
            ("Smoke", "soft_distance", Variant::Float(0.4)),
            ("Smoke", "unlit", Variant::Bool(true)),
            ("Smoke", "billboard", Variant::Int(1)),
            ("Smoke", "hframes", Variant::Int(4)),
            ("Smoke", "vframes", Variant::Int(2)),
            ("Leaf", "alpha_mode", Variant::from("cut")),
            ("Leaf", "alpha_cutoff", Variant::Float(0.3)),
            ("Leaf", "double_sided", Variant::Bool(true)),
            ("Ray", "alpha_mode", Variant::from("add")),
        ] {
            assert_eq!(got(&t, path, key), Some(value), "{path} {key}");
        }
    }

    #[test]
    fn a_particle_material_becomes_the_settings_of_its_emitter() {
        let scene = scene(
            "[sub_resource type=\"Curve\" id=\"c\"]\n\
             _data = [Vector2(0, 1), 0.0, 0.0, 0, 0, Vector2(1, 0), 0.0, 0.0, 0, 0]\n\
             [sub_resource type=\"CurveTexture\" id=\"t\"]\ncurve = SubResource(\"c\")\n\
             [sub_resource type=\"ParticleProcessMaterial\" id=\"p\"]\n\
             radial_accel_min = -4.0\ncollision_mode = 1\nscale_curve = SubResource(\"t\")\n\
             direction = Vector3(0, -1, 0)\ngravity = Vector3(0, 98, 0)\nspread = 10.0\n\
             initial_velocity_min = 5.0\nscale_min = 2.0\nemission_shape = 3\n\
             emission_box_extents = Vector3(4, 5, 6)\n\
             [node name=\"Root\" type=\"Node2D\"]\n\
             [node name=\"Sparks\" type=\"GPUParticles2D\" parent=\".\"]\n\
             process_material = SubResource(\"p\")\n",
        );
        let sparks = scene.find(scene.root(), "Sparks").unwrap();
        let got = |key: &str| scene.property(sparks, key).cloned();
        assert_eq!(got("direction"), Some(Variant::Vec2(Vec2::new(0.0, -1.0))));
        assert_eq!(got("gravity"), Some(Variant::Vec2(Vec2::new(0.0, 98.0))));
        assert_eq!(got("initial_velocity_min"), Some(Variant::Float(5.0)));
        assert_eq!(got("scale_amount_min"), Some(Variant::Float(2.0)));
        assert_eq!(got("scale_amount_max"), Some(Variant::Float(1.0)));
        assert_eq!(
            got("emission_rect_extents"),
            Some(Variant::Vec2(Vec2::new(4.0, 5.0)))
        );
        assert_eq!(got("process_material"), None);
        assert_eq!(got("radial_accel_min"), Some(Variant::Float(-4.0)));
        assert_eq!(got("collision_mode"), Some(Variant::Int(1)));
        assert!(matches!(got("scale_amount_curve"), Some(Variant::Array(a)) if a.len() == 2));
    }

    #[test]
    fn an_emitter_started_by_another_says_whose_particles_it_is_born_from() {
        let read = |mode: &str| {
            scene(&format!(
                "[sub_resource type=\"ParticleProcessMaterial\" id=\"p\"]\n\
                 sub_emitter_mode = {mode}\nsub_emitter_frequency = 5.0\n\
                 sub_emitter_amount_at_end = 40\nsub_emitter_keep_velocity = true\n\
                 [node name=\"Root\" type=\"Node3D\"]\n\
                 [node name=\"Rocket\" type=\"GPUParticles3D\" parent=\".\"]\nlifetime = 2.0\n\
                 process_material = SubResource(\"p\")\nsub_emitter = NodePath(\"../Burst\")\n\
                 [node name=\"Burst\" type=\"GPUParticles3D\" parent=\".\"]\n"
            ))
        };
        for (mode, when, amount) in [("2", 0, 40), ("1", 1, 10)] {
            let t = read(mode);
            let burst = t.find(t.root(), "Burst").unwrap();
            let got = |key: &str| t.property(burst, key).cloned();
            assert_eq!(got("born_from"), Some(Variant::Str("../Rocket".into())));
            assert_eq!(got("born_when"), Some(Variant::Int(when)));
            assert_eq!(got("amount"), Some(Variant::Int(amount)));
            assert_eq!(got("born_speed_kept"), Some(Variant::Float(1.0)));
            let rocket = t.find(t.root(), "Rocket").unwrap();
            assert_eq!(t.property(rocket, "sub_emitter"), None);
        }
        // One started on birth is not something Orbe does: it is left as it came.
        let t = read("4");
        let rocket = t.find(t.root(), "Rocket").unwrap();
        assert!(t.property(rocket, "sub_emitter").is_some());
    }
}
