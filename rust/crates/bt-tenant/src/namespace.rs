// SPDX-License-Identifier: GPL-3.0-or-later
//
// bt-tenant/src/namespace.rs is part of Brewtarget, and is copyright the following authors 2026:
//   • The Brewtarget contributors
//
// Brewtarget is free software: you can redistribute it and/or modify it under the terms of the GNU General Public
// License as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later
// version.  See <http://www.gnu.org/licenses/>.

//! How each backend names and reaches one brewery's library.
//!
//! SQLite is a file, PostgreSQL a schema and MariaDB a database.  The difference is confined to
//! this module: a [`TenantKey`](crate::TenantKey) is the same checked name everywhere, and the
//! URL built here is what makes a connection open *inside* that namespace rather than the
//! server's default one.  It is never changed with a `SET` afterwards -- a pooled connection told
//! once could later be handed to somebody else (`PLAN.md` Appendix B).

use std::path::Path;

use bt_auth::brewery::Backend;
use bt_store::{Store, dispatch};

use crate::{TenantError, TenantKey};

/// The directory a SQLite deployment keeps one file per brewery in.
pub fn users_directory(state_directory: &Path) -> std::path::PathBuf {
    state_directory.join("users")
}

/// The URL that opens `key`'s library on `backend`.
///
/// `base` is the deployment's database URL.  SQLite ignores it: the file is the namespace, and it
/// lives under `users`.  PostgreSQL keeps the database and pins the schema in the connection
/// string.  MariaDB replaces the database name in the path.
pub fn scoped_url(base: &str, backend: Backend, key: &TenantKey, users: &Path) -> Result<String, TenantError> {
    match backend {
        Backend::Sqlite => {
            let path = users.join(key.file_name());
            Ok(format!("sqlite://{}?mode=rwc", path.display()))
        }
        Backend::Postgres => {
            let option = format!("options=-c%20search_path%3D{}", key.as_str());
            let separator = if base.contains('?') { '&' } else { '?' };
            if base.contains("options=") {
                return Err(TenantError::Invalid(
                    "the PostgreSQL URL already sets connection options; put the search_path in the tenant URL, not the base".to_owned(),
                ));
            }
            Ok(format!("{base}{separator}{option}"))
        }
        Backend::Mariadb => maria_url(base, key.as_str()),
    }
}

/// Replace the database in a MariaDB URL with the tenant's.
fn maria_url(base: &str, database: &str) -> Result<String, TenantError> {
    let Some((scheme, rest)) = base.split_once("://") else {
        return Err(TenantError::Invalid(format!("{base:?} is not a database URL")));
    };
    let (authority_and_path, query) = match rest.split_once('?') {
        Some((head, query)) => (head, Some(query)),
        None => (rest, None),
    };
    let (authority, _) = match authority_and_path.split_once('/') {
        Some((authority, path)) => (authority, path),
        None => (authority_and_path, ""),
    };
    let mut url = format!("{scheme}://{authority}/{database}");
    if let Some(query) = query {
        url.push('?');
        url.push_str(query);
    }
    Ok(url)
}

/// Where schema work connects.
///
/// Provisioning may have a role of its own (`BT_PROVISION_DB_URL`); without one the runtime URL
/// is used, and the caller warns that the split is not in force.
pub fn administrative_url<'a>(runtime: &'a str, provision: Option<&'a str>) -> &'a str {
    provision.unwrap_or(runtime)
}

/// Scoped URL that **connects as `role`** (per-user database role, PLAN Appendix B):
/// strip any master `user[:password]`, use `role@`, **no password** (`pg_hba` trust / trust from
/// server IP), pinned namespace at connect time. **No `SET`/`SET ROLE` at runtime.**
pub fn scoped_user_url(
    base: &str,
    backend: Backend,
    key: &crate::TenantKey,
    users: &Path,
    role: &str,
) -> Result<String, TenantError> {
    let scoped = scoped_url(base, backend, key, users)?;
    Ok(reuser(&scoped, role))
}

/// Replace `scheme://[userinfo@]` with `scheme://<role>@`, dropping any password. SQLite unchanged.
fn reuser(url: &str, role: &str) -> String {
    if url.starts_with("sqlite:") {
        return url.to_owned();
    }
    let Some((scheme, rest)) = url.split_once("://") else { return url.to_owned() };
    let (hostpart, tail) = match rest.find(['/', '?']) {
        Some(i) => rest.split_at(i),
        None => (rest, ""),
    };
    let host = match hostpart.split_once('@') {
        Some((_, h)) => h,
        None => hostpart,
    };
    format!("{scheme}://{role}@{host}{tail}")
}

/// Make the namespace, empty.
///
/// SQLite has no namespace statement: making the file is what connecting with `mode=rwc` does,
/// so all this has to do is make sure the directory exists.
pub async fn create(
    base: &str,
    provision: Option<&str>,
    backend: Backend,
    key: &TenantKey,
    users: &Path,
) -> Result<(), TenantError> {
    match backend {
        Backend::Sqlite => {
            std::fs::create_dir_all(users)
                .map_err(|error| TenantError::Invalid(format!("could not make {}: {error}", users.display())))?;
            Ok(())
        }
        Backend::Postgres | Backend::Mariadb => {
            let admin = Store::connect(administrative_url(base, provision)).await?;
            admin.create_namespace(&key.schema()?).await?;
            Ok(())
        }
    }
}

/// Remove a namespace and everything in it.
pub async fn drop_namespace(
    base: &str,
    provision: Option<&str>,
    backend: Backend,
    key: &TenantKey,
    users: &Path,
) -> Result<(), TenantError> {
    match backend {
        Backend::Sqlite => {
            let path = users.join(key.file_name());
            match std::fs::remove_file(&path) {
                Ok(()) => Ok(()),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
                Err(error) => Err(TenantError::Invalid(format!("could not remove {}: {error}", path.display()))),
            }
        }
        Backend::Postgres | Backend::Mariadb => {
            let admin = Store::connect(administrative_url(base, provision)).await?;
            admin.drop_namespace(&key.schema()?).await?;
            Ok(())
        }
    }
}

/// Ask the database which namespace this connection is actually in.
///
/// The assertion behind "a recycled connection never carries another tenant's path".  Run when a
/// store is opened, and in debug builds before every use by the pool.
pub async fn assert_current(store: &Store, key: &TenantKey) -> Result<(), TenantError> {
    match store.dialect() {
        bt_schema::Dialect::Sqlite => {
            if store.url().contains(key.as_str()) {
                Ok(())
            } else {
                Err(TenantError::Invalid(format!("the connection is not the file for {}", key.as_str())))
            }
        }
        bt_schema::Dialect::Postgresql => {
            let current: String =
                dispatch!(store, |pool| { sqlx::query_scalar("SELECT current_schema()").fetch_one(pool).await })?;
            if current == key.as_str() {
                Ok(())
            } else {
                Err(TenantError::Invalid(format!(
                    "expected schema {}, but the connection is in {current}",
                    key.as_str()
                )))
            }
        }
        bt_schema::Dialect::Mariadb => {
            let current: Option<String> =
                dispatch!(store, |pool| { sqlx::query_scalar("SELECT DATABASE()").fetch_one(pool).await })?;
            match current.as_deref() {
                Some(name) if name == key.as_str() => Ok(()),
                other => Err(TenantError::Invalid(format!(
                    "expected database {}, but the connection is in {}",
                    key.as_str(),
                    other.unwrap_or("none")
                ))),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mariadb_url_keeps_its_authority_and_swaps_its_database() {
        let swapped = maria_url("mysql://bt:pw@db:3306/brewtarget?ssl=true", "bt_b_a_1234abcd").unwrap();
        assert_eq!(swapped, "mysql://bt:pw@db:3306/bt_b_a_1234abcd?ssl=true");
    }

    #[test]
    fn a_postgres_url_pins_the_schema_in_its_query() {
        let key = TenantKey::parse("bt_b_ashdown_3f9a1c22").unwrap();
        let url = scoped_url("postgres://db/brewtarget", Backend::Postgres, &key, Path::new(".")).unwrap();
        assert_eq!(url, "postgres://db/brewtarget?options=-c%20search_path%3Dbt_b_ashdown_3f9a1c22");
    }

    #[test]
    fn a_sqlite_namespace_is_a_file_under_users() {
        let key = TenantKey::parse("bt_b_ashdown_3f9a1c22").unwrap();
        let url =
            scoped_url("sqlite:///data/brewtarget.sqlite", Backend::Sqlite, &key, Path::new("/data/users")).unwrap();
        assert_eq!(url, "sqlite:///data/users/bt_b_ashdown_3f9a1c22.sqlite?mode=rwc");
    }
}
