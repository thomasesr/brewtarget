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

/// The namespace `bt_auth` lives in, inside the brewing server (PLAN.md Appendix A).
pub const AUTH_NAMESPACE: &str = "bt_auth";

/// A handle on the database that holds accounts, sessions and the audit log.
#[derive(Debug, Clone)]
pub struct AuthStore {
    store: Store,
    /// Which backend the *brewing* store is on; used for brewery `backend`, not auth dialect.
    brewing_backend: Option<crate::brewery::Backend>,
}

impl AuthStore {
    /// Connect to `url`, choosing the backend from its scheme.
    ///
    /// The only way to make one.  There is deliberately no constructor taking an open [`Store`]:
    /// that is also what a brewing database is, and one process holds both handles, so the only
    /// thing keeping them apart is that an [`AuthStore`] can be made from nothing but a URL of
    /// its own.  [`AuthStore::prepare`] checks the far end anyway.
    ///
    /// On PostgreSQL and MariaDB the URL is what puts this store in its own namespace: a
    /// `search_path` or a default database settled at connect time rather than with a `SET`
    /// afterwards.
    pub async fn connect(url: &str) -> Result<Self, AuthError> {
        Ok(AuthStore { store: Store::connect(&creating_if_missing(url)).await?, brewing_backend: None })
    }

    /// Connect, first bringing the `bt_auth` namespace into being.
    ///
    /// PLAN.md Appendix A: on PostgreSQL the auth store is a schema `bt_auth`, on MariaDB a
    /// database `bt_auth`, **inside the same server** as brewing, standing beside tenant
    /// namespaces and never inside one. Schema work runs on a **separate admin connection**
    /// (`admin`, e.g. `BT_PROVISION_DB_URL`, falling back to `url`) that is *not* pinned to
    /// `bt_auth`, and `CREATE SCHEMA` / `CREATE DATABASE` runs **before** connecting into it —
    /// on MariaDB connecting into a database that does not exist fails. SQLite has no namespace;
    /// the file is made. Nothing is `SET` at runtime; the namespace is settled at connect time.
    ///
    /// `namespace` is the (already validated) `bt_auth` name. It is a constant, not user input.
    pub async fn connect_creating(url: &str, admin: Option<&str>, namespace: &str) -> Result<Self, AuthError> {
        let dialect = dialect_of_url(url);
        if dialect != Dialect::Sqlite {
            let admin_url = admin_url(url, admin, dialect, namespace);
            let admin_store = Store::connect(&admin_url).await?;
            let ns = bt_schema::Namespace::named(namespace)
                .map_err(|error| AuthError::Internal(format!("bad auth namespace {namespace:?}: {error}")))?;
            admin_store.create_namespace(&ns).await?;
        }
        // `url` must already pin `namespace` (search_path / database); we do not SET it.
        Ok(AuthStore { store: Store::connect(&creating_if_missing(url)).await?, brewing_backend: None })
    }

    pub fn dialect(&self) -> Dialect {
        self.store.dialect()
    }

    /// Set which backend the *brewing* store is on (for brewery `backend` records).
    pub fn with_brewing_backend(mut self, backend: crate::brewery::Backend) -> Self {
        self.brewing_backend = Some(backend);
        self
    }

    /// The pool underneath, for the modules in this crate.
    ///
    /// Crate-private: handing a [`Store`] out would let a caller run brewing queries against the
    /// auth database, or pass this pool to a `bt-store` repository.  Appendix B closes that door
    /// in both directions, and in a single process the type system is what holds it shut.
    pub(crate) fn store(&self) -> &Store {
        &self.store
    }

    /// Bring the auth store up to the current version, creating it if it is empty.
    ///
    /// Refuses outright to do it to a brewing database.  The two are separate stores in this
    /// design, and the whole point of that is a brewing file the desktop application still opens
    /// -- which it would not if five tables it has never heard of appeared beside the 39.
    pub async fn prepare(&self) -> Result<u32, AuthError> {
        self.prepare_to(crate::schema::LATEST_VERSION).await
    }

    /// As [`AuthStore::prepare`], stopping at a version.
    ///
    /// For tests that need a store as it was before a migration, which is the only honest way
    /// to check that the migration leaves everybody where they were.
    pub async fn prepare_to(&self, wanted: u32) -> Result<u32, AuthError> {
        if self.holds_brewing_data().await {
            return Err(AuthError::Invalid(
                "that is a brewing database: the auth store needs its own (BT_AUTH_DB_URL)".to_owned(),
            ));
        }
        let from = self.version().await;
        for version in (from + 1)..=wanted {
            for statement in crate::schema::migration(self.dialect(), version) {
                self.execute(&statement).await?;
            }
            // Some versions move data as well as shape, and that is not SQL this crate can
            // write ahead of time -- a brewery's namespace is generated.
            self.settle(version).await?;
            self.set_version(version).await?;
            tracing::info!(version, "auth store migrated");
        }
        Ok(wanted)
    }

    /// The data a migration moves, where the statements alone cannot.
    async fn settle(&self, version: u32) -> Result<(), AuthError> {
        match version {
            2 => self.give_every_account_a_brewery().await,
            _ => Ok(()),
        }
    }

    /// Put every account that predates breweries into one of its own.
    ///
    /// An upgrade must change nothing for anybody: a server with accounts on it comes back up
    /// with each of them brewing exactly what they were brewing, in a brewery named after them.
    /// They keep the role they had, which in their own brewery now means what it says.
    ///
    /// The namespace is recorded and the status is left `provisioning`, because the row is all
    /// this step can make -- the library itself is one database, the one they have been using,
    /// and step four is where a brewery's namespace becomes a real place.
    async fn give_every_account_a_brewery(&self) -> Result<(), AuthError> {
        let existing: Vec<(i64, String)> = dispatch!(self.store, |pool| {
            sqlx::query_as("SELECT id, username FROM account WHERE brewery_id IS NULL ORDER BY id")
                .fetch_all(pool)
                .await
        })?;
        if existing.is_empty() {
            return Ok(());
        }

        // Whatever the brewing data is in now is what these breweries are in.
        // brewery `backend` is which DB the **brewing** store is on, NOT the auth dialect.
        let backend = self.brewing_backend.unwrap_or(match self.dialect() {
            Dialect::Sqlite => crate::brewery::Backend::Sqlite,
            Dialect::Postgresql => crate::brewery::Backend::Postgres,
            Dialect::Mariadb => crate::brewery::Backend::Mariadb,
        });
        for (account_id, username) in &existing {
            let brewery = crate::brewery::create(self, username, backend).await?;
            crate::brewery::place_account(self, *account_id, brewery.id).await?;
        }
        // The first account made is the one that was administering the server, so it carries on
        // doing that.  There is no other way to work out which, and leaving a server with
        // accounts and no superuser would lock everybody out of managing it.
        if let Some((first, _)) = existing.first() {
            crate::brewery::set_superuser(self, *first, true).await?;
        }
        tracing::info!(accounts = existing.len(), "gave every account a brewery of its own");
        Ok(())
    }

    /// The version the store is at, or 0 if it has never been created.
    ///
    /// A database with no `auth_schema_version` table answers with an error rather than a row,
    /// and that error *is* the answer: there is nothing here yet.  Asking the three backends
    /// what tables they have takes three different questions; asking this one takes none.
    async fn version(&self) -> u32 {
        // `version` is `int` (int4) on PostgreSQL, not `int8`; reading it into i64 would
        // silently read 0 and re-run migration 1. (COUNT(*) elsewhere is int8.)
        let found: Result<(i32,), sqlx::Error> = dispatch!(self.store, |pool| {
            sqlx::query_as("SELECT version FROM auth_schema_version").fetch_one(pool).await
        });
        found.map(|(version,)| version as u32).unwrap_or(0)
    }

    /// Whether this database is a brewing one.
    ///
    /// Asked the same way as [`AuthStore::version`]: a table that is not there answers with an
    /// error, and that error is the answer.  `recipe` is the table to ask about because it is in
    /// every schema version the port supports, including the oldest one a migration starts from.
    async fn holds_brewing_data(&self) -> bool {
        dispatch!(self.store, |pool| {
            sqlx::query_as::<_, (i64,)>("SELECT COUNT(*) FROM recipe").fetch_one(pool).await
        })
        .is_ok()
    }

    async fn set_version(&self, version: u32) -> Result<(), AuthError> {
        let sql = self.store.placeholders("UPDATE auth_schema_version SET version = ?");
        dispatch!(self.store, |pool| {
            sqlx::query(&sql).bind(i32::try_from(version).unwrap_or(i32::MAX)).execute(pool).await.map(|_| ())
        })?;
        Ok(())
    }

    async fn execute(&self, statement: &str) -> Result<(), AuthError> {
        dispatch!(self.store, |pool| { sqlx::query(statement).execute(pool).await.map(|_| ()) })?;
        Ok(())
    }
}

/// Ask SQLite to make the file if it is not there yet.
///
/// The brewing database is one the brewer already has; this one is made by the server on its
/// first run, and a server that refuses to start because the file it was going to create does
/// not exist is a poor first impression. Only SQLite: the other two are reached by a server that
/// has already been set up.
fn creating_if_missing(url: &str) -> String {
    if url.starts_with("sqlite:") && !url.contains('?') { format!("{url}?mode=rwc") } else { url.to_owned() }
}

/// Backend named by a URL scheme.
fn dialect_of_url(url: &str) -> Dialect {
    match url.split(':').next().unwrap_or_default().to_ascii_lowercase().as_str() {
        "postgres" | "postgresql" => Dialect::Postgresql,
        "mysql" | "mariadb" => Dialect::Mariadb,
        _ => Dialect::Sqlite,
    }
}

/// Admin URL for schema work: `provision` if given; not pinned to `namespace`.
fn admin_url(url: &str, provision: Option<&str>, dialect: Dialect, namespace: &str) -> String {
    if let Some(provision) = provision {
        return provision.to_owned();
    }
    match dialect {
        // PostgreSQL `options` pinning `search_path=<ns>` must not apply to the admin connect;
        // the schema may not exist yet. CREATE SCHEMA names it explicitly.
        Dialect::Postgresql => strip_query_param(url, "options"),
        // MariaDB must connect to an existing database; `CREATE DATABASE` names `<ns>`.
        // Drop a `<ns>` database component (e.g. a derived `.../<ns>` URL) back to no database.
        Dialect::Mariadb => un_database(url, namespace),
        Dialect::Sqlite => url.to_owned(),
    }
}

fn strip_query_param(url: &str, key: &str) -> String {
    let (head, query) = match url.split_once('?') {
        Some((h, q)) => (h, q),
        None => return url.to_owned(),
    };
    let kept: Vec<&str> = query.split('&').filter(|kv| !kv.starts_with(&format!("{key}="))).collect();
    if kept.is_empty() { head.to_owned() } else { format!("{head}?{}", kept.join("&")) }
}

fn un_database(url: &str, namespace: &str) -> String {
    let Some((scheme, rest)) = url.split_once("://") else { return url.to_owned() };
    let (head, query) = match rest.split_once('?') {
        Some((h, q)) => (h, Some(q)),
        None => (rest, None),
    };
    let (authority, path) = match head.split_once('/') {
        Some((a, p)) => (a, p),
        None => (head, ""),
    };
    let _ = path;
    // if currently pointed at `<ns>`, drop it; otherwise keep any database (it exists) for admin
    let target = if path == namespace { "" } else { path };
    let mut out = format!("{scheme}://{authority}");
    if !target.is_empty() {
        out.push('/');
        out.push_str(target);
    }
    if let Some(q) = query {
        out.push('?');
        out.push_str(q);
    }
    out
}

#[cfg(test)]
mod tests {
    use bt_store::dispatch;

    use crate::AuthStore;

    /// A store as every install that exists today looks like: accounts, and no breweries.
    ///
    /// The rows are written as SQL rather than through `accounts::create`, because that reads
    /// back columns which do not exist at version 1 -- and a fixture that cannot be built with
    /// the old shape is not the old shape.
    async fn an_old_store(label: &str) -> (AuthStore, String) {
        let path = std::env::temp_dir().join(format!("bt-auth-upgrade-{label}.sqlite"));
        let _ = std::fs::remove_file(&path);
        std::fs::File::create(&path).expect("create the database file");
        let url = format!("sqlite://{}", path.display());

        let auth = AuthStore::connect(&url).await.expect("connect");
        assert_eq!(auth.prepare_to(1).await.expect("an old store"), 1);
        for (number, name) in ["thomas", "ann", "bruno"].iter().enumerate() {
            let store = auth.store();
            let sql = format!(
                "INSERT INTO account
                    (username, username_key, display_name, password_hash, role, status,
                     created_at, updated_at, password_changed_at)
                 VALUES ('{name}', '{name}', '{name}', 'hash', 'admin', 'active', {number}, 0, 0)"
            );
            dispatch!(store, |pool| { sqlx::query(&sql).execute(pool).await.map(|_| ()) }).expect("an account");
        }
        (auth, url)
    }

    #[tokio::test]
    async fn an_upgrade_leaves_everybody_where_they_were() {
        let (_old, url) = an_old_store("everybody").await;

        // Opening it with this version of the code is the upgrade.
        let auth = AuthStore::connect(&url).await.expect("connect");
        assert_eq!(auth.prepare().await.expect("upgrade"), crate::schema::LATEST_VERSION);

        // Everybody is still here, each in a brewery of their own, named after them.
        let everyone = crate::accounts::list(&auth).await.expect("list");
        assert_eq!(everyone.len(), 3);
        for account in &everyone {
            let id = account.brewery_id.unwrap_or_else(|| panic!("{} has no brewery", account.username));
            let theirs = crate::brewery::by_id(&auth, id).await.expect("brewery").expect("found");
            assert_eq!(theirs.name, account.username);
            assert!(theirs.namespace.starts_with(&format!("bt_b_{}_", account.username)), "{}", theirs.namespace);
            assert_eq!(account.role, crate::Role::Admin, "they keep the role they had");
        }
        assert_eq!(crate::brewery::count(&auth).await.expect("count"), 3);

        // And somebody can still administer the server: the first account, which is the one
        // that was doing it.  A server with accounts and no superuser is one nobody can manage.
        let superusers: Vec<&str> = everyone.iter().filter(|a| a.superuser).map(|a| a.username.as_str()).collect();
        assert_eq!(superusers, vec!["thomas"]);
    }

    #[tokio::test]
    async fn upgrading_twice_does_not_make_a_second_set_of_breweries() {
        let (_old, url) = an_old_store("twice").await;
        for _ in 0..3 {
            let auth = AuthStore::connect(&url).await.expect("connect");
            auth.prepare().await.expect("upgrade");
            assert_eq!(crate::brewery::count(&auth).await.expect("count"), 3);
        }
    }

    #[test]
    fn a_sqlite_file_is_made_if_it_is_missing() {
        assert_eq!(super::creating_if_missing("sqlite://auth.sqlite"), "sqlite://auth.sqlite?mode=rwc");
        // Anything already said about the mode is left alone, and so is every other backend.
        assert_eq!(super::creating_if_missing("sqlite://a.sqlite?mode=ro"), "sqlite://a.sqlite?mode=ro");
        assert_eq!(super::creating_if_missing("postgres://host/db"), "postgres://host/db");
    }
}

#[cfg(test)]
mod pg_it {
    use crate::{AuthStore, NewAccount, accounts, brewery};

    /// The auth store on real PostgreSQL, or `None` when there is no server to point at.
    ///
    /// Run with `BT_TEST_POSTGRES_URL=postgres://user:pw@host/db`.  The `bt_auth` schema is
    /// derived from the brewing URL when one is passed.
    async fn auth_store() -> Option<AuthStore> {
        let url = std::env::var("BT_TEST_POSTGRES_URL").ok()?;
        let auth_url = if url.starts_with("postgres") {
            let sep = if url.contains('?') { '&' } else { '?' };
            format!("{url}{sep}options=-c%20search_path%3Dbt_auth")
        } else {
            url
        };
        let auth = AuthStore::connect_creating(&auth_url, None, crate::AUTH_NAMESPACE).await.expect("connect+create");
        auth.prepare().await.expect("prepare");
        Some(auth)
    }

    /// `bt_auth` schema + full migration chain; idempotent.
    #[tokio::test]
    #[ignore]
    async fn bt_auth_schema_on_postgres() {
        let Some(auth) = auth_store().await else { return };
        assert_eq!(auth.prepare().await.expect("prepare"), crate::schema::LATEST_VERSION);
        assert_eq!(auth.prepare().await.expect("prepare again"), crate::schema::LATEST_VERSION);
    }

    /// The account row round-trips, including the `superuser` flag.
    ///
    /// That column is `INTEGER` (int4) on PostgreSQL and was decoded as `i64`; SQLite accepted
    /// it, so the mistake only surfaced when a fresh PostgreSQL server let the admin be created
    /// and then failed on every login that read the row back.
    #[tokio::test]
    #[ignore]
    async fn account_superuser_round_trips_on_postgres() {
        let Some(auth) = auth_store().await else { return };
        let username = format!("pg-superuser-{}", std::process::id());
        for old in accounts::list(&auth).await.expect("list").into_iter().filter(|a| a.username == username) {
            accounts::delete(&auth, old.id).await.expect("clear a leftover");
        }

        let account = accounts::create(
            &auth,
            NewAccount {
                username: username.clone(),
                email: None,
                display_name: None,
                password: crate::Secret::new("a long enough password"),
                role: crate::accounts::Role::Admin,
            },
        )
        .await
        .expect("create the account");
        brewery::set_superuser(&auth, account.id, true).await.expect("set superuser");

        let reread = accounts::by_id(&auth, account.id).await.expect("read").expect("still there");
        assert!(reread.superuser);

        accounts::delete(&auth, account.id).await.expect("clean up");
    }
}
