// SPDX-License-Identifier: GPL-3.0-or-later
//
// bt-ui/src/theme.rs is part of Brewtarget, and is copyright the following authors 2026:
//   • The Brewtarget contributors
//
// Brewtarget is free software: you can redistribute it and/or modify it under the terms of the GNU General Public
// License as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later
// version.  See <http://www.gnu.org/licenses/>.

//! The look of the interface.
//!
//! The *theme* (`modern` or `classic`, the widget styling), the *mode* (`system`, `light` or
//! `dark`, the palette) and the *scale* (how large the classic frame is drawn, for a screen the
//! Qt application's fixed sizes do not suit) are **per-computer**, kept in the `bt_appearance`
//! cookie and applied by the browser.  The *language* and the *decimal separator* are
//! **per-account**, read from `bt_auth` over `/api/preferences`; this module reads both and
//! wires the setters to where each one belongs.  The theme and mode are applied as `data-theme`
//! and `data-mode` attributes on the document root; the scale is a `--bt-scale` custom property
//! on it.  The stylesheet keys off all three.

use dioxus::prelude::*;

use crate::t;
use serde_json::json;

use crate::Client;
use crate::route::Route;

/// The theme choice, shared between the header's toggle and the options screen.
#[derive(Clone, Copy)]
pub struct ThemeState {
    pub theme: Signal<String>,
    pub mode: Signal<String>,
    pub scale: Signal<f64>,
    pub language: Signal<String>,
    pub separator: Signal<String>,
}

/// What the scale may be set to.  Below this the hit targets stop being usable; above it the
/// classic frame no longer fits a laptop screen.
pub const MIN_SCALE: f64 = 0.7;
pub const MAX_SCALE: f64 = 2.0;

impl ThemeState {
    pub fn theme(&self) -> String {
        self.theme.read().clone()
    }

    pub fn mode(&self) -> String {
        self.mode.read().clone()
    }

    /// The scale as it is actually drawn: the classic frame honours it, the modern one is
    /// responsive already and is left at 1.
    pub fn scale(&self) -> f64 {
        if self.theme() == "classic" { (*self.scale.read()).clamp(MIN_SCALE, MAX_SCALE) } else { 1.0 }
    }

    /// The mode the page is actually showing: the explicit choice, or the OS's where it is
    /// `system`.
    pub fn effective(&self) -> &'static str {
        match self.mode().as_str() {
            "light" => "light",
            "dark" => "dark",
            _ => {
                if system_prefers_dark() {
                    "dark"
                } else {
                    "light"
                }
            }
        }
    }

    pub fn set_theme(&self, client: &Client, value: &str) {
        let mut theme = self.theme;
        theme.set(value.to_owned());
        write_appearance_cookie(&self.theme(), &self.mode(), *self.scale.read());
        let _ = client;
    }

    pub fn set_scale(&self, client: &Client, value: f64) {
        let value = value.clamp(MIN_SCALE, MAX_SCALE);
        let mut scale = self.scale;
        scale.set(value);
        write_appearance_cookie(&self.theme(), &self.mode(), value);
        let _ = client;
    }

    pub fn language(&self) -> String {
        self.language.read().clone()
    }

    /// Read the interface in another language, from now on and straight away.
    pub fn set_language(&self, client: &Client, value: &str) {
        let mut language = self.language;
        language.set(value.to_owned());
        let resolved = crate::i18n::resolve(value);
        crate::i18n::set_language(resolved);
        // A language carries a way of writing figures with it, which the brewer may have
        // overridden; either way it is settled here rather than left to the browser.
        crate::i18n::set_separator(&self.separator(), resolved);
        persist(client, "language", value);
    }

    pub fn separator(&self) -> String {
        self.separator.read().clone()
    }

    /// Say how figures are written: `language`, `point` or `comma`.
    pub fn set_separator(&self, client: &Client, value: &str) {
        let mut separator = self.separator;
        separator.set(value.to_owned());
        crate::i18n::set_separator(value, crate::i18n::resolve(&self.language()));
        persist(client, "decimal_separator", value);
    }

    pub fn set_mode(&self, client: &Client, value: &str) {
        let mut mode = self.mode;
        mode.set(value.to_owned());
        write_appearance_cookie(&self.theme(), value, *self.scale.read());
        let _ = client;
    }

    /// Flip light to dark or dark to light, resolving `system` against the OS first.
    pub fn toggle_mode(&self, client: &Client) {
        let next = if self.effective() == "dark" { "light" } else { "dark" };
        self.set_mode(client, next);
    }
}

/// Whether the OS would choose a dark theme.
fn system_prefers_dark() -> bool {
    #[cfg(target_arch = "wasm32")]
    {
        web_sys::window()
            .and_then(|window| window.match_media("(prefers-color-scheme: dark)").ok().flatten())
            .map(|list| list.matches())
            .unwrap_or(false)
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        false
    }
}

/// Write one preference, keeping the rest.
///
/// The one field is sent and the server merges it.  Reading the whole lot here and sending it
/// back changed would lose whatever another screen had written in between -- which is how the
/// chosen language used to revert on its own.
fn persist(client: &Client, key: &str, value: &str) {
    amend(client, key, json!(value));
}

/// Send one named choice to the server.
fn amend(client: &Client, key: &str, value: serde_json::Value) {
    let client = client.clone();
    let mut changes = serde_json::Map::new();
    changes.insert(key.to_owned(), value);
    spawn(async move {
        let _ = client.amend_preferences(&changes).await;
    });
}

/// Appearance cookie name. NOT `bt_session`. Per-computer; not sent for auth.
pub const APPEARANCE_COOKIE: &str = "bt_appearance";

/// (`theme`,`mode`,`scale`) read from `document.cookie`. wasm32 only; defaults otherwise.
fn read_appearance_cookie() -> (String, String, f64) {
    #[cfg(target_arch = "wasm32")]
    if let Some(window) = web_sys::window()
        && let Some(document) = window.document()
        && let Ok(cookie_val) = js_sys::Reflect::get(document.as_ref(), &wasm_bindgen::JsValue::from_str("cookie"))
        && let Some(cookies) = cookie_val.as_string()
    {
        for part in cookies.split(';') {
            let part = part.trim();
            if let Some(rest) = part.strip_prefix(&format!("{APPEARANCE_COOKIE}=")) {
                let raw = js_sys::decode_uri_component(rest)
                    .ok()
                    .and_then(|s| s.as_string())
                    .unwrap_or_else(|| rest.to_owned());
                if let Ok(serde_json::Value::Object(map)) = serde_json::from_str::<serde_json::Value>(&raw) {
                    return (
                        map.get("theme").and_then(serde_json::Value::as_str).unwrap_or("modern").to_owned(),
                        map.get("mode").and_then(serde_json::Value::as_str).unwrap_or("system").to_owned(),
                        map.get("scale").and_then(serde_json::Value::as_f64).unwrap_or(1.0).clamp(MIN_SCALE, MAX_SCALE),
                    );
                }
            }
        }
    }
    ("modern".to_owned(), "system".to_owned(), 1.0)
}

/// Write `bt_appearance`. `SameSite=Lax; Path=/; Max-Age=...[; Secure]` like the session cookie;
/// NOT `HttpOnly` because the browser itself must read/apply appearance; not a secret; not auth.
fn write_appearance_cookie(theme: &str, mode: &str, scale: f64) {
    #[cfg(target_arch = "wasm32")]
    if let Some(window) = web_sys::window()
        && let Some(document) = window.document()
    {
        let value = serde_json::json!({ "theme": theme, "mode": mode, "scale": scale }).to_string();
        let encoded = js_sys::encode_uri_component(&value);
        let secure = if window.location().protocol().ok().as_deref() == Some("https:") { "; Secure" } else { "" };
        let cookie = format!("{APPEARANCE_COOKIE}={encoded}; SameSite=Lax; Path=/; Max-Age=31536000{secure}");
        let _ = js_sys::Reflect::set(
            document.as_ref(),
            &wasm_bindgen::JsValue::from_str("cookie"),
            &wasm_bindgen::JsValue::from_str(&cookie),
        );
    }
    #[cfg(not(target_arch = "wasm32"))]
    let _ = (theme, mode, scale);
}

/// Put the choice on the document root.  `system` leaves the mode attribute off, so the
/// stylesheet's `prefers-color-scheme` block is what decides.
fn apply(theme: &str, mode: &str, scale: f64) {
    #[cfg(target_arch = "wasm32")]
    {
        if let Some(root) =
            web_sys::window().and_then(|window| window.document()).and_then(|document| document.document_element())
        {
            let _ = root.set_attribute("data-theme", theme);
            if mode == "system" {
                let _ = root.remove_attribute("data-mode");
            } else {
                let _ = root.set_attribute("data-mode", mode);
            }
            let _ = root.set_attribute("style", &format!("--bt-scale: {scale}"));
        }
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let _ = (theme, mode, scale);
    }
}

/// The button in the header that flips light to dark and back.
#[component]
pub fn ModeToggle() -> Element {
    let client = use_context::<Client>();
    let state = use_context::<ThemeState>();
    let dark = state.effective() == "dark";

    rsx! {
        button {
            r#type: "button",
            class: "bt-icon",
            aria_label: if dark { t!("theme-switch-to-light-mode") } else { t!("theme-switch-to-dark-mode") },
            title: if dark { t!("theme-switch-to-light-mode") } else { t!("theme-switch-to-dark-mode") },
            onclick: move |_| state.toggle_mode(&client),
            if dark { "☀" } else { "☾" }
        }
    }
}

/// Fetch the brewer's choice, apply it to the page, and hand it to the interface.
#[component]
pub fn ThemeProvider() -> Element {
    let client = use_context::<Client>();
    // Only once somebody is signed in.  Preferences are a brewer's own, so asking for them
    // before there is a brewer is a request that deserves the refusal it gets -- and this is
    // re-run when the session changes, so signing in brings the choices with it.
    let session = crate::views::session::Session(use_context::<Signal<crate::views::session::SessionState>>());
    let prefs = use_resource({
        let client = client.clone();
        move || {
            let client = client.clone();
            let open = session.get().open();
            async move { if open { client.preferences().await } else { Ok(Default::default()) } }
        }
    });

    let mut theme = use_signal(|| "modern".to_owned());
    let mut mode = use_signal(|| "system".to_owned());
    let mut scale = use_signal(|| 1.0f64);
    let mut language = use_signal(|| "system".to_owned());
    let mut separator = use_signal(|| "language".to_owned());

    // Appearance (`theme`/`mode`/`scale`) is a PER-COMPUTER cookie, NOT server `bt_auth`.
    // `language`/`decimal_separator` are per-user in `bt_auth` (`/api/preferences`).
    let saved = read_appearance_cookie();
    use_effect(move || {
        theme.set(saved.0.clone());
        mode.set(saved.1.clone());
        scale.set(saved.2);
    });
    use_effect(move || {
        if let Some(Ok(prefs)) = &*prefs.read_unchecked() {
            language.set(prefs.get("language").and_then(serde_json::Value::as_str).unwrap_or("system").to_owned());
            separator.set(
                prefs.get("decimal_separator").and_then(serde_json::Value::as_str).unwrap_or("language").to_owned(),
            );
        }
    });

    // Reading the catalogue is what every label does, so setting it redraws the interface.
    use_effect(move || {
        let resolved = crate::i18n::resolve(&language());
        crate::i18n::set_language(resolved);
        crate::i18n::set_separator(&separator(), resolved);
    });

    use_effect(move || {
        // The modern frame is responsive and is always drawn at its own size.
        apply(&theme(), &mode(), if theme() == "classic" { scale() } else { 1.0 });
    });

    use_context_provider(|| ThemeState { theme, mode, scale, language, separator });

    rsx! { Router::<Route> {} }
}
