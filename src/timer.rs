//! `setTimeout` from Rust, for the delays of the page (Stop, LLM, TTS).

use leptos::prelude::window;
use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::*;

/// A pending `setTimeout`. Dropping it does not cancel it: call [`Timeout::cancel`].
pub struct Timeout(i32);

impl Timeout {
    /// Runs `callback` once after `ms` milliseconds.
    pub fn new(ms: u32, callback: impl FnOnce() + 'static) -> Option<Self> {
        let callback = Closure::once_into_js(callback);
        window()
            .set_timeout_with_callback_and_timeout_and_arguments_0(
                callback.unchecked_ref(),
                i32::try_from(ms).unwrap_or(i32::MAX),
            )
            .ok()
            .map(Self)
    }

    /// Cancels the callback if it has not run yet.
    pub fn cancel(self) {
        window().clear_timeout_with_handle(self.0);
    }
}

/// Waits `ms` milliseconds (lets the browser repaint before heavy work).
pub async fn sleep(ms: u32) {
    let promise = js_sys::Promise::new(&mut |resolve, _| {
        let _ = window().set_timeout_with_callback_and_timeout_and_arguments_0(
            &resolve,
            i32::try_from(ms).unwrap_or(i32::MAX),
        );
    });
    let _ = wasm_bindgen_futures::JsFuture::from(promise).await;
}
