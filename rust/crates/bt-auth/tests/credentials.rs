// SPDX-License-Identifier: GPL-3.0-or-later
//
// bt-auth/tests/credentials.rs is part of Brewtarget, and is copyright the following authors 2026:
//   • The Brewtarget contributors
//
// Brewtarget is free software: you can redistribute it and/or modify it under the terms of the GNU General Public
// License as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later
// version.  See <http://www.gnu.org/licenses/>.

//! Passwords and the keys a login is matched by.

use bt_auth::identity::{email_key, username_key};
use bt_auth::password::{self, Secret};

#[test]
fn a_password_verifies_only_against_itself() {
    let secret = Secret::new("correct horse battery staple");
    let stored = password::hash(&secret).expect("hash");
    assert!(password::verify(&secret, &stored));
    assert!(!password::verify(&Secret::new("correct horse battery stapl"), &stored));
    assert!(!password::verify(&Secret::new(""), &stored));
}

#[test]
fn the_same_password_hashes_differently_every_time() {
    let secret = Secret::new("correct horse battery staple");
    // A fresh salt per password, so two accounts that chose the same one do not look alike in the
    // table -- and a stolen table cannot be attacked once for all of them at a time.
    assert_ne!(password::hash(&secret).expect("one"), password::hash(&secret).expect("two"));
}

#[test]
fn the_stored_hash_is_argon2id_and_carries_its_parameters() {
    let stored = password::hash(&Secret::new("correct horse battery staple")).expect("hash");
    assert!(stored.starts_with("$argon2id$"), "{stored}");
    assert!(stored.contains("m=19456"), "the memory cost is recorded: {stored}");
    assert!(stored.contains("t=2"), "and the passes: {stored}");
    assert!(!password::needs_rehash(&stored), "a hash just made is current");
}

#[test]
fn a_weaker_hash_is_marked_for_replacement() {
    // An Argon2id hash made with a tenth of the memory: still verifiable, no longer good enough.
    let weak = "$argon2id$v=19$m=1024,t=1,p=1$c29tZXNhbHR2YWx1ZQ$pJ1hA0CkqSnqAeDLyMJmGQy1kLe9iKv1kGQ2j3nCqgI";
    assert!(password::needs_rehash(weak));
    // So is anything that is not a hash at all.
    assert!(password::needs_rehash("not a hash"));
}

#[test]
fn a_password_is_never_printed() {
    let secret = Secret::new("correct horse battery staple");
    let printed = format!("{secret:?}");
    assert!(!printed.contains("horse"), "{printed}");
    assert_eq!(printed, "Secret(<redacted>)");
}

#[test]
fn a_password_has_a_floor_and_a_ceiling() {
    assert!(Secret::new("short").validated().is_err());
    assert!(Secret::new("1234567").validated().is_err(), "one short of the floor");
    assert!(Secret::new("12345678").validated().is_ok(), "exactly the floor");
    assert!(Secret::new("correct horse battery staple").validated().is_ok());
    assert!(Secret::new("x".repeat(2000)).validated().is_err());
}

#[test]
fn a_username_folds_to_one_key() {
    assert_eq!(username_key("Tom").unwrap(), "tom");
    assert_eq!(username_key("  TOM  ").unwrap(), "tom");
    // Composed and decomposed spellings of the same name are the same account.
    assert_eq!(username_key("josé").unwrap(), username_key("jose\u{301}").unwrap());
    assert!(username_key("").is_err());
    assert!(username_key("   ").is_err());
    assert!(username_key("tom\nmallory").is_err());
    assert!(username_key(&"x".repeat(65)).is_err());
}

#[test]
fn an_address_is_optional_and_lightly_checked() {
    assert_eq!(email_key("Tom@Example.COM").unwrap(), Some("tom@example.com".to_owned()));
    assert_eq!(email_key("").unwrap(), None);
    assert_eq!(email_key("   ").unwrap(), None);
    assert!(email_key("tom").is_err());
    assert!(email_key("tom@localhost").is_err());
    assert!(email_key("tom@@example.com").is_err());
    assert!(email_key("tom @example.com").is_err());
}
