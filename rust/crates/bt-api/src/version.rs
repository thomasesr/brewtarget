// SPDX-License-Identifier: GPL-3.0-or-later
//
// bt-api/src/version.rs is part of Brewtarget, and is copyright the following authors 2026:
//   • The Brewtarget contributors
//
// Brewtarget is free software: you can redistribute it and/or modify it under the terms of the GNU General Public
// License as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later
// version.  See <http://www.gnu.org/licenses/>.

//! Automatic recipe versioning, enforced on the server.
//!
//! When versioning is enabled, the first change to a recipe that has been brewed but not yet
//! versioned first snapshots it -- a deep copy the recipe then descends from -- so the recipe as
//! it was is never lost.  Ported from `RecipeUtils::prepareForPropertyChange`.

use axum::body::{Body, to_bytes};
use axum::extract::{Request, State};
use axum::http::Method;
use axum::http::request::Parts;
use axum::middleware::Next;
use axum::response::Response;
use serde_json::json;

use crate::state::AppState;

/// The most a JSON body on these routes will ever be.
const MAX_BODY: usize = 1_000_000;

/// The tables a recipe owns that count as *editing* it for versioning.  Brew logs are deliberately
/// left out: filling one in is recording a brew, not changing the recipe.
const VERSIONED_TABLES: [&str; 5] =
    ["fermentable_in_recipe", "hop_in_recipe", "misc_in_recipe", "yeast_in_recipe", "instruction"];

/// The step tables.  A step is not owned by a recipe directly -- its mash, boil or fermentation
/// profile is -- so editing one versions every recipe that uses that profile.
const STEP_TABLES: [(&str, &str); 3] =
    [("mash_step", "mash_id"), ("boil_step", "boil_id"), ("fermentation_step", "fermentation_id")];

/// Read a request's body, buffered, and hand the request back so the handler after it can still
/// read the body as it normally would.
async fn buffered(request: Request) -> (Request, serde_json::Value) {
    let (parts, value) = parts_and_body(request).await;
    (Request::from_parts(parts, Body::from(serde_json::to_vec(&value).unwrap_or_default())), value)
}

/// Read a request's body apart from its parts, so the body can be rewritten.
async fn parts_and_body(request: Request) -> (Parts, serde_json::Value) {
    let (parts, body) = request.into_parts();
    let bytes = to_bytes(body, MAX_BODY).await.unwrap_or_default();
    let value = serde_json::from_slice(&bytes).unwrap_or(serde_json::Value::Null);
    (parts, value)
}

/// Snapshot a recipe before the request is allowed to change it, where it needs one, and return
/// the snapshot's key.
async fn snapshot_if_needed(state: &AppState, recipe_id: i32) -> Option<i32> {
    // No database means no recipe to snapshot, and the request behind this will say so itself.
    let store = state.store().ok()?;
    if bt_store::recipes::needs_snapshot(&store, recipe_id).await.unwrap_or(false) {
        let today = chrono::Local::now().date_naive();
        bt_store::recipes::snapshot(&store, recipe_id, today).await.ok()
    } else {
        None
    }
}

/// The guard itself.
pub async fn version_guard(state: State<AppState>, request: Request, next: Next) -> Response {
    if !state.preferences().await.versioning {
        return next.run(request).await;
    }
    if !matches!(*request.method(), Method::PUT | Method::POST | Method::DELETE) {
        return next.run(request).await;
    }

    let path = request.uri().path().to_owned();
    let mut segments = path.trim_start_matches('/').split('/');
    let table = segments.next().unwrap_or_default();
    let id = segments.next().and_then(|segment| segment.parse::<i32>().ok());

    // Editing a recipe's own row: only a PUT does that (a POST makes a new one, a DELETE removes
    // it).  The snapshot rewrites the body's ancestor, because the client sent the row as it was
    // before the snapshot and must not clobber the link the snapshot just made.
    if table == "recipe" && matches!(request.method(), &Method::PUT) {
        let Some(id) = id else { return next.run(request).await };
        let (parts, mut body) = parts_and_body(request).await;
        if let (Some(snapshot_id), Some(object)) = (snapshot_if_needed(&state, id).await, body.as_object_mut()) {
            object.insert("ancestor_id".to_owned(), json!(snapshot_id));
        }
        let request = Request::from_parts(parts, Body::from(serde_json::to_vec(&body).unwrap_or_default()));
        return next.run(request).await;
    }

    // Writing a recipe's brew day sheet throws the old instructions away, which is an edit of
    // the recipe even though it reaches none of the tables above.
    if table == "recipes" && segments.clone().eq(["instructions", "generate"]) {
        if let Some(id) = id {
            snapshot_if_needed(&state, id).await;
        }
        return next.run(request).await;
    }

    // Rows a recipe owns.  For an update or delete the owning recipe comes from the stored row;
    // for a create it is the `recipe_id` in the body.
    if VERSIONED_TABLES.contains(&table) {
        let recipe_id = match id {
            Some(id) => match state.store() {
                Ok(store) => bt_store::recipes::owning_recipe(&store, table, id).await.unwrap_or(None),
                Err(_) => None,
            },
            None => {
                let (request, body) = buffered(request).await;
                let recipe_id =
                    body.get("recipe_id").and_then(|value| value.as_i64()).and_then(|id| i32::try_from(id).ok());
                if let Some(recipe_id) = recipe_id {
                    snapshot_if_needed(&state, recipe_id).await;
                }
                return next.run(request).await;
            }
        };
        if let Some(recipe_id) = recipe_id {
            snapshot_if_needed(&state, recipe_id).await;
        }
    }

    // A mash, boil or fermentation step: version every recipe using the profile it belongs to.
    if let Some((_, owner_column)) = STEP_TABLES.iter().find(|(name, _)| *name == table) {
        let owner_id = match id {
            Some(id) => match state.store() {
                Ok(store) => bt_store::recipes::step_owner(&store, table, id).await.unwrap_or(None),
                Err(_) => None,
            },
            None => {
                let (request, body) = buffered(request).await;
                let owner_id =
                    body.get(*owner_column).and_then(|value| value.as_i64()).and_then(|id| i32::try_from(id).ok());
                if let Some(owner_id) = owner_id {
                    snapshot_profile(&state, table, owner_id).await;
                }
                return next.run(request).await;
            }
        };
        if let Some(owner_id) = owner_id {
            snapshot_profile(&state, table, owner_id).await;
        }
    }

    next.run(request).await
}

/// Snapshot every recipe that uses a profile, where it needs one.
async fn snapshot_profile(state: &AppState, table: &str, owner_id: i32) {
    // No database means no recipes using the profile, and the request will say so for itself.
    let Ok(store) = state.store() else { return };
    let recipes = bt_store::recipes::recipes_using_profile(&store, table, owner_id).await.unwrap_or_default();
    for recipe_id in recipes {
        snapshot_if_needed(state, recipe_id).await;
    }
}
