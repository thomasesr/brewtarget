// SPDX-License-Identifier: GPL-3.0-or-later
//
// bt-api/src/tenant.rs is part of Brewtarget, and is copyright the following authors 2026:
//   • The Brewtarget contributors
//
// Brewtarget is free software: you can redistribute it and/or modify it under the terms of the GNU General Public
// License as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later
// version.  See <http://www.gnu.org/licenses/>.

//! The brewing store a request is bound to.
//!
//! The handle is put here by the session guard, after the account has been authenticated and its
//! brewery resolved.  It lives for one request and is dropped with it; no task can see another
//! request's store, and a request that never went through the guard has none at all.
//!
//! This module deliberately knows nothing about accounts or namespaces.  The type-erased tenancy
//! lives behind the auth seam, so a build without accounts carries no tenancy code at all.

use bt_store::Store;

use crate::ApiError;

/// What the guard decided about this request's store.
#[derive(Clone)]
pub enum Bound {
    /// A server with one database and no accounts.  The pinned store is used.
    Pinned,
    /// The store belonging to the account's brewery, and that brewery's namespace.
    Store(Store, String),
    /// There is a brewery, but its library cannot be used right now.
    Unavailable(String),
}

tokio::task_local! {
    static CURRENT: Bound;
    static ACCOUNT: Option<i64>;
}

/// The store bound to this request, if the guard bound one.
pub fn current() -> Option<Result<Store, ApiError>> {
    match CURRENT.try_with(Clone::clone) {
        Ok(Bound::Pinned) => None,
        Ok(Bound::Store(store, _)) => Some(Ok(store)),
        Ok(Bound::Unavailable(why)) => Some(Err(ApiError::Unavailable(why))),
        Err(_) => None,
    }
}

/// The namespace this request is bound to, when it is a brewery rather than the pinned store.
pub fn current_namespace() -> Option<String> {
    match CURRENT.try_with(Clone::clone) {
        Ok(Bound::Store(_, namespace)) => Some(namespace),
        _ => None,
    }
}

/// Run the rest of a request with `bound` in scope.
pub async fn scope<F: std::future::Future>(bound: Bound, work: F) -> F::Output {
    CURRENT.scope(bound, work).await
}

/// Run `work` bound to `bound` and `account` (`Principal::account_id`, never from client).
pub async fn scope_for<F: std::future::Future>(account: Option<i64>, bound: Bound, work: F) -> F::Output {
    ACCOUNT.scope(account, CURRENT.scope(bound, work)).await
}

/// The authenticated account id (`user_id`) for per-user preferences, if any.
pub fn current_account() -> Option<i64> {
    ACCOUNT.try_with(Clone::clone).ok().flatten()
}
