// SPDX-License-Identifier: GPL-3.0-or-later
//
// bt-ui/build.rs is part of Brewtarget, and is copyright the following authors 2026:
//   • The Brewtarget contributors
//
// Brewtarget is free software: you can redistribute it and/or modify it under the terms of the GNU General Public
// License as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later
// version.  See <http://www.gnu.org/licenses/>.

//! The identity of the interface build, for the About screen.
//!
//! `0.1.0` is the same on every build, so it cannot tell two deployments apart.  The commit,
//! whether the tree was clean, when it was compiled and which profile was used can.  Everything
//! falls back to "unknown" rather than failing the build: a source tarball with no `.git`, or a
//! machine with no `date`, still has an interface to offer.

use std::process::Command;

fn git(arguments: &[&str]) -> Option<String> {
    let output = Command::new("git").args(arguments).output().ok()?;
    if !output.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

/// A value the build was told, when it was told one.
///
/// The container's build context deliberately has no `.git`, so the Dockerfile hands over either
/// the commit its caller supplied or a digest of the sources.  An empty variable is no value.
fn told(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|value| !value.trim().is_empty())
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=src");
    println!("cargo:rerun-if-changed=assets");
    // A commit does not necessarily touch this crate, so watch the repository's own state.
    println!("cargo:rerun-if-changed=../../../.git/HEAD");
    println!("cargo:rerun-if-changed=../../../.git/index");
    for name in ["BT_BUILD_COMMIT", "BT_BUILD_DIRTY", "BT_BUILD_TIME"] {
        println!("cargo:rerun-if-env-changed={name}");
    }

    let commit = told("BT_BUILD_COMMIT")
        .or_else(|| git(&["rev-parse", "--short=12", "HEAD"]))
        .unwrap_or_else(|| "unknown".to_owned());
    let dirty = told("BT_BUILD_DIRTY")
        .map(|value| value == "true")
        .or_else(|| git(&["status", "--porcelain"]).map(|changes| !changes.is_empty()))
        .unwrap_or(false);
    let built = told("BT_BUILD_TIME").unwrap_or_else(|| {
        Command::new("date")
            .args(["-u", "+%Y-%m-%dT%H:%M:%SZ"])
            .output()
            .ok()
            .filter(|output| output.status.success())
            .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_owned())
            .unwrap_or_else(|| "unknown".to_owned())
    });
    let profile = std::env::var("PROFILE").unwrap_or_else(|_| "unknown".to_owned());

    println!("cargo:rustc-env=BT_BUILD_COMMIT={commit}");
    println!("cargo:rustc-env=BT_BUILD_DIRTY={dirty}");
    println!("cargo:rustc-env=BT_BUILD_TIME={built}");
    println!("cargo:rustc-env=BT_BUILD_PROFILE={profile}");
}
