# Orbe: Nodalia migration

What is done and what is left to make Orbe a Nodalia app like the others.

## Done

- Own repository `getnodalia/orbe`, MIT. The notices of the original authors stay where the licence
  requires them.
- Identity: name, binary `orbe`, app id `dev.danielmiguelt.Orbe`, desktop entry, website
  <https://getnodalia.com/orbe>, John von Neumann as the icon.
- Its own engine and editor in Rust (ADR 0001); the C++ tree was removed.
- Creator Home on a plain launch, recent scenes, separate preference pages and integrated
  desktop controls. Native desktop validation is pending.
- NDL interface: islands, hamburger menu, shared About, NDL window controls on Linux only, light
  and dark, the menus over D-Bus on Linux.
- Packages for Linux, macOS and Windows built by CI; Nodalia Launcher and the website carry Orbe.

## Left

- The gaps in `docs/parity.md`, above all export to other systems, the renderer and trying gamepads
  on Windows and macOS.
- Try the macOS and Windows builds on real machines.
- New screenshots of the Rust editor for the website and the README.
- A Liquid Glass icon for macOS 26.
