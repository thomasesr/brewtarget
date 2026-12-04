// SPDX-License-Identifier: GPL-3.0-or-later
//
// bt-api/tests/session.rs is part of Brewtarget, and is copyright the following authors 2026:
//   • The Brewtarget contributors
//
// Brewtarget is free software: you can redistribute it and/or modify it under the terms of the GNU General Public
// License as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later
// version.  See <http://www.gnu.org/licenses/>.

//! The door: who gets through it, who does not, and what it says to the ones who do not.
//!
//! Only built with the `auth` feature, because without it there is no door -- the standalone
//! build's own behaviour is covered in `api.rs`.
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

/// A server with accounts, and nobody signed in.
async fn locked(label: &str) -> axum::Router {
    let path = std::env::temp_dir().join(format!("bt-api-session-{label}.sqlite"));
    let auth = std::env::temp_dir().join(format!("bt-api-session-{label}-auth.sqlite"));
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
    api(AppState::new(store, repository().join("data")).with_authority(authority))
}

/// A request with headers, since what a browser sends is half of what is being tested.
async fn send(
    app: &axum::Router,
    method: &str,
    uri: &str,
    headers: &[(&str, &str)],
    body: Option<Value>,
) -> (StatusCode, Value, Vec<String>) {
    let mut builder = Request::builder().method(method).uri(uri);
    for (name, value) in headers {
        builder = builder.header(*name, *value);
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

const CREDENTIALS: &str = "a test password";

#[tokio::test]
async fn a_server_with_no_accounts_serves_only_the_page_that_makes_one() {
    let app = locked("setup").await;

    let (status, reported, _) = send(&app, "GET", "/api/auth/setup", &[], None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(reported["needed"], true);

    // Until there is an account, the data is not reachable at all -- not even to be refused for
    // the ordinary reason.
    let (status, _, _) = send(&app, "GET", "/api/hop", &[], None).await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);

    let (status, me, cookies) =
        send(&app, "POST", "/api/auth/setup", &[], Some(json!({"username": "tom", "password": CREDENTIALS}))).await;
    assert_eq!(status, StatusCode::OK, "{me}");
    assert_eq!(me["role"], "admin", "the first account is an admin");
    assert_eq!(cookies.len(), 1, "and is signed in straight away");

    // There is no such thing as a second first account.
    let (status, _, _) =
        send(&app, "POST", "/api/auth/setup", &[], Some(json!({"username": "eve", "password": CREDENTIALS}))).await;
    assert_eq!(status, StatusCode::GONE);
}

#[tokio::test]
async fn the_cookie_cannot_be_read_by_a_script_or_sent_to_another_site() {
    let app = locked("cookie").await;
    let (_, _, cookies) =
        send(&app, "POST", "/api/auth/setup", &[], Some(json!({"username": "tom", "password": CREDENTIALS}))).await;
    let cookie = cookies.first().expect("a cookie").clone();

    assert!(cookie.starts_with("bt_session="), "{cookie}");
    assert!(cookie.contains("HttpOnly"), "a script must not be able to read it: {cookie}");
    assert!(cookie.contains("SameSite=Lax"), "another site must not be able to post with it: {cookie}");
    // This server was built with `allow_insecure_cookie`, which is the only way `Secure` is left
    // off and is why that setting has a warning attached to it.
    assert!(!cookie.contains("Secure"), "{cookie}");
}

#[tokio::test]
async fn without_a_session_the_data_is_not_there() {
    let app = locked("anonymous").await;
    send(&app, "POST", "/api/auth/setup", &[], Some(json!({"username": "tom", "password": CREDENTIALS}))).await;

    for (method, uri) in
        [("GET", "/api/hop"), ("POST", "/api/hop"), ("GET", "/api/recipe"), ("GET", "/api/preferences")]
    {
        let (status, body, _) = send(&app, method, uri, &[], Some(json!({"name": "Saaz"}))).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{method} {uri} gave {body}");
        assert_eq!(body["kind"], "unauthenticated");
    }

    // The two that have to work without one still do.
    let (status, _, _) = send(&app, "GET", "/healthz", &[], None).await;
    assert_eq!(status, StatusCode::OK);
    let (status, _, _) = send(&app, "GET", "/api/auth/status", &[], None).await;
    assert_eq!(status, StatusCode::OK);
}

#[tokio::test]
async fn an_invented_cookie_is_nobody() {
    let app = locked("invented").await;
    send(&app, "POST", "/api/auth/setup", &[], Some(json!({"username": "tom", "password": CREDENTIALS}))).await;
    let (status, _, _) =
        send(&app, "GET", "/api/hop", &[("cookie", &format!("bt_session={}", "a".repeat(64)))], None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn signing_in_and_out() {
    let app = locked("round-trip").await;
    send(&app, "POST", "/api/auth/setup", &[], Some(json!({"username": "tom", "password": CREDENTIALS}))).await;

    let (status, _, cookies) =
        send(&app, "POST", "/api/auth/login", &[], Some(json!({"username": "TOM", "password": CREDENTIALS}))).await;
    assert_eq!(status, StatusCode::OK, "the name folds, so any case signs in");
    let session = cookies.first().expect("a cookie").split(';').next().expect("a pair").to_owned();

    let (status, me, _) = send(&app, "GET", "/api/auth/me", &[("cookie", &session)], None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(me["username"], "tom");
    assert_eq!(me["may_write"], true);

    let (status, hops, _) = send(&app, "GET", "/api/hop", &[("cookie", &session)], None).await;
    assert_eq!(status, StatusCode::OK, "{hops}");

    let (status, _, cleared) = send(&app, "POST", "/api/auth/logout", &[("cookie", &session)], None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert!(cleared.first().expect("a cookie").contains("Max-Age=0"), "the cookie is taken back");

    // And the session is gone at once, not when it would have expired.
    let (status, _, _) = send(&app, "GET", "/api/hop", &[("cookie", &session)], None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn a_wrong_password_says_only_that_it_is_wrong() {
    let app = locked("wrong").await;
    send(&app, "POST", "/api/auth/setup", &[], Some(json!({"username": "tom", "password": CREDENTIALS}))).await;

    for (username, password) in [("tom", "not the password"), ("nobody", CREDENTIALS)] {
        let (status, body, cookies) =
            send(&app, "POST", "/api/auth/login", &[], Some(json!({"username": username, "password": password}))).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{username}: {body}");
        assert_eq!(body["kind"], "unauthenticated");
        // The same words whether or not the account exists, and no cookie either way.
        assert_eq!(body["message"], "you are not signed in");
        assert!(cookies.is_empty());
    }
}

#[tokio::test]
async fn a_post_from_another_site_is_refused_before_anything_is_looked_up() {
    let app = locked("csrf").await;
    let (_, _, cookies) =
        send(&app, "POST", "/api/auth/setup", &[], Some(json!({"username": "tom", "password": CREDENTIALS}))).await;
    let session = cookies.first().expect("a cookie").split(';').next().expect("a pair").to_owned();

    // A browser says where it came from.  Another site saying so is the whole attack.
    let elsewhere = [("cookie", session.as_str()), ("sec-fetch-site", "cross-site")];
    let (status, body, _) = send(&app, "POST", "/api/hop", &elsewhere, Some(json!({"name": "Saaz"}))).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    assert_eq!(body["kind"], "forbidden");

    // Logging in is worth the same protection: a forged login signs the victim into somebody
    // else's account, and everything they do afterwards is recorded against it.
    let (status, _, _) = send(
        &app,
        "POST",
        "/api/auth/login",
        &[("sec-fetch-site", "cross-site")],
        Some(json!({"username": "tom", "password": CREDENTIALS})),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    // Reading is not forged in any way that matters, and the same request from this site works.
    let (status, _, _) =
        send(&app, "GET", "/api/hop", &[("cookie", session.as_str()), ("sec-fetch-site", "cross-site")], None).await;
    assert_eq!(status, StatusCode::OK);
    let here = [("cookie", session.as_str()), ("sec-fetch-site", "same-origin")];
    let (status, _, _) = send(&app, "POST", "/api/hop", &here, Some(json!({"name": "Saaz"}))).await;
    assert_eq!(status, StatusCode::OK);
}

#[tokio::test]
async fn changing_a_password_ends_every_other_session() {
    let app = locked("password").await;
    let (_, _, first) =
        send(&app, "POST", "/api/auth/setup", &[], Some(json!({"username": "tom", "password": CREDENTIALS}))).await;
    let one = first.first().expect("a cookie").split(';').next().expect("a pair").to_owned();

    let (_, _, second) =
        send(&app, "POST", "/api/auth/login", &[], Some(json!({"username": "tom", "password": CREDENTIALS}))).await;
    let two = second.first().expect("a cookie").split(';').next().expect("a pair").to_owned();

    // The wrong current password changes nothing, even from a good session.
    let (status, _, _) = send(
        &app,
        "POST",
        "/api/auth/password",
        &[("cookie", two.as_str())],
        Some(json!({"current": "not it", "new": "a better password"})),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    let (status, _, _) = send(
        &app,
        "POST",
        "/api/auth/password",
        &[("cookie", two.as_str())],
        Some(json!({"current": CREDENTIALS, "new": "a better password"})),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    // The session that asked carries on; the one left open somewhere else does not.
    let (status, _, _) = send(&app, "GET", "/api/hop", &[("cookie", two.as_str())], None).await;
    assert_eq!(status, StatusCode::OK);
    let (status, _, _) = send(&app, "GET", "/api/hop", &[("cookie", one.as_str())], None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "a session issued under the old password");

    // And the old password no longer signs anyone in.
    let (status, _, _) =
        send(&app, "POST", "/api/auth/login", &[], Some(json!({"username": "tom", "password": CREDENTIALS}))).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn nothing_secret_reaches_the_log() {
    use std::sync::{Arc, Mutex};

    /// A writer that keeps what was written so a test can read it back.
    #[derive(Clone, Default)]
    struct Captured(Arc<Mutex<Vec<u8>>>);

    impl std::io::Write for Captured {
        fn write(&mut self, buffer: &[u8]) -> std::io::Result<usize> {
            self.0.lock().expect("the log").extend_from_slice(buffer);
            Ok(buffer.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    let captured = Captured::default();
    let writer = captured.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_writer(move || writer.clone())
        .with_env_filter("trace")
        .with_ansi(false)
        .finish();

    // Wrapped the way `bt-server` wraps it, because the question is not whether this crate logs
    // a credential -- it does not log at all -- but whether the layer the server puts in front of
    // it does.  `DefaultMakeSpan` records the method, the path and the version, and deliberately
    // not the headers; this is what holds that still.
    let app = locked("logging").await.layer(tower_http::trace::TraceLayer::new_for_http());
    let (session, password) = {
        let _guard = tracing::subscriber::set_default(subscriber);
        let (_, _, cookies) =
            send(&app, "POST", "/api/auth/setup", &[], Some(json!({"username": "tom", "password": CREDENTIALS}))).await;
        let session = cookies.first().expect("a cookie").split(';').next().expect("a pair").to_owned();

        // Everything that handles a credential: a good login, a bad one, and an authenticated
        // request carrying the cookie.
        send(&app, "POST", "/api/auth/login", &[], Some(json!({"username": "tom", "password": CREDENTIALS}))).await;
        send(&app, "POST", "/api/auth/login", &[], Some(json!({"username": "tom", "password": "wrong"}))).await;
        send(&app, "GET", "/api/hop", &[("cookie", session.as_str())], None).await;
        (session.clone(), CREDENTIALS.to_owned())
    };

    let logged = String::from_utf8_lossy(&captured.0.lock().expect("the log").clone()).to_string();
    let token = session.trim_start_matches("bt_session=").to_owned();

    // Without this the rest would pass on an empty string, which is the way a test like this
    // quietly stops testing anything.
    assert!(logged.contains("/api/auth/login"), "nothing was captured at all:\n{logged}");

    assert!(!logged.contains(&password), "the password was logged:\n{logged}");
    assert!(!logged.contains("bt_session"), "the cookie was logged:\n{logged}");
    assert!(!logged.contains(&token), "the session token was logged:\n{logged}");
    assert!(!logged.contains("argon2"), "a password hash was logged:\n{logged}");
    assert!(!logged.to_lowercase().contains("cookie"), "a cookie header was logged:\n{logged}");
}
