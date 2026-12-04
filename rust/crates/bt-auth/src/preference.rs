// SPDX-License-Identifier: GPL-3.0-or-later
//
// bt-auth/src/preference.rs is part of Brewtarget, and is copyright the following authors 2026:
//   • The Brewtarget contributors
//
// Brewtarget is free software: you can redistribute it and/or modify it under the terms of the GNU General Public
// License as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later
// version.  See <http://www.gnu.org/licenses/>.

//! Per-user preferences: **one JSON document per user** in `bt_auth`.
//!
//! `preference(user_id PRIMARY KEY, settings JSON, updated_at)`.  `user_id` is `account.id`.
//! `settings` is a single serialized blob; schema lives in `bt-api`, validated before write.
//! Stored in **`bt_auth`**, never `preferences.json`, never a brewing table; reached through the
//! auth pool, **not** a per-user brewing role; **not** per-brewery.  No migration of legacy data.

use bt_schema::Dialect;
use bt_store::dispatch;

use crate::{AuthError, AuthStore, now_ms};

/// The serialized `settings` JSON for `user_id`, or `None` if the user has no row.
pub async fn get(auth: &AuthStore, user_id: i64) -> Result<Option<String>, AuthError> {
    let store = auth.store();
    let sql = store.placeholders("SELECT settings FROM preference WHERE user_id = ?");
    let found: Option<(String,)> =
        dispatch!(store, |pool| { sqlx::query_as(&sql).bind(user_id).fetch_optional(pool).await })?;
    Ok(found.map(|(s,)| s))
}

/// Upsert the `settings` JSON for `user_id`.
pub async fn set(auth: &AuthStore, user_id: i64, settings: &str) -> Result<(), AuthError> {
    let store = auth.store();
    let sql = match auth.dialect() {
        Dialect::Mariadb => store.placeholders(
            "INSERT INTO preference (user_id, settings, updated_at) VALUES (?, ?, ?)
             ON DUPLICATE KEY UPDATE settings = VALUES(settings), updated_at = VALUES(updated_at)",
        ),
        _ => store.placeholders(
            "INSERT INTO preference (user_id, settings, updated_at) VALUES (?, ?, ?)
             ON CONFLICT (user_id) DO UPDATE SET settings = excluded.settings, updated_at = excluded.updated_at",
        ),
    };
    let at = now_ms();
    dispatch!(store, |pool| {
        sqlx::query(&sql).bind(user_id).bind(settings).bind(at).execute(pool).await.map(|_| ())
    })?;
    Ok(())
}
