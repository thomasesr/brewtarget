// SPDX-License-Identifier: GPL-3.0-or-later
//
// bt-auth/src/audit.rs is part of Brewtarget, and is copyright the following authors 2026:
//   • The Brewtarget contributors
//
// Brewtarget is free software: you can redistribute it and/or modify it under the terms of the GNU General Public
// License as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later
// version.  See <http://www.gnu.org/licenses/>.

//! The record of what was done, by whom, and when.
//!
//! Append-only, and append-only by grant rather than by good intentions: the runtime role is given
//! `INSERT` and `SELECT` here and nothing else, and the pruner runs as the provisioning role.
//!
//! What is **not** here is every edit a brewer makes.  The recipe tables edit in place, so that
//! would be a row per keystroke, and those rows would carry brewing data into the one store shared
//! across tenants.  Coarse lifecycle events say what an account did; field-level history, if it is
//! ever wanted, belongs in the tenant's own store (`PLAN.md` Appendix A).

use bt_store::dispatch;
use serde::Serialize;

use crate::{AuthError, AuthStore, now_ms};

/// How an action turned out.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Outcome {
    Ok,
    /// Refused: a wrong password, a role without the right, a locked recipe.
    Denied,
    /// Went wrong here rather than in the request.
    Error,
}

impl Outcome {
    pub fn as_str(self) -> &'static str {
        match self {
            Outcome::Ok => "ok",
            Outcome::Denied => "denied",
            Outcome::Error => "error",
        }
    }
}

/// The actions worth a row.
pub mod action {
    pub const LOGIN: &str = "login";
    pub const LOGIN_FAILED: &str = "login_failed";
    pub const LOGOUT: &str = "logout";
    pub const SESSION_EXPIRED: &str = "session_expired";
    pub const LOCKOUT: &str = "lockout";

    pub const ACCOUNT_CREATED: &str = "account_created";
    pub const ACCOUNT_DISABLED: &str = "account_disabled";
    pub const ACCOUNT_DELETED: &str = "account_deleted";
    pub const PASSWORD_CHANGED: &str = "password_changed";
    pub const PASSWORD_RESET: &str = "password_reset";
    pub const ROLE_CHANGED: &str = "role_changed";
    pub const AVATAR_CHANGED: &str = "avatar_changed";
}

/// Where a request came from, as far as the audit log cares.
#[derive(Debug, Clone, Default)]
pub struct Origin {
    pub ip: Option<String>,
    pub user_agent: Option<String>,
    /// Which session did it.  A copy of the session's stored hash rather than a foreign key: the
    /// session is deleted at logout and the record of what it did has to outlive it.
    pub session_ref: Option<String>,
}

/// One thing that happened.
#[derive(Debug, Clone, Default)]
pub struct Event {
    pub actor_id: Option<i64>,
    /// The username as it was typed, so a failure against a name that matches no account is still
    /// legible -- and so the row stays readable after the account it names is deleted.
    pub actor_label: Option<String>,
    pub action: &'static str,
    pub outcome: Option<Outcome>,
    pub origin: Origin,
    pub target_type: Option<String>,
    pub target_id: Option<String>,
    /// Bounded JSON.  Never content, never a credential.
    pub detail: Option<String>,
}

impl Event {
    pub fn new(action: &'static str, outcome: Outcome) -> Self {
        Event { action, outcome: Some(outcome), ..Default::default() }
    }

    pub fn by(mut self, actor_id: i64, label: impl Into<String>) -> Self {
        self.actor_id = Some(actor_id);
        self.actor_label = Some(label.into());
        self
    }

    pub fn labelled(mut self, label: impl Into<String>) -> Self {
        self.actor_label = Some(label.into());
        self
    }

    pub fn from(mut self, origin: &Origin) -> Self {
        self.origin = origin.clone();
        self
    }

    pub fn about(mut self, kind: impl Into<String>, id: impl std::fmt::Display) -> Self {
        self.target_type = Some(kind.into());
        self.target_id = Some(id.to_string());
        self
    }
}

/// Write one row.
///
/// Returns its failure rather than swallowing it.  A server that cannot write its audit log is
/// not a server that should carry on as though it had: the caller decides, and for the security
/// events it decides to fail the request.
pub async fn record(auth: &AuthStore, event: Event) -> Result<(), AuthError> {
    let store = auth.store();
    let sql = store.placeholders(
        "INSERT INTO audit_event
            (at, actor_id, actor_label, action, outcome, ip, user_agent, session_ref,
             target_type, target_id, detail)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
    );
    let outcome = event.outcome.unwrap_or(Outcome::Ok).as_str();
    dispatch!(store, |pool| {
        sqlx::query(&sql)
            .bind(now_ms())
            .bind(event.actor_id)
            .bind(&event.actor_label)
            .bind(event.action)
            .bind(outcome)
            .bind(&event.origin.ip)
            .bind(&event.origin.user_agent)
            .bind(&event.origin.session_ref)
            .bind(&event.target_type)
            .bind(&event.target_id)
            .bind(&event.detail)
            .execute(pool)
            .await
            .map(|_| ())
    })?;
    Ok(())
}

/// One row of the log, as an admin reads it.
#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct Record {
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

/// The most recent rows, newest first.
///
/// `session_ref` is not among the columns.  It is a session's stored hash, and an admin reading
/// the log has no use for it that is worth handing out a value sessions are looked up by.
pub async fn recent(auth: &AuthStore, limit: i64) -> Result<Vec<Record>, AuthError> {
    let store = auth.store();
    let sql = store.placeholders(
        "SELECT id, at, actor_id, actor_label, action, outcome, ip, user_agent,
                target_type, target_id, detail
         FROM audit_event ORDER BY id DESC LIMIT ?",
    );
    Ok(dispatch!(store, |pool| { sqlx::query_as::<_, Record>(&sql).bind(limit.clamp(1, 1000)).fetch_all(pool).await })?)
}

/// Drop rows older than `retain_days`, which is what keeps the table from growing for ever.
pub async fn prune(auth: &AuthStore, retain_days: i64) -> Result<u64, AuthError> {
    let store = auth.store();
    let sql = store.placeholders("DELETE FROM audit_event WHERE at < ?");
    let before = now_ms() - retain_days.max(1) * 24 * 60 * 60 * 1000;
    Ok(dispatch!(store, |pool| {
        sqlx::query(&sql).bind(before).execute(pool).await.map(|done| done.rows_affected())
    })?)
}

/// Which rows an admin is asking for.
///
/// Paged by id rather than by offset: the log is written to while it is being read, and an
/// `OFFSET` into a table that is growing at the front shows some rows twice and skips others.
/// `before` is the id of the last row of the previous page.
#[derive(Debug, Clone, Default)]
pub struct Filter {
    pub before: Option<i64>,
    pub actor_id: Option<i64>,
    pub action: Option<String>,
    /// Inclusive, in milliseconds since the epoch.
    pub since: Option<i64>,
    pub until: Option<i64>,
    pub limit: i64,
}

/// The rows matching `filter`, newest first.
pub async fn search(auth: &AuthStore, filter: &Filter) -> Result<Vec<Record>, AuthError> {
    let mut conditions: Vec<&str> = Vec::new();
    if filter.before.is_some() {
        conditions.push("id < ?");
    }
    if filter.actor_id.is_some() {
        conditions.push("actor_id = ?");
    }
    if filter.action.is_some() {
        conditions.push("action = ?");
    }
    if filter.since.is_some() {
        conditions.push("at >= ?");
    }
    if filter.until.is_some() {
        conditions.push("at <= ?");
    }
    let where_clause =
        if conditions.is_empty() { String::new() } else { format!(" WHERE {}", conditions.join(" AND ")) };

    let store = auth.store();
    let sql = store.placeholders(&format!(
        "SELECT id, at, actor_id, actor_label, action, outcome, ip, user_agent,
                target_type, target_id, detail
         FROM audit_event{where_clause} ORDER BY id DESC LIMIT ?"
    ));
    let limit = filter.limit.clamp(1, 1000);

    // Built inside the dispatch: a query is typed to one backend the moment it exists.
    Ok(dispatch!(store, |pool| {
        let mut query = sqlx::query_as::<_, Record>(&sql);
        if let Some(before) = filter.before {
            query = query.bind(before);
        }
        if let Some(actor) = filter.actor_id {
            query = query.bind(actor);
        }
        if let Some(action) = &filter.action {
            query = query.bind(action);
        }
        if let Some(since) = filter.since {
            query = query.bind(since);
        }
        if let Some(until) = filter.until {
            query = query.bind(until);
        }
        query.bind(limit).fetch_all(pool).await
    })?)
}
