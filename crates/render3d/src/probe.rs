// SPDX-License-Identifier: MIT
//! Places a scene is looked at from all around, so that what is near shows in shiny things though
//! the picture does not hold it, and so that light thrown back by a wall colours what stands by it.
//!
//! A [`Probe`] is a box. Six pictures are drawn from its middle and laid out as a [`ProbeLight`]:
//! one sharp table and the same blurred ones as [`crate::SkyLight`]. The processor works them out,
//! so both renderers read the same.

use crate::coat::Moves;
use crate::light::{rig, Rig};
use crate::model::Blend;
use crate::orbit::face_camera;
use crate::raster::{sides, Lighting, Side};
use crate::scene::{color, float, layers, Camera3d, Scene3d, ALL_LAYERS};
use crate::shadow::Maps;
use crate::skylight::{looked_up, towards, SkyLight, Surroundings};
use crate::{LightKind, Object};
use orbe_collision::space::vector;
use orbe_core::{Handle, Variant};
use orbe_math::{Mat4, Vec3};
use orbe_scene::{Node, SceneTree};
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::sync::Arc;

/// The node that places one.
pub(crate) const KIND: &str = "ReflectionProbe";
/// Most probes of a scene; later ones are ignored.
pub const MAX_PROBES: usize = 16;
/// Directions round the horizon in the sharp table of a [`ProbeLight`].
pub const PROBE_COLUMNS: usize = 512;
/// Directions from straight up to straight down in the sharp table of a [`ProbeLight`].
pub const PROBE_ROWS: usize = 256;
/// Samples along one side of each of the six pictures.
const SIDE: usize = 192;
/// Times light goes from surface to surface.
const BOUNCES: usize = 2;
/// Pictures between one look and the next where there are no threads to look on.
const PAUSE: u32 = 30;

/// Where the soft light inside a probe's box comes from.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Soft {
    /// There is none.
    None,
    /// What the probe sees all around.
    #[default]
    Around,
    /// One colour of linear light.
    Color([f32; 3]),
}

/// A box in the world whose surfaces show what is seen from its middle.
#[derive(Clone, Debug, PartialEq)]
pub struct Probe {
    /// The scene node it was read from, when it came from one.
    pub source: Option<Handle<Node>>,
    /// Local to world transform. The box is around its origin.
    pub world: Mat4,
    /// The sides of the box.
    pub size: Vec3,
    /// Where it looks from, in local space.
    pub origin: Vec3,
    /// How far inside the box it takes to count in full.
    pub blend: f32,
    /// How far it sees; nothing for as far as there is something.
    pub reach: f32,
    /// How bright what it sees is.
    pub intensity: f32,
    /// What it sees is taken to be on the sides of the box, as in a room, rather than far away.
    pub boxed: bool,
    /// Neither the sky nor the scene's ambient light gets in.
    pub interior: bool,
    /// The lights cast shadows on what it sees.
    pub shadows: bool,
    /// It looks again whenever something changes, and not only at first.
    pub always: bool,
    /// Where its soft light comes from.
    pub soft: Soft,
    /// The layers it sees, one bit each.
    pub layers: u32,
    /// What it saw. Without it the probe does nothing; [`Probes::look`] fills it.
    pub light: Option<Arc<ProbeLight>>,
}

impl Default for Probe {
    fn default() -> Probe {
        Probe {
            source: None,
            world: Mat4::IDENTITY,
            size: Vec3::new(20.0, 20.0, 20.0),
            origin: Vec3::ZERO,
            blend: 1.0,
            reach: 0.0,
            intensity: 1.0,
            boxed: false,
            interior: false,
            shadows: true,
            always: false,
            soft: Soft::Around,
            layers: ALL_LAYERS,
            light: None,
        }
    }
}

/// Reads the probe `h` places at `world`.
pub(crate) fn read(tree: &SceneTree, h: Handle<Node>, world: Mat4) -> Probe {
    let d = Probe::default();
    let or = |key: &str, d: f32| float(tree, h, key).unwrap_or(d);
    let on = |key: &str, d: bool| match tree.property(h, key) {
        Some(Variant::Bool(b)) => *b,
        _ => d,
    };
    let number = |key: &str, d: i64| match tree.property(h, key) {
        Some(Variant::Int(i)) => *i,
        _ => d,
    };
    let soft = match number("ambient_mode", 1) {
        0 => Soft::None,
        2 => {
            let energy = or("ambient_color_energy", 1.0).max(0.0);
            let c = color(tree, h, "ambient_color");
            Soft::Color(c.map_or([0.0; 3], |c| [c.r, c.g, c.b].map(|v| v.max(0.0) * energy)))
        }
        _ => Soft::Around,
    };
    Probe {
        source: Some(h),
        world,
        size: vector(tree, h, "size").unwrap_or(d.size),
        origin: vector(tree, h, "origin_offset").unwrap_or(d.origin),
        blend: or("blend_distance", d.blend).max(0.0),
        reach: or("max_distance", d.reach).max(0.0),
        intensity: or("intensity", d.intensity).max(0.0),
        boxed: on("box_projection", d.boxed),
        interior: on("interior", d.interior),
        shadows: on("enable_shadows", d.shadows),
        always: number("update_mode", 0) == 1,
        soft,
        layers: layers(tree, h, "cull_mask", ALL_LAYERS),
        light: None,
    }
}

/// The light a [`Probe`] saw, in linear light.
#[derive(Clone, Debug, PartialEq)]
pub struct ProbeLight {
    sharp: Vec<[f32; 3]>,
    blurred: SkyLight,
}

impl ProbeLight {
    fn new(look: &dyn Fn(Vec3) -> [f32; 3], soft: Soft, intensity: f32) -> ProbeLight {
        let mut sharp = Vec::with_capacity(PROBE_COLUMNS * PROBE_ROWS);
        for row in 0..PROBE_ROWS {
            for column in 0..PROBE_COLUMNS {
                let mut sum = [0.0; 3];
                for (dx, dy) in [(0.25, 0.25), (0.75, 0.25), (0.25, 0.75), (0.75, 0.75)] {
                    let way = towards(
                        (column as f32 + dx) / PROBE_COLUMNS as f32,
                        (row as f32 + dy) / PROBE_ROWS as f32,
                    );
                    for (s, c) in sum.iter_mut().zip(look(way)) {
                        *s += c * 0.25 * intensity;
                    }
                }
                sharp.push(sum);
            }
        }
        let seen = |way| looked_up(&sharp, PROBE_COLUMNS, way);
        let mut blurred = SkyLight::seen_by(&seen, 1.0);
        match soft {
            Soft::Around => {}
            Soft::None => blurred.fill_soft([0.0; 3]),
            Soft::Color(c) => blurred.fill_soft(c),
        }
        ProbeLight { sharp, blurred }
    }

    /// What is seen all around: [`PROBE_ROWS`] rows of [`PROBE_COLUMNS`] colours.
    pub fn sharp(&self) -> &[[f32; 3]] {
        &self.sharp
    }

    /// The same through growing roughness, and last the soft light.
    pub fn blurred(&self) -> &SkyLight {
        &self.blurred
    }
}

/// A probe made ready to shade with.
#[derive(Clone, Debug, PartialEq)]
pub struct Placed {
    /// World space to the box, whose sides are at -1 and 1.
    pub to_box: Mat4,
    /// Half its sides, as long as they are in the world.
    pub half: Vec3,
    /// Where it looks from, in the world.
    pub from: Vec3,
    /// How far inside the box it takes to count in full.
    pub blend: f32,
    /// What it sees is on the sides of the box.
    pub boxed: bool,
    /// What it saw.
    pub light: Arc<ProbeLight>,
}

fn components(v: Vec3) -> [f32; 3] {
    [v.x, v.y, v.z]
}

impl Placed {
    /// How much a probe counts at `position`, up to 1.
    fn share(&self, position: Vec3) -> f32 {
        let p = components(self.to_box.transform_point(position));
        let inside = p
            .into_iter()
            .zip(components(self.half))
            .map(|(p, half)| (1.0 - p.abs()) * half)
            .fold(f32::INFINITY, f32::min);
        if inside.is_nan() || inside <= 0.0 {
            0.0
        } else if self.blend > 0.0 {
            (inside / self.blend).min(1.0)
        } else {
            1.0
        }
    }

    /// The way from the probe to what is seen from `position` along `way`.
    fn way(&self, position: Vec3, way: Vec3) -> Vec3 {
        if !self.boxed {
            return way;
        }
        let p = components(self.to_box.transform_point(position));
        let d = components(self.to_box.transform_vector(way));
        let mut far = f32::INFINITY;
        for (p, d) in p.into_iter().zip(d) {
            if d.abs() > 1e-6 {
                far = far.min((d.signum() - p) / d);
            }
        }
        if far.is_finite() {
            position + way * far.max(0.0) - self.from
        } else {
            way
        }
    }
}

/// The probes of a scene that have seen something, the first [`MAX_PROBES`] of them.
pub fn placed(scene: &Scene3d) -> Vec<Placed> {
    let ready = scene.probes.iter().take(MAX_PROBES).filter_map(|probe| {
        let light = Arc::clone(probe.light.as_ref()?);
        let half = probe.size * 0.5;
        let long = |axis| probe.world.transform_vector(axis).length();
        let real = Vec3::new(
            half.x * long(Vec3::X),
            half.y * long(Vec3::Y),
            half.z * long(Vec3::Z),
        );
        if !(real.is_finite() && real.x > 1e-4 && real.y > 1e-4 && real.z > 1e-4) {
            return None;
        }
        let to_box = Mat4::from_scale(Vec3::new(1.0 / half.x, 1.0 / half.y, 1.0 / half.z))
            * probe.world.inverse()?;
        let from = probe.world.transform_point(probe.origin);
        let all_well = to_box.cols.iter().flatten().all(|v| v.is_finite()) && from.is_finite();
        all_well.then(|| Placed {
            to_box,
            half: real,
            from,
            blend: probe.blend.max(0.0),
            boxed: probe.boxed,
            light,
        })
    });
    ready.collect()
}

/// `without` where no probe reaches, what `with` says of each where some do.
pub(crate) fn blended(
    probes: &[Placed],
    position: Vec3,
    without: [f32; 3],
    with: impl Fn(&Placed) -> [f32; 3],
) -> [f32; 3] {
    let (mut sum, mut total) = ([0.0; 3], 0.0);
    for probe in probes {
        let share = probe.share(position);
        if share > 0.0 {
            for (s, c) in sum.iter_mut().zip(with(probe)) {
                *s += c * share;
            }
            total += share;
        }
    }
    let left = (1.0 - total).max(0.0);
    let mut out = without;
    for (o, s) in out.iter_mut().zip(sum) {
        *o = *o * left + s / f32::max(total, 1.0);
    }
    out
}

impl Placed {
    pub(crate) fn soft(&self, normal: Vec3) -> [f32; 3] {
        self.light.blurred.soft(normal)
    }

    pub(crate) fn reflected(&self, position: Vec3, way: Vec3, roughness: f32) -> [f32; 3] {
        let way = self.way(position, way);
        self.light.blurred.reflected(way, roughness, &|way| {
            looked_up(&self.light.sharp, PROBE_COLUMNS, way)
        })
    }
}

/// The six ways a probe looks: ahead and up.
const WAYS: [(Vec3, Vec3); 6] = [
    (Vec3::new(1.0, 0.0, 0.0), Vec3::Y),
    (Vec3::new(-1.0, 0.0, 0.0), Vec3::Y),
    (Vec3::Y, Vec3::Z),
    (Vec3::new(0.0, -1.0, 0.0), Vec3::Z),
    (Vec3::new(0.0, 0.0, 1.0), Vec3::Y),
    (Vec3::new(0.0, 0.0, -1.0), Vec3::Y),
];

/// Half of what each picture spans at a distance of one: a little more than a sixth of all, so
/// there are samples on both sides of where two of them meet.
const SPAN: f32 = 1.0 + 2.0 / SIDE as f32;

fn camera(from: Vec3, (ahead, up): (Vec3, Vec3), reach: f32, layers: u32) -> Camera3d {
    let right = ahead.cross(up);
    let column = |v: Vec3| [v.x, v.y, v.z, 0.0];
    let mut world = Mat4::IDENTITY;
    world.cols = [
        column(right),
        column(up),
        column(-ahead),
        [from.x, from.y, from.z, 1.0],
    ];
    Camera3d {
        world,
        fov_y: 2.0 * SPAN.atan(),
        tall: None,
        drawn_back: 0.0,
        near: 0.02,
        far: if reach > 0.02 { reach } else { 10_000.0 },
        layers,
    }
}

/// The colour six pictures show towards `way`.
fn among(pictures: &[Vec<[f32; 3]>], way: Vec3) -> [f32; 3] {
    let [x, y, z] = components(way);
    let (ax, ay, az) = (x.abs(), y.abs(), z.abs());
    let i = if ax >= ay && ax >= az {
        usize::from(x < 0.0)
    } else if ay >= az {
        2 + usize::from(y < 0.0)
    } else {
        4 + usize::from(z < 0.0)
    };
    let (Some(picture), Some(&(ahead, up))) = (pictures.get(i), WAYS.get(i)) else {
        return [0.0; 3];
    };
    let far = way.dot(ahead).max(1e-6) * SPAN;
    let place = |v: f32| ((v / far * 0.5 + 0.5) * SIDE as f32 - 0.5).clamp(0.0, SIDE as f32 - 1.0);
    let (x, y) = (place(way.dot(ahead.cross(up))), place(-way.dot(up)));
    let (x0, y0) = (x as usize, y as usize);
    let at = |dx: usize, dy: usize| {
        let i = (y0 + dy).min(SIDE - 1) * SIDE + (x0 + dx).min(SIDE - 1);
        picture.get(i).copied().unwrap_or([0.0; 3])
    };
    let (fx, fy) = (x - x0 as f32, y - y0 as f32);
    let mut out = [0.0; 3];
    for (c, part) in [
        (at(0, 0), (1.0 - fx) * (1.0 - fy)),
        (at(1, 0), fx * (1.0 - fy)),
        (at(0, 1), (1.0 - fx) * fy),
        (at(1, 1), fx * fy),
    ] {
        for (o, c) in out.iter_mut().zip(c) {
            *o += c * part;
        }
    }
    out
}

/// What the probes `which` of `scene` see. Those that are not asked for light it with what they
/// saw before.
fn look(scene: &Scene3d, which: &[usize]) -> Vec<Arc<ProbeLight>> {
    let mut scene = scene.clone();
    // Six ways are looked at, so no picture is the one the shadows are made finest for.
    scene.camera = None;
    // What is see-through is left out, so those that turn to the camera are the only ones to.
    scene.objects.retain(|o| o.skin.blend == Blend::Opaque);
    let wanted: Vec<Probe> = which
        .iter()
        .filter_map(|&i| scene.probes.get(i).cloned())
        .collect();
    let outside = Surroundings::of(&scene);
    let inside = Surroundings::dark();
    // The lights with their shadows and without.
    let mut lit: [Option<(Rig, Maps)>; 2] = [None, None];
    let mut out: Vec<Arc<ProbeLight>> = Vec::new();
    for _ in 0..BOUNCES {
        let around = placed(&scene);
        out.clear();
        for probe in &wanted {
            let slot = lit.get_mut(usize::from(probe.shadows));
            let (rig, maps) = slot.and_then(Option::take).unwrap_or_else(|| {
                let mut plain = scene.clone();
                for light in &mut plain.lights {
                    light.shadows &= probe.shadows;
                }
                let rig = rig(&plain, 1.0);
                let maps = Maps::new(&plain, &Moves::of(&plain, |_| true), &rig);
                (rig, maps)
            });
            let from = probe.world.transform_point(probe.origin);
            let surroundings = if probe.interior { &inside } else { &outside };
            let lighting = Lighting::for_probe(rig, maps, surroundings.with(around.clone()));
            let views = WAYS.map(|way| {
                let camera = camera(from, way, probe.reach, probe.layers);
                let turned = scene.objects.iter().any(|o| o.facing.is_some()).then(|| {
                    let mut turned = scene.clone();
                    face_camera(&mut turned, &camera);
                    turned
                });
                Side { camera, turned }
            });
            let (pictures, lighting) = sides(&scene, views, lighting, SIDE);
            if let Some(slot) = lit.get_mut(usize::from(probe.shadows)) {
                *slot = Some((lighting.rig, lighting.maps));
            }
            let light = ProbeLight::new(&|way| among(&pictures, way), probe.soft, probe.intensity);
            out.push(Arc::new(light));
        }
        for (&i, light) in which.iter().zip(&out) {
            if let Some(probe) = scene.probes.get_mut(i) {
                probe.light = Some(Arc::clone(light));
            }
        }
    }
    out
}

/// When a scene is being drawn, which says how soon its probes look.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum When {
    /// For one picture: every probe looks before it is drawn.
    Now,
    /// While it is worked on: every probe looks whenever something changes, on a thread of its
    /// own, and shows what it saw last until it is done.
    Editing,
    /// In a game, with a number that tells one scene of it from the next. Every probe looks before
    /// the first picture; those that always look do so on a thread of their own afterwards.
    Playing(u64),
}

/// What one probe saw, and of what.
#[derive(Clone)]
struct Held {
    source: Option<Handle<Node>>,
    /// The probe itself, and the scene of the game it is in.
    own: u64,
    /// The scene.
    content: u64,
    light: Arc<ProbeLight>,
}

/// What the probes of a scene saw, kept from one picture to the next.
#[derive(Default)]
pub struct Probes {
    held: Vec<Held>,
    /// The look that goes on.
    working: Option<Receiver<Vec<Held>>>,
    /// Pictures left before the next look, where looks cannot go on by themselves.
    pause: u32,
}

impl Probes {
    /// Takes what the look that goes on saw, if it has ended. Whether there is something new.
    pub fn news(&mut self) -> bool {
        let Some(working) = &self.working else {
            return false;
        };
        match working.try_recv() {
            Ok(seen) => {
                self.keep(seen);
                self.working = None;
                true
            }
            Err(TryRecvError::Empty) => false,
            Err(TryRecvError::Disconnected) => {
                self.working = None;
                false
            }
        }
    }

    /// Whether a look goes on, so there will be [`Probes::news`].
    pub fn busy(&self) -> bool {
        self.working.is_some()
    }

    fn keep(&mut self, seen: Vec<Held>) {
        for new in seen {
            match self.held.iter_mut().find(|h| h.source == new.source) {
                Some(old) => *old = new,
                None => self.held.push(new),
            }
        }
    }

    /// Gives the probes of `scene` what they saw, looking again where that is due.
    pub fn look(&mut self, scene: &mut Scene3d, when: When) {
        self.news();
        if scene.probes.is_empty() {
            self.held.clear();
            return;
        }
        scene.probes.truncate(MAX_PROBES);
        self.held
            .retain(|h| scene.probes.iter().any(|p| p.source == h.source));
        let content = content_of(scene);
        let mut due = Vec::new();
        let mut first = false;
        for (i, probe) in scene.probes.iter().enumerate() {
            let own = own_of(probe, when);
            let held = self.held.iter_mut().find(|h| h.source == probe.source);
            let Some(held) = held else {
                first = true;
                due.push((i, own));
                continue;
            };
            if held.content == content {
                held.own = own;
            }
            let once = matches!(when, When::Playing(_)) && !probe.always;
            let fresh = held.content == content || (once && held.own == own);
            if !fresh {
                // Another scene of the game, whose first picture waits too.
                first |= once;
                due.push((i, own));
            }
        }
        if !due.is_empty() {
            let wait = when == When::Now || (first && when != When::Editing);
            if wait {
                let seen = seen(scene, &due, content);
                self.working = None;
                self.keep(seen);
            } else if self.working.is_none() {
                self.begin(scene, due, content);
            }
        }
        for probe in &mut scene.probes {
            let held = self.held.iter().find(|h| h.source == probe.source);
            probe.light = held.map(|h| Arc::clone(&h.light));
        }
    }

    /// Looks on a thread of its own, or now and then where there are none.
    fn begin(&mut self, scene: &Scene3d, due: Vec<(usize, u64)>, content: u64) {
        if self.pause > 0 {
            self.pause -= 1;
            return;
        }
        // Those that need not look light what the others see.
        let mut copy = scene.clone();
        for probe in &mut copy.probes {
            let held = self.held.iter().find(|h| h.source == probe.source);
            probe.light = held.map(|h| Arc::clone(&h.light));
        }
        let copy = Arc::new(copy);
        let (send, receive) = channel();
        let (theirs, jobs) = (Arc::clone(&copy), due.clone());
        let thread = std::thread::Builder::new().name("orbe probes".into());
        let started = thread.spawn(move || {
            // Nobody waits for it any more when the window has gone.
            let _ = send.send(seen(&theirs, &jobs, content));
        });
        if started.is_ok() {
            self.working = Some(receive);
        } else {
            let seen = seen(&copy, &due, content);
            self.keep(seen);
            self.pause = PAUSE;
        }
    }
}

fn seen(scene: &Scene3d, due: &[(usize, u64)], content: u64) -> Vec<Held> {
    let which: Vec<usize> = due.iter().map(|(i, _)| *i).collect();
    due.iter()
        .zip(look(scene, &which))
        .filter_map(|(&(i, own), light)| {
            Some(Held {
                source: scene.probes.get(i)?.source,
                own,
                content,
                light,
            })
        })
        .collect()
}

/// Numbers and the like, boiled down to one number.
struct Sum(DefaultHasher);

impl Sum {
    fn new() -> Sum {
        Sum(DefaultHasher::new())
    }

    fn floats(&mut self, floats: impl IntoIterator<Item = f32>) {
        for v in floats {
            v.to_bits().hash(&mut self.0);
        }
    }

    fn matrix(&mut self, m: &Mat4) {
        self.floats(m.cols.iter().flatten().copied());
    }

    fn probe(&mut self, p: &Probe) {
        self.matrix(&p.world);
        self.floats(components(p.size));
        self.floats(components(p.origin));
        self.floats([p.blend, p.reach, p.intensity]);
        p.layers.hash(&mut self.0);
        [p.boxed, p.interior, p.shadows].hash(&mut self.0);
        match p.soft {
            Soft::None => 0u8.hash(&mut self.0),
            Soft::Around => 1u8.hash(&mut self.0),
            Soft::Color(c) => self.floats(c),
        }
    }

    fn object(&mut self, o: &Object, time: f32) {
        // What turns to the camera is told by its place alone, as the camera is not in the sum.
        match o.facing {
            Some(_) => self.floats(components(o.world.transform_point(Vec3::ZERO))),
            None => self.matrix(&o.world),
        }
        let m = &o.material;
        self.floats([m.albedo.r, m.albedo.g, m.albedo.b, m.albedo.a]);
        self.floats([m.metallic, m.roughness]);
        self.floats([m.emission.r, m.emission.g, m.emission.b]);
        (m.unlit, o.skin.double_sided).hash(&mut self.0);
        self.floats(o.skin.cutoff);
        let of = |t: Option<&Arc<_>>| t.map_or(0, |t| Arc::as_ptr(t) as usize);
        let normal = o.skin.normal.as_ref();
        [
            of(o.skin.texture.as_ref()),
            of(normal.map(|(map, _)| map)),
            of(o.skin.glow.as_ref()),
            of(o.skin.metal_rough.as_ref()),
        ]
        .hash(&mut self.0);
        self.floats(normal.map(|(_, strength)| *strength));
        if let Some(coat) = o.skin.coat.as_deref() {
            (Arc::as_ptr(&coat.paint) as usize).hash(&mut self.0);
            self.floats(coat.values.all().iter().flatten().copied());
            coat.pictures
                .each_ref()
                .map(|p| of(p.as_ref()))
                .hash(&mut self.0);
            self.floats([coat.left]);
            // One that is always on the move is looked at again each time.
            if coat.paint.is_alive() {
                self.floats([time]);
            }
        }
        // Some shapes are made anew for every picture, so a mesh is told by some of its corners.
        let corners = o.mesh.positions();
        (corners.len(), o.mesh.indices().len()).hash(&mut self.0);
        for p in corners.iter().step_by(corners.len() / 48 + 1) {
            self.floats(components(*p));
        }
    }
}

fn own_of(probe: &Probe, when: When) -> u64 {
    let mut sum = Sum::new();
    sum.probe(probe);
    match when {
        When::Playing(scene) => scene.hash(&mut sum.0),
        _ => u64::MAX.hash(&mut sum.0),
    }
    sum.0.finish()
}

/// All that probes can see of a scene, as one number.
fn content_of(scene: &Scene3d) -> u64 {
    let mut sum = Sum::new();
    for object in &scene.objects {
        if object.skin.blend == Blend::Opaque && !object.skin.passing {
            sum.object(object, scene.time);
            object.showing.hash(&mut sum.0);
        }
    }
    for light in &scene.lights {
        match light.kind {
            LightKind::Directional { direction } => sum.floats(components(direction)),
            LightKind::Point {
                position,
                range,
                attenuation,
            } => {
                sum.floats(components(position));
                sum.floats([range, attenuation]);
            }
            LightKind::Spot {
                position,
                direction,
                range,
                attenuation,
                angle,
                angle_attenuation,
            } => {
                sum.floats(components(position));
                sum.floats(components(direction));
                sum.floats([range, attenuation, angle, angle_attenuation]);
            }
            LightKind::Area {
                position,
                right,
                up,
                range,
                attenuation,
            } => {
                sum.floats(components(position));
                sum.floats(components(right));
                sum.floats(components(up));
                sum.floats([range, attenuation]);
            }
        }
        sum.floats([light.color.r, light.color.g, light.color.b]);
        sum.floats([light.energy, light.blur, light.shine, light.darkness]);
        light.shadows.hash(&mut sum.0);
        (light.layers, light.casters).hash(&mut sum.0);
        if let Some(thrown) = &light.projector {
            (Arc::as_ptr(&thrown.slide) as usize).hash(&mut sum.0);
            sum.floats(components(thrown.right));
            sum.floats(components(thrown.up));
        }
    }
    let env = &scene.environment;
    sum.floats([scene.ambient.r, scene.ambient.g, scene.ambient.b]);
    sum.floats([env.sky_light, env.sky_energy]);
    if let Some(sky) = env.sky {
        for c in [sky.top, sky.horizon, sky.ground] {
            sum.floats([c.r, c.g, c.b]);
        }
    }
    let panorama = scene.panorama.as_ref();
    panorama
        .map_or(0, |p| Arc::as_ptr(p) as usize)
        .hash(&mut sum.0);
    for probe in &scene.probes {
        sum.probe(probe);
    }
    sum.0.finish()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{render3d, Light, Material, Mesh, Skin, Sky};
    use orbe_math::Color;

    const BLACK: Color = Color::new(0.0, 0.0, 0.0, 1.0);

    /// A wall two units wide that shines in a colour of its own, `at` a place.
    fn lamp(at: Vec3, size: Vec3, glow: Color) -> Object {
        Object {
            mesh: Arc::new(Mesh::cuboid(size).unwrap()),
            world: Mat4::from_translation(at),
            material: Material {
                albedo: BLACK,
                emission: glow,
                ..Material::default()
            },
            skin: Skin::default(),
            source: None,
            facing: None,
            showing: crate::Showing::default(),
        }
    }

    /// A room of glowing walls, each its own colour, with a probe in the middle.
    fn room() -> (Scene3d, [(Vec3, [f32; 3]); 6]) {
        let sides = WAYS.map(|(ahead, _)| ahead);
        let glows = [
            [2.0, 0.0, 0.0],
            [0.0, 2.0, 0.0],
            [0.0, 0.0, 2.0],
            [1.0, 1.0, 0.0],
            [0.0, 1.0, 1.0],
            [1.0, 0.0, 1.0],
        ];
        let objects = sides.iter().zip(glows).map(|(side, [r, g, b])| {
            let [x, y, z] = components(*side).map(|v| if v == 0.0 { 8.0 } else { 0.2 });
            lamp(*side * 4.0, Vec3::new(x, y, z), Color::new(r, g, b, 1.0))
        });
        let scene = Scene3d {
            objects: objects.collect(),
            ambient: BLACK,
            probes: vec![Probe::default()],
            ..Scene3d::default()
        };
        let mut pairs = [(Vec3::ZERO, [0.0; 3]); 6];
        for ((pair, side), glow) in pairs.iter_mut().zip(sides).zip(glows) {
            *pair = (side, glow);
        }
        (scene, pairs)
    }

    fn near(a: [f32; 3], b: [f32; 3], by: f32) -> bool {
        a.iter().zip(b).all(|(a, b)| (a - b).abs() <= by)
    }

    #[test]
    fn a_probe_sees_each_side_of_a_room_where_it_is() {
        let (mut scene, sides) = room();
        Probes::default().look(&mut scene, When::Now);
        let [probe] = &placed(&scene)[..] else {
            panic!("the probe is ready");
        };
        for (way, glow) in sides {
            let seen = probe.reflected(Vec3::ZERO, way, 0.0);
            // The walls shine a little on one another too.
            assert!(near(seen, glow, 0.08), "{way:?}: {seen:?}");
            // Turned a little to a side it is still the same wall.
            let aside = way + Vec3::new(0.3, 0.2, 0.25);
            assert!(near(probe.reflected(Vec3::ZERO, aside, 0.0), glow, 0.08));
            // A dull surface gets most of what it faces, and some of the rest.
            let soft = probe.soft(way);
            let kept = glow.iter().zip(soft).all(|(g, s)| *g == 0.0 || s > g * 0.4);
            assert!(kept && !near(soft, glow, 0.01), "{way:?}: {soft:?}");
        }
    }

    #[test]
    fn what_a_probe_sees_shows_in_a_mirror_the_picture_shows_nothing_else_of() {
        let red = Color::new(1.0, 0.0, 0.0, 1.0);
        let mut mirror = lamp(Vec3::new(0.0, 0.0, -3.0), Vec3::ONE, BLACK);
        mirror.material = Material {
            albedo: Color::new(1.0, 1.0, 1.0, 1.0),
            metallic: 1.0,
            roughness: 0.0,
            ..Material::default()
        };
        // Behind the camera, where no picture shows it.
        let wall = lamp(Vec3::new(0.0, 0.0, 6.0), Vec3::new(20.0, 20.0, 0.5), red);
        let mut scene = Scene3d {
            objects: vec![mirror, wall],
            camera: Some(Camera3d::default()),
            ambient: BLACK,
            probes: vec![Probe {
                size: Vec3::new(30.0, 30.0, 30.0),
                ..Probe::default()
            }],
            ..Scene3d::default()
        };
        let middle = |s: &Scene3d| render3d(s, 32, 32, BLACK).unwrap().pixel(16, 16).unwrap();
        assert_eq!(middle(&scene)[0], 0);
        Probes::default().look(&mut scene, When::Now);
        let [r, g, b, _] = middle(&scene);
        assert!(r > 200 && g < 10 && b < 10, "{r} {g} {b}");
    }

    #[test]
    fn light_goes_from_a_wall_to_what_stands_by_it() {
        // A white sun on a red floor, and the underside of a slab above it.
        let floor = Object {
            material: Material {
                albedo: Color::new(0.9, 0.05, 0.05, 1.0),
                roughness: 1.0,
                ..Material::default()
            },
            ..lamp(Vec3::new(0.0, -2.0, 0.0), Vec3::new(40.0, 0.2, 40.0), BLACK)
        };
        let mut scene = Scene3d {
            objects: vec![floor],
            lights: vec![Light::directional(
                Vec3::new(0.0, -1.0, 0.0),
                Color::new(1.0, 1.0, 1.0, 1.0),
                3.0,
            )],
            ambient: BLACK,
            probes: vec![Probe::default()],
            ..Scene3d::default()
        };
        Probes::default().look(&mut scene, When::Now);
        let probes = placed(&scene);
        let [r, g, _] = probes[0].soft(-Vec3::Y);
        assert!(r > 0.4 && g < r * 0.2, "{r} {g}");
        let up = probes[0].soft(Vec3::Y);
        assert!(up[0] < 0.02, "{up:?}");
    }

    #[test]
    fn neither_sky_nor_ambient_light_gets_into_an_interior() {
        let white = Color::new(1.0, 1.0, 1.0, 1.0);
        let (mut scene, _) = room();
        for o in &mut scene.objects {
            o.material = Material {
                albedo: white,
                ..Material::default()
            };
        }
        scene.ambient = white;
        scene.environment.sky = Some(Sky {
            top: white,
            horizon: white,
            ground: white,
        });
        scene.environment.sky_light = 1.0;
        let soft = |scene: &Scene3d, interior| {
            let mut scene = scene.clone();
            scene.probes[0].interior = interior;
            Probes::default().look(&mut scene, When::Now);
            placed(&scene)[0].soft(Vec3::Y)[0]
        };
        assert!(soft(&scene, false) > 0.3);
        assert_eq!(soft(&scene, true), 0.0);
        // Unless it is told what light there is.
        scene.probes[0].soft = Soft::Color([0.1, 0.2, 0.3]);
        assert!((soft(&scene, true) - 0.1).abs() < 1e-6);
    }

    #[test]
    fn a_probe_fades_towards_the_sides_of_its_box() {
        let (mut scene, _) = room();
        scene.probes[0].size = Vec3::new(4.0, 4.0, 4.0);
        scene.probes[0].world =
            Mat4::from_translation(Vec3::X * 10.0) * Mat4::from_scale(Vec3::new(2.0, 1.0, 1.0));
        Probes::default().look(&mut scene, When::Now);
        let probe = &placed(&scene)[0];
        let share = |x: f32| probe.share(Vec3::new(10.0 + x, 0.0, 0.0));
        assert_eq!((share(0.0), share(2.9)), (1.0, 1.0));
        assert!((share(3.5) - 0.5).abs() < 1e-4);
        assert_eq!((share(4.0), share(9.0)), (0.0, 0.0));
        let out = blended(std::slice::from_ref(probe), Vec3::ZERO, [0.5; 3], |_| {
            [9.0; 3]
        });
        assert_eq!(out, [0.5; 3]);
    }

    #[test]
    fn in_a_boxed_probe_the_walls_stay_where_they_are() {
        let (mut scene, _) = room();
        scene.probes[0].size = Vec3::new(8.0, 8.0, 8.0);
        scene.probes[0].boxed = true;
        Probes::default().look(&mut scene, When::Now);
        let probe = &placed(&scene)[0];
        // From a corner of the room, straight ahead is a place on the wall and not a direction.
        let to = probe.way(Vec3::new(3.0, 0.0, 0.0), -Vec3::Z);
        assert!((to - Vec3::new(3.0, 0.0, -4.0)).length() < 1e-4);
    }

    /// Asks until the look that goes on has ended.
    fn settle(probes: &mut Probes) {
        for _ in 0..2000 {
            if !probes.busy() || probes.news() {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        panic!("a look never ended");
    }

    #[test]
    fn in_a_game_a_probe_looks_once_unless_it_always_does() {
        let (start, _) = room();
        let up = |s: &Scene3d| s.probes[0].light.as_ref().unwrap().blurred().soft(Vec3::Y);
        for always in [false, true] {
            let mut probes = Probes::default();
            let mut scene = start.clone();
            scene.probes[0].always = always;
            probes.look(&mut scene, When::Playing(1));
            let first = up(&scene);
            // The ceiling goes out.
            scene.objects[2].material.emission = BLACK;
            probes.look(&mut scene, When::Playing(1));
            assert_eq!(probes.busy(), always);
            settle(&mut probes);
            probes.look(&mut scene, When::Playing(1));
            assert_eq!(up(&scene) != first, always);
            assert!(!probes.busy());
            // Another scene is looked at before its first picture.
            probes.look(&mut scene, When::Playing(2));
            assert!(!probes.busy() && up(&scene)[2] < first[2]);
        }
    }

    #[test]
    fn while_a_scene_is_edited_a_probe_follows_on_its_own_thread() {
        let (mut scene, _) = room();
        let mut probes = Probes::default();
        probes.look(&mut scene, When::Editing);
        assert!(probes.busy() && scene.probes[0].light.is_none());
        settle(&mut probes);
        probes.look(&mut scene, When::Editing);
        assert!(!probes.busy() && scene.probes[0].light.is_some());
        // Playing the same scene needs no other look.
        let seen = scene.probes[0].light.clone().unwrap();
        probes.look(&mut scene, When::Playing(7));
        assert!(Arc::ptr_eq(&seen, scene.probes[0].light.as_ref().unwrap()));
        scene.probes.clear();
        probes.look(&mut scene, When::Editing);
        assert!(probes.held.is_empty());
    }

    #[test]
    fn a_node_says_what_its_probe_does() {
        let mut t = SceneTree::new("Root", "Node3D").unwrap();
        let root = t.root();
        let h = t.add_child(root, "Probe", KIND).unwrap();
        let plain = crate::build_scene3d(&t).probes;
        let expected = Probe {
            source: Some(h),
            ..Probe::default()
        };
        assert_eq!(plain, vec![expected]);
        for (key, value) in [
            ("update_mode", Variant::Int(1)),
            ("ambient_mode", Variant::Int(2)),
            (
                "ambient_color",
                Variant::Color(Color::new(0.5, 0.25, 0.0, 1.0)),
            ),
            ("ambient_color_energy", Variant::Float(2.0)),
            ("interior", Variant::Bool(true)),
            ("enable_shadows", Variant::Bool(false)),
            ("blend_distance", Variant::Float(f64::NAN)),
        ] {
            t.set_property(h, key, value).unwrap();
        }
        let probe = &crate::build_scene3d(&t).probes[0];
        assert!(probe.always && probe.interior && !probe.shadows);
        assert_eq!(probe.soft, Soft::Color([1.0, 0.5, 0.0]));
        assert_eq!(probe.blend, 1.0);
    }

    #[test]
    fn a_probe_with_no_room_or_a_broken_place_does_nothing() {
        let (mut scene, _) = room();
        scene.probes = vec![
            Probe {
                size: Vec3::ZERO,
                ..Probe::default()
            },
            Probe {
                world: Mat4::from_scale(Vec3::ZERO),
                source: None,
                ..Probe::default()
            },
            Probe {
                origin: Vec3::new(f32::NAN, 0.0, 0.0),
                ..Probe::default()
            },
        ];
        Probes::default().look(&mut scene, When::Now);
        assert!(placed(&scene).is_empty());
    }
}
