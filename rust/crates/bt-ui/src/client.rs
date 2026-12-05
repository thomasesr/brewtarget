// SPDX-License-Identifier: GPL-3.0-or-later
//
// bt-ui/src/client.rs is part of Brewtarget, and is copyright the following authors 2026:
//   • The Brewtarget contributors
//
// Brewtarget is free software: you can redistribute it and/or modify it under the terms of the GNU General Public
// License as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later
// version.  See <http://www.gnu.org/licenses/>.

//! Talking to `bt-api`.
//!
//! One client for every platform.  In a browser `reqwest` is a thin wrapper over `fetch`, and on
//! a desktop it opens its own connections; the calls written here are the same either way.
//!
//! The types that come back are `bt_model` and `bt_calc`'s own, so nothing is restated: a column
//! added to a row struct appears here without anything being written twice.

use bt_calc::recipe::Calculated;
use bt_model::recipe::{NewRecipe, Recipe};
use bt_model::stock::Brewed;
use bt_model::tables::*;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

/// Something that went wrong between asking and being answered.
#[derive(Debug, Clone, thiserror::Error)]
pub enum ApiError {
    /// The request never arrived, or the answer never came back.
    #[error("could not reach the server: {0}")]
    Unreachable(String),
    /// The server answered, and the answer was a refusal.
    #[error("{message}")]
    Refused { status: u16, kind: String, message: String },
    /// The answer arrived but was not what this version expects.
    #[error("the server's answer could not be read: {0}")]
    Unreadable(String),
}

impl ApiError {
    /// Whether this is the server saying the thing asked for is not there.
    pub fn is_not_found(&self) -> bool {
        matches!(self, Self::Refused { status: 404, .. })
    }
}

/// A request that never got anywhere, said with the address it was trying.
///
/// `reqwest`'s own message for a URL it cannot parse is "builder error", which says nothing
/// about what was wrong with it.
pub(crate) fn unreachable(url: &str, error: reqwest::Error) -> ApiError {
    ApiError::Unreachable(format!("{error} ({url})"))
}

/// The shape `bt_api::error::ErrorBody` arrives in.
#[derive(Debug, serde::Deserialize)]
struct Refusal {
    kind: String,
    message: String,
}

/// Where the API is when nothing has said otherwise.
///
/// In a browser that is wherever the page came from, because `bt-server` serves both the page
/// and the API.  It has to be asked for and written out in full: `reqwest` builds on `Url`,
/// which cannot parse `/api/hop` without a base, and the failure is an opaque "builder error"
/// rather than anything that points at the cause.
fn default_base() -> String {
    #[cfg(target_arch = "wasm32")]
    {
        web_sys::window()
            .and_then(|window| window.location().origin().ok())
            // A page with no origin is a `file://` one or a sandboxed frame.  There is nothing
            // useful to guess, so this leaves the base empty and lets the first request say so.
            .unwrap_or_default()
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        // Nothing to ask.  `bt-server`'s own default port, so a desktop build pointed at a
        // local server works without being told; anything else passes its own base.
        "http://127.0.0.1:8080".to_owned()
    }
}

/// What an import did.  Mirrors `bt_api::transfer::ImportSummary`.
#[derive(Debug, Clone, serde::Deserialize)]
pub struct Imported {
    /// Which of the three formats the file turned out to be.
    pub format: String,
    pub rows_written: usize,
    pub recipe_ids: Vec<i32>,
}

/// A connection to a Brewtarget server.
#[derive(Debug, Clone)]
pub struct Client {
    /// Where the API is, with no trailing slash.  Always absolute: see [`default_base`].
    base: String,
    http: reqwest::Client,
}

impl Default for Client {
    fn default() -> Self {
        Self::new(default_base())
    }
}

impl Client {
    pub fn new(base: impl Into<String>) -> Self {
        Self { base: base.into().trim_end_matches('/').to_owned(), http: reqwest::Client::new() }
    }

    /// Where the API is.
    pub fn base(&self) -> &str {
        &self.base
    }

    fn url(&self, path: &str) -> String {
        format!("{}/api{path}", self.base)
    }

    /// Say plainly that the base is unusable, rather than letting `reqwest` fail to build a
    /// request and report only that it failed to build a request.
    fn check_base(&self) -> Result<(), ApiError> {
        if self.base.starts_with("http://") || self.base.starts_with("https://") {
            return Ok(());
        }
        Err(ApiError::Unreachable(format!(
            "{:?} is not a usable address for the server; it needs a scheme and a host",
            self.base
        )))
    }

    /// Read the answer, turning a refusal into an error rather than a value.
    async fn read<T: DeserializeOwned>(response: reqwest::Response) -> Result<T, ApiError> {
        let status = response.status();
        let body = response.text().await.map_err(|error| ApiError::Unreadable(error.to_string()))?;
        if !status.is_success() {
            // The server describes what it refused; if it did not, the status is all there is.
            let refusal = serde_json::from_str::<Refusal>(&body).unwrap_or(Refusal {
                kind: "unknown".to_owned(),
                message: crate::t!("client-server-answered", status = status.to_string()),
            });
            return Err(ApiError::Refused { status: status.as_u16(), kind: refusal.kind, message: refusal.message });
        }
        serde_json::from_str(&body).map_err(|error| ApiError::Unreadable(error.to_string()))
    }

    async fn get<T: DeserializeOwned>(&self, path: &str) -> Result<T, ApiError> {
        self.check_base()?;
        let url = self.url(path);
        let response = self.http.get(&url).send().await.map_err(|error| unreachable(&url, error))?;
        Self::read(response).await
    }

    async fn send<B: Serialize, T: DeserializeOwned>(
        &self,
        method: reqwest::Method,
        path: &str,
        body: &B,
    ) -> Result<T, ApiError> {
        self.check_base()?;
        let url = self.url(path);
        let response =
            self.http.request(method, &url).json(body).send().await.map_err(|error| unreachable(&url, error))?;
        Self::read(response).await
    }
}

/// One folder, as the server describes it.
///
/// Mirrors `bt_api::folders::Folder`.  Defined here rather than shared because `bt-api` pulls in
/// `bt-store`, which does not build for a browser.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Folder {
    pub id: i32,
    pub name: String,
    pub path: String,
}

/// Give a table the four calls every table answers.
///
/// The server generates these routes from the schema; this generates the calls to them from the
/// same list, so the two cannot drift apart.
macro_rules! table_calls {
    ($($list:ident, $read:ident, $create:ident, $update:ident, $delete:ident => $row:ty, $table:literal;)+) => {
        impl Client {
            $(
                #[doc = concat!("Every row of `", $table, "`.")]
                pub async fn $list(&self) -> Result<Vec<$row>, ApiError> {
                    self.get(concat!("/", $table)).await
                }

                #[doc = concat!("One row of `", $table, "`, by its key.")]
                pub async fn $read(&self, id: i32) -> Result<$row, ApiError> {
                    self.get(&format!("/{}/{id}", $table)).await
                }

                #[doc = concat!("Store a new row of `", $table, "`, and read back what was stored.")]
                pub async fn $create(&self, row: &$row) -> Result<$row, ApiError> {
                    self.send(reqwest::Method::POST, concat!("/", $table), row).await
                }

                #[doc = concat!("Replace a row of `", $table, "`.")]
                pub async fn $update(&self, id: i32, row: &$row) -> Result<$row, ApiError> {
                    self.send(reqwest::Method::PUT, &format!("/{}/{id}", $table), row).await
                }

                #[doc = concat!("Delete a row of `", $table, "`.")]
                pub async fn $delete(&self, id: i32) -> Result<(), ApiError> {
                    self.check_base()?;
                    let url = self.url(&format!("/{}/{id}", $table));
                    let response =
                        self.http.delete(&url).send().await.map_err(|error| $crate::client::unreachable(&url, error))?;
                    let status = response.status();
                    if status.is_success() {
                        return Ok(());
                    }
                    Err(ApiError::Refused {
                        status: status.as_u16(),
                        kind: "unknown".to_owned(),
                        message: crate::t!("client-server-answered", status = status.to_string()),
                    })
                }
            )+
        }
    };
}

table_calls! {
    fermentables, fermentable, create_fermentable, update_fermentable, delete_fermentable => FermentableRow, "fermentable";
    hops, hop, create_hop, update_hop, delete_hop => HopRow, "hop";
    miscs, misc, create_misc, update_misc, delete_misc => MiscRow, "misc";
    yeasts, yeast, create_yeast, update_yeast, delete_yeast => YeastRow, "yeast";
    waters, water, create_water, update_water, delete_water => WaterRow, "water";
    styles, style, create_style, update_style, delete_style => StyleRow, "style";
    equipments, equipment, create_equipment, update_equipment, delete_equipment => EquipmentRow, "equipment";
    mashes, mash, create_mash, update_mash, delete_mash => MashRow, "mash";
    boils, boil, create_boil, update_boil, delete_boil => BoilRow, "boil";
    fermentations, fermentation, create_fermentation, update_fermentation, delete_fermentation => FermentationRow, "fermentation";
    recipe_rows, recipe_row, create_recipe, update_recipe, delete_recipe => RecipeRow, "recipe";
    brew_logs, brew_log, create_brew_log, update_brew_log, delete_brew_log => BrewLogRow, "brew_log";
}

impl Client {
    /// Read one row of any table, as the columns it holds rather than as a typed struct.
    ///
    /// The editor works this way because it is built from the schema: it is handed a list of
    /// columns and has to show a control for each, which a struct known only at compile time
    /// cannot give it.
    pub async fn row(&self, table: &str, id: i32) -> Result<serde_json::Map<String, Value>, ApiError> {
        self.get(&format!("/{table}/{id}")).await
    }

    /// Store a row of any table, replacing what was there.
    pub async fn put_row(
        &self,
        table: &str,
        id: i32,
        row: &serde_json::Map<String, Value>,
    ) -> Result<serde_json::Map<String, Value>, ApiError> {
        self.send(reqwest::Method::PUT, &format!("/{table}/{id}"), row).await
    }

    /// Store a new row of any table, and read back what was stored -- including the key the
    /// database gave it.
    pub async fn post_row(
        &self,
        table: &str,
        row: &serde_json::Map<String, Value>,
    ) -> Result<serde_json::Map<String, Value>, ApiError> {
        self.send(reqwest::Method::POST, &format!("/{table}"), row).await
    }

    /// Delete a row of any table.
    ///
    /// Soft where the table records it: the row stays so that anything referring to it still
    /// resolves, and stops being listed.  That is the server's decision, not this one's.
    pub async fn delete_row(&self, table: &str, id: i32) -> Result<(), ApiError> {
        self.check_base()?;
        let url = self.url(&format!("/{table}/{id}"));
        let response = self.http.delete(&url).send().await.map_err(|error| unreachable(&url, error))?;
        let status = response.status();
        if status.is_success() {
            return Ok(());
        }
        Err(ApiError::Refused {
            status: status.as_u16(),
            kind: "unknown".to_owned(),
            message: crate::t!("client-server-answered", status = status.to_string()),
        })
    }

    /// Every row of a table, as columns rather than as a typed struct.
    ///
    /// What a picker needs: a list of rows of the table a foreign key names, to choose one of.
    pub async fn rows(&self, table: &str) -> Result<Vec<serde_json::Map<String, Value>>, ApiError> {
        self.get(&format!("/{table}")).await
    }

    /// What the brewer has chosen.
    pub async fn preferences(&self) -> Result<serde_json::Map<String, Value>, ApiError> {
        self.get("/preferences").await
    }

    /// Store what the brewer has chosen.
    /// Change some of what the brewer has chosen, leaving the rest alone.
    ///
    /// The server does the merging.  Reading the lot here, changing one field and sending it
    /// all back would mean two settings changed at once -- the theme from the header and the
    /// language from the options screen, say -- each putting back the other's old value.
    pub async fn amend_preferences(
        &self,
        changes: &serde_json::Map<String, Value>,
    ) -> Result<serde_json::Map<String, Value>, ApiError> {
        self.send(reqwest::Method::PATCH, "/preferences", changes).await
    }

    pub async fn set_preferences(
        &self,
        preferences: &serde_json::Map<String, Value>,
    ) -> Result<serde_json::Map<String, Value>, ApiError> {
        self.send(reqwest::Method::PUT, "/preferences", preferences).await
    }

    /// How many recipes use each row of a table, keyed by that row's id.
    pub async fn usage(&self, table: &str) -> Result<std::collections::BTreeMap<i32, i64>, ApiError> {
        let found: std::collections::BTreeMap<String, i64> = self.get(&format!("/usage/{table}")).await?;
        Ok(found.into_iter().filter_map(|(id, used)| Some((id.parse().ok()?, used))).collect())
    }

    /// What is on hand of every ingredient of one kind.
    pub async fn holdings(&self, kind: &str) -> Result<Vec<serde_json::Map<String, Value>>, ApiError> {
        self.get(&format!("/inventory/{kind}")).await
    }

    /// Read a file and store everything in it.
    ///
    /// The whole file goes in the body: that is what a browser already has after reading one,
    /// and wrapping it in a form buys nothing.  The server works out which of the three formats
    /// it is from the contents rather than the name.
    pub async fn import(&self, document: &str) -> Result<Imported, ApiError> {
        self.check_base()?;
        let url = self.url("/import");
        let response = self
            .http
            .post(&url)
            .header("content-type", "text/plain")
            .body(document.to_owned())
            .send()
            .await
            .map_err(|error| unreachable(&url, error))?;
        Self::read(response).await
    }

    /// Where the whole database can be downloaded from, in one of the three formats.
    ///
    /// An address rather than a request: the browser does the downloading, so it gets a real
    /// file with a name rather than something held in memory.
    pub fn export_url(&self, format: &str) -> String {
        format!("{}?format={format}", self.url("/export"))
    }

    /// Where to fetch one recipe as a file.  A recipe carries what it names and what it adds, so
    /// a file with one in it stands on its own.
    pub fn export_recipe_url(&self, format: &str, recipe: i32) -> String {
        format!("{}?format={format}&recipe={recipe}", self.url("/export"))
    }

    /// A recipe with its additions and the ingredients they name.
    pub async fn recipe(&self, id: i32) -> Result<Recipe, ApiError> {
        self.get(&format!("/recipes/{id}/full")).await
    }

    /// What a recipe works out to, as the server reckons it.
    ///
    /// The same arithmetic is in `bt_calc` and could be run here, and for a recipe being edited
    /// it should be -- that is what makes the figures move as you type.  This is for a recipe
    /// that has not been touched, where asking is cheaper than fetching everything it refers to.
    pub async fn calculated(&self, id: i32) -> Result<Calculated, ApiError> {
        self.get(&format!("/recipes/{id}/calculated")).await
    }

    /// Brew a recipe: start a brew log for it, and take what it uses out of stock.
    ///
    /// What comes back says what could not be taken, which is not a failure: a lot measured in
    /// something other than what the recipe asks for, or a cupboard with less in it than the
    /// recipe needs, is for the brewer to settle.
    pub async fn brew(&self, id: i32) -> Result<Brewed, ApiError> {
        self.send(reqwest::Method::POST, &format!("/recipes/{id}/brew"), &serde_json::Value::Null).await
    }

    /// Write a recipe's brew day instructions from the recipe itself, replacing any it has.
    ///
    /// Not undoable, which is why the Qt application asks before doing it.  The asking is this
    /// interface's job too; by the time this is called the brewer has said yes.
    pub async fn generate_instructions(&self, id: i32) -> Result<Vec<InstructionRow>, ApiError> {
        self.send(reqwest::Method::POST, &format!("/recipes/{id}/instructions/generate"), &serde_json::Value::Null)
            .await
    }

    /// Every folder that things of one kind are filed in, each with its full path.
    pub async fn folders(&self, entity: &str) -> Result<Vec<Folder>, ApiError> {
        self.get(&format!("/folders/{entity}")).await
    }

    /// Make a folder path, or find it if it is already there.
    pub async fn ensure_folder(&self, entity: &str, path: &str) -> Result<Folder, ApiError> {
        self.send(reqwest::Method::POST, &format!("/folders/{entity}"), &serde_json::json!({ "path": path })).await
    }

    /// Copy a recipe, with its ingredients and its brew logs.
    pub async fn copy_recipe(&self, id: i32) -> Result<Recipe, ApiError> {
        self.send(reqwest::Method::POST, &format!("/recipes/{id}/copy"), &serde_json::Value::Null).await
    }

    /// Take a snapshot of a recipe: the previous version it now descends from.
    pub async fn snapshot(&self, id: i32) -> Result<Recipe, ApiError> {
        self.send(reqwest::Method::POST, &format!("/recipes/{id}/snapshot"), &serde_json::Value::Null).await
    }

    /// The older versions a recipe descends from, oldest first.
    pub async fn ancestors(&self, id: i32) -> Result<Vec<RecipeRow>, ApiError> {
        self.get(&format!("/recipes/{id}/ancestors")).await
    }

    /// The snapshots cut from a recipe as newer versions.
    pub async fn descendants(&self, id: i32) -> Result<Vec<RecipeRow>, ApiError> {
        self.get(&format!("/recipes/{id}/descendants")).await
    }

    /// The recipes the list shows, without the snapshots when those are hidden.
    ///
    /// The generated `recipe_rows` returns every row; this is the one that honours the
    /// "show snapshots by default" preference.
    pub async fn recipe_list(&self) -> Result<Vec<RecipeRow>, ApiError> {
        self.get("/recipes").await
    }

    /// Create a recipe, with the boil and fermentation every recipe is assumed to have.
    ///
    /// Not `create_recipe`, which stores a bare `recipe` row: a recipe made that way has no
    /// boil and no fermentation, which the rest of the application assumes are there.
    pub async fn new_recipe(&self, new: &NewRecipe) -> Result<Recipe, ApiError> {
        self.send(reqwest::Method::POST, "/recipes", new).await
    }

    /// Delete a recipe along with its additions, its brew logs and any profile made for it
    /// alone.
    ///
    /// Again not `delete_recipe`, which removes the row and leaves the rest behind.
    pub async fn remove_recipe(&self, id: i32) -> Result<(), ApiError> {
        self.check_base()?;
        let url = self.url(&format!("/recipes/{id}"));
        let response = self.http.delete(&url).send().await.map_err(|error| unreachable(&url, error))?;
        let status = response.status();
        if status.is_success() {
            return Ok(());
        }
        Err(ApiError::Refused {
            status: status.as_u16(),
            kind: "unknown".to_owned(),
            message: crate::t!("client-server-answered", status = status.to_string()),
        })
    }
}

/// Whether this server has accounts at all.
///
/// The same wasm is served by both builds of the server, so the interface asks rather than being
/// compiled one way or the other: a build without the `auth` feature says `false`, and then no
/// login is offered and no account screen exists to reach.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct AuthStatus {
    pub authentication: bool,
    /// Whether a superuser has opened registration; absent on an older server means no.
    #[serde(default)]
    pub registration_open: bool,
}

/// Whether this server still needs its first account.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SetupState {
    pub needed: bool,
}

/// Who is signed in.
///
/// Mirrors `bt_api::auth_api::Me`.  Restated here for the same reason `Folder` is: `bt-api` pulls
/// in `bt-store`, which does not build for a browser.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Me {
    pub id: i64,
    pub username: String,
    pub display_name: String,
    pub email: Option<String>,
    /// `admin`, `user` or `viewer`.
    pub role: String,
    /// Whether this account may change anything.  What the interface greys out; the server
    /// refuses regardless, which is what makes greying it out an affordance rather than a control.
    pub may_write: bool,
    /// Whether there is a picture to fetch, so a page need not find out by asking for one and
    /// being told there is not.
    #[serde(default)]
    pub has_avatar: bool,
    /// Which brewery this account brews in, if any.
    #[serde(default)]
    pub brewery_id: Option<i64>,
    /// Whether this account may manage the server rather than only its own brewery.
    #[serde(default)]
    pub superuser: bool,
}

impl Me {
    pub fn is_admin(&self) -> bool {
        self.role == "admin"
    }
}

impl Client {
    /// Whether this server has accounts.
    pub async fn auth_status(&self) -> Result<AuthStatus, ApiError> {
        self.get("/auth/status").await
    }

    /// Whether this server still needs its first account.
    pub async fn setup_needed(&self) -> Result<SetupState, ApiError> {
        self.get("/auth/setup").await
    }

    /// Make the first account, which is an admin, and be signed in as it.
    pub async fn setup(&self, username: &str, password: &str) -> Result<Me, ApiError> {
        self.send(
            reqwest::Method::POST,
            "/auth/setup",
            &serde_json::json!({
                "username": username,
                "password": password,
            }),
        )
        .await
    }

    /// Who is signed in, or [`ApiError::Refused`] with 401 if nobody is.
    pub async fn me(&self) -> Result<Me, ApiError> {
        self.get("/auth/me").await
    }

    pub async fn login(&self, username: &str, password: &str) -> Result<Me, ApiError> {
        self.send(
            reqwest::Method::POST,
            "/auth/login",
            &serde_json::json!({
                "username": username,
                "password": password,
            }),
        )
        .await
    }

    pub async fn logout(&self) -> Result<(), ApiError> {
        self.send_empty(reqwest::Method::POST, "/auth/logout", &serde_json::json!({})).await
    }

    /// Change one's own name and address.  An empty address clears it.
    pub async fn amend_me(&self, display_name: &str, email: &str) -> Result<Me, ApiError> {
        self.send(
            reqwest::Method::PATCH,
            "/auth/me",
            &serde_json::json!({
                "display_name": display_name,
                "email": email,
            }),
        )
        .await
    }

    /// Change one's own password, which ends every other session this account has.
    pub async fn change_password(&self, current: &str, new: &str) -> Result<(), ApiError> {
        self.send_empty(
            reqwest::Method::POST,
            "/auth/password",
            &serde_json::json!({
                "current": current,
                "new": new,
            }),
        )
        .await
    }

    /// Send something that answers with nothing.
    async fn send_empty<B: Serialize>(&self, method: reqwest::Method, path: &str, body: &B) -> Result<(), ApiError> {
        self.check_base()?;
        let url = self.url(path);
        let response =
            self.http.request(method, &url).json(body).send().await.map_err(|error| unreachable(&url, error))?;
        let status = response.status();
        if status.is_success() {
            return Ok(());
        }
        let body = response.text().await.unwrap_or_default();
        let refusal = serde_json::from_str::<Refusal>(&body).unwrap_or(Refusal {
            kind: "unknown".to_owned(),
            message: crate::t!("client-server-answered", status = status.to_string()),
        });
        Err(ApiError::Refused { status: status.as_u16(), kind: refusal.kind, message: refusal.message })
    }
}

/// One row of the audit log, as an admin reads it.
///
/// Mirrors `bt_api::accounts_api::AuditRecord`.  `session_ref` is not among its fields: the
/// server stores it and never serves it.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct AuditRecord {
    pub id: i64,
    pub at: i64,
    pub actor_id: Option<i64>,
    pub actor_label: Option<String>,
    pub action: String,
    pub outcome: String,
    pub ip: Option<String>,
    pub user_agent: Option<String>,
    pub target_type: Option<String>,
    pub target_id: Option<String>,
    pub detail: Option<String>,
}

/// A page of the log, and how to ask for the one after it.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct AuditPage {
    pub events: Vec<AuditRecord>,
    pub next: Option<i64>,
}

impl Client {
    /// Every account.  Admin only; the server refuses anyone else.
    pub async fn accounts(&self) -> Result<Vec<Me>, ApiError> {
        self.get("/accounts").await
    }

    /// Make an account.  `role` is `admin`, `user` or `viewer`.
    pub async fn create_account(
        &self,
        username: &str,
        password: &str,
        role: &str,
        email: &str,
    ) -> Result<Me, ApiError> {
        self.send(
            reqwest::Method::POST,
            "/accounts",
            &serde_json::json!({
                "username": username,
                "password": password,
                "role": role,
                "email": if email.is_empty() { Value::Null } else { Value::String(email.to_owned()) },
            }),
        )
        .await
    }

    /// Change somebody's role or whether they may sign in.
    pub async fn amend_account(&self, id: i64, role: Option<&str>, status: Option<&str>) -> Result<Me, ApiError> {
        let mut change = serde_json::Map::new();
        if let Some(role) = role {
            change.insert("role".to_owned(), Value::String(role.to_owned()));
        }
        if let Some(status) = status {
            change.insert("status".to_owned(), Value::String(status.to_owned()));
        }
        self.send(reqwest::Method::PATCH, &format!("/accounts/{id}"), &Value::Object(change)).await
    }

    /// Set somebody's password, which ends every session they had.
    pub async fn reset_account_password(&self, id: i64, new: &str) -> Result<(), ApiError> {
        self.send_empty(
            reqwest::Method::POST,
            &format!("/accounts/{id}/password"),
            &serde_json::json!({
                "new": new,
            }),
        )
        .await
    }

    /// Remove an account.  What it did stays in the log.
    pub async fn delete_account(&self, id: i64) -> Result<(), ApiError> {
        self.send_empty(reqwest::Method::DELETE, &format!("/accounts/{id}"), &serde_json::json!({})).await
    }

    /// A page of the audit log, newest first.  `before` is the id of the last row already seen.
    pub async fn audit(&self, before: Option<i64>, limit: i64) -> Result<AuditPage, ApiError> {
        let path = match before {
            Some(before) => format!("/audit?limit={limit}&before={before}"),
            None => format!("/audit?limit={limit}"),
        };
        self.get(&path).await
    }
}

/// How far along this account's library is.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct LibraryStatus {
    /// `none`, `provisioning`, `ready`, `failed` or `deleting`.
    pub status: String,
    pub id: Option<i64>,
    pub brewery: Option<String>,
    pub namespace: Option<String>,
    pub schema_version: Option<i32>,
    pub superuser: bool,
}

/// A brewery, as the server keeps it.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Brewery {
    pub id: i64,
    pub name: String,
    pub namespace: String,
    /// `sqlite`, `postgres` or `mariadb`.
    pub backend: String,
    pub status: String,
    pub schema_version: i32,
    pub created_at: i64,
}

/// A brewery and how many people brew in it.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SeenBrewery {
    pub id: i64,
    pub name: String,
    pub namespace: String,
    pub backend: String,
    pub status: String,
    pub schema_version: i32,
    pub created_at: i64,
    pub members: usize,
}

/// An invitation to brew in a brewery.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Invite {
    pub id: i64,
    pub brewery_id: i64,
    pub role: String,
    pub label: Option<String>,
    pub created_at: i64,
    pub expires_at: i64,
    pub accepted_at: Option<i64>,
    pub accepted_by: Option<i64>,
}

/// A made invitation, with the token that is shown exactly once.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct MadeInvite {
    #[serde(flatten)]
    pub invite: Invite,
    pub token: String,
}

/// What the server-wide settings say.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct LibrarySettings {
    pub registration_open: bool,
}

/// How many rows a restore put back.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Restored {
    pub rows: usize,
}

impl Client {
    /// How this account's library is doing.
    pub async fn library_status(&self) -> Result<LibraryStatus, ApiError> {
        self.get("/library/status").await
    }

    /// Replace this brewery's library with the one in `document`.
    pub async fn restore(&self, document: &str) -> Result<Restored, ApiError> {
        let body = serde_json::from_str::<Value>(document)
            .map_err(|error| ApiError::Unreachable(format!("that file is not a library: {error}")))?;
        self.send(reqwest::Method::POST, "/library/backup", &body).await
    }

    /// Every brewery on the server.  A superuser's screen only.
    pub async fn breweries(&self) -> Result<Vec<SeenBrewery>, ApiError> {
        self.get("/breweries").await
    }

    /// Make a brewery with its first admin.
    pub async fn create_brewery(
        &self,
        name: &str,
        admin_username: &str,
        admin_password: &str,
    ) -> Result<Brewery, ApiError> {
        self.send(
            reqwest::Method::POST,
            "/breweries",
            &serde_json::json!({
                "name": name,
                "admin_username": admin_username,
                "admin_password": admin_password,
            }),
        )
        .await
    }

    /// Remove a brewery, its library and its invitations.
    pub async fn delete_brewery(&self, id: i64) -> Result<(), ApiError> {
        self.send_empty(reqwest::Method::DELETE, &format!("/breweries/{id}"), &serde_json::json!({})).await
    }

    /// The invitations to one brewery that have not been revoked.
    pub async fn invites(&self, id: i64) -> Result<Vec<Invite>, ApiError> {
        self.get(&format!("/breweries/{id}/invites")).await
    }

    /// Make an invitation and get its token once.
    pub async fn make_invite(
        &self,
        id: i64,
        role: &str,
        label: &str,
        days: Option<i64>,
    ) -> Result<MadeInvite, ApiError> {
        self.send(
            reqwest::Method::POST,
            &format!("/breweries/{id}/invites"),
            &serde_json::json!({
                "role": role,
                "label": if label.is_empty() { Value::Null } else { Value::String(label.to_owned()) },
                "days": days,
            }),
        )
        .await
    }

    /// Revoke an invitation that has not been used.
    pub async fn revoke_invite(&self, id: i64, invite: i64) -> Result<(), ApiError> {
        self.send_empty(reqwest::Method::DELETE, &format!("/breweries/{id}/invites/{invite}"), &serde_json::json!({}))
            .await
    }

    /// The server-wide settings a superuser may change.
    pub async fn library_settings(&self) -> Result<LibrarySettings, ApiError> {
        self.get("/settings").await
    }

    /// Open or close registration from the sign-in page.
    pub async fn set_library_settings(&self, registration_open: bool) -> Result<LibrarySettings, ApiError> {
        self.send(reqwest::Method::PUT, "/settings", &serde_json::json!({ "registration_open": registration_open }))
            .await
    }

    /// Make a brewery from the sign-in page, when a superuser has left registration open.
    pub async fn register(
        &self,
        brewery: &str,
        username: &str,
        password: &str,
        with_default_content: bool,
    ) -> Result<Me, ApiError> {
        self.send(
            reqwest::Method::POST,
            "/auth/register",
            &serde_json::json!({
                "brewery": brewery,
                "username": username,
                "password": password,
                "with_default_content": with_default_content,
            }),
        )
        .await
    }

    /// Accept an invitation: make an account and sign in as it.
    pub async fn accept_invite(&self, token: &str, username: &str, password: &str) -> Result<Me, ApiError> {
        self.send(
            reqwest::Method::POST,
            "/auth/invite",
            &serde_json::json!({
                "token": token,
                "username": username,
                "password": password,
            }),
        )
        .await
    }
}

/// What an uploaded picture came to.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct StoredAvatar {
    pub width: i32,
    pub height: i32,
    pub sha256: String,
}

impl Client {
    /// Where an account's picture is fetched from.
    ///
    /// An address rather than the bytes, because this is what goes in an `img` tag and the
    /// browser is better at fetching pictures than we are.
    pub fn avatar_url(&self, id: i64) -> String {
        format!("{}/api/accounts/{id}/avatar", self.base)
    }

    /// Put up a new picture.  The bytes are the body: there is one field, and an envelope around
    /// one field is a parser to trust for nothing in return.
    pub async fn set_avatar(&self, bytes: Vec<u8>, content_type: &str) -> Result<StoredAvatar, ApiError> {
        self.check_base()?;
        let url = self.url("/auth/avatar");
        let response = self
            .http
            .put(&url)
            .header("content-type", content_type.to_owned())
            .body(bytes)
            .send()
            .await
            .map_err(|error| unreachable(&url, error))?;
        Self::read(response).await
    }

    /// Take the picture down.
    pub async fn clear_avatar(&self) -> Result<(), ApiError> {
        self.send_empty(reqwest::Method::DELETE, "/auth/avatar", &serde_json::json!({})).await
    }
}
