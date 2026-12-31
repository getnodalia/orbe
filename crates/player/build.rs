// SPDX-License-Identifier: MIT
//! On Windows, puts Orbe's icon inside the player as bitmaps of the sizes `orbe-export` writes a
//! game's own icon over. A player without them cannot be used to export a game with an icon, so
//! failing to put them in stops the build.

use std::error::Error;
use std::path::Path;

const ICON: &str = "../../misc/logo/hicolor/256x256/apps/dev.danielmiguelt.Orbe.png";

fn main() -> Result<(), Box<dyn Error>> {
    println!("cargo:rerun-if-changed={ICON}");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return Ok(());
    }
    let folder = std::env::var("OUT_DIR")?;
    let folder = Path::new(&folder);
    let ico = orbe_export::Icon::read(&std::fs::read(ICON)?)?.ico();
    let file = folder.join("player.ico");
    std::fs::write(&file, ico)?;
    let script = folder.join("player.rc");
    // The whole path, with its bars doubled as the resource compiler reads them.
    let file = file.display().to_string().replace('\\', "\\\\");
    std::fs::write(&script, format!("1 ICON \"{file}\"\n"))?;
    embed_resource::compile(&script, embed_resource::NONE).manifest_required()?;
    Ok(())
}
