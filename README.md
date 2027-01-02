<div align="center">
  <a href="https://getnodalia.com">
    <img src="https://raw.githubusercontent.com/getnodalia/nodalia-web/main/assets/brand/nodalia-wordmark-badge.svg" width="150" alt="Nodalia">
  </a>
  <br><br>
  <img src="misc/logo/hicolor/512x512/apps/dev.danielmiguelt.Orbe.png" width="192" alt="Orbe">
  <h1>Orbe</h1>
  <p><strong>The game engine and editor of the Nodalia suite.</strong></p>

  <p>
    <img src="https://img.shields.io/badge/status-early%20stage-orange" alt="Early stage">
    <img src="https://img.shields.io/badge/Rust-native-b7410e?logo=rust&logoColor=white" alt="Native Rust">
    <img src="https://img.shields.io/badge/license-MIT-2ea44f" alt="MIT">
  </p>

  <p>
    <a href="#overview">Overview</a> ·
    <a href="#what-it-does">What it does</a> ·
    <a href="#download">Download</a> ·
    <a href="#build-and-run">Build</a> ·
    <a href="#project-status">Status</a> ·
    <a href="#the-nodalia-suite">Suite</a> ·
    <a href="#license-and-credits">License</a>
  </p>
</div>

---

## Overview

**Orbe** is the open-source game engine and editor of [Nodalia](https://getnodalia.com). You build
2D and 3D games from scenes and nodes, script them, play them and export them, from one editor
drawn in the [Nodalia Design Language](https://github.com/getnodalia/nodalia-design). The engine,
the editor, the scripting language, the physics and the renderer are Orbe's own, written in Rust.
It has no account and no cloud.

> [!IMPORTANT]
> **Orbe is at an early stage.** Expect rough edges, and keep your projects under version control.
> The installers are not signed. Orbe 0.6 and earlier were built on a different, C++ engine;
> [`docs/parity.md`](docs/parity.md) lists what the Rust engine does not do yet.

[**Orbe 0.8.0**](docs/release-notes/v0.8.0.md) · Use Home to start a 2D or 3D scene, reopen a recent scene or return to your work.

## What it does

- **A scene editor.** A tree of nodes, a typed inspector with signals, 2D and 3D viewports with
  handles, an animation timeline, a tile painter and a script editor.
- **Its own engines** for 2D and 3D rendering, physics, audio, animation, navigation, particles,
  interface layout and input, and its own scripting language.
- **Play and export.** Run the game inside the editor and export it for Linux, macOS or Windows,
  or as one web page.
- **Scenes and models.** Orbe's `.orb` scenes and `project.orb` projects (`.orbe` ones still open); it imports `.tscn`,
  `.scn`, `.tres` and `.res` scenes and glTF models (from [Relieve](https://getnodalia.com/relieve)
  and other tools).
- **Nodalia Design.** Light and dark themes, a hamburger menu with Preferences, Keyboard shortcuts
  and About, round window controls on Linux (native ones on macOS and Windows) and the menus
  exported over D-Bus to the top bar on Linux.
- **Your language.** The interface speaks Spanish, English and the other languages of the suite.

## Download

Packages for Linux, macOS and Windows are on the
[releases page](https://github.com/getnodalia/orbe/releases/latest) and at
[getnodalia.com/orbe](https://getnodalia.com/orbe).

[Nodalia Launcher](https://getnodalia.com/launcher) installs it and keeps it up to date too.

| Platform | Files |
|---|---|
| Linux (x86_64) | `.AppImage`, `.deb`, `.rpm` and `.tar.gz` |
| macOS (universal) | `.dmg`, unsigned: open it with right click, Open |
| Windows (x64, x86 and arm64) | a per-user `.msi` and a `-portable.zip` for each, unsigned |

Checksums are in `SHA256SUMS`, `SHA256SUMS-macos` and `SHA256SUMS-windows-<arch>`.

## Build and run

You need a stable Rust toolchain (on Linux also `libxkbcommon-x11-0` and `libegl1` to run).

```sh
git clone https://github.com/getnodalia/orbe && cd orbe
cargo run --release -p orbe-studio
cargo xtask ci   # format, lints, tests and layers
```

[`docs/export.md`](docs/export.md) explains exporting a game.

## Project status

| Area | State |
|---|---|
| Engine and editor | Early. Built and tested on Linux; the macOS and Windows builds are made by CI and not yet tried on a machine |
| What is missing | [`docs/parity.md`](docs/parity.md) |
| Export | For Linux, macOS and Windows from any of them, and for the web (checked in Chromium only) |
| App icon | The face of John von Neumann |

## App icon

Nodalia app icons are drawings of historical figures, each suite with its own treatment.
Orbe's is John von Neumann, who gave computers their stored-program architecture and founded game theory. Provenance and licence are in
[`ATTRIBUTION.md`](ATTRIBUTION.md).

## The Nodalia suite

Orbe is one of the applications of [Nodalia](https://getnodalia.com), an independent software
project developed in public by [Daniel Miguel Tejedor](https://danielmigueltejedor.com). It belongs
to the Creator suite, with Lienzo, Pluma, Toma and the other apps for making things.

## License and credits

Orbe is free software under the MIT licence ([`LICENSE.txt`](LICENSE.txt)). Orbe's code base began
as an open-source engine; the notices of everyone whose work is in Orbe are kept in
[`NOTICE`](NOTICE), [`COPYRIGHT.txt`](COPYRIGHT.txt) and [`AUTHORS.md`](AUTHORS.md).
