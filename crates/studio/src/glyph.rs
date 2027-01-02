// SPDX-License-Identifier: MIT
//! The studio's icons: NDL's bold set, drawn beside the labels of buttons, in the scene tree and in
//! menus. Node kinds get an icon and a category colour (flat nodes blue, 3D nodes violet, interface
//! nodes teal), so a scene reads at a glance.

use egui::{pos2, vec2, Color32, FontId, Rect, Response, Sense, Ui, WidgetInfo};
use nodalia_theme::creator::{layout, Look};
use nodalia_theme::for_egui::{color, control_fills};
use nodalia_theme::{icons, Palette};

/// The side of an icon beside a label, in points.
pub const SIZE: f32 = 16.0;

/// The family a node kind belongs to; it sets the icon's colour.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Category {
    /// Nodes with no space of their own, and anything not recognised.
    Plain,
    /// Nodes of the flat (2D) world.
    Flat,
    /// Nodes of the 3D world.
    Space,
    /// Interface nodes.
    Interface,
}

impl Category {
    /// The colour of the family's icons on the islands of `p`: lighter in the dark theme, deeper
    /// in the light one. `Plain` follows the text colour of the caller.
    pub fn ink(self, p: &Palette) -> Option<Color32> {
        let island = p.surface_panel;
        let dark = u32::from(island.r) + u32::from(island.g) + u32::from(island.b) < 384;
        let (on_dark, on_light) = match self {
            Category::Plain => return None,
            Category::Flat => ([0x62, 0xb0, 0xff], [0x1b, 0x6c, 0xc9]),
            Category::Space => ([0xb8, 0x9c, 0xff], [0x74, 0x47, 0xd1]),
            Category::Interface => ([0x4a, 0xd0, 0xb4], [0x0c, 0x80, 0x69]),
        };
        let [r, g, b] = if dark { on_dark } else { on_light };
        Some(Color32::from_rgb(r, g, b))
    }
}

/// The NDL icon and the family of a node kind. A kind this editor does not know gets the icon of
/// what its name suggests (`...Light3D` a bulb, `...Body2D` a disc), else a plain circle.
pub fn node_icon(kind: &str) -> (&'static str, Category) {
    let category = if let Some(class) = orbe_classes::class(kind) {
        match orbe_classes::family(class.name) {
            orbe_classes::Family::Plain => Category::Plain,
            orbe_classes::Family::Flat => Category::Flat,
            orbe_classes::Family::Space => Category::Space,
            orbe_classes::Family::Interface => Category::Interface,
        }
    } else if kind.ends_with("2D") || kind == "ColorRect" {
        Category::Flat
    } else if kind.ends_with("3D") {
        Category::Space
    } else if ["Control", "Label", "Button", "Container", "Panel"]
        .iter()
        .any(|word| kind.contains(word))
    {
        Category::Interface
    } else {
        Category::Plain
    };
    let name = match kind {
        "Node" => "circle",
        orbe_scene::PLACEHOLDER_KIND => "layers",
        "Node2D" => "coordinates",
        "Sprite2D" => "image",
        "Polygon2D" => "polygon",
        "Line2D" => "line",
        "Path2D" | "Path3D" => "polyline",
        "PathFollow2D" | "PathFollow3D" => "move",
        "ColorRect" => "rectangle",
        "CanvasLayer" => "layers",
        "Camera2D" | "Camera3D" => "camera",
        "RigidBody2D" | "RigidBody3D" => "disc",
        "StaticBody2D" | "StaticBody3D" => "square",
        "CharacterBody2D" | "CharacterBody3D" => "user",
        "AnimatableBody2D" | "AnimatableBody3D" => "move",
        "CollisionShape2D" | "CollisionShape3D" => "boundary",
        "CollisionPolygon2D" | "CollisionPolygon3D" => "polyline",
        "RayCast2D" | "ShapeCast2D" | "RayCast3D" | "ShapeCast3D" => "ray",
        "PinJoint2D" | "PinJoint3D" => "pin",
        "HingeJoint3D" | "ConeTwistJoint3D" => "rotate",
        "SliderJoint3D" => "arrows-horizontal",
        "Generic6DOFJoint3D" => "axis",
        "DampedSpringJoint2D" => "stretch",
        "GrooveJoint2D" => "arrows-vertical",
        "Area2D" | "Area3D" => "marquee",
        "Node3D" => "axis",
        "MeshInstance3D" => "cube",
        "Terrain3D" => "mountain",
        "Scatter3D" => "sparkle",
        "Water3D" => "droplet",
        "SoftBody3D" => "flag",
        "VehicleWheel3D" => "rotate",
        k if k.starts_with("CSG") => "cube",
        "Decal" => "image",
        "FogVolume" => "cloud",
        "ReflectionProbe" | "LookAtModifier3D" => "view",
        "BoneAttachment3D" => "pin",
        "TwoBoneIK3D" => "polyline",
        "SpringBoneSimulator3D" => "spline",
        "SpringBoneCollisionSphere3D"
        | "SpringBoneCollisionCapsule3D"
        | "SpringBoneCollisionPlane3D" => "boundary",
        "DirectionalLight3D" => "sun",
        "LightOccluder2D" => "square",
        _ if kind.contains("Particles") => "sparkle",
        _ if kind.contains("Light") => "bulb",
        _ if kind.contains("Camera") => "camera",
        _ if kind.contains("Body") => "disc",
        _ if kind.contains("Mesh") => "cube",
        _ if kind.contains("TileMap") => "grid",
        _ if kind.contains("Sprite") || kind.contains("Texture") => "image",
        _ if kind.contains("Audio") => "volume",
        _ if kind.contains("Animation") => "animation-pane",
        _ if kind.contains("Timer") => "clock",
        _ if kind.contains("Label") || kind.contains("Text") => "text",
        _ if kind.contains("Button") => "form-button",
        _ if kind.contains("Panel") || kind.contains("Container") => "panel-right",
        _ if kind.ends_with("2D") => "coordinates",
        _ if kind.ends_with("3D") => "axis",
        _ => "circle",
    };
    (name, category)
}

/// Paints the NDL icon `name` bold, in `ink`, filling `rect`. Nothing is drawn for a name the set
/// does not have, which the tests rule out for every name used here.
pub fn paint(ui: &Ui, rect: Rect, name: &str, ink: Color32) {
    if let Some(icon) = icons::get(name) {
        icons::paint(ui.painter(), rect, icon, icons::Style::bold(ink));
    }
}

/// A button with an icon before its label, drawn like NDL's dialog buttons: `primary` filled in
/// the text colour, otherwise a soft fill with no outline. `label` may be empty
/// for an icon-only button, which is then a square and reads `hint` when hovered.
pub fn button(
    ui: &mut Ui,
    look: &Look,
    name: &str,
    label: &str,
    hint: &str,
    enabled: bool,
    primary: bool,
) -> Response {
    let p = &look.palette;
    let ink = match (enabled, primary) {
        (false, _) => color(p.text_disabled),
        (true, true) => color(p.surface_panel),
        (true, false) => color(p.text_primary),
    };
    let galley = (!label.is_empty()).then(|| {
        ui.painter().layout_no_wrap(
            label.to_owned(),
            FontId::new(13.0, look.medium.clone()),
            ink,
        )
    });
    let height = layout::BUTTON_HEIGHT;
    let width = match &galley {
        Some(g) => 12.0 + SIZE + 6.0 + g.size().x + 14.0,
        None => height,
    };
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(vec2(width, height), sense);
    let accessible = if label.is_empty() { hint } else { label };
    response.widget_info(|| WidgetInfo::labeled(egui::Role::Button, enabled, accessible));
    let rounding = egui::CornerRadius::same(layout::CONTROL_RADIUS);
    let hovered = enabled && response.hovered();
    if primary {
        let fill = match (enabled, hovered) {
            (false, _) => color(p.control_bg_disabled),
            (true, true) => color(p.text_primary).gamma_multiply(0.88),
            (true, false) => color(p.text_primary),
        };
        ui.painter().rect_filled(rect, rounding, fill);
    } else {
        // No outline: a fill a shade off the background that changes under the pointer.
        let [rest, over, pressed] = control_fills(p);
        let fill = if !enabled {
            color(rest).gamma_multiply(0.5)
        } else if response.is_pointer_button_down_on() {
            color(pressed)
        } else if hovered {
            color(over)
        } else {
            color(rest)
        };
        ui.painter().rect_filled(rect, rounding, fill);
    }
    let icon_left = match &galley {
        Some(_) => rect.left() + 12.0,
        None => rect.center().x - SIZE / 2.0,
    };
    let icon_rect = Rect::from_min_size(
        pos2(icon_left, rect.center().y - SIZE / 2.0),
        vec2(SIZE, SIZE),
    );
    paint(ui, icon_rect, name, ink);
    if let Some(galley) = galley {
        let at = pos2(
            icon_rect.right() + 6.0,
            rect.center().y - galley.size().y / 2.0,
        );
        ui.painter().galley(at, galley, ink);
    } else if hovered {
        return response.on_hover_text(hint);
    }
    response
}

/// What a row of the scene tree stands for.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Place {
    /// A node of this scene.
    Own,
    /// A node that holds another scene.
    Holder,
    /// A node that a held scene brings.
    Inner,
}

/// A row of the scene tree: indented by `depth`, the node kind's icon, then its name, the
/// selected row filled like NDL's navigation rows. A node that holds another scene (`held`) is
/// marked at the end of its row.
pub fn tree_row(
    ui: &mut Ui,
    look: &Look,
    depth: usize,
    kind: &str,
    name: &str,
    selected: bool,
    place: Place,
) -> Response {
    let p = &look.palette;
    let (rect, response) = ui.allocate_exact_size(
        vec2(ui.available_width(), layout::NAV_ROW),
        Sense::click_and_drag(),
    );
    response.widget_info(|| WidgetInfo::selected(egui::Role::Tab, true, selected, name));
    let rounding = egui::CornerRadius::same(layout::CONTROL_RADIUS);
    if selected {
        ui.painter()
            .rect_filled(rect, rounding, color(p.control_bg_hover));
    } else if response.hovered() {
        ui.painter().rect_filled(
            rect,
            rounding,
            color(p.control_bg_hover).gamma_multiply(0.5),
        );
    }
    let ink = if selected || response.hovered() {
        color(p.text_primary)
    } else if place == Place::Inner {
        color(p.text_tertiary)
    } else {
        color(p.text_secondary)
    };
    let indent = (depth.min(32) as f32) * 14.0;
    let (icon_name, category) = node_icon(kind);
    let icon = Rect::from_min_size(
        pos2(rect.left() + 10.0 + indent, rect.center().y - SIZE / 2.0),
        vec2(SIZE, SIZE),
    );
    paint(
        ui,
        icon,
        icon_name,
        category
            .ink(&look.palette)
            .filter(|_| place != Place::Inner)
            .unwrap_or(ink),
    );
    let mut job = egui::text::LayoutJob::simple_singleline(
        name.to_owned(),
        FontId::new(13.0, look.medium.clone()),
        ink,
    );
    let left = icon.right() + 8.0;
    let mut end = rect.right() - 8.0;
    if place == Place::Holder {
        let mark = Rect::from_center_size(pos2(end - 7.0, rect.center().y), vec2(14.0, 14.0));
        paint(ui, mark, "layers", color(p.text_tertiary));
        end = mark.left() - 6.0;
    }
    job.wrap = egui::text::TextWrapping::truncate_at_width((end - left).max(0.0));
    let galley = ui.painter().layout_job(job);
    ui.painter().galley(
        pos2(left, rect.center().y - galley.size().y / 2.0),
        galley,
        ink,
    );
    response
}

#[cfg(test)]
mod tests {
    use super::*;
    use orbe_editor::NODE_KINDS;

    #[test]
    fn every_icon_the_studio_uses_exists_in_the_set() {
        let mut names = vec![
            "open",
            "save",
            "undo",
            "redo",
            "settings",
            "play",
            "pause",
            "refresh",
            "stop",
            "plus",
            "copy",
            "delete",
            "close",
            "menu",
            "folder",
            "layers",
            "file",
            "cube",
            "image",
            "chevron-left",
            "chevron-up",
            "chevron-down",
            "list",
            "search",
            "export",
            "terminal",
            "window",
            "monitor",
            "globe",
        ];
        for kind in NODE_KINDS {
            names.push(node_icon(kind).0);
        }
        for kind in [
            "Light",
            "Camera",
            "Body",
            "Mesh",
            "Sprite",
            "Particles",
            "Audio",
            "Animation",
            "Timer",
        ] {
            names.push(node_icon(&format!("My{kind}")).0);
        }
        for name in ["Label", "Button", "Panel", "Thing2D", "Thing3D", "Other"] {
            names.push(node_icon(name).0);
        }
        for name in names {
            assert!(icons::get(name).is_some(), "NDL has no `{name}` icon");
        }
    }

    #[test]
    fn every_button_has_an_icon_that_exists() {
        let mut folders = vec![std::path::PathBuf::from(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/src"
        ))];
        let mut seen = 0;
        while let Some(folder) = folders.pop() {
            for entry in std::fs::read_dir(folder).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    folders.push(path);
                } else if path.extension().is_some_and(|e| e == "rs") {
                    let code = std::fs::read_to_string(&path).unwrap();
                    for call in code.split("glyph::button(").skip(1) {
                        let icon = call.split(',').nth(2).unwrap_or_default().trim();
                        let icon = icon.strip_prefix('"').and_then(|i| i.strip_suffix('"'));
                        if let Some(icon) = icon.filter(|i| !i.is_empty()) {
                            seen += 1;
                            assert!(icons::get(icon).is_some(), "{path:?}: no `{icon}` icon");
                        }
                    }
                }
            }
        }
        assert!(seen > 20, "{seen} buttons looked at");
    }

    #[test]
    fn kinds_are_grouped_by_family() {
        assert_eq!(node_icon("Sprite2D").1, Category::Flat);
        assert_eq!(
            node_icon("ColorRect").1,
            Category::Interface,
            "a Control, as in a scene made elsewhere"
        );
        assert_eq!(node_icon("Camera3D").1, Category::Space);
        assert_eq!(node_icon("Label").1, Category::Interface);
        assert_eq!(node_icon("Node").1, Category::Plain);
        assert_eq!(node_icon("DirectionalLight3D").0, "sun");
        assert_eq!(node_icon("CPUParticles3D").0, "sparkle");
        assert_eq!(node_icon("MyLight").0, "bulb");
    }

    #[test]
    fn the_colours_of_the_families_are_read_on_both_themes() {
        let light = |c: [u8; 3]| {
            let [r, g, b] = c.map(|v| {
                let v = f32::from(v) / 255.0;
                if v <= 0.04045 {
                    v / 12.92
                } else {
                    ((v + 0.055) / 1.055).powf(2.4)
                }
            });
            0.2126 * r + 0.7152 * g + 0.0722 * b
        };
        for mode in [nodalia_theme::Mode::Light, nodalia_theme::Mode::Dark] {
            let p = mode.palette_with(nodalia_theme::Accent::Orbe);
            assert!(Category::Plain.ink(&p).is_none());
            let island = light([p.surface_panel.r, p.surface_panel.g, p.surface_panel.b]);
            for family in [Category::Flat, Category::Space, Category::Interface] {
                let c = family.ink(&p).unwrap();
                let ink = light([c.r(), c.g(), c.b()]);
                let (a, b) = (ink.max(island), ink.min(island));
                assert!((a + 0.05) / (b + 0.05) >= 4.5, "{family:?} in {mode:?}");
            }
        }
    }
}
