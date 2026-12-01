// SPDX-License-Identifier: GPL-3.0-or-later
//
// bt-config/tests/precedence.rs is part of Brewtarget, and is copyright the following authors 2026:
//   • The Brewtarget contributors
//
// Brewtarget is free software: you can redistribute it and/or modify it under the terms of the GNU General Public
// License as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later
// version.  See <http://www.gnu.org/licenses/>.

//! Environment, then file, then default -- and what may be written down.
//!
//! The environment is faked rather than set. One environment is shared by every test in a
//! process, so a test that sets a variable is a test that breaks whichever other test happens to
//! be running at the time.

use std::collections::BTreeMap;

use bt_config::Config;

/// A state directory of this test's own, with `brewtarget.toml` in it or without.
fn somewhere(label: &str, file: Option<&str>) -> std::path::PathBuf {
    let directory = std::env::temp_dir().join(format!("bt-config-{label}"));
    let _ = std::fs::remove_dir_all(&directory);
    std::fs::create_dir_all(&directory).expect("a state directory");
    if let Some(contents) = file {
        std::fs::write(directory.join(bt_config::FILE_NAME), contents).expect("write the file");
    }
    directory
}

/// Read a configuration against a pretend environment.
fn load(environment: &[(&str, &str)]) -> Config {
    let map: BTreeMap<String, String> =
        environment.iter().map(|(name, value)| ((*name).to_owned(), (*value).to_owned())).collect();
    Config::resolve(&|name| map.get(name).cloned()).expect("resolve")
}

#[test]
fn nobody_having_said_anything_is_a_state_of_its_own() {
    let state = somewhere("unsaid", None);
    let config = load(&[("BT_STATE_DIR", state.to_str().unwrap())]);

    // Not a default database: the absence is the point, and is what a setup page exists for.
    assert_eq!(config.settings().database_url, None);
    assert!(!config.is_configured());
    // Everything else still has an answer.
    assert_eq!(config.settings().port, 8080);
    assert!(config.settings().bind.is_loopback(), "reaching it from elsewhere is asked for");
}

#[test]
fn the_file_is_read_when_the_environment_is_silent() {
    let state = somewhere(
        "file",
        Some(
            r#"
            [database]
            url = "postgres://brewtarget@db/brewtarget"
            auth_url = "sqlite:///data/auth.sqlite"
            [server]
            bind = "0.0.0.0"
            port = 9000
            "#,
        ),
    );
    let config = load(&[("BT_STATE_DIR", state.to_str().unwrap())]);

    assert_eq!(config.settings().database_url.as_deref(), Some("postgres://brewtarget@db/brewtarget"));
    assert_eq!(config.settings().auth_database_url, "sqlite:///data/auth.sqlite");
    assert_eq!(config.settings().bind.to_string(), "0.0.0.0");
    assert_eq!(config.settings().port, 9000);
    assert!(config.is_configured());
}

#[test]
fn the_environment_beats_the_file() {
    let state =
        somewhere("beats", Some("[database]\nurl = \"sqlite://from-the-file.sqlite\"\n[server]\nport = 9000\n"));
    let config =
        load(&[("BT_STATE_DIR", state.to_str().unwrap()), ("BT_DB_URL", "sqlite://from-the-environment.sqlite")]);

    assert_eq!(config.settings().database_url.as_deref(), Some("sqlite://from-the-environment.sqlite"));
    // And what the environment did not say still comes from the file.
    assert_eq!(config.settings().port, 9000);
}

#[test]
fn what_the_environment_said_is_not_written_down() {
    let state = somewhere("writing", None);
    let mut config =
        load(&[("BT_STATE_DIR", state.to_str().unwrap()), ("BT_AUTH_DB_URL", "sqlite:///data/auth.sqlite")]);

    config.set_database_url("postgres://brewtarget@db/brewtarget");
    config.set_auth_database_url("sqlite://somewhere-else.sqlite");

    // Both are in force...
    assert_eq!(config.settings().database_url.as_deref(), Some("postgres://brewtarget@db/brewtarget"));
    assert_eq!(config.settings().auth_database_url, "sqlite://somewhere-else.sqlite");
    // ...and only the one the environment was silent about is recorded.  Writing the other
    // would make a file that lies the moment that variable changes.
    assert_eq!(config.as_file().database.url.as_deref(), Some("postgres://brewtarget@db/brewtarget"));
    assert_eq!(config.as_file().database.auth_url, None);

    config.save().expect("save");
    let written = std::fs::read_to_string(config.path()).expect("read it back");
    assert!(written.contains("postgres://brewtarget@db/brewtarget"), "{written}");
    assert!(!written.contains("somewhere-else"), "{written}");
}

#[test]
fn what_was_written_is_what_is_read_next_time() {
    let state = somewhere("round-trip", None);
    let mut config = load(&[("BT_STATE_DIR", state.to_str().unwrap())]);
    config.set_database_url("sqlite:///data/brewtarget.sqlite");
    config.save().expect("save");

    let again = load(&[("BT_STATE_DIR", state.to_str().unwrap())]);
    assert_eq!(again.settings().database_url.as_deref(), Some("sqlite:///data/brewtarget.sqlite"));
    assert!(again.is_configured());
}

#[test]
fn a_file_with_nothing_in_it_is_not_written() {
    let state = somewhere("empty", None);
    let config = load(&[("BT_STATE_DIR", state.to_str().unwrap())]);
    config.save().expect("save");
    assert!(!config.path().exists(), "nothing worth keeping is not a file worth writing");
}

#[test]
fn a_switch_is_on_only_when_it_says_so() {
    let state = somewhere("switch", None);
    let here = state.to_str().unwrap();
    // The surprise worth refusing: `BT_DEV_INSECURE=0` meaning on.
    for value in ["0", "false", "no", "", "nonsense"] {
        let config = load(&[("BT_STATE_DIR", here), ("BT_DEV_INSECURE", value)]);
        assert!(!config.settings().dev_insecure, "{value:?} turned it on");
    }
    for value in ["1", "true", "yes", "TRUE", " yes "] {
        let config = load(&[("BT_STATE_DIR", here), ("BT_DEV_INSECURE", value)]);
        assert!(config.settings().dev_insecure, "{value:?} did not turn it on");
    }
}

#[test]
fn a_file_that_is_not_toml_is_said_so_rather_than_ignored() {
    let state = somewhere("broken", Some("[database\nurl = oops"));
    let map: BTreeMap<String, String> =
        [("BT_STATE_DIR".to_owned(), state.to_str().unwrap().to_owned())].into_iter().collect();
    let refused = Config::resolve(&|name| map.get(name).cloned());
    // Starting with defaults because a file could not be read would be a server quietly doing
    // something other than what it was told.
    assert!(matches!(refused, Err(bt_config::ConfigError::Unparsable { .. })), "{refused:?}");
}

#[test]
fn accounts_live_beside_everything_else_that_is_written() {
    let state = somewhere("auth-path", None);
    let config = load(&[("BT_STATE_DIR", state.to_str().unwrap())]);

    // Not relative to wherever the process was started from.  That default meant a server
    // launched from a different directory found a different, empty set of accounts, which
    // reads as every account having vanished.
    let expected = format!("sqlite://{}", state.join("auth.sqlite").display());
    assert_eq!(config.settings().auth_database_url, expected);
}
