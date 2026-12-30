# Attribution

Assets Orbe adds. Third-party code is in `thirdparty/` and `COPYRIGHT.txt`; the upstream engine's
authors are credited in `NOTICE`.

| Asset | Author | Source | Licence | Use |
|---|---|---|---|---|
| `misc/logo/{logo,logo_outlined,icon_outlined}.*`, `editor/icons/{Godot,GodotFile,GodotMonochrome,Logo,TitleBarLogo}.svg`, `misc/dist/html/logo.svg`, `main/splash.png` | Orbe contributors | original work, drawn by `misc/orbe-art/generate.py` | MIT | Orbe's placeholder mark, wordmark and splash |
| `editor/icons/{TripleBar,2D,3D,Add,Back,Close,DistractionFree,Duplicate,Edit,ExternalLink,Favorites,File,Folder,Forward,Game,Groups,Help,Load,Lock,MenuBar,MoveDown,MoveUp,Pause,Play,PlayCustom,PlayScene,Redo,Reload,Remove,Rename,Save,Script,Search,Stop,ToolMove,ToolRotate,ToolScale,ToolSelect,Tools,Window,Zoom}.svg` | Nodalia contributors | NDL's bold icons from nodalia-design `packages/icons` (`src/icons.mjs`, `src/bold.mjs`), drawn on a 24 px grid and scaled to 16 px | MIT | The editor's header, toolbars and docks |
| `editor/icons/{Node,Node2D,Node3D,Control,Sprite2D,Sprite3D,Camera2D,Camera3D,MeshInstance3D,Label,Button,Timer,Viewport,…}.svg` (158 node and resource type icons) | Nodalia contributors | NDL's bold icons from nodalia-design `packages/icons`, scaled to 16 px and tinted with the node categories' colours (2D `#8da5f3`, 3D `#fc7f7f`, UI `#8eef97`) | MIT | The scene tree, the node-creation dialog and the inspector |
| `misc/logo/icon-portrait-1024.png`, `misc/logo/icon.svg`, `misc/logo/icon.png`, `misc/logo/icon-1024.png` | App icon artwork: John von Neumann (1903–1957): the face in flat shapes; the eyes are the controls of a gamepad. Drawn in code by Nodalia | Nodalia | made with nodalia-design `packages/app-icon` | MIT |
| `misc/logo/hicolor/*`, `main/app_icon.png`, `platform/windows/godot.ico`, `platform/windows/godot_console.ico`, `packaging/macos/Orbe.icns`, `misc/dist/macos_template.app/Contents/Resources/icon.icns`, `misc/dist/macos_tools.app/Contents/Resources/GodotLG.icns`, `platform/android/java/lib/src/main/res/mipmap*/icon*.webp` | App icon at each size: the Colloid application grid for Linux, a full-bleed tile for Windows, Apple's icon grid for macOS, Android launcher icons (legacy, and adaptive with the figure in the background layer and a silhouette as the themed layer) | Orbe contributors | made from the artwork above with nodalia-design `packages/app-icon` | MIT |
| `packaging/macos/dmg/background.{svg,tiff}` | Orbe contributors | original work, drawn by nodalia-design's `tools/dmg-background/draw_background.py` | MIT | the window of the macOS DMG |
| `assets/splash/orbe.jpg`, `main/splash_editor.png` | Thomas Cole, 1833 | *The Titan's Goblet*, [The Metropolitan Museum of Art, object 10499](https://www.metmuseum.org/art/collection/search/10499), SHA-256 `3bd195da9b7bbfdbc1dbcb2a254e3e9bfe5b1e59bf3850d8f13a2f69bb41cfb9` | CC0-1.0 (The Met Open Access; public domain) | the loading banner's picture, cropped and scaled down to 1280 px; `main/splash_editor.png` sets it beside the app icon and the name in Sora (`misc/orbe-art/editor_splash.sh`) |
| The word "Orbe" in those files, as outlines | Sora Project Authors | [Sora](https://github.com/sora-xor/sora-font) (`Sora[wght].ttf` from nodalia-design) | SIL OFL 1.1 | the wordmark |
| `nodalia_arco::UI`, `nodalia_arco::MONO` and the `SCRIPTS*` faces (a dependency, no file here) | Nodalia contributors | nodalia-design `packages/typography/arco` | SIL OFL 1.1 | Nodalia Arco and Arco Mono, the typefaces of the Rust editor's interface |
| `crates/render/src/text.rs` (the glyph table) | Orbe contributors | original work: a 5 by 7 pixel face for printable ASCII, with accents composed from the plain letters | MIT | the text a `Label` draws without a font file |
| `examples/lago-sereno/` | Orbe contributors | original work: a procedural valley, lake and dusk sky built from noise and two shaders, no imported art | MIT | the example project that ships with Orbe |
| `crates/import/tests/data/{t.scn,t.res,g.res,big.scn}` | Orbe contributors | original work: four small files (a scene, a resource, a compressed resource and a compressed scene of 401 nodes) saved by the C++ editor from a generated scene | MIT | tests of the binary importer |
| `crates/audio/tests/data/{mono,stereo}.{ogg,s16}` | Orbe contributors | original work: generated tones and noise, encoded and decoded back with ffmpeg | MIT | tests of the Ogg Vorbis decoder |

Still upstream's and to be replaced before the first release: the macOS document icons in
`misc/dist/macos*` (the packaging in `packaging/macos` does not use them), the Android and Apple embedded splash images and icons.

## Nodalia Arco 1.250, Arco Mono 1.310

Interface typefaces by The Nodalia Project Authors. [Foundation](https://github.com/getnodalia/foundation/tree/0c41421d1a217f16a18f9a32880b49d112cf9420/fonts) supplies the static UI and monospace fonts under SIL OFL 1.1. Include the following licence with redistributed application assets.

Copyright 2026 The Nodalia Project Authors (https://github.com/getnodalia/foundation)

This Font Software is licensed under the SIL Open Font License, Version 1.1.
This license is copied below, and is also available with a FAQ at:
http://scripts.sil.org/OFL

-----------------------------------------------------------
SIL OPEN FONT LICENSE Version 1.1 - 26 February 2007
-----------------------------------------------------------

PREAMBLE
The goals of the Open Font License (OFL) are to stimulate worldwide
development of collaborative font projects, to support the font creation
efforts of academic and linguistic communities, and to provide a free and
open framework in which fonts may be shared and improved in partnership
with others.

The OFL allows the licensed fonts to be used, studied, modified and
redistributed freely as long as they are not sold by themselves. The
fonts, including any derivative works, can be bundled, embedded,
redistributed and/or sold with any software provided that any reserved
names are not used by derivative works. The fonts and derivatives,
however, cannot be released under any other type of license. The
requirement for fonts to remain under this license does not apply
to any document created using the fonts or their derivatives.

DEFINITIONS
"Font Software" refers to the set of files released by the Copyright
Holder(s) under this license and clearly marked as such. This may
include source files, build scripts and documentation.

"Reserved Font Name" refers to any names specified as such after the
copyright statement(s).

"Original Version" refers to the collection of Font Software components as
distributed by the Copyright Holder(s).

"Modified Version" refers to any derivative made by adding to, deleting,
or substituting -- in part or in whole -- any of the components of the
Original Version, by changing formats or by porting the Font Software to a
new environment.

"Author" refers to any designer, engineer, programmer, technical
writer or other person who contributed to the Font Software.

PERMISSION AND CONDITIONS
Permission is hereby granted, free of charge, to any person obtaining
a copy of the Font Software, to use, study, copy, merge, embed, modify,
redistribute, and sell modified and unmodified copies of the Font
Software, subject to the following conditions:

1) Neither the Font Software nor any of its individual components,
in Original or Modified Versions, may be sold by itself.

2) Original or Modified Versions of the Font Software may be bundled,
redistributed and/or sold with any software, provided that each copy
contains the above copyright notice and this license. These can be
included either as stand-alone text files, human-readable headers or
in the appropriate machine-readable metadata fields within text or
binary files as long as those fields can be easily viewed by the user.

3) No Modified Version of the Font Software may use the Reserved Font
Name(s) unless explicit written permission is granted by the corresponding
Copyright Holder. This restriction only applies to the primary font name as
presented to the users.

4) The name(s) of the Copyright Holder(s) or the Author(s) of the Font
Software shall not be used to promote, endorse or advertise any
Modified Version, except to acknowledge the contribution(s) of the
Copyright Holder(s) and the Author(s) or with their explicit written
permission.

5) The Font Software, modified or unmodified, in part or in whole,
must be distributed entirely under this license, and must not be
distributed under any other license. The requirement for fonts to
remain under this license does not apply to any document created
using the Font Software.

TERMINATION
This license becomes null and void if any of the above conditions are
not met.

DISCLAIMER
THE FONT SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND,
EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO ANY WARRANTIES OF
MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT
OF COPYRIGHT, PATENT, TRADEMARK, OR OTHER RIGHT. IN NO EVENT SHALL THE
COPYRIGHT HOLDER BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY,
INCLUDING ANY GENERAL, SPECIAL, INDIRECT, INCIDENTAL, OR CONSEQUENTIAL
DAMAGES, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING
FROM, OUT OF THE USE OR INABILITY TO USE THE FONT SOFTWARE OR FROM
OTHER DEALINGS IN THE FONT SOFTWARE.


## Nodalia Emoji 1.0

Nodalia Emoji 1.0 by The Nodalia Project Authors uses the same SIL OFL 1.1 licence as Arco. The [Nodalia Design adapter](https://github.com/getnodalia/nodalia-design/tree/e115cb22e4e54606663efa1d3e023f11930dbf6b/packages/gtk/crate/fonts/nodalia-emoji) bundles the Foundation colour font. Keep the OFL and Unicode data notices with the distributed fonts.

UNICODE LICENSE V3

COPYRIGHT AND PERMISSION NOTICE

Copyright © 2001-2024 Unicode, Inc.

NOTICE TO USER: Carefully read the following legal agreement. BY
DOWNLOADING, INSTALLING, COPYING OR OTHERWISE USING DATA FILES, AND/OR
SOFTWARE, YOU UNEQUIVOCALLY ACCEPT, AND AGREE TO BE BOUND BY, ALL OF THE
TERMS AND CONDITIONS OF THIS AGREEMENT. IF YOU DO NOT AGREE, DO NOT
DOWNLOAD, INSTALL, COPY, DISTRIBUTE OR USE THE DATA FILES OR SOFTWARE.

Permission is hereby granted, free of charge, to any person obtaining a
copy of data files and any associated documentation (the "Data Files") or
software and any associated documentation (the "Software") to deal in the
Data Files or Software without restriction, including without limitation
the rights to use, copy, modify, merge, publish, distribute, and/or sell
copies of the Data Files or Software, and to permit persons to whom the
Data Files or Software are furnished to do so, provided that either (a)
this copyright and permission notice appear with all copies of the Data
Files or Software, or (b) this copyright and permission notice appear in
associated Documentation.

THE DATA FILES AND SOFTWARE ARE PROVIDED "AS IS", WITHOUT WARRANTY OF ANY
KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF
MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT OF
THIRD PARTY RIGHTS.

IN NO EVENT SHALL THE COPYRIGHT HOLDER OR HOLDERS INCLUDED IN THIS NOTICE
BE LIABLE FOR ANY CLAIM, OR ANY SPECIAL INDIRECT OR CONSEQUENTIAL DAMAGES,
OR ANY DAMAGES WHATSOEVER RESULTING FROM LOSS OF USE, DATA OR PROFITS,
WHETHER IN AN ACTION OF CONTRACT, NEGLIGENCE OR OTHER TORTIOUS ACTION,
ARISING OUT OF OR IN CONNECTION WITH THE USE OR PERFORMANCE OF THE DATA
FILES OR SOFTWARE.

Except as contained in this notice, the name of a copyright holder shall
not be used in advertising or otherwise to promote the sale, use or other
dealings in these Data Files or Software without prior written
authorization of the copyright holder.

SPDX-License-Identifier: Unicode-3.0
