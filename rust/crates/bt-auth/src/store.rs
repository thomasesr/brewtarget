// SPDX-License-Identifier: GPL-3.0-or-later
//
// bt-auth/src/store.rs is part of Brewtarget, and is copyright the following authors 2026:
//   • The Brewtarget contributors
//
// Brewtarget is free software: you can redistribute it and/or modify it under the terms of the GNU General Public
// License as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later
// version.  See <http://www.gnu.org/licenses/>.

//! The handle on the auth store.
//!
//! A newtype rather than a bare [`bt_store::Store`], and that is the point: the compiler then
//! refuses to pass a brewing handle where an account is being read, or the other way about.  The
//! two stores are separate databases in this design (PLAN.md Appendix A), and nothing should be
//! able to confuse them by being the same type.

use bt_schema::Dialect;
use bt_store::{Store, dispatch};

use crate::AuthError;

/// A handle on the database that holds accounts, sessions and the audit log.
#[derive(Debug, Clone)]
pub struct AuthStore(Store);

impl AuthStore {
    /// Connect to `url`, choosing the backend from its scheme.
    ///
    /// On PostgreSQL and MariaDB the URL is what puts this store in its own namespace: a
    /// `search_path` or a default database settled at connect time rather than with a `SET`
    /// afterwards.
    pub async fn connect(url: &str) -> Result<Self, AuthError> {
        Ok(AuthStore(Store::connect(url).await?))
    }

    /// Wrap a store that is already open.  For tests, which share one in-memory database.
    pub fn from_store(store: Store) -> Self {
        AuthStore(store)
    }

    pub fn dialect(&self) -> Dialect {
        self.0.dialect()
    }

    /// The pool underneath, for the modules in this crate and for tests that check what the
    /// database itself enforces.
    pub fn store(&self) -> &Store {
        &self.0
    }

    /// Bring the auth store up to the current version, creating it if it is empty.
    pub async fn prepare(&self) -> Result<u32, AuthError> {
        let from = self.version().await;
        for version in (from + 1)..=crate::schema::LATEST_VERSION {
            for statement in crate::schema::migration(self.dialect(), version) {
                self.execute(&statement).await?;
            }
            self.set_version(version).await?;
            tracing::info!(version, "auth store migrated");
        }
        Ok(crate::schema::LATEST_VERSION)
    }

    /// The version the store is at, or 0 if it has never been created.
    ///
    /// A database with no `auth_schema_version` table answers with an error rather than a row,
    /// and that error *is* the answer: there is nothing here yet.  Asking the three backends
    /// what tables they have takes three different questions; asking this one takes none.
    async fn version(&self) -> u32 {
        let found: Result<(i64,), sqlx::Error> = dispatch!(self.0, |pool| {
            sqlx::query_as("SELECT version FROM auth_schema_version").fetch_one(pool).await
        });
        found.map(|(version,)| version as u32).unwrap_or(0)
    }

    async fn set_version(&self, version: u32) -> Result<(), AuthError> {
        let sql = self.0.placeholders("UPDATE auth_schema_version SET version = ?");
        dispatch!(self.0, |pool| { sqlx::query(&sql).bind(i64::from(version)).execute(pool).await.map(|_| ()) })?;
        Ok(())
    }

    async fn execute(&self, statement: &str) -> Result<(), AuthError> {
        dispatch!(self.0, |pool| { sqlx::query(statement).execute(pool).await.map(|_| ()) })?;
        Ok(())
    }
}
