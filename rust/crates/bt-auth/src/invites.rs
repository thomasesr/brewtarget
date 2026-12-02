// SPDX-License-Identifier: GPL-3.0-or-later
//
// bt-auth/src/invites.rs is part of Brewtarget, and is copyright the following authors 2026:
//   • The Brewtarget contributors
//
// Brewtarget is free software: you can redistribute it and/or modify it under the terms of the GNU General Public
// License as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later
// version.  See <http://www.gnu.org/licenses/>.

//! Invitations into a brewery.
//!
//! A token is shown once, in the answer to the request that made it.  What is stored is its
//! SHA-256, never the token itself, so a copy of the auth database is not a set of keys.

use bt_store::dispatch;
use serde::Serialize;

use crate::{AuthError, AuthStore, Role, now_ms, sessions};

/// How long an invitation lasts unless asked for otherwise.
pub const DEFAULT_DAYS: i64 = 7;
const DAY_MS: i64 = 24 * 60 * 60 * 1000;

/// A row of `invite`, as an admin sees one.
#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct Invite {
    pub id: i64,
    pub brewery_id: i64,
    pub role: String,
    pub label: Option<String>,
    pub created_at: i64,
    pub expires_at: i64,
    pub accepted_at: Option<i64>,
    pub accepted_by: Option<i64>,
}

/// A made invitation, with the token the caller may show once.
#[derive(Debug, Clone, Serialize)]
pub struct Made {
    pub invite: Invite,
    pub token: String,
}

const COLUMNS: &str = "id, brewery_id, role, label, created_at, expires_at, accepted_at, accepted_by";

/// 256 bits from the operating system, as lower case hex.
fn fresh_token() -> Result<String, AuthError> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|error| AuthError::Internal(format!("no randomness: {error}")))?;
    use std::fmt::Write;
    let mut hex = String::with_capacity(64);
    for byte in bytes {
        let _ = write!(hex, "{byte:02x}");
    }
    Ok(hex)
}

/// Make an invitation into one brewery.
pub async fn create(
    auth: &AuthStore,
    brewery_id: i64,
    role: Role,
    created_by: i64,
    label: Option<&str>,
    days: i64,
) -> Result<Made, AuthError> {
    let token = fresh_token()?;
    let now = now_ms();
    let store = auth.store();
    let sql = store.placeholders(
        "INSERT INTO invite (token_sha256, brewery_id, role, created_by, label, created_at, expires_at)
         VALUES (?, ?, ?, ?, ?, ?, ?)",
    );
    let fingerprint = sessions::fingerprint(&token);
    dispatch!(store, |pool| {
        sqlx::query(&sql)
            .bind(&fingerprint)
            .bind(brewery_id)
            .bind(role.as_str())
            .bind(created_by)
            .bind(label)
            .bind(now)
            .bind(now + days.max(1) * DAY_MS)
            .execute(pool)
            .await
            .map(|_| ())
    })?;
    let invite = one_by_token_hash(auth, &fingerprint)
        .await?
        .ok_or_else(|| AuthError::Internal("the invitation vanished as it was made".to_owned()))?;
    Ok(Made { invite, token })
}

async fn one_by_token_hash(auth: &AuthStore, hash: &str) -> Result<Option<Invite>, AuthError> {
    let store = auth.store();
    let sql = store.placeholders(&format!("SELECT {COLUMNS} FROM invite WHERE token_sha256 = ?"));
    Ok(dispatch!(store, |pool| { sqlx::query_as::<_, Invite>(&sql).bind(hash).fetch_optional(pool).await })?)
}

/// Every live or spent invitation into one brewery, newest first.
pub async fn list(auth: &AuthStore, brewery_id: i64) -> Result<Vec<Invite>, AuthError> {
    let store = auth.store();
    let sql = store.placeholders(&format!("SELECT {COLUMNS} FROM invite WHERE brewery_id = ? ORDER BY id DESC"));
    Ok(dispatch!(store, |pool| { sqlx::query_as::<_, Invite>(&sql).bind(brewery_id).fetch_all(pool).await })?)
}

/// Revoke an invitation before it is used.
pub async fn revoke(auth: &AuthStore, brewery_id: i64, id: i64) -> Result<(), AuthError> {
    let store = auth.store();
    let sql = store.placeholders("DELETE FROM invite WHERE id = ? AND brewery_id = ?");
    let changed = dispatch!(store, |pool| {
        sqlx::query(&sql).bind(id).bind(brewery_id).execute(pool).await.map(|done| done.rows_affected())
    })?;
    if changed == 0 { Err(AuthError::Invalid("no such invitation".to_owned())) } else { Ok(()) }
}

/// What accepting an invitation yields.
#[derive(Debug, Clone)]
pub struct Claimed {
    pub id: i64,
    pub brewery_id: i64,
    pub role: Role,
}

/// Take an invitation for use, atomically.
///
/// Expired, revoked, already accepted and never-existed are all one refusal.  The row is marked
/// before the account is made, so two simultaneous accepts cannot both succeed; an account that
/// then fails to be made calls [`release`] to put the invitation back.
pub async fn claim(auth: &AuthStore, token: &str) -> Result<Claimed, AuthError> {
    let fingerprint = sessions::fingerprint(token);
    let now = now_ms();
    let store = auth.store();
    let sql = store.placeholders(
        "UPDATE invite SET accepted_at = ?
         WHERE token_sha256 = ? AND accepted_at IS NULL AND expires_at > ?",
    );
    let changed = dispatch!(store, |pool| {
        sqlx::query(&sql).bind(now).bind(&fingerprint).bind(now).execute(pool).await.map(|done| done.rows_affected())
    })?;
    if changed == 0 {
        return Err(AuthError::Invalid("that invitation is not valid".to_owned()));
    }
    let invite = one_by_token_hash(auth, &fingerprint)
        .await?
        .ok_or_else(|| AuthError::Invalid("that invitation is not valid".to_owned()))?;
    Ok(Claimed { id: invite.id, brewery_id: invite.brewery_id, role: Role::parse(&invite.role)? })
}

/// Put a claimed invitation back after the account could not be made.
pub async fn release(auth: &AuthStore, id: i64) -> Result<(), AuthError> {
    let store = auth.store();
    let sql = store.placeholders("UPDATE invite SET accepted_at = NULL WHERE id = ?");
    dispatch!(store, |pool| { sqlx::query(&sql).bind(id).execute(pool).await.map(|_| ()) })?;
    Ok(())
}

/// Record who accepted an invitation.
pub async fn accepted(auth: &AuthStore, id: i64, account_id: i64) -> Result<(), AuthError> {
    let store = auth.store();
    let sql = store.placeholders("UPDATE invite SET accepted_by = ? WHERE id = ?");
    dispatch!(store, |pool| { sqlx::query(&sql).bind(account_id).bind(id).execute(pool).await.map(|_| ()) })?;
    Ok(())
}
