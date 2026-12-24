// SPDX-License-Identifier: MIT
use super::*;

fn draw(body: &str) -> Image {
    let text =
        format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="20" height="20">{body}</svg>"#);
    decode_svg(text.as_bytes()).unwrap()
}

fn at(image: &Image, x: u32, y: u32) -> [u8; 4] {
    let i = (y * image.width + x) as usize * 4;
    image.rgba[i..i + 4].try_into().unwrap()
}

const RED: [u8; 4] = [255, 0, 0, 255];
const CLEAR: [u8; 4] = [0; 4];

#[test]
fn shapes_are_filled_where_they_are() {
    let image = draw(
        r##"<rect x="2" y="2" width="6" height="6" fill="red"/>
        <circle cx="14" cy="14" r="5" style="fill:#00f"/>"##,
    );
    assert_eq!(at(&image, 4, 4), RED);
    assert_eq!(at(&image, 14, 14), [0, 0, 255, 255]);
    assert_eq!(at(&image, 1, 1), CLEAR);
    assert_eq!(at(&image, 9, 9), CLEAR);
}

#[test]
fn path_commands_draw_the_same_square() {
    let whole = draw(r#"<path fill="red" d="M2 2H12V12H2Z"/>"#);
    let relative = draw(r#"<path fill="red" d="m2,2 10,0 0,10-10,0z"/>"#);
    let curved = draw(r#"<path fill="red" d="M2 2C5 2 9 2 12 2Q12 7 12 12T2 12Z"/>"#);
    assert_eq!(whole, relative);
    assert_eq!(at(&curved, 6, 6), RED);
    assert_eq!(at(&whole, 6, 6), RED);
    assert_eq!(at(&whole, 13, 6), CLEAR);
}

#[test]
fn arcs_round_the_right_way() {
    // The upper half of a circle: from the left point over the top to the right one.
    let image = draw(r#"<path fill="red" d="M2 10A8 8 0 0118 10Z"/>"#);
    assert_eq!(at(&image, 10, 5), RED);
    assert_eq!(at(&image, 10, 14), CLEAR);
}

#[test]
fn transforms_use_and_even_odd() {
    let image = draw(
        r##"<defs><rect id="dot" width="4" height="4"/></defs>
        <use href="#dot" x="1" y="1" fill="red"/>
        <g transform="translate(10 10) scale(2)"><rect width="3" height="3" fill="red"/></g>
        <path fill="red" fill-rule="evenodd" d="M0 10h8v8h-8z M2 12h4v4h-4z"/>"##,
    );
    assert_eq!(at(&image, 2, 2), RED);
    assert_eq!(at(&image, 15, 15), RED);
    assert_eq!(at(&image, 1, 11), RED);
    assert_eq!(at(&image, 4, 14), CLEAR);
}

#[test]
fn strokes_have_width_joins_and_caps() {
    let image =
        draw(r#"<polyline points="4,4 16,4 16,16" fill="none" stroke="red" stroke-width="4"/>"#);
    assert_eq!(at(&image, 10, 3), RED);
    assert_eq!(at(&image, 17, 2), RED, "the miter fills the corner");
    assert_eq!(at(&image, 10, 10), CLEAR);
    assert_eq!(at(&image, 2, 4), CLEAR, "a butt cap stops at the end");
    let capped = draw(
        r#"<line x1="4" y1="10" x2="16" y2="10" stroke="red" stroke-width="4" stroke-linecap="square"/>"#,
    );
    assert_eq!(at(&capped, 2, 10), RED);
}

#[test]
fn gradients_and_opacity() {
    let image = draw(
        r##"<linearGradient id="base"><stop offset="0" stop-color="#000"/><stop offset="100%" stop-color="#fff"/></linearGradient>
        <linearGradient id="down" href="#base" x2="0" y2="1"/>
        <rect width="20" height="20" fill="url(#down)" opacity="0.5"/>"##,
    );
    let (top, bottom) = (at(&image, 10, 0), at(&image, 10, 19));
    assert!(top[0] < 16 && bottom[0] > 240, "{top:?} {bottom:?}");
    assert_eq!(top[3], 128);
    assert_eq!(at(&image, 0, 10), at(&image, 19, 10));
}

#[test]
fn the_view_box_scales_into_the_size() {
    let svg = br#"<?xml version="1.0"?><!DOCTYPE svg><!-- hi --><svg viewBox="0 0 10 5" width="40"><rect width="5" height="5" fill="red"/></svg>"#;
    let image = decode_svg(svg).unwrap();
    assert_eq!((image.width, image.height), (40, 20));
    assert_eq!(at(&image, 19, 19), RED);
    assert_eq!(at(&image, 20, 10), CLEAR);
    assert_eq!(crate::decode(svg).unwrap(), image);
}

#[test]
fn hostile_drawings_are_refused_or_bounded() {
    for text in [
        "",
        "<svg",
        "<svg><g></svg>",
        "<html/>",
        "<svg><path d='M'/></svg>",
        "<svg><path d='M0 0 L 1e400 nonsense'/></svg>",
        "<svg width='-1' height='nan'><rect width='1e30' height='1e30'/></svg>",
    ] {
        let _ = decode_svg(text.as_bytes());
    }
    // A shape that repeats itself through `use` without end.
    let looped = "<svg><g id='a'><use href='#a'/><use href='#a'/></g></svg>";
    assert_eq!(decode_svg(looped.as_bytes()), Err(ImageError::TooLarge));
    let deep = "<g>".repeat(1000);
    assert_eq!(
        decode_svg(format!("<svg>{deep}").as_bytes()),
        Err(ImageError::TooLarge)
    );
    let huge = decode_svg(b"<svg width='100000' height='50000'/>").unwrap();
    assert_eq!((huge.width, huge.height), (4096, 2048));
}
