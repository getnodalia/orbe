# Exporting a game

Maturity: works for Linux, macOS and Windows, from any of them, and for the web; phones are
missing.

## What exists

- **`orbe-export`** packs a project folder into one `Pack` (every file keyed by its `res://` path,
  each with a CRC-32; hidden entries, `target`, `export` and links are left out). The project must
  name a main scene that exists. Reading a pack is bounds-checked and refuses escaping paths,
  duplicates, absurd sizes and damaged contents.
- **Game ▸ Export game** offers a row for each system and packs the project of the open scene with
  that system's player:
  - Linux and Windows: one program. The player's bytes come first, then the pack, then a 16-byte
    trailer. From Windows the one for Linux goes in a zip, which keeps it marked as a program.
  - macOS: an app in a zip, for Intel and Apple silicon. The game sits among the app's resources,
    and Orbe signs the app itself once it is put together, on any system. The signature is ad hoc:
    it says that nothing changed, not who made it.
  - Web: one `.html` page with the player and the game inside.
- **The game's icon.** `icon = "res://icon.png"` in the project (Project settings ▸ Icon) names a PNG,
  JPEG, WebP or SVG picture; one that is not square is centred. `orbe-export` writes it in each size
  a system asks for: in the window, in the Windows program (over the icons its player is built with),
  in the Mac app (`game.icns`) and in the browser's tab. A game that names none shows Orbe's.
- **The players.** The editor's package brings its own system's and the web's. Another system's is
  published with each release (`orbe-<version>-player-<system>.gz`) and is downloaded the first time
  a game is exported for it, checked against the release's `SHA256SUMS`, and kept in the editor's
  settings folder under `players/<version>`.
- **`orbe-player`** runs a game. Its source is the pack carried by its own executable, or a pack
  file, or a project folder given on the command line.

```sh
orbe-player my-game/                        # try a project folder
orbe-player --check my-game/                # load it and report problems, without a window
orbe-player --export my-game/ out/my-game   # a single runnable file for this platform
orbe-player --export my-game/ out/game.html # a web page
orbe-player --export my-game/ out/game.zip macos player-for-macos  # another system, with its player
```

## The web page

The page needs nothing beside it: it opens from the disk with a double click, or from any site that
serves files. It holds the player (WebAssembly, compressed), about 4 MB, and the pack, which takes a
third more than its size because it is written as text (base64).

- It draws with **WebGL 2**, in 2D and in 3D, with the same shaders as the desktop.
  When the browser refuses the graphics card, the processor draws, far slower, and the console says why.
- A 3D game whose frames take too long is drawn coarser until it keeps up, and finer again when
  there is room (`crates/player/src/pace.rs`); so is one on the desktop.
- Keyboard, mouse and gamepads reach the game as they do on the desktop.
- Sound starts with the first click or key: browsers hold it back until then.
- `save` and `load` keep their values in the browser's storage for that site, under the game's name.
- What is wrong with a game is written to the browser's console.

The player's page is made once, by `cargo run -p orbe-page`, and the packages install it next to the
editor (`share/orbe` on Linux, `Resources` in the macOS app, beside `orbe.exe` on Windows). From a
source checkout, run that command before exporting: it needs the `wasm32-unknown-unknown` target.

Checked in headless Chromium with software drawing: pictures, keyboard, mouse, sound and saves. 3D
scenes were also seen running smoothly on a Mac's own graphics card. Not checked: Firefox, phones, a
gamepad in hand; Safari is not known to have been.

## What is not there yet

- Android and iOS, Windows and Linux on ARM.
- A version of the game's own, and an icon on a Linux program's file: Linux keeps none inside a
  program, so only the game's window shows it (some Wayland desktops do not show it either).
- Signing with a developer's certificate: macOS asks for right click ▸ Open the first time a
  downloaded game starts, and Windows for "More info ▸ Run anyway".
- Multiplayer in a web page: a page cannot open TCP connections.
- WebGPU, and touches as anything but a mouse, in a web page.
