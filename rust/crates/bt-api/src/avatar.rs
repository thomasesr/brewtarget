// SPDX-License-Identifier: GPL-3.0-or-later
//
// bt-api/src/avatar.rs is part of Brewtarget, and is copyright the following authors 2026:
//   • The Brewtarget contributors
//
// Brewtarget is free software: you can redistribute it and/or modify it under the terms of the GNU General Public
// License as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later
// version.  See <http://www.gnu.org/licenses/>.

//! An account's picture: taken in, taken apart, and written out again.
//!
//! **What arrives is never what is stored, and never what is served.** The bytes are decoded,
//! scaled and encoded afresh as a PNG we produced. That is the only reliable way to know they are
//! an image rather than something with an image glued to the front of it, and it drops the EXIF a
//! phone camera attaches -- which routinely includes the coordinates the photograph was taken at.
//! A brewer uploading a picture of their kit should not be publishing where they live.
//!
//! Only compiled with the `auth` feature; `principal.rs` declares it.

use std::io::Cursor;

use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, Path, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use bt_auth::accounts::{self, Avatar};
use bt_auth::audit::{self, Outcome, action};
use image::ImageFormat;
use image::imageops::FilterType;
use serde::Serialize;
use sha2::{Digest, Sha256};

use crate::principal::auth_api::refusal;
use crate::{ApiError, ApiResult, AppState, Principal};

/// The largest upload accepted, before anything is decoded.
///
/// Generous, because what arrives is a photograph straight off a phone and those are measured in
/// megabytes -- and because of how this limit fails. Axum refuses on the `Content-Length` and
/// closes, which a browser that is still uploading reports as the connection going away rather
/// than as the refusal it is. So the interface checks the size itself before sending anything,
/// and this is the backstop for everything that is not that interface.
pub const LARGEST_UPLOAD: usize = 10 * 1024 * 1024;

/// What a stored picture is scaled to fit inside.
const SIDE: u32 = 256;

/// The widest and tallest an upload may claim to be.
///
/// A few hundred bytes of PNG can say it is 60000 by 60000, which is 14 GB once decoded. The
/// decoder is told the ceiling rather than being allowed to find out.
const LARGEST_SIDE: u32 = 12000;

/// How much the decoder may allocate.
///
/// Enough for the photograph a current phone takes -- a 48 megapixel camera gives 8064 by 6048,
/// which is 146 MB as RGB -- and not enough for the ones that exist only to be large. A picture
/// over this is refused with a sentence rather than by the process running out of memory.
///
/// This rather than the byte count is the real ceiling: ten megabytes of JPEG can be any number
/// of pixels, and it is the pixels that have to fit in memory.
const LARGEST_ALLOCATION: u64 = 256 * 1024 * 1024;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/auth/avatar", get(mine).put(upload).delete(remove).layer(DefaultBodyLimit::max(LARGEST_UPLOAD)))
        .route("/accounts/{id}/avatar", get(theirs))
}

/// Turn whatever arrived into a picture of ours, or say why it is not one.
///
/// The format is read from the bytes rather than from the `Content-Type` the caller sent, because
/// the caller is who we are checking.
pub fn reencode(uploaded: &[u8]) -> ApiResult<Avatar> {
    if uploaded.is_empty() {
        return Err(ApiError::BadRequest("that upload was empty".to_owned()));
    }

    let mut reader = image::ImageReader::new(Cursor::new(uploaded))
        .with_guessed_format()
        .map_err(|_| ApiError::BadRequest("that does not look like an image".to_owned()))?;

    // Only what a browser will hand us.  The decoders for everything else are not compiled in,
    // but saying so here means the refusal is a sentence rather than a decoding failure.
    match reader.format() {
        Some(ImageFormat::Png | ImageFormat::Jpeg | ImageFormat::WebP) => {}
        _ => return Err(ApiError::BadRequest("a picture has to be a PNG, a JPEG or a WebP".to_owned())),
    }

    let mut limits = image::Limits::default();
    limits.max_image_width = Some(LARGEST_SIDE);
    limits.max_image_height = Some(LARGEST_SIDE);
    limits.max_alloc = Some(LARGEST_ALLOCATION);
    reader.limits(limits);

    let decoded = reader.decode().map_err(|_| ApiError::BadRequest("that image could not be read".to_owned()))?;

    // `resize` fits inside the square and keeps the shape, so a wide photograph stays wide
    // instead of being squashed into a circle that flatters nobody.
    let scaled = decoded.resize(SIDE, SIDE, FilterType::Lanczos3);
    let (width, height) = (scaled.width(), scaled.height());

    let mut bytes = Vec::new();
    scaled
        .write_to(&mut Cursor::new(&mut bytes), ImageFormat::Png)
        .map_err(|error| ApiError::Internal(format!("could not write the picture out: {error}")))?;

    let sha256 = hex(&Sha256::digest(&bytes));
    Ok(Avatar {
        bytes,
        content_type: "image/png".to_owned(),
        sha256,
        width: i32::try_from(width).unwrap_or(i32::MAX),
        height: i32::try_from(height).unwrap_or(i32::MAX),
    })
}

fn hex(digest: &[u8]) -> String {
    use std::fmt::Write;
    let mut out = String::with_capacity(digest.len() * 2);
    for byte in digest {
        let _ = write!(out, "{byte:02x}");
    }
    out
}

/// What an upload answers with.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct Stored {
    pub width: i32,
    pub height: i32,
    /// The hash the picture is served under, which is also how a page knows to fetch it again.
    pub sha256: String,
}

fn authority(state: &AppState) -> ApiResult<&crate::principal::Authority> {
    state.authority().ok_or_else(|| ApiError::Internal("authentication is not configured".to_owned()))
}

/// Put up a new picture.
///
/// The body is the image itself rather than a form: there is one field, and a multipart envelope
/// around one field is a parser we would have to trust for nothing in return.
async fn upload(State(state): State<AppState>, principal: Principal, uploaded: Bytes) -> ApiResult<Json<Stored>> {
    let authority = authority(&state)?;
    let id = principal.account_id().ok_or(ApiError::Unauthenticated)?;

    let avatar = reencode(&uploaded)?;
    let answer = Stored { width: avatar.width, height: avatar.height, sha256: avatar.sha256.clone() };
    accounts::set_avatar(authority.store(), id, &avatar).await.map_err(refusal)?;

    let mut event =
        audit::Event::new(action::AVATAR_CHANGED, Outcome::Ok).by(id, principal.label()).about("account", id);
    event.origin.session_ref = principal.session_ref().map(str::to_owned);
    audit::record(authority.store(), event).await.map_err(refusal)?;

    Ok(Json(answer))
}

/// Take the picture down.
async fn remove(State(state): State<AppState>, principal: Principal) -> ApiResult<Response> {
    let authority = authority(&state)?;
    let id = principal.account_id().ok_or(ApiError::Unauthenticated)?;
    accounts::clear_avatar(authority.store(), id).await.map_err(refusal)?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

async fn mine(State(state): State<AppState>, principal: Principal) -> ApiResult<Response> {
    let id = principal.account_id().ok_or(ApiError::Unauthenticated)?;
    serve(&state, id).await
}

/// Somebody else's picture.
///
/// An admin may see any; everybody else may see their own, which is what `/auth/avatar` is for
/// and is allowed here too so a page does not have to know which address to use.
async fn theirs(State(state): State<AppState>, principal: Principal, Path(id): Path<i64>) -> ApiResult<Response> {
    if !principal.is_admin() && principal.account_id() != Some(id) {
        return Err(ApiError::Forbidden("that is not your picture".to_owned()));
    }
    serve(&state, id).await
}

/// Send the stored bytes, with the headers that make them safe and cheap.
async fn serve(state: &AppState, id: i64) -> ApiResult<Response> {
    let authority = authority(state)?;
    let Some(avatar) = accounts::avatar(authority.store(), id).await.map_err(refusal)? else {
        return Err(ApiError::NotFound("that account has no picture".to_owned()));
    };
    Ok((
        StatusCode::OK,
        [
            // Our own type, for bytes we produced.  Never the one the upload claimed.
            (header::CONTENT_TYPE, avatar.content_type.clone()),
            // And no guessing allowed, in case we are ever wrong about our own encoder.
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff".to_owned()),
            // A picture belongs to one account, so it must not be kept by anything shared.
            // Revalidated rather than trusted for a while: a changed picture should appear at
            // once, and the hash makes that cheap.
            (header::CACHE_CONTROL, "private, no-cache".to_owned()),
            (header::ETAG, format!("\"{}\"", avatar.sha256)),
        ],
        avatar.bytes,
    )
        .into_response())
}
