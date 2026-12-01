// SPDX-License-Identifier: GPL-3.0-or-later
//
// bt-auth/src/namespace.rs is part of Brewtarget, and is copyright the following authors 2026:
//   • The Brewtarget contributors
//
// Brewtarget is free software: you can redistribute it and/or modify it under the terms of the GNU General Public
// License as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later
// version.  See <http://www.gnu.org/licenses/>.

//! What a brewery's database is called, and the one place that decides.
//!
//! Schema and database names **cannot be bound as query parameters**; they are interpolated into
//! DDL as text. This is the only place in the system where that happens, so it is the only place
//! this name is made and the only place it is checked.
//!
//! The name is readable on purpose -- `bt_b_ashdown_brewery_3f9a1c22` -- because somebody at a
//! `psql` prompt at three in the morning should be able to tell which brewery they are looking
//! at without a lookup table.
//!
//! The slug is **generated from** the brewery's name, never taken from it. Everything that is
//! not an ASCII letter or digit becomes an underscore, runs are collapsed, the ends are trimmed
//! and the result is cut short. A brewery called `"; DROP SCHEMA public CASCADE; --` slugs to
//! `drop_schema_public_cascade`, which is an unremarkable identifier and not a statement.
//!
//! What answers the risk is the validation rather than the provenance, and the two are
//! independent: the slug can only hold `[a-z0-9_]` by how it is built, *and* the whole name must
//! pass [`Namespace::parse`] immediately before it is used.

use unicode_normalization::UnicodeNormalization;

use crate::AuthError;

/// The longest a slug may be, before the key is added.
pub const LONGEST_SLUG: usize = 24;

/// What a name with no ASCII in it slugs to.
///
/// Honest rather than clever: a brewery written entirely in a script this cannot transliterate
/// gets a generic slug and a unique key, and is identified by the key.
pub const FALLBACK_SLUG: &str = "brewery";

/// The prefix every brewery namespace carries, so one is recognisable among other schemas.
pub const PREFIX: &str = "bt_b_";

/// A validated namespace name.
///
/// The only way to get one is [`Namespace::parse`] or [`Namespace::fresh`], and the only way to
/// read it is [`Namespace::as_str`]. Code that interpolates a name into DDL asks for this type,
/// so "was it checked?" is answered by the signature rather than by reading the caller.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Namespace(String);

impl Namespace {
    /// Make a name for a brewery called `name`.
    ///
    /// `key` is eight hex characters from the same source of randomness as everything else. It
    /// is what makes the name unique, so two breweries called the same thing need no retry loop
    /// -- and it is why the slug can be lossy without consequence.
    pub fn fresh(name: &str, key: &str) -> Result<Self, AuthError> {
        Self::parse(&format!("{PREFIX}{}_{key}", slug(name)))
    }

    /// Check a name, and refuse anything that is not one.
    ///
    /// Called immediately before every interpolation. A value failing this is an internal
    /// invariant violation rather than a user error: the only things that reach it were made by
    /// `fresh` or read back out of a column `fresh` wrote.
    pub fn parse(name: &str) -> Result<Self, AuthError> {
        let Some(rest) = name.strip_prefix(PREFIX) else {
            return Err(refuse(name));
        };
        let Some((slug, key)) = rest.rsplit_once('_') else {
            return Err(refuse(name));
        };
        let slug_ok = (1..=LONGEST_SLUG).contains(&slug.len())
            && slug.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_');
        let key_ok = key.len() == 8 && key.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase());
        if slug_ok && key_ok { Ok(Namespace(name.to_owned())) } else { Err(refuse(name)) }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The slug half, for showing somebody which brewery a namespace belongs to.
    pub fn slug(&self) -> &str {
        let rest = self.0.strip_prefix(PREFIX).unwrap_or(&self.0);
        rest.rsplit_once('_').map(|(slug, _)| slug).unwrap_or(rest)
    }
}

impl std::fmt::Display for Namespace {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

fn refuse(name: &str) -> AuthError {
    AuthError::Internal(format!("{name:?} is not a namespace this server made"))
}

/// Turn a brewery's name into the readable half of its namespace.
///
/// Lossy on purpose. The key is what makes the name unique; this only has to make it legible.
pub fn slug(name: &str) -> String {
    let folded: String = name.trim().nfkc().collect::<String>().to_lowercase();
    let mut out = String::with_capacity(LONGEST_SLUG);
    let mut last_was_underscore = false;
    for character in folded.chars() {
        if character.is_ascii_lowercase() || character.is_ascii_digit() {
            out.push(character);
            last_was_underscore = false;
        } else if !last_was_underscore {
            out.push('_');
            last_was_underscore = true;
        }
        if out.len() >= LONGEST_SLUG {
            break;
        }
    }
    let trimmed = out.trim_matches('_');
    if trimmed.is_empty() { FALLBACK_SLUG.to_owned() } else { trimmed.to_owned() }
}

/// Eight hex characters, from the operating system.
pub fn fresh_key() -> Result<String, AuthError> {
    let mut bytes = [0u8; 4];
    getrandom::fill(&mut bytes).map_err(|error| AuthError::Internal(format!("no randomness: {error}")))?;
    use std::fmt::Write;
    let mut hex = String::with_capacity(8);
    for byte in bytes {
        let _ = write!(hex, "{byte:02x}");
    }
    Ok(hex)
}
