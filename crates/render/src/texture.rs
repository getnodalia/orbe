// SPDX-License-Identifier: MIT
//! Textures: images a sprite is painted with.

use crate::coat::Coat;
use crate::font::Font;
use crate::raster::{RenderError, MAX_DIMENSION, MAX_PIXELS};
use orbe_math::Vec2;
use orbe_scene::Letters;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, OnceLock};

/// How a texture is sampled between texels.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Filter {
    /// The nearest texel; crisp pixels.
    #[default]
    Nearest,
    /// A blend of the four nearest texels.
    Linear,
    /// The nearest texel of a picture that repeats.
    TiledNearest,
    /// A blend of the four nearest texels of a picture that repeats.
    TiledLinear,
}

impl Filter {
    /// Whether it blends texels.
    pub fn is_smooth(self) -> bool {
        matches!(self, Filter::Linear | Filter::TiledLinear)
    }

    /// Whether the picture repeats past its edges.
    pub fn is_tiled(self) -> bool {
        matches!(self, Filter::TiledNearest | Filter::TiledLinear)
    }

    /// The same one on a picture that repeats.
    pub fn tiled(self) -> Filter {
        if self.is_smooth() {
            Filter::TiledLinear
        } else {
            Filter::TiledNearest
        }
    }
}

/// An RGBA image in linear colour with straight (not premultiplied) alpha, rows from the top.
#[derive(Clone, Debug, PartialEq)]
pub struct Texture {
    width: u32,
    height: u32,
    texels: Vec<[f32; 4]>,
}

pub(crate) fn srgb_to_linear(byte: u8) -> f32 {
    let c = f32::from(byte) / 255.0;
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

impl Texture {
    /// Decodes 8-bit sRGB RGBA bytes (`width * height * 4`, straight alpha), the format image
    /// files hold. The size must be within the limits of [`crate::render`].
    pub fn from_rgba8(width: u32, height: u32, bytes: &[u8]) -> Result<Texture, RenderError> {
        Texture::from_bytes(width, height, bytes, srgb_to_linear)
    }

    /// Texels that hold numbers and not colour, from bytes already decoded.
    ///
    /// # Errors
    /// The same as [`Texture::from_rgba8`].
    pub fn from_data8(width: u32, height: u32, bytes: &[u8]) -> Result<Texture, RenderError> {
        Texture::from_bytes(width, height, bytes, |b| f32::from(b) / 255.0)
    }

    /// A colour picture read back as the numbers its bytes held.
    ///
    /// # Errors
    /// The same as [`Texture::from_rgba8`].
    pub fn as_data(&self) -> Result<Texture, RenderError> {
        let byte = |c: f32| {
            let v = if c <= 0.003_130_8 {
                c * 12.92
            } else {
                1.055 * c.powf(1.0 / 2.4) - 0.055
            };
            (v * 255.0).round().clamp(0.0, 255.0) as u8
        };
        let bytes: Vec<u8> = self
            .texels
            .iter()
            .flat_map(|[r, g, b, a]| {
                let a = (a * 255.0).round().clamp(0.0, 255.0) as u8;
                [byte(*r), byte(*g), byte(*b), a]
            })
            .collect();
        Texture::from_data8(self.width, self.height, &bytes)
    }

    /// Reads a picture that holds numbers and not colour, such as a normal map: each byte
    /// becomes `byte / 255` as it is.
    ///
    /// # Errors
    /// The same as [`Texture::from_image`].
    pub fn from_image_data(bytes: &[u8]) -> Result<Texture, RenderError> {
        Texture::decoded(bytes, |b| f32::from(b) / 255.0)
    }

    fn from_bytes(
        width: u32,
        height: u32,
        bytes: &[u8],
        value: fn(u8) -> f32,
    ) -> Result<Texture, RenderError> {
        if width == 0 || height == 0 {
            return Err(RenderError::EmptyImage);
        }
        if width > MAX_DIMENSION
            || height > MAX_DIMENSION
            || u64::from(width) * u64::from(height) > MAX_PIXELS
        {
            return Err(RenderError::TooLarge);
        }
        if bytes.len() as u64 != u64::from(width) * u64::from(height) * 4 {
            return Err(RenderError::WrongLength);
        }
        let texels = bytes
            .as_chunks::<4>()
            .0
            .iter()
            .map(|[r, g, b, a]| [value(*r), value(*g), value(*b), f32::from(*a) / 255.0])
            .collect();
        Ok(Texture {
            width,
            height,
            texels,
        })
    }

    /// A white texture whose alpha is `alpha` (`width * height` bytes), for text and masks.
    pub fn from_alpha(width: u32, height: u32, alpha: &[u8]) -> Result<Texture, RenderError> {
        if width == 0 || height == 0 {
            return Err(RenderError::EmptyImage);
        }
        if width > MAX_DIMENSION
            || height > MAX_DIMENSION
            || u64::from(width) * u64::from(height) > MAX_PIXELS
        {
            return Err(RenderError::TooLarge);
        }
        if alpha.len() as u64 != u64::from(width) * u64::from(height) {
            return Err(RenderError::WrongLength);
        }
        Ok(Texture {
            width,
            height,
            texels: alpha
                .iter()
                .map(|a| [1.0, 1.0, 1.0, f32::from(*a) / 255.0])
                .collect(),
        })
    }

    /// Decodes a PNG, JPEG or SVG file into a texture.
    pub fn from_image(bytes: &[u8]) -> Result<Texture, RenderError> {
        Texture::decoded(bytes, srgb_to_linear)
    }

    fn decoded(bytes: &[u8], value: fn(u8) -> f32) -> Result<Texture, RenderError> {
        use orbe_image::ImageError;
        let img = orbe_image::decode(bytes).map_err(|e| match e {
            ImageError::TooLarge => RenderError::TooLarge,
            ImageError::Truncated => RenderError::Undecodable("the image file is cut short"),
            ImageError::Corrupt(why) | ImageError::Unsupported(why) => {
                RenderError::Undecodable(why)
            }
        })?;
        Texture::from_bytes(img.width, img.height, &img.rgba, value)
    }

    /// Width in texels.
    pub fn width(&self) -> u32 {
        self.width
    }

    /// Height in texels.
    pub fn height(&self) -> u32 {
        self.height
    }

    /// The texels in row-major order, rows from the top: linear colour, straight alpha.
    pub fn texels(&self) -> &[[f32; 4]] {
        &self.texels
    }

    /// The picture at half its size, or `None` when it is a single dot. What is see-through does
    /// not stain the colour of what is beside it.
    pub fn halved(&self) -> Option<Texture> {
        if self.width <= 1 && self.height <= 1 {
            return None;
        }
        let (width, height) = ((self.width / 2).max(1), (self.height / 2).max(1));
        // The dots each new one is over, with how much of each.
        let over = |from: u32, to: u32| -> Vec<Vec<(usize, f32)>> {
            let wide = from as f32 / to as f32;
            (0..to)
                .map(|i| {
                    let (start, end) = (i as f32 * wide, (i + 1) as f32 * wide);
                    (start.floor() as u32..(end.ceil() as u32).min(from))
                        .map(|k| {
                            let part = end.min(k as f32 + 1.0) - start.max(k as f32);
                            (k as usize, part.max(0.0) / wide)
                        })
                        .collect()
                })
                .collect()
        };
        let (across, down) = (over(self.width, width), over(self.height, height));
        let mut texels = Vec::with_capacity(width as usize * height as usize);
        for rows in &down {
            for columns in &across {
                let (mut seen, mut plain) = ([0.0f32; 4], [0.0f32; 3]);
                for (y, tall) in rows {
                    let row = y * self.width as usize;
                    for (x, wide) in columns {
                        let [r, g, b, a] = self.texels.get(row + x).copied().unwrap_or_default();
                        let part = tall * wide;
                        for (sum, c) in plain.iter_mut().zip([r, g, b]) {
                            *sum += c * part;
                        }
                        for (sum, c) in seen.iter_mut().zip([r * a, g * a, b * a, a]) {
                            *sum += c * part;
                        }
                    }
                }
                let [r, g, b, a] = seen;
                let [r, g, b] = if a > 1e-6 {
                    [r / a, g / a, b / a]
                } else {
                    plain
                };
                texels.push([r, g, b, a]);
            }
        }
        Some(Texture {
            width,
            height,
            texels,
        })
    }

    fn texel(&self, x: i64, y: i64) -> [f32; 4] {
        let x = x.clamp(0, i64::from(self.width) - 1) as usize;
        let y = y.clamp(0, i64::from(self.height) - 1) as usize;
        self.texels
            .get(y * self.width as usize + x)
            .copied()
            .unwrap_or([0.0; 4])
    }

    /// The linear straight-alpha colour at `(u, v)` in `0..=1` across the texture, with the edges
    /// clamped. Non-finite coordinates sample the top-left texel.
    pub fn sample(&self, u: f32, v: f32, filter: Filter) -> [f32; 4] {
        let (u, v) = if u.is_finite() && v.is_finite() {
            let held = |t: f32| {
                if filter.is_tiled() {
                    t - t.floor()
                } else {
                    t.clamp(0.0, 1.0)
                }
            };
            (held(u), held(v))
        } else {
            (0.0, 0.0)
        };
        let fx = u * self.width as f32;
        let fy = v * self.height as f32;
        let (wide, high) = (i64::from(self.width.max(1)), i64::from(self.height.max(1)));
        let texel = |x: i64, y: i64| {
            if filter.is_tiled() {
                self.texel(x.rem_euclid(wide), y.rem_euclid(high))
            } else {
                self.texel(x, y)
            }
        };
        match filter.is_smooth() {
            false => texel(fx.floor() as i64, fy.floor() as i64),
            true => {
                let (gx, gy) = (fx - 0.5, fy - 0.5);
                let (x0, y0) = (gx.floor(), gy.floor());
                let (tx, ty) = (gx - x0, gy - y0);
                let (x0, y0) = (x0 as i64, y0 as i64);
                let a = texel(x0, y0);
                let b = texel(x0 + 1, y0);
                let c = texel(x0, y0 + 1);
                let d = texel(x0 + 1, y0 + 1);
                let mut out = [0.0; 4];
                for (i, o) in out.iter_mut().enumerate() {
                    let at = |t: &[f32; 4]| t.get(i).copied().unwrap_or(0.0);
                    let top = at(&a) + (at(&b) - at(&a)) * tx;
                    let bottom = at(&c) + (at(&d) - at(&c)) * tx;
                    *o = top + (bottom - top) * ty;
                }
                out
            }
        }
    }
}

/// Drawn text by (font path, text, size in hundredths of a pixel).
type TextCache = BTreeMap<(String, String, u32), Arc<Texture>>;

/// The fonts text can name, by their path. A copy costs nothing.
#[derive(Clone, Debug, Default)]
pub struct Fonts(Arc<Faces>);

#[derive(Clone, Debug, Default)]
struct Faces {
    named: BTreeMap<String, Font>,
    /// The letters of text that names no font, or one that is not here.
    plain: Option<Font>,
}

impl Fonts {
    /// The font of text that names `path`, which is empty when it names none. `None` for text
    /// drawn with the letters made of square pixels.
    pub fn get(&self, path: &str) -> Option<&Font> {
        if path == PIXEL_FONT {
            return None;
        }
        self.0.named.get(path).or(self.0.plain.as_ref())
    }

    /// Whether they are the very same ones as `other`.
    pub fn same(&self, other: &Fonts) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

/// The textures a scene can name, looked up by the path its `texture` property holds.
#[derive(Clone, Debug, Default)]
pub struct Textures {
    map: BTreeMap<String, Arc<Texture>>,
    fonts: Fonts,
    /// Who measures the letters of those fonts, once there is one.
    letters: Option<Letters>,
    /// How big each picture is, for the controls that are as big as theirs.
    sizes: Arc<BTreeMap<String, Vec2>>,
    /// Text already drawn, so a label that does not change is not filled again every frame.
    text: Arc<Mutex<TextCache>>,
    /// Pixels of the picture for each of the scene's, when not one.
    density: Option<f32>,
    /// The paints nodes can wear, by their file.
    coats: BTreeMap<String, Arc<Coat>>,
    /// The pictures nodes can give them.
    coat_pictures: BTreeMap<String, CoatPicture>,
}

/// A picture for a paint, as it is seen and, once it has been asked for, as numbers.
#[derive(Clone, Debug)]
struct CoatPicture {
    seen: Arc<Texture>,
    data: OnceLock<Arc<Texture>>,
}

/// The `font` of text drawn with the built-in letters made of square pixels.
pub const PIXEL_FONT: &str = "pixel";

/// Most fonts one store may hold.
pub const MAX_FONTS: usize = 256;

/// Most drawn texts a store keeps; the cache starts over when it is full.
const MAX_CACHED_TEXTS: usize = 512;

/// Most textures one store may hold.
pub const MAX_TEXTURES: usize = 65_536;

impl Textures {
    /// An empty store.
    pub fn new() -> Textures {
        Textures::default()
    }

    /// Adds or replaces the texture at `path`. Returns `false` when the store is full.
    pub fn insert(&mut self, path: &str, texture: Texture) -> bool {
        if self.map.len() >= MAX_TEXTURES && !self.map.contains_key(path) {
            return false;
        }
        let size = Vec2::new(texture.width() as f32, texture.height() as f32);
        if self.sizes.get(path) != Some(&size) {
            Arc::make_mut(&mut self.sizes).insert(path.to_string(), size);
        }
        if self.letters.is_none() {
            self.measure();
        }
        self.map.insert(path.to_string(), Arc::new(texture));
        true
    }

    /// Adds or replaces the paint at `path`. Returns `false` when the store is full.
    pub fn insert_coat(&mut self, path: &str, coat: Arc<Coat>) -> bool {
        if self.coats.len() >= MAX_TEXTURES && !self.coats.contains_key(path) {
            return false;
        }
        self.coats.insert(path.to_string(), coat);
        true
    }

    /// The paint at `path`.
    pub fn coat(&self, path: &str) -> Option<&Arc<Coat>> {
        self.coats.get(path)
    }

    /// Adds or replaces the picture at `path` that nodes can give a paint. Returns `false` when
    /// the store is full.
    pub fn insert_coat_picture(&mut self, path: &str, seen: Arc<Texture>) -> bool {
        if self.coat_pictures.len() >= MAX_TEXTURES && !self.coat_pictures.contains_key(path) {
            return false;
        }
        let data = OnceLock::new();
        self.coat_pictures
            .insert(path.to_string(), CoatPicture { seen, data });
        true
    }

    /// The picture at `path` for a paint, as it is seen or as `numbers`.
    pub(crate) fn coat_picture(&self, path: &str, numbers: bool) -> Option<Arc<Texture>> {
        let picture = self.coat_pictures.get(path)?;
        if !numbers {
            return Some(Arc::clone(&picture.seen));
        }
        if let Some(known) = picture.data.get() {
            return Some(Arc::clone(known));
        }
        let made = Arc::new(picture.seen.as_data().ok()?);
        Some(Arc::clone(picture.data.get_or_init(|| made)))
    }

    /// Adds or replaces the font at `path`. Returns `false` when the store is full.
    pub fn insert_font(&mut self, path: &str, font: Font) -> bool {
        let named = &self.fonts.0.named;
        if named.len() >= MAX_FONTS && !named.contains_key(path) {
            return false;
        }
        let faces = Arc::make_mut(&mut self.fonts.0);
        faces.named.insert(path.to_string(), font);
        self.measure();
        if let Ok(mut cache) = self.text.lock() {
            cache.clear();
        }
        true
    }

    /// Sets the font of text that names none, or names one that is not here. Without it such text
    /// is drawn with the pixel letters, as text whose font is [`PIXEL_FONT`] always is.
    pub fn set_plain_font(&mut self, font: Font) {
        Arc::make_mut(&mut self.fonts.0).plain = Some(font);
        self.measure();
        if let Ok(mut cache) = self.text.lock() {
            cache.clear();
        }
    }

    /// Makes what measures the letters anew, for the fonts there are now.
    fn measure(&mut self) {
        let fonts = self.fonts.clone();
        self.letters = Some(Letters::new(move |path, text| {
            fonts.get(path)?.letters(text)
        }));
    }

    /// The fonts there are now.
    pub fn fonts(&self) -> &Fonts {
        &self.fonts
    }

    /// Who measures the letters of these fonts and these pictures, for
    /// [`orbe_scene::SceneTree::set_letters`].
    pub fn letters(&self) -> Option<Letters> {
        let letters = self.letters.clone()?;
        Some(letters.with_pictures(Arc::clone(&self.sizes)))
    }

    /// Says how many pixels of the picture each of the scene's takes (see
    /// [`crate::DrawList::magnified`]), so that letters are drawn that fine.
    pub fn set_density(&mut self, density: f32) {
        self.density = (density.is_finite() && density > 0.0).then_some(density);
    }

    /// How fine letters of `size` are drawn.
    pub(crate) fn density_for(&self, size: f32) -> f32 {
        self.density
            .filter(|d| size * d <= crate::MAX_FONT_PIXELS)
            .unwrap_or(1.0)
    }

    /// Whether a font is stored at `path`.
    pub fn has_font(&self, path: &str) -> bool {
        self.fonts.0.named.contains_key(path)
    }

    /// `text` drawn with the font at `path` at `px` pixels per em, as a white texture whose alpha
    /// is the glyph coverage. `None` when there is no such font or nothing to draw.
    pub fn text_texture(&self, path: &str, text: &str, px: f32) -> Option<Arc<Texture>> {
        let font = self.fonts.get(path)?;
        let key = (path.to_string(), text.to_string(), px.to_bits());
        if let Some(hit) = self.text.lock().ok().and_then(|c| c.get(&key).cloned()) {
            return Some(hit);
        }
        let bmp = font.render(text, px)?;
        let tex = Arc::new(Texture::from_alpha(bmp.width, bmp.height, &bmp.alpha).ok()?);
        if let Ok(mut cache) = self.text.lock() {
            if cache.len() >= MAX_CACHED_TEXTS {
                cache.clear();
            }
            cache.insert(key, tex.clone());
        }
        Some(tex)
    }

    /// The advance of each character of `text` and the line height of the font at `path`.
    pub fn text_metrics(&self, path: &str, text: &str, px: f32) -> Option<(Vec<(char, f32)>, f32)> {
        self.fonts.get(path)?.metrics(text, px)
    }

    /// The path and size in pixels of every texture.
    pub fn sizes(&self) -> impl Iterator<Item = (&str, u32, u32)> {
        self.map
            .iter()
            .map(|(path, t)| (path.as_str(), t.width(), t.height()))
    }

    /// The texture at `path`.
    pub fn get(&self, path: &str) -> Option<Arc<Texture>> {
        self.map.get(path).cloned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn two_by_one() -> Texture {
        Texture::from_rgba8(2, 1, &[255, 0, 0, 255, 0, 0, 255, 255]).unwrap()
    }

    #[test]
    fn a_picture_is_halved_down_to_a_dot() {
        let red = [255, 0, 0, 255];
        let clear = [0, 255, 0, 0];
        let bytes: Vec<u8> = [red, clear, red, red, clear, red].concat();
        let mut t = Texture::from_rgba8(3, 2, &bytes).unwrap();
        t = t.halved().unwrap();
        assert_eq!((t.width(), t.height()), (1, 1));
        let [r, g, b, a] = t.texels()[0];
        assert_eq!([r, g, b], [1.0, 0.0, 0.0]);
        assert!((a - 4.0 / 6.0).abs() < 1e-5, "{a}");
        assert!(t.halved().is_none());
        let long = Texture::from_rgba8(7, 1, &[255; 28]).unwrap();
        let mut last = long.halved();
        let mut sizes = Vec::new();
        while let Some(t) = last {
            assert!(t.texels().iter().flatten().all(|v| (v - 1.0).abs() < 1e-5));
            sizes.push((t.width(), t.height()));
            last = t.halved();
        }
        assert_eq!(sizes, [(3, 1), (1, 1)]);
    }

    #[test]
    fn nearest_picks_texels_and_clamps() {
        let t = two_by_one();
        assert_eq!(t.sample(0.25, 0.5, Filter::Nearest), [1.0, 0.0, 0.0, 1.0]);
        assert_eq!(t.sample(0.75, 0.5, Filter::Nearest), [0.0, 0.0, 1.0, 1.0]);
        assert_eq!(t.sample(9.0, -3.0, Filter::Nearest), [0.0, 0.0, 1.0, 1.0]);
        assert_eq!(
            t.sample(f32::NAN, 0.0, Filter::Nearest),
            [1.0, 0.0, 0.0, 1.0]
        );
    }

    #[test]
    fn linear_blends_at_the_seam() {
        let t = two_by_one();
        let mid = t.sample(0.5, 0.5, Filter::Linear);
        assert!((mid[0] - 0.5).abs() < 1e-5 && (mid[2] - 0.5).abs() < 1e-5);
    }

    #[test]
    fn bad_sizes_are_refused() {
        assert_eq!(Texture::from_rgba8(0, 1, &[]), Err(RenderError::EmptyImage));
        assert!(Texture::from_image(b"nope").is_err());
        let png = [
            0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48,
            0x44, 0x52, 0x00, 0x00, 0x00, 0x02, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00,
            0x00, 0xf4, 0x22, 0x7f, 0x8a, 0x00, 0x00, 0x00, 0x0e, 0x49, 0x44, 0x41, 0x54, 0x78,
            0x9c, 0x63, 0xf8, 0xcf, 0xc0, 0x00, 0x42, 0xff, 0x01, 0x0f, 0xf9, 0x03, 0xfd, 0x85,
            0x11, 0x99, 0x76, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4e, 0x44, 0xae, 0x42, 0x60,
            0x82,
        ];
        let tex = Texture::from_image(&png).unwrap();
        assert_eq!((tex.width(), tex.height()), (2, 1));
        assert_eq!(tex.sample(0.25, 0.5, Filter::Nearest), [1.0, 0.0, 0.0, 1.0]);
        assert_eq!(
            Texture::from_rgba8(1, 1, &[0; 3]),
            Err(RenderError::WrongLength)
        );
        assert_eq!(
            Texture::from_rgba8(MAX_DIMENSION + 1, 1, &[]),
            Err(RenderError::TooLarge)
        );
    }

    #[test]
    fn store_inserts_and_finds() {
        let mut s = Textures::new();
        assert!(s.insert("res://a.png", two_by_one()));
        assert!(s.get("res://a.png").is_some());
        assert!(s.get("res://b.png").is_none());
    }
}
