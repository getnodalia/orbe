# Orbe: Nodalia migration

What is done and what is left to make Orbe a Nodalia app like the others.

## Done

- Own repository `getnodalia/orbe`, MIT, with its code base renamed to Orbe's names. The notices
  of the original authors stay where the licence requires them.
- Identity: name, binary `orbe`, app id `dev.danielmiguelt.Orbe`, desktop entry, website
  `https://getnodalia.com/orbe`.
- Editor themes: the default dark and light presets are NDL (window frame and island colours, the
  Orbe accent `#DDA10A`, rounder corners).
- `AGENTS.md`, `NOTICE`, release notes format, `ORBE_VERSION`.

- Rust engine started (2026-11-27, ADR 0001): workspace, `cargo xtask ci`, `orbe-math` and `orbe-core`; `orbe-scene` (node tree and the `.orbe` text scene format) and
  `orbe-import` (reads upstream `.tscn`/`.tres` text files; what it cannot represent is kept as marker values plus warnings), so R2 is done
  for text scenes and resources (binary `.scn`/`.res` are not read yet).
  `orbe-render` (scene → draw list, triangle mesh and a CPU reference rasteriser: rectangles, polygons, camera, z-order, modulate) and
  `orbe-gpu` (wgpu backend, tested against the CPU rasteriser) make up R3 for 2D. Textured sprites (`Sprite2D`, nearest and linear sampling, tint, alpha) are drawn by both the CPU rasteriser and the GPU backend, which samples texels in the shader to follow the CPU result and is tested against it (on a software adapter in CI). `orbe-image` decodes PNG (every colour type and bit depth, not interlaced) with its own inflate, and `Texture::from_png` uses it; the inflate is bit-at-a-time, so it is small but not fast yet. `orbe-render3d` is the start of 3D: meshes (cube, plane, sphere), a scene reader (`Node3D`, `MeshInstance3D`, `Camera3D`, `DirectionalLight3D`) and a CPU reference rasteriser with a depth buffer, near-plane clipping and metallic/roughness shading (GGX), tested on its own. It has no textures, shadows, point/spot lights or GPU backend yet. Other image formats are still to do.
  `orbe-physics` (R4, 2D rigid bodies: circles and boxes, SAT collision with edge clipping, impulse solver with friction and restitution, deterministic) is the first part of physics; Joints and 2D queries are still to do. `orbe-physics3d` adds 3D rigid bodies: spheres (they roll and spin) and axis-aligned boxes (they never rotate), an impulse solver with two-direction friction and restitution, ray casts, deterministic stepping. Rotating boxes, other shapes and joints in 3D are still to do.
  `orbe-anim` (keyframe tracks with step/linear interpolation, animations and a player that writes values into the scene tree) and `orbe-input` (actions bound to keys, mouse and gamepad, per-frame pressed/just-pressed state, axes with dead zones) are the first part of R5.
  `orbe-audio` (WAV decoding and a deterministic software mixer with volume, pan, pitch and looping; no sound device yet) completes the first cut of R5.
  `orbe-script` (R6a: Orbe's own scripting language: functions, loops, arrays, dictionaries, vectors, host functions, hard limits on steps, depth and sizes) is the first part of scripting; the bridge for existing GDScript projects is still to do.
  `orbe-runtime` (R6b: `Game` runs the `script` property of each node with `_ready` and `_process(dt)`, feeds input events, exposes get/set/exists, input and time functions to scripts, contains failing scripts and bounds the log) ties scene, scripts and input together; `RigidBody2D`/`StaticBody2D` nodes are simulated with `orbe-physics` at a fixed 60 Hz step (positions, rotations and velocities are written back to the nodes, scripts can set `velocity`), and `Game::play_animation` runs `orbe-anim` animations before scripts. Not yet: nested transforms for bodies, kinematic bodies, collision callbacks to scripts, 3D bodies in the runtime.
  `orbe-editor` (R7, first part) is the editor's model with no window: selection, add/remove/rename/reparent/duplicate nodes, property edits (also from scene-file value text), undo and redo by snapshots (bounded in steps and total nodes, a drag is one step), unsaved-work tracking and atomic scene save/open. `orbe-studio` (R7, second part) is the first Rust editor window: egui with `nodalia-theme` (Orbe accent, islands, system light/dark), a scene tree, a game view drawn by `orbe-render`, an inspector that edits properties as scene-file text, add/duplicate/delete, undo/redo, open/save by path and Ctrl+Z/Y/S, with the interface in English and Spanish. The window has NDL's round controls on Linux only (the desktop's own on macOS and Windows, or by choice in Preferences), the hamburger menu with Preferences (theme: system, light or dark; window controls), Keyboard shortcuts and About (the shared NDL About, no Contributors or Models tabs), and moves by its top bar and resizes by its edges. Seen running under a virtual display in dark and light. The theme and window-controls choices are kept in `orbe/studio.ini` in the configuration folder (an odd or missing file means the defaults). Clicking in the game view selects the topmost node drawn there (picking lives in `orbe-render`: `pick`, `outline`, `parent_world`), the selection is outlined, and dragging moves it in its parent's space (a drag is one undo step). Open, Save and Save as use the system's file dialog (`rfd`, on its own thread so the editor never freezes; Ctrl+O, Ctrl+S, Ctrl+Shift+S; Enter in the path field opens it). The dialog itself was not seen here because the build machine has no desktop portal; the editor's side is tested with a stand-in. Play (F5 or the button) runs a copy of the scene as a game in the view with `orbe-runtime` (scripts, physics, animation): the arrows and WASD, Space/Enter and the primary mouse button reach it as the actions `ui_left`, `ui_right`, `ui_up`, `ui_down`, `ui_accept` and `click` (a game brings its own through the `project.orbe` above the scene, see `orbe-project`), script failures and physics problems show in the status line, what a script prints shows beside the time, the scene being edited is never touched and cannot be edited until Stop. The selection has two handles: a round one beyond the node rotates it (following the pointer by the short way, and the other way round under a mirrored parent) and a square one at the corner farthest from its origin scales it uniformly; each drag is one undo step (`Editor::end_gesture`), and both are seen working under a virtual display. On Linux the menus (Orbe, File, Edit, Game) are also exported over D-Bus as a `com.canonical.dbusmenu` object (`linux_menu.rs`, `menu.rs`) and registered with Nodalix's `AppMenu.Registrar`, which is the one registrar that pairs a Wayland window's menu by its process, so with any other top bar nothing is registered and the hamburger menu in the window stays the way in. The object and a click coming back were checked on a private session bus (`dbus-run-session -- cargo test -p orbe-studio linux_menu`); it was not seen in a real Nodalix top bar. Sprites show their images: a `texture` value is read as a PNG from the project folder (`res://` starts at the nearest folder above the scene with a `project.orbe`, else the scene's folder; a plain relative path starts at the scene's folder and neither may leave its root), decoded one at a time on a thread of its own (`assets.rs`) so the window never waits, capped at 64 MiB a file and 1024 images, and an image that cannot be read is named once in the status line; the view is redrawn when one arrives, and a game's changed images are looked at twice a second. Only PNG is read for now, and `user://` is not. The project folder is the nearest one above the scene with a `project.orbe`. A scene with any 3D node is shown in space (`view3d.rs`): the CPU rasteriser of `orbe-render3d` draws it through an editor camera that orbits a point (drag to turn, Shift-drag or middle/right drag to slide, wheel to zoom, framed on the scene when it first shows; a light is added when the scene has none), and a running game uses the scene's own `Camera3D` (the editor camera when it has none). Seen running under a virtual display. Clicking in space selects the mesh under the pointer (`orbe-render3d`'s `pick` casts a ray through every triangle of every mesh and takes the nearest; both faces count), clicking empty space deselects, and the selected mesh is outlined by the edges of its box; picking is not an edit. The selection has three arrows along the world axes (`gizmo3d.rs`): dragging one moves the node along that axis, working out the node's new `position` in its parent's space from the nearest point of the axis to the pointer's ray, so it follows the pointer exactly, and a drag is one undo step; an axis pointing along the view cannot be dragged. Rotating and scaling handles are still 2D only. Still to do: rotate and scale handles in space, a GPU backend for the view, other image formats, non-uniform scaling and handles for several nodes, other resources, editing the project's settings and input map in the editor, sound while playing. It does not replace the C++ editor.
  Next phases: textures and 3D (R3), the rest of physics (R4), a device backend for audio (R5), scripting (R6),
  egui editor (R7), exporters (R8), then retiring the C++ tree (R9).

## Next

1. **Icon and art.** Orbe's app icon is a portrait of John von Neumann, made with nodalia-design's
   `tools/app-portrait` (see `docs/iconography.md` there): `misc/logo/icon*` and the hicolor set,
   the Windows `.ico`, `Orbe.icns` and the macOS export templates' icons, and the Android launcher
   icons. iOS and visionOS exports take the project's own icon, so the engine ships none. Still
   to do: a Liquid Glass icon for macOS 26 (the editor bundle's `Assets.car` still holds
   upstream's and is not referenced: `CFBundleIconName` is gone, so the `.icns` shows), the
   macOS document icons in `misc/dist/macos*`, a placeholder mark, wordmark and splash
   (`misc/orbe-art`, rows in `ATTRIBUTION.md`), and the Apple embedded splash images.
2. **CI**: done (rebrand check, a Linux editor build with the unit tests, release notes check).
3. **Releases**: `release-auto.yml` has Linux (AppImage, `.deb`, `.rpm`, `.tar.gz`) and macOS
   (unsigned DMG with Orbe's own install window; Metal on Apple silicon, the Compatibility
   renderer on Intel) and Windows (a per-user MSI and a portable zip for x64, x86 and arm64, built
   with MSVC and no Direct3D 12 SDK or ANGLE: Vulkan and OpenGL only; verified by CI alone, no
   Windows machine here). Orbe is in Nodalia Launcher's catalog and has its page at
   `getnodalia.com/orbe`.
4. **NDL window.** Done: the hamburger menu (Editor Settings, Keyboard Shortcuts, About) and, on
   Linux only, the frameless window with NDL's round minimize, maximize and close controls and
   resizing edges (`editor/gui/editor_window_controls.*`; the setting "Use System Window Controls"
   brings the desktop's own back; macOS and Windows always keep native controls). The editor's menus are exported over D-Bus
   (`com.canonical.dbusmenu`, registered with the AppMenu registrar of Nodalix's shell, on Wayland;
   `platform/linuxbsd/freedesktop_global_menu.*`) and the in-window menu bar hides when the top bar
   shows them. Also done in 0.2.0: pill-shaped workspace tabs, a Home button and a command search button in the header, NDL's bold icons for the header, toolbars and docks (`editor/icons`, 40 of them), Orbe's own version in the editor and translated inspector options. Also done in 0.3.0: NDL islands with pill tabs for the docks (`theme_modern.cpp`), 158 node and resource type icons in NDL's bold style with their category colours, Spanish in sentence case and the editor catalog's 255 untranslated texts. Still to do: the remaining icons (cursors, a few in the file tree) and Spanish for the class reference. The Help menu links point to Orbe's repository and page; the
   engine documentation and the asset library still point to upstream's, since Orbe opens the same
   projects.
5. **About.** The credits keep upstream's authors and the third-party licences, as the licence
   requires; no Contributors or Models tabs.
6. **Names.** Done: every mention of upstream's name in the interface, the class reference, the
   translations and the code comments is Orbe's (the rule `Godot` to `Orbe` in
   `.github/rebrand.toml`, checked by `scripts/rebrand.py check`). What keeps upstream's name on
   purpose, for compatibility or because the licence requires it: the copyright lines and
   notices (`LICENSE.txt`, `COPYRIGHT.txt`, `AUTHORS.md`, `DONORS.md`, `NOTICE`, the About window),
   `project.godot`, `.godot/`, `.tscn`/`.tres`/`.res`, the GDExtension interface, the C# API
   namespace (`modules/mono`), the Android and web export templates, class and file names inside
   the code, upstream's version history ("Godot 3 to 4" project converter) and the editor icon
   file names until the art is replaced.
7. **Language.** Spanish is complete; audit Orbe's own strings.

`orbe-project` is Orbe's own project file, `project.orbe` (line-based text like `.orbe` scenes): the game's name, its first scene and its input map, with each key written by a stable name (`orbe-input` now has the key-name table and `Input::to_text`/`parse`). Files are bounded and checked, a bad one names its line, and the editor reports it and falls back to the standard actions (arrows and WASD, Space/Enter, primary click). Importing projects made for other engines is not written yet; it will read their scenes and resources into Orbe's own formats and never write them back.
