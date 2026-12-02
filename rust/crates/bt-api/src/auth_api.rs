// SPDX-License-Identifier: GPL-3.0-or-later
//
// bt-api/src/auth_api.rs is part of Brewtarget, and is copyright the following authors 2026:
//   • The Brewtarget contributors
//
// Brewtarget is free software: you can redistribute it and/or modify it under the terms of the GNU General Public
// License as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later
// version.  See <http://www.gnu.org/licenses/>.

//! Signing in, signing out, and making the first account.
//!
//! Only compiled with the `auth` feature; `principal.rs` is what declares it, so there is no
//! `cfg` in this file.  These routes sit outside the session guard, because every one of them is
//! something you do before you have a session or in order to stop having one -- so each checks
//! for itself what the guard would have checked.

use axum::extract::State;
use axum::http::StatusCode;
use axum::http::header::SET_COOKIE;
use axum::http::request::Parts;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use bt_auth::audit::{self, Outcome, action};
use bt_auth::{AuthError, NewAccount, Role, Secret, accounts, sessions};

use serde::{Deserialize, Serialize};

use crate::principal::{self, Authority};
use crate::{ApiError, ApiResult, AppState};

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/auth/setup", get(setup_needed).post(setup))
        .route("/api/auth/login", post(login))
        .route("/api/auth/logout", post(logout))
        .route("/api/auth/me", get(me).patch(amend_me))
        .route("/api/auth/password", post(change_password))
}

/// The authority, or the reason there is nothing to answer with.
fn authority_of(state: &AppState) -> ApiResult<&Authority> {
    state.authority().ok_or_else(|| ApiError::Internal("authentication is not configured".to_owned()))
}

/// Refuse a state-changing request that did not come from this site.
///
/// These routes are not behind the guard, so they do this themselves.  Logging in is worth
/// protecting as much as anything else: a forged login signs the victim into the attacker's
/// account, and everything they then do is recorded against it.
fn check_origin(parts: &Parts) -> ApiResult<()> {
    if principal::same_origin(parts) {
        Ok(())
    } else {
        Err(ApiError::Forbidden("that request did not come from this site".to_owned()))
    }
}

fn whence(parts: &Parts, authority: &Authority) -> audit::Origin {
    let origin = principal::origin_of(parts, authority.trust_proxy());
    audit::Origin { ip: origin.ip, user_agent: origin.user_agent, session_ref: None }
}

/// The same, for a route in another module that has already checked the origin.
pub(crate) fn origin_for(parts: &Parts, authority: &Authority) -> audit::Origin {
    whence(parts, authority)
}

/// Everything a failed sign-in is allowed to say.
///
/// A wrong password, an account that does not exist, one that is disabled and one that is locked
/// out are the same answer.  Anything else is ours rather than the caller's.
pub(crate) fn refusal(error: AuthError) -> ApiError {
    match error {
        AuthError::Credentials | AuthError::RateLimited => ApiError::Unauthenticated,
        AuthError::Invalid(why) => ApiError::BadRequest(why),
        AuthError::Taken(what) => ApiError::BadRequest(format!("{what} is already taken")),
        AuthError::NoSuchAccount => ApiError::NotFound("no such account".to_owned()),
        other => ApiError::Internal(other.to_string()),
    }
}

/// An account, as it describes itself to the interface.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct Me {
    pub id: i64,
    pub username: String,
    pub display_name: String,
    pub email: Option<String>,
    /// `admin`, `user` or `viewer`.  A string rather than the enum, so that `bt-auth` does not
    /// have to depend on the API's schema machinery to be a vocabulary.
    pub role: String,
    /// Whether this account may change anything.  The interface uses it to grey buttons out; the
    /// server enforces it regardless, which is what makes greying them out an affordance rather
    /// than a control.
    pub may_write: bool,
    /// Whether there is a picture to fetch.  Said here so a page does not have to find out by
    /// asking for one and being told there is not.
    pub has_avatar: bool,
    /// Which brewery this account brews in, if any.
    pub brewery_id: Option<i64>,
    /// Whether this account may manage the server rather than only its own brewery.
    pub superuser: bool,
}

impl Me {
    /// Fill in whether this account has a picture, which `From` cannot do because it asks the
    /// database.
    pub(crate) async fn with_avatar(mut self, authority: &Authority) -> Self {
        self.has_avatar = bt_auth::accounts::has_avatar(authority.store(), self.id).await.unwrap_or(false);
        self
    }
}

impl From<bt_auth::Account> for Me {
    fn from(account: bt_auth::Account) -> Self {
        Me {
            id: account.id,
            username: account.username,
            display_name: account.display_name,
            email: account.email,
            role: account.role.as_str().to_owned(),
            may_write: account.role.may_write(),
            has_avatar: false,
            brewery_id: account.brewery_id,
            superuser: account.superuser,
        }
    }
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct Credentials {
    pub username: String,
    pub password: String,
}

/// Whether this server still needs its first account.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct SetupState {
    pub needed: bool,
}

async fn setup_needed(State(state): State<AppState>) -> ApiResult<Json<SetupState>> {
    Ok(Json(SetupState { needed: authority_of(&state)?.needs_setup().await }))
}

/// Make the first account, which is an admin.
///
/// Gone once one exists -- not refused, *gone*: there is no such thing as a second first account,
/// and 410 says that more honestly than 403 does.  There is no default password anywhere, which
/// is why this route has to exist at all.
async fn setup(
    State(state): State<AppState>,
    parts: Parts,
    Json(credentials): Json<Credentials>,
) -> ApiResult<Response> {
    let authority = authority_of(&state)?;
    check_origin(&parts)?;
    if !authority.needs_setup().await {
        return Err(ApiError::Gone("this server already has an account".to_owned()));
    }

    let account = accounts::create(
        authority.store(),
        NewAccount {
            username: credentials.username.clone(),
            email: None,
            display_name: None,
            password: Secret::new(credentials.password.clone()),
            role: Role::Admin,
        },
    )
    .await
    .map_err(refusal)?;

    // The first account is the server's superuser, and gets a brewery of its own so a
    // single-person install is exactly what it was before breweries existed.
    if let Some(tenancy) = crate::principal::tenancy_of(&state) {
        let brewery =
            bt_auth::brewery::create(authority.store(), &account.username, tenancy.backend()).await.map_err(refusal)?;
        bt_auth::brewery::place_account(authority.store(), account.id, brewery.id).await.map_err(refusal)?;
        bt_auth::brewery::set_superuser(authority.store(), account.id, true).await.map_err(refusal)?;
        tenancy.provision(&brewery).await.map_err(|error| {
            // The account exists and can sign in; the library says what went wrong rather than
            // the setup page pretending it all worked.
            tracing::error!(%error, "could not provision the first brewery");
            ApiError::Internal(format!("the first brewery could not be prepared: {error}"))
        })?;
    }

    let origin = whence(&parts, authority);
    audit::record(
        authority.store(),
        audit::Event::new(action::ACCOUNT_CREATED, Outcome::Ok)
            .by(account.id, &account.username)
            .about("account", account.id)
            .from(&origin),
    )
    .await
    .map_err(refusal)?;

    // Signed in straight away: having just proved they chose the password, asking for it again
    // would be theatre.
    sign_in(authority, &credentials, &origin).await
}

async fn login(
    State(state): State<AppState>,
    parts: Parts,
    Json(credentials): Json<Credentials>,
) -> ApiResult<Response> {
    let authority = authority_of(&state)?;
    check_origin(&parts)?;
    let origin = whence(&parts, authority);
    sign_in(authority, &credentials, &origin).await
}

pub(crate) async fn sign_in(
    authority: &Authority,
    credentials: &Credentials,
    origin: &audit::Origin,
) -> ApiResult<Response> {
    let (session, token) =
        sessions::login(authority.store(), &credentials.username, &Secret::new(credentials.password.clone()), origin)
            .await
            .map_err(refusal)?;

    let cookie = principal::session_cookie(token.expose(), authority.secure_cookie());
    let me = Me::from(session.account).with_avatar(authority).await;
    Ok((StatusCode::OK, [(SET_COOKIE, cookie)], Json(me)).into_response())
}

/// End this session.
///
/// Always succeeds.  A request with no session, or one already ended, has nothing to report: the
/// caller wanted to not be signed in, and they are not.
async fn logout(State(state): State<AppState>, parts: Parts) -> ApiResult<Response> {
    let authority = authority_of(&state)?;
    check_origin(&parts)?;
    if let Some(token) = principal::carried_token(&parts) {
        let origin = whence(&parts, authority);
        sessions::logout(authority.store(), &token, &origin).await.map_err(refusal)?;
    }
    let cookie = principal::cleared_cookie(authority.secure_cookie());
    Ok((StatusCode::NO_CONTENT, [(SET_COOKIE, cookie)]).into_response())
}

async fn me(State(state): State<AppState>, parts: Parts) -> ApiResult<Json<Me>> {
    let authority = authority_of(&state)?;
    let principal = authority.resolve(&parts).await.ok_or(ApiError::Unauthenticated)?;
    let id = principal.account_id().ok_or(ApiError::Unauthenticated)?;
    let account = accounts::by_id(authority.store(), id).await.map_err(refusal)?.ok_or(ApiError::Unauthenticated)?;
    Ok(Json(Me::from(account).with_avatar(authority).await))
}

/// What one may change about oneself.
///
/// Not the role, not the status, and not the username.  The first two are somebody else's to
/// grant and the third is what the audit log's older rows name.
#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct OwnDetails {
    pub display_name: Option<String>,
    /// An empty string clears it.
    pub email: Option<String>,
}

async fn amend_me(State(state): State<AppState>, parts: Parts, Json(details): Json<OwnDetails>) -> ApiResult<Json<Me>> {
    let authority = authority_of(&state)?;
    check_origin(&parts)?;
    let principal = authority.resolve(&parts).await.ok_or(ApiError::Unauthenticated)?;
    let id = principal.account_id().ok_or(ApiError::Unauthenticated)?;

    accounts::set_details(authority.store(), id, details.display_name.as_deref(), details.email.as_deref())
        .await
        .map_err(refusal)?;
    let account = accounts::by_id(authority.store(), id).await.map_err(refusal)?.ok_or(ApiError::Unauthenticated)?;
    Ok(Json(Me::from(account).with_avatar(authority).await))
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct PasswordChange {
    pub current: String,
    pub new: String,
}

/// Change one's own password, and throw every other session out.
///
/// The current password is asked for again even though the caller is signed in, because a session
/// left open on a shared machine should not be enough to take an account over.
async fn change_password(
    State(state): State<AppState>,
    parts: Parts,
    Json(change): Json<PasswordChange>,
) -> ApiResult<Response> {
    let authority = authority_of(&state)?;
    check_origin(&parts)?;
    let principal = authority.resolve(&parts).await.ok_or(ApiError::Unauthenticated)?;
    let id = principal.account_id().ok_or(ApiError::Unauthenticated)?;

    let current = Secret::new(change.current);
    if !accounts::verify_password(authority.store(), id, &current).await.map_err(refusal)? {
        return Err(ApiError::Unauthenticated);
    }
    accounts::set_password(authority.store(), id, &Secret::new(change.new)).await.map_err(refusal)?;

    // The session that asked keeps going; every other one is a session issued under a password
    // that no longer exists.
    let keeping = principal.session_ref().map(str::to_owned);
    sessions::revoke_all(authority.store(), id, keeping.as_deref()).await.map_err(refusal)?;

    let origin = whence(&parts, authority);
    audit::record(
        authority.store(),
        audit::Event::new(action::PASSWORD_CHANGED, Outcome::Ok)
            .by(id, principal.label())
            .from(&audit::Origin { session_ref: keeping, ..origin }),
    )
    .await
    .map_err(refusal)?;

    Ok(StatusCode::NO_CONTENT.into_response())
}
