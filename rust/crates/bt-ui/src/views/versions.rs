// SPDX-License-Identifier: GPL-3.0-or-later
//
// bt-ui/src/views/versions.rs is part of Brewtarget, and is copyright the following authors 2026:
//   • The Brewtarget contributors
//
// Brewtarget is free software: you can redistribute it and/or modify it under the terms of the GNU General Public
// License as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later
// version.  See <http://www.gnu.org/licenses/>.
//
// Ported from src/tools/AncestorDialog.cpp and the recipe tree's snapshot display.

//! A recipe's version history: the older versions it descends from, and the snapshots cut from
//! it.  The Qt application shows these in the recipe tree and sets the ancestor with a dialog;
//! here they are a plain list and a button.

use bt_model::tables::RecipeRow;
use dioxus::prelude::*;

use crate::t;

use super::format::{NOTHING, text};
use super::table::{Failed, Loading};
use crate::Client;
use crate::route::Route;

/// The versions of a recipe, and the way to cut a new one.
#[component]
pub fn Versions(id: i32) -> Element {
    let client = use_context::<Client>();
    let refresh = use_signal(|| 0u32);
    let mut busy = use_signal(|| false);

    let ancestors = use_resource({
        let client = client.clone();
        move || {
            let client = client.clone();
            refresh();
            async move { client.ancestors(id).await }
        }
    });
    let descendants = use_resource({
        let client = client.clone();
        move || {
            let client = client.clone();
            refresh();
            async move { client.descendants(id).await }
        }
    });

    let take = move |_| {
        let client = client.clone();
        let mut refresh = refresh;
        busy.set(true);
        spawn(async move {
            let _ = client.snapshot(id).await;
            busy.set(false);
            refresh += 1;
        });
    };

    rsx! {
        div { class: "bt-toolbar",
            button { r#type: "button", class: "bt-primary", onclick: take, disabled: busy(),
                {if busy() { t!("versions-taking-a-snapshot") } else { t!("versions-take-a-snapshot") }}
            }
        }
        p { class: "bt-note",
            "A snapshot freezes the recipe as it is now and makes it the previous version of this
             one.  Automatic snapshots do the same when a brewed recipe is first changed."
        }

        h3 { class: "bt-group", {t!("versions-older-versions")} }
        {version_list(ancestors())}

        h3 { class: "bt-group", {t!("versions-newer-versions")} }
        {version_list(descendants())}
    }
}

/// A list of recipes, or a line saying there are none.
fn version_list(rows: Option<Result<Vec<RecipeRow>, crate::ApiError>>) -> Element {
    match rows {
        None => rsx! { Loading {} },
        Some(Err(error)) => rsx! { Failed { message: error.to_string() } },
        Some(Ok(rows)) if rows.is_empty() => rsx! { p { class: "bt-empty", {t!("versions-none")} } },
        Some(Ok(rows)) => rsx! {
            ul { class: "bt-versions",
                for row in rows {
                    li { key: "{row.id}",
                        Link { to: Route::Recipe { id: row.id }, class: "bt-link", "{text(row.name.as_deref())}" }
                        span { class: "bt-quiet", "{row.date.map(|date| date.to_string()).unwrap_or_else(|| NOTHING.to_owned())}" }
                    }
                }
            }
        },
    }
}
