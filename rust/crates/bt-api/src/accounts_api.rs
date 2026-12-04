// SPDX-License-Identifier: GPL-3.0-or-later
//
// bt-api/src/accounts_api.rs is part of Brewtarget, and is copyright the following authors 2026:
//   • The Brewtarget contributors
//
// Brewtarget is free software: you can redistribute it and/or modify it under the terms of the GNU General Public
// License as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later
// version.  See <http://www.gnu.org/licenses/>.

//! Managing accounts and reading the audit log, both of which only an admin may do.
//!
//! These sit **inside** the session guard, unlike `auth_api.rs`: there is nothing here you do
//! before you have a session. The guard has already settled that the caller is signed in, may
//! write, and came from this site; what is left is whether they are an admin, and whether what
//! they are asking for would lock everybody out.
//!
//! Only compiled with the `auth` feature; `principal.rs` declares it, so there is no `cfg` here.

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use bt_auth::audit::{self, Outcome, action};
use bt_auth::{NewAccount, Role, Secret, Status, accounts, sessions};
use serde::{Deserialize, Serialize};

use crate::principal::Authority;
use crate::principal::auth_api::{Credentials, Me, refusal};
use crate::{ApiError, ApiResult, AppState, Principal};

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/accounts", get(list).post(create))
        .route("/accounts/{id}", get(read).patch(amend).delete(remove))
        .route("/accounts/{id}/password", post(reset_password))
        .route("/audit", get(audit_log))
}

/// The authority, and the caller's right to be here.
///
/// Every route in this file begins with this. Authorisation is server-side on every route: the
/// interface hiding the Accounts screen from a `user` is a courtesy, not a control.
fn as_admin<'a>(state: &'a AppState, principal: &Principal) -> ApiResult<&'a Authority> {
    if !principal.is_admin() {
        return Err(ApiError::Forbidden("only an admin may manage accounts".to_owned()));
    }
    state.authority().ok_or_else(|| ApiError::Internal("authentication is not configured".to_owned()))
}

/// Refuse a change that would leave nobody able to administer this server.
///
/// First-run setup is gone the moment an account exists, so a server with no active admin cannot
/// make one: the way back in would be editing the database by hand. The check is here rather than
/// in `bt-auth` because it is a policy about this server, not a rule about the table.
async fn keeping_an_admin(authority: &Authority, target: i64, still_admin: bool) -> ApiResult<()> {
    let account = accounts::by_id(authority.store(), target)
        .await
        .map_err(refusal)?
        .ok_or_else(|| ApiError::NotFound(format!("no account {target}")))?;
    let was_admin = account.role == Role::Admin && account.status == Status::Active;
    if !was_admin || still_admin {
        return Ok(());
    }
    let remaining = accounts::active_admins(authority.store()).await.map_err(refusal)?;
    if remaining <= 1 {
        return Err(ApiError::Forbidden(
            "this is the last admin who can still sign in: make another one first".to_owned(),
        ));
    }
    Ok(())
}

async fn note(authority: &Authority, principal: &Principal, what: &'static str, target: i64) -> ApiResult<()> {
    let mut event = audit::Event::new(what, Outcome::Ok).about("account", target);
    if let Some(id) = principal.account_id() {
        event = event.by(id, principal.label());
    }
    event.origin.session_ref = principal.session_ref().map(str::to_owned);
    audit::record(authority.store(), event).await.map_err(refusal)
}

async fn list(State(state): State<AppState>, principal: Principal) -> ApiResult<Json<Vec<Me>>> {
    let authority = as_admin(&state, &principal)?;
    let scope = scope_of(&state, &principal).await?;
    let accounts = accounts::list(authority.store()).await.map_err(refusal)?;
    let mut everyone = Vec::with_capacity(accounts.len());
    for account in accounts {
        if !scope.holds(&account) {
            continue;
        }
        everyone.push(Me::from(account).with_avatar(authority).await);
    }
    Ok(Json(everyone))
}

/// Which accounts an admin may see and change.
///
/// A superuser sees the server; everybody else sees their own brewery and no other.  The check
/// is server-side on every route, so hiding a row in the interface is never the control.
struct Scope {
    brewery: Option<i64>,
}

impl Scope {
    fn holds(&self, account: &bt_auth::Account) -> bool {
        match self.brewery {
            None => true,
            Some(id) => account.brewery_id == Some(id),
        }
    }
}

async fn scope_of(state: &AppState, principal: &Principal) -> ApiResult<Scope> {
    if principal.is_superuser() {
        return Ok(Scope { brewery: None });
    }
    // A server with no tenancy is the pinned single-store mode: there is one library and every
    // administrator administers it, exactly as before breweries existed.
    let Some(tenancy) = crate::principal::tenancy_of(state) else {
        return Ok(Scope { brewery: None });
    };
    let brewery = crate::principal::tenants_api::own(tenancy.as_ref(), principal).await?;
    Ok(Scope { brewery: Some(brewery.id) })
}

/// Refuse to touch an account that is not in the caller's brewery.
async fn within(state: &AppState, principal: &Principal, target: i64, authority: &Authority) -> ApiResult<()> {
    let Some(account) = accounts::by_id(authority.store(), target).await.map_err(refusal)? else {
        return Err(ApiError::NotFound(format!("no account {target}")));
    };
    if scope_of(state, principal).await?.holds(&account) {
        Ok(())
    } else {
        Err(ApiError::Forbidden("that account is not in your brewery".to_owned()))
    }
}

async fn read(State(state): State<AppState>, principal: Principal, Path(id): Path<i64>) -> ApiResult<Json<Me>> {
    let authority = as_admin(&state, &principal)?;
    within(&state, &principal, id, authority).await?;
    let account = accounts::by_id(authority.store(), id)
        .await
        .map_err(refusal)?
        .ok_or_else(|| ApiError::NotFound(format!("no account {id}")))?;
    Ok(Json(Me::from(account)))
}

/// What an admin sends to make an account.
#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct NewAccountRequest {
    #[serde(flatten)]
    pub credentials: Credentials,
    pub email: Option<String>,
    pub display_name: Option<String>,
    /// `admin`, `user` or `viewer`.  Defaults to `user`: the role that can do the least while
    /// still being able to brew is the right thing to get by not saying.
    pub role: Option<String>,
    /// Which brewery a superuser is putting the account in.  An ordinary admin's new account is
    /// always in their own brewery and this is ignored.
    pub brewery_id: Option<i64>,
}

async fn create(
    State(state): State<AppState>,
    principal: Principal,
    Json(wanted): Json<NewAccountRequest>,
) -> ApiResult<Response> {
    let authority = as_admin(&state, &principal)?;
    let role = match wanted.role.as_deref() {
        Some(named) => Role::parse(named).map_err(refusal)?,
        None => Role::User,
    };
    let account = accounts::create(
        authority.store(),
        NewAccount {
            username: wanted.credentials.username,
            email: wanted.email,
            display_name: wanted.display_name,
            password: Secret::new(wanted.credentials.password),
            role,
        },
    )
    .await
    .map_err(refusal)?;

    // An account outside a brewery can sign in to nothing.  A superuser may name the brewery;
    // everybody else can only add to their own.
    let target = match scope_of(&state, &principal).await? {
        Scope { brewery: Some(mine) } => Some(mine),
        Scope { brewery: None } => wanted.brewery_id,
    };
    if let Some(brewery) = target {
        bt_auth::brewery::place_account(authority.store(), account.id, brewery).await.map_err(refusal)?;
    }

    note(authority, &principal, action::ACCOUNT_CREATED, account.id).await?;
    Ok((StatusCode::CREATED, Json(Me::from(account))).into_response())
}

/// What may be changed about an account.
///
/// Not the username: it is what the audit log's older rows name, and renaming it would quietly
/// rewrite who did what.
#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct AccountChange {
    pub role: Option<String>,
    pub status: Option<String>,
    pub display_name: Option<String>,
    /// An empty string clears it.
    pub email: Option<String>,
}

async fn amend(
    State(state): State<AppState>,
    principal: Principal,
    Path(id): Path<i64>,
    Json(change): Json<AccountChange>,
) -> ApiResult<Json<Me>> {
    let authority = as_admin(&state, &principal)?;
    within(&state, &principal, id, authority).await?;

    let role = change.role.as_deref().map(Role::parse).transpose().map_err(refusal)?;
    let status = change.status.as_deref().map(Status::parse).transpose().map_err(refusal)?;
    let still_admin = role.unwrap_or(Role::Admin) == Role::Admin && status.unwrap_or(Status::Active) == Status::Active;
    keeping_an_admin(authority, id, still_admin).await?;

    if change.display_name.is_some() || change.email.is_some() {
        accounts::set_details(authority.store(), id, change.display_name.as_deref(), change.email.as_deref())
            .await
            .map_err(refusal)?;
    }
    if let Some(role) = role {
        accounts::set_role(authority.store(), id, role).await.map_err(refusal)?;
        note(authority, &principal, action::ROLE_CHANGED, id).await?;
        // re-apply per-user DB grants for the new app role (PLAN Appendix B)
        if let Some(tenancy) = crate::principal::tenancy_of(&state) {
            let _ = tenancy.sync_user_role(id).await;
        }
    }
    if let Some(status) = status {
        accounts::set_status(authority.store(), id, status).await.map_err(refusal)?;
        if status == Status::Disabled {
            // Disabled means disabled now, not when their session happens to run out.
            sessions::revoke_all(authority.store(), id, None).await.map_err(refusal)?;
            note(authority, &principal, action::ACCOUNT_DISABLED, id).await?;
            // disable the per-user DB role too (PG NOLOGIN)
            if let Some(tenancy) = crate::principal::tenancy_of(&state) {
                let _ = tenancy.revoke_user_db_role(id).await;
            }
        }
    }

    let account = accounts::by_id(authority.store(), id)
        .await
        .map_err(refusal)?
        .ok_or_else(|| ApiError::NotFound(format!("no account {id}")))?;
    Ok(Json(Me::from(account)))
}

/// Set somebody else's password.
///
/// Their current one is not asked for, because an admin resetting a password is precisely the
/// case where nobody knows it. Every session that account had ends: a password reset the owner
/// did not ask for should not leave a session open that somebody else is using.
#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct PasswordReset {
    pub new: String,
}

async fn reset_password(
    State(state): State<AppState>,
    principal: Principal,
    Path(id): Path<i64>,
    Json(reset): Json<PasswordReset>,
) -> ApiResult<Response> {
    let authority = as_admin(&state, &principal)?;
    within(&state, &principal, id, authority).await?;
    accounts::set_password(authority.store(), id, &Secret::new(reset.new)).await.map_err(refusal)?;
    sessions::revoke_all(authority.store(), id, None).await.map_err(refusal)?;
    note(authority, &principal, action::PASSWORD_RESET, id).await?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

async fn remove(State(state): State<AppState>, principal: Principal, Path(id): Path<i64>) -> ApiResult<Response> {
    let authority = as_admin(&state, &principal)?;
    within(&state, &principal, id, authority).await?;
    keeping_an_admin(authority, id, false).await?;
    // Recorded before it happens, because afterwards there is no account to name -- the row keeps
    // `actor_label`, and this one names the admin who did it rather than the account that went.
    note(authority, &principal, action::ACCOUNT_DELETED, id).await?;
    accounts::delete(authority.store(), id).await.map_err(refusal)?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

/// What to show of the audit log.
///
/// `before` is the id of the last row already seen, which is how the next page is asked for.
/// Paged by id rather than by offset because the log is written to while it is being read.
#[derive(Debug, Deserialize, utoipa::IntoParams)]
pub struct AuditQuery {
    pub before: Option<i64>,
    pub account: Option<i64>,
    pub action: Option<String>,
    pub since: Option<i64>,
    pub until: Option<i64>,
    pub limit: Option<i64>,
}

/// A page of the log, and how to ask for the next one.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct AuditPage {
    pub events: Vec<AuditRecord>,
    /// The `before` to send for the page after this one, or `null` at the end.
    pub next: Option<i64>,
}

/// One row, as an admin reads it.
///
/// `session_ref` is not here.  It is a session's stored hash, and there is no use for it on this
/// screen worth handing out a value sessions are looked up by.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct AuditRecord {
    pub id: i64,
    pub at: i64,
    pub actor_id: Option<i64>,
    pub actor_label: Option<String>,
    pub action: String,
    pub outcome: String,
    pub ip: Option<String>,
    pub user_agent: Option<String>,
    pub target_type: Option<String>,
    pub target_id: Option<String>,
    pub detail: Option<String>,
}

impl From<audit::Record> for AuditRecord {
    fn from(row: audit::Record) -> Self {
        AuditRecord {
            id: row.id,
            at: row.at,
            actor_id: row.actor_id,
            actor_label: row.actor_label,
            action: row.action,
            outcome: row.outcome,
            ip: row.ip,
            user_agent: row.user_agent,
            target_type: row.target_type,
            target_id: row.target_id,
            detail: row.detail,
        }
    }
}

/// The default page, and the most that may be asked for at once.
const PAGE: i64 = 100;
const LARGEST_PAGE: i64 = 1000;

async fn audit_log(
    State(state): State<AppState>,
    principal: Principal,
    axum::extract::Query(query): axum::extract::Query<AuditQuery>,
) -> ApiResult<Json<AuditPage>> {
    let authority = as_admin(&state, &principal)?;
    let limit = query.limit.unwrap_or(PAGE).clamp(1, LARGEST_PAGE);
    let filter = audit::Filter {
        before: query.before,
        actor_id: query.account,
        action: query.action,
        since: query.since,
        until: query.until,
        limit,
    };
    let rows = audit::search(authority.store(), &filter).await.map_err(refusal)?;
    // A full page means there may be more; a short one is the end.  Said this way rather than by
    // counting the whole table, which would be a second query over a table that only grows.
    let next = (rows.len() as i64 == limit).then(|| rows.last().map(|row| row.id)).flatten();
    Ok(Json(AuditPage { events: rows.into_iter().map(AuditRecord::from).collect(), next }))
}
