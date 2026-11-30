// SPDX-License-Identifier: GPL-3.0-or-later
//
// bt-ui/src/views/recipe_editor.rs is part of Brewtarget, and is copyright the following authors 2026:
//   • The Brewtarget contributors
//
// Brewtarget is free software: you can redistribute it and/or modify it under the terms of the GNU General Public
// License as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later
// version.  See <http://www.gnu.org/licenses/>.
//
// Ported from MainWindow::newRecipe and the Recipe tab of ui/mainWindow.ui

//! Making a recipe, changing what it says about itself, and throwing it away.
//!
//! The Qt application asks for a name and makes everything else up, then lets the recipe be
//! edited in place on its tab.  A browser has no in-place editing of a heading, so the same
//! fields get a form of their own; what it does with them is what `MainWindow::newRecipe` does.

use bt_model::recipe::{NewRecipe, Recipe};
use bt_model::tables::{BoilRow, RecipeRow};
use dioxus::prelude::*;

use crate::t;

use super::table::{Failed, Loading};
use crate::Client;
use crate::route::Route;

fn parse_number(typed: &str) -> Option<f64> {
    let typed = typed.trim();
    if typed.is_empty() { None } else { typed.parse().ok() }
}

/// A number as it goes into an input box.
fn typed(value: Option<f64>) -> String {
    value.map(|value| format!("{value}")).unwrap_or_default()
}

/// One labelled input, held as text so a half-typed number is a state the form can be in.
#[component]
fn Input(
    label: &'static str,
    field: String,
    on_change: EventHandler<String>,
    r#type: &'static str,
    #[props(default)] disabled: bool,
) -> Element {
    let id = format!("recipe-{}", label.replace(' ', "-").to_lowercase());
    rsx! {
        div { class: "bt-field",
            label { r#for: "{id}", {crate::i18n::message(label)} }
            input {
                id: "{id}",
                r#type,
                step: "any",
                value: "{field}",
                disabled,
                oninput: move |event| on_change.call(event.value()),
            }
        }
    }
}

/// A picker for one of the profiles a recipe refers to, with "none" as a real choice.
#[component]
fn Choice(
    label: &'static str,
    chosen: Option<i32>,
    options: Vec<(i32, String)>,
    on_change: EventHandler<Option<i32>>,
    #[props(default)] disabled: bool,
) -> Element {
    let id = format!("recipe-{}", label.replace(' ', "-").to_lowercase());
    let current = chosen.map(|key| key.to_string()).unwrap_or_default();
    rsx! {
        div { class: "bt-field",
            label { r#for: "{id}", {crate::i18n::message(label)} }
            select {
                id: "{id}",
                value: "{current}",
                disabled,
                onchange: move |event| on_change.call(event.value().parse().ok()),
                option { value: "", "–" }
                for (key, name) in options.iter() {
                    option { key: "{key}", value: "{key}", "{name}" }
                }
            }
        }
    }
}

/// Every equipment profile, as a picker's worth of choices.
fn use_equipment() -> Resource<Vec<(i32, String)>> {
    let client = use_context::<Client>();
    use_resource(move || {
        let client = client.clone();
        async move {
            client
                .equipments()
                .await
                .map(|kits| {
                    kits.into_iter()
                        .filter(|kit| !kit.deleted.unwrap_or(false))
                        .filter_map(|kit| Some((kit.id, kit.name?)))
                        .collect()
                })
                .unwrap_or_default()
        }
    })
}

/// Every style, likewise.
fn use_styles() -> Resource<Vec<(i32, String)>> {
    let client = use_context::<Client>();
    use_resource(move || {
        let client = client.clone();
        async move {
            client
                .styles()
                .await
                .map(|styles| {
                    styles
                        .into_iter()
                        .filter(|style| !style.deleted.unwrap_or(false))
                        .filter_map(|style| Some((style.id, style.name?)))
                        .collect()
                })
                .unwrap_or_default()
        }
    })
}

/// Starting a recipe.
///
/// Ported from `MainWindow::newRecipe`, which asks only for a name and fills the rest in.  The
/// defaults are offered here rather than hidden, because the volumes are the first thing most
/// brewers change, and a recipe is not much use at somebody else's batch size.
#[component]
pub fn New(#[props(default)] on_done: Option<EventHandler<()>>) -> Element {
    let navigator = use_navigator();
    let client = use_context::<Client>();
    let equipment = use_equipment();
    let kits = equipment.read_unchecked().clone().unwrap_or_default();

    let blank = NewRecipe::named("");
    let mut name = use_signal(String::new);
    let mut batch_size_l = use_signal(|| typed(Some(blank.batch_size_l)));
    let mut efficiency_pct = use_signal(|| typed(Some(blank.efficiency_pct)));
    let mut pre_boil_size_l = use_signal(|| typed(Some(blank.pre_boil_size_l)));
    let mut boil_time_mins = use_signal(|| typed(Some(blank.boil_time_mins)));
    let mut equipment_id = use_signal(|| Option::<i32>::None);
    let mut problem = use_signal(|| Option::<String>::None);
    let mut saving = use_signal(|| false);

    let save = move |event: FormEvent| {
        event.prevent_default();
        let client = client.clone();
        if name().trim().is_empty() {
            problem.set(Some(t!("recipe-editor-needs-a-name").to_owned()));
            return;
        }
        let blank = NewRecipe::named("");
        let new = NewRecipe {
            name: name().trim().to_owned(),
            batch_size_l: parse_number(&batch_size_l()).unwrap_or(blank.batch_size_l),
            efficiency_pct: parse_number(&efficiency_pct()).unwrap_or(blank.efficiency_pct),
            pre_boil_size_l: parse_number(&pre_boil_size_l()).unwrap_or(blank.pre_boil_size_l),
            boil_time_mins: parse_number(&boil_time_mins()).unwrap_or(blank.boil_time_mins),
            equipment_id: equipment_id(),
        };

        problem.set(None);
        saving.set(true);
        spawn(async move {
            match client.new_recipe(&new).await {
                // Straight to the new recipe, which is where the Qt application leaves you.
                Ok(recipe) => {
                    navigator.push(Route::Recipe { id: recipe.id() });
                    if let Some(done) = on_done {
                        done.call(());
                    }
                }
                Err(error) => {
                    saving.set(false);
                    problem.set(Some(error.to_string()));
                }
            }
        });
    };

    rsx! {
        if on_done.is_none() {
            Link { to: Route::Recipes {}, class: "bt-link bt-back", {t!("back-to-recipes")} }
            h2 { {t!("classic-new-recipe")} }
        }
        form { class: "bt-editor", onsubmit: save,
            if let Some(message) = problem() {
                p { class: "bt-error", role: "alert", "{message}" }
            }
            div { class: "bt-fields",
                Input {
                    label: "common-name",
                    field: name(),
                    r#type: "text",
                    on_change: move |v| name.set(v),
                }
                Choice {
                    label: "recipe-equipment",
                    chosen: equipment_id(),
                    options: kits.clone(),
                    on_change: move |key| equipment_id.set(key),
                }
                Input {
                    label: "recipe-editor-batch-size-l",
                    field: batch_size_l(),
                    r#type: "number",
                    on_change: move |v| batch_size_l.set(v),
                }
                Input {
                    label: "recipe-editor-pre-boil-size-l",
                    field: pre_boil_size_l(),
                    r#type: "number",
                    on_change: move |v| pre_boil_size_l.set(v),
                }
                Input {
                    label: "recipe-editor-efficiency",
                    field: efficiency_pct(),
                    r#type: "number",
                    on_change: move |v| efficiency_pct.set(v),
                }
                Input {
                    label: "recipe-editor-boil-time-min",
                    field: boil_time_mins(),
                    r#type: "number",
                    on_change: move |v| boil_time_mins.set(v),
                }
            }
            // Said plainly, because it is the one surprise here: choosing a kit overrides the
            // two volumes above with the kit's own, which is what the Qt application does.
            if equipment_id().is_some() {
                p { class: "bt-note",
                    {t!("recipe-editor-the-equipment-s-own-batch-and-pre-boil-volumes-are-used-where-it-states-them")}
                }
            }
            div { class: "bt-actions",
                button {
                    r#type: "submit",
                    class: "bt-primary",
                    disabled: saving(),
                    if saving() {
                        {t!("recipe-editor-creating")}
                    } else {
                        {t!("recipe-editor-create-recipe")}
                    }
                }
                button {
                    r#type: "button",
                    class: "bt-secondary",
                    onclick: move |_| {
                        match on_done {
                            Some(done) => done.call(()),
                            None => {
                                navigator.push(Route::Recipes {});
                            }
                        }
                    },
                    {t!("brewlog-cancel")}
                }
            }
        }
    }
}

/// Changing what a recipe says about itself.
///
/// The fields the Recipe tab of `ui/mainWindow.ui` puts above the ingredients.  What goes *into*
/// the recipe is edited on its own tabs; this is the recipe's own description.
#[component]
pub fn Edit(id: i32, #[props(default)] on_done: Option<EventHandler<()>>) -> Element {
    let client = use_context::<Client>();
    let recipe = use_resource(move || {
        let client = client.clone();
        async move { client.recipe(id).await }
    });

    match &*recipe.read_unchecked() {
        None => rsx! {
            Loading {}
        },
        Some(Err(error)) => rsx! {
            Failed { message: error.to_string() }
        },
        Some(Ok(recipe)) => rsx! {
            Editing { recipe: recipe.clone(), on_done }
        },
    }
}

#[component]
fn Editing(recipe: Recipe, #[props(default)] on_done: Option<EventHandler<()>>) -> Element {
    let navigator = use_navigator();
    let client = use_context::<Client>();
    let id = recipe.id();
    let kits = use_equipment().read_unchecked().clone().unwrap_or_default();
    let styles = use_styles().read_unchecked().clone().unwrap_or_default();

    let row = recipe.row.clone();
    let boil = recipe.boil.as_ref().map(|(boil, _)| boil.clone());

    let mut name = use_signal(|| row.name.clone().unwrap_or_default());
    let mut brewer = use_signal(|| row.brewer.clone().unwrap_or_default());
    let mut batch_size = use_signal(|| typed(row.batch_size));
    let mut efficiency = use_signal(|| typed(row.efficiency));
    let mut pre_boil_size = use_signal(|| typed(boil.as_ref().and_then(|boil| boil.pre_boil_size_l)));
    let mut style_id = use_signal(|| row.style_id);
    let mut equipment_id = use_signal(|| row.equipment_id);
    let mut notes = use_signal(|| row.notes.clone().unwrap_or_default());
    let mut problem = use_signal(|| Option::<String>::None);
    let mut saving = use_signal(|| false);
    // Deleting a recipe takes its brew logs with it, so it asks first.
    let mut confirming = use_signal(|| false);
    //
    // `MainWindow::lockRecipe` disables the style, the equipment, the batch size and the
    // efficiency, and stops the recipe being deleted.  It deliberately leaves the name alone --
    // "if you are defining an inheritance tree, you may want to remove strings from the
    // ancestral names" -- and so does this.
    //
    let locked = recipe.is_locked();

    // Where it is filed.  Typed as a path rather than chosen from a list, because filing
    // something somewhere new is the same act as filing it somewhere that exists -- which is
    // what `ensurePath` does in the C++.  The existing paths are offered as suggestions.
    let folders = use_resource({
        let client = client.clone();
        move || {
            let client = client.clone();
            async move { client.folders("recipe").await.unwrap_or_default() }
        }
    });
    let known = folders.read_unchecked().clone().unwrap_or_default();
    let mut folder = use_signal(|| {
        row.contained_in_folder_id
            .and_then(|id| known.iter().find(|folder| folder.id == id))
            .map(|folder| folder.path.clone())
            .unwrap_or_default()
    });

    let save = {
        let client = client.clone();
        let row = row.clone();
        let boil = boil.clone();
        move |event: FormEvent| {
            event.prevent_default();
            let client = client.clone();
            if name().trim().is_empty() {
                problem.set(Some(t!("recipe-editor-needs-a-name").to_owned()));
                return;
            }
            let wanted_folder = folder().trim().to_owned();
            let changed = RecipeRow {
                name: Some(name().trim().to_owned()),
                brewer: (!brewer().trim().is_empty()).then(|| brewer().trim().to_owned()),
                batch_size: parse_number(&batch_size()),
                efficiency: parse_number(&efficiency()),
                style_id: style_id(),
                equipment_id: equipment_id(),
                notes: (!notes().trim().is_empty()).then(|| notes().clone()),
                ..row.clone()
            };
            // The pre-boil volume belongs to the boil rather than to the recipe, so it is a
            // second request.  Only made when there is a boil and the figure has changed.
            let boil = boil.clone().and_then(|boil| {
                let wanted = parse_number(&pre_boil_size());
                (boil.pre_boil_size_l != wanted).then_some(BoilRow { pre_boil_size_l: wanted, ..boil })
            });

            problem.set(None);
            saving.set(true);
            spawn(async move {
                // The folder has to exist before the recipe can point at it, and making one is
                // the same call as finding one, so this is always safe to ask for.
                let mut changed = changed;
                match wanted_folder.as_str() {
                    "" => changed.contained_in_folder_id = None,
                    path => match client.ensure_folder("recipe", path).await {
                        Ok(folder) => changed.contained_in_folder_id = Some(folder.id),
                        Err(error) => {
                            saving.set(false);
                            problem.set(Some(error.to_string()));
                            return;
                        }
                    },
                }
                if let Err(error) = client.update_recipe(id, &changed).await {
                    saving.set(false);
                    problem.set(Some(error.to_string()));
                    return;
                }
                if let Some(boil) = boil
                    && let Err(error) = client.update_boil(boil.id, &boil).await
                {
                    saving.set(false);
                    problem.set(Some(error.to_string()));
                    return;
                }
                navigator.push(Route::Recipe { id });
                if let Some(done) = on_done {
                    done.call(());
                }
            });
        }
    };

    let remove = move |_| {
        let client = client.clone();
        saving.set(true);
        spawn(async move {
            match client.remove_recipe(id).await {
                Ok(()) => {
                    navigator.push(Route::Recipes {});
                    if let Some(done) = on_done {
                        done.call(());
                    }
                }
                Err(error) => {
                    saving.set(false);
                    confirming.set(false);
                    problem.set(Some(error.to_string()));
                }
            }
        });
    };

    rsx! {
        if on_done.is_none() {
            Link { to: Route::Recipe { id }, class: "bt-link bt-back", {t!("back-to-recipe")} }
            h2 { {t!("recipe-edit")} }
        }
        form { class: "bt-editor", onsubmit: save,
            if let Some(message) = problem() {
                p { class: "bt-error", role: "alert", "{message}" }
            }
            div { class: "bt-fields",
                Input {
                    label: "common-name",
                    field: name(),
                    r#type: "text",
                    on_change: move |v| name.set(v),
                }
                Input {
                    label: "recipe-brewer",
                    field: brewer(),
                    r#type: "text",
                    on_change: move |v| brewer.set(v),
                }
                Choice {
                    label: "recipe-style",
                    chosen: style_id(),
                    options: styles.clone(),
                    disabled: locked,
                    on_change: move |key| style_id.set(key),
                }
                Choice {
                    label: "recipe-equipment",
                    chosen: equipment_id(),
                    options: kits.clone(),
                    disabled: locked,
                    on_change: move |key| equipment_id.set(key),
                }
                div { class: "bt-field",
                    label { r#for: "recipe-folder", {t!("recipe-editor-folder")} }
                    input {
                        id: "recipe-folder",
                        r#type: "text",
                        list: "recipe-folders",
                        placeholder: t!("recipe-editor-ales-bitters"),
                        value: "{folder()}",
                        oninput: move |event| folder.set(event.value()),
                    }
                    datalist { id: "recipe-folders",
                        for known in known.iter() {
                            option { key: "{known.id}", value: "{known.path}" }
                        }
                    }
                }
                Input {
                    label: "recipe-editor-batch-size-l",
                    field: batch_size(),
                    r#type: "number",
                    disabled: locked,
                    on_change: move |v| batch_size.set(v),
                }
                if boil.is_some() {
                    Input {
                        label: "recipe-editor-pre-boil-size-l",
                        field: pre_boil_size(),
                        r#type: "number",
                        on_change: move |v| pre_boil_size.set(v),
                    }
                }
                Input {
                    label: "recipe-editor-efficiency",
                    field: efficiency(),
                    r#type: "number",
                    disabled: locked,
                    on_change: move |v| efficiency.set(v),
                }
            }
            div { class: "bt-field bt-wide",
                label { r#for: "recipe-notes", {t!("extras-notes")} }
                textarea {
                    id: "recipe-notes",
                    rows: "4",
                    value: "{notes()}",
                    oninput: move |event| notes.set(event.value()),
                }
            }
            div { class: "bt-actions",
                button {
                    r#type: "submit",
                    class: "bt-primary",
                    disabled: saving(),
                    if saving() {
                        {t!("recipe-saving")}
                    } else {
                        {t!("options-save")}
                    }
                }
                button {
                    r#type: "button",
                    class: "bt-secondary",
                    onclick: move |_| {
                        match on_done {
                            Some(done) => done.call(()),
                            None => {
                                navigator.push(Route::Recipe { id });
                            }
                        }
                    },
                    {t!("brewlog-cancel")}
                }
                if locked {
                    // "locked recipes cannot be deleted"
                } else if confirming() {
                    span { class: "bt-confirm",
                        {t!("recipe-editor-delete-this-recipe-its-ingredients-and-its-brew-logs")}
                        button {
                            r#type: "button",
                            class: "bt-danger",
                            disabled: saving(),
                            onclick: remove,
                            {t!("common-delete")}
                        }
                        button {
                            r#type: "button",
                            class: "bt-secondary",
                            onclick: move |_| confirming.set(false),
                            {t!("recipe-editor-keep-it")}
                        }
                    }
                } else {
                    button {
                        r#type: "button",
                        class: "bt-danger bt-push",
                        disabled: saving(),
                        onclick: move |_| confirming.set(true),
                        {t!("recipe-editor-delete-recipe")}
                    }
                }
            }
        }
    }
}
