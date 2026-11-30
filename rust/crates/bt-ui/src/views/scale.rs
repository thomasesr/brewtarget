// SPDX-License-Identifier: GPL-3.0-or-later
//
// bt-ui/src/views/scale.rs is part of Brewtarget, and is copyright the following authors 2026:
//   • The Brewtarget contributors
//
// Brewtarget is free software: you can redistribute it and/or modify it under the terms of the GNU General Public
// License as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later
// version.  See <http://www.gnu.org/licenses/>.
//
// Ported from src/tools/ScaleRecipeTool.cpp

//! Scaling a recipe to a new batch size or efficiency.
//!
//! Ported from `ScaleRecipeTool::scale`.  The Qt tool scales to the batch size of a chosen
//! equipment profile; this scales straight to a batch size and efficiency, which is the same
//! arithmetic with the destination said directly.  Volumes and masses scale together, and only
//! fermentables whose sugar has to come out of the mash respond to a change of efficiency.

use bt_calc::recipe::is_existing_sugar_type;
use bt_model::recipe::Recipe;
use dioxus::prelude::*;

use crate::t;
use serde::Serialize;
use serde_json::{Map, Value};

use super::format::number;
use super::table::{Failed, Loading};
use crate::Client;
use crate::route::Route;

/// A row as the columns the server expects it under.
fn to_map<Row: Serialize>(row: &Row) -> Map<String, Value> {
    serde_json::to_value(row).ok().and_then(|value| value.as_object().cloned()).unwrap_or_default()
}

#[component]
pub fn Scale(id: i32) -> Element {
    let client = use_context::<Client>();
    let recipe = use_resource({
        let client = client.clone();
        move || {
            let client = client.clone();
            async move { client.recipe(id).await }
        }
    });

    match &*recipe.read_unchecked() {
        None => rsx! { Loading {} },
        Some(Err(error)) => rsx! { Failed { message: error.to_string() } },
        // Scaling rewrites every addition, which is the whole of what a lock forbids.
        Some(Ok(recipe)) if recipe.is_locked() => rsx! { super::recipe::LockedNotice { id } },
        Some(Ok(recipe)) => rsx! { ScaleForm { id, recipe: recipe.clone() } },
    }
}

#[component]
fn ScaleForm(id: i32, recipe: Recipe) -> Element {
    let client = use_context::<Client>();
    let navigator = use_navigator();

    let mut batch = use_signal(|| number(recipe.row.batch_size, 1));
    let mut efficiency = use_signal(|| number(recipe.row.efficiency, 1));
    let mut problem = use_signal(|| Option::<String>::None);
    let mut saving = use_signal(|| false);

    let scale = {
        let (client, recipe) = (client.clone(), recipe.clone());
        move |event: FormEvent| {
            event.prevent_default();

            // Fresh copies for each invocation, so the handler can be called more than once.
            let client = client.clone();
            let recipe = recipe.clone();

            let Some(new_batch) = batch().trim().parse::<f64>().ok().filter(|value| *value > 0.0) else {
                problem.set(Some("batch size is not a number".to_owned()));
                return;
            };
            let Some(new_efficiency) = efficiency().trim().parse::<f64>().ok().filter(|value| *value > 0.0) else {
                problem.set(Some("efficiency is not a number".to_owned()));
                return;
            };
            let Some(current_batch) = recipe.row.batch_size.filter(|value| *value > 0.0) else {
                problem.set(Some("this recipe records no batch size to scale from".to_owned()));
                return;
            };

            let volume_ratio = new_batch / current_batch;
            let old_efficiency = recipe.row.efficiency.unwrap_or(0.0);
            let efficiency_ratio = if old_efficiency > 0.0 { old_efficiency / new_efficiency } else { 1.0 };

            problem.set(None);
            saving.set(true);
            spawn(async move {
                let mut failure = None;

                // Fermentables whose sugar is already in the ingredient (an extract, honey) are
                // not affected by mash efficiency; everything else is.  `isExistingSugar`.
                for addition in &recipe.fermentables {
                    let is_sugar = addition
                        .ingredient
                        .as_ref()
                        .and_then(|ingredient| ingredient.ftype().ok())
                        .map(is_existing_sugar_type)
                        .unwrap_or(false);
                    let factor = if is_sugar { volume_ratio } else { volume_ratio * efficiency_ratio };
                    if let Some(quantity) = addition.addition.quantity {
                        let mut row = addition.addition.clone();
                        row.quantity = Some(quantity * factor);
                        failure = write(&client, "fermentable_in_recipe", &row).await;
                        if failure.is_some() {
                            break;
                        }
                    }
                }

                // Hops and miscs scale with the volume, and nothing else.
                for addition in &recipe.hops {
                    if failure.is_some() {
                        break;
                    }
                    if let Some(quantity) = addition.addition.quantity {
                        let mut row = addition.addition.clone();
                        row.quantity = Some(quantity * volume_ratio);
                        failure = write(&client, "hop_in_recipe", &row).await;
                    }
                }
                for addition in &recipe.miscs {
                    if failure.is_some() {
                        break;
                    }
                    if let Some(quantity) = addition.addition.quantity {
                        let mut row = addition.addition.clone();
                        row.quantity = Some(quantity * volume_ratio);
                        failure = write(&client, "misc_in_recipe", &row).await;
                    }
                }

                // Mash temperatures do not scale, so the schedule's amounts are cleared for the
                // mash wizard to work out again, as the C++ does.
                if let Some((_, steps)) = &recipe.mash {
                    for step in steps {
                        if failure.is_some() {
                            break;
                        }
                        let mut row = step.clone();
                        row.amount_l = Some(0.0);
                        failure = write(&client, "mash_step", &row).await;
                    }
                }

                if failure.is_none() {
                    let mut row = recipe.row.clone();
                    row.batch_size = Some(new_batch);
                    row.efficiency = Some(new_efficiency);
                    failure = write(&client, "recipe", &row).await;
                }

                saving.set(false);
                match failure {
                    Some(error) => problem.set(Some(error)),
                    None => {
                        navigator.push(Route::Recipe { id });
                    }
                }
            });
        }
    };

    rsx! {
        Link { to: Route::Recipe { id }, class: "bt-link bt-back", {t!("back-to-recipe")} }
        h2 { {t!("recipe-scale")} }
        form { class: "bt-editor", onsubmit: scale,
            if let Some(message) = problem() {
                p { class: "bt-error", role: "alert", "{message}" }
            }
            p { class: "bt-note",
                "Scales every addition to a new batch size and efficiency.  Volumes and masses move
                 together; only the fermentables that rely on the mash respond to efficiency.  The
                 mash schedule's amounts are cleared, because mash temperatures do not scale."
            }
            div { class: "bt-fields",
                div { class: "bt-field",
                    label { r#for: "scale-batch", {t!("scale-new-batch-size-l")} }
                    input {
                        id: "scale-batch",
                        r#type: "number",
                        step: "any",
                        value: "{batch()}",
                        oninput: move |event| batch.set(event.value()),
                    }
                }
                div { class: "bt-field",
                    label { r#for: "scale-efficiency", {t!("scale-new-efficiency")} }
                    input {
                        id: "scale-efficiency",
                        r#type: "number",
                        step: "any",
                        value: "{efficiency()}",
                        oninput: move |event| efficiency.set(event.value()),
                    }
                }
            }
            div { class: "bt-actions",
                button { r#type: "submit", class: "bt-primary", disabled: saving(),
                    {if saving() { t!("scale-scaling") } else { t!("options-scale") }}
                }
                button {
                    r#type: "button",
                    class: "bt-secondary",
                    onclick: move |_| {
                        navigator.push(Route::Recipe { id });
                    },
                    {t!("brewlog-cancel")}
                }
            }
        }
    }
}

/// Put a row back, turning a refusal into the message to show.
async fn write(client: &Client, table: &str, row: &impl Serialize) -> Option<String> {
    let Some(id) = serde_json::to_value(row).ok().and_then(|value| value.get("id").and_then(Value::as_i64)) else {
        return Some(format!("{table} row has no key"));
    };
    match client.put_row(table, i32::try_from(id).unwrap_or_default(), &to_map(row)).await {
        Ok(_) => None,
        Err(error) => Some(error.to_string()),
    }
}
