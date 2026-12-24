// SPDX-License-Identifier: MIT
//! Orbe's own reader of SVG drawings, rasterised at the size the file states.
//!
//! Reads shapes and paths, groups, `use`, transforms, fills, strokes, opacity and linear and
//! radial gradients. Text, embedded pictures, clipping, masks, filters, patterns, dashes and
//! style sheets are left out.

use crate::svg_shape::{numbers, stroke, Cap, Join, Line, Matrix, Outline, Pen, Point, MAX_POINTS};
use crate::xml::{self, Element};
use crate::{Image, ImageError};

/// Largest file read.
const MAX_BYTES: usize = 4 * 1024 * 1024;
/// Largest width or height a drawing is rasterised at; larger ones are shrunk to it.
const MAX_SIDE: f32 = 4096.0;
/// Rows of samples per row of pixels.
const SAMPLES: u32 = 4;
/// Bound on the work of rasterising one drawing: edges and pixels visited.
const MAX_WORK: u64 = 600_000_000;
/// Most elements drawn, counting what `use` repeats.
const MAX_DRAWN: u32 = 30_000;

/// Whether `bytes` look like an SVG file rather than a binary picture.
pub(crate) fn looks_like(bytes: &[u8]) -> bool {
    bytes
        .strip_prefix(&[0xef, 0xbb, 0xbf])
        .unwrap_or(bytes)
        .iter()
        .find(|b| !b.is_ascii_whitespace())
        == Some(&b'<')
}

/// Draws an SVG file into an image of its own size: its `width` and `height`, or its `viewBox`.
pub fn decode_svg(bytes: &[u8]) -> Result<Image, ImageError> {
    if bytes.len() > MAX_BYTES {
        return Err(ImageError::TooLarge);
    }
    let text = std::str::from_utf8(bytes)
        .map_err(|_| ImageError::Unsupported("drawings in another encoding than UTF-8"))?;
    let root = xml::parse(text.trim_start_matches('\u{feff}'))?;
    if root.name != "svg" {
        return Err(ImageError::Corrupt("not an SVG drawing"));
    }
    let view = root.get("viewBox").map(numbers).and_then(|v| match v[..] {
        [x, y, w, h] if w > 0.0 && h > 0.0 => Some([x, y, w, h]),
        _ => None,
    });
    let stated = |name: &str| {
        root.get(name)
            .filter(|v| !v.trim().ends_with('%'))
            .and_then(length)
            .filter(|v| *v > 0.0)
    };
    let (width, height) = match (stated("width"), stated("height"), view) {
        (Some(w), Some(h), _) => (w, h),
        (Some(w), None, Some([.., vw, vh])) => (w, w * vh / vw),
        (None, Some(h), Some([.., vw, vh])) => (h * vw / vh, h),
        (None, None, Some([.., vw, vh])) => (vw, vh),
        _ => (300.0, 150.0),
    };
    let shrink = (MAX_SIDE / width.max(height)).min(1.0);
    let pixels = |v: f32| (v * shrink).round().clamp(1.0, MAX_SIDE) as u32;
    let (w, h) = (pixels(width), pixels(height));
    // The view box is fitted into the size, centred, without stretching.
    let fit = match view {
        Some([x, y, vw, vh]) => {
            let (sx, sy) = (w as f32 / vw, h as f32 / vh);
            let s = sx.min(sy);
            let (sx, sy) = match root.get("preserveAspectRatio") {
                Some(v) if v.trim() == "none" => (sx, sy),
                _ => (s, s),
            };
            Matrix([
                sx,
                0.0,
                0.0,
                sy,
                (w as f32 - vw * sx) / 2.0 - x * sx,
                (h as f32 - vh * sy) / 2.0 - y * sy,
            ])
        }
        None => Matrix([shrink, 0.0, 0.0, shrink, 0.0, 0.0]),
    };
    let mut ids = Vec::new();
    index(&root, &mut ids);
    let mut painter = Painter {
        image: Image {
            width: w,
            height: h,
            rgba: vec![0; w as usize * h as usize * 4],
        },
        ids,
        points: MAX_POINTS,
        work: MAX_WORK,
        drawn: MAX_DRAWN,
        view: view.map_or([width, height], |[.., vw, vh]| [vw, vh]),
    };
    painter.element(&root, fit, &Style::default(), 0)?;
    Ok(painter.image)
}

fn index<'a>(element: &'a Element, ids: &mut Vec<(&'a str, &'a Element)>) {
    if let Some(id) = element.get("id") {
        ids.push((id, element));
    }
    for child in &element.children {
        index(child, ids);
    }
}

/// A length in pixels; units as CSS counts them at 96 to the inch.
fn length(text: &str) -> Option<f32> {
    let text = text.trim();
    let split = text
        .find(|c: char| c.is_ascii_alphabetic() && c != 'e' && c != 'E' || c == '%')
        .unwrap_or(text.len());
    let (number, unit) = text.split_at_checked(split)?;
    let factor = match unit.trim() {
        "" | "px" => 1.0,
        "pt" => 96.0 / 72.0,
        "pc" => 16.0,
        "in" => 96.0,
        "cm" => 96.0 / 2.54,
        "mm" => 96.0 / 25.4,
        _ => return None,
    };
    let value: f32 = number.trim().parse().ok()?;
    value.is_finite().then_some(value * factor)
}

/// How the inside or the outline of a shape is painted.
#[derive(Clone)]
enum Paint {
    None,
    Color([f32; 4]),
    /// A gradient by id, with the colour to use if there is none by that name.
    Named(String, [f32; 4]),
}

#[derive(Clone)]
struct Style {
    fill: Paint,
    stroke: Paint,
    color: [f32; 4],
    fill_opacity: f32,
    stroke_opacity: f32,
    /// Group opacity, multiplied down the tree.
    opacity: f32,
    even_odd: bool,
    width: f32,
    cap: Cap,
    join: Join,
    miter_limit: f32,
    hidden: bool,
}

impl Default for Style {
    fn default() -> Style {
        Style {
            fill: Paint::Color([0.0, 0.0, 0.0, 1.0]),
            stroke: Paint::None,
            color: [0.0, 0.0, 0.0, 1.0],
            fill_opacity: 1.0,
            stroke_opacity: 1.0,
            opacity: 1.0,
            even_odd: false,
            width: 1.0,
            cap: Cap::Butt,
            join: Join::Miter,
            miter_limit: 4.0,
            hidden: false,
        }
    }
}

/// The presentation attributes of `element`, with its `style` attribute winning over them.
fn properties(element: &Element) -> impl Iterator<Item = (&str, &str)> {
    let style = element
        .get("style")
        .unwrap_or_default()
        .split(';')
        .filter_map(|d| d.split_once(':'));
    element
        .attributes
        .iter()
        .map(|(k, v)| (k.as_str(), v.as_str()))
        .chain(style)
        .map(|(k, v)| (k.trim(), v.trim().trim_end_matches("!important").trim()))
}

fn share(value: &str) -> Option<f32> {
    let (number, scale) = match value.strip_suffix('%') {
        Some(n) => (n, 0.01),
        None => (value, 1.0),
    };
    let v: f32 = number.trim().parse().ok()?;
    v.is_finite().then_some((v * scale).clamp(0.0, 1.0))
}

impl Style {
    fn with(&self, element: &Element) -> Style {
        let mut s = self.clone();
        let mut opacity = 1.0;
        for (key, value) in properties(element) {
            match key {
                "fill" => s.fill = paint(value, s.color).unwrap_or(s.fill),
                "stroke" => s.stroke = paint(value, s.color).unwrap_or(s.stroke),
                "color" => s.color = color(value).unwrap_or(s.color),
                "opacity" => opacity = share(value).unwrap_or(1.0),
                "fill-opacity" => s.fill_opacity = share(value).unwrap_or(s.fill_opacity),
                "stroke-opacity" => s.stroke_opacity = share(value).unwrap_or(s.stroke_opacity),
                "fill-rule" => s.even_odd = value == "evenodd",
                "stroke-width" => s.width = length(value).unwrap_or(s.width).max(0.0),
                "stroke-miterlimit" => s.miter_limit = value.parse().unwrap_or(s.miter_limit),
                "stroke-linecap" => {
                    s.cap = match value {
                        "round" => Cap::Round,
                        "square" => Cap::Square,
                        _ => Cap::Butt,
                    }
                }
                "stroke-linejoin" => {
                    s.join = match value {
                        "round" => Join::Round,
                        "bevel" => Join::Bevel,
                        _ => Join::Miter,
                    }
                }
                "display" if value == "none" => s.opacity = 0.0,
                "visibility" => s.hidden = value == "hidden" || value == "collapse",
                _ => {}
            }
        }
        s.opacity *= opacity;
        s
    }
}

fn paint(value: &str, current: [f32; 4]) -> Option<Paint> {
    if value == "none" {
        return Some(Paint::None);
    }
    if value == "currentColor" {
        return Some(Paint::Color(current));
    }
    if let Some(rest) = value.strip_prefix("url(") {
        let (target, fallback) = rest.split_once(')')?;
        let id = target.trim().trim_matches(['"', '\'']).strip_prefix('#')?;
        let fallback = color(fallback.trim()).unwrap_or([0.0; 4]);
        return Some(Paint::Named(id.to_string(), fallback));
    }
    color(value).map(Paint::Color)
}

const NAMES: &[(&str, u32)] = &[
    ("aqua", 0x00ffff),
    ("black", 0x000000),
    ("blue", 0x0000ff),
    ("brown", 0xa52a2a),
    ("coral", 0xff7f50),
    ("crimson", 0xdc143c),
    ("cyan", 0x00ffff),
    ("darkblue", 0x00008b),
    ("darkgray", 0xa9a9a9),
    ("darkgreen", 0x006400),
    ("darkgrey", 0xa9a9a9),
    ("darkorange", 0xff8c00),
    ("darkred", 0x8b0000),
    ("fuchsia", 0xff00ff),
    ("gold", 0xffd700),
    ("gray", 0x808080),
    ("green", 0x008000),
    ("grey", 0x808080),
    ("indigo", 0x4b0082),
    ("ivory", 0xfffff0),
    ("khaki", 0xf0e68c),
    ("lightblue", 0xadd8e6),
    ("lightgray", 0xd3d3d3),
    ("lightgreen", 0x90ee90),
    ("lightgrey", 0xd3d3d3),
    ("lime", 0x00ff00),
    ("magenta", 0xff00ff),
    ("maroon", 0x800000),
    ("navy", 0x000080),
    ("olive", 0x808000),
    ("orange", 0xffa500),
    ("orchid", 0xda70d6),
    ("pink", 0xffc0cb),
    ("purple", 0x800080),
    ("red", 0xff0000),
    ("salmon", 0xfa8072),
    ("silver", 0xc0c0c0),
    ("skyblue", 0x87ceeb),
    ("tan", 0xd2b48c),
    ("teal", 0x008080),
    ("tomato", 0xff6347),
    ("turquoise", 0x40e0d0),
    ("violet", 0xee82ee),
    ("white", 0xffffff),
    ("yellow", 0xffff00),
];

fn rgb(value: u32) -> [f32; 4] {
    let channel = |shift: u32| (value >> shift & 0xff) as f32 / 255.0;
    [channel(16), channel(8), channel(0), 1.0]
}

/// A colour as sRGB with alpha, all `0..=1`.
fn color(value: &str) -> Option<[f32; 4]> {
    if let Some(hex) = value.strip_prefix('#') {
        let digits: Vec<u8> = hex
            .chars()
            .map(|c| c.to_digit(16).map(|d| d as u8))
            .collect::<Option<_>>()?;
        let byte = |v: u8| f32::from(v) / 255.0;
        return match digits[..] {
            [r, g, b] => Some([byte(r * 17), byte(g * 17), byte(b * 17), 1.0]),
            [r, g, b, a] => Some([byte(r * 17), byte(g * 17), byte(b * 17), byte(a * 17)]),
            [a, b, c, d, e, f] => Some([byte(a * 16 + b), byte(c * 16 + d), byte(e * 16 + f), 1.0]),
            [a, b, c, d, e, f, g, h] => Some([
                byte(a * 16 + b),
                byte(c * 16 + d),
                byte(e * 16 + f),
                byte(g * 16 + h),
            ]),
            _ => None,
        };
    }
    if let Some(args) = value
        .strip_prefix("rgba(")
        .or_else(|| value.strip_prefix("rgb("))
    {
        let mut parts = args
            .strip_suffix(')')?
            .split([',', ' ', '/'])
            .filter(|p| !p.is_empty());
        let mut channel = || {
            let p = parts.next()?;
            match p.strip_suffix('%') {
                Some(_) => share(p),
                None => Some((p.parse::<f32>().ok()? / 255.0).clamp(0.0, 1.0)),
            }
        };
        let (r, g, b) = (channel()?, channel()?, channel()?);
        return Some([r, g, b, parts.next().and_then(share).unwrap_or(1.0)]);
    }
    if value == "transparent" {
        return Some([0.0; 4]);
    }
    let lower = value.to_ascii_lowercase();
    NAMES
        .iter()
        .find(|(name, _)| *name == lower)
        .map(|(_, v)| rgb(*v))
}

/// What a shape is filled with once gradients are looked up.
enum Brush {
    Solid([f32; 4]),
    Gradient {
        /// From pixels into the units the gradient is written in.
        back: Matrix,
        /// `[x1, y1, x2, y2]`, or `[cx, cy, r, _]` when radial.
        at: [f32; 4],
        radial: bool,
        spread: Spread,
        stops: Vec<(f32, [f32; 4])>,
    },
}

#[derive(Clone, Copy)]
enum Spread {
    Pad,
    Reflect,
    Repeat,
}

impl Brush {
    fn color(&self, pixel: Point) -> [f32; 4] {
        match self {
            Brush::Solid(c) => *c,
            Brush::Gradient {
                back,
                at,
                radial,
                spread,
                stops,
            } => {
                let [x, y] = back.apply(pixel);
                let t = if *radial {
                    (x - at[0]).hypot(y - at[1]) / at[2].max(1e-6)
                } else {
                    let (dx, dy) = (at[2] - at[0], at[3] - at[1]);
                    ((x - at[0]) * dx + (y - at[1]) * dy) / (dx * dx + dy * dy).max(1e-12)
                };
                let t = match spread {
                    Spread::Pad => t.clamp(0.0, 1.0),
                    Spread::Repeat => t.rem_euclid(1.0),
                    Spread::Reflect => 1.0 - (t.rem_euclid(2.0) - 1.0).abs(),
                };
                let mut before = stops.first().copied().unwrap_or((0.0, [0.0; 4]));
                for &(offset, color) in stops {
                    if t <= offset {
                        let span = offset - before.0;
                        let k = if span > 0.0 {
                            ((t - before.0) / span).clamp(0.0, 1.0)
                        } else {
                            1.0
                        };
                        let mut out = before.1;
                        for (o, c) in out.iter_mut().zip(color) {
                            *o += (c - *o) * k;
                        }
                        return out;
                    }
                    before = (offset, color);
                }
                before.1
            }
        }
    }
}

struct Painter<'a> {
    image: Image,
    ids: Vec<(&'a str, &'a Element)>,
    points: usize,
    work: u64,
    drawn: u32,
    /// The size percentages are of.
    view: [f32; 2],
}

impl<'a> Painter<'a> {
    fn find(&self, id: &str) -> Option<&'a Element> {
        self.ids.iter().find(|(k, _)| *k == id).map(|(_, e)| *e)
    }

    fn element(
        &mut self,
        element: &'a Element,
        above: Matrix,
        inherited: &Style,
        depth: u32,
    ) -> Result<(), ImageError> {
        self.drawn = self.drawn.checked_sub(1).ok_or(ImageError::TooLarge)?;
        if depth > 32 {
            return Err(ImageError::TooLarge);
        }
        let style = inherited.with(element);
        if style.opacity <= 0.0 {
            return Ok(());
        }
        let mut place = element
            .get("transform")
            .map_or(above, |t| above.times(Matrix::parse(t)));
        let number = |name: &str| element.get(name).and_then(length).unwrap_or(0.0);
        let mut outline = Outline::new(place.scale(), self.points);
        match element.name.as_str() {
            "svg" | "g" | "a" | "symbol" => {
                for child in &element.children {
                    self.element(child, place, &style, depth + 1)?;
                }
                return Ok(());
            }
            "switch" => {
                if let Some(first) = element.children.first() {
                    self.element(first, place, &style, depth + 1)?;
                }
                return Ok(());
            }
            "use" => {
                let target = element
                    .get("href")
                    .and_then(|h| h.strip_prefix('#'))
                    .and_then(|id| self.find(id));
                if let Some(target) = target {
                    place = place.times(Matrix([1.0, 0.0, 0.0, 1.0, number("x"), number("y")]));
                    self.element(target, place, &style, depth + 1)?;
                }
                return Ok(());
            }
            "rect" => {
                let (x, y) = (number("x"), number("y"));
                let (w, h) = (number("width"), number("height"));
                if w <= 0.0 || h <= 0.0 {
                    return Ok(());
                }
                let (rx, ry) = (element.get("rx"), element.get("ry"));
                let rx_value = rx.or(ry).and_then(length).unwrap_or(0.0);
                let ry_value = ry.or(rx).and_then(length).unwrap_or(0.0);
                let r = [rx_value.clamp(0.0, w / 2.0), ry_value.clamp(0.0, h / 2.0)];
                if r[0] > 0.0 && r[1] > 0.0 {
                    let quarter = std::f32::consts::FRAC_PI_2;
                    outline.move_to([x + r[0], y]);
                    outline.line_to([x + w - r[0], y]);
                    outline.turn([x + w - r[0], y + r[1]], r, 0.0, -quarter, quarter);
                    outline.line_to([x + w, y + h - r[1]]);
                    outline.turn([x + w - r[0], y + h - r[1]], r, 0.0, 0.0, quarter);
                    outline.line_to([x + r[0], y + h]);
                    outline.turn([x + r[0], y + h - r[1]], r, 0.0, quarter, quarter);
                    outline.line_to([x, y + r[1]]);
                    outline.turn([x + r[0], y + r[1]], r, 0.0, 2.0 * quarter, quarter);
                } else {
                    outline.move_to([x, y]);
                    outline.line_to([x + w, y]);
                    outline.line_to([x + w, y + h]);
                    outline.line_to([x, y + h]);
                }
                outline.end(true);
            }
            "circle" | "ellipse" => {
                let centre = [number("cx"), number("cy")];
                let radii = if element.name == "circle" {
                    [number("r"); 2]
                } else {
                    [number("rx"), number("ry")]
                };
                if radii[0] <= 0.0 || radii[1] <= 0.0 {
                    return Ok(());
                }
                outline.move_to([centre[0] + radii[0], centre[1]]);
                outline.turn(centre, radii, 0.0, 0.0, std::f32::consts::TAU);
                outline.end(true);
            }
            "line" => {
                outline.move_to([number("x1"), number("y1")]);
                outline.line_to([number("x2"), number("y2")]);
                outline.end(false);
            }
            "polyline" | "polygon" => {
                let mut pairs =
                    crate::svg_shape::Scanner(element.get("points").unwrap_or_default());
                let mut first = true;
                while let (Some(x), Some(y)) = (pairs.number(), pairs.number()) {
                    if outline.points_left() == 0 {
                        break;
                    }
                    if first {
                        outline.move_to([x, y]);
                        first = false;
                    } else {
                        outline.line_to([x, y]);
                    }
                }
                outline.end(element.name == "polygon");
            }
            "path" => outline.path(element.get("d").unwrap_or_default()),
            _ => return Ok(()),
        }
        self.points = outline.points_left();
        if self.points == 0 {
            return Err(ImageError::TooLarge);
        }
        if style.hidden {
            return Ok(());
        }
        let lines = outline.lines;
        if let Some(brush) = self.brush(&style.fill, place, &lines) {
            let pieces: Vec<&[Point]> = lines.iter().map(|l| l.points.as_slice()).collect();
            let alpha = style.opacity * style.fill_opacity;
            self.fill(&pieces, place, &brush, alpha, style.even_odd)?;
        }
        if style.width > 0.0 {
            if let Some(brush) = self.brush(&style.stroke, place, &lines) {
                let pen = Pen {
                    width: style.width,
                    cap: style.cap,
                    join: style.join,
                    miter_limit: style.miter_limit,
                };
                let area = stroke(&lines, &pen, place.scale());
                let pieces: Vec<&[Point]> = area.iter().map(Vec::as_slice).collect();
                let alpha = style.opacity * style.stroke_opacity;
                self.fill(&pieces, place, &brush, alpha, false)?;
            }
        }
        Ok(())
    }

    fn brush(&self, paint: &Paint, place: Matrix, lines: &[Line]) -> Option<Brush> {
        let (id, fallback) = match paint {
            Paint::None => return None,
            Paint::Color(c) => return Some(Brush::Solid(*c)),
            Paint::Named(id, fallback) => (id, *fallback),
        };
        Some(
            self.gradient(id, place, lines)
                .unwrap_or(Brush::Solid(fallback)),
        )
    }

    fn gradient(&self, id: &str, place: Matrix, lines: &[Line]) -> Option<Brush> {
        // A gradient may borrow what it does not say from the one it points to.
        let mut chain = vec![self.find(id)?];
        while chain.len() < 8 {
            let next = chain
                .last()
                .and_then(|e| e.get("href"))
                .and_then(|h| h.strip_prefix('#'))
                .and_then(|id| self.find(id));
            match next {
                Some(next) => chain.push(next),
                None => break,
            }
        }
        let radial = match chain.first()?.name.as_str() {
            "linearGradient" => false,
            "radialGradient" => true,
            _ => return None,
        };
        let get = |name: &str| chain.iter().find_map(|e| e.get(name));
        let stops_of = chain
            .iter()
            .find(|e| e.children.iter().any(|c| c.name == "stop"))?;
        let mut last = 0.0f32;
        let stops: Vec<(f32, [f32; 4])> = stops_of
            .children
            .iter()
            .filter(|c| c.name == "stop")
            .take(64)
            .map(|stop| {
                let mut paint = [0.0, 0.0, 0.0, 1.0];
                let mut alpha = 1.0;
                for (key, value) in properties(stop) {
                    match key {
                        "offset" => last = share(value).unwrap_or(last).max(last),
                        "stop-color" => paint = color(value).unwrap_or(paint),
                        "stop-opacity" => alpha = share(value).unwrap_or(1.0),
                        _ => {}
                    }
                }
                paint[3] *= alpha;
                (last, paint)
            })
            .collect();
        let user = get("gradientUnits") == Some("userSpaceOnUse");
        let whole = if user { self.view } else { [1.0, 1.0] };
        let at = |name: &str, default: f32, of: f32| {
            let value = get(name).unwrap_or_default().trim();
            match value.strip_suffix('%') {
                Some(n) => n.parse::<f32>().ok().map(|n| n / 100.0 * of),
                None => length(value),
            }
            .unwrap_or(default * of)
        };
        let [w, h] = whole;
        let at = if radial {
            [
                at("cx", 0.5, w),
                at("cy", 0.5, h),
                at("r", 0.5, w.hypot(h) / std::f32::consts::SQRT_2),
                0.0,
            ]
        } else {
            [
                at("x1", 0.0, w),
                at("y1", 0.0, h),
                at("x2", 1.0, w),
                at("y2", 0.0, h),
            ]
        };
        let mut to_pixels = place;
        if !user {
            // The unit square is the box around the shape.
            let mut low = [f32::MAX; 2];
            let mut high = [f32::MIN; 2];
            for p in lines.iter().flat_map(|l| &l.points) {
                low = [low[0].min(p[0]), low[1].min(p[1])];
                high = [high[0].max(p[0]), high[1].max(p[1])];
            }
            let size = [high[0] - low[0], high[1] - low[1]];
            to_pixels = to_pixels.times(Matrix([size[0], 0.0, 0.0, size[1], low[0], low[1]]));
        }
        if let Some(t) = get("gradientTransform") {
            to_pixels = to_pixels.times(Matrix::parse(t));
        }
        Some(Brush::Gradient {
            back: to_pixels.inverse()?,
            at,
            radial,
            spread: match get("spreadMethod") {
                Some("reflect") => Spread::Reflect,
                Some("repeat") => Spread::Repeat,
                _ => Spread::Pad,
            },
            stops,
        })
    }

    /// Paints the area inside `pieces`, each taken as closed, over what is there.
    fn fill(
        &mut self,
        pieces: &[&[Point]],
        place: Matrix,
        brush: &Brush,
        alpha: f32,
        even_odd: bool,
    ) -> Result<(), ImageError> {
        let (width, height) = (self.image.width, self.image.height);
        // Edges from the top down, with the way they went.
        let mut edges: Vec<(Point, Point, i32)> = Vec::new();
        for piece in pieces {
            let mut from = piece.last().map(|p| place.apply(*p));
            for p in *piece {
                let to = place.apply(*p);
                if let Some(a) = from {
                    if a.iter().chain(&to).all(|v| v.is_finite()) && a[1] != to[1] {
                        edges.push(if a[1] < to[1] {
                            (a, to, 1)
                        } else {
                            (to, a, -1)
                        });
                    }
                }
                from = Some(to);
            }
        }
        edges.sort_by(|a, b| a.0[1].total_cmp(&b.0[1]));
        let top = edges.first().map_or(0.0, |e| e.0[1]);
        let bottom = edges.iter().fold(0.0f32, |m, e| m.max(e.1[1]));
        let first = top.floor().clamp(0.0, height as f32) as u32;
        let last = bottom.ceil().clamp(0.0, height as f32) as u32;
        let mut cover = vec![0.0f32; width as usize];
        let mut active: Vec<usize> = Vec::new();
        let mut next = 0;
        let mut crossings: Vec<(f32, i32)> = Vec::new();
        for row in first..last {
            cover.fill(0.0);
            while edges.get(next).is_some_and(|e| e.0[1] < row as f32 + 1.0) {
                active.push(next);
                next += 1;
            }
            active.retain(|i| edges.get(*i).is_some_and(|e| e.1[1] > row as f32));
            let cost = active.len() as u64 * u64::from(SAMPLES) + u64::from(width);
            self.work = self.work.checked_sub(cost).ok_or(ImageError::TooLarge)?;
            for sample in 0..SAMPLES {
                let y = row as f32 + (sample as f32 + 0.5) / SAMPLES as f32;
                crossings.clear();
                for (a, b, way) in active.iter().filter_map(|i| edges.get(*i)) {
                    if a[1] <= y && y < b[1] {
                        let x = a[0] + (b[0] - a[0]) * (y - a[1]) / (b[1] - a[1]);
                        crossings.push((x, *way));
                    }
                }
                crossings.sort_by(|a, b| a.0.total_cmp(&b.0));
                let mut winding = 0;
                let mut from = 0.0;
                for &(x, way) in &crossings {
                    let inside = |w: i32| if even_odd { w & 1 != 0 } else { w != 0 };
                    let was = inside(winding);
                    winding += way;
                    match (was, inside(winding)) {
                        (false, true) => from = x,
                        (true, false) => span(&mut cover, from, x, 1.0 / SAMPLES as f32),
                        _ => {}
                    }
                }
            }
            let at = row as usize * width as usize * 4;
            let Some(pixels) = self.image.rgba.get_mut(at..at + width as usize * 4) else {
                break;
            };
            for (x, (pixel, cover)) in pixels
                .as_chunks_mut::<4>()
                .0
                .iter_mut()
                .zip(&cover)
                .enumerate()
            {
                if *cover > 0.0 {
                    let color = brush.color([x as f32 + 0.5, row as f32 + 0.5]);
                    over(pixel, color, cover.min(1.0) * alpha);
                }
            }
        }
        Ok(())
    }
}

/// Adds the coverage of the stretch from `from` to `to` of one row of samples.
fn span(cover: &mut [f32], from: f32, to: f32, weight: f32) {
    let width = cover.len() as f32;
    let (from, to) = (from.clamp(0.0, width), to.clamp(0.0, width));
    if to <= from {
        return;
    }
    let first = from.floor() as usize;
    for (i, c) in cover.iter_mut().enumerate().skip(first) {
        let left = i as f32;
        if left >= to {
            break;
        }
        *c += (to.min(left + 1.0) - from.max(left)).max(0.0) * weight;
    }
}

/// Straight-alpha "source over" on one RGBA pixel.
fn over(pixel: &mut [u8], color: [f32; 4], cover: f32) {
    let [r, g, b, a] = color;
    let a = (a * cover).clamp(0.0, 1.0);
    let [pr, pg, pb, pa] = pixel else {
        return;
    };
    let below = f32::from(*pa) / 255.0 * (1.0 - a);
    let total = a + below;
    if total <= 0.0 {
        return;
    }
    for (under, new) in [(pr, r), (pg, g), (pb, b)] {
        let mixed = (new * a + f32::from(*under) / 255.0 * below) / total;
        *under = (mixed * 255.0).round().clamp(0.0, 255.0) as u8;
    }
    *pa = (total * 255.0).round().clamp(0.0, 255.0) as u8;
}

#[cfg(test)]
#[path = "svg_tests.rs"]
mod tests;
