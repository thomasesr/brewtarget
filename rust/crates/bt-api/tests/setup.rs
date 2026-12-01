// SPDX-License-Identifier: GPL-3.0-or-later
//
// bt-api/tests/setup.rs is part of Brewtarget, and is copyright the following authors 2026:
//   • The Brewtarget contributors
//
// Brewtarget is free software: you can redistribute it and/or modify it under the terms of the GNU General Public
// License as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later
// version.  See <http://www.gnu.org/licenses/>.

//! A server nobody has told where to put anything.

mod support;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use bt_api::AppState;
use serde_json::{Value, json};
use support::repository;
use tower::ServiceExt;

/// A server with no database, which is a server that starts.
///
/// Signed in through the shared helper, so that what the data routes refuse is the missing
/// database rather than the missing session -- the two are both worth refusing and this file is
/// about the first.
async fn unconfigured(label: &str) -> axum::Router {
    let state = std::env::temp_dir().join(format!("bt-api-setup-{label}"));
    let _ = std::fs::remove_dir_all(&state);
    std::fs::create_dir_all(&state).expect("a state directory");
    support::served(AppState::unconfigured(repository().join("data"), &state), &format!("setup-{label}")).await
}

async fn send(app: &axum::Router, method: &str, uri: &str, body: Option<Value>) -> (StatusCode, Value) {
    let builder = Request::builder().method(method).uri(uri);
    let request = match body {
        Some(value) => {
            builder.header("content-type", "application/json").body(Body::from(value.to_string())).expect("build")
        }
        None => builder.body(Body::empty()).expect("build"),
    };
    let response = app.clone().oneshot(request).await.expect("call");
    let status = response.status();
    let bytes = axum::body::to_bytes(response.into_body(), 1024 * 1024).await.expect("read");
    (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
}

#[tokio::test]
async fn a_server_with_no_database_says_so_rather_than_refusing_to_start() {
    let app = unconfigured("none").await;

    let (status, reported) = send(&app, "GET", "/api/setup", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(reported["configured"], false);
    // The choice is sent rather than written into the page, so the list cannot offer a backend
    // this build does not have.
    let schemes: Vec<&str> =
        reported["backends"].as_array().expect("a list").iter().filter_map(|b| b["scheme"].as_str()).collect();
    assert_eq!(schemes, vec!["sqlite", "postgres", "mysql"]);

    // It is alive, and it is honest about having nothing.
    let (status, _) = send(&app, "GET", "/healthz", None).await;
    assert_eq!(status, StatusCode::OK);
    let (status, refused) = send(&app, "GET", "/api/hop", None).await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{refused}");
}

#[tokio::test]
async fn a_database_that_does_not_answer_is_reported_and_nothing_is_written() {
    let app = unconfigured("unreachable").await;
    let (status, tried) =
        send(&app, "POST", "/api/setup/test", Some(json!({"url": "postgres://nobody@127.0.0.1:1/nothing"}))).await;
    assert_eq!(status, StatusCode::OK, "a connection that fails is an answer, not an error");
    assert_eq!(tried["reachable"], false);
    assert!(tried["trouble"].is_string(), "{tried}");

    // And the server still has nothing, so the page is still there to try again from.
    let (_, reported) = send(&app, "GET", "/api/setup", None).await;
    assert_eq!(reported["configured"], false);
}

#[tokio::test]
async fn a_password_is_not_quoted_back_in_the_refusal() {
    let app = unconfigured("password").await;
    let (_, tried) =
        send(&app, "POST", "/api/setup/test", Some(json!({"url": "postgres://brewer:hunter2@127.0.0.1:1/nothing"})))
            .await;
    let said = tried.to_string();
    assert!(!said.contains("hunter2"), "the password came back in the answer: {said}");
}

#[tokio::test]
async fn being_told_where_to_put_things_is_enough_to_start_serving() {
    let state = std::env::temp_dir().join("bt-api-setup-live");
    let _ = std::fs::remove_dir_all(&state);
    std::fs::create_dir_all(&state).expect("a state directory");
    let app = support::served(AppState::unconfigured(repository().join("data"), &state), "setup-live").await;

    let url = format!("sqlite://{}", state.join("brewtarget.sqlite").display());
    let (status, _) = send(&app, "POST", "/api/setup", Some(json!({"url": url}))).await;
    assert_eq!(status, StatusCode::OK);

    // The same server, now serving -- no restart, which is the whole point of doing this from a
    // page rather than from a file.
    let (status, hops) = send(&app, "GET", "/api/hop", None).await;
    assert_eq!(status, StatusCode::OK, "{hops}");

    // And there is no such thing as configuring it twice.
    let (status, _) = send(&app, "POST", "/api/setup", Some(json!({"url": url}))).await;
    assert_eq!(status, StatusCode::GONE);
    let (status, _) = send(&app, "POST", "/api/setup/test", Some(json!({"url": url}))).await;
    assert_eq!(status, StatusCode::GONE);
}

#[tokio::test]
async fn the_configuration_is_written_where_this_server_keeps_what_it_writes() {
    let state = std::env::temp_dir().join("bt-api-setup-where");
    let _ = std::fs::remove_dir_all(&state);
    std::fs::create_dir_all(&state).expect("a state directory");
    let app = support::served(AppState::unconfigured(repository().join("data"), &state), "setup-where").await;

    let url = format!("sqlite://{}", state.join("brewtarget.sqlite").display());
    let (status, _) = send(&app, "POST", "/api/setup", Some(json!({"url": url}))).await;
    assert_eq!(status, StatusCode::OK);

    // Beside everything else this server writes -- not next to whatever the working directory
    // happened to be when somebody started it, which is how a config file ends up in a source
    // tree and a server comes up with settings nobody wrote.
    let written = state.join("brewtarget.toml");
    assert!(written.exists(), "no configuration at {}", written.display());
    assert!(std::fs::read_to_string(&written).expect("read it").contains("brewtarget.sqlite"));
}

#[tokio::test]
async fn the_sqlite_it_offers_is_inside_the_directory_it_writes_to() {
    let state = std::env::temp_dir().join("bt-api-setup-suggest");
    let _ = std::fs::remove_dir_all(&state);
    std::fs::create_dir_all(&state).expect("a state directory");
    let app = support::served(AppState::unconfigured(repository().join("data"), &state), "setup-suggest").await;

    let (_, reported) = send(&app, "GET", "/api/setup", None).await;
    let suggested = reported["suggested_sqlite"].as_str().expect("a path");

    // A container mounts a volume at --config and expects its database to be in the volume
    // rather than inside the image, where it would last exactly as long as the container.
    assert!(suggested.starts_with("sqlite://"), "{suggested}");
    assert!(suggested.contains(state.to_str().expect("a path")), "{suggested}");

    // And taking the offer works, which is the only thing that makes it an offer.
    let (status, _) = send(&app, "POST", "/api/setup", Some(json!({"url": suggested}))).await;
    assert_eq!(status, StatusCode::OK);
    assert!(state.join("brewtarget.sqlite").exists(), "the database is in the directory it offered");
}
