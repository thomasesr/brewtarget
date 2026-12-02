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
//! The Qt application keeps these in `QSettings`, which is a file beside the database rather
//! than in it.  This keeps them the same way -- a file in the data directory -- because the
//! schema is frozen and a preference is not brewing data.  Stage 2 moves them to the account,
//! which is a change of where the file is read from and nothing else.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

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
    /// Which look the interface has: `modern` or `classic`.
    pub theme: String,
    /// Whether the palette follows the system, or is forced light or dark: `system`, `light`, `dark`.
    pub mode: String,
    /// How large the classic frame is drawn, as a multiple of its natural size.  The Qt
    /// application's sizes are fixed to the desktop it was written for; a browser is shown on
    /// anything from a laptop to a television, so the brewer sets this to suit the screen.  The
    /// modern theme is responsive and ignores it.
    pub scale: f64,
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
            theme: "modern".to_owned(),
            mode: "system".to_owned(),
            scale: 1.0,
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

    /// Where the preferences are kept.
    pub fn path(data_directory: &Path) -> PathBuf {
        data_directory.join("preferences.json")
    }

    /// Read them, falling back to the defaults.
    ///
    /// A file that cannot be read or does not parse gives the defaults rather than an error: a
    /// broken preferences file should not stop the application opening.
    pub fn load(data_directory: &Path) -> Self {
        std::fs::read_to_string(Self::path(data_directory))
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default()
    }

    /// Write them, in one step as far as a reader is concerned.
    ///
    /// Written beside the real file and then renamed over it, because `std::fs::write`
    /// truncates first: a reader arriving in between would find an empty file and fall back to
    /// the defaults, quietly losing every choice the brewer had made.
    pub fn save(&self, data_directory: &Path) -> std::io::Result<()> {
        let text = serde_json::to_string_pretty(self).unwrap_or_default();
        let path = Self::path(data_directory);
        let partial = path.with_extension("json.part");
        std::fs::write(&partial, text)?;
        std::fs::rename(&partial, &path)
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
        if !matches!(self.theme.as_str(), "modern" | "classic") {
            return Err(format!("{:?} is not a theme", self.theme));
        }
        if !matches!(self.mode.as_str(), "system" | "light" | "dark") {
            return Err(format!("{:?} is not a mode", self.mode));
        }
        Ok(())
    }
}

#[utoipa::path(get, path = "/api/preferences", tag = "preferences",
    responses((status = 200, description = "What the brewer has chosen", body = Preferences)))]
async fn read(State(state): State<AppState>) -> Json<Preferences> {
    Json(Preferences::load(&state.preferences_directory()))
}

#[utoipa::path(put, path = "/api/preferences", tag = "preferences", request_body = Preferences,
    responses(
        (status = 200, description = "What was stored", body = Preferences),
        (status = 400, description = "A choice naming something that does not exist", body = crate::error::ErrorBody),
    ))]
async fn write(State(state): State<AppState>, Json(preferences): Json<Preferences>) -> ApiResult<Json<Preferences>> {
    preferences.check().map_err(ApiError::BadRequest)?;
    preferences
        .save(&state.preferences_directory())
        .map_err(|error| ApiError::Internal(format!("could not save the preferences: {error}")))?;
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
/// The interface sets one thing at a time -- the theme from the header, the language from the
/// options screen -- and the whole file is rewritten each time.  Were the interface to do the
/// reading and the merging, two of those at once would each send what they had read, and the
/// slower one would put back the other's old value.  Here the read and the write happen under
/// one lock, so only the named fields move.
async fn amend(State(state): State<AppState>, Json(changes): Json<Value>) -> ApiResult<Json<Preferences>> {
    let Value::Object(changes) = changes else {
        return Err(ApiError::BadRequest("the changes have to be an object".to_owned()));
    };

    let _guard = state.preferences_guard().await;

    let stored = Preferences::load(&state.preferences_directory());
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
    amended
        .save(&state.preferences_directory())
        .map_err(|error| ApiError::Internal(format!("could not save the preferences: {error}")))?;
    Ok(Json(amended))
}

/// The preference routes, for the API description.
#[derive(utoipa::OpenApi)]
#[openapi(paths(read, write, amend), components(schemas(Preferences)))]
pub struct PreferencesApi;
