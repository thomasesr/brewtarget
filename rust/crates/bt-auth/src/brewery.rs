// SPDX-License-Identifier: GPL-3.0-or-later
//
// bt-auth/src/brewery.rs is part of Brewtarget, and is copyright the following authors 2026:
//   • The Brewtarget contributors
//
// Brewtarget is free software: you can redistribute it and/or modify it under the terms of the GNU General Public
// License as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later
// version.  See <http://www.gnu.org/licenses/>.

//! A brewery: what owns a library, and what accounts belong to.
//!
//! The tenant is a brewery rather than an account because brewing is not a solitary activity in
//! the places this has to work. A club, a brewpub or a household wants one library of recipes
//! and several people with different rights over it; one store per account would make sharing a
//! recipe an export and an import.

use bt_store::dispatch;
use serde::{Deserialize, Serialize};

use crate::namespace::{self, Namespace};
use crate::{AuthError, AuthStore, now_ms};

/// Which database a brewery's library lives in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Backend {
    Sqlite,
    Postgres,
    Mariadb,
}

impl Backend {
    pub fn as_str(self) -> &'static str {
        match self {
            Backend::Sqlite => "sqlite",
            Backend::Postgres => "postgres",
            Backend::Mariadb => "mariadb",
        }
    }

    pub fn parse(value: &str) -> Result<Self, AuthError> {
        match value {
            "sqlite" => Ok(Backend::Sqlite),
            "postgres" | "postgresql" => Ok(Backend::Postgres),
            "mariadb" | "mysql" => Ok(Backend::Mariadb),
            other => Err(AuthError::Invalid(format!("{other:?} is not a database this build knows"))),
        }
    }

    /// Which backend a URL names.
    pub fn of_url(url: &str) -> Result<Self, AuthError> {
        Self::parse(url.split(':').next().unwrap_or_default())
    }
}

/// How far along a brewery's library is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    /// Being made: the namespace, the schema and the shipped content.
    Provisioning,
    Ready,
    /// Something went wrong while it was being made, and it is worth saying so rather than
    /// retrying for ever.
    Failed,
    /// On its way out, after the grace period.
    Deleting,
}

impl Status {
    pub fn as_str(self) -> &'static str {
        match self {
            Status::Provisioning => "provisioning",
            Status::Ready => "ready",
            Status::Failed => "failed",
            Status::Deleting => "deleting",
        }
    }

    pub fn parse(value: &str) -> Result<Self, AuthError> {
        match value {
            "provisioning" => Ok(Status::Provisioning),
            "ready" => Ok(Status::Ready),
            "failed" => Ok(Status::Failed),
            "deleting" => Ok(Status::Deleting),
            other => Err(AuthError::Invalid(format!("{other:?} is not a brewery status"))),
        }
    }
}

/// A row of `brewery`.
#[derive(Debug, Clone, sqlx::FromRow)]
pub(crate) struct BreweryRow {
    pub id: i64,
    pub name: String,
    pub namespace: String,
    pub backend: String,
    pub status: String,
    pub schema_version: i32,
    pub created_at: i64,
}

/// A brewery, as everything outside this crate sees one.
#[derive(Debug, Clone, Serialize)]
pub struct Brewery {
    pub id: i64,
    /// What the brewer called it.
    pub name: String,
    /// What its database is called.  Shown to a superuser, who may have to go looking for it.
    pub namespace: String,
    pub backend: Backend,
    pub status: Status,
    pub schema_version: i32,
    pub created_at: i64,
}

impl Brewery {
    /// The namespace, checked.
    ///
    /// Read back through the same gate it was written through, so a row edited by hand cannot
    /// put something into DDL that this server would not have made.
    pub fn namespace(&self) -> Result<Namespace, AuthError> {
        Namespace::parse(&self.namespace)
    }
}

impl TryFrom<BreweryRow> for Brewery {
    type Error = AuthError;

    fn try_from(row: BreweryRow) -> Result<Self, AuthError> {
        Ok(Brewery {
            id: row.id,
            name: row.name,
            namespace: row.namespace,
            backend: Backend::parse(&row.backend)?,
            status: Status::parse(&row.status)?,
            schema_version: row.schema_version,
            created_at: row.created_at,
        })
    }
}

const COLUMNS: &str = "id, name, namespace, backend, status, schema_version, created_at";

/// Make a brewery.
///
/// The name is the brewer's; the namespace is this server's, built from it and from eight hex
/// characters that make it unique -- so two breweries called the same thing need no retry loop.
/// Created `provisioning`, because at this point the row exists and the library does not.
pub async fn create(auth: &AuthStore, name: &str, backend: Backend) -> Result<Brewery, AuthError> {
    let name = name.trim();
    if name.is_empty() {
        return Err(AuthError::Invalid("a brewery needs a name".to_owned()));
    }
    if name.chars().count() > 120 {
        return Err(AuthError::Invalid("that name is too long for a brewery".to_owned()));
    }
    let namespace = Namespace::fresh(name, &namespace::fresh_key()?)?;
    let at = now_ms();

    let store = auth.store();
    let sql = store.placeholders(
        "INSERT INTO brewery (name, slug, namespace, backend, status, schema_version, created_at, updated_at)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
    );
    dispatch!(store, |pool| {
        sqlx::query(&sql)
            .bind(name)
            .bind(namespace.slug())
            .bind(namespace.as_str())
            .bind(backend.as_str())
            .bind(Status::Provisioning.as_str())
            .bind(0_i32)
            .bind(at)
            .bind(at)
            .execute(pool)
            .await
            .map(|_| ())
    })?;

    by_namespace(auth, namespace.as_str())
        .await?
        .ok_or_else(|| AuthError::Internal("the brewery vanished as it was made".to_owned()))
}

async fn one(auth: &AuthStore, column: &str, value: &str) -> Result<Option<Brewery>, AuthError> {
    // `column` is one of the literals this module passes, never anything a caller supplies.
    let store = auth.store();
    let sql = store.placeholders(&format!("SELECT {COLUMNS} FROM brewery WHERE {column} = ?"));
    let row =
        dispatch!(store, |pool| { sqlx::query_as::<_, BreweryRow>(&sql).bind(value).fetch_optional(pool).await })?;
    row.map(Brewery::try_from).transpose()
}

pub async fn by_namespace(auth: &AuthStore, namespace: &str) -> Result<Option<Brewery>, AuthError> {
    one(auth, "namespace", namespace).await
}

pub async fn by_id(auth: &AuthStore, id: i64) -> Result<Option<Brewery>, AuthError> {
    let store = auth.store();
    let sql = store.placeholders(&format!("SELECT {COLUMNS} FROM brewery WHERE id = ?"));
    let row = dispatch!(store, |pool| { sqlx::query_as::<_, BreweryRow>(&sql).bind(id).fetch_optional(pool).await })?;
    row.map(Brewery::try_from).transpose()
}

/// Every brewery, oldest first.  What a superuser's screen shows.
pub async fn list(auth: &AuthStore) -> Result<Vec<Brewery>, AuthError> {
    let store = auth.store();
    let sql = format!("SELECT {COLUMNS} FROM brewery ORDER BY id");
    let rows = dispatch!(store, |pool| { sqlx::query_as::<_, BreweryRow>(&sql).fetch_all(pool).await })?;
    rows.into_iter().map(Brewery::try_from).collect()
}

pub async fn count(auth: &AuthStore) -> Result<i64, AuthError> {
    let store = auth.store();
    let (count,): (i64,) =
        dispatch!(store, |pool| { sqlx::query_as("SELECT COUNT(*) FROM brewery").fetch_one(pool).await })?;
    Ok(count)
}

/// Say how far along a brewery's library is.
pub async fn set_status(auth: &AuthStore, id: i64, status: Status, schema_version: i32) -> Result<(), AuthError> {
    let store = auth.store();
    let sql = store.placeholders("UPDATE brewery SET status = ?, schema_version = ?, updated_at = ? WHERE id = ?");
    let changed = dispatch!(store, |pool| {
        sqlx::query(&sql)
            .bind(status.as_str())
            .bind(schema_version)
            .bind(now_ms())
            .bind(id)
            .execute(pool)
            .await
            .map(|done| done.rows_affected())
    })?;
    if changed == 0 { Err(AuthError::Invalid(format!("no brewery {id}"))) } else { Ok(()) }
}

/// Put an account in a brewery.
pub async fn place_account(auth: &AuthStore, account_id: i64, brewery_id: i64) -> Result<(), AuthError> {
    let store = auth.store();
    let sql = store.placeholders("UPDATE account SET brewery_id = ?, updated_at = ? WHERE id = ?");
    dispatch!(store, |pool| {
        sqlx::query(&sql).bind(brewery_id).bind(now_ms()).bind(account_id).execute(pool).await.map(|_| ())
    })?;
    Ok(())
}

/// Say whether an account may administer the server, as opposed to its own brewery.
pub async fn set_superuser(auth: &AuthStore, account_id: i64, superuser: bool) -> Result<(), AuthError> {
    let store = auth.store();
    let sql = store.placeholders("UPDATE account SET superuser = ?, updated_at = ? WHERE id = ?");
    dispatch!(store, |pool| {
        sqlx::query(&sql).bind(i64::from(superuser)).bind(now_ms()).bind(account_id).execute(pool).await.map(|_| ())
    })?;
    Ok(())
}

/// Remove a brewery row.
///
/// The namespace is dropped first by the tenancy layer; this only forgets the record.  Accounts
/// that pointed at it are unplaced and disabled by [`crate::accounts::detach_from_brewery`], so
/// a deleted brewery cannot leave anybody able to sign in to nothing.
pub async fn remove(auth: &AuthStore, id: i64) -> Result<(), AuthError> {
    let store = auth.store();
    let sql = store.placeholders("DELETE FROM brewery WHERE id = ?");
    let changed =
        dispatch!(store, |pool| { sqlx::query(&sql).bind(id).execute(pool).await.map(|done| done.rows_affected()) })?;
    if changed == 0 { Err(AuthError::Invalid(format!("no brewery {id}"))) } else { Ok(()) }
}
