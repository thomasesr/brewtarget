// SPDX-License-Identifier: GPL-3.0-or-later
//
// bt-api/src/recipes.rs is part of Brewtarget, and is copyright the following authors 2026:
//   • The Brewtarget contributors
//
// Brewtarget is free software: you can redistribute it and/or modify it under the terms of the GNU General Public
// License as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later
// version.  See <http://www.gnu.org/licenses/>.

//! What a recipe works out to.
//!
//! The generated routes give a recipe's row; these give the recipe itself -- the ingredients it
//! uses, the figures the recipe screen shows, and the instruction sheet for brewing it.

use axum::extract::{Path, State};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use bt_calc::recipe::Calculated;
use bt_model::recipe::{NewRecipe, Recipe};
use bt_model::stock::Brewed;
use bt_model::tables::{InstructionRow, RecipeRow};
use serde::Serialize;

use crate::error::{ApiError, ApiResult, ErrorBody};
use crate::state::AppState;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/", get(list).post(create))
        .route("/{id}", delete(remove))
        .route("/{id}/full", get(full))
        .route("/{id}/calculated", get(calculated))
        .route("/{id}/brewday", get(brewday))
        .route("/{id}/instructions/generate", post(generate_instructions))
        .route("/{id}/brew", post(brew))
        .route("/{id}/copy", post(copy))
        .route("/{id}/snapshot", post(snapshot))
        .route("/{id}/ancestors", get(ancestors))
        .route("/{id}/descendants", get(descendants))
}

async fn load(state: &AppState, id: i32) -> ApiResult<Recipe> {
    bt_store::recipes::load(&state.store()?, id)
        .await?
        .ok_or_else(|| ApiError::NotFound(format!("no recipe with id {id}")))
}

#[utoipa::path(
    get, path = "/api/recipes/{id}/full", tag = "recipes",
    params(("id" = i32, Path, description = "The key of the recipe")),
    responses(
        (status = 200, description = "The recipe, its additions and its profiles", body = Recipe),
        (status = 404, description = "No recipe with that key", body = ErrorBody),
    ),
)]
/// The whole recipe: its row, its additions with the ingredients they name, and its profiles.
async fn full(State(state): State<AppState>, Path(id): Path<i32>) -> ApiResult<Json<Recipe>> {
    Ok(Json(load(&state, id).await?))
}

#[utoipa::path(
    get, path = "/api/recipes/{id}/calculated", tag = "recipes",
    params(("id" = i32, Path, description = "The key of the recipe")),
    responses(
        (status = 200, description = "What the recipe works out to", body = Calculated),
        (status = 404, description = "No recipe with that key", body = ErrorBody),
    ),
)]
/// Everything the recipe screen shows: gravity, colour, bitterness, alcohol, volumes.
async fn calculated(State(state): State<AppState>, Path(id): Path<i32>) -> ApiResult<Json<Calculated>> {
    let recipe = load(&state, id).await?;
    let preferences = state.preferences().await;
    Ok(Json(bt_calc::recipe::calculate_recipe(&recipe, preferences.color_formula, preferences.ibu)))
}

/// One thing to do on brew day.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct BrewdayStep {
    pub number: i32,
    pub name: String,
    pub directions: String,
    /// Where in the brew this belongs, so the sheet can be grouped.
    pub stage: Option<String>,
}

/// The brew day sheet.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct Brewday {
    pub recipe_id: i32,
    pub recipe_name: String,
    pub batch_size_l: Option<f64>,
    pub boil_time_mins: f64,
    pub calculated: Calculated,
    pub steps: Vec<BrewdayStep>,
}

#[utoipa::path(
    get, path = "/api/recipes/{id}/brewday", tag = "recipes",
    params(("id" = i32, Path, description = "The key of the recipe")),
    responses(
        (status = 200, description = "The sheet to brew from", body = Brewday),
        (status = 404, description = "No recipe with that key", body = ErrorBody),
    ),
)]
/// The instruction sheet for brewing a recipe.
async fn brewday(State(state): State<AppState>, Path(id): Path<i32>) -> ApiResult<Json<Brewday>> {
    let recipe = load(&state, id).await?;
    let preferences = state.preferences().await;

    // The instructions the recipe carries, where it carries any; otherwise the ones the
    // recipe implies.  `Recipe::generateInstructions` is how the Qt application fills a brew
    // day sheet, and a recipe imported from a file usually has none until it is asked for.
    let stored: Vec<BrewdayStep> = recipe
        .instructions
        .iter()
        .filter(|instruction| !instruction.deleted.unwrap_or(false))
        .map(|instruction| BrewdayStep {
            number: instruction.step_number.unwrap_or_default(),
            name: instruction.name.clone().unwrap_or_default(),
            directions: instruction.directions.clone().unwrap_or_default(),
            stage: None,
        })
        .collect();
    let steps = if stored.is_empty() {
        bt_calc::instructions::generate(&recipe)
            .into_iter()
            .map(|instruction| BrewdayStep {
                number: instruction.step_number,
                name: instruction.name,
                directions: instruction.directions,
                stage: None,
            })
            .collect()
    } else {
        stored
    };

    Ok(Json(Brewday {
        recipe_id: recipe.id(),
        recipe_name: recipe.name().to_owned(),
        batch_size_l: recipe.row.batch_size,
        boil_time_mins: bt_calc::recipe::boil_time_mins(&recipe),
        calculated: bt_calc::recipe::calculate_recipe(&recipe, preferences.color_formula, preferences.ibu),
        steps,
    }))
}

#[utoipa::path(
    post, path = "/api/recipes", tag = "recipes",
    request_body = NewRecipe,
    responses(
        (status = 200, description = "The recipe that was created, in full", body = Recipe),
        (status = 400, description = "The recipe was not described well enough to create", body = ErrorBody),
    ),
)]
/// Create a recipe, along with the boil and fermentation every recipe is assumed to have.
///
/// A recipe is not one row, which is why this is here rather than left to the generated
/// `POST /api/recipe`: that stores a bare row, and a recipe with no boil and no fermentation
/// cannot be brewed from, exported, or edited without first repairing it by hand.
async fn create(State(state): State<AppState>, Json(new): Json<NewRecipe>) -> ApiResult<Json<Recipe>> {
    if new.name.trim().is_empty() {
        return Err(ApiError::BadRequest("a recipe needs a name".to_owned()));
    }
    Ok(Json(bt_store::recipes::create(&state.store()?, &new).await?))
}

#[utoipa::path(
    delete, path = "/api/recipes/{id}", tag = "recipes",
    params(("id" = i32, Path, description = "The key of the recipe")),
    responses(
        (status = 204, description = "The recipe is gone"),
        (status = 404, description = "No recipe with that key", body = ErrorBody),
    ),
)]
/// Delete a recipe and everything it owns.
///
/// Again not the generated route, which deletes the row and leaves the additions, the brew logs
/// and any profile made for this recipe alone behind it.
async fn remove(State(state): State<AppState>, Path(id): Path<i32>) -> ApiResult<axum::http::StatusCode> {
    let recipe = load(&state, id).await?;
    if recipe.is_locked() {
        return Err(ApiError::Locked(format!("recipe {id} is locked")));
    }
    let cascade = state.preferences().await.delete_snapshots;
    bt_store::recipes::delete(&state.store()?, id, cascade).await?;
    Ok(axum::http::StatusCode::NO_CONTENT)
}

#[utoipa::path(
    post, path = "/api/recipes/{id}/instructions/generate", tag = "recipes",
    params(("id" = i32, Path, description = "The key of the recipe")),
    responses(
        (status = 200, description = "The instructions that were written", body = Vec<InstructionRow>),
        (status = 404, description = "No recipe with that key", body = ErrorBody),
        (status = 409, description = "The recipe is locked", body = ErrorBody),
    ),
)]
/// Write a recipe's brew day instructions from the recipe itself.
///
/// Ported from `BrewDayScrollWidget::generateInstructions`, which calls
/// `Recipe::generateInstructions`.  The old sheet goes: the Qt application warns that this is
/// not undoable and then replaces it wholesale, so the warning is the interface's job and this
/// is the replacement.
async fn generate_instructions(
    State(state): State<AppState>,
    Path(id): Path<i32>,
) -> ApiResult<Json<Vec<InstructionRow>>> {
    let recipe = load(&state, id).await?;
    if recipe.is_locked() {
        return Err(ApiError::Locked(format!("recipe {id} is locked")));
    }

    let written: Vec<InstructionRow> = bt_calc::instructions::generate(&recipe)
        .into_iter()
        .map(|instruction| InstructionRow {
            step_number: Some(instruction.step_number),
            directions: Some(instruction.directions),
            interval_mins: Some(instruction.interval_mins),
            name: Some(instruction.name),
            deleted: Some(false),
            recipe_id: Some(id),
            ..Default::default()
        })
        .collect();

    Ok(Json(bt_store::recipes::set_instructions(&state.store()?, id, &written).await?))
}

#[utoipa::path(
    post, path = "/api/recipes/{id}/brew", tag = "recipes",
    params(("id" = i32, Path, description = "The key of the recipe")),
    responses(
        (status = 200, description = "The brew log that was started, and what could not be taken from stock", body = Brewed),
        (status = 404, description = "No recipe with that key", body = ErrorBody),
    ),
)]
/// Brew a recipe: start a brew log for it, and take what it uses out of stock.
///
/// Ported from `MainWindow::brewItHelper`.  What comes back includes anything that could not be
/// taken -- a lot measured in something other than what the recipe asks for, or simply not
/// enough in the cupboard.  Neither stops the brew, and both are the brewer's to settle, which
/// is why they are reported rather than treated as failures.
async fn brew(State(state): State<AppState>, Path(id): Path<i32>) -> ApiResult<Json<Brewed>> {
    let recipe = load(&state, id).await?;
    if recipe.is_locked() {
        // A locked recipe is a record; brew a copy of it rather than adding to it.
        return Err(ApiError::Locked(format!("recipe {id} is locked")));
    }
    let preferences = state.preferences().await;

    // Seeded here, where `bt-calc` lives: the log starts out saying what the recipe expects, so
    // the brewer corrects the readings that came out differently.
    let figures = bt_calc::recipe::calculate_recipe(&recipe, preferences.color_formula, preferences.ibu);
    let log = bt_calc::brewlog::defaults(&recipe, &figures);

    let today = chrono::Local::now().date_naive();
    Ok(Json(bt_store::recipes::brew(&state.store()?, id, &log, today).await?))
}

#[utoipa::path(
    post, path = "/api/recipes/{id}/copy", tag = "recipes",
    params(("id" = i32, Path, description = "The key of the recipe to copy")),
    responses(
        (status = 200, description = "The copy, in full", body = Recipe),
        (status = 404, description = "No recipe with that key", body = ErrorBody),
    ),
)]
/// Copy a recipe, with its ingredients and its brew logs.
///
/// The style, equipment and the three schedules are referred to by the copy rather than
/// duplicated, as they are by `Recipe`'s copy constructor: two recipes can share a mash profile,
/// and duplicating one on every copy would fill the catalogue with near-identical entries.
async fn copy(State(state): State<AppState>, Path(id): Path<i32>) -> ApiResult<Json<Recipe>> {
    load(&state, id).await?;
    let today = chrono::Local::now().date_naive();
    Ok(Json(bt_store::recipes::copy(&state.store()?, id, today).await?))
}

#[utoipa::path(
    get, path = "/api/recipes", tag = "recipes",
    responses((status = 200, description = "Every recipe, without the snapshots when those are hidden", body = Vec<RecipeRow>)),
)]
/// The recipes the list shows.
///
/// The generated `/api/recipe` returns every row; this one hides the superseded versions (the
/// snapshots newer recipes descend from) unless "show snapshots by default" is chosen.
async fn list(State(state): State<AppState>) -> ApiResult<Json<Vec<RecipeRow>>> {
    let show_snapshots = state.preferences().await.show_snapshots;
    Ok(Json(bt_store::recipes::list(&state.store()?, show_snapshots).await?))
}

#[utoipa::path(
    post, path = "/api/recipes/{id}/snapshot", tag = "recipes",
    params(("id" = i32, Path, description = "The key of the recipe to snapshot")),
    responses(
        (status = 200, description = "The snapshot, in full", body = Recipe),
        (status = 404, description = "No recipe with that key", body = ErrorBody),
    ),
)]
/// Take a snapshot of a recipe: the previous version it now descends from.
async fn snapshot(State(state): State<AppState>, Path(id): Path<i32>) -> ApiResult<Json<Recipe>> {
    load(&state, id).await?;
    let today = chrono::Local::now().date_naive();
    let snapshot_id = bt_store::recipes::snapshot(&state.store()?, id, today).await?;
    Ok(Json(load(&state, snapshot_id).await?))
}

#[utoipa::path(
    get, path = "/api/recipes/{id}/ancestors", tag = "recipes",
    params(("id" = i32, Path, description = "The key of the recipe")),
    responses(
        (status = 200, description = "The recipes this one descends from, oldest first", body = Vec<RecipeRow>),
        (status = 404, description = "No recipe with that key", body = ErrorBody),
    ),
)]
/// The older versions a recipe descends from, oldest first.
async fn ancestors(State(state): State<AppState>, Path(id): Path<i32>) -> ApiResult<Json<Vec<RecipeRow>>> {
    load(&state, id).await?;
    Ok(Json(bt_store::recipes::ancestors(&state.store()?, id).await?))
}

#[utoipa::path(
    get, path = "/api/recipes/{id}/descendants", tag = "recipes",
    params(("id" = i32, Path, description = "The key of the recipe")),
    responses(
        (status = 200, description = "The snapshots cut from this recipe", body = Vec<RecipeRow>),
        (status = 404, description = "No recipe with that key", body = ErrorBody),
    ),
)]
/// The snapshots newer versions were cut from this recipe as.
async fn descendants(State(state): State<AppState>, Path(id): Path<i32>) -> ApiResult<Json<Vec<RecipeRow>>> {
    load(&state, id).await?;
    Ok(Json(bt_store::recipes::descendants(&state.store()?, id).await?))
}

/// The recipe routes, for the API description.
#[derive(utoipa::OpenApi)]
#[openapi(
    paths(
        full,
        calculated,
        brewday,
        generate_instructions,
        create,
        remove,
        brew,
        copy,
        list,
        snapshot,
        ancestors,
        descendants
    ),
    components(schemas(
        Brewday,
        BrewdayStep,
        NewRecipe,
        Brewed,
        RecipeRow,
        InstructionRow,
        bt_model::stock::Unaccounted
    ))
)]
pub struct RecipeApi;
