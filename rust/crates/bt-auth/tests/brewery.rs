// SPDX-License-Identifier: GPL-3.0-or-later
//
// bt-auth/tests/brewery.rs is part of Brewtarget, and is copyright the following authors 2026:
//   • The Brewtarget contributors
//
// Brewtarget is free software: you can redistribute it and/or modify it under the terms of the GNU General Public
// License as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later
// version.  See <http://www.gnu.org/licenses/>.

//! Breweries, and what happens to a server that already had accounts before there were any.

use bt_auth::brewery::{self, Backend, Status};
use bt_auth::{AuthStore, NewAccount, Role, Secret, accounts};

const PASSWORD: &str = "a test password";

async fn fresh(label: &str) -> AuthStore {
    let path = std::env::temp_dir().join(format!("bt-auth-brewery-{label}.sqlite"));
    let _ = std::fs::remove_file(&path);
    std::fs::File::create(&path).expect("create the database file");
    let auth = AuthStore::connect(&format!("sqlite://{}", path.display())).await.expect("connect");
    auth.prepare().await.expect("prepare");
    auth
}

fn an_account(username: &str) -> NewAccount {
    NewAccount {
        username: username.to_owned(),
        email: None,
        display_name: None,
        password: Secret::new(PASSWORD),
        role: Role::Admin,
    }
}

#[tokio::test]
async fn a_brewery_is_made_with_a_name_a_person_chose_and_one_this_server_did() {
    let auth = fresh("create").await;
    let made = brewery::create(&auth, "  Ashdown Brewery  ", Backend::Sqlite).await.expect("create");

    assert_eq!(made.name, "Ashdown Brewery", "kept as it was typed, trimmed");
    assert!(made.namespace.starts_with("bt_b_ashdown_brewery_"), "{}", made.namespace);
    assert_eq!(made.status, Status::Provisioning, "the row exists; the library does not yet");
    assert_eq!(made.backend, Backend::Sqlite);
    // And it reads back through the same gate it was written through.
    made.namespace().expect("the namespace this server made is one it accepts");

    assert_eq!(brewery::by_id(&auth, made.id).await.expect("by id").expect("found").name, "Ashdown Brewery");
    assert_eq!(brewery::count(&auth).await.expect("count"), 1);
}

#[tokio::test]
async fn two_breweries_of_the_same_name_are_two_breweries() {
    let auth = fresh("same-name").await;
    let one = brewery::create(&auth, "Ashdown Brewery", Backend::Sqlite).await.expect("one");
    let two = brewery::create(&auth, "Ashdown Brewery", Backend::Sqlite).await.expect("two");

    assert_ne!(one.id, two.id);
    assert_ne!(one.namespace, two.namespace, "the key is what separates them, so neither had to retry");
    assert_eq!(brewery::count(&auth).await.expect("count"), 2);
}

#[tokio::test]
async fn a_brewery_needs_a_name() {
    let auth = fresh("nameless").await;
    assert!(brewery::create(&auth, "", Backend::Sqlite).await.is_err());
    assert!(brewery::create(&auth, "   ", Backend::Sqlite).await.is_err());
    assert!(brewery::create(&auth, &"x".repeat(200), Backend::Sqlite).await.is_err());
    // But a name with nothing ASCII in it is a name, and gets a namespace it can be found by.
    let made = brewery::create(&auth, "醸造所", Backend::Sqlite).await.expect("a brewery");
    assert!(made.namespace.starts_with("bt_b_brewery_"), "{}", made.namespace);
}

#[tokio::test]
async fn being_in_a_brewery_and_administering_the_server_are_two_questions() {
    let auth = fresh("two-questions").await;
    let account = accounts::create(&auth, an_account("thomas")).await.expect("create");
    let brewery = brewery::create(&auth, "Ashdown", Backend::Sqlite).await.expect("brewery");
    brewery::place_account(&auth, account.id, brewery.id).await.expect("place");
    brewery::set_superuser(&auth, account.id, true).await.expect("superuser");

    let read = accounts::by_id(&auth, account.id).await.expect("read").expect("found");
    assert_eq!(read.brewery_id, Some(brewery.id));
    assert!(read.superuser, "administers the server");
    assert_eq!(read.role, Role::Admin, "and is still an admin of their own brewery, not instead of it");
}
