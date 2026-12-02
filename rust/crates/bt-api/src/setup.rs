// SPDX-License-Identifier: GPL-3.0-or-later
//
// bt-api/src/setup.rs is part of Brewtarget, and is copyright the following authors 2026:
//   • The Brewtarget contributors
//
// Brewtarget is free software: you can redistribute it and/or modify it under the terms of the GNU General Public
// License as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later
// version.  See <http://www.gnu.org/licenses/>.

//! Telling a server where its data goes, from the server itself.
//!
//! A brewer putting this on a machine at home should not have to learn what an environment
//! variable is to say "use SQLite, here". So a server that has not been told starts anyway and
//! serves this: every other route answers that there is no database yet, and this one asks.
//!
//! It is gone the moment there is a database. Not refused -- gone: there is no such thing as
//! configuring a server that is already configured, and 410 says that more honestly than 403.

use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use bt_schema::Namespace;
use bt_store::Store;
use serde::{Deserialize, Serialize};

use crate::{ApiError, ApiResult, AppState};

pub fn routes() -> Router<AppState> {
    Router::new().route("/api/setup", get(state_of_play).post(configure)).route("/api/setup/test", post(test))
}

/// The backends a brewer may choose between, and what each needs to be told.
///
/// Sent to the page rather than written into it, so the list cannot say this build has something
/// it does not.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct Backend {
    /// What goes in a URL: `sqlite`, `postgres`, `mysql`.
    pub scheme: &'static str,
    /// Whether it wants a host, a user and a password, or just somewhere to put a file.
    pub needs_server: bool,
}

pub const BACKENDS: [Backend; 3] = [
    Backend { scheme: "sqlite", needs_server: false },
    Backend { scheme: "postgres", needs_server: true },
    Backend { scheme: "mysql", needs_server: true },
];

/// Whether this server still needs telling.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct SetupState {
    pub configured: bool,
    pub backends: Vec<BackendInfo>,
    /// Where a SQLite database would go if the brewer chooses one and says nothing more.
    ///
    /// Beside everything else this server writes, which is the directory `--config` names --
    /// so a container mounting a volume at `/config` gets its database in the volume rather
    /// than inside the image, where it would last exactly as long as the container.
    pub suggested_sqlite: String,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct BackendInfo {
    pub scheme: String,
    pub needs_server: bool,
}

async fn state_of_play(State(state): State<AppState>) -> Json<SetupState> {
    Json(SetupState {
        configured: state.is_configured(),
        backends: BACKENDS
            .iter()
            .map(|backend| BackendInfo { scheme: backend.scheme.to_owned(), needs_server: backend.needs_server })
            .collect(),
        suggested_sqlite: suggested_sqlite(state.state_directory()),
    })
}

/// Where a SQLite database goes when nobody says otherwise.
pub fn suggested_sqlite(state_directory: &std::path::Path) -> String {
    format!("sqlite://{}", state_directory.join("brewtarget.sqlite").display())
}

/// Where to put the data.
#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct Wanted {
    /// A whole database URL. The page builds it from its fields, because a brewer who knows what
    /// a DSN is may paste one and a brewer who does not should never have to see one.
    pub url: String,
}

/// What came of trying it.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct Tried {
    pub reachable: bool,
    /// Why not, in words a person can act on. Absent when it worked.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub trouble: Option<String>,
}

/// Open a connection and let it go.
///
/// Before anything is written down, because a configuration file naming a database that does not
/// answer is worse than no file at all: the server would then fail to start and the page that
/// could fix it would be gone.
async fn test(State(state): State<AppState>, Json(wanted): Json<Wanted>) -> ApiResult<Json<Tried>> {
    refuse_if_configured(&state)?;
    Ok(Json(match Store::connect(&creating_if_missing(&wanted.url)).await {
        Ok(_) => Tried { reachable: true, trouble: None },
        Err(error) => Tried { reachable: false, trouble: Some(plainly(&error)) },
    }))
}

/// Open the database, bring it up to the current schema, seed it, and start using it.
async fn configure(State(state): State<AppState>, Json(wanted): Json<Wanted>) -> ApiResult<Response> {
    refuse_if_configured(&state)?;

    let url = creating_if_missing(&wanted.url);
    let store = open(&url, state.data_directory(), true).await?;

    // Written only after the database answered, so the file never names one that does not --
    // and written where this server keeps what it writes, rather than wherever the process
    // happens to have been started from.
    let mut config =
        bt_config::Config::load_at(state.state_directory()).map_err(|error| ApiError::Internal(error.to_string()))?;
    config.set_database_url(&url);
    config.save().map_err(|error| ApiError::Internal(error.to_string()))?;

    state.install_store(store.clone());
    // Now that there is a database, there is somewhere for breweries to live.  An unconfigured
    // server becomes a multi-brewery one without being restarted.
    crate::principal::after_configured(&state, store.url()).await;
    tracing::info!(url = %redacted(&url), "configured, and serving");
    Ok((
        StatusCode::OK,
        Json(SetupState {
            configured: true,
            backends: Vec::new(),
            suggested_sqlite: suggested_sqlite(state.state_directory()),
        }),
    )
        .into_response())
}

/// Open a brewing database and make it ready to serve.
///
/// The same function the server uses on the way up, so a database configured from the page and
/// one named by an environment variable are brought to the same place by the same code.
pub async fn open(url: &str, data_directory: &std::path::Path, seed: bool) -> ApiResult<Store> {
    let store = Store::connect(url)
        .await
        .map_err(|error| ApiError::BadRequest(format!("that database could not be opened: {}", plainly(&error))))?;
    let version = store
        .prepare(&Namespace::Default)
        .await
        .map_err(|error| ApiError::BadRequest(format!("that database could not be prepared: {}", plainly(&error))))?;
    tracing::info!(schema_version = version, url = %redacted(url), "database ready");

    if seed {
        match bt_store::default_content::load(&store, data_directory).await {
            Ok(bt_store::default_content::Loaded::NothingToDo { version }) => {
                tracing::info!(content_version = version, "default content already loaded");
            }
            Ok(bt_store::default_content::Loaded::UpTo { version, files, rows_written }) => {
                tracing::info!(content_version = version, files = files.len(), rows_written, "loaded default content");
            }
            // A database that will not seed is still a database that works.
            Err(error) => tracing::warn!(%error, "could not load the default content"),
        }
    }
    Ok(store)
}

/// There is no such thing as configuring a server that is already configured.
fn refuse_if_configured(state: &AppState) -> ApiResult<()> {
    if state.is_configured() {
        return Err(ApiError::Gone("this server already has a database".to_owned()));
    }
    Ok(())
}

/// Ask SQLite to make the file if it is not there yet.
///
/// A brewer who says "put it here" means make it, not find it.  Only SQLite: the other two are
/// servers somebody has already set up.
pub fn creating_if_missing(url: &str) -> String {
    if url.starts_with("sqlite:") && !url.contains('?') { format!("{url}?mode=rwc") } else { url.to_owned() }
}

/// A database error, without the parts that are nobody's business.
///
/// Said to whoever is configuring the server, who needs to know that the host was wrong or the
/// password was refused -- but a URL carries a password and an error can quote it back.
fn plainly(error: &impl std::fmt::Display) -> String {
    let said = error.to_string();
    match said.split_once("://") {
        Some(_) => "the database refused the connection".to_owned(),
        None => said,
    }
}

/// A database URL with any password taken out, for logging.
fn redacted(url: &str) -> String {
    let Some((scheme, rest)) = url.split_once("://") else {
        return url.to_owned();
    };
    match rest.split_once('@') {
        Some((_, host)) => format!("{scheme}://***@{host}"),
        None => url.to_owned(),
    }
}
