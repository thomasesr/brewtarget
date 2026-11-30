// SPDX-License-Identifier: GPL-3.0-or-later
//
// bt-ui/src/views/catalogue_index.rs is part of Brewtarget, and is copyright the following authors 2026:
//   • The Brewtarget contributors
//
// Brewtarget is free software: you can redistribute it and/or modify it under the terms of the GNU General Public
// License as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later
// version.  See <http://www.gnu.org/licenses/>.

//! The ingredients and profiles, as a list of links.
//!
//! On a phone the ten catalogues live behind this page rather than a sidebar, so picking one is
//! one tap rather than a scroll through a drawer.

use dioxus::prelude::*;

use crate::t;

use super::Which;
use crate::route::Route;

/// Everything a recipe can be made of or refer to.
#[component]
pub fn CatalogueIndex() -> Element {
    rsx! {
        h2 { {t!("catalogue-index-ingredients-profiles")} }
        p { class: "bt-note", {t!("catalogue-index-pick-a-table-to-browse-add-to-or-edit-it")} }
        {group(t!("nav-ingredients"), &[Which::Fermentables, Which::Hops, Which::Miscs, Which::Yeasts, Which::Waters])}
        {group(t!("catalogue-index-profiles"), &[Which::Styles, Which::Equipments, Which::Mashes, Which::Boils, Which::Fermentations])}
    }
}

fn group(title: String, which: &[Which]) -> Element {
    rsx! {
        h3 { class: "bt-group", "{title}" }
        ul { class: "bt-index",
            for entry in which {
                li { key: "{entry}",
                    Link { to: Route::Catalogue { which: *entry }, class: "bt-index-item", "{entry.title()}" }
                }
            }
        }
    }
}
