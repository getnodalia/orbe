// SPDX-License-Identifier: MIT
//! What a theme can say about each control, a scene that shows it, and themes to start from.

use crate::i18n::tr;
use orbe_core::{Handle, Variant};
use orbe_math::{Color, Vec2};
use orbe_scene::{Node, SceneTree, Theme};
use std::collections::BTreeMap;

/// What something a theme says is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Thing {
    /// A box, and the colour it starts with.
    Box(&'static str),
    /// A colour, and the one there is with no theme.
    Color(&'static str),
    /// A distance, and the one there is with no theme.
    Space(i64),
}

/// Something a theme says about a class.
pub(crate) struct Item {
    pub(crate) name: &'static str,
    pub(crate) label: &'static str,
    pub(crate) thing: Thing,
}

/// A class of controls a theme can say things about.
pub(crate) struct Class {
    /// Empty for what is said of every control.
    pub(crate) name: &'static str,
    /// Whether it has letters of its own, to give them a font and a size.
    pub(crate) letters: bool,
    pub(crate) items: &'static [Item],
}

const fn face(name: &'static str, label: &'static str, from: &'static str) -> Item {
    Item {
        name,
        label,
        thing: Thing::Box(from),
    }
}

const fn ink(name: &'static str, label: &'static str, from: &'static str) -> Item {
    Item {
        name,
        label,
        thing: Thing::Color(from),
    }
}

const fn space(name: &'static str, label: &'static str, from: i64) -> Item {
    Item {
        name,
        label,
        thing: Thing::Space(from),
    }
}

const fn class(name: &'static str, letters: bool, items: &'static [Item]) -> Class {
    Class {
        name,
        letters,
        items,
    }
}

const WHITE: &str = "#ffffff";
const HINT: &str = "#9098a8";

/// Every class and what there is to say about it.
pub(crate) const CLASSES: &[Class] = &[
    class("", true, &[ink("font_color", "Text", WHITE)]),
    class(
        "Button",
        true,
        &[
            face("normal", "Normal", "#2a303d"),
            face("hover", "Under the pointer", "#363e4e"),
            face("pressed", "Pressed", "#1b2c5e"),
            face("disabled", "Disabled", "#1e222d"),
            face("focus", "With the keyboard", "#3f74db"),
            ink("font_color", "Text", WHITE),
            ink("font_hover_color", "Under the pointer", WHITE),
            ink("font_pressed_color", "Pressed", WHITE),
            ink("font_focus_color", "With the keyboard", WHITE),
            ink("font_disabled_color", "Disabled", HINT),
        ],
    ),
    class("CheckBox", true, CHECKS),
    class("CheckButton", true, CHECKS),
    class(
        "LinkButton",
        true,
        &[
            ink("font_color", "Text", "#3f74db"),
            ink("font_hover_color", "Under the pointer", WHITE),
            ink("font_disabled_color", "Disabled", HINT),
        ],
    ),
    class("Label", true, &[ink("font_color", "Text", WHITE)]),
    class(
        "RichTextLabel",
        true,
        &[ink("default_color", "Text", WHITE)],
    ),
    class("Panel", false, &[face("panel", "Background", "#15171c")]),
    class(
        "PanelContainer",
        false,
        &[face("panel", "Background", "#15171c")],
    ),
    class(
        "PopupPanel",
        false,
        &[face("panel", "Background", "#15171c")],
    ),
    class(
        "PopupMenu",
        false,
        &[
            face("panel", "Background", "#1e222d"),
            face("hover", "Under the pointer", "#1b2c5e"),
            ink("font_color", "Text", WHITE),
            ink("font_hover_color", "Under the pointer", WHITE),
            ink("font_disabled_color", "Disabled", HINT),
            ink("font_separator_color", "Lines", "#5a6478"),
        ],
    ),
    class(
        "LineEdit",
        true,
        &[
            face("normal", "Normal", "#1e222d"),
            face("focus", "With the keyboard", "#3f74db"),
            ink("font_color", "Text", WHITE),
            ink("font_placeholder_color", "Hint", HINT),
            ink("selection_color", "Marked text", "#325496"),
            ink("caret_color", "Caret", WHITE),
        ],
    ),
    class(
        "TooltipPanel",
        false,
        &[face("panel", "Background", "#1e222d")],
    ),
    class("TooltipLabel", false, &[ink("font_color", "Text", WHITE)]),
    class("TextEdit", true, WRITING),
    class("CodeEdit", true, CODE),
    class(
        "ProgressBar",
        true,
        &[
            face("background", "Background", "#1e222d"),
            face("fill", "What is done", "#3f74db"),
            ink("font_color", "Text", WHITE),
        ],
    ),
    class("HSlider", false, SLIDER),
    class("VSlider", false, SLIDER),
    class(
        "ScrollBar",
        false,
        &[
            face("scroll", "Background", "#3a4152"),
            face("grabber", "Handle", HINT),
        ],
    ),
    class("TabContainer", true, TABS),
    class("TabBar", true, TAB_ROW),
    class(
        "FoldableContainer",
        true,
        &[
            face("panel", "Background", "#15171c"),
            face("title_panel", "Title", "#3a4152"),
            face("title_collapsed_panel", "Title when folded", "#3a4152"),
            ink("font_color", "Text", WHITE),
        ],
    ),
    class("ItemList", true, ROWS),
    class("Tree", true, ROWS),
    class("AcceptDialog", true, DIALOG),
    class("BoxContainer", false, &[space("separation", "Gap", 4)]),
    class(
        "GridContainer",
        false,
        &[
            space("h_separation", "Gap across", 4),
            space("v_separation", "Gap down", 4),
        ],
    ),
    class(
        "FlowContainer",
        false,
        &[
            space("h_separation", "Gap across", 4),
            space("v_separation", "Gap down", 4),
        ],
    ),
    class(
        "MarginContainer",
        false,
        &[
            space("margin_left", "Left", 0),
            space("margin_top", "Top", 0),
            space("margin_right", "Right", 0),
            space("margin_bottom", "Bottom", 0),
        ],
    ),
    class("SplitContainer", false, &[space("separation", "Gap", 12)]),
];

const CHECKS: &[Item] = &[
    face("checked", "Ticked", "#3f74db"),
    face("unchecked", "Not ticked", "#1e222d"),
    face("focus", "With the keyboard", "#3f74db"),
    ink("check_color", "Tick", WHITE),
    ink("font_color", "Text", WHITE),
    ink("font_disabled_color", "Disabled", HINT),
];

const WRITING: &[Item] = &[
    face("normal", "Normal", "#1e222d"),
    face("focus", "With the keyboard", "#3f74db"),
    ink("font_color", "Text", WHITE),
    ink("font_placeholder_color", "Hint", HINT),
    ink("selection_color", "Marked text", "#325496"),
    ink("caret_color", "Caret", WHITE),
];

const CODE: &[Item] = &[
    face("normal", "Normal", "#1e222d"),
    face("focus", "With the keyboard", "#3f74db"),
    ink("font_color", "Text", WHITE),
    ink("line_number_color", "Line numbers", HINT),
    ink("selection_color", "Marked text", "#325496"),
    ink("caret_color", "Caret", WHITE),
];

const SLIDER: &[Item] = &[
    face("slider", "Background", "#3a4152"),
    face("grabber_area", "What is done", "#3f74db"),
    face("grabber", "Handle", WHITE),
];

const TABS: &[Item] = &[
    face("panel", "Background", "#15171c"),
    face("tab_selected", "Chosen tab", "#2a303d"),
    face("tab_unselected", "Other tabs", "#1e222d"),
    ink("font_selected_color", "Chosen tab", WHITE),
    ink("font_unselected_color", "Other tabs", HINT),
];

const TAB_ROW: &[Item] = &[
    face("tab_selected", "Chosen tab", "#2a303d"),
    face("tab_unselected", "Other tabs", "#1e222d"),
    ink("font_selected_color", "Chosen tab", WHITE),
    ink("font_unselected_color", "Other tabs", HINT),
];

const ROWS: &[Item] = &[
    face("panel", "Background", "#1e222d"),
    face("selected", "Chosen row", "#1b2c5e"),
    ink("font_color", "Text", WHITE),
    ink("font_selected_color", "Chosen row", WHITE),
];

const DIALOG: &[Item] = &[
    face("panel", "Background", "#15171c"),
    face("title_panel", "Title", "#3a4152"),
    ink("title_color", "Title", WHITE),
    ink("font_color", "Text", WHITE),
];

impl Class {
    /// Where a theme says what `item` is.
    pub(crate) fn key(&self, item: &Item) -> String {
        // What every control takes is said of the class they all come from.
        let class = if self.name.is_empty() {
            "Control"
        } else {
            self.name
        };
        let group = match item.thing {
            Thing::Box(_) => "styles",
            Thing::Color(_) => "colors",
            Thing::Space(_) => "constants",
        };
        format!("{class}/{group}/{}", item.name)
    }

    /// Where a theme says the font of its letters and their size.
    pub(crate) fn letter_keys(&self) -> [String; 2] {
        if self.name.is_empty() {
            return ["default_font".into(), "default_font_size".into()];
        }
        [
            format!("{}/fonts/font", self.name),
            format!("{}/font_sizes/font_size", self.name),
        ]
    }

    /// Whether `theme` says anything about it.
    pub(crate) fn is_said(&self, theme: &Theme) -> bool {
        if self.name.is_empty() {
            return theme
                .keys()
                .any(|k| !k.contains('/') || k.starts_with("Control/"));
        }
        let own = |k: &String| k.split('/').next() == Some(self.name);
        theme.keys().any(own)
    }
}

/// The colour `text` writes in hexadecimal, as the engine keeps it.
pub(crate) fn hex(text: &str) -> Color {
    Color::from_hex(text).map_or(Color::new(1.0, 1.0, 1.0, 1.0), Color::to_linear)
}

/// How big the scene that shows a class is.
pub(crate) const SAMPLE: (f32, f32) = (340.0, 236.0);

/// A scene being put together.
struct Stage {
    tree: SceneTree,
    root: Handle<Node>,
}

/// A text in the editor's language, when the font of the engine has its letters.
fn say(text: &str) -> String {
    let said = tr(text);
    if said.chars().all(|c| (c as u32) < 0x250) {
        said
    } else {
        text.to_owned()
    }
}

fn yes() -> Variant {
    Variant::Bool(true)
}

fn at(x: f32, y: f32) -> Variant {
    Variant::Vec2(Vec2::new(x, y))
}

impl Stage {
    fn put(
        &mut self,
        kind: &str,
        [x, y, w, h]: [f32; 4],
        props: &[(&str, Variant)],
    ) -> Handle<Node> {
        let node = self.inside(self.root, kind, props);
        let _ = self.tree.set_property(node, "position", at(x, y));
        let _ = self.tree.set_property(node, "size", at(w, h));
        node
    }

    fn inside(
        &mut self,
        parent: Handle<Node>,
        kind: &str,
        props: &[(&str, Variant)],
    ) -> Handle<Node> {
        let name = format!("{kind}{}", self.tree.subtree(self.root).len());
        // A class nobody has leaves the scene as it was.
        let node = self
            .tree
            .add_child(parent, &name, kind)
            .unwrap_or(self.root);
        for (key, value) in props {
            let _ = self.tree.set_property(node, key, value.clone());
        }
        node
    }

    /// Four boxes in a container, to see the room between them.
    fn blocks(&mut self, kind: &str, place: [f32; 4], count: usize, props: &[(&str, Variant)]) {
        let holder = self.put(kind, place, props);
        for _ in 0..count {
            let room = [("custom_minimum_size", at(70.0, 34.0))];
            self.inside(holder, "Panel", &room);
        }
    }
}

/// A scene that shows everything there is to say about the controls called `class`.
pub(crate) fn sample(class: &str) -> Option<SceneTree> {
    let tree = SceneTree::new("Sample", "Control").ok()?;
    let root = tree.root();
    let mut s = Stage { tree, root };
    let _ = s.tree.set_property(root, "size", at(SAMPLE.0, SAMPLE.1));
    let text = |t: &str| ("text", Variant::Str(say(t)));
    match class {
        "" => {
            s.put("Panel", [0.0, 0.0, 340.0, 236.0], &[]);
            s.put("Label", [20.0, 14.0, 300.0, 24.0], &[text("Project")]);
            s.put(
                "LineEdit",
                [20.0, 46.0, 300.0, 30.0],
                &[("placeholder_text", Variant::Str(say("Name")))],
            );
            s.put("Label", [20.0, 88.0, 90.0, 24.0], &[text("Volume")]);
            s.put(
                "HSlider",
                [120.0, 90.0, 200.0, 20.0],
                &[("value", Variant::Float(60.0))],
            );
            s.put(
                "CheckBox",
                [20.0, 122.0, 140.0, 24.0],
                &[text("Sound"), ("button_pressed", yes())],
            );
            s.put(
                "ProgressBar",
                [170.0, 122.0, 150.0, 24.0],
                &[("value", Variant::Float(40.0))],
            );
            s.put("Button", [20.0, 184.0, 145.0, 34.0], &[text("Cancel")]);
            s.put(
                "Button",
                [175.0, 184.0, 145.0, 34.0],
                &[text("Play"), ("hovered", yes())],
            );
        }
        "Button" => {
            for (i, (says, state)) in [
                ("Normal", ""),
                ("Under the pointer", "hovered"),
                ("Pressed", "button_pressed"),
                ("Disabled", "disabled"),
                ("With the keyboard", "focused"),
            ]
            .into_iter()
            .enumerate()
            {
                let y = 6.0 + i as f32 * 46.0;
                let mut props = vec![text(says)];
                if !state.is_empty() {
                    props.push((state, yes()));
                }
                s.put("Button", [40.0, y, 260.0, 36.0], &props);
            }
        }
        "CheckBox" | "CheckButton" => {
            for (i, (says, states)) in [
                ("Ticked", &["button_pressed"][..]),
                ("Not ticked", &[]),
                ("With the keyboard", &["button_pressed", "focused"]),
                ("Disabled", &["disabled"]),
            ]
            .into_iter()
            .enumerate()
            {
                let mut props = vec![text(says)];
                props.extend(states.iter().map(|state| (*state, yes())));
                s.put(class, [40.0, 20.0 + i as f32 * 50.0, 280.0, 28.0], &props);
            }
        }
        "LinkButton" => {
            for (i, (says, state)) in [
                ("Normal", ""),
                ("Under the pointer", "hovered"),
                ("Disabled", "disabled"),
            ]
            .into_iter()
            .enumerate()
            {
                let mut props = vec![text(says)];
                if !state.is_empty() {
                    props.push((state, yes()));
                }
                s.put(class, [40.0, 30.0 + i as f32 * 60.0, 260.0, 28.0], &props);
            }
        }
        "Label" | "RichTextLabel" => {
            for (i, says) in ["Play", "Continue", "Volume"].into_iter().enumerate() {
                let place = [40.0, 24.0 + i as f32 * 64.0, 280.0, 48.0];
                s.put(class, place, &[text(says)]);
            }
        }
        "Panel" | "PanelContainer" | "PopupPanel" => {
            s.put(class, [40.0, 28.0, 260.0, 180.0], &[("visible", yes())]);
        }
        "TooltipPanel" | "TooltipLabel" => {
            s.put(
                "Button",
                [60.0, 60.0, 220.0, 36.0],
                &[
                    text("Play"),
                    ("tooltip_text", Variant::Str(say("Hint"))),
                    (orbe_ui::TIP_AT, at(170.0, 108.0)),
                ],
            );
        }
        "PopupMenu" => {
            let says = |t: &str| Variant::Str(say(t));
            s.put(
                "OptionButton",
                [50.0, 10.0, 240.0, 34.0],
                &[
                    ("item_count", Variant::Int(5)),
                    ("selected", Variant::Int(0)),
                    ("popup/item_0/text", says("Play")),
                    ("popup/item_1/text", says("Under the pointer")),
                    ("popup/item_2/separator", yes()),
                    ("popup/item_3/text", says("Disabled")),
                    ("popup/item_3/disabled", yes()),
                    ("popup/item_4/text", says("Volume")),
                    ("popup_open", yes()),
                    ("popup_row", Variant::Int(1)),
                ],
            );
        }
        "LineEdit" => {
            s.put(class, [30.0, 24.0, 280.0, 36.0], &[text("Normal")]);
            s.put(
                class,
                [30.0, 86.0, 280.0, 36.0],
                &[("placeholder_text", Variant::Str(say("Hint")))],
            );
            s.put(
                class,
                [30.0, 148.0, 280.0, 36.0],
                &[
                    text("With the keyboard"),
                    ("focused", yes()),
                    ("caret_column", Variant::Int(3)),
                    ("selection_column", Variant::Int(9)),
                ],
            );
        }
        "TextEdit" | "CodeEdit" => {
            let lines = "let a = 1\nlet b = 2\nlet c = a + b";
            let numbers = ("gutters_draw_line_numbers", yes());
            s.put(
                class,
                [20.0, 12.0, 300.0, 116.0],
                &[
                    ("text", lines.into()),
                    ("focused", yes()),
                    ("caret_line", Variant::Int(1)),
                    ("caret_column", Variant::Int(4)),
                    ("selection_line", Variant::Int(0)),
                    ("selection_column", Variant::Int(4)),
                    numbers.clone(),
                ],
            );
            s.put(
                class,
                [20.0, 148.0, 300.0, 70.0],
                &[("placeholder_text", Variant::Str(say("Hint"))), numbers],
            );
        }
        "ProgressBar" => {
            for (i, value) in [15.0, 50.0, 85.0].into_iter().enumerate() {
                s.put(
                    class,
                    [30.0, 34.0 + i as f32 * 62.0, 280.0, 30.0],
                    &[("value", Variant::Float(value))],
                );
            }
        }
        "HSlider" | "VSlider" => {
            for (i, value) in [15.0, 50.0, 85.0].into_iter().enumerate() {
                let along = 34.0 + i as f32 * 70.0;
                let place = if class == "HSlider" {
                    [30.0, along, 280.0, 20.0]
                } else {
                    [along + 30.0, 14.0, 20.0, 208.0]
                };
                s.put(class, place, &[("value", Variant::Float(value))]);
            }
        }
        "ScrollBar" => {
            let shown = [
                ("page", Variant::Float(35.0)),
                ("value", Variant::Float(20.0)),
            ];
            s.put("HScrollBar", [20.0, 200.0, 270.0, 14.0], &shown);
            s.put("VScrollBar", [306.0, 14.0, 14.0, 176.0], &shown);
        }
        "TabContainer" | "TabBar" => {
            let names = ["Play", "Sound", "Volume"];
            if class == "TabContainer" {
                let tabs = s.put(class, [20.0, 14.0, 300.0, 208.0], &[]);
                for name in names {
                    let page = s.inside(tabs, "Control", &[]);
                    let _ = s.tree.rename(page, &say(name));
                }
            } else {
                let mut props = vec![("tab_count", Variant::Int(3))];
                for (key, name) in ["tab_0/title", "tab_1/title", "tab_2/title"]
                    .into_iter()
                    .zip(names)
                {
                    props.push((key, Variant::Str(say(name))));
                }
                s.put(class, [20.0, 90.0, 300.0, 36.0], &props);
            }
        }
        "FoldableContainer" => {
            let title = |t: &str| ("title", Variant::Str(say(t)));
            s.put(class, [30.0, 14.0, 280.0, 140.0], &[title("Volume")]);
            s.put(
                class,
                [30.0, 178.0, 280.0, 32.0],
                &[title("Sound"), ("folded", yes())],
            );
        }
        "ItemList" | "Tree" => {
            let says = |t: &str| Variant::Str(say(t));
            s.put(
                class,
                [30.0, 14.0, 280.0, 208.0],
                &[
                    ("item_count", Variant::Int(4)),
                    ("item_0/text", says("Play")),
                    ("item_1/text", says("Chosen row")),
                    ("item_1/selected", yes()),
                    ("selected", Variant::Int(1)),
                    ("item_2/text", says("Sound")),
                    ("item_3/text", says("Volume")),
                ],
            );
        }
        "AcceptDialog" => {
            s.put(
                class,
                [20.0, 24.0, 300.0, 186.0],
                &[
                    ("visible", yes()),
                    ("title", Variant::Str(say("Title"))),
                    ("dialog_text", Variant::Str(say("Text"))),
                ],
            );
        }
        "BoxContainer" => {
            s.blocks("HBoxContainer", [20.0, 14.0, 300.0, 50.0], 3, &[]);
            s.blocks("VBoxContainer", [20.0, 80.0, 160.0, 144.0], 3, &[]);
        }
        "GridContainer" => {
            let columns = [("columns", Variant::Int(3))];
            s.blocks(class, [20.0, 20.0, 300.0, 190.0], 9, &columns);
        }
        "FlowContainer" => {
            s.blocks("HFlowContainer", [20.0, 20.0, 300.0, 190.0], 7, &[]);
        }
        "MarginContainer" => {
            s.put("Panel", [40.0, 28.0, 260.0, 180.0], &[]);
            let holder = s.put(class, [40.0, 28.0, 260.0, 180.0], &[]);
            let ink = ("color", Variant::Color(hex("#3f74db")));
            s.inside(holder, "ColorRect", &[ink]);
        }
        "SplitContainer" => {
            s.blocks("HSplitContainer", [20.0, 28.0, 300.0, 180.0], 2, &[]);
        }
        _ => return None,
    }
    Some(s.tree)
}

/// The colours and shapes a whole theme is made from.
struct Palette {
    name: &'static str,
    /// Behind the controls.
    back: &'static str,
    /// What is written or chosen in.
    field: &'static str,
    face: &'static str,
    hover: &'static str,
    press: &'static str,
    edge: &'static str,
    ink: &'static str,
    faint: &'static str,
    accent: &'static str,
    /// What is written over the accent.
    over: &'static str,
    round: i64,
    border: i64,
    shadow: bool,
}

const PALETTES: [Palette; 4] = [
    Palette {
        name: "Night",
        back: "#141826",
        field: "#0d101a",
        face: "#262d45",
        hover: "#333c5c",
        press: "#1c2236",
        edge: "#39425f",
        ink: "#eef1fa",
        faint: "#8d97b5",
        accent: "#5b8cff",
        over: "#ffffff",
        round: 8,
        border: 0,
        shadow: true,
    },
    Palette {
        name: "Paper",
        back: "#f6f1e6",
        field: "#fffdf8",
        face: "#e9e0cd",
        hover: "#dfd3ba",
        press: "#cfc0a2",
        edge: "#c4b594",
        ink: "#3a3226",
        faint: "#8b7e68",
        accent: "#b4552d",
        over: "#fffdf8",
        round: 4,
        border: 1,
        shadow: false,
    },
    Palette {
        name: "Candy",
        back: "#ffe9f3",
        field: "#ffffff",
        face: "#ff8fbf",
        hover: "#ffa9ce",
        press: "#ec6ea5",
        edge: "#f7bcd6",
        ink: "#6b2147",
        faint: "#b8779a",
        accent: "#7a5cff",
        over: "#ffffff",
        round: 16,
        border: 2,
        shadow: true,
    },
    Palette {
        name: "Terminal",
        back: "#050a06",
        field: "#020402",
        face: "#07130a",
        hover: "#0f2a16",
        press: "#17421f",
        edge: "#2c8a45",
        ink: "#7dffa0",
        faint: "#3c9c58",
        accent: "#2fd35d",
        over: "#04140a",
        round: 0,
        border: 1,
        shadow: false,
    },
];

/// The names of the themes to start from: one that says nothing, and the ready-made ones.
pub(crate) fn starts() -> impl Iterator<Item = &'static str> {
    std::iter::once("Empty").chain(PALETTES.iter().map(|p| p.name))
}

/// The theme called `name`.
pub(crate) fn start(name: &str) -> Theme {
    PALETTES
        .iter()
        .find(|p| p.name == name)
        .map(Palette::theme)
        .unwrap_or_default()
}

/// A box with a face, and how round it is.
fn box_of(face: &str, round: i64) -> BTreeMap<String, Variant> {
    BTreeMap::from([
        ("bg_color".to_string(), Variant::Color(hex(face))),
        ("corner_radius".to_string(), Variant::Int(round)),
    ])
}

/// What a box that a theme had not is at first.
pub(crate) fn new_box(name: &str, face: &str) -> Variant {
    if name == "focus" {
        // Only its edge, over the box of the control.
        return Variant::Dict(edge_of(face, 6));
    }
    Variant::Dict(box_of(face, 6))
}

fn edge_of(ink: &str, round: i64) -> BTreeMap<String, Variant> {
    BTreeMap::from([
        ("draw_center".to_string(), Variant::Bool(false)),
        ("border_color".to_string(), Variant::Color(hex(ink))),
        ("border_width".to_string(), Variant::Int(2)),
        ("corner_radius".to_string(), Variant::Int(round)),
    ])
}

impl Palette {
    fn theme(&self) -> Theme {
        let mut out = Theme::new();
        let edged = |face: &str, edge: &str| {
            let mut b = box_of(face, self.round);
            if self.border > 0 {
                b.insert("border_color".into(), Variant::Color(hex(edge)));
                b.insert("border_width".into(), Variant::Int(self.border));
            }
            b
        };
        let raised = |mut b: BTreeMap<String, Variant>| {
            if self.shadow {
                let ink = Color::new(0.0, 0.0, 0.0, 0.3);
                b.insert("shadow_color".into(), Variant::Color(ink));
                b.insert("shadow_size".into(), Variant::Int(6));
                b.insert("shadow_offset".into(), at(0.0, 3.0));
            }
            b
        };
        let mut set = |keys: &[&str], value: Variant| {
            for key in keys {
                out.insert((*key).to_string(), value.clone());
            }
        };
        let ink = |text: &str| Variant::Color(hex(text));
        let flat = |face: &str| Variant::Dict(edged(face, self.edge));
        let bright = |face: &str| Variant::Dict(edged(face, self.accent));
        let plain = |face: &str, round: i64| Variant::Dict(box_of(face, round));

        set(
            &[
                "Control/colors/font_color",
                "TooltipLabel/colors/font_color",
            ],
            ink(self.ink),
        );
        set(&["RichTextLabel/colors/default_color"], ink(self.ink));
        set(
            &[
                "Panel/styles/panel",
                "PanelContainer/styles/panel",
                "FoldableContainer/styles/panel",
                "TabContainer/styles/panel",
            ],
            flat(self.back),
        );
        set(
            &[
                "PopupPanel/styles/panel",
                "PopupMenu/styles/panel",
                "AcceptDialog/styles/panel",
                "TooltipPanel/styles/panel",
            ],
            Variant::Dict(raised(edged(self.back, self.edge))),
        );
        set(&["Button/styles/normal"], flat(self.face));
        set(&["Button/styles/hover"], bright(self.hover));
        set(&["Button/styles/pressed"], bright(self.press));
        set(&["Button/styles/disabled"], flat(self.back));
        set(
            &[
                "Button/styles/focus",
                "LineEdit/styles/focus",
                "TextEdit/styles/focus",
                "CheckBox/styles/focus",
                "CheckButton/styles/focus",
            ],
            Variant::Dict(edge_of(self.accent, self.round)),
        );
        set(
            &[
                "Button/colors/font_disabled_color",
                "LinkButton/colors/font_disabled_color",
                "PopupMenu/colors/font_disabled_color",
                "LineEdit/colors/font_placeholder_color",
                "TextEdit/colors/font_placeholder_color",
                "CodeEdit/colors/line_number_color",
                "TabContainer/colors/font_unselected_color",
                "TabBar/colors/font_unselected_color",
            ],
            ink(self.faint),
        );
        // A tick is as round as it can be without being a circle.
        let small = self.round.min(6);
        for (class, round) in [("CheckBox", small), ("CheckButton", self.round.min(10))] {
            for (name, face, edge) in [
                ("checked", self.accent, self.accent),
                ("unchecked", self.field, self.edge),
            ] {
                let mut b = box_of(face, round);
                b.insert("border_color".into(), ink(edge));
                b.insert("border_width".into(), Variant::Int(self.border.max(1)));
                set(&[&format!("{class}/styles/{name}")], Variant::Dict(b));
            }
        }
        set(&["CheckBox/colors/check_color"], ink(self.over));
        set(&["CheckButton/colors/check_color"], ink(self.faint));
        set(&["LinkButton/colors/font_color"], ink(self.accent));
        set(
            &[
                "LinkButton/colors/font_hover_color",
                "PopupMenu/colors/font_color",
                "LineEdit/colors/caret_color",
                "TextEdit/colors/caret_color",
                "TabContainer/colors/font_selected_color",
                "TabBar/colors/font_selected_color",
                "AcceptDialog/colors/title_color",
            ],
            ink(self.ink),
        );
        set(
            &[
                "PopupMenu/styles/hover",
                "ItemList/styles/selected",
                "Tree/styles/selected",
            ],
            plain(self.accent, small),
        );
        set(
            &[
                "PopupMenu/colors/font_hover_color",
                "ItemList/colors/font_selected_color",
                "Tree/colors/font_selected_color",
            ],
            ink(self.over),
        );
        set(&["PopupMenu/colors/font_separator_color"], ink(self.edge));
        set(
            &[
                "LineEdit/styles/normal",
                "TextEdit/styles/normal",
                "ItemList/styles/panel",
                "Tree/styles/panel",
            ],
            flat(self.field),
        );
        set(
            &[
                "LineEdit/colors/selection_color",
                "TextEdit/colors/selection_color",
            ],
            Variant::Color(Color {
                a: 0.45,
                ..hex(self.accent)
            }),
        );
        set(&["ProgressBar/styles/background"], flat(self.field));
        set(&["ProgressBar/styles/fill"], plain(self.accent, self.round));
        for class in ["HSlider", "VSlider"] {
            set(&[&format!("{class}/styles/slider")], plain(self.edge, 2));
            set(
                &[&format!("{class}/styles/grabber_area")],
                plain(self.accent, 2),
            );
            set(
                &[&format!("{class}/styles/grabber")],
                plain(self.accent, self.round.min(8)),
            );
        }
        set(&["ScrollBar/styles/scroll"], plain(self.field, small));
        set(&["ScrollBar/styles/grabber"], plain(self.faint, small));
        set(
            &[
                "TabContainer/styles/tab_selected",
                "TabBar/styles/tab_selected",
            ],
            flat(self.face),
        );
        set(
            &[
                "TabContainer/styles/tab_unselected",
                "TabBar/styles/tab_unselected",
            ],
            flat(self.back),
        );
        set(
            &[
                "FoldableContainer/styles/title_panel",
                "FoldableContainer/styles/title_collapsed_panel",
                "AcceptDialog/styles/title_panel",
            ],
            flat(self.face),
        );
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use orbe_render::{build_draw_list, render, Image};
    use orbe_scene::Themes;
    use std::sync::Arc;

    fn shot(class: &str, theme: &Theme) -> Image {
        let mut tree = sample(class).unwrap();
        let files = BTreeMap::from([("res://a.theme".to_string(), theme.clone())]);
        tree.set_themes(Arc::new(Themes::new(files, Some("res://a.theme".into()))));
        let clear = Color::new(0.2, 0.2, 0.2, 1.0);
        let list = build_draw_list(&tree);
        render(&list, SAMPLE.0 as u32, SAMPLE.1 as u32, clear).unwrap()
    }

    #[test]
    fn everything_a_theme_can_say_is_seen_in_the_sample() {
        let mut unseen = Vec::new();
        let ugly = Color::new(0.9, 0.1, 0.8, 1.0);
        for class in CLASSES {
            let plain = shot(class.name, &Theme::new());
            for item in class.items {
                let value = match item.thing {
                    Thing::Box(_) => {
                        let mut b = box_of("#e619cc", 3);
                        b.insert("border_color".into(), Variant::Color(ugly));
                        b.insert("border_width".into(), Variant::Int(3));
                        Variant::Dict(b)
                    }
                    Thing::Color(_) => Variant::Color(ugly),
                    Thing::Space(_) => Variant::Int(17),
                };
                let key = class.key(item);
                let theme = Theme::from([(key.clone(), value)]);
                if shot(class.name, &theme) == plain {
                    unseen.push(key);
                }
                assert!(class.is_said(&theme));
            }
            if class.letters {
                let [font, size] = class.letter_keys();
                let theme = Theme::from([(size.clone(), Variant::Int(25))]);
                if shot(class.name, &theme) == plain {
                    unseen.push(size);
                }
                assert!(class.is_said(&Theme::from([(font, "res://a.ttf".into())])));
            }
        }
        assert!(unseen.is_empty(), "{unseen:?}");
    }

    #[test]
    fn what_a_theme_does_not_say_is_told_as_it_is() {
        let mut other = Vec::new();
        for class in CLASSES {
            let plain = shot(class.name, &Theme::new());
            for item in class.items {
                let value = match item.thing {
                    Thing::Color(c) => Variant::Color(hex(c)),
                    Thing::Space(n) => Variant::Int(n),
                    Thing::Box(_) => continue,
                };
                let key = class.key(item);
                let theme = Theme::from([(key.clone(), value)]);
                let now = shot(class.name, &theme);
                let far = now
                    .pixels()
                    .iter()
                    .zip(plain.pixels())
                    .map(|(a, b)| a.abs_diff(*b))
                    .max();
                if far.unwrap() > 2 {
                    other.push(key);
                }
            }
        }
        assert!(other.is_empty(), "{other:?}");
    }

    #[test]
    fn the_ready_made_themes_say_only_what_there_is_to_say() {
        let mut known: Vec<String> = Vec::new();
        for class in CLASSES {
            known.extend(class.items.iter().map(|item| class.key(item)));
        }
        for name in starts().skip(1) {
            let theme = start(name);
            assert!(theme.len() > 50, "{name}");
            for key in theme.keys() {
                assert!(known.contains(key), "{name}: {key}");
            }
            let text = orbe_scene::write_theme(&theme);
            let again = orbe_scene::read_theme(&text, "").unwrap();
            assert_eq!(again.len(), theme.len());
        }
        assert_eq!(starts().next(), Some("Empty"));
        assert!(start("Empty").is_empty());
    }
}
