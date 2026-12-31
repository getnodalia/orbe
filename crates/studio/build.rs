// SPDX-License-Identifier: MIT
//! On Windows, puts Orbe's icon inside the program: Explorer and the shortcuts show it.

fn main() {
    println!("cargo:rerun-if-changed=orbe.rc");
    println!("cargo:rerun-if-changed=../../packaging/windows/orbe.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        if let Err(e) = embed_resource::compile("orbe.rc", embed_resource::NONE).manifest_optional()
        {
            println!("cargo:warning=the icon was not embedded: {e}");
        }
    }
}
