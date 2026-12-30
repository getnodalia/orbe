# Exporting a game

Phase R8 of the Rust engine (`docs/adr/0001-rust-engine.md`). Maturity: first slice. It packs a
game and runs it; it does not yet cover every platform, sound or the editor's menu.

## What exists

- **`orbe-export`** packs a project folder into one `Pack` (every file keyed by its `res://` path,
  each with a CRC-32; hidden entries, `target`, `export` and links are left out). The project must
  name a main scene that exists. Reading a pack is bounds-checked and refuses escaping paths,
  duplicates, absurd sizes and damaged contents.
- A pack can be **carried by a program**: the program's bytes, the pack, then a 16-byte trailer. A
  game is therefore one file.
- **Game ▸ Export game** in the editor packs the project of the open scene and writes one file
  for the platform the editor runs on, using the `orbe-player` that sits beside the editor.
- **`orbe-player`** runs a game. Its source is the pack carried by its own executable, or a pack
  file, or a project folder given on the command line.

```sh
orbe-player my-game/                      # try a project folder
orbe-player --check my-game/              # load it and report problems, without a window
orbe-player --export my-game/ out/my-game # a single runnable file for this platform
```

## What is not there yet

- Sound outside Linux: the player plays the game's WAV sounds from its pack through `orbe-speaker`,
  which has an output on Linux only (it pipes the mix to `paplay` or `aplay`); on macOS and Windows
  the game runs silent.
- Other platforms: `--export` copies the player it runs as, so it exports for the platform you are
  on. Exporting for another one needs that platform's player build; the release workflows will ship
  them (`Target` in `orbe-export` names the three); today each package carries only its own.
- Web.
- Only `.orb` scenes (and `.orbe` ones from earlier versions), PNG images, WAV sounds and TrueType/OpenType fonts (a `Label`'s `font`) are read
  by the engine; nothing else is packed specially.
