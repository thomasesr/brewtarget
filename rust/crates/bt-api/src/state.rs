// SPDX-License-Identifier: GPL-3.0-or-later
//
// bt-api/src/state.rs is part of Brewtarget, and is copyright the following authors 2026:
//   • The Brewtarget contributors
//
// Brewtarget is free software: you can redistribute it and/or modify it under the terms of the GNU General Public
// License as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later
// version.  See <http://www.gnu.org/licenses/>.

//! What a request needs to do its work.
//!
//! A handler is given its store rather than reaching for one.  There is no global pool and no
//! ambient current database, which is forward-compatibility constraint 2 in PLAN.md §3.3: in
//! Stage 2 every request gets the store belonging to whoever made it, and the only thing that
//! changes is where [`AppState::store`] gets it from.

use std::sync::Arc;

use bt_calc::ColorFormula;
use bt_calc::recipe_ibu::IbuSettings;
use bt_store::Store;

/// Settings that are a user's preference in the desktop application.
///
/// They live here rather than in `bt-calc` because a calculation crate has no business holding a
/// preference.  In Stage 2 these come from the account making the request.
#[derive(Debug, Clone, Copy, Default)]
pub struct Preferences {
    pub color_formula: ColorFormula,
    pub ibu: IbuSettings,
    /// Whether editing a brewed recipe first snapshots it.
    pub versioning: bool,
    /// Whether deleting a recipe also deletes its snapshots.
    pub delete_snapshots: bool,
    /// Whether the recipe list shows superseded versions by default.
    pub show_snapshots: bool,
}

impl Inner {
    /// The store, cloned out so the lock is not held across anything that awaits.
    fn opened(&self) -> Option<Store> {
        self.store.read().expect("the store lock").clone()
    }

    fn tenancy(&self) -> Option<std::sync::Arc<dyn std::any::Any + Send + Sync>> {
        self.tenancy.read().expect("the tenancy lock").clone()
    }

    fn provision_url(&self) -> Option<String> {
        self.provision_database_url.read().expect("the provision URL lock").clone()
    }
}

/// Everything the routes share.
#[derive(Clone)]
pub struct AppState {
    inner: Arc<Inner>,
}

struct Inner {
    /// The brewing database, once there is one.
    ///
    /// Behind a lock and an option because a server may be running before anybody has said
    /// where its data goes: it starts, serves the page that asks, and has a store installed
    /// without being restarted.  Telling somebody to restart a thing they have just configured
    /// through its own web page is an admission that the page did not work.
    ///
    /// Read by cloning the handle out and letting the guard go, never by holding it across an
    /// await.  `Store` is a pool behind an `Arc`, so cloning one is cheap.
    store: std::sync::RwLock<Option<Store>>,
    /// The tenant registry, once there is one.
    ///
    /// Type-erased because tenancy lives behind the `auth` feature, and this file may not know
    /// whether that feature is on.  The seam that downcasts it is `principal.rs`.
    tenancy: std::sync::RwLock<Option<std::sync::Arc<dyn std::any::Any + Send + Sync>>>,
    /// The DDL role, when the deployment gave one; otherwise provisioning uses the runtime URL.
    provision_database_url: std::sync::RwLock<Option<String>>,
    /// What turns a request into a [`crate::Principal`].
    ///
    /// `None` is a build with accounts that was never told where they live, and it refuses every
    /// request rather than guessing.  The standalone build is never `None`: it has nothing to be
    /// told.  Which of those this is comes from [`crate::principal::unconfigured`], so this file
    /// does not have to know which build it is in.
    authority: Option<crate::Authority>,
    /// Where the files that ship with the application live.  Read, never written.
    data_directory: std::path::PathBuf,
    /// Where what the brewer has chosen is kept.  Written, so it must not be the content
    /// directory -- that is part of the installation, and in a container it is read-only.
    state_directory: std::path::PathBuf,
    /// Held while the preferences are read, changed and written back.
    ///
    /// They live in one file that is rewritten whole, so two requests changing different
    /// choices at the same time would each write what they had read -- and the one that
    /// finished second would put back the other's old value.  Taking this first makes the
    /// read and the write one step.
    preferences_lock: tokio::sync::Mutex<()>,
}

impl AppState {
    /// Everything the routes share, with the shipped content and the state in one place.
    ///
    /// Convenient for a test; `with_state_directory` is what a server wants, since the two are
    /// not the same thing.
    pub fn new(store: Store, data_directory: impl Into<std::path::PathBuf>) -> Self {
        let data_directory = data_directory.into();
        Self::with_state_directory(store, data_directory.clone(), data_directory)
    }

    /// As [`AppState::new`], but keeping what the brewer has chosen somewhere writable.
    pub fn with_state_directory(
        store: Store,
        data_directory: impl Into<std::path::PathBuf>,
        state_directory: impl Into<std::path::PathBuf>,
    ) -> Self {
        Self {
            inner: Arc::new(Inner {
                store: std::sync::RwLock::new(Some(store)),
                tenancy: std::sync::RwLock::new(None),
                provision_database_url: std::sync::RwLock::new(None),
                authority: crate::principal::unconfigured(),
                data_directory: data_directory.into(),
                state_directory: state_directory.into(),
                preferences_lock: tokio::sync::Mutex::default(),
            }),
        }
    }

    /// Give this server the authority that resolves who is asking.
    ///
    /// Chainable rather than an argument, so that the standalone build and every test that does
    /// not care about accounts are unaffected -- and so that forgetting it fails closed rather
    /// than open.
    pub fn with_authority(self, authority: crate::Authority) -> Self {
        let inner = self.inner;
        AppState {
            inner: Arc::new(Inner {
                store: std::sync::RwLock::new(inner.opened()),
                tenancy: std::sync::RwLock::new(inner.tenancy()),
                provision_database_url: std::sync::RwLock::new(inner.provision_url()),
                authority: Some(authority),
                data_directory: inner.data_directory.clone(),
                state_directory: inner.state_directory.clone(),
                preferences_lock: tokio::sync::Mutex::default(),
            }),
        }
    }

    /// A server that has not been told where its data goes.
    ///
    /// It starts, and every route that needs a database answers that there is not one yet. The
    /// setup page is the one that does not.
    pub fn unconfigured(
        data_directory: impl Into<std::path::PathBuf>,
        state_directory: impl Into<std::path::PathBuf>,
    ) -> Self {
        AppState {
            inner: Arc::new(Inner {
                store: std::sync::RwLock::new(None),
                tenancy: std::sync::RwLock::new(None),
                provision_database_url: std::sync::RwLock::new(None),
                authority: crate::principal::unconfigured(),
                data_directory: data_directory.into(),
                state_directory: state_directory.into(),
                preferences_lock: tokio::sync::Mutex::default(),
            }),
        }
    }

    /// Hand this server its brewing database, or a different one.
    pub fn install_store(&self, store: Store) {
        *self.inner.store.write().expect("the store lock") = Some(store);
    }

    /// Give this server a tenant registry.
    pub fn install_tenancy(&self, tenancy: std::sync::Arc<dyn std::any::Any + Send + Sync>) {
        *self.inner.tenancy.write().expect("the tenancy lock") = Some(tenancy);
    }

    /// The tenant registry, if one was installed.  Downcast at the seam, never here.
    pub fn tenancy_object(&self) -> Option<std::sync::Arc<dyn std::any::Any + Send + Sync>> {
        self.inner.tenancy()
    }

    /// Remember which role may create namespaces, if one was given.
    pub fn with_provision_url(self, url: Option<String>) -> Self {
        *self.inner.provision_database_url.write().expect("the provision URL lock") = url;
        self
    }

    pub fn provision_database_url(&self) -> Option<String> {
        self.inner.provision_url()
    }

    /// Whether this server has a brewing database yet.
    pub fn is_configured(&self) -> bool {
        self.inner.opened().is_some()
    }

    /// What resolves who is asking, if this server was given one.
    pub fn authority(&self) -> Option<&crate::Authority> {
        self.inner.authority.as_ref()
    }

    /// Take the preferences file for a read-change-write, releasing it when the guard drops.
    pub async fn preferences_guard(&self) -> tokio::sync::MutexGuard<'_, ()> {
        self.inner.preferences_lock.lock().await
    }

    /// The store this request should act on.
    ///
    /// A result rather than a handle, because there are two ways there may not be one: a server
    /// nobody has configured yet, and -- once Phase 11 lands -- a brewery whose library is still
    /// being prepared. Every handler already asks for its store this way, so when the body of
    /// this becomes a lookup keyed by the asking account, none of them change.
    pub fn store(&self) -> Result<Store, crate::ApiError> {
        // The guard resolves the account's brewery and puts the store in scope for this request.
        // Nothing here names a tenant: a handler asks for a store and gets the one it is allowed.
        if let Some(bound) = crate::tenant::current() {
            return bound;
        }
        self.inner.opened().ok_or_else(|| crate::ApiError::Unavailable("this server has no database yet".to_owned()))
    }

    /// What the brewer has chosen, read fresh.
    ///
    /// Read each time rather than cached, so that changing a preference takes effect on the
    /// next request without the server being restarted.  It is one small file.
    pub fn preferences(&self) -> Preferences {
        let chosen = crate::preferences::Preferences::load(&self.preferences_directory());
        Preferences {
            color_formula: chosen.color(),
            ibu: chosen.ibu(),
            versioning: chosen.versioning,
            delete_snapshots: chosen.delete_snapshots,
            show_snapshots: chosen.show_snapshots,
        }
    }

    /// Where the files that ship with the application are.
    pub fn data_directory(&self) -> &std::path::Path {
        &self.inner.data_directory
    }

    /// Where what the brewer has chosen is kept.
    pub fn state_directory(&self) -> &std::path::Path {
        &self.inner.state_directory
    }

    /// Where this request's brewer's preferences are kept.
    ///
    /// Per brewery under tenancy: preferences include the interface's theme and language, which
    /// belong to the person looking at the screen rather than to the server.  The pinned
    /// single-store mode keeps the old location so an existing installation finds its choices.
    pub fn preferences_directory(&self) -> std::path::PathBuf {
        match crate::tenant::current_namespace() {
            Some(namespace) => self.state_directory().join("preferences").join(namespace),
            None => self.state_directory().to_path_buf(),
        }
    }
}
