//! Signing a page in to the server that served it, for every app the same way (from lucem's
//! `web/src/lib.rs`, 0.0.15; dsp-kitchen's page asked with `prompt()`):
//!
//! 1. the code of the link the page was opened with (`#pair=<code>`, a [`PairLink`]), taken out of
//!    the address bar and the history at once;
//! 2. else the token kept from an earlier visit (`localStorage`, `<app>-token`);
//! 3. else (or when the server refuses it: revoked) a code the app asks for ([`Ask`]: its own
//!    form, or [`ask_with_prompt`]), told why the last one did not work, until one does.
//!
//! The new token is kept for the next visit.
//!
//! [`PairLink`]: kitchen_network::pair::PairLink

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use wasm_bindgen::JsValue;

use crate::page::{Hello, PageLink, connect};
use kitchen_network::pair::ServeInfo;

/// Asks the person for a pairing code; given why the last try failed (None the first time).
/// `None`: they gave up.
pub type Ask = Box<dyn FnMut(Option<String>) -> Pin<Box<dyn Future<Output = Option<String>>>>>;

fn get(object: &JsValue, key: &str) -> JsValue {
    js_sys::Reflect::get(object, &key.into()).unwrap_or(JsValue::UNDEFINED)
}

fn method(object: &JsValue, name: &str, args: &[JsValue]) -> Option<JsValue> {
    let f: js_sys::Function = wasm_bindgen::JsCast::dyn_into(get(object, name)).ok()?;
    f.apply(object, &args.iter().collect::<js_sys::Array>()).ok()
}

fn storage() -> Option<JsValue> {
    Some(get(&js_sys::global(), "localStorage")).filter(|s| !s.is_undefined() && !s.is_null())
}

/// Where the token is kept: `<app>-token`.
fn token_key() -> String {
    format!("{}-token", kitchen_network::service().name)
}

/// The token kept from an earlier visit.
pub fn kept_token() -> Option<String> {
    method(&storage()?, "getItem", &[token_key().into()])?.as_string().filter(|t| !t.is_empty())
}

/// Keeps `token` for the next visit.
pub fn keep_token(token: &str) {
    if let Some(s) = storage() {
        let _ = method(&s, "setItem", &[token_key().into(), token.into()]);
    }
}

/// Forgets the kept token (signing out).
pub fn forget_token() {
    if let Some(s) = storage() {
        let _ = method(&s, "removeItem", &[token_key().into()]);
    }
}

/// The code of the link the page was opened with (`#pair=<code>`), taken out of the address bar
/// and the history at once (so it is in neither after this).
pub fn link_code() -> Option<String> {
    let global = js_sys::global();
    let location = get(&global, "location");
    let hash = get(&location, "hash").as_string()?;
    let code = hash.trim_start_matches('#').split('&').find_map(|p| p.strip_prefix("pair="))?.to_string();
    let clean = format!(
        "{}{}",
        get(&location, "pathname").as_string().unwrap_or_default(),
        get(&location, "search").as_string().unwrap_or_default()
    );
    let _ = method(&get(&global, "history"), "replaceState", &[JsValue::NULL, "".into(), clean.into()]);
    (!code.is_empty()).then_some(code)
}

/// A name of this browser's own, for the server's list of paired clients.
pub fn browser_name() -> String {
    format!("browser-{:06x}", (js_sys::Math::random() * f64::from(0xff_ffff)) as u32)
}

/// Asks with the browser's own `prompt()` (an app without a sign-in form of its own).
pub fn ask_with_prompt() -> Ask {
    Box::new(|why: Option<String>| {
        let text = match why {
            Some(why) => format!("Not signed in: {why}\nPairing code (the server's `clients pair` shows one):"),
            None => "Pairing code (the server's `clients pair` shows one):".to_string(),
        };
        let answer = method(&js_sys::global(), "prompt", &[text.into()]).and_then(|a| a.as_string());
        Box::pin(async move { answer.filter(|a| !a.trim().is_empty()) })
    })
}

/// Signs the page in to the server `info` describes (on its main thread): the link's code, the
/// kept token, else codes from `ask` until one works. `webtransport`: try it before Connect.
pub async fn sign_in(info: &ServeInfo, webtransport: bool, mut ask: Ask) -> Result<Arc<PageLink>, String> {
    let with_code = |code: String| Hello::Code { code, name: browser_name() };
    let mut why = None;
    if let Some(code) = link_code() {
        match connect(info, with_code(code), webtransport).await {
            Ok(link) => return Ok(kept(link)),
            Err(e) => why = Some(format!("the link's code did not work ({e})")),
        }
    }
    if let Some(token) = kept_token() {
        match connect(info, Hello::Token(token), webtransport).await {
            Ok(link) => return Ok(kept(link)),
            Err(e) => {
                forget_token();
                why = Some(format!("this browser's sign-in was refused ({e})"));
            }
        }
    }
    loop {
        let code = ask(why.take()).await.ok_or("not signed in")?;
        match connect(info, with_code(code.trim().to_string()), webtransport).await {
            Ok(link) => return Ok(kept(link)),
            Err(e) => why = Some(e),
        }
    }
}

fn kept(link: Arc<PageLink>) -> Arc<PageLink> {
    if let Some(token) = link.new_token() {
        keep_token(token);
    }
    link
}
