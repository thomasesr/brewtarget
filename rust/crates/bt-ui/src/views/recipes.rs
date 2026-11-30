// SPDX-License-Identifier: GPL-3.0-or-later
//
// bt-ui/src/views/recipes.rs is part of Brewtarget, and is copyright the following authors 2026:
//   • The Brewtarget contributors
//
// Brewtarget is free software: you can redistribute it and/or modify it under the terms of the GNU General Public
// License as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later
// version.  See <http://www.gnu.org/licenses/>.
//
// Columns ported from src/qtModels/tableModels/RecipeTableModel.cpp

//! Every recipe there is.
//!
//! The one table whose rows are worth clicking, so it is written out rather than built by the
//! `catalogue!` macro the ingredient tables use.

use std::collections::{BTreeMap, BTreeSet};

use dioxus::prelude::*;

use crate::t;

use super::dialog::{DialogKind, Open};
use super::format::{NOTHING, text};
use super::table::{Cells, Column, Failed, Loading, Search, Sort, SortableHeadings, matching, sorted};
use crate::Client;
use crate::route::Route;

/// A batch size with its unit, or a dash.
fn batch_size(litres: Option<f64>) -> String {
    match litres {
        Some(litres) => format!("{} L", super::format::decimal(litres, 1)),
        None => NOTHING.to_owned(),
    }
}

/// The way to start a recipe, which is the one thing this screen does besides list them.
#[component]
fn NewRecipeLink() -> Element {
    rsx! {
        Open { kind: DialogKind::Recipe { id: None }, route: Route::NewRecipe {}, class: "bt-link bt-primary", {t!("classic-new-recipe")} }
    }
}

#[component]
pub fn Recipes() -> Element {
    let client = use_context::<Client>();
    let refresh = use_signal(|| 0u32);
    // The tree's context menu reports what it has changed through the same counter.
    use_context_provider(|| super::context::TreeRefresh::new(refresh));
    let recipes = use_resource({
        let client = client.clone();
        move || {
            let client = client.clone();
            refresh();
            async move { client.recipe_list().await }
        }
    });

    // A recipe row names its style by key.  The styles are fetched once and looked up, rather
    // than loading each recipe in full just to put a word in a column.
    let styles = use_resource({
        let client = client.clone();
        move || {
            let client = client.clone();
            async move {
                client.styles().await.map(|styles| {
                    styles.into_iter().filter_map(|style| Some((style.id, style.name?))).collect::<BTreeMap<_, _>>()
                })
            }
        }
    });
    let style_names = styles.read_unchecked().clone().and_then(Result::ok).unwrap_or_default();

    // Every row, snapshots included, so the tree's "Snapshots" column can count ancestors.
    let all_rows = use_resource({
        let client = client.clone();
        move || {
            let client = client.clone();
            async move { client.recipe_rows().await.unwrap_or_default() }
        }
    });

    // Where recipes are filed.  The Qt application shows a tree; a column and a filter say the
    // same thing in a list, and a recipe can be in only one folder either way.
    let folders = use_resource({
        let client = use_context::<Client>();
        move || {
            let client = client.clone();
            refresh();
            async move { client.folders("recipe").await.unwrap_or_default() }
        }
    });
    let folder_list: Vec<crate::client::Folder> = folders.read_unchecked().clone().unwrap_or_default();
    let folder_paths: BTreeMap<i32, String> = folder_list.iter().map(|f| (f.id, f.path.clone())).collect();
    let mut folder_filter = use_signal(String::new);
    // List or tree: the list is a searchable table, the tree is the Qt-style folder view.
    let mut tree_view = use_signal(|| false);

    let query = use_signal(String::new);
    let sort = use_signal(|| Option::<Sort>::None);
    let mut selected = use_signal(BTreeSet::<i32>::new);
    let mut confirming = use_signal(|| false);
    let columns = vec![
        Column::text("common-name"),
        Column::text("recipe-brewer"),
        Column::text("kind-style"),
        Column::text("recipe-editor-folder"),
        Column::number("recipes-batch"),
    ];

    match &*recipes.read_unchecked() {
        None => rsx! { Loading {} },
        Some(Err(error)) => rsx! { Failed { message: error.to_string() } },
        Some(Ok(found)) => {
            if tree_view() {
                return rsx! {
                    div { class: "bt-toolbar",
                        NewRecipeLink {}
                        button {
                            r#type: "button",
                            class: "bt-secondary",
                            onclick: move |_| tree_view.set(false),
                            {t!("recipes-list")}
                        }
                    }
                    super::tree::Tree {
                        kind: "recipes",
                        of: super::context::TreeOf::Recipes,
                        columns: super::tree::recipe_columns(),
                        nodes: super::tree::recipe_tree(
                            &folder_list,
                            found,
                            &super::tree::ancestor_counts(&all_rows.read_unchecked().clone().unwrap_or_default()),
                            &style_names,
                        ),
                    }
                };
            }

            let mut rows: Vec<(i32, Cells)> = found
                .iter()
                .filter(|row| !row.deleted.unwrap_or(false))
                .map(|row| {
                    (
                        row.id,
                        vec![
                            // The lock is part of what a recipe is, so it is visible before it
                            // is opened rather than only once the buttons turn out to be gone.
                            match row.locked {
                                Some(true) => format!("🔒 {}", text(row.name.as_deref())),
                                _ => text(row.name.as_deref()),
                            },
                            text(row.brewer.as_deref()),
                            row.style_id
                                .and_then(|id| style_names.get(&id))
                                .map(String::as_str)
                                .unwrap_or(NOTHING)
                                .to_owned(),
                            row.contained_in_folder_id
                                .and_then(|id| folder_paths.get(&id))
                                .map(String::as_str)
                                .unwrap_or(NOTHING)
                                .to_owned(),
                            batch_size(row.batch_size),
                        ],
                    )
                })
                .collect();
            // Alphabetical until asked otherwise, which is how the Qt tree lists them and how
            // anyone looking for one expects to find it.
            rows.sort_by(|left, right| left.1[0].to_lowercase().cmp(&right.1[0].to_lowercase()));

            if rows.is_empty() {
                return rsx! {
                    div { class: "bt-toolbar", NewRecipeLink {} }
                    p { class: "bt-empty", {t!("recipes-no-recipes-yet")} }
                };
            }

            let chosen = folder_filter();
            let in_folder: Vec<(i32, Cells)> = if chosen.is_empty() {
                rows
            } else {
                // A folder's recipes are the ones filed in it or anywhere under it, which is
                // what clicking a branch of the Qt tree shows.
                rows.into_iter()
                    .filter(|(_, cells)| cells[3] == chosen || cells[3].starts_with(&format!("{chosen}/")))
                    .collect()
            };
            let shown = sorted(matching(in_folder, &query()), &columns, sort());

            // A locked recipe cannot be deleted, so it is skipped rather than refused.
            let locked_ids: BTreeSet<i32> =
                found.iter().filter(|row| row.locked.unwrap_or(false)).map(|row| row.id).collect();
            let all_selected = !shown.is_empty() && shown.iter().all(|(id, _)| selected().contains(id));
            let shown_ids: BTreeSet<i32> = shown.iter().map(|(id, _)| *id).collect();

            let toggle_all = move |_| {
                let mut set = selected();
                if all_selected {
                    set.clear();
                } else {
                    set.extend(shown_ids.iter().copied());
                }
                selected.set(set);
            };

            let delete = move |_| {
                if !confirming() {
                    confirming.set(true);
                    return;
                }
                let client = client.clone();
                let ids = selected();
                let locked_ids = locked_ids.clone();
                let mut selected = selected;
                let mut confirming = confirming;
                let mut refresh = refresh;
                spawn(async move {
                    for id in ids {
                        // A locked recipe stays, as it does in the Qt tree.
                        if !locked_ids.contains(&id) {
                            let _ = client.remove_recipe(id).await;
                        }
                    }
                    selected.set(BTreeSet::new());
                    confirming.set(false);
                    refresh += 1;
                });
            };

            rsx! {
                div { class: "bt-toolbar",
                    NewRecipeLink {}
                    button {
                        r#type: "button",
                        class: "bt-secondary",
                        onclick: move |_| tree_view.set(true),
                        {t!("recipes-tree")}
                    }
                    if !folder_paths.is_empty() {
                        select {
                            class: "bt-folder-filter",
                            aria_label: t!("recipe-editor-folder"),
                            value: "{folder_filter()}",
                            onchange: move |event| folder_filter.set(event.value()),
                            option { value: "", {t!("recipes-every-folder")} }
                            for path in folder_paths.values() {
                                option { key: "{path}", value: "{path}", "{path}" }
                            }
                        }
                    }
                    Search { query, label: t!("recipes-search-recipes") }
                    if !selected().is_empty() {
                        if confirming() {
                            span { class: "bt-confirm",
                                {t!("recipes-delete-many", count = selected().len())}
                                button { r#type: "button", class: "bt-danger", onclick: delete, {t!("classic-yes")} }
                                button { r#type: "button", class: "bt-secondary", onclick: move |_| confirming.set(false), {t!("common-no")} }
                            }
                        } else {
                            button { r#type: "button", class: "bt-danger", onclick: delete, {t!("recipes-delete-selected")} }
                        }
                    }
                }
                if shown.is_empty() {
                    p { class: "bt-empty", {t!("recipes-no-recipe-matches-what-you-typed")} }
                }
                div { class: "bt-table-scroll",
                    table { class: "bt-table",
                        thead {
                            SortableHeadings {
                                columns: columns.clone(),
                                sort,
                                trailing: false,
                                selectable: true,
                                all_selected,
                                on_toggle_all: toggle_all,
                            }
                        }
                        tbody {
                            for (id , cells) in shown.iter().cloned() {
                                tr { key: "{id}",
                                    td { class: "bt-cell",
                                        input {
                                            r#type: "checkbox",
                                            checked: selected().contains(&id),
                                            aria_label: t!("recipes-select-recipe", id = id),
                                            onchange: move |_| {
                                                let mut set = selected();
                                                if !set.remove(&id) { set.insert(id); }
                                                selected.set(set);
                                            },
                                        }
                                    }
                                    // The name is a link rather than the whole row being clickable:
                                    // a row that only responds to a click cannot be reached by
                                    // keyboard, and a link can be opened in a new tab.
                                    td { class: "bt-cell",
                                        Link { to: Route::Recipe { id }, class: "bt-link", "{cells[0]}" }
                                    }
                                    td { class: "bt-cell", "{cells[1]}" }
                                    td { class: "bt-cell", "{cells[2]}" }
                                    td { class: "bt-cell", "{cells[3]}" }
                                    td { class: "bt-number", "{cells[4]}" }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}
