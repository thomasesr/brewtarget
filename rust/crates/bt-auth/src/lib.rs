// SPDX-License-Identifier: GPL-3.0-or-later
//
// bt-auth/src/lib.rs is part of Brewtarget, and is copyright the following authors 2026:
//   • The Brewtarget contributors
//
// Brewtarget is free software: you can redistribute it and/or modify it under the terms of the GNU General Public
// License as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later
// version.
//
// Brewtarget is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the implied
// warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the GNU General Public License for more
// details.
//
// You should have received a copy of the GNU General Public License along with this program.  If not, see
// <http://www.gnu.org/licenses/>.

//! Accounts, passwords, sessions and the audit log.
//!
//! Phase 10 of `PLAN.md`; the design is Appendix A.  The desktop application had no login because
//! it was a local single-user program, so none of this is a port -- it is what a server exposed
//! over a network needs before it may be exposed.
//!
//! The store this crate talks to is **not** the brewing database.  It has its own URL, its own
//! migration chain and its own pool, which is what keeps a brewing database a pristine Brewtarget
//! file the C++ desktop application still opens.

#![forbid(unsafe_code)]

pub mod accounts;
pub mod audit;
pub mod brewery;
pub mod db_role;
pub mod identity;
pub mod invites;
pub mod namespace;
pub mod password;
pub mod preference;
pub mod rate_limit;
pub mod schema;
pub mod sessions;
pub mod settings;
pub mod store;

pub use accounts::{Account, NewAccount, Role, Status};
pub use brewery::Brewery;
pub use password::Secret;
pub use sessions::{Session, SessionToken};
pub use store::{AUTH_NAMESPACE, AuthStore};

/// This moment, as milliseconds since the epoch, UTC.
///
/// One clock for the whole crate, so a session's expiry and an audit row's timestamp are on the
/// same scale and comparable without a conversion.
pub(crate) fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

/// What can go wrong in here.
///
/// Deliberately coarse at the edges that face a caller: a login either worked or it did not, and
/// which of the several reasons it did not is never told apart in a response.  See
/// [`AuthError::Credentials`].
#[derive(Debug, thiserror::Error)]
pub enum AuthError {
    /// The one answer a failed login ever gets: no account, wrong password, disabled account and
    /// locked-out account are all this, so a caller cannot learn which accounts exist.
    #[error("the username or password is not right")]
    Credentials,
    /// Too many attempts, too fast.  Reported to the caller as [`AuthError::Credentials`].
    #[error("too many attempts")]
    RateLimited,
    #[error("{0}")]
    Invalid(String),
    #[error("{0} is already taken")]
    Taken(String),
    #[error("no such account")]
    NoSuchAccount,
    #[error(transparent)]
    Store(#[from] bt_store::StoreError),
    #[error(transparent)]
    Database(#[from] sqlx::Error),
    #[error("{0}")]
    Internal(String),
}
