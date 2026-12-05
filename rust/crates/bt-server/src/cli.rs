// SPDX-License-Identifier: GPL-3.0-or-later
//
// bt-server/src/cli.rs is part of Brewtarget, and is copyright the following authors 2026:
//   • The Brewtarget contributors
//
// Brewtarget is free software: you can redistribute it and/or modify it under the terms of the GNU General Public
// License as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later
// version.  See <http://www.gnu.org/licenses/>.

//! What the command line says.
//!
//! Hand-written: a handful of flags is less to keep up to date than a parser dependency for the
//! rest of the project's life.  If the command line grows a grammar, that calculation changes.

use std::path::PathBuf;

/// What a brewer can say when starting the server.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Arguments {
    /// Where everything this server writes lives: the configuration file, the accounts, and any
    /// SQLite database it is asked to make.
    ///
    /// Wins over `BT_STATE_DIR`, because somebody typing it is being more specific than an
    /// environment that was set up for them.
    pub config_directory: Option<PathBuf>,
}

/// What to do instead of starting.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Instead {
    Usage,
    Version,
    /// Ask a running server whether it is alive, for a container healthcheck.
    Healthcheck,
    /// Said wrong, and what was wrong with it.
    Unreadable(String),
}

pub const USAGE: &str = "\
brewtarget — a server for brewing recipes

USAGE:
    bt-server [--config <directory>]

OPTIONS:
    -c, --config <directory>   Where everything this server writes lives: its configuration
                               file, its accounts, and any SQLite database it is asked to
                               make.  Overrides BT_STATE_DIR.  A container usually mounts a
                               volume here, for example --config /config.
    -h, --help                 Print this and stop.
    -V, --version              Print the version and stop.
    --healthcheck              Ask a running server whether it is alive and stop.  For a
                               container healthcheck, which a distroless image has no shell
                               or `wget` to write.

Everything else is an environment variable or a line in the configuration file; a variable
always wins over the file.  A server told nothing at all starts anyway and asks in a browser.
";

/// Read the arguments, or say what to do instead of starting.
pub fn parse<I: IntoIterator<Item = String>>(arguments: I) -> Result<Arguments, Instead> {
    let mut parsed = Arguments::default();
    let mut rest = arguments.into_iter().skip(1);

    while let Some(argument) = rest.next() {
        match argument.as_str() {
            "-h" | "--help" => return Err(Instead::Usage),
            "-V" | "--version" => return Err(Instead::Version),
            "--healthcheck" => return Err(Instead::Healthcheck),
            "-c" | "--config" => match rest.next() {
                Some(directory) => parsed.config_directory = Some(PathBuf::from(directory)),
                None => return Err(Instead::Unreadable(format!("{argument} wants a directory after it"))),
            },
            // `--config=/config`, which is how a `docker run` line usually writes it.
            other if other.starts_with("--config=") => {
                let directory = other.trim_start_matches("--config=");
                if directory.is_empty() {
                    return Err(Instead::Unreadable("--config wants a directory after it".to_owned()));
                }
                parsed.config_directory = Some(PathBuf::from(directory));
            }
            other => {
                // Refused rather than ignored.  An argument that is quietly dropped is a server
                // doing something other than what it was told, and the person who typed it has
                // no way to find out.
                return Err(Instead::Unreadable(format!("{other:?} is not something this server understands")));
            }
        }
    }
    Ok(parsed)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(words: &[&str]) -> Result<Arguments, Instead> {
        parse(std::iter::once("bt-server".to_owned()).chain(words.iter().map(|w| (*w).to_owned())))
    }

    #[test]
    fn saying_nothing_is_allowed() {
        assert_eq!(said(&[]), Ok(Arguments::default()));
    }

    #[test]
    fn the_config_directory_can_be_said_three_ways() {
        let expected = Ok(Arguments { config_directory: Some(PathBuf::from("/config")) });
        assert_eq!(said(&["--config", "/config"]), expected);
        assert_eq!(said(&["--config=/config"]), expected);
        assert_eq!(said(&["-c", "/config"]), expected);
    }

    #[test]
    fn asking_for_help_is_not_starting() {
        assert_eq!(said(&["--help"]), Err(Instead::Usage));
        assert_eq!(said(&["-V"]), Err(Instead::Version));
        assert_eq!(said(&["--healthcheck"]), Err(Instead::Healthcheck));
    }

    #[test]
    fn what_is_not_understood_is_refused_rather_than_ignored() {
        // An argument quietly dropped is a server doing something other than what it was told,
        // and the person who typed it has no way to find out.
        assert!(matches!(said(&["--databse-url", "oops"]), Err(Instead::Unreadable(_))));
        assert!(matches!(said(&["/config"]), Err(Instead::Unreadable(_))));
        assert!(matches!(said(&["--config"]), Err(Instead::Unreadable(_))));
        assert!(matches!(said(&["--config="]), Err(Instead::Unreadable(_))));
    }
}
