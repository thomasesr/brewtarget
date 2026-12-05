// SPDX-License-Identifier: GPL-3.0-or-later
//
// bt-ui/src/views/about.rs is part of Brewtarget, and is copyright the following authors 2026:
//   • The Brewtarget contributors
//
// Brewtarget is free software: you can redistribute it and/or modify it under the terms of the GNU General Public
// License as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later
// version.  See <http://www.gnu.org/licenses/>.
//
// Replaces the About box in ui/aboutDialog.ui

//! Which build this is.
//!
//! The version number alone is the same on every build, so the commit, the state of the tree
//! and the moment it was compiled are what tell one deployment from another.  They are set by
//! `build.rs` at compile time rather than fetched from the server: the question being answered
//! is which interface the browser is running, which a stale `assets/` would otherwise disguise.

use dioxus::prelude::*;

use crate::t;

const COMMIT: &str = match option_env!("BT_BUILD_COMMIT") {
    Some(value) => value,
    None => "unknown",
};
const DIRTY: &str = match option_env!("BT_BUILD_DIRTY") {
    Some(value) => value,
    None => "false",
};
const BUILT: &str = match option_env!("BT_BUILD_TIME") {
    Some(value) => value,
    None => "unknown",
};
const PROFILE: &str = match option_env!("BT_BUILD_PROFILE") {
    Some(value) => value,
    None => "unknown",
};

#[component]
pub fn About() -> Element {
    let version = env!("CARGO_PKG_VERSION");
    let commit = if DIRTY == "true" { t!("about-commit-dirty", commit = COMMIT) } else { COMMIT.to_owned() };

    rsx! {
        div { class: "bt-about",
            img { class: "bt-about-logo", src: "{super::icon::logo()}", alt: "" }
            p { class: "bt-about-name", "Brewtarget" }
            p { class: "bt-about-version", {t!("about-version", version = version)} }
            dl { class: "bt-about-facts",
                div { dt { {t!("about-build")} } dd { code { "{commit}" } } }
                div { dt { {t!("about-built")} } dd { code { "{BUILT}" } } }
                div { dt { {t!("about-profile")} } dd { code { "{PROFILE}" } } }
            }
            p { class: "bt-note", {t!("about-licence")} }
        }
    }
}
