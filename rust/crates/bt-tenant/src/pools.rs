// SPDX-License-Identifier: GPL-3.0-or-later
//
// bt-tenant/src/pools.rs is part of Brewtarget, and is copyright the following authors 2026:
//   • The Brewtarget contributors
//
// Brewtarget is free software: you can redistribute it and/or modify it under the terms of the GNU General Public
// License as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later
// version.  See <http://www.gnu.org/licenses/>.

//! The tenant registry: which brewery an account belongs to, and the pool that reaches it.
//!
//! Pools are keyed **strictly by namespace key**.  A pool is never handed to a request bound to a
//! different brewery -- the single most important invariant in the system (`PLAN.md` Appendix B),
//! and the one the cache's types are built to keep.

use std::collections::{HashMap, VecDeque};
use std::sync::Arc;

use bt_auth::brewery::{self, Backend, Brewery, Status};
use bt_auth::{Account, AuthStore};
use bt_store::Store;
use tokio::sync::Mutex;

use crate::namespace;
use crate::{TenantError, TenantKey, TenantStore};

/// How many pools are kept open at once unless told otherwise.
pub const DEFAULT_POOL_MAX: usize = 64;
/// How many connections one brewery's pool may hold.
pub const DEFAULT_CONNECTIONS: u32 = 4;

/// Everything needed to find and open a brewery's library.
#[derive(Clone)]
pub struct Tenancy {
    auth: AuthStore,
    base_url: String,
    provision_url: Option<String>,
    backend: Backend,
    users: std::path::PathBuf,
    data: std::path::PathBuf,
    seed: bool,
    max_pools: usize,
    max_connections: u32,
    cache: Arc<Mutex<Cache>>,
    opening: Arc<Mutex<HashMap<String, Arc<Mutex<()>>>>>,
}

#[derive(Default)]
struct Cache {
    pools: HashMap<String, Store>,
    /// Least recently used first.
    order: VecDeque<String>,
}

impl Cache {
    fn get(&mut self, key: &str) -> Option<Store> {
        let store = self.pools.get(key)?.clone();
        self.touch(key);
        Some(store)
    }

    fn touch(&mut self, key: &str) {
        self.order.retain(|held| held != key);
        self.order.push_back(key.to_owned());
    }

    fn insert(&mut self, key: String, store: Store, max: usize) {
        self.pools.insert(key.clone(), store);
        self.touch(&key);
        while self.pools.len() > max {
            let Some(oldest) = self.order.pop_front() else { break };
            self.pools.remove(&oldest);
        }
    }
}

impl Tenancy {
    /// Build the registry for one deployment.
    pub fn new(
        auth: AuthStore,
        base_url: impl Into<String>,
        provision_url: Option<String>,
        users: std::path::PathBuf,
        data: std::path::PathBuf,
    ) -> Result<Self, TenantError> {
        let base_url = base_url.into();
        let backend = Backend::of_url(&base_url)?;
        Ok(Tenancy {
            auth,
            base_url,
            provision_url,
            backend,
            users,
            data,
            seed: true,
            max_pools: DEFAULT_POOL_MAX,
            max_connections: DEFAULT_CONNECTIONS,
            cache: Arc::new(Mutex::new(Cache::default())),
            opening: Arc::new(Mutex::new(HashMap::new())),
        })
    }

    pub fn with_seed(mut self, seed: bool) -> Self {
        self.seed = seed;
        self
    }

    pub fn with_pool_limit(mut self, max: usize) -> Self {
        self.max_pools = max.max(1);
        self
    }

    pub fn with_connection_limit(mut self, max: u32) -> Self {
        self.max_connections = max.max(1);
        self
    }

    pub fn backend(&self) -> Backend {
        self.backend
    }

    pub fn auth(&self) -> &AuthStore {
        &self.auth
    }

    /// Which brewery an account belongs to.
    pub async fn brewery_of(&self, account_id: i64) -> Result<Brewery, TenantError> {
        let account = bt_auth::accounts::by_id(&self.auth, account_id)
            .await?
            .ok_or_else(|| TenantError::Unavailable("this account no longer exists".to_owned()))?;
        let Some(brewery_id) = account.brewery_id else {
            return Err(TenantError::Unavailable("this account is not in a brewery yet".to_owned()));
        };
        brewery::by_id(&self.auth, brewery_id)
            .await?
            .ok_or_else(|| TenantError::Unavailable("its brewery no longer exists".to_owned()))
    }

    /// The store belonging to an account.
    ///
    /// The account is the *only* input: a header, a query parameter or a cookie field never picks
    /// a tenant.  A brewery that is not ready is reported as unavailable rather than opened.
    pub async fn for_account(&self, account_id: i64) -> Result<TenantStore, TenantError> {
        let account = bt_auth::accounts::by_id(&self.auth, account_id)
            .await?
            .ok_or_else(|| TenantError::Unavailable("this account no longer exists".to_owned()))?;
        let brewery = self.brewery_of(account_id).await?;
        if brewery.status == Status::Provisioning {
            // An account that predates breweries, or one whose provisioning was interrupted,
            // gets its library made here rather than waiting for a job that may never run.
            self.provision(&brewery).await?;
        }
        let key = TenantKey::parse(&brewery.namespace)?;
        // Per-user database role (PLAN Appendix B): connect AS this role, pinned to own schema,
        // no password. SQLite has no roles -> shared file. Pool keyed (namespace, db_role).
        let store = match self.backend {
            bt_auth::brewery::Backend::Sqlite => self.open(&brewery).await?.store().clone(),
            _ => {
                // A role is made once, when the account first reaches its library.  Re-applying
                // the DDL on every request would rewrite the catalog underneath the requests
                // already reading it -- `ALTER SCHEMA ... OWNER TO` and `GRANT` are not free
                // reads, and concurrent copies fail with "tuple concurrently updated".
                let db_role = match &account.db_role {
                    Some(existing) => bt_auth::db_role::parse(existing)?.to_owned(),
                    None => self.ensure_user_role(&account, &key, false).await?,
                };
                self.pool_as(&key, &db_role).await?
            }
        };
        Ok(TenantStore::new(key, store))
    }

    /// Open a brewery whose status says it is ready.
    pub async fn open(&self, brewery: &Brewery) -> Result<TenantStore, TenantError> {
        match brewery.status {
            Status::Ready => {}
            Status::Provisioning => {
                return Err(TenantError::Unavailable("this brewery's library is being prepared".to_owned()));
            }
            Status::Failed => {
                return Err(TenantError::Unavailable("this brewery's library could not be prepared".to_owned()));
            }
            Status::Deleting => {
                return Err(TenantError::Unavailable("this brewery is being deleted".to_owned()));
            }
        }
        let key = TenantKey::parse(&brewery.namespace)?;
        let store = self.pool(&key).await?;
        Ok(TenantStore::new(key, store))
    }

    /// The pool for a key, opened if it is not cached, with the schema brought up to date.
    async fn pool(&self, key: &TenantKey) -> Result<Store, TenantError> {
        if let Some(store) = self.cache.lock().await.get(key.as_str()) {
            return Ok(store);
        }

        let gate = {
            let mut opening = self.opening.lock().await;
            opening.entry(key.as_str().to_owned()).or_insert_with(|| Arc::new(Mutex::new(()))).clone()
        };
        let _held = gate.lock().await;

        // Another request may have filled the cache while this one waited.
        if let Some(store) = self.cache.lock().await.get(key.as_str()) {
            return Ok(store);
        }

        let url = namespace::scoped_url(&self.base_url, self.backend, key, &self.users)?;
        let store = Store::connect_with(&url, Some(self.max_connections)).await?;
        namespace::assert_current(&store, key).await?;
        store.prepare(&bt_schema::Namespace::Default).await?;
        self.cache.lock().await.insert(key.as_str().to_owned(), store.clone(), self.max_pools);
        Ok(store)
    }

    /// Per-user pool: **connect as `role`**, pinned to own namespace, keyed `(namespace, role)`.
    /// No `SET ROLE`; no schema migration here (schema owned by provisioning). Not `SET`.
    async fn pool_as(&self, key: &TenantKey, role: &str) -> Result<Store, TenantError> {
        let cache_key = format!("{key}\u{0}{role}");
        if let Some(store) = self.cache.lock().await.get(&cache_key) {
            return Ok(store);
        }
        let url = namespace::scoped_user_url(&self.base_url, self.backend, key, &self.users, role)?;
        let store = Store::connect_with(&url, Some(self.max_connections)).await?;
        namespace::assert_current(&store, key).await?;
        self.cache.lock().await.insert(cache_key, store.clone(), self.max_pools);
        Ok(store)
    }

    /// Re-apply a user's per-user database role + tier grants after an app-role change.
    pub async fn sync_user_role(&self, account_id: i64) -> Result<(), TenantError> {
        if matches!(self.backend, bt_auth::brewery::Backend::Sqlite) {
            return Ok(());
        }
        let account = bt_auth::accounts::by_id(&self.auth, account_id)
            .await?
            .ok_or_else(|| TenantError::Unavailable("this account no longer exists".to_owned()))?;
        let Some(brewery_id) = account.brewery_id else { return Ok(()) };
        let Some(brewery) = brewery::by_id(&self.auth, brewery_id).await? else { return Ok(()) };
        let key = TenantKey::parse(&brewery.namespace)?;
        self.ensure_user_role(&account, &key, true).await?;
        Ok(())
    }

    /// Disable a user's database role on app disable.  (PG `NOLOGIN`; no-op on SQLite.)
    pub async fn revoke_user_db_role(&self, account_id: i64) -> Result<(), TenantError> {
        if matches!(self.backend, bt_auth::brewery::Backend::Sqlite) {
            return Ok(());
        }
        let Some(account) = bt_auth::accounts::by_id(&self.auth, account_id).await? else { return Ok(()) };
        let Some(role) = account.db_role else { return Ok(()) };
        let dialect = match self.backend {
            bt_auth::brewery::Backend::Sqlite => bt_schema::Dialect::Sqlite,
            bt_auth::brewery::Backend::Postgres => bt_schema::Dialect::Postgresql,
            bt_auth::brewery::Backend::Mariadb => bt_schema::Dialect::Mariadb,
        };
        let admin = namespace::administrative_url(&self.base_url, self.provision_url.as_deref());
        let admin_store = Store::connect(admin).await?;
        for statement in crate::dbrole::disable_user_role(dialect, &role) {
            let admin_store = &admin_store;
            bt_store::dispatch!(admin_store, |pool| { sqlx::query(&statement).execute(pool).await.map(|_| ()) })?;
        }
        Ok(())
    }

    /// Ensure this account has a per-user database role granted on its own brewery schema.
    ///
    /// `force` re-applies the grants for an existing role (an app-role change); otherwise an
    /// account that already records a role is left alone.  The namespace gate serialises this
    /// against provisioning and against a second request for the same new account, because two
    /// concurrent `ALTER SCHEMA` / `GRANT` statements are what produced "tuple concurrently
    /// updated" and the 503s that followed it.
    async fn ensure_user_role(
        &self,
        account: &bt_auth::Account,
        key: &TenantKey,
        force: bool,
    ) -> Result<String, TenantError> {
        if !force && let Some(existing) = &account.db_role {
            return Ok(bt_auth::db_role::parse(existing)?.to_owned());
        }
        let dialect = match self.backend {
            bt_auth::brewery::Backend::Sqlite => bt_schema::Dialect::Sqlite,
            bt_auth::brewery::Backend::Postgres => bt_schema::Dialect::Postgresql,
            bt_auth::brewery::Backend::Mariadb => bt_schema::Dialect::Mariadb,
        };

        let gate = {
            let mut opening = self.opening.lock().await;
            opening.entry(key.as_str().to_owned()).or_insert_with(|| Arc::new(Mutex::new(()))).clone()
        };
        let _held = gate.lock().await;

        // Re-read after waiting: a concurrent first request may have made the role already.
        let account = bt_auth::accounts::by_id(&self.auth, account.id)
            .await?
            .ok_or_else(|| TenantError::Unavailable("this account no longer exists".to_owned()))?;
        let existing = account.db_role.as_deref().map(bt_auth::db_role::parse).transpose()?;
        let role = match existing {
            Some(existing) if !force => return Ok(existing.to_owned()),
            Some(existing) => existing.to_owned(),
            None => bt_auth::db_role::fresh()?,
        };

        let tier = bt_auth::db_role::Tier::of(account.role);
        let ns = key.schema()?;
        let ns_name = match &ns {
            bt_schema::Namespace::Named(n) => n.clone(),
            bt_schema::Namespace::Default => key.as_str().to_owned(),
        };
        let admin = namespace::administrative_url(&self.base_url, self.provision_url.as_deref());
        let admin_store = Store::connect(admin).await?;
        for statement in crate::dbrole::provision_user_role(dialect, &ns_name, &role, tier) {
            let admin_store = &admin_store;
            bt_store::dispatch!(admin_store, |pool| { sqlx::query(&statement).execute(pool).await.map(|_| ()) })?;
        }
        // Record the name only after the grants exist, so a failed first attempt is retried
        // rather than remembered as done.
        if account.db_role.is_none() {
            bt_auth::accounts::set_db_role(&self.auth, account.id, Some(&role)).await?;
        }
        Ok(role)
    }
}

impl Tenancy {
    /// Make a brewery's namespace, its schema and its shipped content.
    ///
    /// Idempotent: a brewery already `ready` is left alone, so a retry after a dropped response
    /// does no harm.  Errors are recorded on the brewery rather than swallowed, so the library
    /// status screen can say something true.
    pub async fn provision(&self, brewery: &Brewery) -> Result<(), TenantError> {
        self.provision_seeded(brewery, self.seed).await
    }

    /// Make a brewery's library, with or without the content that ships with Brewtarget.
    ///
    /// The choice belongs to the brewery being made, not to the deployment: one brewer wants
    /// the styles and sample recipes to start from, another wants an empty library.
    pub async fn provision_seeded(&self, brewery: &Brewery, seed: bool) -> Result<(), TenantError> {
        if brewery.status == Status::Ready {
            return Ok(());
        }
        let key = TenantKey::parse(&brewery.namespace)?;
        let gate = {
            let mut opening = self.opening.lock().await;
            opening.entry(key.as_str().to_owned()).or_insert_with(|| Arc::new(Mutex::new(()))).clone()
        };
        let _held = gate.lock().await;

        // Re-read the row: another process or an earlier request may have finished it.
        if let Some(current) = brewery::by_id(&self.auth, brewery.id).await?
            && current.status == Status::Ready
        {
            return Ok(());
        }

        let made = self.provision_locked(brewery, &key, seed).await;
        let version = i32::try_from(bt_schema::migrations().latest_version).unwrap_or(i32::MAX);
        match &made {
            Ok(()) => brewery::set_status(&self.auth, brewery.id, Status::Ready, version).await?,
            Err(error) => {
                tracing::error!(brewery = brewery.id, %error, "could not provision a brewery");
                brewery::set_status(&self.auth, brewery.id, Status::Failed, 0).await?;
            }
        }
        made
    }

    async fn provision_locked(&self, brewery: &Brewery, key: &TenantKey, seed: bool) -> Result<(), TenantError> {
        namespace::create(&self.base_url, self.provision_url.as_deref(), self.backend, key, &self.users).await?;
        self.adopt_legacy_sqlite(key)?;
        let url = namespace::scoped_url(&self.base_url, self.backend, key, &self.users)?;
        let store = Store::connect_with(&url, Some(self.max_connections)).await?;
        namespace::assert_current(&store, key).await?;
        store.prepare(&bt_schema::Namespace::Default).await?;
        if seed {
            match bt_store::default_content::load(&store, &self.data).await {
                Ok(loaded) => tracing::info!(brewery = brewery.id, ?loaded, "seeded a brewery"),
                // A library that will not seed is still a library that works, exactly as on a
                // single-store server.
                Err(error) => tracing::warn!(brewery = brewery.id, %error, "could not seed a brewery"),
            }
        }
        self.cache.lock().await.insert(key.as_str().to_owned(), store, self.max_pools);
        Ok(())
    }

    /// Move a pre-tenancy SQLite database into the first brewery's file.
    ///
    /// A server with one database and accounts made before breweries existed comes up with its
    /// data where it was.  Only the sole, not-yet-ready brewery adopts it: once a second brewery
    /// exists, copying the shared file into it would hand it somebody else's recipes.
    fn adopt_legacy_sqlite(&self, key: &TenantKey) -> Result<(), TenantError> {
        if self.backend != Backend::Sqlite {
            return Ok(());
        }
        let Some(path) = sqlite_path(&self.base_url) else {
            return Ok(());
        };
        let destination = self.users.join(key.file_name());
        if !path.exists() || destination.exists() {
            return Ok(());
        }
        // Only the first brewery adopts the old single-user file.  Once another brewery's
        // database exists, copying the shared file into this one would hand it data that is
        // not its own; a later brewery must start empty or from the shipped content instead.
        if has_tenant_database(&self.users) {
            return Ok(());
        }
        std::fs::create_dir_all(&self.users)
            .map_err(|error| TenantError::Invalid(format!("could not make {}: {error}", self.users.display())))?;
        std::fs::copy(&path, &destination)
            .map_err(|error| TenantError::Invalid(format!("could not adopt {}: {error}", path.display())))?;
        tracing::info!(from = %path.display(), to = %destination.display(), "adopted an existing database");
        Ok(())
    }

    /// Remove a brewery's namespace.
    pub async fn deprovision(&self, brewery: &Brewery) -> Result<(), TenantError> {
        let key = TenantKey::parse(&brewery.namespace)?;
        self.cache.lock().await.pools.remove(key.as_str());
        namespace::drop_namespace(&self.base_url, self.provision_url.as_deref(), self.backend, &key, &self.users).await
    }
}

/// Whether a brewery's own SQLite database already lives in `users`.
///
/// Used to tell the first brewery, which may adopt the old single-user file, from every
/// later one, which must not.
fn has_tenant_database(users: &std::path::Path) -> bool {
    let Ok(entries) = std::fs::read_dir(users) else {
        return false;
    };
    entries.flatten().any(|entry| {
        entry.file_type().map(|kind| kind.is_file()).unwrap_or(false)
            && entry.file_name().to_string_lossy().ends_with(".sqlite")
    })
}

/// The filesystem path a SQLite URL names, if it is one.
fn sqlite_path(url: &str) -> Option<std::path::PathBuf> {
    let rest = url.strip_prefix("sqlite://")?;
    let rest = rest.split('?').next().unwrap_or(rest);
    let rest = rest.strip_prefix("sqlite:").unwrap_or(rest);
    if rest.is_empty() || rest == ":memory:" {
        return None;
    }
    Some(std::path::PathBuf::from(rest))
}

/// The roles an account has inside a brewery, as the tenant registry sees them.
pub fn account_of(account: &Account) -> Option<i64> {
    account.brewery_id
}
