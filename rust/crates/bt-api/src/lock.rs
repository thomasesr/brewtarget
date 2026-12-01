// SPDX-License-Identifier: GPL-3.0-or-later
//
// bt-api/src/lock.rs is part of Brewtarget, and is copyright the following authors 2026:
//   • The Brewtarget contributors
//
// Brewtarget is free software: you can redistribute it and/or modify it under the terms of the GNU General Public
// License as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later
// version.  See <http://www.gnu.org/licenses/>.

//! Locked recipes, enforced on the server.
//!
//! `Recipe::is_locked` is a record flag: a recipe that has been brewed and kept as a record should
//! not change afterwards.  The interface hides the buttons on a locked recipe, but hiding a button
//! is not the same as refusing the request, so this middleware refuses it too.  A locked recipe may
//! be written only to unlock it, is never deleted, and the rows it owns -- its additions, brew logs
//! and instructions -- may not be created, changed or removed.

use axum::body::{Body, to_bytes};
use axum::extract::{Request, State};
use axum::http::{Method, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};

use crate::error::ErrorBody;
use crate::state::AppState;

/// The most a JSON body on these routes will ever be.
const MAX_BODY: usize = 1_000_000;

fn locked(message: String) -> Response {
    (StatusCode::CONFLICT, axum::Json(ErrorBody { kind: "locked", message })).into_response()
}

async fn is_locked(state: &AppState, recipe_id: Option<i32>) -> bool {
    // A server with no database has no locked recipes in it.  The request this is guarding will
    // be told there is no database by whoever it reaches; that is not this layer's sentence to
    // say, and saying "nothing is locked" does not let anything through that was not already.
    let Ok(store) = state.store() else { return false };
    match recipe_id {
        Some(recipe_id) => bt_store::recipes::is_locked(&store, recipe_id).await.unwrap_or(false),
        None => false,
    }
}

/// Read a request's body and hand the request back with the body buffered, so the handler after it
/// can still read the body as it normally would.
async fn buffered(request: Request) -> (Request, serde_json::Value) {
    let (parts, body) = request.into_parts();
    let bytes = to_bytes(body, MAX_BODY).await.unwrap_or_default();
    let value = serde_json::from_slice(&bytes).unwrap_or(serde_json::Value::Null);
    (Request::from_parts(parts, Body::from(bytes)), value)
}

/// The guard itself.
pub async fn lock_guard(State(state): State<AppState>, request: Request, next: Next) -> Response {
    if !matches!(*request.method(), Method::PUT | Method::POST | Method::DELETE) {
        return next.run(request).await;
    }

    // This wraps the data routes from inside the `/api` nest, so the prefix is already off and
    // the path is `/{table}/{id}`.  It is nested rather than wrapped around the whole router
    // because the session guard has to run before this one, and the session guard must not cover
    // the routes you reach without a session.
    let path = request.uri().path().to_owned();
    let mut segments = path.trim_start_matches('/').split('/');
    let table = segments.next().unwrap_or_default();
    let id = segments.next().and_then(|segment| segment.parse::<i32>().ok());

    // A locked recipe's own row.  It may be written only to unlock it, and never deleted.
    if table == "recipe" {
        let Some(id) = id else { return next.run(request).await };
        if !is_locked(&state, Some(id)).await {
            return next.run(request).await;
        }
        return match request.method().clone() {
            Method::DELETE => locked(format!("recipe {id} is locked")),
            Method::PUT => {
                let (request, body) = buffered(request).await;
                let unlocking = body.get("locked").and_then(|value| value.as_bool()) == Some(false);
                if unlocking { next.run(request).await } else { locked(format!("recipe {id} is locked")) }
            }
            _ => next.run(request).await,
        };
    }

    // Rows a recipe owns.  For an update or delete the owning recipe comes from the stored row;
    // for a create it is the `recipe_id` in the body.
    if let Some((_, column)) = bt_store::recipes::OWNED_BY_RECIPE.iter().find(|(name, _)| *name == table) {
        let recipe_id = match id {
            Some(id) => match state.store() {
                Ok(store) => bt_store::recipes::owning_recipe(&store, table, id).await.unwrap_or(None),
                Err(_) => None,
            },
            None => {
                let (request, body) = buffered(request).await;
                let recipe_id =
                    body.get(*column).and_then(|value| value.as_i64()).and_then(|id| i32::try_from(id).ok());
                if is_locked(&state, recipe_id).await {
                    return locked(format!("recipe {recipe_id:?} is locked"));
                }
                return next.run(request).await;
            }
        };
        if is_locked(&state, recipe_id).await {
            return locked(format!("recipe {recipe_id:?} is locked"));
        }
    }

    next.run(request).await
}
