// SPDX-License-Identifier: GPL-3.0-or-later
//
// bt-ui/src/views/print.rs is part of Brewtarget, and is copyright the following authors 2026:
//   • The Brewtarget contributors
//
// Brewtarget is free software: you can redistribute it and/or modify it under the terms of the GNU General Public
// License as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later
// version.  See <http://www.gnu.org/licenses/>.
//
// Ported from src/PrintAndPreviewDialog.cpp

//! The whole recipe on one page, for printing.
//!
//! The Qt application prints the recipe through `PrintAndPreviewDialog`; here the browser is the
//! print dialog, and this page is the document it prints -- every ingredient and step, with no
//! tabs to switch between.

use bt_calc::recipe::boil_time_mins;
use bt_model::recipe::Recipe;
use dioxus::prelude::*;

use crate::t;

use super::format::{number, percent, text};
use super::table::{Failed, Loading};
use super::{additions, rulers, steps};
use crate::Client;
use crate::route::Route;

/// Ask the browser to print the page.
pub fn print_page() {
    #[cfg(target_arch = "wasm32")]
    {
        if let Some(window) = web_sys::window() {
            let _ = window.print();
        }
    }
}

#[component]
pub fn PrintRecipe(id: i32) -> Element {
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
        Some(Ok(recipe)) => rsx! { Page { id, recipe: recipe.clone() } },
    }
}

#[component]
fn Page(id: i32, recipe: Recipe) -> Element {
    // The sheet is a document, so the tables below it leave out their add, edit and remove
    // actions.  Those actions reach for the recipe screen's `Refresh` handle; one attached to
    // nothing is provided as well, so that a control added to those tables later cannot bring the
    // page down by asking for a context that only the recipe screen has.
    use_context_provider(|| super::ReadOnly);
    let nothing = use_signal(|| 0u32);
    use_context_provider(|| super::recipe::Refresh::detached(nothing));

    let figures = bt_calc::recipe::calculate_recipe(&recipe, Default::default(), Default::default());

    let instructions = instructions(&recipe);

    rsx! {
        div { class: "bt-print-toolbar",
            Link { to: Route::Recipe { id }, class: "bt-link", {t!("back-to-recipe")} }
            button { r#type: "button", class: "bt-primary", onclick: |_| print_page(), {t!("common-print")} }
        }

        header { class: "bt-print-header",
            h1 { "{text(recipe.row.name.as_deref())}" }
            dl { class: "bt-facts",
                Fact { label: "recipe-style", value: text(recipe.style.as_ref().and_then(|style| style.name.as_deref())) }
                Fact { label: "recipe-brewer", value: text(recipe.row.brewer.as_deref()) }
                Fact { label: "print-batch-size", value: litres(recipe.row.batch_size) }
                Fact { label: "figure-boil-time", value: minutes(boil_time_mins(&recipe)) }
                Fact { label: "recipe-efficiency", value: percent(recipe.row.efficiency) }
            }
        }

        rulers::Rulers { recipe: recipe.clone(), figures: figures.clone() }

        h3 { class: "bt-group", {t!("kind-fermentables")} }
        additions::Fermentables { recipe: recipe.clone() }
        h3 { class: "bt-group", {t!("kind-hops")} }
        additions::Hops { recipe: recipe.clone(), figures: figures.clone() }
        h3 { class: "bt-group", {t!("kind-miscs")} }
        additions::Miscs { recipe: recipe.clone() }
        h3 { class: "bt-group", {t!("kind-yeast")} }
        additions::Yeasts { recipe: recipe.clone() }

        h3 { class: "bt-group", {t!("recipe-tab-mash")} }
        steps::MashSteps { recipe: recipe.clone() }
        h3 { class: "bt-group", {t!("recipe-tab-boil")} }
        steps::BoilSteps { recipe: recipe.clone() }
        h3 { class: "bt-group", {t!("recipe-tab-fermentation")} }
        steps::FermentationSteps { recipe: recipe.clone() }

        if let Some(notes) = recipe.row.notes.as_deref().filter(|notes| !notes.trim().is_empty()) {
            h3 { class: "bt-group", {t!("extras-notes")} }
            p { class: "bt-prose", "{notes}" }
        }

        if !instructions.is_empty() {
            h3 { class: "bt-group", {t!("print-instructions")} }
            ol { class: "bt-steps",
                for step in instructions {
                    li {
                        strong { "{step.name}" }
                        p { class: "bt-prose", "{step.directions}" }
                    }
                }
            }
        }
    }
}

fn instructions(recipe: &Recipe) -> Vec<bt_calc::instructions::Instruction> {
    let stored: Vec<bt_calc::instructions::Instruction> = recipe
        .instructions
        .iter()
        .filter(|step| !step.deleted.unwrap_or(false))
        .map(|step| bt_calc::instructions::Instruction {
            step_number: step.step_number.unwrap_or_default(),
            name: step.name.clone().unwrap_or_default(),
            directions: step.directions.clone().unwrap_or_default(),
            interval_mins: step.interval_mins.unwrap_or(0.0),
        })
        .collect();
    if stored.is_empty() { bt_calc::instructions::generate(recipe) } else { stored }
}

#[component]
fn Fact(label: &'static str, value: String) -> Element {
    rsx! {
        div { class: "bt-fact",
            dt { {crate::i18n::message(label)} }
            dd { "{value}" }
        }
    }
}

fn litres(value: Option<f64>) -> String {
    match value {
        Some(value) => format!("{} L", number(Some(value), 1)),
        None => super::format::NOTHING.to_owned(),
    }
}

fn minutes(value: f64) -> String {
    format!("{} min", super::format::decimal(value, 0))
}
