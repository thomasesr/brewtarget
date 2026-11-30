// SPDX-License-Identifier: GPL-3.0-or-later
//
// bt-api/tests/preferences.rs is part of Brewtarget, and is copyright the following authors 2026:
//   • The Brewtarget contributors
//
// Brewtarget is free software: you can redistribute it and/or modify it under the terms of the GNU General Public
// License as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later
// version.  See <http://www.gnu.org/licenses/>.

//! Changing one choice without disturbing the others.

mod support;

use axum::http::StatusCode;
use serde_json::json;
use support::{app_with_state, json as body, request};

#[tokio::test]
async fn amending_one_choice_leaves_the_others_where_they_were() {
    let (app, _state) = app_with_state("prefs-amend").await;

    let (status, stored) = request(&app, "PATCH", "/api/preferences", body(json!({ "theme": "classic" }))).await;
    assert_eq!(status, StatusCode::OK, "{stored}");
    assert_eq!(stored["theme"], "classic");
    assert_eq!(stored["language"], "system", "untouched");

    let (_, stored) = request(&app, "PATCH", "/api/preferences", body(json!({ "language": "de" }))).await;
    assert_eq!(stored["language"], "de");
    assert_eq!(stored["theme"], "classic", "the earlier choice is still there");
}

/// The fault this route exists to prevent.
///
/// Two screens each setting a different choice at the same moment.  Read-change-write in the
/// browser meant whichever finished second put back what it had read, and the other choice
/// quietly reverted -- which is how the chosen language kept going back on its own.
/// Spawned on a runtime with threads to spare, so the requests really do overlap rather than
/// taking turns at an await point, which is what `tokio::join!` on one task would give.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn two_choices_set_at_once_both_survive() {
    let (app, _state) = app_with_state("prefs-race").await;

    // Enough rounds that an unguarded read-change-write would lose one of them.
    for round in 0..20 {
        let changes = [
            json!({ "theme": if round % 2 == 0 { "classic" } else { "modern" } }),
            json!({ "language": "fr" }),
            json!({ "scale": 1.25 }),
            json!({ "show_snapshots": true }),
        ];
        let mut running = Vec::new();
        for change in changes {
            let app = app.clone();
            running.push(tokio::spawn(async move { request(&app, "PATCH", "/api/preferences", body(change)).await }));
        }
        for handle in running {
            let (status, answer) = handle.await.expect("the request finished");
            assert_eq!(status, StatusCode::OK, "{answer}");
        }

        let (_, stored) = request(&app, "GET", "/api/preferences", None).await;
        assert_eq!(stored["language"], "fr", "round {round}");
        assert_eq!(stored["scale"], 1.25, "round {round}");
        assert_eq!(stored["show_snapshots"], true, "round {round}");
    }
}

#[tokio::test]
async fn a_choice_that_does_not_exist_is_refused() {
    let (app, _state) = app_with_state("prefs-unknown").await;

    let (status, answer) = request(&app, "PATCH", "/api/preferences", body(json!({ "colour": "blue" }))).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{answer}");

    // A misspelling must not quietly become a new preference nobody reads.
    let (_, stored) = request(&app, "GET", "/api/preferences", None).await;
    assert!(stored.get("colour").is_none());
}

#[tokio::test]
async fn a_choice_naming_something_unreal_is_refused() {
    let (app, _state) = app_with_state("prefs-unreal").await;

    let (status, answer) =
        request(&app, "PATCH", "/api/preferences", body(json!({ "units": { "Mass": "Cubits" } }))).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{answer}");
}

/// Nothing is written until the whole file is ready, so a reader never meets a half-written one.
#[tokio::test]
async fn the_file_is_never_seen_half_written() {
    let (app, state) = app_with_state("prefs-atomic").await;
    request(&app, "PATCH", "/api/preferences", body(json!({ "theme": "classic" }))).await;

    let written = state.join("preferences.json");
    assert!(written.is_file(), "the preferences were written");
    let text = std::fs::read_to_string(&written).expect("read them back");
    serde_json::from_str::<serde_json::Value>(&text).expect("whole JSON, not a truncated file");
    assert!(!state.join("preferences.json.part").exists(), "nothing left behind");
}
