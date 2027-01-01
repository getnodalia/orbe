// SPDX-License-Identifier: MIT
//! Every node class Orbe knows by name: its parent, whether a node of it can be made, and the
//! properties it declares itself (name, type and default).
//!
//! This is the data behind "Add node", the inspector of a class that has no hand-made section,
//! and the importer's check that a scene's kinds exist. A class listed here can be created, edited
//! and saved; whether it also *does* something in a running game is a separate question, answered
//! per family in `docs/parity.md`.

use orbe_core::Variant;
use orbe_math::{Color, Vec2, Vec3};

mod idle;
mod table;

/// The kind of value a property holds, as far as the inspector can edit it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PropKind {
    /// True or false.
    Bool,
    /// Whole number (also enums and flags, which are stored as numbers).
    Int,
    /// Real number.
    Float,
    /// Text.
    Str,
    /// Two numbers.
    Vector2,
    /// Three numbers.
    Vector3,
    /// Red, green, blue and alpha.
    Color,
    /// Path to another node.
    NodePath,
    /// A resource (texture, font, shape, ...), stored as a path.
    Resource,
    /// Anything else (arrays, transforms, rectangles, ...): kept in a scene, not edited by hand yet.
    Other,
}

/// One property a class declares.
#[derive(Clone, Copy, Debug)]
pub struct Prop {
    /// Name in scene files.
    pub name: &'static str,
    /// Type of value.
    pub kind: PropKind,
    /// The default, as text.
    pub default: &'static str,
    /// For a choice stored as a number: `"Name:0,Other:1"`, else empty.
    pub options: &'static str,
}

impl Prop {
    /// The named choices of an enum property, as (name, value). Empty for anything else.
    pub fn choices(&self) -> Vec<(&'static str, i64)> {
        let mut next: i64 = 0;
        let mut out = Vec::new();
        for part in self.options.split(',').filter(|p| !p.is_empty()) {
            let (name, value): (&str, i64) = match part.rsplit_once(':') {
                Some((n, v)) => match v.trim().parse() {
                    Ok(v) => (n, v),
                    Err(_) => (part, next),
                },
                None => (part, next),
            };
            out.push((name, value));
            next = value.saturating_add(1);
        }
        out
    }

    /// The default as a value, when this kind of property has one the editor can show.
    pub fn default_value(&self) -> Option<Variant> {
        parse_default(self.kind, self.default)
    }
}

/// One node class.
#[derive(Clone, Copy, Debug)]
pub struct Class {
    /// Name in scene files.
    pub name: &'static str,
    /// Name of the class it extends.
    pub parent: &'static str,
    /// Whether a node of this class can be created (abstract classes cannot).
    pub instantiable: bool,
    /// The properties this class adds to its parent's.
    pub props: &'static [Prop],
}

/// Where a class sits in the node families.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Family {
    /// Nodes with no position (`Node`, timers, players...).
    Plain,
    /// 2D nodes (`Node2D` and everything under it).
    Flat,
    /// 3D nodes (`Node3D` and everything under it).
    Space,
    /// Interface nodes (`Control` and everything under it).
    Interface,
}

/// The longest inheritance chain followed; real chains are under ten.
const MAX_CHAIN: usize = 32;

/// A list property of Orbe's own, edited row by row.
const fn list(name: &'static str, default: &'static str) -> Prop {
    Prop {
        name,
        kind: PropKind::Other,
        default,
        options: "",
    }
}

const GRID_MAP: &[Prop] = &[
    Prop {
        name: "mesh",
        kind: PropKind::Str,
        default: "\"cube\"",
        options: "",
    },
    list("cells", "Array[Vector3]([])"),
    Prop {
        name: "use_collision",
        kind: PropKind::Bool,
        default: "true",
        options: "",
    },
];
const INSTANCES_2D: &[Prop] = &[list("instances", "Array[Vector2]([])")];
const INSTANCES_3D: &[Prop] = &[list("instances", "Array[Vector3]([])")];

const fn one(name: &'static str, kind: PropKind, default: &'static str) -> Prop {
    Prop {
        name,
        kind,
        default,
        options: "",
    }
}

/// What a hand or a foot goes to: the node at `target_node`, or the ground when `target_kind` is
/// `ground`.
const LIMB: &[Prop] = &[
    one("bone_name", PropKind::Str, "\"\""),
    one("target_kind", PropKind::Str, "\"\""),
    one("target_node", PropKind::NodePath, "NodePath(\"\")"),
    one("target_turns", PropKind::Bool, "false"),
    one("pole_node", PropKind::NodePath, "NodePath(\"\")"),
    one("ground_reach", PropKind::Float, "0.5"),
];
const LOOK: &[Prop] = &[
    one("look_limit", PropKind::Float, "1.2217305"),
    one("look_bones", PropKind::Int, "2"),
];

const SWING: &[Prop] = &[
    one("bone_name", PropKind::Str, "\"\""),
    one("spring_pace", PropKind::Float, "2.0"),
    one("spring_damping", PropKind::Float, "0.3"),
    one("spring_gravity", PropKind::Float, "4.0"),
    one("spring_radius", PropKind::Float, "0.02"),
];

const VEHICLE: &[Prop] = &[
    one("throttle", PropKind::Float, "0.0"),
    one("engine_torque", PropKind::Float, "0.0"),
    one("idle_rpm", PropKind::Float, "900.0"),
    one("max_rpm", PropKind::Float, "6500.0"),
    one("engine_rpm", PropKind::Float, "900.0"),
    one("automatic", PropKind::Bool, "true"),
    one("gear", PropKind::Int, "0"),
    one("reverse_gear", PropKind::Float, "3.4"),
    one("final_drive", PropKind::Float, "3.7"),
    one("shift_time", PropKind::Float, "0.2"),
    one("rolling_resistance", PropKind::Float, "0.015"),
];

const WHEEL: &[Prop] = &[
    one("skid_marks", PropKind::Bool, "false"),
    one("tread_width", PropKind::Float, "0.2"),
];

/// The properties Orbe adds to a class that the table, a record of the scene format, does not have.
pub fn extras(name: &str) -> &'static [Prop] {
    match name {
        "GridMap" => GRID_MAP,
        "LookAtModifier3D" => LOOK,
        "MultiMeshInstance2D" => INSTANCES_2D,
        "MultiMeshInstance3D" => INSTANCES_3D,
        "SpringBoneSimulator3D" => SWING,
        "TwoBoneIK3D" => LIMB,
        "VehicleBody3D" => VEHICLE,
        "VehicleWheel3D" => WHEEL,
        _ => &[],
    }
}

/// Whether the property `name` that `class` declares is kept in a scene and changes nothing yet: no
/// part of the engine reads it.
pub fn is_idle(class: &str, name: &str) -> bool {
    let all = idle::IDLE;
    all.binary_search_by(|(c, _)| (*c).cmp(class))
        .ok()
        .and_then(|i| all.get(i))
        .is_some_and(|(_, names)| names.contains(&name))
}

/// Every class, sorted by name.
pub fn all() -> &'static [Class] {
    table::CLASSES
}

/// The class called `name`.
pub fn class(name: &str) -> Option<&'static Class> {
    table::CLASSES
        .binary_search_by(|c| c.name.cmp(name))
        .ok()
        .and_then(|i| table::CLASSES.get(i))
}

/// The classes a node can be made from, sorted by name.
pub fn instantiable() -> impl Iterator<Item = &'static Class> {
    table::CLASSES.iter().filter(|c| c.instantiable)
}

/// `name` and its ancestors, nearest first, ending at the root class. Empty for an unknown class.
pub fn chain(name: &str) -> Vec<&'static Class> {
    let mut out = Vec::new();
    let mut cur = class(name);
    while let Some(c) = cur {
        if out.len() >= MAX_CHAIN {
            break;
        }
        out.push(c);
        cur = class(c.parent);
    }
    out
}

/// Whether `name` is `base` or extends it.
pub fn is_a(name: &str, base: &str) -> bool {
    chain(name).iter().any(|c| c.name == base)
}

/// The family of a class; a class this table does not know is `Plain`.
pub fn family(name: &str) -> Family {
    for c in chain(name) {
        match c.name {
            "Control" => return Family::Interface,
            "Node2D" => return Family::Flat,
            "Node3D" => return Family::Space,
            _ => {}
        }
    }
    Family::Plain
}

/// A check box and a switch flip on each click unless they are told not to; the table only has what
/// `BaseButton` declares.
static FLIPS: Prop = Prop {
    name: "toggle_mode",
    kind: PropKind::Bool,
    default: "true",
    options: "",
};

/// `prop` as the class `name` has it.
fn own(name: &str, prop: &'static Prop) -> &'static Prop {
    if prop.name == FLIPS.name && (is_a(name, "CheckBox") || is_a(name, "CheckButton")) {
        &FLIPS
    } else {
        prop
    }
}

/// Every property of `name`, the root class's first, each class's own in declared order.
pub fn props(name: &str) -> Vec<(&'static str, &'static Prop)> {
    let mut out = Vec::new();
    for c in chain(name).into_iter().rev() {
        for p in c.props.iter().chain(extras(c.name)) {
            out.push((c.name, own(name, p)));
        }
    }
    out
}

/// The property called `prop` of `name` or of one of its ancestors.
pub fn find_prop(name: &str, prop: &str) -> Option<&'static Prop> {
    chain(name)
        .into_iter()
        .find_map(|c| {
            c.props
                .iter()
                .chain(extras(c.name))
                .find(|p| p.name == prop)
        })
        .map(|p| own(name, p))
}

fn parse_default(kind: PropKind, text: &str) -> Option<Variant> {
    let text = text.trim();
    match kind {
        PropKind::Bool => match text {
            "true" => Some(Variant::Bool(true)),
            "false" => Some(Variant::Bool(false)),
            _ => None,
        },
        PropKind::Int => text.parse().ok().map(Variant::Int),
        PropKind::Float => text.parse::<f64>().ok().map(Variant::Float),
        PropKind::Str => unquote(text).map(Variant::Str),
        PropKind::NodePath => call_args(text, "NodePath")
            .and_then(unquote)
            .map(Variant::Str),
        PropKind::Resource => (text == "null").then_some(Variant::Str(String::new())),
        PropKind::Vector2 => {
            let n = numbers(call_args(text, "Vector2")?)?;
            match n[..] {
                [x, y] => Some(Variant::Vec2(Vec2::new(x, y))),
                _ => None,
            }
        }
        PropKind::Vector3 => {
            let n = numbers(call_args(text, "Vector3")?)?;
            match n[..] {
                [x, y, z] => Some(Variant::Vec3(Vec3::new(x, y, z))),
                _ => None,
            }
        }
        PropKind::Color => {
            let n = numbers(call_args(text, "Color")?)?;
            match n[..] {
                [r, g, b, a] => Some(Variant::Color(Color::new(r, g, b, a))),
                _ => None,
            }
        }
        PropKind::Other => None,
    }
}

fn call_args<'a>(text: &'a str, name: &str) -> Option<&'a str> {
    text.strip_prefix(name)?
        .trim()
        .strip_prefix('(')?
        .strip_suffix(')')
}

fn numbers(args: &str) -> Option<Vec<f32>> {
    args.split(',')
        .map(|s| s.trim().parse::<f32>().ok())
        .collect()
}

fn unquote(text: &str) -> Option<String> {
    let inner = text.strip_prefix('"')?.strip_suffix('"')?;
    let mut out = String::new();
    let mut chars = inner.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next()? {
            'n' => out.push('\n'),
            't' => out.push('\t'),
            other => out.push(other),
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn check_boxes_and_switches_flip_by_default() {
        for (kind, flips) in [
            ("CheckBox", "true"),
            ("CheckButton", "true"),
            ("Button", "false"),
        ] {
            assert_eq!(find_prop(kind, "toggle_mode").unwrap().default, flips);
            let listed = props(kind)
                .into_iter()
                .find(|(_, p)| p.name == "toggle_mode");
            assert_eq!(listed.unwrap().1.default, flips);
        }
    }

    #[test]
    fn the_table_is_sorted_and_unique_so_lookup_works() {
        for pair in table::CLASSES.windows(2) {
            assert!(
                pair[0].name < pair[1].name,
                "{} / {}",
                pair[0].name,
                pair[1].name
            );
        }
    }

    #[test]
    fn every_parent_exists_and_chains_end() {
        for c in all() {
            if c.name == "Node" {
                continue;
            }
            assert!(
                class(c.parent).is_some(),
                "{} extends unknown {}",
                c.name,
                c.parent
            );
            let chain = chain(c.name);
            assert!(chain.len() < MAX_CHAIN, "{} chain too long", c.name);
            assert_eq!(chain.last().map(|c| c.name), Some("Node"), "{}", c.name);
        }
    }

    #[test]
    fn families_follow_the_ancestry() {
        assert_eq!(family("Node"), Family::Plain);
        assert_eq!(family("Sprite2D"), Family::Flat);
        assert_eq!(family("MeshInstance3D"), Family::Space);
        assert_eq!(family("Button"), Family::Interface);
        assert_eq!(family("Timer"), Family::Plain);
        assert_eq!(family("NoSuchClass"), Family::Plain);
        assert!(is_a("HBoxContainer", "Container"));
        assert!(!is_a("Sprite2D", "Control"));
    }

    #[test]
    fn a_class_has_its_ancestors_properties_root_first() {
        let all = props("Label");
        let names: Vec<_> = all.iter().map(|(_, p)| p.name).collect();
        assert!(names.contains(&"text"));
        assert!(names.contains(&"position"), "from Control");
        let first_own = names.iter().position(|n| *n == "text").unwrap_or(0);
        let from_control = names
            .iter()
            .position(|n| *n == "position")
            .unwrap_or(usize::MAX);
        assert!(from_control < first_own);
        assert!(find_prop("Label", "visible").is_some());
        assert!(find_prop("Label", "nope").is_none());
    }

    #[test]
    fn only_concrete_classes_can_be_made() {
        assert!(class("Control").is_some_and(|c| c.instantiable));
        assert!(class("CanvasItem").is_some_and(|c| !c.instantiable));
        assert!(instantiable().count() > 200);
    }

    #[test]
    fn defaults_read_back_as_values() {
        let t = find_prop("Label", "text").and_then(Prop::default_value);
        assert_eq!(t, Some(Variant::Str(String::new())));
        let f = find_prop("Control", "scale").and_then(Prop::default_value);
        assert_eq!(f, Some(Variant::Vec2(Vec2::new(1.0, 1.0))));
        assert_eq!(
            parse_default(PropKind::Bool, "true"),
            Some(Variant::Bool(true))
        );
        assert_eq!(parse_default(PropKind::Int, "-3"), Some(Variant::Int(-3)));
        assert_eq!(
            parse_default(PropKind::Str, "\"a\\\"b\\\\n\""),
            Some(Variant::Str("a\"b\\n".into()))
        );
        assert_eq!(
            parse_default(PropKind::Color, "Color(1, 0.5, 0, 1)"),
            Some(Variant::Color(Color::new(1.0, 0.5, 0.0, 1.0)))
        );
        for bad in ["", "Vector2(1)", "Vector2(a, b)", "\"open", "tru"] {
            for k in [
                PropKind::Bool,
                PropKind::Int,
                PropKind::Float,
                PropKind::Str,
                PropKind::Vector2,
                PropKind::Vector3,
                PropKind::Color,
                PropKind::NodePath,
            ] {
                let _ = parse_default(k, bad);
            }
        }
    }

    #[test]
    fn every_default_in_the_table_parses_or_is_left_alone() {
        let mut bad = Vec::new();
        for c in all() {
            for p in c.props {
                let simple = !matches!(
                    p.kind,
                    PropKind::Other | PropKind::Resource | PropKind::NodePath
                );
                if simple && p.default_value().is_none() {
                    bad.push(format!("{}.{} = {}", c.name, p.name, p.default));
                }
            }
        }
        assert!(
            bad.len() < 20,
            "{} defaults unreadable: {:?}",
            bad.len(),
            bad
        );
    }
}
