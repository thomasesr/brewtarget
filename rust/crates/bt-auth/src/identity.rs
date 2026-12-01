// SPDX-License-Identifier: GPL-3.0-or-later
//
// bt-auth/src/identity.rs is part of Brewtarget, and is copyright the following authors 2026:
//   • The Brewtarget contributors
//
// Brewtarget is free software: you can redistribute it and/or modify it under the terms of the GNU General Public
// License as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later
// version.  See <http://www.gnu.org/licenses/>.

//! Folding a username or an address into the key it is matched by.
//!
//! Two columns, not one: `username` is what the brewer typed and is only ever shown back, and
//! `username_key` is what a login matches and what the `UNIQUE` sits on.  `Tom` and `tom` must be
//! one account, and someone who signs in as `TOM` should get it -- but the name on the screen
//! should still be the one they chose.
//!
//! The fold is NFKC followed by a lower casing.  NFKC first because otherwise the composed and
//! decomposed spellings of the same accented name are two different keys, and a brewer who types
//! their name on a different keyboard cannot log in.

use unicode_normalization::UnicodeNormalization;

use crate::AuthError;

/// The longest a username may be, in characters after folding.
pub const MAXIMUM_USERNAME: usize = 64;
/// The longest an address may be.  Practically every real one is far shorter.
pub const MAXIMUM_EMAIL: usize = 254;

/// Normalise and lower case, which is what makes two spellings one key.
fn fold(value: &str) -> String {
    value.trim().nfkc().collect::<String>().to_lowercase()
}

/// The key a username is matched by, or why it is not a username.
pub fn username_key(username: &str) -> Result<String, AuthError> {
    let key = fold(username);
    if key.is_empty() {
        return Err(AuthError::Invalid("a username cannot be blank".to_owned()));
    }
    if key.chars().count() > MAXIMUM_USERNAME {
        return Err(AuthError::Invalid(format!("a username is at most {MAXIMUM_USERNAME} characters")));
    }
    // Control characters and separators are refused rather than stripped: a name containing a
    // newline or a zero-width space looks like another name on the screen, which is the whole
    // trick an impersonation relies on.
    if key.chars().any(|c| c.is_control() || c.is_whitespace() && c != ' ') {
        return Err(AuthError::Invalid("a username cannot contain control characters".to_owned()));
    }
    Ok(key)
}

/// The key an address is matched by.
///
/// Deliberately not a full RFC 5322 parser.  The grammar admits things no mail server accepts and
/// rejects nothing that matters here, where an address is a label on an account rather than
/// something this server ever posts to.  What is checked is that it has one `@` with something on
/// each side and no spaces, which is what catches a typo.
pub fn email_key(email: &str) -> Result<Option<String>, AuthError> {
    let key = fold(email);
    if key.is_empty() {
        return Ok(None);
    }
    if key.len() > MAXIMUM_EMAIL {
        return Err(AuthError::Invalid("that address is too long".to_owned()));
    }
    let mut parts = key.split('@');
    let local = parts.next().unwrap_or_default();
    let domain = parts.next().unwrap_or_default();
    let shaped = parts.next().is_none()
        && !local.is_empty()
        && !domain.is_empty()
        && domain.contains('.')
        && !key.chars().any(|c| c.is_whitespace() || c.is_control());
    if !shaped {
        return Err(AuthError::Invalid(format!("{email:?} does not look like an email address")));
    }
    Ok(Some(key))
}

/// What is stored in the `username` column: trimmed, but otherwise as it was typed.
pub fn display_form(value: &str) -> String {
    value.trim().nfkc().collect()
}
