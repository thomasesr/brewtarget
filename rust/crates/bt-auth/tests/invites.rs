// SPDX-License-Identifier: GPL-3.0-or-later
//
// bt-auth/tests/invites.rs is part of Brewtarget, and is copyright the following authors 2026:
//   • The Brewtarget contributors
//
// Brewtarget is free software: you can redistribute it and/or modify it under the terms of the GNU General Public
// License as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later
// version.  See <http://www.gnu.org/licenses/>.

//! An invitation works exactly once, and every way it can fail sounds the same.

use bt_auth::brewery::{self, Backend};
use bt_auth::{AuthStore, NewAccount, Role, Secret, accounts, invites};

const PASSWORD: &str = "a test password";

async fn fresh(label: &str) -> AuthStore {
    let path = std::env::temp_dir().join(format!("bt-auth-invites-{label}.sqlite"));
    let _ = std::fs::remove_file(&path);
    std::fs::File::create(&path).expect("create the database file");
    let auth = AuthStore::connect(&format!("sqlite://{}", path.display())).await.expect("connect");
    auth.prepare().await.expect("prepare");
    auth
}

async fn a_brewery_and_its_admin(auth: &AuthStore) -> (i64, i64) {
    let account = accounts::create(
        auth,
        NewAccount {
            username: "brewer".to_owned(),
            email: None,
            display_name: None,
            password: Secret::new(PASSWORD),
            role: Role::Admin,
        },
    )
    .await
    .expect("account");
    let brewery = brewery::create(auth, "Ashdown", Backend::Sqlite).await.expect("brewery");
    brewery::place_account(auth, account.id, brewery.id).await.expect("place");
    (account.id, brewery.id)
}

#[tokio::test]
async fn an_invitation_is_used_once_and_expired_revoked_and_unknown_are_one_answer() {
    let auth = fresh("once").await;
    let (admin, brewery) = a_brewery_and_its_admin(&auth).await;
    let made = invites::create(&auth, brewery, Role::User, admin, None, 7).await.expect("invite");

    let first = invites::claim(&auth, &made.token).await.expect("the first claim");
    assert_eq!(first.brewery_id, brewery);
    let second = invites::claim(&auth, &made.token).await.expect_err("the second claim");
    let unknown = invites::claim(&auth, "0000000000000000000000000000000000000000000000000000000000000000")
        .await
        .expect_err("a token that never existed");
    assert_eq!(second.to_string(), unknown.to_string(), "an attempt learns nothing from the wording");

    // A revoked one, and an expired one, land on the same words.
    let revoked = invites::create(&auth, brewery, Role::User, admin, None, 7).await.expect("invite");
    invites::revoke(&auth, brewery, revoked.invite.id).await.expect("revoke");
    let revoked_err = invites::claim(&auth, &revoked.token).await.expect_err("revoked");

    let expired = invites::create(&auth, brewery, Role::User, admin, None, 7).await.expect("invite");
    // The auth store's own handle is private; a second connection to the same file is how a test
    // moves a clock that is otherwise only moved by waiting.
    let path = std::env::temp_dir().join("bt-auth-invites-once.sqlite");
    let raw = bt_store::Store::connect(&format!("sqlite://{}", path.display())).await.expect("connect");
    let sql = raw.placeholders("UPDATE invite SET expires_at = 0 WHERE id = ?");
    bt_store::dispatch!(&raw, |pool| { sqlx::query(&sql).bind(expired.invite.id).execute(pool).await.map(|_| ()) })
        .expect("expire it");
    let expired_err = invites::claim(&auth, &expired.token).await.expect_err("expired");

    assert_eq!(second.to_string(), revoked_err.to_string());
    assert_eq!(second.to_string(), expired_err.to_string());
}

#[tokio::test]
async fn leaking_one_brewerys_invitation_does_not_leak_the_other() {
    let auth = fresh("two").await;
    let (admin, one) = a_brewery_and_its_admin(&auth).await;
    let two = brewery::create(&auth, "Other", Backend::Sqlite).await.expect("brewery");
    let made = invites::create(&auth, one, Role::User, admin, None, 7).await.expect("invite");

    let claimed = invites::claim(&auth, &made.token).await.expect("claim");
    assert_eq!(claimed.brewery_id, one);
    assert_ne!(claimed.brewery_id, two.id);

    // Revoking with the wrong brewery's id reaches nothing.
    let other = invites::create(&auth, one, Role::User, admin, None, 7).await.expect("invite");
    assert!(invites::revoke(&auth, two.id, other.invite.id).await.is_err());
    assert!(invites::claim(&auth, &other.token).await.is_ok(), "and the invitation was not touched");
}
