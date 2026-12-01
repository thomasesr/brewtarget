// SPDX-License-Identifier: GPL-3.0-or-later
//
// bt-api/src/error.rs is part of Brewtarget, and is copyright the following authors 2026:
//   • The Brewtarget contributors
//
// Brewtarget is free software: you can redistribute it and/or modify it under the terms of the GNU General Public
// License as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later
// version.  See <http://www.gnu.org/licenses/>.

//! What a request says when it cannot be done.
//!
//! One shape for every failure, so a client never has to guess: a status, a short machine-
//! readable kind, and a message.  Nothing here reveals the database's own error text, which can
//! name tables and columns a caller has no business knowing about.

use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde::Serialize;

#[derive(Debug, thiserror::Error)]
pub enum ApiError {
    #[error("{0}")]
    NotFound(String),
    #[error("{0}")]
    BadRequest(String),
    /// No session, or one that is no longer good.  Never says which.
    #[error("you are not signed in")]
    Unauthenticated,
    /// Signed in, but not allowed to do this.
    #[error("{0}")]
    Forbidden(String),
    /// There was something here and there is not any more, and never will be again.
    #[error("{0}")]
    Gone(String),
    /// The server is not ready to answer yet.
    #[error("{0}")]
    Unavailable(String),
    /// The request is refused because the recipe it would change is locked.
    #[error("{0}")]
    Locked(String),
    #[error(transparent)]
    Store(#[from] bt_store::StoreError),
    #[error(transparent)]
    Format(#[from] bt_format::mapping::MappingError),
    /// Something that went wrong here rather than in the request.
    #[error("{0}")]
    Internal(String),
}

/// The body of a failed request.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct ErrorBody {
    /// A short, stable word for what went wrong: `not_found`, `bad_request`, `internal`.
    pub kind: &'static str,
    pub message: String,
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let (status, kind, message) = match &self {
            ApiError::NotFound(what) => (StatusCode::NOT_FOUND, "not_found", what.clone()),
            ApiError::BadRequest(why) => (StatusCode::BAD_REQUEST, "bad_request", why.clone()),
            ApiError::Unauthenticated => {
                (StatusCode::UNAUTHORIZED, "unauthenticated", "you are not signed in".to_owned())
            }
            ApiError::Forbidden(why) => (StatusCode::FORBIDDEN, "forbidden", why.clone()),
            ApiError::Gone(why) => (StatusCode::GONE, "gone", why.clone()),
            ApiError::Unavailable(why) => (StatusCode::SERVICE_UNAVAILABLE, "unavailable", why.clone()),
            ApiError::Locked(why) => (StatusCode::CONFLICT, "locked", why.clone()),
            ApiError::Format(error) => (StatusCode::BAD_REQUEST, "bad_request", error.to_string()),
            ApiError::Internal(why) => {
                // Ours rather than the caller's, so it is logged in full and reported plainly.
                tracing::error!(%why, "a request failed");
                (StatusCode::INTERNAL_SERVER_ERROR, "internal", why.clone())
            }
            ApiError::Store(error) => {
                // A database failure is ours, not the caller's, so it is logged in full and
                // reported in outline.  The detail can name tables and columns.
                tracing::error!(%error, "a request failed in the storage layer");
                (StatusCode::INTERNAL_SERVER_ERROR, "internal", "the request could not be completed".to_owned())
            }
        };
        (status, Json(ErrorBody { kind, message })).into_response()
    }
}

/// What a handler returns.
pub type ApiResult<T> = Result<T, ApiError>;
