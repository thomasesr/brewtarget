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

/// Preferences are per account, so the standalone build has none to remember them against and
/// answers with the defaults. That is deliberate; the tests that persist a choice only run where
/// there is an account to persist it for.
fn without_accounts() -> bool {
    !cfg!(feature = "auth")
}

#[tokio::test]
async fn amending_one_choice_leaves_the_others_where_they_were() {
    if without_accounts() {
        return;
    }
    let (app, _state) = app_with_state("prefs-amend").await;

    let (status, stored) =
        request(&app, "PATCH", "/api/preferences", body(json!({ "decimal_separator": "comma" }))).await;
    assert_eq!(status, StatusCode::OK, "{stored}");
    assert_eq!(stored["decimal_separator"], "comma");
    assert_eq!(stored["language"], "system", "untouched");

    let (_, stored) = request(&app, "PATCH", "/api/preferences", body(json!({ "language": "de" }))).await;
    assert_eq!(stored["language"], "de");
    assert_eq!(stored["decimal_separator"], "comma", "the earlier choice is still there");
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
    if without_accounts() {
        return;
    }
    let (app, _state) = app_with_state("prefs-race").await;

    // Enough rounds that an unguarded read-change-write would lose one of them.
    for round in 0..20 {
        let changes = [
            json!({ "language": if round % 2 == 0 { "de" } else { "fr" } }),
            json!({ "decimal_separator": if round % 2 == 0 { "comma" } else { "point" } }),
            json!({ "show_snapshots": true }),
            json!({ "mash_hop_pct": 37.5 }),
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
        assert_eq!(stored["show_snapshots"], true, "round {round}");
        assert_eq!(stored["mash_hop_pct"], 37.5, "round {round}");
        // The two alternating keys end on the value written last, whichever that was, but both
        // must be one of the values a request set -- never the default and never a mix.
        assert!(matches!(stored["language"].as_str(), Some("de" | "fr")), "round {round}: {stored}");
        assert!(matches!(stored["decimal_separator"].as_str(), Some("comma" | "point")), "round {round}: {stored}");
    }
}

#[tokio::test]
async fn a_choice_that_does_not_exist_is_refused() {
    let (app, _state) = app_with_state("prefs-unknown").await;

    let (status, answer) = request(&app, "PATCH", "/api/preferences", body(json!({ "colour": "blue" }))).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{answer}");

    // Appearance is a per-computer cookie, not a server preference, so it is refused here too.
    let (status, answer) = request(&app, "PATCH", "/api/preferences", body(json!({ "theme": "classic" }))).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{answer}");

    // A misspelling must not quietly become a new preference nobody reads.
    let (_, stored) = request(&app, "GET", "/api/preferences", None).await;
    assert!(stored.get("colour").is_none());
    assert!(stored.get("theme").is_none());
}

#[tokio::test]
async fn a_choice_naming_something_unreal_is_refused() {
    let (app, _state) = app_with_state("prefs-unreal").await;

    let (status, answer) =
        request(&app, "PATCH", "/api/preferences", body(json!({ "units": { "Mass": "Cubits" } }))).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{answer}");
}

/// The choice is kept in `bt_auth`, not in a file beside the database.
#[tokio::test]
async fn the_choice_is_kept_in_the_auth_store_not_a_file() {
    if without_accounts() {
        return;
    }
    let (app, state) = app_with_state("prefs-store").await;
    let (status, _) = request(&app, "PATCH", "/api/preferences", body(json!({ "language": "de" }))).await;
    assert_eq!(status, StatusCode::OK);

    let (_, stored) = request(&app, "GET", "/api/preferences", None).await;
    assert_eq!(stored["language"], "de", "read back after the write");

    assert!(!state.join("preferences.json").exists(), "no preference file was written");
}

/// The standalone build has no account to key preferences on, so it serves the defaults.
#[tokio::test]
async fn without_accounts_the_defaults_are_served() {
    if !without_accounts() {
        return;
    }
    let (app, _state) = app_with_state("prefs-noauth").await;
    let (status, stored) = request(&app, "GET", "/api/preferences", None).await;
    assert_eq!(status, StatusCode::OK, "{stored}");
    assert_eq!(stored["language"], "system");
    assert_eq!(stored["decimal_separator"], "language");
}
