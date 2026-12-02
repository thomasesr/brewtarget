// SPDX-License-Identifier: GPL-3.0-or-later
//
// bt-api/src/router.rs is part of Brewtarget, and is copyright the following authors 2026:
//   • The Brewtarget contributors
//
// Brewtarget is free software: you can redistribute it and/or modify it under the terms of the GNU General Public
// License as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later
// version.  See <http://www.gnu.org/licenses/>.

//! Everything the API serves.
//!
//! Routes are grouped rather than listed flat so that a session layer can be wrapped around the
//! data routes in Stage 2 without touching a handler -- which is forward-compatibility
//! constraint 4 in PLAN.md §3.3.  `/healthz` stays outside that group: a load balancer has to be
//! able to ask whether the process is alive without being logged in, and it deliberately reports
//! nothing but that.

use axum::extract::State;
use axum::routing::get;
use axum::{Json, Router};
use serde::Serialize;

use crate::state::AppState;

/// What `/healthz` says.
///
/// Liveness only: no version, no schema, nothing about what is inside.  Anything more is a
/// detail an unauthenticated caller has no business knowing.
#[derive(Debug, Serialize)]
pub struct Health {
    pub status: &'static str,
}

async fn healthz() -> Json<Health> {
    Json(Health { status: "ok" })
}

/// What `/api/auth/status` says.
///
/// The one thing an unauthenticated caller is told, because it has to be: the interface cannot
/// know whether to offer a login page until it knows whether this build has accounts.  It names
/// no account and no setting beyond that.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct AuthStatus {
    /// Whether this build was compiled with the `auth` feature.
    pub authentication: bool,
    /// Whether a superuser has opened registration, so the sign-in page may offer it.
    pub registration_open: bool,
}

async fn auth_status(State(state): State<AppState>) -> Json<AuthStatus> {
    Json(AuthStatus {
        authentication: crate::principal::AUTHENTICATION,
        registration_open: crate::principal::registration_open(&state).await,
    })
}

/// The routes that read and write brewing data.
///
/// In Stage 2 this whole group goes behind a session layer in one place.
pub fn data_routes() -> Router<AppState> {
    Router::new()
        .merge(crate::generated::routes::table_routes())
        .nest("/recipes", crate::recipes::routes())
        .nest("/folders", crate::folders::routes())
        .nest("/inventory", crate::inventory::routes())
        .nest("/usage", crate::inventory::usage_routes())
        .nest("/preferences", crate::preferences::routes())
        // The description of the API is part of the API, so it sits inside the group a session
        // layer will eventually wrap: what you may call is what you may read about.
        .route("/openapi.json", get(describe))
        .merge(crate::transfer::routes())
        // Managing accounts is done signed in, so it belongs inside the guard rather than beside
        // the routes that sign you in.
        .merge(crate::principal::account_routes())
}

/// The whole API, ready to serve.
///
/// Takes the state rather than leaving it to the caller so the lock guard can be put on in one
/// place: a locked recipe is a record, and the interface's hidden buttons are backed by a server
/// that refuses the request.  The layer wraps only the API, not the static assets `bt-server`
/// merges on afterwards.
pub fn api(state: AppState) -> Router {
    // Layers run outermost-first, and they are applied innermost-first, so this list reads
    // backwards: the session guard is applied last and therefore runs first.  That order is the
    // point.  The version guard snapshots a brewed recipe before its first change and the lock
    // guard refuses changes to a locked one; both act on the store, and in Phase 11 the store is
    // whichever one the authenticated account owns.  Neither may run before we know who is
    // asking.
    let guarded = data_routes()
        .layer(axum::middleware::from_fn_with_state(state.clone(), crate::version::version_guard))
        .layer(axum::middleware::from_fn_with_state(state.clone(), crate::lock::lock_guard))
        .layer(axum::middleware::from_fn_with_state(state.clone(), crate::principal::guard));

    Router::new()
        // The three routes outside the guard, each for the same reason: they are what you reach
        // for when you have no session.  Liveness, whether this server wants a login at all, and
        // the routes that give you one.
        .route("/healthz", get(healthz))
        .route("/api/auth/status", get(auth_status))
        // Telling a server where its data goes is necessarily done before it has any.
        .merge(crate::setup::routes())
        .merge(crate::principal::routes())
        .nest("/api", guarded)
        .with_state(state)
}

/// As [`api`], under its historical name.
pub fn router(state: AppState) -> Router {
    api(state)
}

/// The API, described: the document a typed client is generated from.
async fn describe() -> Json<utoipa::openapi::OpenApi> {
    Json(crate::openapi::document())
}
