// SPDX-License-Identifier: GPL-3.0-or-later
//
// bt-api/tests/tenancy.rs is part of Brewtarget, and is copyright the following authors 2026:
//   • The Brewtarget contributors
//
// Brewtarget is free software: you can redistribute it and/or modify it under the terms of the GNU General Public
// License as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later
// version.  See <http://www.gnu.org/licenses/>.

//! One library per brewery, end to end.
//!
//! These run on SQLite, which is the default and needs no server.  The same routes and the same
//! registry run on PostgreSQL and MariaDB; what differs is the DSN the namespace is pinned in,
//! which `bt-tenant`'s unit tests cover.

#![cfg(feature = "auth")]

mod support;

use std::sync::Arc;

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use bt_api::{AppState, api};
use bt_schema::Namespace;
use bt_store::Store;
use serde_json::{Value, json};
use support::repository;
use tower::ServiceExt;

struct Home {
    root: std::path::PathBuf,
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

struct Tenanted {
    app: axum::Router,
    _home: Home,
}

impl Tenanted {
    async fn new(label: &str) -> Self {
        Self::build(label, false).await
    }

    /// A server that came from the single-user days: its one database already has data.
    async fn with_legacy_database(label: &str) -> Self {
        Self::build(label, true).await
    }

    async fn build(label: &str, legacy: bool) -> Self {
        support::show_logs();
        let root = std::env::temp_dir().join(format!("bt-tenancy-{}-{label}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).expect("make the test directory");

        let brewing = root.join("brewtarget.sqlite");
        std::fs::File::create(&brewing).expect("make the database file");
        let store = Store::connect(&format!("sqlite://{}", brewing.display())).await.expect("connect");
        store.prepare(&Namespace::Default).await.expect("prepare");
        if legacy {
            let mut columns = serde_json::Map::new();
            columns.insert("name".to_owned(), json!("Legacy Fuggle"));
            bt_store::rows::insert(&store, "hop", &columns).await.expect("seed the old single-user database");
        }

        let authority = bt_api::principal::authority(&bt_api::AuthSettings {
            database_url: format!("sqlite://{}", root.join("auth.sqlite").display()),
            provision_database_url: None,
            brewing_database_url: None,
            allow_insecure_cookie: true,
            trust_proxy: false,
        })
        .await
        .expect("an authority");

        let state =
            AppState::with_state_directory(store.clone(), repository().join("data"), &root).with_authority(authority);
        let tenancy = bt_tenant::Tenancy::new(
            state.authority().expect("an authority").store().clone(),
            store.url(),
            None,
            bt_tenant::namespace::users_directory(&root),
            repository().join("data"),
        )
        .expect("tenancy")
        .with_seed(false);
        state.install_tenancy(Arc::new(tenancy));
        Tenanted { app: api(state), _home: Home { root } }
    }
}

async fn request(
    app: &axum::Router,
    cookie: Option<&str>,
    method: &str,
    uri: &str,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let builder = Request::builder().method(method).uri(uri);
    let builder = match cookie {
        Some(cookie) => builder.header(header::COOKIE, cookie),
        None => builder,
    };
    let request = match body {
        Some(body) => {
            builder.header(header::CONTENT_TYPE, "application/json").body(Body::from(body.to_string())).expect("build")
        }
        None => builder.body(Body::empty()).expect("build"),
    };
    let response = app.clone().oneshot(request).await.expect("call");
    let status = response.status();
    let bytes = axum::body::to_bytes(response.into_body(), 64 * 1024 * 1024).await.expect("read");
    (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
}

async fn cookie_from(app: &axum::Router, body: Value) -> String {
    let built = Request::builder()
        .method("POST")
        .uri("/api/auth/setup")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(body.to_string()))
        .expect("build");
    let response = app.clone().oneshot(built).await.expect("call");
    assert_eq!(response.status(), StatusCode::OK);
    response
        .headers()
        .get(header::SET_COOKIE)
        .expect("a session cookie")
        .to_str()
        .expect("an ASCII cookie")
        .split(';')
        .next()
        .expect("a name and value")
        .to_owned()
}

async fn login(app: &axum::Router, username: &str, password: &str) -> String {
    let built = Request::builder()
        .method("POST")
        .uri("/api/auth/login")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(json!({"username": username, "password": password}).to_string()))
        .expect("build");
    let response = app.clone().oneshot(built).await.expect("call");
    assert_eq!(response.status(), StatusCode::OK, "could not sign in as {username}");
    response
        .headers()
        .get(header::SET_COOKIE)
        .expect("a session cookie")
        .to_str()
        .expect("an ASCII cookie")
        .split(';')
        .next()
        .expect("a name and value")
        .to_owned()
}

#[tokio::test]
async fn the_first_account_gets_a_ready_brewery() {
    let t = Tenanted::new("ready").await;
    let cookie = cookie_from(&t.app, json!({"username": "brewer", "password": "a test password"})).await;

    let (status, library) = request(&t.app, Some(&cookie), "GET", "/api/library/status", None).await;
    assert_eq!(status, StatusCode::OK, "{library}");
    assert_eq!(library["status"], "ready");
    assert_eq!(library["brewery"], "brewer");
    assert_eq!(library["superuser"], true);
    assert!(library["namespace"].as_str().unwrap().starts_with("bt_b_brewer_"));
}

#[tokio::test]
async fn two_breweries_never_see_each_others_hops() {
    let t = Tenanted::new("isolation").await;
    let alpha = cookie_from(&t.app, json!({"username": "alpha", "password": "a test password"})).await;

    let (status, made) = request(
        &t.app,
        Some(&alpha),
        "POST",
        "/api/breweries",
        Some(json!({
            "name": "The Club",
            "admin_username": "clubadmin",
            "admin_password": "a club password",
            "with_default_content": false,
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{made}");

    let (status, _) = request(&t.app, Some(&alpha), "POST", "/api/hop", Some(json!({"name": "Fuggle"}))).await;
    assert_eq!(status, StatusCode::OK);

    let club = login(&t.app, "clubadmin", "a club password").await;
    let (status, hops) = request(&t.app, Some(&club), "GET", "/api/hop", None).await;
    assert_eq!(status, StatusCode::OK, "{hops}");
    assert_eq!(hops, json!([]), "the club inherited somebody else's hops");

    let (status, _) = request(&t.app, Some(&club), "POST", "/api/hop", Some(json!({"name": "Saaz"}))).await;
    assert_eq!(status, StatusCode::OK);

    let (_, alpha_hops) = request(&t.app, Some(&alpha), "GET", "/api/hop", None).await;
    let names: Vec<&str> = alpha_hops.as_array().unwrap().iter().filter_map(|hop| hop["name"].as_str()).collect();
    assert_eq!(names, vec!["Fuggle"]);

    let (status, _) = request(&t.app, Some(&club), "GET", "/api/breweries", None).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "a brewery admin enumerated the server");

    let (status, all) = request(&t.app, Some(&alpha), "GET", "/api/breweries", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(all.as_array().unwrap().len(), 2);
}

#[tokio::test]
async fn only_the_first_brewery_adopts_the_old_single_user_database() {
    let t = Tenanted::with_legacy_database("legacy").await;

    // The first account's brewery is where the pre-tenancy data lands, so the brewer keeps
    // the recipes they already had.
    let alpha = cookie_from(&t.app, json!({"username": "alpha", "password": "a test password"})).await;
    let (status, alpha_hops) = request(&t.app, Some(&alpha), "GET", "/api/hop", None).await;
    assert_eq!(status, StatusCode::OK, "{alpha_hops}");
    assert_eq!(alpha_hops.as_array().unwrap().len(), 1, "the first brewery lost the old data");

    // A brewery made afterwards must not inherit that file.  It asked for a blank library,
    // and starting a second brewer with the first one's recipes is a data leak.
    let (status, made) = request(
        &t.app,
        Some(&alpha),
        "POST",
        "/api/breweries",
        Some(json!({
            "name": "The Club",
            "admin_username": "clubadmin",
            "admin_password": "a club password",
            "with_default_content": false,
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{made}");

    let club = login(&t.app, "clubadmin", "a club password").await;
    let (status, club_hops) = request(&t.app, Some(&club), "GET", "/api/hop", None).await;
    assert_eq!(status, StatusCode::OK, "{club_hops}");
    assert!(club_hops.as_array().unwrap().is_empty(), "a second brewery inherited the old single-user database");
}

#[tokio::test]
async fn an_invitation_lands_in_the_brewery_that_made_it_and_works_once() {
    let t = Tenanted::new("invite").await;
    let alpha = cookie_from(&t.app, json!({"username": "alpha", "password": "a test password"})).await;
    let (_, library) = request(&t.app, Some(&alpha), "GET", "/api/library/status", None).await;
    let brewery = library["id"].as_i64().expect("an id");

    let (status, _) = request(&t.app, Some(&alpha), "POST", "/api/hop", Some(json!({"name": "Fuggle"}))).await;
    assert_eq!(status, StatusCode::OK);

    let (status, made) = request(
        &t.app,
        Some(&alpha),
        "POST",
        &format!("/api/breweries/{brewery}/invites"),
        Some(json!({"role": "user", "label": "newbie"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{made}");
    let token = made["token"].as_str().expect("a token").to_owned();

    let built = Request::builder()
        .method("POST")
        .uri("/api/auth/invite")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(json!({"token": token, "username": "newbie", "password": "a newbie password"}).to_string()))
        .expect("build");
    let response = t.app.clone().oneshot(built).await.expect("call");
    assert_eq!(response.status(), StatusCode::OK);
    let cookie = response
        .headers()
        .get(header::SET_COOKIE)
        .expect("a cookie")
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .to_owned();

    let (_, hops) = request(&t.app, Some(&cookie), "GET", "/api/hop", None).await;
    assert_eq!(hops.as_array().unwrap().len(), 1, "the invitee did not land in the brewery");

    // The same token again is refused, in the same words as one that never existed.
    let built = Request::builder()
        .method("POST")
        .uri("/api/auth/invite")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(json!({"token": token, "username": "again", "password": "a password"}).to_string()))
        .expect("build");
    let response = t.app.clone().oneshot(built).await.expect("call");
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn registration_is_closed_until_a_superuser_opens_it() {
    let t = Tenanted::new("register").await;
    let alpha = cookie_from(&t.app, json!({"username": "alpha", "password": "a test password"})).await;

    let (status, _) = request(
        &t.app,
        None,
        "POST",
        "/api/auth/register",
        Some(json!({"brewery": "A New Brewery", "username": "new", "password": "a password", "with_default_content": false})),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    let (status, _) =
        request(&t.app, Some(&alpha), "PUT", "/api/settings", Some(json!({"registration_open": true}))).await;
    assert_eq!(status, StatusCode::OK);

    let built = Request::builder()
        .method("POST")
        .uri("/api/auth/register")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(json!({"brewery": "A New Brewery", "username": "new", "password": "a password", "with_default_content": false}).to_string()))
        .expect("build");
    let response = t.app.clone().oneshot(built).await.expect("call");
    assert_eq!(response.status(), StatusCode::OK);
    let cookie = response
        .headers()
        .get(header::SET_COOKIE)
        .expect("a cookie")
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .to_owned();

    let (_, library) = request(&t.app, Some(&cookie), "GET", "/api/library/status", None).await;
    assert_eq!(library["status"], "ready");
    assert_eq!(library["brewery"], "A New Brewery");

    let (_, hops) = request(&t.app, Some(&cookie), "GET", "/api/hop", None).await;
    assert!(hops.as_array().unwrap().is_empty(), "a blank brewery got the shipped content");
}

#[tokio::test]
async fn registration_can_start_with_the_shipped_library() {
    let t = Tenanted::new("register-seeded").await;
    let alpha = cookie_from(&t.app, json!({"username": "alpha", "password": "a test password"})).await;

    let (status, _) =
        request(&t.app, Some(&alpha), "PUT", "/api/settings", Some(json!({"registration_open": true}))).await;
    assert_eq!(status, StatusCode::OK);

    let built = Request::builder()
        .method("POST")
        .uri("/api/auth/register")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(
            json!({
                "brewery": "A Seeded Brewery",
                "username": "new",
                "password": "a password",
                "with_default_content": true,
            })
            .to_string(),
        ))
        .expect("build");
    let response = t.app.clone().oneshot(built).await.expect("call");
    assert_eq!(response.status(), StatusCode::OK);
    let cookie = response
        .headers()
        .get(header::SET_COOKIE)
        .expect("a cookie")
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .to_owned();

    let (_, hops) = request(&t.app, Some(&cookie), "GET", "/api/hop", None).await;
    assert!(!hops.as_array().unwrap().is_empty(), "the shipped content was not loaded");
}

#[tokio::test]
async fn a_restore_replaces_a_library_rather_than_merging_it() {
    let t = Tenanted::new("backup").await;
    let alpha = cookie_from(&t.app, json!({"username": "alpha", "password": "a test password"})).await;

    let (status, _) = request(&t.app, Some(&alpha), "POST", "/api/hop", Some(json!({"name": "Fuggle"}))).await;
    assert_eq!(status, StatusCode::OK);
    let (status, backup) = request(&t.app, Some(&alpha), "GET", "/api/library/backup", None).await;
    assert_eq!(status, StatusCode::OK, "{backup}");
    assert_eq!(backup["format"], "brewtarget.library");

    let (status, _) = request(&t.app, Some(&alpha), "POST", "/api/hop", Some(json!({"name": "Saaz"}))).await;
    assert_eq!(status, StatusCode::OK);

    let (status, restored) = request(&t.app, Some(&alpha), "POST", "/api/library/backup", Some(backup)).await;
    assert_eq!(status, StatusCode::OK, "{restored}");

    let (_, hops) = request(&t.app, Some(&alpha), "GET", "/api/hop", None).await;
    let names: Vec<&str> = hops.as_array().unwrap().iter().filter_map(|hop| hop["name"].as_str()).collect();
    assert_eq!(names, vec!["Fuggle"], "the restore merged instead of replacing");
}

#[tokio::test]
async fn a_brewerys_admin_administers_that_brewery_and_no_other() {
    let t = Tenanted::new("scoping").await;
    let alpha = cookie_from(&t.app, json!({"username": "alpha", "password": "a test password"})).await;
    let (_, alpha_me) = request(&t.app, Some(&alpha), "GET", "/api/auth/me", None).await;
    let (_, alpha_library) = request(&t.app, Some(&alpha), "GET", "/api/library/status", None).await;
    let alpha_account = alpha_me["id"].as_i64().expect("an account id");
    let alpha_brewery = alpha_library["id"].as_i64().expect("a brewery id");

    let (status, made) = request(
        &t.app,
        Some(&alpha),
        "POST",
        "/api/breweries",
        Some(json!({
            "name": "The Club",
            "admin_username": "clubadmin",
            "admin_password": "a club password",
            "with_default_content": false,
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{made}");
    let club = login(&t.app, "clubadmin", "a club password").await;

    // A brewery admin is not a server superuser, so the list of every brewery is refused.
    let (status, _) = request(&t.app, Some(&club), "GET", "/api/breweries", None).await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    // Nor may they invite into, or read the invitations of, somebody else's brewery.
    let (status, _) =
        request(&t.app, Some(&club), "GET", &format!("/api/breweries/{alpha_brewery}/invites"), None).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, _) = request(
        &t.app,
        Some(&club),
        "POST",
        &format!("/api/breweries/{alpha_brewery}/invites"),
        Some(json!({"role": "user"})),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    // The account list is the club's, not everybody's.
    let (status, everyone) = request(&t.app, Some(&club), "GET", "/api/accounts", None).await;
    assert_eq!(status, StatusCode::OK, "{everyone}");
    let names: Vec<&str> =
        everyone.as_array().unwrap().iter().filter_map(|account| account["username"].as_str()).collect();
    assert_eq!(names, vec!["clubadmin"], "another brewery's account was listed");

    // And changing that account is not possible through the club's administration.
    let (status, _) = request(
        &t.app,
        Some(&club),
        "PATCH",
        &format!("/api/accounts/{alpha_account}"),
        Some(json!({"role": "viewer"})),
    )
    .await;
    assert!(!status.is_success(), "a club admin changed a superuser's account");
    let (_, still) = request(&t.app, Some(&alpha), "GET", "/api/auth/me", None).await;
    assert_eq!(still["role"], "admin", "the superuser was demoted by somebody else's admin");
    assert_eq!(still["superuser"], true);
}
