// SPDX-License-Identifier: GPL-3.0-or-later
//
// bt-auth/tests/login.rs is part of Brewtarget, and is copyright the following authors 2026:
//   • The Brewtarget contributors
//
// Brewtarget is free software: you can redistribute it and/or modify it under the terms of the GNU General Public
// License as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later
// version.  See <http://www.gnu.org/licenses/>.

//! Logging in: that it works, that every way it fails looks the same, and that what it writes
//! down is written down.

use bt_auth::audit::Origin;
use bt_auth::{AuthError, AuthStore, NewAccount, Role, Secret, accounts, sessions};
use bt_store::{Store, dispatch};

const PASSWORD: &str = "correct horse battery staple";

async fn with_an_account(label: &str) -> AuthStore {
    let path = std::env::temp_dir().join(format!("bt-auth-login-{label}.sqlite"));
    let _ = std::fs::remove_file(&path);
    std::fs::File::create(&path).expect("create database file");
    let store = Store::connect(&format!("sqlite://{}", path.display())).await.expect("connect");
    let auth = AuthStore::from_store(store);
    auth.prepare().await.expect("prepare");
    accounts::create(
        &auth,
        NewAccount {
            username: "Tom".to_owned(),
            email: None,
            display_name: None,
            password: Secret::new(PASSWORD),
            role: Role::User,
        },
    )
    .await
    .expect("create");
    auth
}

fn from_somewhere() -> Origin {
    Origin { ip: Some("203.0.113.9".to_owned()), user_agent: Some("a test".to_owned()), session_ref: None }
}

async fn audit_actions(auth: &AuthStore) -> Vec<String> {
    let store = auth.store();
    let rows: Vec<(String,)> =
        dispatch!(store, |pool| { sqlx::query_as("SELECT action FROM audit_event ORDER BY id").fetch_all(pool).await })
            .expect("read the audit log");
    rows.into_iter().map(|(action,)| action).collect()
}

#[tokio::test]
async fn the_right_password_opens_a_session() {
    let auth = with_an_account("ok").await;
    let (session, token) =
        sessions::login(&auth, "tom", &Secret::new(PASSWORD), &from_somewhere()).await.expect("login");
    assert_eq!(session.account.username, "Tom");

    // The token is what the cookie carries; what is stored is its hash, and the two differ.
    assert_eq!(token.expose().len(), 64);
    assert_ne!(token.expose(), token.fingerprint());
    assert!(!format!("{token:?}").contains(token.expose()), "a token is never printed");

    let seen = sessions::authenticate(&auth, token.expose()).await.expect("authenticate").expect("a session");
    assert_eq!(seen.account.id, session.account.id);
    assert_eq!(audit_actions(&auth).await, vec!["login"]);
}

#[tokio::test]
async fn every_way_of_failing_looks_the_same() {
    let auth = with_an_account("same").await;
    let origin = from_somewhere();
    for (username, password) in [("tom", "the wrong password entirely"), ("nobody at all", PASSWORD), ("", PASSWORD)] {
        let refused = sessions::login(&auth, username, &Secret::new(password), &origin).await;
        match refused {
            Err(AuthError::Credentials) => {}
            other => panic!("{username:?} gave {other:?}"),
        }
    }
    // A disabled account is refused the same way, and is not told that it is disabled.
    let store = auth.store();
    dispatch!(store, |pool| {
        sqlx::query("UPDATE account SET status = 'disabled' WHERE id = 1").execute(pool).await.map(|_| ())
    })
    .expect("disable");
    let refused = sessions::login(&auth, "tom", &Secret::new(PASSWORD), &origin).await;
    assert!(matches!(refused, Err(AuthError::Credentials)), "{refused:?}");
}

#[tokio::test]
async fn a_failed_login_is_written_down_without_the_password() {
    let auth = with_an_account("audit").await;
    let _ = sessions::login(&auth, "tom", &Secret::new("the wrong password"), &from_somewhere()).await;
    assert_eq!(audit_actions(&auth).await, vec!["login_failed"]);

    let store = auth.store();
    let (label, detail): (Option<String>, Option<String>) = dispatch!(store, |pool| {
        sqlx::query_as("SELECT actor_label, detail FROM audit_event").fetch_one(pool).await
    })
    .expect("the row");
    assert_eq!(label.as_deref(), Some("tom"), "the name tried is legible");
    assert_eq!(detail, None, "and nothing else is");
}

#[tokio::test]
async fn repeated_failures_close_the_door() {
    let auth = with_an_account("lockout").await;
    let origin = from_somewhere();
    for _ in 0..bt_auth::rate_limit::PER_ACCOUNT {
        let _ = sessions::login(&auth, "tom", &Secret::new("the wrong password"), &origin).await;
    }
    // Now even the right password is refused -- and refused as credentials, never as a lockout.
    let refused = sessions::login(&auth, "tom", &Secret::new(PASSWORD), &origin).await;
    assert!(matches!(refused, Err(AuthError::Credentials)), "{refused:?}");
    assert_eq!(audit_actions(&auth).await.last().map(String::as_str), Some("lockout"));
}

#[tokio::test]
async fn a_successful_login_forgets_the_failures() {
    let auth = with_an_account("forget").await;
    let origin = from_somewhere();
    for _ in 0..(bt_auth::rate_limit::PER_ACCOUNT - 1) {
        let _ = sessions::login(&auth, "tom", &Secret::new("the wrong password"), &origin).await;
    }
    sessions::login(&auth, "tom", &Secret::new(PASSWORD), &origin).await.expect("the right password");
    // The count is cleared, so the next mistake does not land on a nearly-full tally.
    for _ in 0..(bt_auth::rate_limit::PER_ACCOUNT - 1) {
        let _ = sessions::login(&auth, "tom", &Secret::new("the wrong password"), &origin).await;
    }
    sessions::login(&auth, "tom", &Secret::new(PASSWORD), &origin).await.expect("still open");
}

#[tokio::test]
async fn logging_out_ends_the_session_at_once() {
    let auth = with_an_account("logout").await;
    let origin = from_somewhere();
    let (_, token) = sessions::login(&auth, "tom", &Secret::new(PASSWORD), &origin).await.expect("login");
    sessions::logout(&auth, token.expose(), &origin).await.expect("logout");
    assert!(sessions::authenticate(&auth, token.expose()).await.expect("authenticate").is_none());
    assert_eq!(audit_actions(&auth).await, vec!["login", "logout"]);
}

#[tokio::test]
async fn an_invented_token_is_nobody() {
    let auth = with_an_account("invented").await;
    assert!(sessions::authenticate(&auth, &"a".repeat(64)).await.expect("authenticate").is_none());
    assert!(sessions::authenticate(&auth, "").await.expect("authenticate").is_none());
}

#[tokio::test]
async fn revoking_every_session_leaves_the_one_asking() {
    let auth = with_an_account("revoke").await;
    let origin = from_somewhere();
    let (_, first) = sessions::login(&auth, "tom", &Secret::new(PASSWORD), &origin).await.expect("one");
    let (_, second) = sessions::login(&auth, "tom", &Secret::new(PASSWORD), &origin).await.expect("two");

    sessions::revoke_all(&auth, 1, Some(&second.fingerprint())).await.expect("revoke the others");
    assert!(sessions::authenticate(&auth, first.expose()).await.expect("first").is_none());
    assert!(sessions::authenticate(&auth, second.expose()).await.expect("second").is_some());

    sessions::revoke_all(&auth, 1, None).await.expect("revoke all");
    assert!(sessions::authenticate(&auth, second.expose()).await.expect("second again").is_none());
}
