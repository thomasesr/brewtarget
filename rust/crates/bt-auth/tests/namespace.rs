// SPDX-License-Identifier: GPL-3.0-or-later
//
// bt-auth/tests/namespace.rs is part of Brewtarget, and is copyright the following authors 2026:
//   • The Brewtarget contributors
//
// Brewtarget is free software: you can redistribute it and/or modify it under the terms of the GNU General Public
// License as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later
// version.  See <http://www.gnu.org/licenses/>.

//! What a brewery's database is called.
//!
//! This is the only place in the system where a name reaches SQL as interpolated text, so it is
//! the file where being wrong matters most.

use bt_auth::namespace::{self, Namespace};

#[test]
fn a_name_becomes_something_a_person_can_read() {
    assert_eq!(namespace::slug("Ashdown Brewery"), "ashdown_brewery");
    assert_eq!(namespace::slug("  The Hop & Vine  "), "the_hop_vine");
    assert_eq!(namespace::slug("Brasserie d'Orval"), "brasserie_d_orval");
    assert_eq!(namespace::slug("Three Floyds 1996"), "three_floyds_1996");
}

#[test]
fn a_name_that_is_a_statement_becomes_an_identifier() {
    // The whole reason this function exists rather than the name being used as given.  Cut to
    // length like any other name, which is why this asserts what it is rather than what it says.
    let dangerous = namespace::slug("\"; DROP SCHEMA public CASCADE; --");
    assert!(dangerous.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_'), "{dangerous}");
    assert!(dangerous.starts_with("drop_schema_public"), "{dangerous}");
    assert!(!dangerous.contains(';') && !dangerous.contains('"') && !dangerous.contains('-'), "{dangerous}");
    assert_eq!(namespace::slug("a`b"), "a_b");
    assert_eq!(namespace::slug("../../etc/passwd"), "etc_passwd");
    assert_eq!(namespace::slug("tab\there"), "tab_here");
    assert_eq!(namespace::slug("new\nline"), "new_line");
}

#[test]
fn a_name_with_no_ascii_in_it_is_still_a_brewery() {
    // Honest rather than clever: it gets a generic slug and is identified by its key.
    assert_eq!(namespace::slug("醸造所"), "brewery");
    assert_eq!(namespace::slug("Пивоварня"), "brewery");
    assert_eq!(namespace::slug(""), "brewery");
    assert_eq!(namespace::slug("   "), "brewery");
    assert_eq!(namespace::slug("!!!"), "brewery");
}

#[test]
fn a_very_long_name_is_cut_and_not_left_ragged() {
    let slug = namespace::slug("The Extraordinarily Long Name Of A Brewery That Goes On");
    assert!(slug.len() <= namespace::LONGEST_SLUG, "{slug}");
    assert!(!slug.ends_with('_'), "a trailing underscore makes a name that reads as unfinished: {slug}");
    assert!(!slug.starts_with('_'), "{slug}");
}

#[test]
fn two_breweries_of_the_same_name_do_not_collide() {
    let one = Namespace::fresh("Ashdown Brewery", &namespace::fresh_key().unwrap()).unwrap();
    let two = Namespace::fresh("Ashdown Brewery", &namespace::fresh_key().unwrap()).unwrap();
    assert_ne!(one, two, "the key is what makes it unique, so neither has to retry");
    assert_eq!(one.slug(), "ashdown_brewery");
    assert_eq!(two.slug(), "ashdown_brewery");
}

#[test]
fn a_made_name_is_a_name_that_passes() {
    for brewery in ["Ashdown Brewery", "醸造所", "!!!", "x", "\"; DROP SCHEMA public CASCADE; --"] {
        let made = Namespace::fresh(brewery, &namespace::fresh_key().unwrap()).expect(brewery);
        Namespace::parse(made.as_str()).unwrap_or_else(|_| panic!("{brewery} made {made}, which does not parse"));
        assert!(made.as_str().starts_with("bt_b_"), "{made}");
    }
}

#[test]
fn anything_this_server_did_not_make_is_refused() {
    for not_a_namespace in [
        "",
        "public",
        "bt_b_",
        "bt_b_ashdown",            // no key
        "bt_b_ashdown_zzzzzzzz",   // key is not hex
        "bt_b_ashdown_3F9A1C22",   // upper case hex is not what we write
        "bt_b_ashdown_3f9a1c2",    // key too short
        "bt_b_Ashdown_3f9a1c22",   // upper case in the slug
        "bt_b_ash\"down_3f9a1c22", // a quote, which is the whole worry
        "bt_b_ash down_3f9a1c22",
        "bt_b_ash;down_3f9a1c22",
        "bt_b_ash.down_3f9a1c22",
        "pg_catalog",
        "bt_b_thisslugisfartoolongtobeallowed_3f9a1c22",
    ] {
        assert!(Namespace::parse(not_a_namespace).is_err(), "{not_a_namespace:?} was accepted");
    }
}

#[test]
fn a_key_is_eight_lower_case_hex_characters() {
    for _ in 0..50 {
        let key = namespace::fresh_key().unwrap();
        assert_eq!(key.len(), 8, "{key}");
        assert!(key.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()), "{key}");
    }
}
