// SPDX-License-Identifier: GPL-3.0-or-later
//
// bt-server/src/main.rs is part of Brewtarget, and is copyright the following authors 2026:
//   • The Brewtarget contributors
//
// Brewtarget is free software: you can redistribute it and/or modify it under the terms of the GNU General Public
// License as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later
// version.  See <http://www.gnu.org/licenses/>.

//! The Brewtarget web server.
//!
//! One process: it serves the JSON API and the built frontend, and brings the database up to the
//! current schema on the way in.

mod cli;
mod config;
mod healthcheck;

use std::net::SocketAddr;

use axum::Router;
use bt_api::{AppState, api};
use config::Config;
use tower_http::services::{ServeDir, ServeFile};
use tower_http::trace::TraceLayer;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();

    let arguments = match cli::parse(std::env::args()) {
        Ok(arguments) => arguments,
        Err(cli::Instead::Usage) => {
            print!("{}", cli::USAGE);
            return Ok(());
        }
        Err(cli::Instead::Version) => {
            println!("bt-server {}", env!("CARGO_PKG_VERSION"));
            return Ok(());
        }
        Err(cli::Instead::Healthcheck) => {
            if let Err(why) = healthcheck::run() {
                eprintln!("healthcheck: {why}");
                std::process::exit(1);
            }
            return Ok(());
        }
        Err(cli::Instead::Unreadable(why)) => {
            eprintln!("{why}\n\n{}", cli::USAGE);
            std::process::exit(2);
        }
    };

    let config = Config::from_environment(arguments.config_directory.as_deref());
    report_build();
    warn_if_exposed(&config);

    // A server nobody has told where to put anything starts anyway, and says so.  Refusing to
    // start would leave the person who has to fix it with a log line and no page.
    let opened = match &config.database_url {
        Some(url) => Some(
            bt_api::setup::open(url, &config.data_directory, config.load_default_content)
                .await
                .map_err(|error| anyhow::anyhow!("{error}"))?,
        ),
        None => {
            tracing::warn!(
                "no database is configured: set BT_DB_URL, or open this server in a browser and \
                 it will ask. Until then it serves only the page that asks."
            );
            None
        }
    };

    // One call in both builds: the standalone one opens nothing and hands back an authority that
    // answers "the local brewer" to every question, so this file never learns which build it is.
    let authority = bt_api::principal::authority(&bt_api::AuthSettings {
        database_url: config.auth_database_url.clone(),
        provision_database_url: config.provision_database_url.clone(),
        brewing_database_url: config.database_url.clone(),
        allow_insecure_cookie: config.dev_insecure,
        trust_proxy: config.trust_proxy,
    })
    .await
    .map_err(|error| anyhow::anyhow!("{error}"))?;
    if config.dev_insecure {
        tracing::warn!(
            "BT_DEV_INSECURE is set: the session cookie will be sent without `Secure`, so anyone \
             on the network path can read it and then be whoever it belongs to. Local development \
             only."
        );
    }

    bt_api::principal::start_housekeeping(&authority, config.audit_retain_days);

    let configured_url = opened.as_ref().map(|store| store.url().to_owned());
    let state = match opened {
        Some(store) => AppState::with_state_directory(store, &config.data_directory, &config.state_directory),
        None => AppState::unconfigured(&config.data_directory, &config.state_directory),
    }
    .with_authority(authority)
    .with_provision_url(config.provision_database_url.clone());
    if let Some(url) = configured_url.as_deref() {
        bt_api::principal::after_configured(&state, url).await;
    }
    let app = api(state).merge(sounds(&config)).merge(frontend(&config)).layer(TraceLayer::new_for_http());

    let address = SocketAddr::new(config.bind, config.port);
    let listener = tokio::net::TcpListener::bind(address).await?;
    tracing::info!(%address, "listening");
    // With the peer address attached, so the rate limiter and the audit log know where a request
    // came from.  Without this they would have only `X-Forwarded-For`, which anybody can write.
    axum::serve(listener, app.into_make_service_with_connect_info::<SocketAddr>()).await?;
    Ok(())
}

/// Serve the built frontend, falling back to its index for anything the API did not answer.
///
/// A single-page application routes in the browser, so a request for a path the server has never
/// heard of is still a page rather than a mistake.
fn frontend(config: &Config) -> Router {
    let index = config.assets_directory.join("index.html");
    Router::new().fallback_service(ServeDir::new(&config.assets_directory).fallback(ServeFile::new(index)))
}

/// Serve the alarm sounds the timers play.
///
/// The sounds ship with the application's data rather than the frontend, so they are served from
/// the data directory under a path the interface can name.
fn sounds(config: &Config) -> Router {
    Router::new().nest_service("/sounds", ServeDir::new(config.data_directory.join("sounds")))
}

/// Say which build this is, every time, before anything else is logged.
///
/// A server that does not know what an account is looks exactly like one that does until someone
/// tries the door, so it says so itself rather than leaving it to whoever deployed it.
fn report_build() {
    if bt_api::AUTHENTICATION {
        tracing::info!("authentication is compiled in");
    } else {
        tracing::warn!(
            "this binary was built WITHOUT AUTHENTICATION (--no-default-features): it has no \
             accounts, no login and no sessions, and whoever can reach the port owns the data. \
             That is the right build for one brewer on one machine and the wrong one for anything \
             else."
        );
    }
}

/// Say loudly when the server is reachable from beyond this machine.
///
/// Two different sentences, because they are two different mistakes.  A build with accounts
/// bound to the world is waiting on Stage 2's TLS and tenancy; a build without them bound to the
/// world is an open database.
fn warn_if_exposed(config: &Config) {
    if !config.is_exposed() {
        return;
    }
    if bt_api::AUTHENTICATION {
        tracing::warn!(
            bind = %config.bind,
            "reachable beyond this machine. Put it behind a TLS-terminating proxy: a session \
             cookie sent over plain HTTP is a session anyone on the path can take."
        );
    } else {
        tracing::warn!(
            bind = %config.bind,
            "this build has NO AUTHENTICATION: anyone who can reach this address has full control \
             of the database, including deleting it. Do not run it on a shared or public network."
        );
    }
}
