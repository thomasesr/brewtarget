// SPDX-License-Identifier: GPL-3.0-or-later
//
// bt-ui/src/route.rs is part of Brewtarget, and is copyright the following authors 2026:
//   • The Brewtarget contributors
//
// Brewtarget is free software: you can redistribute it and/or modify it under the terms of the GNU General Public
// License as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later
// version.  See <http://www.gnu.org/licenses/>.

//! Where everything is.
//!
//! A desktop application does not need addresses, which is why the Qt version has none.  A page
//! does: a recipe someone is looking at should survive being reloaded, be sendable to someone
//! else, and come back when the Back button is pressed.
//!
//! Every screen is reachable by its own path, so the interface has no navigation state of its
//! own -- the address *is* the state.

use dioxus::prelude::*;

use crate::t;

use crate::views;

/// Every screen, and the address it lives at.
#[derive(Debug, Clone, PartialEq, Eq, Routable)]
#[rustfmt::skip]
pub enum Route {
    #[layout(views::Shell)]
        #[route("/")]
        Home {},
        #[route("/recipes")]
        Recipes {},
        #[route("/recipes/new")]
        NewRecipe {},
        #[route("/recipes/:id")]
        Recipe { id: i32 },
        #[route("/recipes/:id/edit")]
        EditRecipe { id: i32 },
        #[route("/recipes/:id/scale")]
        Scale { id: i32 },
        #[route("/recipes/:id/og-correction")]
        OgCorrection { id: i32 },
        #[route("/recipes/:id/print")]
        PrintRecipe { id: i32 },
        #[route("/recipes/:id/brewlog")]
        NewBrewLog { id: i32 },
        #[route("/recipes/:id/brewlog/:log")]
        EditBrewLog { id: i32, log: i32 },
        #[route("/recipes/:recipe/add/:kind")]
        AddToRecipe { recipe: i32, kind: views::Addable },
        #[route("/recipes/:recipe/:kind/:id")]
        EditAddition { recipe: i32, kind: views::Addable, id: i32 },
        #[route("/recipes/:recipe/steps/:kind/new")]
        NewStep { recipe: i32, kind: views::steps::StepKind },
        #[route("/recipes/:recipe/steps/:kind/:id")]
        EditStep { recipe: i32, kind: views::steps::StepKind, id: i32 },
        #[route("/options")]
        Options {},
        #[route("/account")]
        Account {},
        #[route("/library")]
        Library {},
        #[route("/accounts")]
        Accounts {},
        #[route("/audit")]
        Audit {},
        #[route("/inventory")]
        Inventory {},
        #[route("/inventory/:kind/buy")]
        Buy { kind: views::stock::StockKind },
        #[route("/inventory/:kind/buy/:ingredient")]
        BuyFor { kind: views::stock::StockKind, ingredient: i32 },
        #[route("/inventory/:kind/use/:purchase")]
        Use { kind: views::stock::StockKind, purchase: i32 },
        #[route("/tools/:tool")]
        Tools { tool: views::tools::Tool },
        #[route("/timers")]
        Timers {},
        #[route("/transfer")]
        Transfer {},
        #[route("/catalogue/:which")]
        Catalogue { which: views::Which },
        #[route("/ingredients")]
        Ingredients {},
        #[route("/tools")]
        ToolsIndex {},
        #[route("/catalogue/:which/new")]
        NewEntry { which: views::Which },
        #[route("/catalogue/:which/:id")]
        EditEntry { which: views::Which, id: i32 },
    // Anything else is a mistyped or outdated address, which is worth saying rather than
    // showing an empty screen.
    #[route("/:..segments")]
    Missing { segments: Vec<String> },
}

/// The address someone arrives at with nothing more specific in mind.
#[component]
pub fn Home() -> Element {
    rsx! { views::recipes::Recipes {} }
}

#[component]
pub fn Recipes() -> Element {
    rsx! { views::recipes::Recipes {} }
}

#[component]
pub fn Account() -> Element {
    rsx! { views::account::Account {} }
}

#[component]
pub fn Library() -> Element {
    rsx! { views::library::Library {} }
}

#[component]
pub fn Accounts() -> Element {
    rsx! { views::accounts_admin::Accounts {} }
}

#[component]
pub fn Audit() -> Element {
    rsx! { views::audit::Audit {} }
}

#[component]
pub fn Recipe(id: i32) -> Element {
    rsx! { views::recipe::RecipeView { id } }
}

#[component]
pub fn Scale(id: i32) -> Element {
    rsx! { views::scale::Scale { id } }
}

#[component]
pub fn OgCorrection(id: i32) -> Element {
    rsx! { views::og_correction::OgCorrection { id } }
}

#[component]
pub fn PrintRecipe(id: i32) -> Element {
    rsx! { views::print::PrintRecipe { id } }
}

#[component]
pub fn NewRecipe() -> Element {
    rsx! { views::recipe_editor::New {} }
}

#[component]
pub fn EditRecipe(id: i32) -> Element {
    rsx! { views::recipe_editor::Edit { id } }
}

#[component]
pub fn NewStep(recipe: i32, kind: views::steps::StepKind) -> Element {
    rsx! { views::steps::StepEditor { recipe, kind, editing: views::editor::Editing::New } }
}

#[component]
pub fn EditStep(recipe: i32, kind: views::steps::StepKind, id: i32) -> Element {
    rsx! { views::steps::StepEditor { recipe, kind, editing: views::editor::Editing::Existing(id) } }
}

#[component]
pub fn NewBrewLog(id: i32) -> Element {
    rsx! { views::brewlog::BrewLogEditor { id, log: None } }
}

#[component]
pub fn EditBrewLog(id: i32, log: i32) -> Element {
    rsx! { views::brewlog::BrewLogEditor { id, log: Some(log) } }
}

#[component]
pub fn Catalogue(which: views::Which) -> Element {
    rsx! { views::catalogues::Catalogue { which } }
}

#[component]
pub fn Ingredients() -> Element {
    rsx! { views::catalogue_index::CatalogueIndex {} }
}

#[component]
pub fn ToolsIndex() -> Element {
    rsx! { views::tools_index::ToolsIndex {} }
}

#[component]
pub fn AddToRecipe(recipe: i32, kind: views::Addable) -> Element {
    rsx! { views::additions::AdditionEditor { recipe, kind, editing: views::editor::Editing::New } }
}

#[component]
pub fn EditAddition(recipe: i32, kind: views::Addable, id: i32) -> Element {
    rsx! {
        views::additions::AdditionEditor { recipe, kind, editing: views::editor::Editing::Existing(id) }
    }
}

#[component]
pub fn Options() -> Element {
    rsx! { views::options::Options {} }
}

#[component]
pub fn Inventory() -> Element {
    rsx! { views::inventory::Inventory {} }
}

#[component]
pub fn Buy(kind: views::stock::StockKind) -> Element {
    rsx! { views::stock::Purchase { kind, ingredient: None } }
}

#[component]
pub fn BuyFor(kind: views::stock::StockKind, ingredient: i32) -> Element {
    rsx! { views::stock::Purchase { kind, ingredient: Some(ingredient) } }
}

#[component]
pub fn Use(kind: views::stock::StockKind, purchase: i32) -> Element {
    rsx! { views::stock::Use { kind, purchase } }
}

#[component]
pub fn Tools(tool: views::tools::Tool) -> Element {
    rsx! { views::tools::Tools { tool } }
}

#[component]
pub fn Timers() -> Element {
    rsx! { views::timers::Timers {} }
}

#[component]
pub fn Transfer() -> Element {
    rsx! { views::transfer::Transfer {} }
}

#[component]
pub fn NewEntry(which: views::Which) -> Element {
    rsx! { views::editor::Screen { which, editing: views::editor::Editing::New } }
}

#[component]
pub fn EditEntry(which: views::Which, id: i32) -> Element {
    rsx! { views::editor::Screen { which, editing: views::editor::Editing::Existing(id) } }
}

/// An address that names nothing.
#[component]
pub fn Missing(segments: Vec<String>) -> Element {
    let path = segments.join("/");
    rsx! {
        p { class: "bt-error", role: "alert", {t!("route-nothing-at", path = path.clone())} }
        Link { to: Route::Recipes {}, class: "bt-link", {t!("route-back-to-the-recipes")} }
    }
}
