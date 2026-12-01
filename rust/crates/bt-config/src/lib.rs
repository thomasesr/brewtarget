// SPDX-License-Identifier: GPL-3.0-or-later
//
// bt-config/src/lib.rs is part of Brewtarget, and is copyright the following authors 2026:
//   • The Brewtarget contributors
//
// Brewtarget is free software: you can redistribute it and/or modify it under the terms of the GNU General Public
// License as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later
// version.
//
// Brewtarget is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the implied
// warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the GNU General Public License for more
// details.
//
// You should have received a copy of the GNU General Public License along with this program.  If not, see
// <http://www.gnu.org/licenses/>.

//! What the server was told, and where it was told it.
//!
//! Three places, in this order: the **environment**, then a **file**, then what the code would
//! do if nobody said anything. An environment variable always wins, so a container stays exactly
//! as declarative as it has always been and nothing written from a screen can quietly override a
//! deployment.
//!
//! Which also settles what may be written back. A brewer configuring a server through its own
//! setup page is answering questions the environment did not, so the file records those and only
//! those -- writing down a value that came from the environment would produce a file that lies
//! about what the server is doing the moment that variable changes.

#![forbid(unsafe_code)]

use std::collections::BTreeSet;
use std::net::{IpAddr, Ipv4Addr};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// What the file is called, inside the state directory.
pub const FILE_NAME: &str = "brewtarget.toml";

#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("{path}: {source}")]
    Unreadable { path: String, source: std::io::Error },
    #[error("{path} is not valid TOML: {source}")]
    Unparsable { path: String, source: toml::de::Error },
    #[error("could not write {path}: {source}")]
    Unwritable { path: String, source: std::io::Error },
}

/// The file's shape.  Every section is optional, and so is every value in it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileConfig {
    #[serde(default, skip_serializing_if = "Database::is_empty")]
    pub database: Database,
    #[serde(default, skip_serializing_if = "Server::is_empty")]
    pub server: Server,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Database {
    /// Where the brewing data lives.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    /// Where accounts, sessions and the audit log live.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auth_url: Option<String>,
    /// The role that may create and drop namespaces, used only by provisioning.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provision_url: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Server {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bind: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
}

impl Database {
    fn is_empty(&self) -> bool {
        *self == Database::default()
    }
}

impl Server {
    fn is_empty(&self) -> bool {
        *self == Server::default()
    }
}

/// Everything the server needs to know, resolved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    /// Where the brewing data lives, or `None` if nobody has said yet.
    ///
    /// An option rather than a default, because "nobody has said" is a state the server has to
    /// be able to be in: it is what makes the difference between starting up and serving a
    /// setup page.
    pub database_url: Option<String>,
    pub auth_database_url: String,
    pub provision_database_url: Option<String>,
    pub data_directory: PathBuf,
    pub state_directory: PathBuf,
    pub assets_directory: PathBuf,
    pub bind: IpAddr,
    pub port: u16,
    pub load_default_content: bool,
    pub dev_insecure: bool,
    pub trust_proxy: bool,
    pub audit_retain_days: i64,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            database_url: None,
            auth_database_url: "sqlite://auth.sqlite".to_owned(),
            provision_database_url: None,
            data_directory: PathBuf::from("data"),
            state_directory: PathBuf::from("."),
            assets_directory: PathBuf::from("assets"),
            // Loopback, deliberately.  Reaching this server from elsewhere is a thing to ask
            // for rather than a thing to discover.
            bind: IpAddr::V4(Ipv4Addr::LOCALHOST),
            port: 8080,
            load_default_content: true,
            dev_insecure: false,
            trust_proxy: false,
            audit_retain_days: 365,
        }
    }
}

/// Where a setting came from, which is what decides whether it may be written down.
#[derive(Debug, Clone)]
pub struct Config {
    settings: Settings,
    /// What the file said, and what a setup page has since added to it.
    file: FileConfig,
    /// Environment variable names that were set.  These are never written to the file.
    from_env: BTreeSet<&'static str>,
    path: PathBuf,
}

/// Where an environment variable is read from.
///
/// A parameter rather than a call to `std::env`, because the environment is one thing shared by
/// every test in a process and a test that sets a variable is a test that breaks whichever other
/// test happens to be running at the time.
pub type Environment<'a> = &'a dyn Fn(&str) -> Option<String>;

impl Config {
    /// Read the environment, then the file, then fall back to what the code would do anyway.
    pub fn load() -> Result<Self, ConfigError> {
        Self::resolve(&|name| std::env::var(name).ok())
    }

    /// As [`Config::load`], but for a state directory the caller already knows.
    ///
    /// The server resolved where things are written when it started; a request that wants to
    /// write the configuration should use that rather than asking the environment again, which
    /// is how a file ends up next to whatever the working directory happened to be.
    pub fn load_at(state_directory: &Path) -> Result<Self, ConfigError> {
        Self::resolve_at(Some(state_directory), &|name| std::env::var(name).ok())
    }

    /// As [`Config::load`], against a given environment.
    pub fn resolve(environment: Environment<'_>) -> Result<Self, ConfigError> {
        Self::resolve_at(None, environment)
    }

    /// The whole of it: where the file is, and what the environment says.
    pub fn resolve_at(state_directory: Option<&Path>, environment: Environment<'_>) -> Result<Self, ConfigError> {
        let mut from_env = BTreeSet::new();
        let mut took = |name: &'static str| -> Option<String> {
            let value = environment(name);
            if value.is_some() {
                from_env.insert(name);
            }
            value
        };

        // The state directory first, because the file lives in it and cannot say where it is.
        let defaults = Settings::default();
        let from_environment = took("BT_STATE_DIR").map(PathBuf::from);
        let state_directory = state_directory
            .map(Path::to_path_buf)
            .or(from_environment)
            .unwrap_or_else(|| defaults.state_directory.clone());
        let path = state_directory.join(FILE_NAME);
        let file = read_file(&path)?;

        let settings = Settings {
            database_url: took("BT_DB_URL").or_else(|| file.database.url.clone()),
            // Beside the state directory rather than wherever the process happened to be
            // started.  A relative default means a server launched from a different directory
            // silently finds a different, empty set of accounts, which reads as "everybody's
            // account vanished" and is a miserable thing to work out.
            auth_database_url: took("BT_AUTH_DB_URL")
                .or_else(|| file.database.auth_url.clone())
                .unwrap_or_else(|| default_auth_url(&state_directory)),
            provision_database_url: took("BT_PROVISION_DB_URL").or_else(|| file.database.provision_url.clone()),
            data_directory: took("BT_DATA_DIR").map(PathBuf::from).unwrap_or(defaults.data_directory),
            state_directory,
            assets_directory: took("BT_ASSETS_DIR").map(PathBuf::from).unwrap_or(defaults.assets_directory),
            bind: took("BT_BIND")
                .or_else(|| file.server.bind.clone())
                .and_then(|value| value.parse().ok())
                .unwrap_or(defaults.bind),
            port: took("BT_PORT").and_then(|value| value.parse().ok()).or(file.server.port).unwrap_or(defaults.port),
            load_default_content: took("BT_LOAD_DEFAULT_CONTENT")
                .map(|value| !off(&value))
                .unwrap_or(defaults.load_default_content),
            dev_insecure: took("BT_DEV_INSECURE").map(|value| on(&value)).unwrap_or(defaults.dev_insecure),
            trust_proxy: took("BT_TRUST_PROXY").map(|value| on(&value)).unwrap_or(defaults.trust_proxy),
            audit_retain_days: took("BT_AUDIT_RETAIN_DAYS")
                .and_then(|value| value.parse().ok())
                .filter(|days| *days >= 1)
                .unwrap_or(defaults.audit_retain_days),
        };

        Ok(Config { settings, file, from_env, path })
    }

    pub fn settings(&self) -> &Settings {
        &self.settings
    }

    /// Where the file is, whether or not there is one.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Whether this server has been told where its brewing data is.
    pub fn is_configured(&self) -> bool {
        self.settings.database_url.is_some()
    }

    /// Whether the environment settled this, and the file therefore must not claim to.
    pub fn is_from_environment(&self, variable: &str) -> bool {
        self.from_env.contains(variable)
    }
}

/// A switch that is on only when it says so.
///
/// Spelled out rather than "anything but empty", because `BT_DEV_INSECURE=0` meaning *on* is the
/// kind of surprise that ends with a session cookie sent in the clear.
fn on(value: &str) -> bool {
    let value = value.trim().to_ascii_lowercase();
    value == "1" || value == "true" || value == "yes"
}

fn off(value: &str) -> bool {
    let value = value.trim().to_ascii_lowercase();
    value == "0" || value == "false" || value == "no"
}

fn read_file(path: &Path) -> Result<FileConfig, ConfigError> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        // No file is not a problem; it is the ordinary state of a server configured by its
        // environment, and of one that has not been configured at all.
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(FileConfig::default()),
        Err(source) => return Err(ConfigError::Unreadable { path: path.display().to_string(), source }),
    };
    toml::from_str(&text).map_err(|source| ConfigError::Unparsable { path: path.display().to_string(), source })
}

impl Config {
    /// Record where the brewing data is.
    ///
    /// Takes effect at once, and is written down only if the environment was silent about it.
    pub fn set_database_url(&mut self, url: impl Into<String>) {
        let url = url.into();
        self.settings.database_url = Some(url.clone());
        if !self.is_from_environment("BT_DB_URL") {
            self.file.database.url = Some(url);
        }
    }

    pub fn set_auth_database_url(&mut self, url: impl Into<String>) {
        let url = url.into();
        self.settings.auth_database_url = url.clone();
        if !self.is_from_environment("BT_AUTH_DB_URL") {
            self.file.database.auth_url = Some(url);
        }
    }

    pub fn set_provision_database_url(&mut self, url: Option<String>) {
        self.settings.provision_database_url = url.clone();
        if !self.is_from_environment("BT_PROVISION_DB_URL") {
            self.file.database.provision_url = url;
        }
    }

    /// Write down everything the environment did not already settle.
    ///
    /// Writing a value that came from the environment would produce a file that lies about what
    /// the server is doing the moment that variable changes, so those are left out -- and the
    /// setting is still in force, it simply came from somewhere that does not need recording.
    pub fn save(&self) -> Result<(), ConfigError> {
        // Nothing worth keeping is not a file worth writing.
        if self.file == FileConfig::default() {
            return Ok(());
        }
        let text = toml::to_string_pretty(&self.file).map_err(|error| ConfigError::Unwritable {
            path: self.path.display().to_string(),
            source: std::io::Error::other(error.to_string()),
        })?;
        let preamble = "# Written by Brewtarget's setup page.  An environment variable always wins over\n\
                        # anything in here, so a value given by one is deliberately not recorded.\n\n";

        if let Some(directory) = self.path.parent()
            && !directory.as_os_str().is_empty()
        {
            std::fs::create_dir_all(directory)
                .map_err(|source| ConfigError::Unwritable { path: directory.display().to_string(), source })?;
        }
        std::fs::write(&self.path, format!("{preamble}{text}"))
            .map_err(|source| ConfigError::Unwritable { path: self.path.display().to_string(), source })
    }

    /// What would be written, for a test or for showing somebody before it is.
    pub fn as_file(&self) -> &FileConfig {
        &self.file
    }
}

/// Where accounts live when nobody has said: beside everything else that gets written.
fn default_auth_url(state_directory: &Path) -> String {
    let path = state_directory.join("auth.sqlite");
    format!("sqlite://{}", path.display())
}
