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
    /// Where the brewing data lives, or `None` if nobody has said yet.
    ///
    /// An option rather than a default, because "nobody has said" is a state this server has to
    /// be able to be in: it is what separates starting up and serving a setup page from opening
    /// a database.
    pub database_url: Option<String>,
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
    /// The role that may create and drop namespaces, used only by provisioning.
    ///
    /// Absent means provisioning uses `database_url` and the server warns that the split is not
    /// in force.
    pub provision_database_url: Option<String>,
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

impl Config {
    /// Read the configuration: the command line, then the environment, then the file, then
    /// what the code would do anyway.
    ///
    /// `config_directory` is `--config`, and it settles where the file is looked for and where
    /// anything this server writes goes.  Somebody typing it is being more specific than an
    /// environment that was set up for them, so it wins.
    pub fn from_environment(config_directory: Option<&std::path::Path>) -> Self {
        let read = |directory| bt_config::Config::resolve_at(directory, &|name| std::env::var(name).ok());
        let loaded = read(config_directory).unwrap_or_else(|error| {
            // A file that cannot be read is not a reason to start with made-up settings, but it
            // is also not worth dying over before anything is logged.
            tracing::error!(%error, "could not read the configuration file; using the environment alone");
            bt_config::Config::resolve(&|_| None).expect("the defaults")
        });
        let settings = loaded.settings();
        Config {
            database_url: settings.database_url.clone(),
            data_directory: settings.data_directory.clone(),
            state_directory: settings.state_directory.clone(),
            assets_directory: settings.assets_directory.clone(),
            bind: settings.bind,
            port: settings.port,
            load_default_content: settings.load_default_content,
            auth_database_url: settings.auth_database_url.clone(),
            provision_database_url: settings.provision_database_url.clone(),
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
