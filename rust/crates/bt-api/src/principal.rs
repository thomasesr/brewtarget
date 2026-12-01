// SPDX-License-Identifier: GPL-3.0-or-later
//
// bt-api/src/principal.rs is part of Brewtarget, and is copyright the following authors 2026:
//   • The Brewtarget contributors
//
// Brewtarget is free software: you can redistribute it and/or modify it under the terms of the GNU General Public
// License as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later
// version.  See <http://www.gnu.org/licenses/>.

//! Who is asking -- and the one place in the server that the `auth` feature changes.
//!
//! # The rule
//!
//! **`#[cfg(feature = "auth")]` appears in this file and nowhere else.** The usual way
//! conditionally-compiled authentication goes wrong is that the gate spreads into the handlers,
//! and one build quietly loses a check that the other build's tests still cover. So a handler
//! never asks whether authentication is compiled in. It asks a [`Principal`] what it may do, and
//! gets a truthful answer in both builds.
//!
//! # The two shapes
//!
//! With `auth` (the default), a principal is the account behind the session cookie, with the role
//! that account was given.
//!
//! Without it, there is one brewer -- whoever can reach the port -- and they may do everything,
//! which is exactly what Stage 1 already is and what the desktop build wants: a local application
//! does not show a login page. No accounts, no sessions, and no Argon2 in the binary.
//!
//! The same switch eventually gates tenancy: with no account there is nothing to resolve a tenant
//! from, so a build without `auth` is the pinned single-store mode of `PLAN.md` §5.

/// Whether this build knows what an account is.
///
/// Reported at startup and over the API, because the interface has to know whether to offer a
/// login page before anyone has logged in.
pub const AUTHENTICATION: bool = cfg!(feature = "auth");

/// Who is making a request.
#[derive(Debug, Clone)]
pub struct Principal {
    #[cfg(feature = "auth")]
    session: bt_auth::Session,
}

#[cfg(feature = "auth")]
impl Principal {
    /// The account behind a verified session.
    pub fn of(session: bt_auth::Session) -> Self {
        Principal { session }
    }

    /// Which account, for the audit log and for resolving the tenant in Phase 11.
    pub fn account_id(&self) -> Option<i64> {
        Some(self.session.account.id)
    }

    /// What to call them in a log line.
    pub fn label(&self) -> &str {
        &self.session.account.username
    }

    /// The session this came in on, as the audit log records it.
    pub fn session_ref(&self) -> Option<&str> {
        Some(&self.session.reference)
    }

    /// Whether this principal may change anything at all.  A `viewer` may not.
    pub fn may_write(&self) -> bool {
        self.session.account.role.may_write()
    }

    /// Whether this principal manages accounts and server settings.
    pub fn is_admin(&self) -> bool {
        self.session.account.role == bt_auth::Role::Admin
    }
}

#[cfg(not(feature = "auth"))]
impl Principal {
    /// The one brewer this build has.
    ///
    /// There is nothing to verify, because there is nothing an account could be distinguished
    /// from: whoever can reach the port is the owner of the data, exactly as the desktop
    /// application treats whoever can reach the file.
    pub fn local() -> Self {
        Principal {}
    }

    /// No account exists, so nothing names one.  Phase 11 reads this as "the single store".
    pub fn account_id(&self) -> Option<i64> {
        None
    }

    pub fn label(&self) -> &str {
        "the local brewer"
    }

    pub fn session_ref(&self) -> Option<&str> {
        None
    }

    /// Always.  A build with no accounts has no role to refuse with, and pretending otherwise
    /// would be a lock with no key rather than a safety measure.
    pub fn may_write(&self) -> bool {
        true
    }

    /// Always, for the same reason.
    pub fn is_admin(&self) -> bool {
        true
    }
}
