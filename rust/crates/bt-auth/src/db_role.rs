// SPDX-License-Identifier: GPL-3.0-or-later
//
// bt-auth/src/db_role.rs is part of Brewtarget, and is copyright the following authors 2026:
//   • The Brewtarget contributors
//
// Brewtarget is free software: you can redistribute it and/or modify it under the terms of the GNU General Public
// License as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later
// version.  See <http://www.gnu.org/licenses/>.

//! Per-user database role names and tiers (PLAN.md Appendix B *Per-user database roles*).
//!
//! A database role name **cannot be bound as a query parameter**; it is interpolated into DDL
//! (`CREATE ROLE`, `GRANT`, `OWNER TO`, `DROP ROLE`) and into a connection `user=`. This is the
//! single choke point that makes one. The name is **server-generated**, **never derived from
//! username** (`username` is not charset-restricted; `username_key` is NFKC + case-fold, not
//! `[a-z0-9_]`), strictly validated, and quoted per dialect at interpolation. It is **not a
//! secret**: no database password is stored; the role connects without a password under
//! `pg_hba` trust (or, where required, a secret kept out of logs).

use crate::AuthError;

/// Prefix for per-user database roles, distinct from `bt_b_*` brewery namespaces and `bt_auth`.
pub const PREFIX: &str = "bt_r_";

/// Random key length in bytes (rendered as `2 * n` lowercase hex characters).
const KEY_BYTES: usize = 8;

/// A fresh, safe, unique per-user database role name. 128 bits from the OS, no username.
pub fn fresh() -> Result<String, AuthError> {
    let mut bytes = [0u8; KEY_BYTES];
    getrandom::fill(&mut bytes).map_err(|error| AuthError::Internal(format!("no randomness: {error}")))?;
    let mut hex = String::with_capacity(PREFIX.len() + bytes.len() * 2);
    hex.push_str(PREFIX);
    for byte in bytes {
        hex.push(char::from_digit((byte >> 4) as u32, 16).unwrap_or('0'));
        hex.push(char::from_digit((byte & 0x0f) as u32, 16).unwrap_or('0'));
    }
    Ok(hex)
}

/// Validate a per-user database role name immediately before interpolation. Failure is an
/// internal invariant violation, not user error.
pub fn parse(name: &str) -> Result<&str, AuthError> {
    let Some(rest) = name.strip_prefix(PREFIX) else {
        return Err(AuthError::Internal(format!("{name:?} is not a database role this server made")));
    };
    let ok = rest.len() == KEY_BYTES * 2 && rest.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase());
    if ok { Ok(name) } else { Err(AuthError::Internal(format!("{name:?} is not a database role this server made"))) }
}

/// A database permission tier (C3). These are **database** role names, distinct from and not a
/// rename of app `Role::{admin,user,viewer}`. Granted per-user on own brewery schema only.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tier {
    /// Brewery schema owner; exactly one per brewery; `OWNER TO`. (app `admin`.)
    Owner,
    /// Read + write own schema. (app `user`.)
    Brewer,
    /// Read-only. (app `viewer`.)
    Viewer,
}

/// The constant group-role name for a tier.
pub const OWNER: &str = "Owner";
pub const BREWER: &str = "Brewer";
pub const VIEWER: &str = "Viewer";

impl Tier {
    pub fn group(self) -> &'static str {
        match self {
            Tier::Owner => OWNER,
            Tier::Brewer => BREWER,
            Tier::Viewer => VIEWER,
        }
    }

    /// From app role; app `role` itself is unchanged.
    pub fn of(role: crate::Role) -> Self {
        match role {
            crate::Role::Admin => Tier::Owner,
            crate::Role::User => Tier::Brewer,
            crate::Role::Viewer => Tier::Viewer,
        }
    }

    /// Whether this tier may write.
    pub fn may_write(self) -> bool {
        !matches!(self, Tier::Viewer)
    }
}
