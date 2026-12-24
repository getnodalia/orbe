// SPDX-License-Identifier: MIT
//! Drop-downs: an `OptionButton` (picks one of its rows) and a `MenuButton` (runs one). Their rows
//! are `item_count` and `popup/item_<number>/text`; `popup_open` says whether they show. A row of a
//! `MenuButton` can open another menu: `submenu` names a `PopupMenu` inside the button, whose rows
//! are `item_<number>/text` and can open others the same way.

use crate::{font_size, num, row_count, row_height, vec_max, Scroll, BAR, FIELD_PADDING, LIMIT};
use orbe_core::{Handle, Variant};
use orbe_math::Vec2;
use orbe_scene::{Node, SceneTree};

/// Most rows a drop-down shows at once; it scrolls past that.
pub const POPUP_ROWS: usize = 8;
/// Most menus open one inside another.
const MENUS: usize = 16;

/// Whether the control opens a list of rows.
pub fn is_dropdown(tree: &SceneTree, h: Handle<Node>) -> bool {
    matches!(
        tree.node(h).map(Node::kind),
        Some("OptionButton" | "MenuButton" | "MenuBar")
    )
}

/// A title of a `MenuBar`: one of the `PopupMenu`s inside it, side by side.
#[derive(Clone, Debug, PartialEq)]
pub struct BarTitle {
    /// The menu it opens.
    pub menu: Handle<Node>,
    /// Where it starts, from the bar's left edge.
    pub x: f32,
    /// How wide it is.
    pub width: f32,
    /// Its words: the menu's `title`, or else its name.
    pub text: String,
}

/// The titles of a `MenuBar`, left to right; a hidden menu has none.
pub fn bar_titles(tree: &SceneTree, h: Handle<Node>) -> Vec<BarTitle> {
    let Some(node) = tree.node(h).filter(|n| n.kind() == "MenuBar") else {
        return Vec::new();
    };
    let letters = font_size(tree, h) * 0.75;
    let mut x = 0.0;
    let mut out = Vec::new();
    for menu in node.children().iter().copied() {
        let Some(child) = tree.node(menu).filter(|n| n.kind() == "PopupMenu") else {
            continue;
        };
        if tree.property(menu, "visible") == Some(&Variant::Bool(false)) {
            continue;
        }
        let text = match tree.property(menu, "title") {
            Some(Variant::Str(s)) if !s.is_empty() => s.to_string(),
            _ => child.name().to_string(),
        };
        let width = (text.chars().count() as f32 * letters).min(LIMIT) + FIELD_PADDING * 3.0;
        out.push(BarTitle {
            menu,
            x,
            width,
            text,
        });
        x += width;
    }
    out
}

/// What a row says about `key`. The rows of a drop-down are `popup/item_<n>`, those of the
/// `PopupMenu` of a submenu `item_<n>`.
fn item<'a>(tree: &'a SceneTree, menu: Handle<Node>, row: usize, key: &str) -> Option<&'a Variant> {
    let own = tree.node(menu).map(Node::kind) == Some("PopupMenu");
    let at = if own { "" } else { "popup/" };
    tree.property(menu, &format!("{at}item_{row}/{key}"))
}

fn is_on(v: Option<&Variant>) -> bool {
    matches!(v, Some(Variant::Bool(true)))
}

/// The text of a row.
pub fn choice_text(tree: &SceneTree, menu: Handle<Node>, row: usize) -> &str {
    match item(tree, menu, row, "text") {
        Some(Variant::Str(s)) => s,
        _ => "",
    }
}

/// The number a row reports: its `id`, or its place.
pub fn choice_id(tree: &SceneTree, menu: Handle<Node>, row: usize) -> i64 {
    match item(tree, menu, row, "id") {
        Some(Variant::Int(i)) => *i,
        _ => i64::try_from(row).unwrap_or(0),
    }
}

/// Whether a row can be picked.
pub fn choice_enabled(tree: &SceneTree, menu: Handle<Node>, row: usize) -> bool {
    row < row_count(tree, menu)
        && !["disabled", "separator"]
            .iter()
            .any(|key| is_on(item(tree, menu, row, key)))
}

/// Whether a row only divides the ones around it.
pub fn choice_divides(tree: &SceneTree, menu: Handle<Node>, row: usize) -> bool {
    is_on(item(tree, menu, row, "separator"))
}

/// The mark a row can carry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    /// A tick.
    Tick,
    /// A dot: one of several.
    Dot,
}

/// The mark a row can carry (`checkable`: 1 a tick, 2 a dot), and whether it does (`checked`).
pub fn choice_mark(tree: &SceneTree, menu: Handle<Node>, row: usize) -> Option<(Mark, bool)> {
    let mark = match item(tree, menu, row, "checkable") {
        Some(Variant::Int(1) | Variant::Bool(true)) => Mark::Tick,
        Some(Variant::Int(2)) => Mark::Dot,
        _ => return None,
    };
    Some((mark, is_on(item(tree, menu, row, "checked"))))
}

/// The submenu a row opens: the `PopupMenu` inside `menu` that its `submenu` names. An
/// `OptionButton` has none.
pub fn submenu(tree: &SceneTree, menu: Handle<Node>, row: usize) -> Option<Handle<Node>> {
    if tree.node(menu).map(Node::kind) == Some("OptionButton") {
        return None;
    }
    let Some(Variant::Str(name)) = item(tree, menu, row, "submenu") else {
        return None;
    };
    tree.child_named(menu, name)
        .filter(|h| tree.node(*h).map(Node::kind) == Some("PopupMenu"))
        .filter(|h| row_count(tree, *h) > 0)
}

/// The row of `menu` whose submenu shows, and that submenu.
pub fn unfolded(tree: &SceneTree, menu: Handle<Node>) -> Option<(usize, Handle<Node>)> {
    (0..row_count(tree, menu)).find_map(|row| {
        let sub = submenu(tree, menu, row)?;
        is_on(tree.property(sub, "popup_open")).then_some((row, sub))
    })
}

/// The room the longest row's text takes; `looks` says how large the letters are.
fn longest(tree: &SceneTree, menu: Handle<Node>, looks: Handle<Node>) -> f32 {
    let letters = (0..row_count(tree, menu))
        .map(|row| choice_text(tree, menu, row).chars().count())
        .max()
        .unwrap_or(0);
    (letters as f32 * font_size(tree, looks) * 0.75).min(LIMIT)
}

/// The room a drop-down's button needs, given what its own `text` takes.
pub(crate) fn button_min(tree: &SceneTree, h: Handle<Node>, own: Vec2) -> Vec2 {
    if tree.node(h).map(Node::kind) == Some("MenuBar") {
        let width = bar_titles(tree, h).iter().map(|t| t.width).sum();
        return vec_max(own, Vec2::new(width, font_size(tree, h) * 1.25 + 12.0));
    }
    if tree.node(h).map(Node::kind) != Some("OptionButton") {
        return own;
    }
    let fs = font_size(tree, h);
    let fits = tree.property(h, "fit_to_longest_item") != Some(&Variant::Bool(false));
    let text = if fits { longest(tree, h, h) } else { 0.0 };
    // Its text, then an arrow.
    let row = Vec2::new(text + fs + FIELD_PADDING * 3.0, fs * 1.25 + 16.0);
    vec_max(Vec2::new(own.x + fs, own.y), row)
}

/// Rows that show: those of an open drop-down, or of a submenu of it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Menu {
    /// Whose rows they are: the drop-down, or the `PopupMenu` of a submenu.
    pub node: Handle<Node>,
    /// Where they start, from the drop-down's own corner.
    pub at: Vec2,
    /// The view onto them.
    pub scroll: Scroll,
    /// The room before the texts, for the marks.
    pub before: f32,
    /// The room after the texts, for the arrows of the rows that open a submenu.
    pub after: f32,
}

impl Menu {
    fn new(
        tree: &SceneTree,
        node: Handle<Node>,
        looks: Handle<Node>,
        at: Vec2,
        least: f32,
    ) -> Self {
        let rows = row_count(tree, node);
        let long = rows > POPUP_ROWS;
        let bar = if long { BAR } else { 0.0 };
        let room = |some: bool| {
            if some {
                font_size(tree, looks) + 4.0
            } else {
                0.0
            }
        };
        let before = room((0..rows).any(|r| choice_mark(tree, node, r).is_some()));
        let after = room((0..rows).any(|r| submenu(tree, node, r).is_some()));
        let own = longest(tree, node, looks) + before + after + FIELD_PADDING * 2.0 + bar;
        let height = row_height(tree, looks);
        let view = Vec2::new(least.max(own) - bar, rows.min(POPUP_ROWS) as f32 * height);
        let mut scroll = Scroll {
            view,
            content: Vec2::new(view.x, rows as f32 * height),
            offset: Vec2::ZERO,
            bars: (false, long),
        };
        let offset = num(tree.property(node, "popup_scroll")).unwrap_or(0.0);
        scroll.offset.y = offset.clamp(0.0, scroll.most().y);
        // Where the runtime moved it so that it shows.
        let by = match tree.property(node, "popup_offset") {
            Some(Variant::Vec2(v)) if v.is_finite() => *v,
            _ => Vec2::ZERO,
        };
        Self {
            node,
            at: Vec2::new(at.x + by.x, at.y + by.y),
            scroll,
            before,
            after,
        }
    }

    /// How wide the rows and their bar are.
    pub fn width(&self) -> f32 {
        self.scroll.view.x + if self.scroll.bars.1 { BAR } else { 0.0 }
    }
}

/// The rows that show for a drop-down of `size`: its own, then those of the submenus open one
/// inside another. Empty while it is closed or has no rows.
pub fn menus(tree: &SceneTree, h: Handle<Node>, size: Vec2) -> Vec<Menu> {
    let open = is_dropdown(tree, h) && is_on(tree.property(h, "popup_open"));
    if !open {
        return Vec::new();
    }
    let height = row_height(tree, h);
    // The bar's rows are those of the menu under its open title.
    let (first, x, least) = if tree.node(h).map(Node::kind) == Some("MenuBar") {
        let Some(title) = bar_titles(tree, h)
            .into_iter()
            .find(|t| is_on(tree.property(t.menu, "popup_open")))
        else {
            return Vec::new();
        };
        (title.menu, title.x, title.width)
    } else {
        (h, 0.0, size.x)
    };
    if row_count(tree, first) == 0 {
        return Vec::new();
    }
    let mut last = Menu::new(tree, first, h, Vec2::new(x, size.y), least);
    let mut out = vec![last];
    while out.len() < MENUS {
        let Some((row, sub)) = unfolded(tree, last.node) else {
            break;
        };
        // Beside its row, sharing the edge.
        let y = last.at.y + row as f32 * height - last.scroll.offset.y;
        let at = Vec2::new(last.at.x + last.width() + 1.0, y);
        last = Menu::new(tree, sub, h, at, 0.0);
        out.push(last);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_drop_down_is_as_wide_as_its_longest_row_and_shows_eight() {
        let mut t = SceneTree::new("O", "OptionButton").unwrap();
        let r = t.root();
        t.set_property(r, "item_count", Variant::Int(3)).unwrap();
        t.set_property(r, "popup/item_1/text", Variant::from("Hard mode"))
            .unwrap();
        t.set_property(r, "popup/item_2/disabled", Variant::Bool(true))
            .unwrap();
        // Nine letters of 12, the arrow and three gaps.
        assert_eq!(crate::min_size(&t, r, 0), Vec2::new(148.0, 36.0));
        assert!(choice_enabled(&t, r, 1) && !choice_enabled(&t, r, 2));
        assert!(!choice_enabled(&t, r, 3));
        let size = Vec2::new(50.0, 30.0);
        assert!(menus(&t, r, size).is_empty());
        t.set_property(r, "popup_open", Variant::Bool(true))
            .unwrap();
        let m = menus(&t, r, size)[0];
        let shown = (m.at, m.scroll.view);
        assert_eq!(shown, (Vec2::new(0.0, 30.0), Vec2::new(124.0, 78.0)));
        t.set_property(r, "item_count", Variant::Int(20)).unwrap();
        t.set_property(r, "popup_scroll", Variant::Int(9000))
            .unwrap();
        let s = menus(&t, r, size)[0].scroll;
        assert_eq!((s.view.y, s.offset.y, s.bars.1), (208.0, 312.0, true));
    }

    #[test]
    fn a_submenu_shows_beside_its_row() {
        let mut t = SceneTree::new("M", "MenuButton").unwrap();
        let r = t.root();
        let sub = t.add_child(r, "More", "PopupMenu").unwrap();
        for (h, k, v) in [
            (r, "item_count", Variant::Int(2)),
            (r, "popup/item_0/checkable", Variant::Int(2)),
            (r, "popup/item_0/checked", Variant::Bool(true)),
            (r, "popup/item_1/text", Variant::from("More")),
            (r, "popup/item_1/submenu", Variant::from("More")),
            (r, "popup_open", Variant::Bool(true)),
            (sub, "item_0/text", Variant::from("Red")),
            (sub, "item_0/id", Variant::Int(7)),
            (sub, "popup_open", Variant::Bool(true)),
        ] {
            t.set_property(h, k, v).unwrap();
        }
        let size = Vec2::new(50.0, 30.0);
        assert_eq!(submenu(&t, r, 1), None, "it has no rows");
        t.set_property(sub, "item_count", Variant::Int(1)).unwrap();
        let shown = menus(&t, r, size);
        assert_eq!(shown.len(), 2);
        // Four letters of 12, room for the marks and for the arrow, and two gaps.
        assert_eq!(shown[0].width(), 104.0);
        assert_eq!((shown[1].node, shown[1].at), (sub, Vec2::new(105.0, 56.0)));
        assert_eq!(choice_mark(&t, r, 0), Some((Mark::Dot, true)));
        assert_eq!((choice_text(&t, sub, 0), choice_id(&t, sub, 0)), ("Red", 7));
        // Its rows fit the letters of the button.
        t.set_property(r, "theme_override_font_sizes/font_size", Variant::Int(32))
            .unwrap();
        assert_eq!(menus(&t, r, size)[1].scroll.view.y, row_height(&t, r));
        // A name that is not one of its own menus opens nothing.
        t.set_property(r, "popup/item_1/submenu", Variant::from("../M"))
            .unwrap();
        assert_eq!(menus(&t, r, size).len(), 1);
    }
}
