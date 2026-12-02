// SPDX-License-Identifier: GPL-3.0-or-later
//
// bt-auth/src/settings.rs is part of Brewtarget, and is copyright the following authors 2026:
//   • The Brewtarget contributors
//
// Brewtarget is free software: you can redistribute it and/or modify it under the terms of the GNU General Public
// License as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later
// version.  See <http://www.gnu.org/licenses/>.

//! What a superuser may switch about the server, as opposed to what a deployment declares.
//!
//! One row per thing, so a second setting needs no migration.  Kept in the auth store because it
//! is the server's, not a brewery's.

use bt_store::dispatch;

use crate::{AuthError, AuthStore, now_ms};

/// Whether this server offers a "create a brewery" button beside "sign in".
///
/// Off by default.  An open server is a server anyone can make work for, so it is the operator's
/// deliberate choice rather than something that happens because nobody turned it off.
pub const REGISTRATION_OPEN: &str = "registration_open";

/// Read a setting, or `None` if it has never been set.
pub async fn get(auth: &AuthStore, name: &str) -> Result<Option<String>, AuthError> {
    let store = auth.store();
    let sql = store.placeholders("SELECT value FROM setting WHERE name = ?");
    let found: Option<(String,)> =
        dispatch!(store, |pool| { sqlx::query_as(&sql).bind(name).fetch_optional(pool).await })?;
    Ok(found.map(|(value,)| value))
}

/// Read a setting as a switch, defaulting to off.
pub async fn enabled(auth: &AuthStore, name: &str) -> Result<bool, AuthError> {
    Ok(get(auth, name).await?.is_some_and(|value| matches!(value.as_str(), "1" | "true" | "yes")))
}

/// Write a setting.
pub async fn set(auth: &AuthStore, name: &str, value: &str) -> Result<(), AuthError> {
    let store = auth.store();
    let now = now_ms();
    // The three backends disagree about upsert syntax; a delete then an insert is one round trip
    // more and is the same on all of them.
    let delete = store.placeholders("DELETE FROM setting WHERE name = ?");
    dispatch!(store, |pool| { sqlx::query(&delete).bind(name).execute(pool).await.map(|_| ()) })?;
    let insert = store.placeholders("INSERT INTO setting (name, value, updated_at) VALUES (?, ?, ?)");
    dispatch!(store, |pool| { sqlx::query(&insert).bind(name).bind(value).bind(now).execute(pool).await.map(|_| ()) })?;
    Ok(())
}

/// Whether a new brewery may be made by anybody who can reach the setup page.
pub async fn registration_open(auth: &AuthStore) -> Result<bool, AuthError> {
    enabled(auth, REGISTRATION_OPEN).await
}
