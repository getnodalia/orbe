// SPDX-License-Identifier: MIT
use super::*;

fn paint(body: &str) -> Paint {
    Paint::parse(&format!("{HEADER}\n{body}")).unwrap()
}

fn fails(body: &str) -> (u32, String) {
    let e = Paint::parse(&format!("{HEADER}\n{body}")).unwrap_err();
    (e.line, e.to_string())
}

fn spot() -> Spot {
    Spot {
        uv: [0.25, 0.75],
        time: 2.0,
        place: [1.0, 2.0, 3.0],
        world: [4.0, 5.0, 6.0],
        origin: [3.0, 3.0, 3.0],
        pixel: [0.125, 0.25],
        screen: [0.5, 0.25],
        away: 5.0,
        screen_size: [320.0, 200.0],
        normal: [0.0, 0.0, 1.0],
        view: [0.0, 0.6, 0.8],
        look: Look {
            color: [0.2, 0.4, 0.8],
            alpha: 1.0,
            metallic: 0.0,
            roughness: 0.5,
            glow: [0.0; 3],
            normal: [0.0, 0.0, 1.0],
        },
    }
}

fn white(_: usize, _: [f32; 2]) -> [f32; 4] {
    [1.0; 4]
}

fn look(body: &str) -> Look {
    let p = paint(body);
    p.look(&spot(), &Values::of(&p), &white)
}

/// What an expression of one number is worth, from 0 to 1.
fn worth(e: &str) -> f32 {
    look(&format!("metallic = {e}")).metallic
}

fn near(a: f32, b: f32) {
    assert!((a - b).abs() < 1e-4, "{a} is not {b}");
}

#[test]
fn a_paint_changes_only_what_it_sets() {
    let l = look("roughness = 0.9");
    assert_eq!(
        l,
        Look {
            roughness: 0.9,
            ..spot().look
        }
    );
}

#[test]
fn what_binds_most_is_done_first() {
    near(worth("1 - 2 * 0.25"), 0.5);
    near(worth("(3 - 2) * 0.25"), 0.25);
    near(worth("-1 + 1.5"), 0.5);
    near(worth("7 % 2 / 4"), 0.25);
    near(worth("pick(1 < 2 and not 3 < 2, 0.3, 0.7)"), 0.3);
    near(worth("pick(1 > 2 or 2 != 2, 0.3, 0.7)"), 0.7);
}

#[test]
fn outputs_can_be_read_and_set_again() {
    let l = look("color = color * 0.5\ncolor += vec3(0.1, 0, 0)\nroughness = metallic + 0.5");
    near(l.color[0], 0.2);
    near(l.color[1], 0.2);
    near(l.roughness, 0.5);
}

#[test]
fn numbers_are_picked_and_put_together() {
    let l = look("let a = vec4(uv, 0.1, 0.2)\ncolor = a.wzx");
    near(l.color[0], 0.2);
    near(l.color[1], 0.1);
    near(l.color[2], 0.25);
    near(worth("length(vec2(0.3, 0.4))"), 0.5);
    // What a short value does not have does not count.
    near(worth("length(vec3(0.3, 0.4, 9).xy)"), 0.5);
    near(worth("dot(world.xy, vec2(0.1, 0.1))"), 0.9);
}

#[test]
fn colours_are_given_as_seen() {
    let l = look("color = color(\"#ff8000\")");
    near(l.color[0], 1.0);
    near(l.color[1], 0.2158);
    near(l.color[2], 0.0);
    let l = look("color = hue(1 / 3, 1, 1)");
    near(l.color[0], 0.0);
    near(l.color[1], 1.0);
    near(l.color[2], 0.0);
}

#[test]
fn functions_give_what_they_say() {
    near(worth("mix(0.2, 0.6, 0.5)"), 0.4);
    near(worth("smooth(0, 2, 1)"), 0.5);
    near(worth("step(0.5, 0.5)"), 1.0);
    near(worth("clamp(3, 0, 0.25)"), 0.25);
    near(worth("fresnel(1)"), 0.2);
    near(worth("turn(vec2(1, 0), pi / 2).y"), 1.0);
    near(worth("round(0.4) + 0.5"), 0.5);
    near(worth("atan(1, 1) / pi"), 0.25);
    near(worth("reflect(vec3(0, 0, -1), normal).z"), 1.0);
    near(worth("distance(vec3(1), vec3(1, 1, 0.5))"), 0.5);
}

#[test]
fn nothing_ends_in_something_that_is_not_a_number() {
    for e in [
        "1 / 0",
        "1 % 0",
        "sqrt(-1)",
        "log(-1)",
        "pow(-2, 0.5)",
        "pow(0, -1)",
        "exp(999) - exp(999)",
        "acos(9)",
        "normalize(vec3(0)).x",
        "1e38 * 1e38 / 1e38",
        "noise(vec3(1e38))",
        "cells(vec3(-1e38))",
        "atan(0, 0)",
    ] {
        let v = worth(e);
        assert!((0.0..=1.0).contains(&v), "{e} gives {v}");
    }
}

#[test]
fn noise_is_soft_and_fills_its_range() {
    let p = paint("metallic = noise(world)\nroughness = clouds(world)\nalpha = cells(world)");
    let values = Values::of(&p);
    let (mut low, mut high, mut last) = ([1.0f32; 3], [0.0f32; 3], None::<f32>);
    for i in 0..4000 {
        let mut s = spot();
        s.world = [i as f32 * 0.01, 7.3, i as f32 * 0.003];
        let l = p.look(&s, &values, &white);
        for (k, v) in [l.metallic, l.roughness, l.alpha].into_iter().enumerate() {
            low[k] = low[k].min(v);
            high[k] = high[k].max(v);
        }
        if let Some(last) = last {
            assert!((last - l.metallic).abs() < 0.05);
        }
        last = Some(l.metallic);
    }
    assert!(low.iter().all(|v| *v < 0.3), "{low:?}");
    assert!(high.iter().all(|v| *v > 0.7), "{high:?}");
}

#[test]
fn settings_have_a_range_and_can_be_changed() {
    let p = paint(
        "param size = 2 * 2 from 0.5 to 20\nparam tint = color(\"#ffffff\")\ncolor = tint / size",
    );
    assert_eq!(p.params()[0].range, Some((0.5, 20.0)));
    assert_eq!(p.params()[1].kind, ParamKind::Color);
    let mut values = Values::of(&p);
    near(p.look(&spot(), &values, &white).color[0], 0.25);
    assert!(values.set(&p, "size", [2.0, 9.0, 9.0, 9.0]));
    assert!(!values.set(&p, "other", [2.0; 4]));
    near(p.look(&spot(), &values, &white).color[0], 0.5);
    assert_eq!(values.all()[0], [2.0, 0.0, 0.0, 0.0]);
}

#[test]
fn pictures_are_read_where_the_paint_says() {
    let p = paint("picture foam = \"foam.png\"\npicture bumps as numbers\ncolor = foam(uv * 2)\nalpha = bumps(uv).r");
    assert_eq!(p.pictures()[0].file, "foam.png");
    assert!(p.pictures()[1].numbers && p.pictures()[1].file.is_empty());
    let l = p.look(&spot(), &Values::of(&p), &|i, [u, v]| {
        if i == 0 {
            [u, v / 2.0, 0.0, 1.0]
        } else {
            [0.5; 4]
        }
    });
    near(l.color[0], 0.5);
    near(l.color[1], 0.75);
    near(l.alpha, 0.5);
}

#[test]
fn points_move_and_only_with_what_is_known_then() {
    let p = paint("let up = sin(time * pi / 4)\nmove = vec3(0, up, 0)");
    assert!(p.sets(Output::Move) && !p.sets(Output::Alpha));
    near(p.moved(&spot(), &Values::of(&p), &white)[1], 1.0);
    let (_, e) = fails("move = view");
    assert!(e.contains("move"), "{e}");
}

#[test]
fn a_paint_knows_whether_it_is_alive() {
    assert!(paint("color = vec3(fract(time))").is_alive());
    assert!(!paint("let unused = time\ncolor = vec3(uv, 0)").is_alive());
}

#[test]
fn mistakes_are_told_with_their_line() {
    for (body, line, words) in [
        ("color = \n", 2, "ends too soon"),
        ("\ncolour = 1", 3, "\"colour\" is new"),
        ("color = blob", 2, "\"blob\""),
        ("color = blob(1)", 2, "\"blob\""),
        ("color = sin(1, 2)", 2, "\"sin\""),
        ("color = vec2(1, 2)", 2, "three"),
        ("alpha = vec3(1)", 2, "one number"),
        ("alpha = uv.z", 2, ".z"),
        ("alpha = 1 < 2", 2, "yes or a no"),
        ("alpha = vec2(1) + vec3(1)", 2, "2, 3"),
        ("alpha = (1", 2, "\")\""),
        ("param color = 1", 2, "\"color\""),
        ("param a = time", 2, "same everywhere"),
        ("param a = 1 from 3 to 2", 2, "less to more"),
        ("color = color(\"red\")", 2, "#3aa5b8"),
        ("color = \"red", 2, "not closed"),
        ("time = 3", 2, "\"time\""),
        ("alpha = 1 1", 2, "\"1\""),
        ("alpha = @", 2, "\"@\""),
        ("orbe", 2, "\"orbe\""),
    ] {
        let (at, message) = fails(body);
        assert_eq!(at, line, "{body}: {message}");
        assert!(message.contains(words), "{body}: {message}");
    }
    assert!(Paint::parse("color = 1").is_err());
    assert!(Paint::parse("orbe_paint 2\n").is_err());
}

#[test]
fn a_hostile_paint_ends() {
    let deep = format!("alpha = {}1{}", "(".repeat(5000), ")".repeat(5000));
    assert!(fails(&deep).1.contains("deep"));
    let long = (0..3000)
        .map(|i| format!("alpha += {i}.5\n"))
        .collect::<String>();
    assert!(fails(&long).1.contains("too much"));
    let heavy = (0..100)
        .map(|i| format!("alpha += clouds(world + {i})\n"))
        .collect::<String>();
    assert!(fails(&heavy).1.contains("too much"));
    assert!(fails(&"-".repeat(70_000)).1.contains("too long"));
    let minus = format!("alpha = {}1", "-".repeat(60_000));
    assert!(fails(&minus).1.contains("too much") || Paint::parse(&minus).is_ok());
    // Any piece of a good one is read or refused, and never breaks.
    for end in 0..STARTER.len() {
        let _ = Paint::parse(&STARTER[..end]);
        let _ = Paint::parse(&STARTER[end..]);
    }
}

#[test]
fn every_function_is_known_to_the_language() {
    for (signature, _) in FUNCTIONS {
        let name = signature.split('(').next().unwrap();
        let (_, message) = fails(&format!("alpha = {name}(1, 1, 1, 1, 1, 1)"));
        assert!(!message.contains("no function"), "{name}: {message}");
    }
    for (name, _) in NAMES {
        assert!(
            Paint::parse(&format!("{HEADER}\nlet a = {name}")).is_ok(),
            "{name}"
        );
    }
}

#[test]
fn the_starter_is_a_paint() {
    let p = Paint::parse(STARTER).unwrap();
    assert_eq!(p.params().len(), 3);
    assert!(p.is_alive());
    assert!(Paint::is_paint(STARTER.as_bytes()));
}

#[test]
fn every_example_is_a_paint_that_shows() {
    for (name, source) in EXAMPLES {
        let paint = Paint::parse(source).unwrap_or_else(|e| panic!("{name}: {e}"));
        let shows = [Output::Color, Output::Glow, Output::Alpha];
        assert!(shows.into_iter().any(|o| paint.sets(o)), "{name}");
        assert!(!paint.params().is_empty(), "{name}");
    }
}

#[test]
fn what_is_drawn_without_the_paint_can_be_read_elsewhere() {
    let p = paint("let there = drawn(uv + pixel)\ncolor = there.xyz\nalpha = there.w");
    let own = |i: usize, [u, v]: [f32; 2]| {
        assert_eq!(i, OWN);
        [u, v, 0.5, 0.25]
    };
    let look = p.look(&spot(), &Values::of(&p), &own);
    assert_eq!((look.color, look.alpha), ([0.375, 1.0, 0.5], 0.25));
    assert!(p.wgsl().contains("coat_own(r"));
    // Where a point goes is asked before anything is drawn.
    assert_eq!(fails("move = drawn(uv).xyz").0, 0);
    assert_eq!(fails("move = vec3(pixel, 0)").0, 0);
}

#[test]
fn what_is_behind_can_be_read_at_any_place_of_the_screen() {
    let p = paint("let there = screen + vec2(32, 20) / screen_size\ncolor = behind(there)");
    let light = |i: usize, [x, y]: [f32; 2]| {
        assert_eq!(i, BEHIND);
        [x, y, 0.5, 9.0]
    };
    let [r, g, b] = p.look(&spot(), &Values::of(&p), &light).color;
    near(r, 0.6);
    near(g, 0.35);
    near(b, 0.5);
    assert!(p.sees_behind());
    assert!(p.wgsl().contains("coat_behind(r"));
    // Only what it uses counts.
    assert!(!paint("let there = behind(screen)\ncolor = vec3(1, 1, 1)").sees_behind());
    assert!(!paint("color = drawn(uv).xyz").sees_behind());
    assert_eq!(fails("move = behind(uv)").0, 0);
    assert_eq!(fails("move = vec3(screen, 0)").0, 0);
    assert_eq!(fails("color = behind(world)").0, 2);
}

#[test]
fn how_far_what_is_behind_is_can_be_asked() {
    let p = paint("color = vec3(gap(screen) / 10, away / 10, 0)");
    let far = |i: usize, [x, _]: [f32; 2]| {
        assert_eq!(i, GAP);
        [x * 10.0, 7.0, 7.0, 7.0]
    };
    let from = Spot {
        screen: [0.4, 0.2],
        away: 3.0,
        ..spot()
    };
    let [r, g, _] = p.look(&from, &Values::of(&p), &far).color;
    near(r, 0.4);
    near(g, 0.3);
    assert!(p.sees_behind() && p.measures_behind());
    assert!(!paint("color = behind(screen)").measures_behind());
    assert!(p.wgsl().contains("coat_gap(r"));
    assert_eq!(fails("move = vec3(0, gap(screen), 0)").0, 0);
    assert_eq!(fails("move = vec3(0, away, 0)").0, 0);
    assert_eq!(fails("param a = gap(vec2(0, 0))").0, 2);
}
