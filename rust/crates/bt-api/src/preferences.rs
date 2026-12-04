// SPDX-License-Identifier: GPL-3.0-or-later
//
// bt-api/src/preferences.rs is part of Brewtarget, and is copyright the following authors 2026:
//   • The Brewtarget contributors
//
// Brewtarget is free software: you can redistribute it and/or modify it under the terms of the GNU General Public
// License as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later
// version.  See <http://www.gnu.org/licenses/>.
//
// Ported from ui/optionsDialog.ui and src/OptionDialog.cpp

//! What the brewer has chosen: units, formulae, and how much to credit odd hop additions.
//!
//! The Qt application keeps these in `QSettings`, a file beside the database rather than in it.
//! Here they are **per account, in `bt_auth.preference`**: one JSON `settings` document keyed by
//! `account.id`, reached through the auth pool and never written into the brewing database.  The
//! schema is frozen and a preference is not brewing data, so it cannot go in a ported table, and
//! an ownership column on one is forbidden.  Appearance (`theme`/`mode`/`scale`) is *not* here:
//! it is the per-computer `bt_appearance` cookie, applied by the browser.  No legacy
//! `preferences.json` is migrated.

use std::collections::BTreeMap;

use axum::extract::State;
use axum::routing::get;
use axum::{Json, Router};
use bt_calc::color::ColorFormula;
use bt_calc::ibu::Formula as IbuFormula;
use bt_calc::recipe_ibu::IbuSettings;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::{ApiError, ApiResult};
use crate::state::AppState;

pub fn routes() -> Router<AppState> {
    Router::new().route("/", get(read).put(write).patch(amend))
}

/// Everything the options dialog sets.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(default)]
pub struct Preferences {
    /// Which system of measurement to show each physical quantity in, by the quantity's name:
    /// `Mass` to `UsCustomary`, say.  A quantity not named here is shown in its default.
    pub units: BTreeMap<String, String>,
    /// How many decimal places to show each physical quantity to.
    pub precision: BTreeMap<String, u8>,
    pub ibu_formula: String,
    pub color_formula: String,
    /// What share of a mash hop's bitterness to credit, as a percentage.
    pub mash_hop_pct: f64,
    /// ...and of a first wort hop's.
    pub first_wort_hop_pct: f64,
    /// Whether editing a brewed recipe first snapshots it.  `RecipeUtils::getAutomaticVersioningEnabled`.
    pub versioning: bool,
    /// Whether deleting a recipe also deletes its snapshots (descendants).
    pub delete_snapshots: bool,
    /// Whether the recipe list shows superseded versions (snapshots) by default.
    pub show_snapshots: bool,
    /// Which language the interface is read in: an ISO 639-1 code, or `system` to follow the
    /// device.  `Localization`'s setting in the Qt application.
    pub language: String,
    /// Which character separates a whole number from its fraction: `language` to follow the
    /// language chosen, or `point` or `comma` to say outright.
    pub decimal_separator: String,
}

impl Default for Preferences {
    fn default() -> Self {
        let ibu = IbuSettings::default();
        Self {
            units: BTreeMap::new(),
            precision: BTreeMap::new(),
            ibu_formula: ibu.formula.as_str().to_owned(),
            color_formula: ColorFormula::default().as_str().to_owned(),
            // Stored as percentages because that is what the dialog shows.
            mash_hop_pct: ibu.mash_hop_adjustment * 100.0,
            first_wort_hop_pct: ibu.first_wort_hop_adjustment * 100.0,
            versioning: false,
            delete_snapshots: false,
            show_snapshots: false,
            language: "system".to_owned(),
            decimal_separator: "language".to_owned(),
        }
    }
}

impl Preferences {
    /// The IBU settings these amount to.
    pub fn ibu(&self) -> IbuSettings {
        IbuSettings {
            formula: self.ibu_formula.parse().unwrap_or_default(),
            mash_hop_adjustment: self.mash_hop_pct / 100.0,
            first_wort_hop_adjustment: self.first_wort_hop_pct / 100.0,
        }
    }

    /// The colour formula these amount to.
    pub fn color(&self) -> ColorFormula {
        self.color_formula.parse().unwrap_or_default()
    }

    /// Check that every choice names something real.
    ///
    /// A system of measurement that does not exist, or one that exists but not for that
    /// quantity, would silently fall back at display time; saying so is better.
    pub fn check(&self) -> Result<(), String> {
        for (quantity, system) in &self.units {
            let found = bt_measure::UnitSystem::all().any(|candidate| {
                candidate.physical_quantity() == quantity && candidate.system_of_measurement() == system
            });
            if !found {
                return Err(format!("{quantity} is not measured in {system}"));
            }
        }
        if self.ibu_formula.parse::<IbuFormula>().is_err() {
            return Err(format!("{:?} is not a bitterness formula", self.ibu_formula));
        }
        if self.color_formula.parse::<ColorFormula>().is_err() {
            return Err(format!("{:?} is not a colour formula", self.color_formula));
        }
        // `language` and `decimal_separator` are per-user in `bt_auth`; appearance
        // (`theme`/`mode`/`scale`) is NOT here -- it is a per-computer cookie.
        if !matches!(self.decimal_separator.as_str(), "language" | "point" | "comma") {
            return Err(format!("{:?} is not a decimal separator", self.decimal_separator));
        }
        Ok(())
    }
}

#[utoipa::path(get, path = "/api/preferences", tag = "preferences",
    responses((status = 200, description = "What the brewer has chosen", body = Preferences)))]
async fn read(State(state): State<AppState>, principal: crate::Principal) -> Json<Preferences> {
    Json(load_for(&state, &principal).await)
}

#[utoipa::path(put, path = "/api/preferences", tag = "preferences", request_body = Preferences,
    responses(
        (status = 200, description = "What was stored", body = Preferences),
        (status = 400, description = "A choice naming something that does not exist", body = crate::error::ErrorBody),
    ))]
async fn write(
    State(state): State<AppState>,
    principal: crate::Principal,
    Json(preferences): Json<Preferences>,
) -> ApiResult<Json<Preferences>> {
    preferences.check().map_err(ApiError::BadRequest)?;
    let _guard = state.lock_preferences().await;
    save_for(&state, &principal, &preferences).await?;
    Ok(Json(preferences))
}

#[utoipa::path(patch, path = "/api/preferences", tag = "preferences",
    request_body = serde_json::Value,
    responses(
        (status = 200, description = "What was stored, in full", body = Preferences),
        (status = 400, description = "A choice naming something that does not exist", body = crate::error::ErrorBody),
    ))]
/// Change some of the choices and leave the rest alone.
///
/// The interface sets one thing at a time.  The server reads, merges and writes back, so two
/// concurrent changes cannot put back each other's old value.  Appearance keys
/// (`theme`/`mode`/`scale`) are NOT here -- they are a per-computer cookie.
async fn amend(
    State(state): State<AppState>,
    principal: crate::Principal,
    Json(changes): Json<Value>,
) -> ApiResult<Json<Preferences>> {
    let Value::Object(changes) = changes else {
        return Err(ApiError::BadRequest("the changes have to be an object".to_owned()));
    };

    let _guard = state.lock_preferences().await;
    let stored = load_for(&state, &principal).await;
    let Ok(Value::Object(mut columns)) = serde_json::to_value(&stored) else {
        return Err(ApiError::Internal("the preferences could not be read back".to_owned()));
    };
    for (name, value) in changes {
        if !columns.contains_key(&name) {
            return Err(ApiError::BadRequest(format!("there is no preference called {name}")));
        }
        columns.insert(name, value);
    }

    let amended: Preferences = serde_json::from_value(Value::Object(columns))
        .map_err(|error| ApiError::BadRequest(format!("that is not a choice this takes: {error}")))?;
    amended.check().map_err(ApiError::BadRequest)?;
    save_for(&state, &principal, &amended).await?;
    Ok(Json(amended))
}

/// Per-user load from `bt_auth.preference` (`user_id`); defaults if no row; no-auth -> defaults.
async fn load_for(state: &AppState, principal: &crate::Principal) -> Preferences {
    let Some(authority) = state.authority() else { return Preferences::default() };
    let Some(user_id) = principal.account_id() else { return Preferences::default() };
    match authority.preferences_json(user_id).await {
        Some(json) => serde_json::from_str(&json).unwrap_or_default(),
        None => Preferences::default(),
    }
}

/// Per-user save as one JSON `settings` blob in `bt_auth.preference`. no-auth -> no-op.
async fn save_for(state: &AppState, principal: &crate::Principal, preferences: &Preferences) -> ApiResult<()> {
    let Some(authority) = state.authority() else { return Ok(()) };
    let Some(user_id) = principal.account_id() else { return Ok(()) };
    let json = serde_json::to_string(preferences).map_err(|e| ApiError::Internal(e.to_string()))?;
    authority.set_preferences_json(user_id, &json).await
}

/// The preference routes, for the API description.
#[derive(utoipa::OpenApi)]
#[openapi(paths(read, write, amend), components(schemas(Preferences)))]
pub struct PreferencesApi;
