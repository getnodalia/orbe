// SPDX-License-Identifier: MIT
//! Controls that show a part of what they hold: `ScrollContainer`, `TabContainer` and `ItemList`.
//! What the drawing and the running game must agree on: which page shows, how far a view is
//! scrolled, and where bars, tabs and rows are.

use crate::{flags, font_size, is_control, num, Layout, EXPAND, LIMIT};
use orbe_core::{Handle, Variant};
use orbe_math::Vec2;
use orbe_scene::{Node, SceneTree};

/// Thickness of a scroll bar.
pub const BAR: f32 = 10.0;
/// Shortest a scroll bar's thumb gets.
const THUMB: f32 = 20.0;
/// Most rows an `ItemList` has and most tabs a `TabContainer` shows.
pub const MAX_ROWS: usize = 10_000;
/// How much further right each level of a `Tree` is.
pub const INDENT: f32 = 16.0;
/// How deep the rows of a `Tree` go.
const MAX_LEVEL: usize = 64;
/// Room at each side of a tab's title and of a row's text.
pub const TAB_PADDING: f32 = 12.0;

/// A view onto something larger.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Scroll {
    /// The part of the control the content shows through, from its top-left corner.
    pub view: Vec2,
    /// The size of the content.
    pub content: Vec2,
    /// How far it is scrolled, between zero and [`Scroll::most`].
    pub offset: Vec2,
    /// Whether the horizontal and the vertical bar show.
    pub bars: (bool, bool),
}

impl Scroll {
    /// The furthest it scrolls along each axis.
    pub fn most(&self) -> Vec2 {
        Vec2::new(
            (self.content.x - self.view.x).max(0.0),
            (self.content.y - self.view.y).max(0.0),
        )
    }

    /// Where the thumb of a bar starts and its length, along the bar.
    pub fn thumb(&self, vertical: bool) -> (f32, f32) {
        let (view, content, offset, most) = self.axis(vertical);
        let length = (view * view / content.max(1.0)).clamp(THUMB.min(view), view);
        let start = if most > 0.0 {
            (view - length) * offset / most
        } else {
            0.0
        };
        (start, length)
    }

    /// The offset that puts the start of the thumb at `start`.
    pub fn offset_for(&self, vertical: bool, start: f32) -> f32 {
        let (view, _, _, most) = self.axis(vertical);
        let room = view - self.thumb(vertical).1;
        if room > 0.0 && start.is_finite() {
            (start / room).clamp(0.0, 1.0) * most
        } else {
            0.0
        }
    }

    fn axis(&self, vertical: bool) -> (f32, f32, f32, f32) {
        let most = self.most();
        if vertical {
            (self.view.y, self.content.y, self.offset.y, most.y)
        } else {
            (self.view.x, self.content.x, self.offset.x, most.x)
        }
    }
}

/// Whether an axis scrolls and whether its bar shows, for a scroll mode (0 off, 1 as needed, 2
/// always, 3 never shown, 4 room kept; anything else as needed).
fn mode(tree: &SceneTree, h: Handle<Node>, key: &str) -> i64 {
    match tree.property(h, key) {
        Some(Variant::Int(i)) => *i,
        _ => 1,
    }
}

/// Whether a `ScrollContainer` scrolls along each axis.
pub(crate) fn scrolls(tree: &SceneTree, h: Handle<Node>) -> (bool, bool) {
    (
        mode(tree, h, "horizontal_scroll_mode") != 0,
        mode(tree, h, "vertical_scroll_mode") != 0,
    )
}

/// How a `ScrollContainer` of `size` shows a child that needs `min`, and the child's size.
pub(crate) fn scroll_of(
    tree: &SceneTree,
    h: Handle<Node>,
    child: Handle<Node>,
    size: Vec2,
    min: Vec2,
) -> (Scroll, Vec2) {
    let modes = (
        mode(tree, h, "horizontal_scroll_mode"),
        mode(tree, h, "vertical_scroll_mode"),
    );
    let bar = |mode: i64, need: bool| match mode {
        0 | 3 => false,
        2 | 4 => true,
        _ => need,
    };
    // One bar takes room from the other axis, which may then need its own.
    let mut bars = (false, false);
    for _ in 0..2 {
        let room = Vec2::new(
            size.x - if bars.1 { BAR } else { 0.0 },
            size.y - if bars.0 { BAR } else { 0.0 },
        );
        bars = (
            bar(modes.0, bars.0 || min.x > room.x),
            bar(modes.1, bars.1 || min.y > room.y),
        );
    }
    let view = Vec2::new(
        (size.x - if bars.1 { BAR } else { 0.0 }).max(0.0),
        (size.y - if bars.0 { BAR } else { 0.0 }).max(0.0),
    );
    let along = |mode: i64, key: &str, min: f32, view: f32| {
        if mode == 0 || flags(tree, child, key) & EXPAND != 0 {
            min.max(view)
        } else {
            min
        }
    };
    let content = Vec2::new(
        along(modes.0, "size_flags_horizontal", min.x, view.x),
        along(modes.1, "size_flags_vertical", min.y, view.y),
    );
    let mut out = Scroll {
        view,
        content,
        offset: Vec2::ZERO,
        bars,
    };
    let most = out.most();
    let at = |key: &str| num(tree.property(h, key)).unwrap_or(0.0).max(0.0);
    out.offset = Vec2::new(
        at("scroll_horizontal").min(most.x),
        at("scroll_vertical").min(most.y),
    );
    (out, content)
}

/// The pages of a `TabContainer`: its `Control` children, in order.
pub fn pages(tree: &SceneTree, h: Handle<Node>) -> Vec<Handle<Node>> {
    let Some(node) = tree.node(h) else {
        return Vec::new();
    };
    let kids = node.children().iter().copied();
    kids.filter(|c| is_control(tree, *c))
        .take(MAX_ROWS)
        .collect()
}

/// How many tabs a `TabContainer` (its pages) or a `TabBar` (`tab_count`) has.
pub fn tab_count(tree: &SceneTree, h: Handle<Node>) -> usize {
    if tree.node(h).map(Node::kind) == Some("TabBar") {
        match tree.property(h, "tab_count") {
            Some(Variant::Int(i)) => usize::try_from(*i).unwrap_or(0).min(MAX_ROWS),
            _ => 0,
        }
    } else {
        pages(tree, h).len()
    }
}

/// Which page of a `TabContainer` shows: `current_tab`, the first when unset.
pub fn current_tab(tree: &SceneTree, h: Handle<Node>) -> usize {
    match tree.property(h, "current_tab") {
        Some(Variant::Int(i)) => usize::try_from(*i).unwrap_or(0),
        _ => 0,
    }
}

/// The room the arrow of a `FoldableContainer`'s title takes.
pub const FOLD_MARK: f32 = 20.0;

/// The title of a `FoldableContainer`.
pub fn fold_title(tree: &SceneTree, h: Handle<Node>) -> &str {
    match tree.property(h, "title") {
        Some(Variant::Str(s)) => s,
        _ => "",
    }
}

/// Whether a `FoldableContainer` is folded: only its title bar is left.
pub fn is_folded(tree: &SceneTree, h: Handle<Node>) -> bool {
    tree.node(h)
        .is_some_and(|n| n.kind() == "FoldableContainer")
        && tree.property(h, "folded") == Some(&Variant::Bool(true))
}

/// The height of a `FoldableContainer`'s title bar.
pub fn fold_height(tree: &SceneTree, h: Handle<Node>) -> f32 {
    font_size(tree, h) * 1.25 + 12.0
}

/// Where a `FoldableContainer` of `size` has its title bar (its top edge) and what it holds
/// (theirs). `title_position` 1 puts the title at the bottom; folded, it is all there is.
pub fn fold_tops(tree: &SceneTree, h: Handle<Node>, size: Vec2) -> (f32, f32) {
    let height = fold_height(tree, h);
    if tree.property(h, "title_position") != Some(&Variant::Int(1)) {
        (0.0, height)
    } else if is_folded(tree, h) {
        (0.0, 0.0)
    } else {
        ((size.y - height).max(0.0), 0.0)
    }
}

/// Whether a node shows, leaving its ancestors aside. For a page of a `TabContainer` that is
/// whether it is the current one, whatever its `visible` says.
pub fn is_shown(tree: &SceneTree, h: Handle<Node>) -> bool {
    let parent = tree.node(h).and_then(Node::parent);
    if parent.is_some_and(|p| is_folded(tree, p)) {
        return false;
    }
    if let Some(p) = parent.filter(|p| tree.node(*p).is_some_and(|n| n.kind() == "TabContainer")) {
        if is_control(tree, h) {
            let kids = tree.node(p).map(Node::children).unwrap_or(&[]);
            let mut pages = kids.iter().filter(|c| is_control(tree, **c));
            return pages.nth(current_tab(tree, p)) == Some(&h);
        }
    }
    !matches!(tree.property(h, "visible"), Some(Variant::Bool(false)))
}

/// One tab of a `TabContainer`.
#[derive(Clone, Debug, PartialEq)]
pub struct Tab {
    /// Its title.
    pub title: String,
    /// Its left edge.
    pub left: f32,
    /// Its width.
    pub width: f32,
}

/// The height of a `TabContainer`'s row of tabs; zero when `tabs_visible` is off.
pub fn tab_height(tree: &SceneTree, h: Handle<Node>) -> f32 {
    if matches!(tree.property(h, "tabs_visible"), Some(Variant::Bool(false))) {
        0.0
    } else {
        font_size(tree, h) * 1.25 + 12.0
    }
}

/// Where a `TabContainer` of `size` has its tabs (their top edge) and its pages (theirs).
pub fn tab_tops(tree: &SceneTree, h: Handle<Node>, size: Vec2) -> (f32, f32) {
    let height = tab_height(tree, h);
    if tree.property(h, "tabs_position") == Some(&Variant::Int(1)) {
        ((size.y - height).max(0.0), 0.0)
    } else {
        (0.0, height)
    }
}

/// The tabs of a `TabContainer` or a `TabBar` `width` wide. A title is `tab_<number>/title`, or the
/// page's name.
/// Tabs that do not fit share the width.
pub fn tabs(tree: &SceneTree, h: Handle<Node>, width: f32) -> Vec<Tab> {
    let letter = font_size(tree, h) * 0.75;
    let pages = pages(tree, h);
    let count = tab_count(tree, h);
    let most = width / count.max(1) as f32;
    let mut out: Vec<Tab> = Vec::with_capacity(count);
    for i in 0..count {
        let title = match tree.property(h, &format!("tab_{i}/title")) {
            Some(Variant::Str(s)) if !s.is_empty() => s.clone(),
            _ => pages
                .get(i)
                .and_then(|p| tree.node(*p))
                .map(|n| n.name().to_string())
                .unwrap_or_default(),
        };
        let natural = title.chars().count() as f32 * letter + TAB_PADDING * 2.0;
        out.push(Tab {
            title,
            left: 0.0,
            width: natural.min(LIMIT),
        });
    }
    let total: f32 = out.iter().map(|t| t.width).sum();
    if total > width {
        for t in &mut out {
            t.width = most;
        }
    }
    let spare = (width - total).max(0.0);
    let mut left = match tree.property(h, "tab_alignment") {
        Some(Variant::Int(1)) => spare / 2.0,
        Some(Variant::Int(2)) => spare,
        _ => 0.0,
    };
    for t in &mut out {
        t.left = left;
        left += t.width;
    }
    out
}

/// How many rows an `ItemList` or a `Tree` has (`item_count`).
pub fn row_count(tree: &SceneTree, h: Handle<Node>) -> usize {
    match tree.property(h, "item_count") {
        Some(Variant::Int(i)) => usize::try_from(*i).unwrap_or(0).min(MAX_ROWS),
        _ => 0,
    }
}

/// How the rows of a list are picked (`select_mode`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Picking {
    /// One row at a time.
    Single,
    /// Several, with `Ctrl` and `Shift`.
    Multi,
    /// Every click switches a row on or off.
    Toggle,
}

/// The way the rows of `h` are picked: an `ItemList` may take several.
pub fn picking(tree: &SceneTree, h: Handle<Node>) -> Picking {
    let list = tree.node(h).is_some_and(|n| n.kind() == "ItemList");
    match tree.property(h, "select_mode") {
        Some(Variant::Int(1)) if list => Picking::Multi,
        Some(Variant::Int(2)) if list => Picking::Toggle,
        _ => Picking::Single,
    }
}

/// Whether a row is picked: the one in `selected`, or in a list of several the ones marked
/// `item_<number>/selected`.
pub fn row_is_picked(tree: &SceneTree, h: Handle<Node>, row: usize) -> bool {
    if picking(tree, h) == Picking::Single {
        matches!(tree.property(h, "selected"), Some(Variant::Int(i)) if usize::try_from(*i) == Ok(row))
    } else {
        tree.property(h, &format!("item_{row}/selected")) == Some(&Variant::Bool(true))
    }
}

/// The height of a row of an `ItemList`.
pub fn row_height(tree: &SceneTree, h: Handle<Node>) -> f32 {
    font_size(tree, h) * 1.25 + 6.0
}

/// The text of a row of an `ItemList` (`item_<number>/text`).
pub fn row_text(tree: &SceneTree, h: Handle<Node>, row: usize) -> &str {
    match tree.property(h, &format!("item_{row}/text")) {
        Some(Variant::Str(s)) => s,
        _ => "",
    }
}

fn is_tree(tree: &SceneTree, h: Handle<Node>) -> bool {
    tree.node(h).is_some_and(|n| n.kind() == "Tree")
}

/// How deep a row of a `Tree` is (`item_<number>/level`): it is inside the nearest row above it
/// that is less deep.
pub fn row_level(tree: &SceneTree, h: Handle<Node>, row: usize) -> usize {
    match tree.property(h, &format!("item_{row}/level")) {
        Some(Variant::Int(i)) if is_tree(tree, h) => {
            usize::try_from(*i).unwrap_or(0).min(MAX_LEVEL)
        }
        _ => 0,
    }
}

/// Whether a row has others inside it.
pub fn row_folds(tree: &SceneTree, h: Handle<Node>, row: usize) -> bool {
    row.saturating_add(1) < row_count(tree, h)
        && row_level(tree, h, row.saturating_add(1)) > row_level(tree, h, row)
}

/// Whether what is inside a row is hidden (`item_<number>/collapsed`).
pub fn row_is_folded(tree: &SceneTree, h: Handle<Node>, row: usize) -> bool {
    row_folds(tree, h, row)
        && tree.property(h, &format!("item_{row}/collapsed")) == Some(&Variant::Bool(true))
}

/// The rows that are not inside a folded one, in order.
pub fn rows_shown(tree: &SceneTree, h: Handle<Node>) -> Vec<usize> {
    let count = row_count(tree, h);
    if !is_tree(tree, h) {
        return (0..count).collect();
    }
    let mut out = Vec::new();
    let mut folded = None;
    for row in 0..count {
        let level = row_level(tree, h, row);
        if folded.is_some_and(|f| level > f) {
            continue;
        }
        folded = row_is_folded(tree, h, row).then_some(level);
        out.push(row);
    }
    out
}

/// Where a row's text starts. In a `Tree` the [`INDENT`] before it holds the mark that folds it.
pub fn row_indent(tree: &SceneTree, h: Handle<Node>, row: usize) -> f32 {
    if is_tree(tree, h) {
        4.0 + (row_level(tree, h, row) + 1) as f32 * INDENT
    } else {
        crate::FIELD_PADDING
    }
}

/// The view of an `ItemList` or a `Tree` of `size` onto its rows.
pub fn list_scroll(tree: &SceneTree, h: Handle<Node>, size: Vec2) -> Scroll {
    let rows = if is_tree(tree, h) {
        rows_shown(tree, h).len()
    } else {
        row_count(tree, h)
    };
    let height = rows as f32 * row_height(tree, h);
    let long = height > size.y;
    let width = (size.x - if long { BAR } else { 0.0 }).max(0.0);
    let mut out = Scroll {
        view: Vec2::new(width, size.y),
        content: Vec2::new(width, height),
        offset: Vec2::ZERO,
        bars: (false, long),
    };
    let at = num(tree.property(h, "scroll_vertical")).unwrap_or(0.0);
    out.offset.y = at.clamp(0.0, out.most().y);
    out
}

/// The view of a `ScrollContainer`, an `ItemList`, a `Tree` or a `TextEdit`, once the scene is laid out.
/// `advances` measures the text of a `TextEdit` that breaks its lines.
pub fn scroll(
    tree: &SceneTree,
    layout: &Layout,
    h: Handle<Node>,
    advances: crate::Advances,
) -> Option<Scroll> {
    match tree.node(h)?.kind() {
        "ItemList" | "Tree" => Some(list_scroll(tree, h, layout.get(h)?.size)),
        "TextEdit" | "CodeEdit" => Some(crate::area_scroll(tree, h, layout.get(h)?.size, advances)),
        _ => layout.scrolls.get(&h).copied(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tree_hides_what_is_inside_a_folded_row() {
        let mut t = SceneTree::new("T", "Tree").unwrap();
        let r = t.root();
        let mut set = |k: &str, v: Variant| t.set_property(r, k, v).unwrap();
        set("item_count", Variant::Int(5));
        for (row, level) in [(1, 1), (2, 2), (3, 1)] {
            set(&format!("item_{row}/level"), Variant::Int(level));
        }
        set("item_1/collapsed", Variant::Bool(true));
        // Nothing inside: folding it means nothing.
        set("item_3/collapsed", Variant::Bool(true));
        assert_eq!(rows_shown(&t, r), [0, 1, 3, 4]);
        assert!(row_is_folded(&t, r, 1) && !row_folds(&t, r, 3));
        t.set_property(r, "item_0/collapsed", Variant::Bool(true))
            .unwrap();
        assert_eq!(rows_shown(&t, r), [0, 4]);
        assert_eq!(list_scroll(&t, r, Vec2::new(50.0, 50.0)).content.y, 52.0);
    }
    use crate::layout;

    fn at(x: f32, y: f32) -> Variant {
        Variant::Vec2(Vec2::new(x, y))
    }

    fn scroller(content: (f32, f32)) -> (SceneTree, Handle<Node>) {
        let mut t = SceneTree::new("View", "ScrollContainer").unwrap();
        let r = t.root();
        t.set_property(r, "size", at(100.0, 80.0)).unwrap();
        let c = t.add_child(r, "Content", "Control").unwrap();
        t.set_property(c, "custom_minimum_size", at(content.0, content.1))
            .unwrap();
        (t, c)
    }

    #[test]
    fn a_scroll_container_keeps_its_size_and_moves_its_child() {
        let (mut t, c) = scroller((50.0, 280.0));
        let r = t.root();
        t.set_property(r, "scroll_vertical", Variant::Int(60))
            .unwrap();
        let l = layout(&t);
        assert_eq!(l.get(r).unwrap().size, Vec2::new(100.0, 80.0));
        assert_eq!(l.get(c).unwrap().position, Vec2::new(0.0, -60.0));
        let s = scroll(&t, &l, r, &|_, _, _| Vec::new()).unwrap();
        assert_eq!((s.bars, s.view), ((false, true), Vec2::new(90.0, 80.0)));
        let (start, length) = s.thumb(true);
        assert!((s.offset_for(true, start) - 60.0).abs() < 1e-3 && length >= 20.0);
        // It never goes past the end.
        t.set_property(r, "scroll_vertical", Variant::Int(i64::MAX))
            .unwrap();
        assert_eq!(layout(&t).get(c).unwrap().position.y, -200.0);
    }

    #[test]
    fn a_bar_may_call_for_the_other_and_an_axis_may_be_off() {
        let (mut t, c) = scroller((95.0, 280.0));
        let r = t.root();
        let l = layout(&t);
        assert_eq!(
            scroll(&t, &l, r, &|_, _, _| Vec::new()).unwrap().bars,
            (true, true)
        );
        t.set_property(r, "horizontal_scroll_mode", Variant::Int(0))
            .unwrap();
        let l = layout(&t);
        assert_eq!(
            scroll(&t, &l, r, &|_, _, _| Vec::new()).unwrap().bars,
            (false, true)
        );
        // The container then is as wide as its child needs.
        assert_eq!(l.get(c).unwrap().size.x, 95.0);
        assert_eq!(crate::min_size(&t, r, 0), Vec2::new(105.0, 0.0));
    }

    #[test]
    fn only_the_current_page_shows() {
        let mut t = SceneTree::new("Tabs", "TabContainer").unwrap();
        let r = t.root();
        t.set_property(r, "size", at(200.0, 100.0)).unwrap();
        let a = t.add_child(r, "Sound", "Control").unwrap();
        let b = t.add_child(r, "Video", "Control").unwrap();
        // Saved scenes hide the pages that were not open.
        t.set_property(b, "visible", Variant::Bool(false)).unwrap();
        assert!(is_shown(&t, a) && !is_shown(&t, b));
        t.set_property(r, "current_tab", Variant::Int(1)).unwrap();
        assert!(!is_shown(&t, a) && is_shown(&t, b));
        let page = layout(&t).get(b).unwrap();
        assert_eq!(page.position, Vec2::new(0.0, 32.0));
        assert_eq!(page.size, Vec2::new(200.0, 68.0));
        let titles = tabs(&t, r, 200.0);
        assert_eq!((titles[1].title.as_str(), titles[1].left), ("Video", 84.0));
        // Too narrow: the tabs share what there is.
        assert_eq!(tabs(&t, r, 100.0)[1].left, 50.0);
    }

    #[test]
    fn a_hostile_list_stays_bounded() {
        let mut t = SceneTree::new("List", "ItemList").unwrap();
        let r = t.root();
        t.set_property(r, "item_count", Variant::Int(i64::MAX))
            .unwrap();
        t.set_property(r, "scroll_vertical", Variant::Float(f64::NAN))
            .unwrap();
        let s = list_scroll(&t, r, Vec2::new(100.0, 50.0));
        assert_eq!((row_count(&t, r), s.offset.y), (MAX_ROWS, 0.0));
    }
}
