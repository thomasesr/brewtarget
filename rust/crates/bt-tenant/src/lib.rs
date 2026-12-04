// SPDX-License-Identifier: GPL-3.0-or-later
//
// bt-tenant/src/lib.rs is part of Brewtarget, and is copyright the following authors 2026:
//   • The Brewtarget contributors
//
// Brewtarget is free software: you can redistribute it and/or modify it under the terms of the GNU General Public
// License as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later
// version.  See <http://www.gnu.org/licenses/>.

//! One brewing library per brewery, and the handles that reach them.
//!
//! Phase 11 of `PLAN.md`; the design is Appendix B.  A brewery owns a namespace -- a SQLite file,
//! a PostgreSQL schema or a MariaDB database -- and every request acts inside the namespace of the
//! brewery its account belongs to.  Nothing is added to the ported tables: a tenant is isolated
//! by *where* its rows are, never by a column saying who owns them.
//!
//! The handles are deliberately hard to make.  [`TenantStore`] has private fields and a private
//! constructor, so a caller cannot turn a [`bt_store::Store`] into one and cannot reach a store
//! except through [`Tenancy`], which resolves the brewery from the authenticated account.

#![forbid(unsafe_code)]

pub mod backup;
pub mod dbrole;
pub mod namespace;
pub mod pools;

pub use pools::Tenancy;

use bt_auth::AuthError;
use bt_store::{Store, StoreError};

/// The namespace a brewery's library lives in, as this crate will use it.
///
/// A newtype over the checked name rather than a bare `String`, because it is the one value that
/// reaches DDL as text.  The only ways to make one parse a name this server wrote, and both go
/// through the single validation gate in [`bt_auth::namespace`].
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct TenantKey(String);

impl TenantKey {
    /// Check a namespace read out of the auth store.
    pub fn parse(namespace: &str) -> Result<Self, TenantError> {
        bt_auth::namespace::Namespace::parse(namespace).map_err(TenantError::Auth)?;
        Ok(TenantKey(namespace.to_owned()))
    }

    /// The namespace as a stored string.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The same name for the schema renderer, which qualifies DDL with it.
    pub(crate) fn schema(&self) -> Result<bt_schema::Namespace, TenantError> {
        bt_schema::Namespace::named(self.0.clone()).map_err(|error| TenantError::Invalid(error.to_string()))
    }

    /// The file a SQLite brewery's library lives in.
    pub fn file_name(&self) -> String {
        format!("{}.sqlite", self.0)
    }
}

impl std::fmt::Display for TenantKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// A handle on one brewery's brewing database.
///
/// The key travels with the pool so a handle can never be mistaken for another brewery's.  The
/// constructor and fields are private to this crate: `bt-api` cannot reach a [`Store`] except by
/// asking [`Tenancy`] for one, and [`Tenancy`] only answers from an authenticated account.
#[derive(Debug, Clone)]
pub struct TenantStore {
    key: TenantKey,
    store: Store,
}

impl TenantStore {
    pub(crate) fn new(key: TenantKey, store: Store) -> Self {
        TenantStore { key, store }
    }

    /// Which brewery this library belongs to.
    pub fn key(&self) -> &TenantKey {
        &self.key
    }

    /// The database handle.  Read-only accessor: the key stays with it.
    pub fn store(&self) -> &Store {
        &self.store
    }

    /// Check the invariant that says this handle belongs where it says it does.
    ///
    /// Near-free, and it catches a pool-cache race that paired a key with somebody else's pool.
    pub fn agrees(&self, other: &TenantKey) -> bool {
        &self.key == other
    }
}

/// What can go wrong resolving or provisioning a brewery.
#[derive(Debug, thiserror::Error)]
pub enum TenantError {
    #[error(transparent)]
    Auth(#[from] AuthError),
    #[error(transparent)]
    Store(#[from] StoreError),
    #[error(transparent)]
    Database(#[from] sqlx::Error),
    /// The account is not in a brewery, or its brewery is not ready.
    #[error("{0}")]
    Unavailable(String),
    #[error("{0}")]
    Invalid(String),
}

impl TenantError {
    /// Whether this is a "come back later" rather than a refusal.
    pub fn is_unavailable(&self) -> bool {
        matches!(self, TenantError::Unavailable(_))
    }
}
