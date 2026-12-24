// SPDX-License-Identifier: MIT
//! Small pictures of the images in the Files panel, read away from the window's thread.

use egui::{ColorImage, Context, TextureHandle, TextureOptions};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::time::SystemTime;

/// Longest side of a thumbnail, in pixels: twice what a row shows, for sharp screens.
const SIDE: u32 = 40;
/// Larger files keep the plain picture icon.
const MAX_BYTES: u64 = 8 * 1024 * 1024;
/// Most thumbnails kept before starting again.
const KEPT: usize = 600;

/// A thumbnail as it is read: width, height and its pixels.
type Small = (usize, usize, Vec<u8>);

/// The thumbnails made so far, and the one being made.
#[derive(Default)]
pub(crate) struct Thumbs {
    made: HashMap<PathBuf, (SystemTime, Option<TextureHandle>)>,
    making: Option<(PathBuf, SystemTime, Receiver<Option<Small>>)>,
}

impl Thumbs {
    /// The thumbnail of the image at `path`, last written at `when`, once it has been made. One
    /// is made at a time; a file that is no image, or too big, has none.
    pub(crate) fn get(
        &mut self,
        ctx: &Context,
        path: &Path,
        when: SystemTime,
    ) -> Option<TextureHandle> {
        self.collect(ctx);
        if let Some((of, texture)) = self.made.get(path) {
            if *of == when {
                return texture.clone();
            }
        }
        if self.making.is_none() {
            let (done, read) = channel();
            let (file, wake) = (path.to_path_buf(), ctx.clone());
            let spawned = std::thread::Builder::new()
                .name("thumbnail".into())
                .spawn(move || {
                    let _ = done.send(shrink(&file));
                    wake.request_repaint();
                });
            if spawned.is_ok() {
                self.making = Some((path.to_path_buf(), when, read));
            }
        }
        None
    }

    fn collect(&mut self, ctx: &Context) {
        let Some((path, when, read)) = &self.making else {
            return;
        };
        let small = match read.try_recv() {
            Ok(small) => small,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => None,
        };
        let texture = small.map(|(w, h, pixels)| {
            let image = ColorImage::from_rgba_unmultiplied([w, h], &pixels);
            ctx.load_texture("orbe-thumbnail", image, TextureOptions::LINEAR)
        });
        if self.made.len() >= KEPT {
            self.made.clear();
        }
        self.made.insert(path.clone(), (*when, texture));
        self.making = None;
    }
}

/// Reads the image in `file` and makes it small.
fn shrink(file: &Path) -> Option<Small> {
    if std::fs::metadata(file).ok()?.len() > MAX_BYTES {
        return None;
    }
    bring_down(&orbe_image::decode(&std::fs::read(file).ok()?).ok()?)
}

/// `image` with its longest side at most [`SIDE`], each pixel the average of those under it.
fn bring_down(image: &orbe_image::Image) -> Option<Small> {
    let (w, h) = (u64::from(image.width), u64::from(image.height));
    let longest = w.max(h).max(1);
    let side = u64::from(SIDE).min(longest);
    let (tw, th) = ((w * side / longest).max(1), (h * side / longest).max(1));
    let mut out = Vec::with_capacity((tw * th * 4) as usize);
    for y in 0..th {
        for x in 0..tw {
            // Every source pixel under this one, weighted by how solid it is.
            let (left, right) = (x * w / tw, ((x + 1) * w / tw).max(x * w / tw + 1));
            let (top, bottom) = (y * h / th, ((y + 1) * h / th).max(y * h / th + 1));
            let mut sum = [0u64; 4];
            let mut count = 0;
            for sy in top..bottom {
                for sx in left..right {
                    let at = ((sy * w + sx) * 4) as usize;
                    let [r, g, b, a] = *image.rgba.get(at..at + 4)? else {
                        return None;
                    };
                    for (total, colour) in sum.iter_mut().zip([r, g, b]) {
                        *total += u64::from(colour) * u64::from(a);
                    }
                    sum[3] += u64::from(a);
                    count += 1;
                }
            }
            let solid = sum[3];
            for total in &sum[..3] {
                out.push(total.checked_div(solid).unwrap_or(0) as u8);
            }
            out.push((solid / count.max(1)) as u8);
        }
    }
    Some((tw as usize, th as usize, out))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_is_brought_down_keeping_its_shape() {
        // Left half red, right half see-through green.
        let rgba: Vec<u8> = (0..80 * 20)
            .flat_map(|i| {
                if i % 80 < 40 {
                    [255, 0, 0, 255]
                } else {
                    [0, 255, 0, 0]
                }
            })
            .collect();
        let image = orbe_image::Image {
            width: 80,
            height: 20,
            rgba,
        };
        let (w, h, small) = bring_down(&image).unwrap();
        assert_eq!((w, h), (40, 10));
        assert_eq!(&small[..4], [255, 0, 0, 255]);
        assert_eq!(small[(w - 1) * 4 + 3], 0);
        assert!(shrink(Path::new("no-such-picture.png")).is_none());
    }
}
