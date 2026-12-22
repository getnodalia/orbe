// SPDX-License-Identifier: MIT
//! What a control looks like when a game says so: overrides on the control itself, and themes that
//! a control hands to everything inside it.
//!
//! An override is a property of the control, `theme_override_<group>/<name>`. A theme is the
//! dictionary in the `theme` property of a control; its keys are `<class>/<group>/<name>`, such as
//! `Button/colors/font_color`, plus `default_font` and `default_font_size`. The groups are
//! `colors`, `constants`, `font_sizes`, `fonts` and `styles`. The nearest theme that has an answer
//! wins, and inside a theme the control's own class goes before the classes it extends. A control
//! with a `theme_type_variation` is looked up under that name first. A parent that is not a control
//! ends the search.

use crate::{is_control, num, LIMIT};
use orbe_core::{Handle, Variant};
use orbe_math::Color;
use orbe_scene::{Node, SceneTree};
use std::collections::BTreeMap;

/// Most parents asked for a theme.
const MAX_CLIMB: usize = 256;

/// The themes that reach `h`, nearest first.
fn themes(tree: &SceneTree, h: Handle<Node>) -> Vec<&BTreeMap<String, Variant>> {
    let mut found = Vec::new();
    let mut at = Some(h);
    for _ in 0..MAX_CLIMB {
        let Some(node) = at.filter(|n| is_control(tree, *n)) else {
            break;
        };
        if let Some(Variant::Dict(theme)) = tree.property(node, "theme") {
            found.push(theme);
        }
        at = tree.node(node).and_then(Node::parent);
    }
    found
}

/// The names `h` is looked up under, first to last. A `part`, such as the rows of a drop-down, has
/// a name of its own instead of the control's.
fn names<'a>(tree: &'a SceneTree, h: Handle<Node>, part: Option<&'a str>) -> Vec<&'a str> {
    if let Some(part) = part {
        return vec![part];
    }
    let mut names = Vec::new();
    if let Some(Variant::Str(own)) = tree.property(h, "theme_type_variation") {
        if !own.is_empty() {
            names.push(own.as_str());
        }
    }
    let kind = tree.node(h).map_or("", Node::kind);
    names.extend(orbe_classes::chain(kind).into_iter().map(|c| c.name));
    names
}

/// The first usable answer for `<group>/<name>`: the control's own override, then its themes.
fn find<'a, T>(
    tree: &'a SceneTree,
    h: Handle<Node>,
    part: Option<&'a str>,
    [group, name]: [&str; 2],
    read: impl Fn(&'a Variant) -> Option<T>,
) -> Option<T> {
    if part.is_none() {
        let own = tree.property(h, &format!("theme_override_{group}/{name}"));
        if let Some(v) = own.and_then(&read) {
            return Some(v);
        }
    }
    let themes = themes(tree, h);
    if themes.is_empty() {
        return None;
    }
    let names = names(tree, h, part);
    themes.into_iter().find_map(|theme| {
        names.iter().find_map(|class| {
            theme
                .get(&format!("{class}/{group}/{name}"))
                .and_then(&read)
        })
    })
}

fn as_color(v: &Variant) -> Option<Color> {
    match v {
        Variant::Color(c) if [c.r, c.g, c.b, c.a].iter().all(|x| x.is_finite()) => Some(*c),
        _ => None,
    }
}

/// The colour called `name` for `h`, or for one `part` of it.
pub fn theme_color(
    tree: &SceneTree,
    h: Handle<Node>,
    part: Option<&str>,
    name: &str,
) -> Option<Color> {
    find(tree, h, part, ["colors", name], as_color)
}

/// The number called `name` for `h`, or `default`.
pub(crate) fn constant(tree: &SceneTree, h: Handle<Node>, name: &str, default: f32) -> f32 {
    find(tree, h, None, ["constants", name], |v| num(Some(v))).unwrap_or(default)
}

/// The height of a control's letters: its override, its `font_size`, its themes, or 16.
pub fn font_size(tree: &SceneTree, h: Handle<Node>) -> f32 {
    let size = |v: Option<&Variant>| num(v).filter(|f| *f > 0.0);
    size(tree.property(h, "theme_override_font_sizes/font_size"))
        .or_else(|| size(tree.property(h, "font_size")))
        .or_else(|| {
            find(tree, h, None, ["font_sizes", "font_size"], |v| {
                size(Some(v))
            })
        })
        .or_else(|| {
            let mut themes = themes(tree, h).into_iter();
            themes.find_map(|t| size(t.get("default_font_size")))
        })
        .unwrap_or(16.0)
        .min(1000.0)
}

/// The font file a control's text is drawn with: its override, its `font`, or its themes'. `None`
/// means the built-in letters.
pub fn font(tree: &SceneTree, h: Handle<Node>) -> Option<&str> {
    fn path(v: &Variant) -> Option<&str> {
        match v {
            Variant::Str(s) if !s.is_empty() => Some(s),
            _ => None,
        }
    }
    let own = |key: &str| tree.property(h, key).and_then(path);
    own("theme_override_fonts/font")
        .or_else(|| own("font"))
        .or_else(|| find(tree, h, None, ["fonts", "font"], path))
        .or_else(|| {
            let mut themes = themes(tree, h).into_iter();
            themes.find_map(|t| t.get("default_font").and_then(path))
        })
}

/// A box a control is painted on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Style {
    /// The inside. `None` leaves it empty.
    pub face: Option<Color>,
    /// The line around it.
    pub edge: Color,
    /// Thickness of that line.
    pub edge_width: f32,
    /// Radius of the corners.
    pub radius: f32,
}

/// The box called `name` for `h`, or for one `part` of it: a dictionary with `bg_color`,
/// `border_color`, `border_width`, `corner_radius` and `draw_center`.
pub fn theme_style(
    tree: &SceneTree,
    h: Handle<Node>,
    part: Option<&str>,
    name: &str,
) -> Option<Style> {
    find(tree, h, part, ["styles", name], |v| {
        let Variant::Dict(d) = v else {
            return None;
        };
        let length = |key: &str| num(d.get(key)).unwrap_or(0.0).clamp(0.0, LIMIT);
        let empty = matches!(d.get("draw_center"), Some(Variant::Bool(false)));
        let face = d.get("bg_color").and_then(as_color);
        let edge = d.get("border_color").and_then(as_color);
        Some(Style {
            face: face.filter(|_| !empty),
            edge: edge.unwrap_or(Color::new(0.0, 0.0, 0.0, 1.0)),
            edge_width: length("border_width"),
            radius: length("corner_radius"),
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const RED: Color = Color::new(1.0, 0.0, 0.0, 1.0);
    const BLUE: Color = Color::new(0.0, 0.0, 1.0, 1.0);

    fn theme(entries: &[(&str, Variant)]) -> Variant {
        let entries = entries.iter().map(|(k, v)| (k.to_string(), v.clone()));
        Variant::Dict(entries.collect())
    }

    /// A column in a panel, with a button in it.
    fn scene() -> (SceneTree, [Handle<Node>; 3]) {
        let mut t = SceneTree::new("Panel", "PanelContainer").unwrap();
        let root = t.root();
        let list = t.add_child(root, "List", "VBoxContainer").unwrap();
        let button = t.add_child(list, "Button", "Button").unwrap();
        (t, [root, list, button])
    }

    #[test]
    fn the_nearest_answer_wins() {
        let (mut t, [root, list, button]) = scene();
        let ink = |t: &SceneTree| theme_color(t, button, None, "font_color");
        assert_eq!(ink(&t), None);
        let far = theme(&[("Button/colors/font_color", Variant::Color(RED))]);
        t.set_property(root, "theme", far).unwrap();
        assert_eq!(ink(&t), Some(RED));
        // A nearer theme that says nothing about it changes nothing.
        let near = theme(&[("Label/colors/font_color", Variant::Color(BLUE))]);
        t.set_property(list, "theme", near).unwrap();
        assert_eq!(ink(&t), Some(RED));
        let near = theme(&[("Button/colors/font_color", Variant::Color(BLUE))]);
        t.set_property(list, "theme", near).unwrap();
        assert_eq!(ink(&t), Some(BLUE));
        let own = "theme_override_colors/font_color";
        t.set_property(button, own, Variant::Color(RED)).unwrap();
        assert_eq!(ink(&t), Some(RED));
        // An answer of another type is no answer.
        t.set_property(button, own, Variant::Int(3)).unwrap();
        assert_eq!(ink(&t), Some(BLUE));
    }

    #[test]
    fn a_class_answers_for_those_that_extend_it_and_a_variation_goes_first() {
        let (mut t, [root, _, button]) = scene();
        let all = theme(&[
            ("BaseButton/colors/font_color", Variant::Color(RED)),
            ("Danger/colors/font_color", Variant::Color(BLUE)),
        ]);
        t.set_property(root, "theme", all).unwrap();
        assert_eq!(theme_color(&t, button, None, "font_color"), Some(RED));
        let name = Variant::Str("Danger".into());
        t.set_property(button, "theme_type_variation", name)
            .unwrap();
        assert_eq!(theme_color(&t, button, None, "font_color"), Some(BLUE));
        assert_eq!(
            theme_color(&t, button, Some("PopupMenu"), "font_color"),
            None
        );
    }

    #[test]
    fn a_parent_that_is_not_a_control_ends_the_search() {
        let mut t = SceneTree::new("Root", "Control").unwrap();
        let root = t.root();
        let size = theme(&[("default_font_size", Variant::Int(30))]);
        t.set_property(root, "theme", size).unwrap();
        let direct = t.add_child(root, "A", "Label").unwrap();
        let between = t.add_child(root, "Between", "Node2D").unwrap();
        let beyond = t.add_child(between, "B", "Label").unwrap();
        assert_eq!(font_size(&t, direct), 30.0);
        assert_eq!(font_size(&t, beyond), 16.0);
    }

    #[test]
    fn letters_take_their_size_and_font_from_the_theme() {
        let (mut t, [root, list, button]) = scene();
        let text = Variant::Str("Play".into());
        t.set_property(button, "text", text).unwrap();
        let all = theme(&[
            ("default_font", Variant::Str("res://a.ttf".into())),
            ("default_font_size", Variant::Int(20)),
            ("Button/font_sizes/font_size", Variant::Int(24)),
            ("VBoxContainer/constants/separation", Variant::Int(9)),
        ]);
        t.set_property(root, "theme", all).unwrap();
        assert_eq!(font(&t, button), Some("res://a.ttf"));
        assert_eq!((font_size(&t, list), font_size(&t, button)), (20.0, 24.0));
        assert_eq!(constant(&t, list, "separation", 4.0), 9.0);
        t.set_property(button, "font_size", Variant::Int(12))
            .unwrap();
        assert_eq!(font_size(&t, button), 12.0);
        // The button's own size follows its letters.
        let small = crate::min_size(&t, button, 0);
        t.set_property(button, "font_size", Variant::Int(-1))
            .unwrap();
        assert!(crate::min_size(&t, button, 0).y > small.y);
    }

    #[test]
    fn a_style_is_read_from_its_dictionary_whatever_it_holds() {
        let (mut t, [root, _, button]) = scene();
        let style = theme(&[
            ("bg_color", Variant::Color(RED)),
            ("border_width", Variant::Float(f64::NAN)),
            ("corner_radius", Variant::Int(-5)),
        ]);
        t.set_property(root, "theme", theme(&[("Button/styles/normal", style)]))
            .unwrap();
        let s = theme_style(&t, button, None, "normal").unwrap();
        assert_eq!((s.face, s.edge_width, s.radius), (Some(RED), 0.0, 0.0));
        assert_eq!(theme_style(&t, button, None, "hover"), None);
        let hollow = theme(&[
            ("bg_color", Variant::Color(RED)),
            ("draw_center", Variant::Bool(false)),
        ]);
        t.set_property(button, "theme_override_styles/normal", hollow)
            .unwrap();
        assert_eq!(theme_style(&t, button, None, "normal").unwrap().face, None);
    }
}
