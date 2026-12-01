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

use std::net::IpAddr;
use std::path::PathBuf;

/// How the server is configured.
/// What this server was told, in the shape the rest of this binary wants it.
///
/// A thin reading of [`bt_config::Settings`], which is where the precedence lives: the
/// environment, then `brewtarget.toml` in the state directory, then what the code would do
/// anyway.  Kept as its own type because the binary wants a `database_url` it can use rather
/// than one it has to keep asking about -- see [`Config::from_environment`].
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

/// What a server falls back to when nothing has said where its data is.
///
/// Phase 11 step 2 replaces this with a server that starts unconfigured and serves a setup page.
/// Until then, this keeps the behaviour this binary has always had.
const HISTORICAL_DEFAULT: &str = "sqlite://brewtarget.sqlite";

impl Config {
    /// Read the configuration: environment, then file, then default.
    pub fn from_environment() -> Self {
        let loaded = bt_config::Config::load().unwrap_or_else(|error| {
            // A file that cannot be read is not a reason to start with made-up settings, but it
            // is also not worth dying over before anything is logged.
            tracing::error!(%error, "could not read the configuration file; using the environment alone");
            bt_config::Config::resolve(&|name| std::env::var(name).ok()).expect("the environment alone")
        });
        let settings = loaded.settings();
        Config {
            database_url: settings.database_url.clone().unwrap_or_else(|| HISTORICAL_DEFAULT.to_owned()),
            data_directory: settings.data_directory.clone(),
            state_directory: settings.state_directory.clone(),
            assets_directory: settings.assets_directory.clone(),
            bind: settings.bind,
            port: settings.port,
            load_default_content: settings.load_default_content,
            auth_database_url: settings.auth_database_url.clone(),
            dev_insecure: settings.dev_insecure,
            audit_retain_days: settings.audit_retain_days,
            trust_proxy: settings.trust_proxy,
        }
    }

    /// Whether the server will answer to anything beyond this machine.
    pub fn is_exposed(&self) -> bool {
        !self.bind.is_loopback()
    }
}
