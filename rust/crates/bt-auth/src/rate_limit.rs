// SPDX-License-Identifier: GPL-3.0-or-later
//
// bt-auth/src/rate_limit.rs is part of Brewtarget, and is copyright the following authors 2026:
//   • The Brewtarget contributors
//
// Brewtarget is free software: you can redistribute it and/or modify it under the terms of the GNU General Public
// License as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later
// version.  See <http://www.gnu.org/licenses/>.

//! Login rate limiting: per account and per source, with a lockout after repeated failures.
//!
//! Counted in its own table rather than in `audit_event`, because the two have nothing in common
//! but their shape: this one is hot, tiny and pruned in minutes, where an audit row is kept for a
//! year (`PLAN.md` Appendix A).
//!
//! A lockout is never reported as a lockout.  The caller is told the same thing a wrong password
//! is told, because "this account is locked" confirms the account exists.

use bt_store::dispatch;

use crate::{AuthError, AuthStore, now_ms};

/// How far back failures are counted.
pub const WINDOW_MS: i64 = 15 * 60 * 1000;
/// How many failures against one account close it, within the window.
pub const PER_ACCOUNT: i64 = 10;
/// How many failures from one source close it.  Higher, because a household shares an address.
pub const PER_SOURCE: i64 = 30;

/// Whether this attempt may be tried at all.
pub async fn check(auth: &AuthStore, username_key: &str, ip: Option<&str>) -> Result<(), AuthError> {
    let since = now_ms() - WINDOW_MS;
    if failures(auth, "username_key", Some(username_key), since).await? >= PER_ACCOUNT {
        return Err(AuthError::RateLimited);
    }
    if let Some(ip) = ip
        && failures(auth, "ip", Some(ip), since).await? >= PER_SOURCE
    {
        return Err(AuthError::RateLimited);
    }
    Ok(())
}

async fn failures(auth: &AuthStore, column: &str, value: Option<&str>, since: i64) -> Result<i64, AuthError> {
    // `column` is one of two literals chosen here, never anything a caller supplies.
    let store = auth.store();
    let sql = store
        .placeholders(&format!("SELECT COUNT(*) FROM login_attempt WHERE {column} = ? AND at >= ? AND successful = 0"));
    let (count,): (i64,) =
        dispatch!(store, |pool| { sqlx::query_as(&sql).bind(value).bind(since).fetch_one(pool).await })?;
    Ok(count)
}

/// Write down how an attempt went.
pub async fn record(
    auth: &AuthStore,
    username_key: Option<&str>,
    ip: Option<&str>,
    successful: bool,
) -> Result<(), AuthError> {
    let store = auth.store();
    let sql = store.placeholders("INSERT INTO login_attempt (at, username_key, ip, successful) VALUES (?, ?, ?, ?)");
    dispatch!(store, |pool| {
        sqlx::query(&sql)
            .bind(now_ms())
            .bind(username_key)
            .bind(ip)
            .bind(i32::from(successful))
            .execute(pool)
            .await
            .map(|_| ())
    })?;
    Ok(())
}

/// Forget an account's failures, which a successful login does.
pub async fn clear(auth: &AuthStore, username_key: &str) -> Result<(), AuthError> {
    let store = auth.store();
    let sql = store.placeholders("DELETE FROM login_attempt WHERE username_key = ? AND successful = 0");
    dispatch!(store, |pool| { sqlx::query(&sql).bind(username_key).execute(pool).await.map(|_| ()) })?;
    Ok(())
}

/// Drop attempts older than the window.  Called on the way through, so the table stays small
/// without needing a job of its own.
pub async fn prune(auth: &AuthStore) -> Result<(), AuthError> {
    let store = auth.store();
    let sql = store.placeholders("DELETE FROM login_attempt WHERE at < ?");
    dispatch!(store, |pool| { sqlx::query(&sql).bind(now_ms() - WINDOW_MS).execute(pool).await.map(|_| ()) })?;
    Ok(())
}
