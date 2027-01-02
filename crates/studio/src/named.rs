// SPDX-License-Identifier: MIT
//! What the inspector calls the properties of the class table, and the sections it puts those of
//! the classes everything on the screen extends in. A property without a name of its own shows the
//! one scripts use.

/// The sections of the properties every node of the screen has, in the order they are shown.
const SECTIONS: &[(&str, &[&str])] = &[
    (
        "Layout",
        &[
            "position",
            "size",
            "custom_minimum_size",
            "rotation",
            "scale",
            "pivot_offset",
            "pivot_offset_ratio",
            "clip_contents",
        ],
    ),
    (
        "Anchors",
        &[
            "anchors_preset",
            "anchor_left",
            "anchor_top",
            "anchor_right",
            "anchor_bottom",
            "grow_horizontal",
            "grow_vertical",
        ],
    ),
    (
        "Offsets",
        &["offset_left", "offset_top", "offset_right", "offset_bottom"],
    ),
    (
        "In its container",
        &[
            "size_flags_horizontal",
            "size_flags_vertical",
            "size_flags_stretch_ratio",
        ],
    ),
    (
        "Mouse",
        &["mouse_filter", "mouse_default_cursor_shape", "tooltip_text"],
    ),
    (
        "Keyboard focus",
        &[
            "focus_mode",
            "focus_next",
            "focus_previous",
            "focus_neighbor_left",
            "focus_neighbor_right",
            "focus_neighbor_top",
            "focus_neighbor_bottom",
        ],
    ),
    (
        "Appearance",
        &[
            "visible",
            "modulate",
            "self_modulate",
            "z_index",
            "z_as_relative",
            "show_behind_parent",
            "clip_children",
            "y_sort_enabled",
            "texture_filter",
            "material",
        ],
    ),
    (
        "Behaviour",
        &[
            "unique_name_in_owner",
            "top_level",
            "process_mode",
            "process_priority",
            "auto_translate_mode",
        ],
    ),
];

/// The names, sorted by property.
const LABELS: &[(&str, &str)] = &[
    ("alignment", "Alignment"),
    ("allow_greater", "Past the maximum"),
    ("allow_lesser", "Under the minimum"),
    ("anchor_bottom", "Bottom"),
    ("anchor_left", "Left"),
    ("anchor_right", "Right"),
    ("anchor_top", "Top"),
    ("anchors_preset", "Preset"),
    ("auto_translate_mode", "Translate"),
    ("autowrap_mode", "Word wrap"),
    ("button_pressed", "Pressed"),
    ("clear_button_enabled", "Clear button"),
    ("clip_children", "Masks its children"),
    ("clip_contents", "Clip contents"),
    ("clip_text", "Clip the text"),
    ("columns", "Columns"),
    ("custom_minimum_size", "Minimum size"),
    ("disabled", "Disabled"),
    ("editable", "Editable"),
    ("ellipsis_char", "Ellipsis"),
    ("exp_edit", "Exponential"),
    ("expand_icon", "Icon fills"),
    ("flat", "Flat"),
    ("flip_h", "Flip horizontally"),
    ("flip_v", "Flip vertically"),
    ("focus_mode", "Focus"),
    ("focus_neighbor_bottom", "Below"),
    ("focus_neighbor_left", "To the left"),
    ("focus_neighbor_right", "To the right"),
    ("focus_neighbor_top", "Above"),
    ("focus_next", "Next"),
    ("focus_previous", "Previous"),
    ("grow_horizontal", "Horizontal growth"),
    ("grow_vertical", "Vertical growth"),
    ("horizontal_alignment", "Horizontal"),
    ("icon", "Icon"),
    ("icon_alignment", "Icon alignment"),
    ("indeterminate", "No end"),
    ("lines_skipped", "Skipped lines"),
    ("material", "Material"),
    ("max_length", "Longest text"),
    ("max_lines_visible", "Most lines"),
    ("max_value", "Maximum"),
    ("min_value", "Minimum"),
    ("modulate", "Tint"),
    ("mouse_default_cursor_shape", "Cursor"),
    ("mouse_filter", "Mouse"),
    ("offset", "Offset"),
    ("offset_bottom", "Bottom"),
    ("offset_left", "Left"),
    ("offset_right", "Right"),
    ("offset_top", "Top"),
    ("page", "Page"),
    ("pivot_offset", "Pivot"),
    ("pivot_offset_ratio", "Relative pivot"),
    ("placeholder_text", "Placeholder"),
    ("position", "Position"),
    ("prefix", "Prefix"),
    ("process_mode", "Runs"),
    ("process_priority", "Order"),
    ("rotation", "Rotation"),
    ("rounded", "Whole numbers"),
    ("scale", "Scale"),
    ("secret", "Password"),
    ("secret_character", "Password character"),
    ("select_all_on_focus", "Select on focus"),
    ("selected", "Selected"),
    ("selecting_enabled", "Selectable"),
    ("self_modulate", "Own tint"),
    ("show_behind_parent", "Behind parent"),
    ("size", "Size"),
    ("size_flags_horizontal", "Horizontal"),
    ("size_flags_stretch_ratio", "Share of room"),
    ("size_flags_vertical", "Vertical"),
    ("step", "Step"),
    ("stretch_mode", "Fit"),
    ("suffix", "Suffix"),
    ("text", "Text"),
    ("text_overrun_behavior", "Overflow"),
    ("texture", "Texture"),
    ("texture_filter", "Filter"),
    ("toggle_mode", "Toggle"),
    ("tooltip_text", "Tooltip"),
    ("top_level", "Free of its parent"),
    ("unique_name_in_owner", "Unique name"),
    ("uppercase", "Uppercase"),
    ("value", "Value"),
    ("vertical", "Vertical"),
    ("vertical_alignment", "Vertical"),
    ("visible", "Visible"),
    ("visible_characters", "Visible letters"),
    ("visible_ratio", "Visible part"),
    ("y_sort_enabled", "Sort by height"),
    ("z_as_relative", "Relative layer"),
    ("z_index", "Layer"),
];

/// Where what a scene holds and nothing reads yet is shown.
pub(crate) const IDLE: &str = "Without effect yet";

/// What every node in 2D may hold and only some read, each in a section of their own.
pub(crate) const ELSEWHERE: &[&str] = &["texture_repeat"];

/// The name of `key`, or `key` itself.
pub(crate) fn label(key: &'static str) -> &'static str {
    LABELS
        .binary_search_by(|(k, _)| (*k).cmp(key))
        .ok()
        .and_then(|i| LABELS.get(i))
        .map_or(key, |(_, name)| name)
}

/// The section `key` goes in when `class` declares it, and its place among all of them.
pub(crate) fn section(class: &str, key: &str) -> Option<(&'static str, usize)> {
    if !matches!(class, "CanvasItem" | "Control" | "Node" | "Node2D") {
        return None;
    }
    let mut before = 0;
    for (title, keys) in SECTIONS {
        if let Some(i) = keys.iter().position(|k| *k == key) {
            return Some((title, before + i));
        }
        before += keys.len();
    }
    None
}

/// The choices of `key` where the table's do not say what leaving it alone does.
pub(crate) fn choices(key: &str) -> Option<(&'static str, i64)> {
    Some(match key {
        "mouse_filter" => (
            "Automatic:-1,Stops the mouse:0,Lets it through:1,Ignores it:2",
            -1,
        ),
        "focus_mode" => ("Automatic:-1,None:0,Click:1,All:2", -1),
        "mouse_default_cursor_shape" => (
            "Automatic,I-Beam,Pointing Hand,Cross,Wait,Busy,Drag,Can Drop,Forbidden,\
             Vertical Resize,Horizontal Resize,Secondary Diagonal Resize,Main Diagonal Resize,\
             Move,Vertical Split,Horizontal Split,Help",
            0,
        ),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_sorted_and_of_real_properties() {
        assert!(LABELS.windows(2).all(|w| w[0].0 < w[1].0));
        let known = |key: &str| {
            orbe_classes::all()
                .iter()
                .any(|c| c.props.iter().any(|p| p.name == key))
        };
        for (key, _) in LABELS {
            assert!(known(key), "{key}");
        }
        for key in SECTIONS.iter().flat_map(|(_, keys)| *keys) {
            assert_ne!(label(key), *key, "{key} has no name");
        }
    }

    #[test]
    fn what_every_control_has_is_all_in_a_section() {
        for class in ["Control", "CanvasItem"] {
            for p in orbe_classes::class(class).unwrap().props {
                let idle = orbe_classes::is_idle(class, p.name) || ELSEWHERE.contains(&p.name);
                assert_eq!(
                    section(class, p.name).is_none(),
                    idle || matches!(p.name, "theme" | "theme_type_variation"),
                    "{}",
                    p.name
                );
            }
        }
    }
}
