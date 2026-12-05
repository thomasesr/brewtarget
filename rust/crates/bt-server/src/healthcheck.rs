// SPDX-License-Identifier: GPL-3.0-or-later
//
// bt-server/src/healthcheck.rs is part of Brewtarget, and is copyright the following authors 2026:
//   • The Brewtarget contributors
//
// Brewtarget is free software: you can redistribute it and/or modify it under the terms of the GNU General Public
// License as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later
// version.  See <http://www.gnu.org/licenses/>.

//! Ask a running server whether it is alive.
//!
//! Distroless carries no shell, no `wget` and no `curl`, so a container healthcheck cannot be a
//! shell command.  This is the server asking its own `/healthz` instead: one process, one port,
//! no extra binary in the image.

use std::io::{Read, Write};
use std::net::{IpAddr, SocketAddr, TcpStream, ToSocketAddrs};
use std::time::Duration;

/// How long the probe may take.  A healthcheck that hangs is reported as one that failed.
const TIMEOUT: Duration = Duration::from_secs(2);

/// Check the server this process was configured like.
pub fn run() -> Result<(), String> {
    let address = address()?;
    let mut stream =
        TcpStream::connect_timeout(&address, TIMEOUT).map_err(|error| format!("cannot reach {address}: {error}"))?;
    stream.set_read_timeout(Some(TIMEOUT)).map_err(|error| error.to_string())?;
    stream.set_write_timeout(Some(TIMEOUT)).map_err(|error| error.to_string())?;
    write!(stream, "GET /healthz HTTP/1.1\r\nHost: {address}\r\nConnection: close\r\n\r\n")
        .map_err(|error| format!("cannot ask {address}: {error}"))?;

    let mut response = String::new();
    stream.read_to_string(&mut response).map_err(|error| format!("cannot read {address}: {error}"))?;
    if answered(&response) {
        Ok(())
    } else {
        Err(format!("{address} did not answer /healthz with 200: {}", first_line(&response)))
    }
}

/// Where the server was told to listen, as an address this process can reach.
fn address() -> Result<SocketAddr, String> {
    let port = std::env::var("BT_PORT").ok().and_then(|port| port.parse::<u16>().ok()).unwrap_or(8080);
    let host = std::env::var("BT_BIND").unwrap_or_else(|_| "127.0.0.1".to_owned());
    // A wildcard bind is reachable on the loopback address; any other bind is used as it is.
    let host = match host.as_str() {
        "" | "0.0.0.0" | "::" | "[::]" => "127.0.0.1".to_owned(),
        _ => host,
    };
    match host.parse::<IpAddr>() {
        Ok(ip) => Ok(SocketAddr::new(ip, port)),
        Err(_) => (host.as_str(), port)
            .to_socket_addrs()
            .map_err(|error| format!("cannot resolve {host}: {error}"))?
            .next()
            .ok_or_else(|| format!("{host} resolves to nothing")),
    }
}

/// Whether the response is a 2xx, read from the status line without needing an HTTP client.
fn answered(response: &str) -> bool {
    first_line(response).split_whitespace().nth(1).is_some_and(|status| status.len() == 3 && status.starts_with('2'))
}

fn first_line(response: &str) -> &str {
    response.lines().next().unwrap_or("")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_200_is_alive() {
        assert!(answered("HTTP/1.1 200 OK\r\ncontent-length: 0\r\n\r\n"));
        assert!(answered("HTTP/1.0 204 No Content\r\n\r\n"));
    }

    #[test]
    fn anything_else_is_not() {
        assert!(!answered("HTTP/1.1 503 Service Unavailable\r\n\r\n"));
        assert!(!answered(""));
        assert!(!answered("not http"));
    }
}
