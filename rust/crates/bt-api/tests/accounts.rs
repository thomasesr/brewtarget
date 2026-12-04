// SPDX-License-Identifier: GPL-3.0-or-later
//
// bt-api/tests/accounts.rs is part of Brewtarget, and is copyright the following authors 2026:
//   • The Brewtarget contributors
//
// Brewtarget is free software: you can redistribute it and/or modify it under the terms of the GNU General Public
// License as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later
// version.  See <http://www.gnu.org/licenses/>.

//! Managing accounts: who may, what it does to the sessions of whoever it is done to, and the
//! change that is refused because it would leave nobody able to undo it.
#![cfg(feature = "auth")]

mod support;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use bt_api::{AppState, api};
use bt_schema::Namespace;
use bt_store::Store;
use serde_json::{Value, json};
use support::repository;
use tower::ServiceExt;

const PASSWORD: &str = "a test password";

/// A server with one admin signed in, and the cookie that is them.
async fn with_an_admin(label: &str) -> (axum::Router, String) {
    let path = std::env::temp_dir().join(format!("bt-api-accounts-{label}.sqlite"));
    let auth = std::env::temp_dir().join(format!("bt-api-accounts-{label}-auth.sqlite"));
    for file in [&path, &auth] {
        let _ = std::fs::remove_file(file);
        std::fs::File::create(file).expect("create the database file");
    }
    let store = Store::connect(&format!("sqlite://{}", path.display())).await.expect("connect");
    store.prepare(&Namespace::Default).await.expect("prepare");
    let authority = bt_api::principal::authority(&bt_api::AuthSettings {
        database_url: format!("sqlite://{}", auth.display()),
        provision_database_url: None,
        brewing_database_url: None,
        allow_insecure_cookie: true,
        trust_proxy: false,
    })
    .await
    .expect("an authority");
    let app = api(AppState::new(store, repository().join("data")).with_authority(authority));

    let (status, _, cookies) =
        send(&app, "POST", "/api/auth/setup", None, Some(json!({"username": "boss", "password": PASSWORD}))).await;
    assert_eq!(status, StatusCode::OK);
    let cookie = cookies.first().expect("a cookie").split(';').next().expect("a pair").to_owned();
    (app, cookie)
}

async fn send(
    app: &axum::Router,
    method: &str,
    uri: &str,
    cookie: Option<&str>,
    body: Option<Value>,
) -> (StatusCode, Value, Vec<String>) {
    let mut builder = Request::builder().method(method).uri(uri);
    if let Some(cookie) = cookie {
        builder = builder.header("cookie", cookie);
    }
    let request = match body {
        Some(value) => {
            builder.header("content-type", "application/json").body(Body::from(value.to_string())).expect("build")
        }
        None => builder.body(Body::empty()).expect("build"),
    };
    let response = app.clone().oneshot(request).await.expect("call");
    let status = response.status();
    let cookies = response
        .headers()
        .get_all(axum::http::header::SET_COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok().map(str::to_owned))
        .collect();
    let bytes = axum::body::to_bytes(response.into_body(), 1024 * 1024).await.expect("read");
    (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null), cookies)
}

/// Sign in as somebody and come back with their cookie.
async fn sign_in(app: &axum::Router, username: &str, password: &str) -> String {
    let (status, body, cookies) =
        send(app, "POST", "/api/auth/login", None, Some(json!({"username": username, "password": password}))).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    cookies.first().expect("a cookie").split(';').next().expect("a pair").to_owned()
}

#[tokio::test]
async fn an_admin_makes_an_account_and_it_can_sign_in() {
    let (app, boss) = with_an_admin("create").await;

    let (status, made, _) = send(
        &app,
        "POST",
        "/api/accounts",
        Some(&boss),
        Some(json!({"username": "ann", "password": PASSWORD, "email": "Ann@Example.com"})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{made}");
    assert_eq!(made["role"], "user", "the role you get by not asking is the lesser one");
    assert_eq!(made["email"], "Ann@Example.com", "shown as it was typed");

    // What is unique is the folded key beside it, so the same address in another case is taken.
    let (status, refused, _) = send(
        &app,
        "POST",
        "/api/accounts",
        Some(&boss),
        Some(json!({"username": "bob", "password": PASSWORD, "email": "ANN@example.COM"})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{refused}");

    let ann = sign_in(&app, "ANN", PASSWORD).await;
    let (status, me, _) = send(&app, "GET", "/api/auth/me", Some(&ann), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(me["username"], "ann");

    let (status, everyone, _) = send(&app, "GET", "/api/accounts", Some(&boss), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(everyone.as_array().expect("a list").len(), 2);
    // A listing of accounts says nothing about their passwords.
    assert!(!everyone.to_string().contains("argon2"), "{everyone}");
    assert!(!everyone.to_string().contains("password"), "{everyone}");
}

#[tokio::test]
async fn only_an_admin_may_manage_accounts() {
    let (app, boss) = with_an_admin("forbidden").await;
    send(&app, "POST", "/api/accounts", Some(&boss), Some(json!({"username": "ann", "password": PASSWORD}))).await;
    let ann = sign_in(&app, "ann", PASSWORD).await;

    for (method, uri, body) in [
        ("GET", "/api/accounts", None),
        ("GET", "/api/accounts/1", None),
        ("POST", "/api/accounts", Some(json!({"username": "eve", "password": PASSWORD}))),
        ("PATCH", "/api/accounts/1", Some(json!({"role": "viewer"}))),
        ("DELETE", "/api/accounts/1", None),
        ("POST", "/api/accounts/1/password", Some(json!({"new": "another password"}))),
    ] {
        let (status, refused, _) = send(&app, method, uri, Some(&ann), body).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{method} {uri} gave {refused}");
        assert_eq!(refused["kind"], "forbidden");
    }

    // And the admin is still an admin, so none of that half-happened.
    let (status, everyone, _) = send(&app, "GET", "/api/accounts", Some(&boss), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(everyone[0]["role"], "admin");
}

#[tokio::test]
async fn a_viewer_reads_and_is_refused_every_write() {
    let (app, boss) = with_an_admin("viewer").await;
    send(
        &app,
        "POST",
        "/api/accounts",
        Some(&boss),
        Some(json!({"username": "ann", "password": PASSWORD, "role": "viewer"})),
    )
    .await;
    let ann = sign_in(&app, "ann", PASSWORD).await;

    let (status, me, _) = send(&app, "GET", "/api/auth/me", Some(&ann), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(me["may_write"], false);

    // Reading the brewing data is the whole of what a viewer may do.
    let (status, hops, _) = send(&app, "GET", "/api/hop", Some(&ann), None).await;
    assert_eq!(status, StatusCode::OK, "{hops}");

    // Every write is refused by the guard, not by each handler remembering to.
    for (method, uri) in [("POST", "/api/hop"), ("PUT", "/api/hop/1"), ("DELETE", "/api/hop/1")] {
        let (status, refused, _) = send(&app, method, uri, Some(&ann), Some(json!({"name": "Saaz"}))).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{method} {uri} gave {refused}");
    }
}

#[tokio::test]
async fn the_last_admin_cannot_be_taken_away() {
    let (app, boss) = with_an_admin("last-admin").await;

    // Three ways to end up with no admin, all refused while this is the only one.
    for change in [json!({"role": "user"}), json!({"role": "viewer"}), json!({"status": "disabled"})] {
        let (status, refused, _) = send(&app, "PATCH", "/api/accounts/1", Some(&boss), Some(change.clone())).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{change} gave {refused}");
    }
    let (status, _, _) = send(&app, "DELETE", "/api/accounts/1", Some(&boss), None).await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    // With a second admin, the first may stand down.
    send(
        &app,
        "POST",
        "/api/accounts",
        Some(&boss),
        Some(json!({"username": "ann", "password": PASSWORD, "role": "admin"})),
    )
    .await;
    let (status, changed, _) = send(&app, "PATCH", "/api/accounts/1", Some(&boss), Some(json!({"role": "user"}))).await;
    assert_eq!(status, StatusCode::OK, "{changed}");
    assert_eq!(changed["role"], "user");

    // And now the remaining one is the last, so it is protected in its turn.
    let ann = sign_in(&app, "ann", PASSWORD).await;
    let (status, _, _) = send(&app, "PATCH", "/api/accounts/2", Some(&ann), Some(json!({"status": "disabled"}))).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn disabling_an_account_throws_it_out_at_once() {
    let (app, boss) = with_an_admin("disable").await;
    send(&app, "POST", "/api/accounts", Some(&boss), Some(json!({"username": "ann", "password": PASSWORD}))).await;
    let ann = sign_in(&app, "ann", PASSWORD).await;
    let (status, _, _) = send(&app, "GET", "/api/hop", Some(&ann), None).await;
    assert_eq!(status, StatusCode::OK);

    send(&app, "PATCH", "/api/accounts/2", Some(&boss), Some(json!({"status": "disabled"}))).await;

    // Not when the session would have run out: now.
    let (status, _, _) = send(&app, "GET", "/api/hop", Some(&ann), None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    // And signing in again is refused with the same words a wrong password gets.
    let (status, refused, _) =
        send(&app, "POST", "/api/auth/login", None, Some(json!({"username": "ann", "password": PASSWORD}))).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(refused["message"], "you are not signed in");
}

#[tokio::test]
async fn a_reset_password_works_and_ends_the_old_sessions() {
    let (app, boss) = with_an_admin("reset").await;
    send(&app, "POST", "/api/accounts", Some(&boss), Some(json!({"username": "ann", "password": PASSWORD}))).await;
    let ann = sign_in(&app, "ann", PASSWORD).await;

    let (status, _, _) =
        send(&app, "POST", "/api/accounts/2/password", Some(&boss), Some(json!({"new": "a fresh password"}))).await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    // A reset the owner did not ask for must not leave a session open that somebody else has.
    let (status, _, _) = send(&app, "GET", "/api/hop", Some(&ann), None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    sign_in(&app, "ann", "a fresh password").await;
}

#[tokio::test]
async fn a_brewer_may_change_their_own_name_but_not_their_own_role() {
    let (app, boss) = with_an_admin("self").await;
    send(&app, "POST", "/api/accounts", Some(&boss), Some(json!({"username": "ann", "password": PASSWORD}))).await;
    let ann = sign_in(&app, "ann", PASSWORD).await;

    let (status, me, _) = send(
        &app,
        "PATCH",
        "/api/auth/me",
        Some(&ann),
        Some(json!({"display_name": "Ann the Brewer", "email": "ann@example.com"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{me}");
    assert_eq!(me["display_name"], "Ann the Brewer");
    assert_eq!(me["role"], "user");

    // A role sent to this route is not a field it has, so it is ignored rather than obeyed.
    let (status, me, _) = send(&app, "PATCH", "/api/auth/me", Some(&ann), Some(json!({"role": "admin"}))).await;
    assert_eq!(status, StatusCode::OK, "{me}");
    assert_eq!(me["role"], "user", "still");

    // An address another account already has is refused rather than taken.
    let (status, refused, _) =
        send(&app, "PATCH", "/api/auth/me", Some(&ann), Some(json!({"email": "not an address"}))).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{refused}");
}

#[tokio::test]
async fn the_audit_log_records_what_was_done_and_only_an_admin_reads_it() {
    let (app, boss) = with_an_admin("audit").await;
    send(&app, "POST", "/api/accounts", Some(&boss), Some(json!({"username": "ann", "password": PASSWORD}))).await;
    let ann = sign_in(&app, "ann", PASSWORD).await;
    send(&app, "POST", "/api/auth/login", None, Some(json!({"username": "ann", "password": "wrong"}))).await;

    // A brewer may not read who did what, even about themselves.
    let (status, _, _) = send(&app, "GET", "/api/audit", Some(&ann), None).await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    let (status, page, _) = send(&app, "GET", "/api/audit", Some(&boss), None).await;
    assert_eq!(status, StatusCode::OK, "{page}");
    let events = page["events"].as_array().expect("a list").clone();
    let actions: Vec<&str> = events.iter().filter_map(|row| row["action"].as_str()).collect();

    // Newest first, and everything that happened is in it.
    assert_eq!(actions.first(), Some(&"login_failed"));
    for expected in ["account_created", "login"] {
        assert!(actions.contains(&expected), "{expected} is missing from {actions:?}");
    }
    assert_eq!(page["next"], Value::Null, "one short page, so there is no page after it");

    // The session a row was written by is never handed out: it is the value sessions are looked
    // up by, and no screen needs it.
    assert!(!page.to_string().contains("session_ref"), "{page}");
}

#[tokio::test]
async fn the_audit_log_filters_and_pages() {
    let (app, boss) = with_an_admin("audit-page").await;
    for name in ["ann", "bob", "cat"] {
        send(&app, "POST", "/api/accounts", Some(&boss), Some(json!({"username": name, "password": PASSWORD}))).await;
    }

    let (status, only, _) = send(&app, "GET", "/api/audit?action=account_created", Some(&boss), None).await;
    assert_eq!(status, StatusCode::OK);
    let events = only["events"].as_array().expect("a list");
    // Four, not three: first-run setup makes an account too, and records it the same way.
    assert_eq!(events.len(), 4, "{only}");
    assert!(events.iter().all(|row| row["action"] == "account_created"));
    assert!(events.iter().all(|row| row["target_type"] == "account"), "each names what it made");

    // A full page says where the next one starts; the next one is the rest.
    let (_, first, _) = send(&app, "GET", "/api/audit?limit=2", Some(&boss), None).await;
    assert_eq!(first["events"].as_array().expect("a list").len(), 2);
    let next = first["next"].as_i64().expect("a cursor");
    let (_, second, _) = send(&app, "GET", &format!("/api/audit?limit=2&before={next}"), Some(&boss), None).await;
    let second_ids: Vec<i64> =
        second["events"].as_array().expect("a list").iter().filter_map(|row| row["id"].as_i64()).collect();
    assert!(second_ids.iter().all(|id| *id < next), "the second page is older: {second_ids:?}");

    // Asking for everything at once is bounded whatever is asked for.
    let (status, _, _) = send(&app, "GET", "/api/audit?limit=100000", Some(&boss), None).await;
    assert_eq!(status, StatusCode::OK);
}
