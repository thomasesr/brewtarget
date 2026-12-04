// SPDX-License-Identifier: GPL-3.0-or-later
//
// bt-api/tests/avatar.rs is part of Brewtarget, and is copyright the following authors 2026:
//   • The Brewtarget contributors
//
// Brewtarget is free software: you can redistribute it and/or modify it under the terms of the GNU General Public
// License as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later
// version.  See <http://www.gnu.org/licenses/>.

//! Pictures: that what is stored is ours rather than what arrived, and that what arrives cannot
//! be anything else.
#![cfg(feature = "auth")]

mod support;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use bt_api::{AppState, api};
use bt_schema::Namespace;
use bt_store::Store;
use serde_json::json;
use support::repository;
use tower::ServiceExt;

const PASSWORD: &str = "a test password";

/// A JPEG with EXIF in it, drawn here rather than kept as a fixture so the test says what it is
/// made of.  `image` writes no EXIF, so the marker is spliced in after the `SOI`.
fn a_jpeg_carrying_its_location() -> Vec<u8> {
    let mut picture = image::RgbImage::new(40, 30);
    for (x, y, pixel) in picture.enumerate_pixels_mut() {
        *pixel = image::Rgb([(x * 6) as u8, (y * 8) as u8, 90]);
    }
    let mut encoded = Vec::new();
    image::DynamicImage::ImageRgb8(picture)
        .write_to(&mut std::io::Cursor::new(&mut encoded), image::ImageFormat::Jpeg)
        .expect("encode");

    // APP1, the segment a camera puts the coordinates in.
    let payload = b"Exif\0\0GPSLatitude 51.5007 GPSLongitude -0.1246";
    let length = (payload.len() + 2) as u16;
    let mut segment = vec![0xFF, 0xE1, (length >> 8) as u8, (length & 0xFF) as u8];
    segment.extend_from_slice(payload);

    let mut with_exif = encoded[..2].to_vec();
    with_exif.extend_from_slice(&segment);
    with_exif.extend_from_slice(&encoded[2..]);
    with_exif
}

/// A valid PNG with a zip glued to the end: the shape of a polyglot.
fn a_png_with_something_after_it() -> Vec<u8> {
    let picture = image::RgbaImage::from_pixel(32, 32, image::Rgba([10, 120, 200, 255]));
    let mut encoded = Vec::new();
    image::DynamicImage::ImageRgba8(picture)
        .write_to(&mut std::io::Cursor::new(&mut encoded), image::ImageFormat::Png)
        .expect("encode");
    encoded.extend_from_slice(b"PK\x03\x04SOMETHING ELSE ENTIRELY");
    encoded
}

#[test]
fn what_is_stored_is_ours_and_not_what_arrived() {
    let uploaded = a_jpeg_carrying_its_location();
    assert!(contains(&uploaded, b"GPSLatitude"), "the fixture does carry it to begin with");

    let stored = bt_api::principal::avatar::reencode(&uploaded).expect("a picture");

    assert_eq!(stored.content_type, "image/png", "written out as ours, whatever came in");
    assert!(stored.bytes.starts_with(&[0x89, b'P', b'N', b'G']), "and really is one");
    assert!(!contains(&stored.bytes, b"GPSLatitude"), "the coordinates are gone");
    assert!(!contains(&stored.bytes, b"Exif"), "and so is the segment they were in");
}

#[test]
fn anything_glued_to_the_end_does_not_survive() {
    let stored = bt_api::principal::avatar::reencode(&a_png_with_something_after_it()).expect("a picture");
    assert!(!contains(&stored.bytes, b"SOMETHING ELSE ENTIRELY"), "the passenger is not re-encoded");
    assert!(!contains(&stored.bytes, b"PK\x03\x04"));
}

#[test]
fn a_big_picture_is_brought_down_to_size_and_keeps_its_shape() {
    let wide = image::DynamicImage::ImageRgb8(image::RgbImage::new(1200, 300));
    let mut encoded = Vec::new();
    wide.write_to(&mut std::io::Cursor::new(&mut encoded), image::ImageFormat::Png).expect("encode");

    let stored = bt_api::principal::avatar::reencode(&encoded).expect("a picture");
    assert_eq!(stored.width, 256, "the long side is the one that meets the limit");
    assert_eq!(stored.height, 64, "and the shape is kept: 1200x300 is 4 to 1");
}

#[test]
fn what_is_not_a_picture_is_refused() {
    for (what, bytes) in [
        ("nothing at all", b"".to_vec()),
        ("prose", b"Dear server, please accept this image. Regards.".to_vec()),
        ("a script wearing a png name", b"<?php echo 'hello'; ?>".to_vec()),
        // A real format, and one we deliberately do not accept.
        ("a gif", {
            let mut out = Vec::new();
            image::DynamicImage::ImageRgba8(image::RgbaImage::new(4, 4))
                .write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Gif)
                .map(|()| out.clone())
                .unwrap_or_else(|_| b"GIF89a".to_vec());
            out
        }),
    ] {
        let refused = bt_api::principal::avatar::reencode(&bytes);
        assert!(refused.is_err(), "{what} was accepted");
    }
}

#[test]
fn a_picture_that_claims_to_be_enormous_is_not_decoded() {
    // A PNG header saying 60000 by 60000, which is fourteen gigabytes once decoded. The decoder
    // is told the ceiling rather than being allowed to find out.
    let mut header = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    header.extend_from_slice(&13u32.to_be_bytes());
    header.extend_from_slice(b"IHDR");
    header.extend_from_slice(&60000u32.to_be_bytes());
    header.extend_from_slice(&60000u32.to_be_bytes());
    header.extend_from_slice(&[8, 6, 0, 0, 0]);
    header.extend_from_slice(&[0, 0, 0, 0]);

    let refused = bt_api::principal::avatar::reencode(&header);
    assert!(refused.is_err(), "a picture that size was attempted");
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack.windows(needle.len()).any(|window| window == needle)
}

/// A server with one admin signed in, and the cookie that is them.
async fn with_an_admin(label: &str) -> (axum::Router, String) {
    let path = std::env::temp_dir().join(format!("bt-api-avatar-{label}.sqlite"));
    let auth = std::env::temp_dir().join(format!("bt-api-avatar-{label}-auth.sqlite"));
    for file in [&path, &auth] {
        let _ = std::fs::remove_file(file);
        std::fs::File::create(file).expect("create the database file");
    }
    let store = Store::connect(&format!("sqlite://{}", path.display())).await.expect("connect");
    store.prepare(&Namespace::Default).await.expect("prepare");
    let authority = bt_api::principal::authority(&bt_api::AuthSettings {
        database_url: format!("sqlite://{}", auth.display()),
        provision_database_url: None,
        brewing_database_url: None,
        allow_insecure_cookie: true,
        trust_proxy: false,
    })
    .await
    .expect("an authority");
    let app = api(AppState::new(store, repository().join("data")).with_authority(authority));

    let request = Request::builder()
        .method("POST")
        .uri("/api/auth/setup")
        .header("content-type", "application/json")
        .body(Body::from(json!({"username": "boss", "password": PASSWORD}).to_string()))
        .expect("build");
    let response = app.clone().oneshot(request).await.expect("call");
    assert_eq!(response.status(), StatusCode::OK);
    let cookie = response
        .headers()
        .get(axum::http::header::SET_COOKIE)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.split(';').next())
        .expect("a cookie")
        .to_owned();
    (app, cookie)
}

#[tokio::test]
async fn a_picture_goes_up_and_comes_back_as_a_png() {
    let (app, boss) = with_an_admin("round-trip").await;
    let uploaded = a_jpeg_carrying_its_location();

    let request = Request::builder()
        .method("PUT")
        .uri("/api/auth/avatar")
        .header("cookie", &boss)
        .header("content-type", "image/jpeg")
        .body(Body::from(uploaded))
        .expect("build");
    let response = app.clone().oneshot(request).await.expect("call");
    assert_eq!(response.status(), StatusCode::OK);

    // And is reported, so a page knows there is one without asking for it.
    let request =
        Request::builder().method("GET").uri("/api/auth/me").header("cookie", &boss).body(Body::empty()).unwrap();
    let response = app.clone().oneshot(request).await.expect("call");
    let bytes = axum::body::to_bytes(response.into_body(), 1024 * 1024).await.expect("read");
    let me: serde_json::Value = serde_json::from_slice(&bytes).expect("json");
    assert_eq!(me["has_avatar"], true);

    let request =
        Request::builder().method("GET").uri("/api/auth/avatar").header("cookie", &boss).body(Body::empty()).unwrap();
    let response = app.clone().oneshot(request).await.expect("call");
    assert_eq!(response.status(), StatusCode::OK);

    let headers = response.headers().clone();
    assert_eq!(headers.get("content-type").unwrap(), "image/png", "ours, not the JPEG that arrived");
    assert_eq!(headers.get("x-content-type-options").unwrap(), "nosniff");
    assert_eq!(headers.get("cache-control").unwrap(), "private, no-cache", "never kept by a shared cache");
    assert!(headers.get("etag").is_some(), "served under its hash");

    let served = axum::body::to_bytes(response.into_body(), 1024 * 1024).await.expect("read");
    assert!(served.starts_with(&[0x89, b'P', b'N', b'G']));
    assert!(!contains(&served, b"GPSLatitude"), "what is served carries no coordinates");
}

#[tokio::test]
async fn a_picture_is_not_public_and_is_not_anybody_elses() {
    let (app, boss) = with_an_admin("private").await;

    // Somebody else, who has a picture of their own.
    let request = Request::builder()
        .method("POST")
        .uri("/api/accounts")
        .header("cookie", &boss)
        .header("content-type", "application/json")
        .body(Body::from(json!({"username": "ann", "password": PASSWORD}).to_string()))
        .unwrap();
    assert_eq!(app.clone().oneshot(request).await.unwrap().status(), StatusCode::CREATED);

    let request = Request::builder()
        .method("POST")
        .uri("/api/auth/login")
        .header("content-type", "application/json")
        .body(Body::from(json!({"username": "ann", "password": PASSWORD}).to_string()))
        .unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    let ann = response
        .headers()
        .get(axum::http::header::SET_COOKIE)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.split(';').next())
        .expect("a cookie")
        .to_owned();

    // Nobody at all gets nothing.
    let request = Request::builder().method("GET").uri("/api/auth/avatar").body(Body::empty()).unwrap();
    assert_eq!(app.clone().oneshot(request).await.unwrap().status(), StatusCode::UNAUTHORIZED);

    // A brewer may not have the admin's.
    let request = Request::builder()
        .method("GET")
        .uri("/api/accounts/1/avatar")
        .header("cookie", &ann)
        .body(Body::empty())
        .unwrap();
    assert_eq!(app.clone().oneshot(request).await.unwrap().status(), StatusCode::FORBIDDEN);

    // Their own, by id, is allowed -- so a page need not know which address to use.
    let request = Request::builder()
        .method("GET")
        .uri("/api/accounts/2/avatar")
        .header("cookie", &ann)
        .body(Body::empty())
        .unwrap();
    assert_eq!(
        app.clone().oneshot(request).await.unwrap().status(),
        StatusCode::NOT_FOUND,
        "allowed through, and there is simply no picture yet"
    );
}

/// The limit the interface checks against has to be the limit the server keeps.
///
/// They are two numbers in two crates -- `bt-ui` builds for a browser and cannot depend on
/// `bt-api` to be told -- and the cost of them drifting apart is the failure this test exists
/// because of: an upload the interface allows and the server refuses mid-flight, which a browser
/// reports as the server being unreachable.
#[test]
fn the_interface_and_the_server_agree_on_how_big_is_too_big() {
    let declared =
        std::fs::read_to_string(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../bt-ui/src/views/account.rs"))
            .expect("read the account screen");
    assert!(
        declared.contains("const LARGEST_UPLOAD: u64 = 10 * 1024 * 1024;"),
        "bt-ui's upload limit no longer matches bt-api's {LARGEST}",
        LARGEST = bt_api::principal::avatar::LARGEST_UPLOAD
    );
}

#[tokio::test]
async fn an_upload_that_is_too_big_is_stopped_before_it_is_read() {
    let (app, boss) = with_an_admin("too-big").await;
    let request = Request::builder()
        .method("PUT")
        .uri("/api/auth/avatar")
        .header("cookie", &boss)
        .header("content-type", "image/png")
        .body(Body::from(vec![0u8; bt_api::principal::avatar::LARGEST_UPLOAD + 1]))
        .expect("build");
    let response = app.clone().oneshot(request).await.expect("call");
    assert_eq!(response.status(), StatusCode::PAYLOAD_TOO_LARGE);
}
