// SPDX-License-Identifier: GPL-3.0-or-later
//
// bt-auth/tests/schema.rs is part of Brewtarget, and is copyright the following authors 2026:
//   • The Brewtarget contributors
//
// Brewtarget is free software: you can redistribute it and/or modify it under the terms of the GNU General Public
// License as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later
// version.  See <http://www.gnu.org/licenses/>.

//! The auth store's tables: that they are created, that they are created only once, and that the
//! rules written into them are the database's rules rather than the application's intentions.

use bt_auth::AuthStore;
use bt_store::{Store, dispatch};

async fn fresh(label: &str) -> AuthStore {
    let path = std::env::temp_dir().join(format!("bt-auth-{label}.sqlite"));
    let _ = std::fs::remove_file(&path);
    std::fs::File::create(&path).expect("create database file");
    let store = Store::connect(&format!("sqlite://{}", path.display())).await.expect("connect");
    let auth = AuthStore::from_store(store);
    assert_eq!(auth.prepare().await.expect("prepare"), 1);
    auth
}

/// Run a statement, and say whether the database accepted it.
async fn try_execute(auth: &AuthStore, sql: &str) -> Result<(), sqlx::Error> {
    let store = auth.store();
    dispatch!(store, |pool| { sqlx::query(sql).execute(pool).await.map(|_| ()) })
}

fn insert_account(username: &str, email: &str) -> String {
    let email = if email.is_empty() { "NULL, NULL".to_owned() } else { format!("'{email}', '{email}'") };
    format!(
        "INSERT INTO account
            (username, username_key, email, email_key, display_name, password_hash,
             role, status, created_at, updated_at, password_changed_at)
         VALUES ('{username}', '{}', {email}, '{username}', 'x', 'user', 'active', 0, 0, 0)",
        username.to_lowercase()
    )
}

#[tokio::test]
async fn creates_its_tables_once() {
    let auth = fresh("once").await;
    // Running it again must be a no-op rather than a second attempt at `CREATE TABLE`.
    assert_eq!(auth.prepare().await.expect("prepare again"), 1);
    for table in ["account", "account_avatar", "session", "login_attempt", "audit_event"] {
        try_execute(&auth, &format!("SELECT * FROM {table}")).await.unwrap_or_else(|e| panic!("{table}: {e}"));
    }
}

#[tokio::test]
async fn a_username_is_unique_however_it_was_typed() {
    let auth = fresh("unique").await;
    try_execute(&auth, &insert_account("Tom", "")).await.expect("first account");
    // The same name in another case folds to the same key, and the key is what is unique.
    try_execute(&auth, &insert_account("tom", "")).await.expect_err("second account");
}

#[tokio::test]
async fn an_account_need_not_have_an_email() {
    let auth = fresh("email").await;
    try_execute(&auth, &insert_account("ann", "")).await.expect("first");
    // Two accounts with no address do not collide: NULL is not equal to NULL.
    try_execute(&auth, &insert_account("bob", "")).await.expect("second");
    try_execute(&auth, &insert_account("cat", "cat@example.com")).await.expect("third");
    try_execute(&auth, &insert_account("dan", "cat@example.com")).await.expect_err("same address");
}

#[tokio::test]
async fn only_the_three_roles_are_allowed() {
    let auth = fresh("roles").await;
    let bad = insert_account("eve", "").replace("'user', 'active'", "'root', 'active'");
    try_execute(&auth, &bad).await.expect_err("an invented role");
}

#[tokio::test]
async fn deleting_an_account_keeps_what_it_did() {
    let auth = fresh("audit").await;
    try_execute(&auth, &insert_account("fay", "")).await.expect("account");
    try_execute(
        &auth,
        "INSERT INTO audit_event (at, actor_id, actor_label, action, outcome)
         VALUES (1, 1, 'fay', 'login', 'ok')",
    )
    .await
    .expect("audit row");
    try_execute(
        &auth,
        "INSERT INTO session (token_sha256, account_id, created_at, last_seen_at, expires_at)
         VALUES ('abc', 1, 0, 0, 1)",
    )
    .await
    .expect("session");

    try_execute(&auth, "DELETE FROM account WHERE id = 1").await.expect("delete the account");

    let store = auth.store();
    let (sessions,): (i64,) =
        dispatch!(store, |pool| { sqlx::query_as("SELECT COUNT(*) FROM session").fetch_one(pool).await })
            .expect("count sessions");
    assert_eq!(sessions, 0, "sessions go with the account");

    let (label, actor): (String, Option<i64>) = dispatch!(store, |pool| {
        sqlx::query_as("SELECT actor_label, actor_id FROM audit_event").fetch_one(pool).await
    })
    .expect("the audit row survives");
    assert_eq!(label, "fay", "and is still readable");
    assert_eq!(actor, None, "with the account it named forgotten");
}

#[tokio::test]
async fn an_account_is_made_and_found_again() {
    let auth = fresh("create").await;
    assert_eq!(bt_auth::accounts::count(&auth).await.expect("count"), 0);

    let made = bt_auth::accounts::create(
        &auth,
        bt_auth::NewAccount {
            username: "  Tom  ".to_owned(),
            email: Some("Tom@Example.COM".to_owned()),
            display_name: None,
            password: bt_auth::Secret::new("correct horse battery staple"),
            role: bt_auth::Role::Admin,
        },
    )
    .await
    .expect("create");

    assert_eq!(made.username, "Tom", "shown as it was typed, trimmed");
    assert_eq!(made.role, bt_auth::Role::Admin);
    assert_eq!(made.status, bt_auth::Status::Active);
    assert_eq!(made.display_name, "Tom", "no name given, so the username stands in");

    // Found by the folded key, whatever case the brewer types next time.
    let key = bt_auth::identity::username_key("TOM").unwrap();
    let found = bt_auth::accounts::by_username_key(&auth, &key).await.expect("lookup").expect("found");
    assert_eq!(found.id, made.id);
    assert_eq!(bt_auth::accounts::by_id(&auth, made.id).await.expect("by id").expect("found").id, made.id);
    assert_eq!(bt_auth::accounts::count(&auth).await.expect("count"), 1);
}

#[tokio::test]
async fn a_taken_name_is_refused_rather_than_duplicated() {
    let auth = fresh("taken").await;
    let new = || bt_auth::NewAccount {
        username: "tom".to_owned(),
        email: None,
        display_name: None,
        password: bt_auth::Secret::new("correct horse battery staple"),
        role: bt_auth::Role::User,
    };
    bt_auth::accounts::create(&auth, new()).await.expect("first");
    let again = bt_auth::accounts::create(&auth, new()).await;
    assert!(matches!(again, Err(bt_auth::AuthError::Taken(_))), "{again:?}");
}

#[tokio::test]
async fn a_short_password_never_reaches_the_table() {
    let auth = fresh("weak").await;
    let refused = bt_auth::accounts::create(
        &auth,
        bt_auth::NewAccount {
            username: "tom".to_owned(),
            email: None,
            display_name: None,
            password: bt_auth::Secret::new("short"),
            role: bt_auth::Role::User,
        },
    )
    .await;
    assert!(matches!(refused, Err(bt_auth::AuthError::Invalid(_))), "{refused:?}");
    assert_eq!(bt_auth::accounts::count(&auth).await.expect("count"), 0, "and left nothing behind");
}
