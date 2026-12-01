// SPDX-License-Identifier: GPL-3.0-or-later
//
// bt-auth/src/password.rs is part of Brewtarget, and is copyright the following authors 2026:
//   • The Brewtarget contributors
//
// Brewtarget is free software: you can redistribute it and/or modify it under the terms of the GNU General Public
// License as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later
// version.  See <http://www.gnu.org/licenses/>.

//! Passwords: hashed with Argon2id, compared in constant time, and never printed.
//!
//! The parameters are written into the stored string rather than assumed, which is what lets them
//! be raised later: an old hash still verifies under the parameters it was made with, and is
//! quietly replaced on the next successful login (`PLAN.md` Appendix A).

use std::sync::OnceLock;

use argon2::{Algorithm, Argon2, Params, PasswordHash, PasswordHasher, PasswordVerifier, Version};

use crate::AuthError;

/// The shortest password an account may be given.
///
/// NIST SP 800-63B's floor, and no composition rules to go with it -- demanding a digit and a
/// capital produces `Password1!` and nothing better.  What makes this defensible at eight rather
/// than more is the rest of the design: Argon2id at 19 MiB makes an offline guess expensive, and
/// the lockout in `rate_limit` makes an online one pointless.
pub const MINIMUM_LENGTH: usize = 8;

/// The longest.  Argon2 costs what it is asked to cost, so an unbounded password is a way to make
/// the server do unbounded work.
pub const MAXIMUM_LENGTH: usize = 1024;

/// A password, in the clear, that cannot be printed by accident.
///
/// `Debug` is the one that matters: a struct holding a password is otherwise one `#[derive]` away
/// from writing it into a log line or a panic message.
#[derive(Clone)]
pub struct Secret(String);

impl Secret {
    pub fn new(password: impl Into<String>) -> Self {
        Secret(password.into())
    }

    /// The password itself.  Named so that reaching for it is visible in review.
    pub fn expose(&self) -> &str {
        &self.0
    }

    /// Check it against the rules before it is ever hashed.
    pub fn validated(self) -> Result<Self, AuthError> {
        let length = self.0.chars().count();
        if length < MINIMUM_LENGTH {
            return Err(AuthError::Invalid(format!("a password needs at least {MINIMUM_LENGTH} characters")));
        }
        if self.0.len() > MAXIMUM_LENGTH {
            return Err(AuthError::Invalid("that password is too long".to_owned()));
        }
        Ok(self)
    }
}

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Secret(<redacted>)")
    }
}

/// The parameters new passwords are hashed with today.
///
/// OWASP's Argon2id recommendation: 19 MiB of memory, two passes, one lane.  Raising these is a
/// matter of changing them here -- every stored hash carries the parameters it was made with.
fn hasher() -> Argon2<'static> {
    let params = Params::new(19 * 1024, 2, 1, None).expect("argon2 parameters are in range");
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
}

/// Hash a password for storage, salted with 16 fresh random bytes.
pub fn hash(password: &Secret) -> Result<String, AuthError> {
    let mut salt = [0u8; 16];
    getrandom::fill(&mut salt).map_err(|error| AuthError::Internal(format!("no randomness: {error}")))?;
    hasher()
        .hash_password_with_salt(password.expose().as_bytes(), &salt)
        .map(|hash| hash.to_string())
        .map_err(|error| AuthError::Internal(format!("could not hash a password: {error}")))
}

/// Whether `password` is the one `stored` was made from.
///
/// `PasswordVerifier` compares in constant time, so this does not leak how much of a wrong
/// password was right.
pub fn verify(password: &Secret, stored: &str) -> bool {
    match PasswordHash::new(stored) {
        Ok(parsed) => hasher().verify_password(password.expose().as_bytes(), &parsed).is_ok(),
        // A hash we cannot parse is a hash nothing verifies against.  It is also a corrupt row,
        // so it is worth a line in the log -- without the row in it.
        Err(error) => {
            tracing::error!(%error, "an account has an unreadable password hash");
            false
        }
    }
}

/// Do the work of a verification against an account that does not exist.
///
/// Without this, a login against an unknown name returns as soon as the lookup misses while one
/// against a real name waits for Argon2, and the difference says which usernames are real.
pub fn verify_absent(password: &Secret) {
    static DUMMY: OnceLock<String> = OnceLock::new();
    let dummy =
        DUMMY.get_or_init(|| hash(&Secret::new("a password that is nobody's")).unwrap_or_else(|_| String::new()));
    if !dummy.is_empty() {
        let _ = verify(password, dummy);
    }
}

/// Whether `stored` was made with parameters we have since raised.
///
/// A password that still verifies under weaker parameters is re-hashed on the next successful
/// login, so the stock of old hashes empties itself without anyone being asked to do anything.
pub fn needs_rehash(stored: &str) -> bool {
    let Ok(parsed) = PasswordHash::new(stored) else {
        return true;
    };
    let Ok(current) = Params::try_from(&parsed) else {
        return true;
    };
    let wanted = Params::new(19 * 1024, 2, 1, None).expect("argon2 parameters are in range");
    parsed.algorithm != Algorithm::Argon2id.ident()
        || current.m_cost() < wanted.m_cost()
        || current.t_cost() < wanted.t_cost()
}
