// SPDX-License-Identifier: GPL-3.0-or-later
//
// bt-api/src/tenants_api.rs is part of Brewtarget, and is copyright the following authors 2026:
//   • The Brewtarget contributors
//
// Brewtarget is free software: you can redistribute it and/or modify it under the terms of the GNU General Public
// License as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later
// version.  See <http://www.gnu.org/licenses/>.

//! Breweries, their libraries, and getting into one.
//!
//! Phase 11 of `PLAN.md`.  A brewery is the tenant: it owns a library, accounts belong to it, and
//! a superuser is the only person who may make or destroy one.  A brewery's own admin manages
//! that brewery and is refused by every route that names another.
//!
//! Only compiled with the `auth` feature; `principal.rs` declares it, so there is no `cfg` here.

use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use bt_auth::brewery::{self, Brewery};
use bt_auth::invites::{self, Invite};
use bt_auth::{NewAccount, Role, Secret, accounts, settings};
use serde::{Deserialize, Serialize};

use crate::principal::auth_api::{Credentials, refusal};
use crate::{ApiError, ApiResult, AppState, Principal};

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/library/status", get(library_status))
        .route("/library/backup", get(download).post(restore))
        .route("/breweries", get(list).post(create))
        .route("/breweries/{id}", get(read).delete(remove))
        .route("/breweries/{id}/invites", get(list_invites).post(make_invite))
        .route("/breweries/{id}/invites/{invite}", axum::routing::delete(revoke_invite))
        .route("/settings", get(read_settings).put(write_settings))
}

/// The routes that must work without a session: accepting an invitation, and the open door when
/// a superuser has deliberately left registration on.
pub fn public_routes() -> Router<AppState> {
    Router::new().route("/api/auth/invite", post(accept_invite)).route("/api/auth/register", post(register))
}

pub(crate) fn tenancy(state: &AppState) -> ApiResult<std::sync::Arc<bt_tenant::Tenancy>> {
    crate::principal::tenancy_of(state)
        .ok_or_else(|| ApiError::Internal("tenancy is not configured on this server".to_owned()))
}

/// The brewery the caller belongs to.
pub(crate) async fn own(tenancy: &bt_tenant::Tenancy, principal: &Principal) -> ApiResult<Brewery> {
    let account = principal.account_id().ok_or(ApiError::Unauthenticated)?;
    tenancy.brewery_of(account).await.map_err(unavailable)
}

pub(crate) fn unavailable(error: bt_tenant::TenantError) -> ApiError {
    if error.is_unavailable() {
        ApiError::Unavailable(error.to_string())
    } else {
        ApiError::Internal(error.to_string())
    }
}

fn only_superuser(principal: &Principal) -> ApiResult<()> {
    if principal.is_superuser() {
        Ok(())
    } else {
        Err(ApiError::Forbidden("only a superuser may manage breweries".to_owned()))
    }
}

/// Whether the caller may administer `brewery`.
async fn may_administer(tenancy: &bt_tenant::Tenancy, principal: &Principal, brewery_id: i64) -> ApiResult<()> {
    if principal.is_superuser() {
        return Ok(());
    }
    let mine = own(tenancy, principal).await?;
    if mine.id == brewery_id && principal.is_admin() {
        return Ok(());
    }
    // One answer for "not yours" and "not an admin of it", so a probe learns nothing.
    Err(ApiError::Forbidden("you may not manage that brewery".to_owned()))
}

/// What the library status screen shows.
#[derive(Debug, Serialize)]
pub struct LibraryStatus {
    /// `none`, `provisioning`, `ready`, `failed` or `deleting`.
    pub status: String,
    pub id: Option<i64>,
    pub brewery: Option<String>,
    pub namespace: Option<String>,
    pub schema_version: Option<i32>,
    pub superuser: bool,
}

async fn library_status(State(state): State<AppState>, principal: Principal) -> ApiResult<Json<LibraryStatus>> {
    let tenancy = tenancy(&state)?;
    let account = principal.account_id().ok_or(ApiError::Unauthenticated)?;
    match tenancy.brewery_of(account).await {
        Ok(brewery) => Ok(Json(LibraryStatus {
            status: brewery.status.as_str().to_owned(),
            id: Some(brewery.id),
            brewery: Some(brewery.name),
            namespace: Some(brewery.namespace),
            schema_version: Some(brewery.schema_version),
            superuser: principal.is_superuser(),
        })),
        Err(bt_tenant::TenantError::Unavailable(_)) => Ok(Json(LibraryStatus {
            status: "none".to_owned(),
            id: None,
            brewery: None,
            namespace: None,
            schema_version: None,
            superuser: principal.is_superuser(),
        })),
        Err(error) => Err(unavailable(error)),
    }
}

/// A brewery, with the count of people in it, as a superuser's screen shows it.
#[derive(Debug, Serialize)]
pub struct SeenBrewery {
    #[serde(flatten)]
    pub brewery: Brewery,
    pub members: usize,
}

async fn list(State(state): State<AppState>, principal: Principal) -> ApiResult<Json<Vec<SeenBrewery>>> {
    only_superuser(&principal)?;
    let tenancy = tenancy(&state)?;
    let everyone = accounts::list(tenancy.auth()).await.map_err(refusal)?;
    let breweries = brewery::list(tenancy.auth()).await.map_err(refusal)?;
    Ok(Json(
        breweries
            .into_iter()
            .map(|brewery| SeenBrewery {
                members: everyone.iter().filter(|account| account.brewery_id == Some(brewery.id)).count(),
                brewery,
            })
            .collect(),
    ))
}

async fn read(State(state): State<AppState>, principal: Principal, Path(id): Path<i64>) -> ApiResult<Json<Brewery>> {
    let tenancy = tenancy(&state)?;
    may_administer(&tenancy, &principal, id).await?;
    brewery::by_id(tenancy.auth(), id)
        .await
        .map_err(refusal)?
        .map(Json)
        .ok_or_else(|| ApiError::NotFound(format!("no brewery {id}")))
}

#[derive(Debug, Deserialize)]
pub struct NewBrewery {
    pub name: String,
    /// The first admin's username.  A brewery nobody can administer is not a finished brewery.
    pub admin_username: String,
    pub admin_password: String,
    /// Whether to start with the ingredients, styles and recipes that ship with Brewtarget.
    /// Omitting it starts with them, as every brewery did before there was a choice.
    #[serde(default = "yes")]
    pub with_default_content: bool,
}

fn yes() -> bool {
    true
}

async fn create(
    State(state): State<AppState>,
    principal: Principal,
    Json(wanted): Json<NewBrewery>,
) -> ApiResult<Json<Brewery>> {
    only_superuser(&principal)?;
    let tenancy = tenancy(&state)?;
    make_brewery(tenancy.as_ref(), wanted, auth_store(&state)?).await.map(Json)
}

fn auth_store(state: &AppState) -> ApiResult<&bt_auth::AuthStore> {
    state
        .authority()
        .map(|authority| authority.store())
        .ok_or_else(|| ApiError::Internal("authentication is not configured".to_owned()))
}

/// Make a brewery, its first admin, and its library.
async fn make_brewery(
    tenancy: &bt_tenant::Tenancy,
    wanted: NewBrewery,
    auth: &bt_auth::AuthStore,
) -> ApiResult<Brewery> {
    let seed = wanted.with_default_content;
    let brewery = brewery::create(auth, &wanted.name, tenancy.backend()).await.map_err(refusal)?;
    let account = accounts::create(
        auth,
        NewAccount {
            username: wanted.admin_username,
            email: None,
            display_name: None,
            password: Secret::new(wanted.admin_password),
            role: Role::Admin,
        },
    )
    .await
    .map_err(refusal)?;
    brewery::place_account(auth, account.id, brewery.id).await.map_err(refusal)?;

    // Provisioning is a background job in the design.  It is done here before answering so that
    // the caller never sees a brewery whose status has not been decided; a failure is recorded
    // on the row and reported, rather than leaving a half-made library silent.
    tenancy.provision_seeded(&brewery, seed).await.map_err(unavailable)?;
    brewery::by_id(auth, brewery.id)
        .await
        .map_err(refusal)?
        .ok_or_else(|| ApiError::Internal("the brewery vanished as it was made".to_owned()))
}

async fn remove(State(state): State<AppState>, principal: Principal, Path(id): Path<i64>) -> ApiResult<StatusCode> {
    only_superuser(&principal)?;
    let tenancy = tenancy(&state)?;
    let auth = auth_store(&state)?;
    let brewery = brewery::by_id(auth, id)
        .await
        .map_err(refusal)?
        .ok_or_else(|| ApiError::NotFound(format!("no brewery {id}")))?;
    let removed = accounts::detach_from_brewery(auth, id).await.map_err(refusal)?;
    for account in removed {
        let _ = bt_auth::sessions::revoke_all(auth, account.id, None).await;
    }
    tenancy.deprovision(&brewery).await.map_err(unavailable)?;
    brewery::remove(auth, id).await.map_err(refusal)?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Deserialize)]
pub struct NewInvite {
    /// `admin`, `user` or `viewer`.
    #[serde(default = "default_role")]
    pub role: String,
    pub label: Option<String>,
    pub days: Option<i64>,
}

fn default_role() -> String {
    "user".to_owned()
}

#[derive(Debug, Serialize)]
pub struct MadeInvite {
    #[serde(flatten)]
    pub invite: Invite,
    /// Shown once.  Never stored and never served again.
    pub token: String,
}

async fn make_invite(
    State(state): State<AppState>,
    principal: Principal,
    Path(id): Path<i64>,
    Json(wanted): Json<NewInvite>,
) -> ApiResult<Json<MadeInvite>> {
    let tenancy = tenancy(&state)?;
    may_administer(&tenancy, &principal, id).await?;
    let role = Role::parse(&wanted.role).map_err(refusal)?;
    let made = invites::create(
        tenancy.auth(),
        id,
        role,
        principal.account_id().ok_or(ApiError::Unauthenticated)?,
        wanted.label.as_deref(),
        wanted.days.unwrap_or(invites::DEFAULT_DAYS),
    )
    .await
    .map_err(refusal)?;
    Ok(Json(MadeInvite { invite: made.invite, token: made.token }))
}

async fn list_invites(
    State(state): State<AppState>,
    principal: Principal,
    Path(id): Path<i64>,
) -> ApiResult<Json<Vec<Invite>>> {
    let tenancy = tenancy(&state)?;
    may_administer(&tenancy, &principal, id).await?;
    invites::list(tenancy.auth(), id).await.map(Json).map_err(refusal)
}

async fn revoke_invite(
    State(state): State<AppState>,
    principal: Principal,
    Path((id, invite)): Path<(i64, i64)>,
) -> ApiResult<StatusCode> {
    let tenancy = tenancy(&state)?;
    may_administer(&tenancy, &principal, id).await?;
    invites::revoke(tenancy.auth(), id, invite).await.map_err(refusal)?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Serialize)]
pub struct Settings {
    pub registration_open: bool,
}

async fn read_settings(State(state): State<AppState>, principal: Principal) -> ApiResult<Json<Settings>> {
    only_superuser(&principal)?;
    let auth = auth_store(&state)?;
    Ok(Json(Settings { registration_open: settings::registration_open(auth).await.map_err(refusal)? }))
}

#[derive(Debug, Deserialize)]
pub struct SettingsChange {
    pub registration_open: bool,
}

async fn write_settings(
    State(state): State<AppState>,
    principal: Principal,
    Json(wanted): Json<SettingsChange>,
) -> ApiResult<Json<Settings>> {
    only_superuser(&principal)?;
    let auth = auth_store(&state)?;
    settings::set(auth, settings::REGISTRATION_OPEN, if wanted.registration_open { "1" } else { "0" })
        .await
        .map_err(refusal)?;
    Ok(Json(Settings { registration_open: wanted.registration_open }))
}

#[derive(Debug, Deserialize)]
pub struct Invitation {
    pub token: String,
    pub username: String,
    pub password: String,
}

/// Accept an invitation.  Public, because the whole point is that the account does not exist yet.
async fn accept_invite(
    State(state): State<AppState>,
    parts: axum::http::request::Parts,
    Json(wanted): Json<Invitation>,
) -> ApiResult<Response> {
    if !crate::principal::same_origin(&parts) {
        return Err(ApiError::Forbidden("that request did not come from this site".to_owned()));
    }
    let authority =
        state.authority().ok_or_else(|| ApiError::Internal("authentication is not configured".to_owned()))?;
    let claimed = invites::claim(authority.store(), &wanted.token).await.map_err(refusal)?;
    let account = match accounts::create(
        authority.store(),
        NewAccount {
            username: wanted.username,
            email: None,
            display_name: None,
            password: Secret::new(wanted.password.clone()),
            role: claimed.role,
        },
    )
    .await
    {
        Ok(account) => account,
        Err(error) => {
            // The invitation was usable; the account was not.  Put it back rather than burning it.
            let _ = invites::release(authority.store(), claimed.id).await;
            return Err(refusal(error));
        }
    };
    brewery::place_account(authority.store(), account.id, claimed.brewery_id).await.map_err(refusal)?;
    invites::accepted(authority.store(), claimed.id, account.id).await.map_err(refusal)?;
    let credentials = Credentials { username: account.username.clone(), password: wanted.password };
    let origin = crate::principal::auth_api::origin_for(&parts, authority);
    crate::principal::auth_api::sign_in(authority, &credentials, &origin).await
}

/// Make a brewery from the sign-in page, when a superuser has left the door open.
async fn register(
    State(state): State<AppState>,
    parts: axum::http::request::Parts,
    Json(wanted): Json<Registering>,
) -> ApiResult<Response> {
    if !crate::principal::same_origin(&parts) {
        return Err(ApiError::Forbidden("that request did not come from this site".to_owned()));
    }
    let authority =
        state.authority().ok_or_else(|| ApiError::Internal("authentication is not configured".to_owned()))?;
    if !settings::registration_open(authority.store()).await.map_err(refusal)? {
        return Err(ApiError::Forbidden("this server does not offer registration".to_owned()));
    }
    let tenancy = tenancy(&state)?;
    let brewery = make_brewery(
        tenancy.as_ref(),
        NewBrewery {
            name: wanted.brewery,
            admin_username: wanted.username.clone(),
            admin_password: wanted.password.clone(),
            with_default_content: wanted.with_default_content,
        },
        authority.store(),
    )
    .await?;
    tracing::info!(brewery = brewery.id, "a brewery registered itself");
    let credentials = Credentials { username: wanted.username, password: wanted.password };
    let origin = crate::principal::auth_api::origin_for(&parts, authority);
    crate::principal::auth_api::sign_in(authority, &credentials, &origin).await
}

#[derive(Debug, Deserialize)]
pub struct Registering {
    pub brewery: String,
    pub username: String,
    pub password: String,
    /// Whether to start with the ingredients, styles and recipes that ship with Brewtarget.
    /// Omitting it starts with them, which is what a client that predates the choice expects.
    #[serde(default = "yes")]
    pub with_default_content: bool,
}

/// The whole library as a file the brewer can keep.
async fn download(State(state): State<AppState>, principal: Principal) -> ApiResult<Response> {
    let tenancy = tenancy(&state)?;
    let brewery = own(&tenancy, &principal).await?;
    let backup = bt_tenant::backup::take(&state.store()?, &brewery.name).await.map_err(unavailable)?;
    let bytes = bt_tenant::backup::encode(&backup).map_err(unavailable)?;
    let filename = format!("{}.brewery.json", brewery.name.replace(['/', '\\'], "-"));
    Ok((
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, "application/json".to_owned()),
            (header::CONTENT_DISPOSITION, format!("attachment; filename=\"{filename}\"")),
        ],
        bytes,
    )
        .into_response())
}

/// Replace this brewery's library with the one in the file.
async fn restore(State(state): State<AppState>, principal: Principal, body: Bytes) -> ApiResult<Json<Restored>> {
    if !principal.is_admin() && !principal.is_superuser() {
        return Err(ApiError::Forbidden("only a brewery admin may restore a library".to_owned()));
    }
    let backup = bt_tenant::backup::decode(&body).map_err(unavailable)?;
    let rows = bt_tenant::backup::restore(&state.store()?, &backup).await.map_err(unavailable)?;
    Ok(Json(Restored { rows }))
}

#[derive(Debug, Serialize)]
pub struct Restored {
    pub rows: usize,
}
