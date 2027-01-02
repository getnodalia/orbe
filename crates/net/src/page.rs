// SPDX-License-Identifier: MIT
//! Web requests made by a page. The browser decides whether a game may talk to another site: the
//! site has to allow it.

use crate::http::{Reply, Request};
use std::sync::mpsc::Sender;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;
use web_sys::{AbortController, Headers, RequestInit, RequestRedirect, Response};

/// Makes the request beside the game.
pub(crate) fn run(id: u64, request: Request, send: Sender<(u64, Reply)>) -> Result<(), String> {
    wasm_bindgen_futures::spawn_local(async move {
        let reply = ask(&request).await.unwrap_or_else(|why| Reply {
            ok: false,
            code: 0,
            body: String::from(js_sys::Error::from(why).message()),
        });
        // Nobody waits for it once the game is over.
        let _ = send.send((id, reply));
    });
    Ok(())
}

async fn ask(request: &Request) -> Result<Reply, JsValue> {
    let window = web_sys::window().ok_or_else(|| js_sys::Error::new("there is no page"))?;
    let options = RequestInit::new();
    options.set_method(request.verb());
    // A browser follows them all or none.
    options.set_redirect(if request.redirects == 0 {
        RequestRedirect::Manual
    } else {
        RequestRedirect::Follow
    });
    let headers = Headers::new()?;
    if request.is_plain_json() {
        headers.append("content-type", "application/json")?;
    }
    for (name, value) in &request.headers {
        headers.append(name, value)?;
    }
    options.set_headers(&headers);
    if let Some(body) = &request.body {
        options.set_body(&JsValue::from_str(body));
    }
    let stop = AbortController::new()?;
    options.set_signal(Some(&stop.signal()));
    let late_stop = stop.clone();
    let late = Closure::once(move || late_stop.abort());
    let wait = i32::try_from(request.patience().as_millis()).unwrap_or(i32::MAX);
    let callback = late.as_ref().unchecked_ref();
    let timer = window.set_timeout_with_callback_and_timeout_and_arguments_0(callback, wait)?;
    let reply = read(&window, request, &options).await;
    window.clear_timeout_with_handle(timer);
    if reply.is_err() {
        stop.abort();
    }
    reply
}

async fn read(
    window: &web_sys::Window,
    request: &Request,
    options: &RequestInit,
) -> Result<Reply, JsValue> {
    let answer = JsFuture::from(window.fetch_with_str_and_init(&request.url, options)).await?;
    let response: Response = answer.dyn_into()?;
    let most = request.most();
    let too_large = || JsValue::from(js_sys::Error::new("the reply is too large"));
    let said = response.headers().get("content-length")?;
    if said
        .and_then(|n| n.parse::<u64>().ok())
        .is_some_and(|n| n > most)
    {
        return Err(too_large());
    }
    // The browser decodes compressed streams. A header alone cannot bound the decoded bytes.
    let mut bytes = Vec::new();
    if let Some(stream) = response.body() {
        let reader = stream
            .get_reader()
            .dyn_into::<web_sys::ReadableStreamDefaultReader>()?;
        loop {
            let item = JsFuture::from(reader.read()).await?;
            if js_sys::Reflect::get(&item, &"done".into())?.is_truthy() {
                break;
            }
            let value = js_sys::Reflect::get(&item, &"value".into())?;
            let chunk = value.dyn_into::<js_sys::Uint8Array>()?;
            if !crate::http::fits(bytes.len(), chunk.length(), most) {
                return Err(too_large());
            }
            bytes.extend_from_slice(&chunk.to_vec());
        }
        reader.release_lock();
    }
    Ok(Reply {
        ok: true,
        code: response.status(),
        body: String::from_utf8_lossy(&bytes).into_owned(),
    })
}
