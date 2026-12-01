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
    /// The only way to make one.  There is deliberately no constructor taking an open [`Store`]:
    /// that is also what a brewing database is, and one process holds both handles, so the only
    /// thing keeping them apart is that an [`AuthStore`] can be made from nothing but a URL of
    /// its own.  [`AuthStore::prepare`] checks the far end anyway.
    ///
    /// On PostgreSQL and MariaDB the URL is what puts this store in its own namespace: a
    /// `search_path` or a default database settled at connect time rather than with a `SET`
    /// afterwards.
    pub async fn connect(url: &str) -> Result<Self, AuthError> {
        Ok(AuthStore(Store::connect(&creating_if_missing(url)).await?))
    }

    pub fn dialect(&self) -> Dialect {
        self.0.dialect()
    }

    /// The pool underneath, for the modules in this crate.
    ///
    /// Crate-private: handing a [`Store`] out would let a caller run brewing queries against the
    /// auth database, or pass this pool to a `bt-store` repository.  Appendix B closes that door
    /// in both directions, and in a single process the type system is what holds it shut.
    pub(crate) fn store(&self) -> &Store {
        &self.0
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
        let existing: Vec<(i64, String)> = dispatch!(self.0, |pool| {
            sqlx::query_as("SELECT id, username FROM account WHERE brewery_id IS NULL ORDER BY id")
                .fetch_all(pool)
                .await
        })?;
        if existing.is_empty() {
            return Ok(());
        }

        // Whatever the brewing data is in now is what these breweries are in.
        let backend = match self.dialect() {
            Dialect::Sqlite => crate::brewery::Backend::Sqlite,
            Dialect::Postgresql => crate::brewery::Backend::Postgres,
            Dialect::Mariadb => crate::brewery::Backend::Mariadb,
        };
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
        let found: Result<(i64,), sqlx::Error> = dispatch!(self.0, |pool| {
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
        dispatch!(self.0, |pool| { sqlx::query_as::<_, (i64,)>("SELECT COUNT(*) FROM recipe").fetch_one(pool).await })
            .is_ok()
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

/// Ask SQLite to make the file if it is not there yet.
///
/// The brewing database is one the brewer already has; this one is made by the server on its
/// first run, and a server that refuses to start because the file it was going to create does
/// not exist is a poor first impression. Only SQLite: the other two are reached by a server that
/// has already been set up.
fn creating_if_missing(url: &str) -> String {
    if url.starts_with("sqlite:") && !url.contains('?') { format!("{url}?mode=rwc") } else { url.to_owned() }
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
