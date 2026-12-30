# Orbe: instructions for agents

Engineering rules for every Nodalia repository: [getnodalia/foundation](https://github.com/getnodalia/foundation)
([engineering](https://github.com/getnodalia/foundation/blob/main/standards/engineering.md),
[CI](https://github.com/getnodalia/foundation/blob/main/standards/ci.md),
[security](https://github.com/getnodalia/foundation/blob/main/standards/security.md),
[dependencies and licences](https://github.com/getnodalia/foundation/blob/main/standards/dependencies.md),
[release](https://github.com/getnodalia/foundation/blob/main/standards/release.md),
[NDL](https://github.com/getnodalia/foundation/blob/main/standards/ndl.md)).
`CLAUDE.md` imports this file; edit this one only.

## What this is

Orbe is Nodalia's open-source game engine and editor: 2D and 3D, scenes and nodes, its own
scripting language, physics, rendering and export, with an editor drawn in the Nodalia Design
Language (NDL). It is written in Rust, as a Cargo workspace (`crates/`, `xtask/`), with engines of
its own (`docs/adr/0001-rust-engine.md`). Licence: **MIT** (`LICENSE.txt`, `COPYRIGHT.txt`). The
product name is **Orbe** in prose and in the interface. Machine names are lowercase `orbe`: the
binary, the `orbe-player` that runs exported games and the settings folder. The app id is
`dev.danielmiguelt.Orbe`.

Its code base began as an upstream open-source C++ engine, which Orbe's Rust engine replaced; those
authors are credited in `LICENSE.txt`, `COPYRIGHT.txt`, `AUTHORS.md`, `NOTICE` and the About
window, which must stay as they are. Never describe Orbe as a fork or a port in the README, the
website, the interface or the release notes.

## Formats

Orbe's own formats are `.orb` scenes and `project.orb` projects (`.orbe` and `project.orbe`
from earlier versions still open). `orbe-import` reads `.tscn`,
`.tres`, `.scn` and `.res` files made for other engines into Orbe's own and never writes over them.

## Names

`scripts/rebrand.py check` (the **Upstream names** check) fails when a name from the original
engine comes back by hand; `.github/rebrand.toml` lists the rules. A line that has to keep such a
name says `rebrand: keep`. Nothing is merged in from another repository, and there is no sync.

## Build and test

```sh
cargo xtask ci                  # fmt, clippy -D warnings, tests, layers
cargo run -p orbe-studio        # the editor
cargo run -p orbe-player -- --check <project folder>
```

`cargo xtask layers` checks that a crate depends only on lower layers; a new crate needs a row in
`LAYERS` (`xtask/src/main.rs`). Look at UI changes: run the editor (under `xvfb-run` on a machine
with no display) and take a screenshot in light and dark.

## Rules

- **Never crash on input.** Scenes, resources, imported assets, scripts, network packets and
  command-line arguments are hostile: no `unwrap`/`expect`/`panic!`/`unsafe` outside tests, return
  errors and show them. A crash fix lands with a regression test.
- **Tests are the gate.** New behaviour comes with tests; keep the suite green.
- **Licences and assets.** Dependencies are Nodalia's own crates or permissive ones from crates.io,
  inside Foundation's allowlist. Every asset Orbe adds (icon, logo, splash, sound, font) gets a row
  in `ATTRIBUTION.md` in the same change. Fonts are Nodalia's shared ones. The upstream engine's
  logo, icon and splash are not Orbe's: never bring them back.
- **Nodalia Design.** The editor is egui with `nodalia-theme`; colours come from its tokens, the
  accent is `#DDA10A`, no decorative gradients or glows. NDL's round window controls are drawn on
  Linux only unless the person picks the desktop's own; macOS and Windows keep native controls.
  The hamburger menu holds Preferences, Keyboard shortcuts and About; the light and dark choice
  lives only in Preferences. What is done and what is left is in `NODALIA_MIGRATION.md`.
- **Language.** Every string goes through `crates/studio/src/i18n.rs`; nothing a person sees stays
  untranslated.
- **Own libraries.** Nothing depends on another organisation's repository.
- **Version.** Orbe's version is in `ORBE_VERSION`.
- Say honestly how mature each part is; `docs/parity.md` is updated in the same change as a feature.
- Commits: conventional commits (`feat:`, `fix:`, `docs:`, `chore:`). Keep secrets and personal
  details out of the repository, logs and requests.

## CI and releases

- Workflows run on standard GitHub-hosted runners only, actions pinned to a full commit SHA,
  least permissions. Keep CI changes in their own pull request unless a change cannot work without
  them.
- `main` changes only through pull requests. A pull request merges once its required checks pass.
- Releases are automatic. A pull request that sets `ORBE_VERSION` to a release version and adds
  `docs/release-notes/vX.Y.Z.md` (format in that folder's README; the **Release notes are written**
  check runs `scripts/check-release-notes.sh`) releases it when it merges: `release-auto.yml` tags
  the merge through Foundation's `release-tag`, the platform workflows build and attach the
  packages, and Foundation's `release-publish` publishes the release. Nobody pushes a tag by hand.
  Features bump the minor (0.1.0 → 0.2.0); a fix-only release bumps the patch. `main` carries a
  `-dev` version between releases.

## Parity and superiority directive

This repository follows Foundation's [parity and superiority directive](https://github.com/getnodalia/foundation/blob/main/standards/parity-directive.md): a pull request that implements, fixes or validates a feature updates the matching rows of this repository's parity matrix in the same PR ([schema](https://github.com/getnodalia/foundation/blob/main/standards/parity-matrix-schema.md)). The matrix in this repository is the source of truth.
