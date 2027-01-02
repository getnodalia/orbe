// SPDX-License-Identifier: MIT
//! The player in a web page, the one `orbe-export` writes: the page carries the game's pack, and
//! this reads it, runs it on the page's canvas and keeps its saves in the browser.

use crate::play::Player;
use crate::Content;
use eframe::egui_wgpu::{wgpu, WgpuSetup};
use orbe_export::page::{CANVAS, GAME, STATUS};
use orbe_gpu::Renderer;
use orbe_math::Vec2;
use orbe_runtime::Store;
use orbe_screen::Screen;
use std::cell::Cell;
use wasm_bindgen::closure::Closure;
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

thread_local! {
    /// How far the mouse has gone since it was last asked, while the page holds it.
    static MOVED: Cell<Vec2> = const { Cell::new(Vec2::ZERO) };
    /// Whether the page is to fill the screen and does not yet.
    static FILLS: Cell<bool> = const { Cell::new(false) };
    /// Whether the page is told of every movement, and whether the game wanted the mouse last.
    static LISTENS: Cell<(bool, bool)> = const { Cell::new((false, false)) };
}

/// Holds the pointer while the game wants it captured, and says how far the mouse went; `None`
/// while the page does not hold it. A browser gives the pointer only after a click, and the player
/// takes it back with Escape, so it is asked for again at each click.
pub(crate) fn moved(captured: bool, clicked: bool) -> Option<Vec2> {
    let document = web_sys::window().and_then(|w| w.document())?;
    let holds = document.pointer_lock_element().is_some();
    let (listens, wanted) = LISTENS.get();
    LISTENS.set((listens || captured, captured));
    if !captured {
        if holds {
            document.exit_pointer_lock();
        }
        return None;
    }
    if !listens {
        let heard = Closure::<dyn Fn(web_sys::MouseEvent)>::new(|e: web_sys::MouseEvent| {
            let held = web_sys::window().and_then(|w| w.document());
            if held.is_some_and(|d| d.pointer_lock_element().is_some()) {
                let by = Vec2::new(e.movement_x() as f32, e.movement_y() as f32);
                MOVED.set(MOVED.get() + by);
            }
        });
        let listening = heard.as_ref().unchecked_ref();
        if let Err(e) = document.add_event_listener_with_callback("mousemove", listening) {
            web_sys::console::warn_1(&e);
        }
        // It is there for as long as the page is.
        heard.forget();
    }
    if !holds && (clicked || !wanted) {
        if let Some(canvas) = document.get_element_by_id(CANVAS) {
            canvas.request_pointer_lock();
        }
    }
    let by = MOVED.replace(Vec2::ZERO);
    holds.then_some(by)
}

/// Has the page fill the screen or not when `asked`, and says whether it does. A browser lets it
/// only after a click or a key, so what it did not let waits for the next one.
pub(crate) fn fill_screen(asked: Option<bool>, clicked: bool) -> bool {
    let Some(document) = web_sys::window().and_then(|w| w.document()) else {
        return false;
    };
    let full = document.fullscreen_element().is_some();
    let waits = asked.unwrap_or(FILLS.get() && !full);
    FILLS.set(waits);
    if asked == Some(false) && full {
        document.exit_fullscreen();
    }
    if waits && !full && (clicked || asked.is_some()) {
        if let Some(canvas) = document.get_element_by_id(CANVAS) {
            // The browser says no to the console on its own.
            if let Err(e) = canvas.request_fullscreen() {
                web_sys::console::warn_1(&e);
            }
        }
    }
    full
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
