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
    let late = Closure::once_into_js(move || stop.abort());
    let wait = i32::try_from(request.patience().as_millis()).unwrap_or(i32::MAX);
    let timer =
        window.set_timeout_with_callback_and_timeout_and_arguments_0(late.unchecked_ref(), wait)?;
    let reply = read(&window, request, &options).await;
    window.clear_timeout_with_handle(timer);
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
    let bytes = js_sys::Uint8Array::new(&JsFuture::from(response.array_buffer()?).await?);
    if u64::from(bytes.length()) > most {
        return Err(too_large());
    }
    Ok(Reply {
        ok: true,
        code: response.status(),
        body: String::from_utf8_lossy(&bytes.to_vec()).into_owned(),
    })
}
