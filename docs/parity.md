# How far the Rust engine is from replacing the C++ tree

Measured on 2026-12-03, with the numbers a person can recount. R9 (removing the C++ tree) starts
only when every row below is met; today none of the big ones is.

| What | C++ editor and engine | Rust engine | Notes |
|---|---|---|---|
| Registered scene classes | 445 (67 flat, 119 in space, 259 other) | 17 node kinds in the editor's Add node menu (`orbe_editor::NODE_KINDS`) | Interface (`Control`) nodes, text layout, tile maps, particles, navigation, animation trees and most 3D nodes are missing |
| Lines of source | about 3.1 million (`core`, `scene`, `servers`, `drivers`, `modules`, `editor`, `platform`) | about 27,700 (`crates`, `xtask`) | Lines are a rough scale, not a measure of features |
| Rendering | GPU, forward and mobile renderers, many effects | CPU reference rasteriser for 2D and 3D, a wgpu backend for 2D, which the editor's game view uses when the computer has a real graphics adapter (Vulkan, Metal or Direct3D 12; `ORBE_RENDERER=cpu` or `gpu` forces one) | Sprites can be cut from a sheet (`hframes`, `vframes`, `frame`) and mirrored (`flip_h`, `flip_v`), on the processor and the graphics card alike, but there is no region rectangle or atlas; no GPU backend for 3D, and the Play view still draws on the processor; no shadows or post effects; text is a built-in 5 by 7 pixel face (ASCII and Spanish letters) or, when a `Label` names a `.ttf`/`.otf` in its `font` property, that font drawn anti-aliased (one outline per glyph, no shaping, kerning or other scripts' layout), with no wrapping |
| Scene formats read | text and binary scenes and resources | `.orbe` scenes, upstream `.tscn`/`.tres` text files and binary `.scn`/`.res` files | binary `.scn`/`.res` files are read, compressed ones too when they use zstd (the default; other methods are refused with a reason, tested against files saved by the C++ editor); the editor opens `.tscn`/`.scn` scenes as new Orbe scenes; other resources are kept as markers |
| Images and sound | many formats | PNG and WAV | No JPEG, WebP, SVG, Ogg or MP3 |
| Physics | 2D and 3D engines, joints, queries, many shapes | 2D: circles and boxes; 3D: spheres and axis-aligned boxes | No joints, no polygons or capsules, no rotating 3D boxes |
| Scripting | GDScript, C# | Orbe's own language | No bridge for existing scripts |
| Export | Linux, macOS, Windows, web, Android, iOS | one runnable file with the player, for the platform the editor runs on (`docs/export.md`) | No web, no mobile, no other platform's player |
| Sound output | every desktop | Linux only | |

What is true today: a small 2D or 3D game can be built, played, saved and exported in the Rust
editor, and the whole path is tested. It does not replace the C++ editor, which is still the
one that ships.
