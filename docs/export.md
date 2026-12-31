# Exporting a game

Maturity: works for the platform the editor runs on and for the web; phones and the other desktop
platforms are missing.

## What exists

- **`orbe-export`** packs a project folder into one `Pack` (every file keyed by its `res://` path,
  each with a CRC-32; hidden entries, `target`, `export` and links are left out). The project must
  name a main scene that exists. Reading a pack is bounds-checked and refuses escaping paths,
  duplicates, absurd sizes and damaged contents.
- **Game ▸ Export game** packs the project of the open scene and writes one program for the
  platform the editor runs on, using the `orbe-player` that sits beside the editor. The program's
  bytes come first, then the pack, then a 16-byte trailer.
- **Game ▸ Export for the web** writes one `.html` page with the player and the game inside.
- **`orbe-player`** runs a game. Its source is the pack carried by its own executable, or a pack
  file, or a project folder given on the command line.

```sh
orbe-player my-game/                        # try a project folder
orbe-player --check my-game/                # load it and report problems, without a window
orbe-player --export my-game/ out/my-game   # a single runnable file for this platform
orbe-player --export my-game/ out/game.html # a web page
```

## The web page

The page needs nothing beside it: it opens from the disk with a double click, or from any site that
serves files. It holds the player (WebAssembly, compressed), about 4 MB, and the pack, which takes a
third more than its size because it is written as text (base64).

- It draws with **WebGL 2**, in 2D and in 3D, with the same shaders as the desktop.
- Keyboard, mouse and gamepads reach the game as they do on the desktop.
- Sound starts with the first click or key: browsers hold it back until then.
- `save` and `load` keep their values in the browser's storage for that site, under the game's name.
- What is wrong with a game is written to the browser's console.

The player's page is made once, by `cargo run -p orbe-page`, and the packages install it next to the
editor (`share/orbe` on Linux, `Resources` in the macOS app, beside `orbe.exe` on Windows). From a
source checkout, run that command before exporting: it needs the `wasm32-unknown-unknown` target.

Checked in headless Chromium with software drawing: pictures, keyboard, mouse, sound and saves. Not
checked: Firefox, Safari, phones, a real graphics card, a gamepad in hand.

## What is not there yet

- Another desktop platform from the one the editor runs on (each package carries only its own
  player), Android and iOS.
- Multiplayer in a web page: a page cannot open TCP connections.
- WebGPU, and touches as anything but a mouse, in a web page.
