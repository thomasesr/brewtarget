// SPDX-License-Identifier: GPL-3.0-or-later
//
// bt-server/src/config.rs is part of Brewtarget, and is copyright the following authors 2026:
//   • The Brewtarget contributors
//
// Brewtarget is free software: you can redistribute it and/or modify it under the terms of the GNU General Public
// License as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later
// version.  See <http://www.gnu.org/licenses/>.

//! Where the server gets its settings.
//!
//! All from the environment, with defaults that are safe rather than convenient.

use std::net::{IpAddr, Ipv4Addr};
use std::path::PathBuf;

/// How the server is configured.
#[derive(Debug, Clone)]
pub struct Config {
    /// Where the brewing data lives.
    pub database_url: String,
    /// Where the files that ship with the application are.  Read, never written -- in a
    /// container this is part of the image.
    pub data_directory: PathBuf,
    /// Where what the brewer has chosen is kept.  Written, so it is somewhere that outlives
    /// the image: beside the database by default.
    pub state_directory: PathBuf,
    /// Where the built frontend is.
    pub assets_directory: PathBuf,
    pub bind: IpAddr,
    pub port: u16,
    /// Whether to seed an empty database with the content that ships with the application.
    pub load_default_content: bool,
    /// Where accounts, sessions and the audit log live.
    ///
    /// Its own database, never the brewing one: that is what keeps a brewing file a pristine
    /// Brewtarget file the C++ desktop application still opens.  Ignored by a build without the
    /// `auth` feature, which has none of those things.
    pub auth_database_url: String,
    /// Whether the session cookie may travel over plain HTTP.  Local development only.
    pub dev_insecure: bool,
    /// How long a row of the audit log is kept.
    ///
    /// A year by default rather than for ever: the log records addresses, which are personal
    /// data in most of the places this will run.
    pub audit_retain_days: i64,
    /// Whether `X-Forwarded-For` is believed.  Only true when a proxy you control is the only
    /// way in: the rate limiter counts failures by address.
    pub trust_proxy: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            database_url: "sqlite://brewtarget.sqlite".to_owned(),
            data_directory: PathBuf::from("data"),
            state_directory: PathBuf::from("."),
            // Where the Docker image puts the built interface.  Building it here instead
            // leaves it under `rust/target/dx/bt-web/<profile>/web/public`, which is what
            // `BT_ASSETS_DIR` is for.
            assets_directory: PathBuf::from("assets"),
            // Loopback, deliberately.  Stage 1 has no authentication at all, so anything that can
            // reach the port has full control of the database -- see PLAN.md §3.3 and the
            // security posture in CLAUDE.md.  Binding anywhere else has to be asked for.
            bind: IpAddr::V4(Ipv4Addr::LOCALHOST),
            port: 8080,
            load_default_content: true,
            auth_database_url: "sqlite://auth.sqlite".to_owned(),
            dev_insecure: false,
            audit_retain_days: 365,
            trust_proxy: false,
        }
    }
}

/// A switch that is off unless it is turned on, and only `1`, `true` or `yes` turn it on.
///
/// Spelled out rather than "anything but empty", because `BT_DEV_INSECURE=0` meaning *on* is the
/// kind of surprise that ends with a session cookie sent in the clear.
fn flag(name: &str) -> bool {
    match std::env::var(name) {
        Ok(value) => {
            let value = value.trim().to_ascii_lowercase();
            value == "1" || value == "true" || value == "yes"
        }
        Err(_) => false,
    }
}

impl Config {
    /// Read the configuration from the environment.
    pub fn from_environment() -> Self {
        let default = Self::default();
        Self {
            database_url: std::env::var("BT_DB_URL").unwrap_or(default.database_url),
            data_directory: std::env::var("BT_DATA_DIR").map(PathBuf::from).unwrap_or(default.data_directory),
            state_directory: std::env::var("BT_STATE_DIR").map(PathBuf::from).unwrap_or(default.state_directory),
            assets_directory: std::env::var("BT_ASSETS_DIR").map(PathBuf::from).unwrap_or(default.assets_directory),
            bind: std::env::var("BT_BIND").ok().and_then(|value| value.parse().ok()).unwrap_or(default.bind),
            port: std::env::var("BT_PORT").ok().and_then(|value| value.parse().ok()).unwrap_or(default.port),
            load_default_content: std::env::var("BT_LOAD_DEFAULT_CONTENT")
                .map(|value| value != "0" && !value.eq_ignore_ascii_case("false"))
                .unwrap_or(default.load_default_content),
            auth_database_url: std::env::var("BT_AUTH_DB_URL").unwrap_or(default.auth_database_url),
            dev_insecure: flag("BT_DEV_INSECURE"),
            audit_retain_days: std::env::var("BT_AUDIT_RETAIN_DAYS")
                .ok()
                .and_then(|value| value.parse().ok())
                .filter(|days| *days >= 1)
                .unwrap_or(default.audit_retain_days),
            trust_proxy: flag("BT_TRUST_PROXY"),
        }
    }

    /// Whether the server will answer to anything beyond this machine.
    pub fn is_exposed(&self) -> bool {
        !self.bind.is_loopback()
    }
}
