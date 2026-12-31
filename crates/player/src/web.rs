// SPDX-License-Identifier: MIT
//! The player in a web page, the one `orbe-export` writes: the page carries the game's pack, and
//! this reads it, runs it on the page's canvas and keeps its saves in the browser.

use crate::play::Player;
use crate::Content;
use eframe::egui_wgpu::{wgpu, WgpuSetup};
use orbe_export::page::{CANVAS, GAME, STATUS};
use orbe_gpu::Renderer;
use orbe_runtime::Store;
use orbe_screen::Screen;
use wasm_bindgen::{JsCast, JsValue};
use web_sys::{Document, HtmlCanvasElement};

/// Runs the page's game, or says in the page why it cannot.
pub fn start() {
    wasm_bindgen_futures::spawn_local(async {
        let Some(document) = web_sys::window().and_then(|w| w.document()) else {
            return;
        };
        match run(&document).await {
            Ok(()) => {
                if let Some(status) = document.get_element_by_id(STATUS) {
                    status.remove();
                }
            }
            Err(message) => {
                web_sys::console::error_1(&JsValue::from_str(&message));
                if let Some(status) = document.get_element_by_id(STATUS) {
                    status.set_text_content(Some(&message));
                    let _ = status.set_attribute("data-failed", "");
                }
            }
        }
    });
}

async fn run(document: &Document) -> Result<(), String> {
    let carried = document
        .get_element_by_id(GAME)
        .ok_or("this page carries no game")?;
    let pack = orbe_export::page::read(&carried.text_content().unwrap_or_default())
        .map_err(|e| e.to_string())?;
    // It is as large as the game, and it has been read.
    carried.remove();
    let content = Content::from_pack(&pack)?;
    drop(pack);
    for problem in content.problems.iter().chain(&content.script_problems()) {
        web_sys::console::warn_1(&JsValue::from_str(problem));
    }
    let canvas = document
        .get_element_by_id(CANVAS)
        .and_then(|c| c.dyn_into::<HtmlCanvasElement>().ok())
        .ok_or("this page has nothing to draw on")?;
    let mut options = eframe::WebOptions {
        renderer: eframe::Renderer::Wgpu,
        ..Default::default()
    };
    // WebGL is in every browser and it is the one these pictures are checked with.
    if let WgpuSetup::CreateNew(setup) = &mut options.wgpu_options.wgpu_setup {
        setup.instance_descriptor.backends = wgpu::Backends::GL;
    }
    eframe::WebRunner::new()
        .start(
            canvas,
            options,
            Box::new(move |cc| {
                let screen = Screen::new(Renderer::Gpu, cc.wgpu_render_state.clone());
                Ok(Box::new(Player::new(Ok(content), screen)))
            }),
        )
        .await
        .map_err(|e| {
            let said = String::from(js_sys::Error::from(e).message());
            format!("this browser cannot draw the game: {said}")
        })
}

/// The browser's language, such as `es-ES`, or nothing.
pub(crate) fn language() -> String {
    web_sys::window()
        .and_then(|w| w.navigator().language())
        .unwrap_or_default()
}

/// A game's saves in the browser's storage for the site, each name under the game's own.
pub(crate) struct Shelf {
    prefix: String,
}

impl Shelf {
    pub(crate) fn new(game: &str) -> Shelf {
        let game: String = game.chars().take(64).collect();
        Shelf {
            prefix: format!("orbe/{game}/"),
        }
    }

    fn storage(&self) -> Result<web_sys::Storage, String> {
        web_sys::window()
            .and_then(|w| w.local_storage().ok().flatten())
            .ok_or_else(|| "the browser keeps nothing for this page".to_string())
    }
}

fn why(error: JsValue) -> String {
    String::from(js_sys::Error::from(error).message())
}

impl Store for Shelf {
    fn read(&self, name: &str) -> Result<Option<String>, String> {
        self.storage()?
            .get_item(&format!("{}{name}", self.prefix))
            .map_err(why)
    }

    fn write(&mut self, name: &str, text: &str) -> Result<(), String> {
        self.storage()?
            .set_item(&format!("{}{name}", self.prefix), text)
            .map_err(why)
    }

    fn remove(&mut self, name: &str) -> Result<(), String> {
        self.storage()?
            .remove_item(&format!("{}{name}", self.prefix))
            .map_err(why)
    }
}
