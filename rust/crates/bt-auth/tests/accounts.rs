// SPDX-License-Identifier: GPL-3.0-or-later
//
// bt-auth/tests/accounts.rs is part of Brewtarget, and is copyright the following authors 2026:
//   • The Brewtarget contributors
//
// Brewtarget is free software: you can redistribute it and/or modify it under the terms of the GNU General Public
// License as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later
// version.  See <http://www.gnu.org/licenses/>.

//! Accounts, through the only door this crate offers.
//!
//! Nothing in here reaches the pool.  That is the point of the file: everything the server will
//! ever need to do to an account is done through the crate's own functions, and if a test needs
//! something they do not offer, the server would have needed it too.

use bt_auth::{AuthStore, NewAccount, Role, Secret, Status, accounts, identity, sessions};

const PASSWORD: &str = "correct horse battery staple";

async fn fresh(label: &str) -> AuthStore {
    let path = std::env::temp_dir().join(format!("bt-auth-accounts-{label}.sqlite"));
    let _ = std::fs::remove_file(&path);
    std::fs::File::create(&path).expect("create database file");
    let auth = AuthStore::connect(&format!("sqlite://{}", path.display())).await.expect("connect");
    assert_eq!(auth.prepare().await.expect("prepare"), bt_auth::schema::LATEST_VERSION);
    auth
}

fn an_account(username: &str, role: Role) -> NewAccount {
    NewAccount { username: username.to_owned(), email: None, display_name: None, password: Secret::new(PASSWORD), role }
}

#[tokio::test]
async fn an_account_is_made_and_found_again() {
    let auth = fresh("create").await;
    assert_eq!(accounts::count(&auth).await.expect("count"), 0);

    let made = accounts::create(
        &auth,
        NewAccount {
            username: "  Tom  ".to_owned(),
            email: Some("Tom@Example.COM".to_owned()),
            ..an_account("Tom", Role::Admin)
        },
    )
    .await
    .expect("create");

    assert_eq!(made.username, "Tom", "shown as it was typed, trimmed");
    assert_eq!(made.role, Role::Admin);
    assert_eq!(made.status, Status::Active);
    assert_eq!(made.display_name, "Tom", "no name given, so the username stands in");

    // Found by the folded key, whatever case the brewer types next time.
    let key = identity::username_key("TOM").unwrap();
    let found = accounts::by_username_key(&auth, &key).await.expect("lookup").expect("found");
    assert_eq!(found.id, made.id);
    assert_eq!(accounts::by_id(&auth, made.id).await.expect("by id").expect("found").id, made.id);
    assert_eq!(accounts::count(&auth).await.expect("count"), 1);
}

#[tokio::test]
async fn a_taken_name_is_refused_rather_than_duplicated() {
    let auth = fresh("taken").await;
    accounts::create(&auth, an_account("tom", Role::User)).await.expect("first");
    let again = accounts::create(&auth, an_account("tom", Role::User)).await;
    assert!(matches!(again, Err(bt_auth::AuthError::Taken(_))), "{again:?}");
}

#[tokio::test]
async fn a_short_password_never_reaches_the_table() {
    let auth = fresh("weak").await;
    let refused =
        accounts::create(&auth, NewAccount { password: Secret::new("short"), ..an_account("tom", Role::User) }).await;
    assert!(matches!(refused, Err(bt_auth::AuthError::Invalid(_))), "{refused:?}");
    assert_eq!(accounts::count(&auth).await.expect("count"), 0, "and left nothing behind");
}

#[tokio::test]
async fn a_role_and_a_status_can_be_changed() {
    let auth = fresh("amend").await;
    let made = accounts::create(&auth, an_account("tom", Role::User)).await.expect("create");

    accounts::set_role(&auth, made.id, Role::Viewer).await.expect("set role");
    accounts::set_status(&auth, made.id, Status::Disabled).await.expect("set status");

    let read = accounts::by_id(&auth, made.id).await.expect("read").expect("found");
    assert_eq!(read.role, Role::Viewer);
    assert!(!read.role.may_write(), "a viewer is refused by every write route");
    assert_eq!(read.status, Status::Disabled);

    // An account that is not there is said to be not there, rather than quietly doing nothing.
    let missing = accounts::set_role(&auth, 9999, Role::Admin).await;
    assert!(matches!(missing, Err(bt_auth::AuthError::NoSuchAccount)), "{missing:?}");
}

#[tokio::test]
async fn a_new_password_works_and_the_old_one_stops() {
    let auth = fresh("password").await;
    let made = accounts::create(&auth, an_account("tom", Role::User)).await.expect("create");
    let origin = bt_auth::audit::Origin::default();

    accounts::set_password(&auth, made.id, &Secret::new("a different password")).await.expect("set");

    let old = sessions::login(&auth, "tom", &Secret::new(PASSWORD), &origin).await;
    assert!(matches!(old, Err(bt_auth::AuthError::Credentials)), "{old:?}");
    sessions::login(&auth, "tom", &Secret::new("a different password"), &origin).await.expect("the new one");

    // And a password that fails the rules does not replace a working one.
    let refused = accounts::set_password(&auth, made.id, &Secret::new("short")).await;
    assert!(matches!(refused, Err(bt_auth::AuthError::Invalid(_))), "{refused:?}");
    sessions::login(&auth, "tom", &Secret::new("a different password"), &origin).await.expect("still the new one");
}

#[tokio::test]
async fn deleting_an_account_takes_its_sessions_with_it() {
    let auth = fresh("delete").await;
    let made = accounts::create(&auth, an_account("tom", Role::User)).await.expect("create");
    let origin = bt_auth::audit::Origin::default();
    let (_, token) = sessions::login(&auth, "tom", &Secret::new(PASSWORD), &origin).await.expect("login");
    assert_eq!(sessions::count_for(&auth, made.id).await.expect("count"), 1);

    accounts::delete(&auth, made.id).await.expect("delete");

    assert_eq!(accounts::count(&auth).await.expect("count"), 0);
    assert_eq!(sessions::count_for(&auth, made.id).await.expect("count"), 0);
    assert!(sessions::authenticate(&auth, token.expose()).await.expect("authenticate").is_none());

    // What it did is still there, and still says who did it.
    let log = bt_auth::audit::recent(&auth, 10).await.expect("audit");
    let login = log.iter().find(|row| row.action == "login").expect("the login is recorded");
    assert_eq!(login.actor_label.as_deref(), Some("tom"));
    assert_eq!(login.actor_id, None, "the account it named is forgotten");
}
