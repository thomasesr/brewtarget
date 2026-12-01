// SPDX-License-Identifier: GPL-3.0-or-later
//
// bt-api/src/folders.rs is part of Brewtarget, and is copyright the following authors 2026:
//   • The Brewtarget contributors
//
// Brewtarget is free software: you can redistribute it and/or modify it under the terms of the GNU General Public
// License as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later
// version.  See <http://www.gnu.org/licenses/>.

//! Where things are filed.
//!
//! The Qt application files recipes and ingredients into folders, shown as a tree.  The folders
//! are rows like any other and `bt-store` already reads them into a tree with their paths worked
//! out; these routes are what lets the interface ask for that, and ask for a path to be made.

use axum::extract::{Path, State};
use axum::routing::get;
use axum::{Json, Router};
use serde::{Deserialize, Serialize};

use crate::error::{ApiError, ApiResult, ErrorBody};
use crate::state::AppState;

pub fn routes() -> Router<AppState> {
    Router::new().route("/{entity}", get(tree).post(ensure))
}

/// One folder, with the path that reaches it.
///
/// The path is what the interface shows and what it asks for: a folder's name alone does not say
/// where it is, and two folders may share one.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct Folder {
    pub id: i32,
    pub name: String,
    pub path: String,
}

/// A path to make, or find if it is already there.
#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct FolderPath {
    /// Slash-separated, as the C++ writes them: `Ales/Bitters`.
    pub path: String,
}

#[utoipa::path(
    get, path = "/api/folders/{entity}", tag = "folders",
    params(("entity" = String, Path, description = "What is filed in them -- `recipe`, `hop`, and so on")),
    responses(
        (status = 200, description = "Every folder of that kind, with its full path", body = Vec<Folder>),
        (status = 400, description = "Nothing of that kind is filed in folders", body = ErrorBody),
    ),
)]
/// Every folder of one kind, each with the path that reaches it.
async fn tree(State(state): State<AppState>, Path(entity): Path<String>) -> ApiResult<Json<Vec<Folder>>> {
    let tree = bt_store::folders::load_tree(&state.store()?, &entity)
        .await
        .map_err(|error| ApiError::BadRequest(error.to_string()))?;
    //
    // Deleted folders are left out of the listing but not out of the tree: `load_tree` reads
    // every row because a folder still in use may sit under one that was deleted, and dropping
    // the parent would leave the child with no path at all.
    //
    let mut folders: Vec<Folder> = tree
        .iter()
        .filter(|node| !node.deleted)
        .map(|node| Folder { id: node.id, name: node.name.clone(), path: tree.full_path(node.id).unwrap_or_default() })
        .collect();
    // By path, so the list reads as a tree without the interface having to rebuild one.
    folders.sort_by(|left, right| left.path.cmp(&right.path));
    Ok(Json(folders))
}

#[utoipa::path(
    post, path = "/api/folders/{entity}", tag = "folders",
    params(("entity" = String, Path, description = "What is filed in them")),
    request_body = FolderPath,
    responses(
        (status = 200, description = "The folder at that path, which was made if it was not there", body = Folder),
        (status = 400, description = "Nothing of that kind is filed in folders, or the path is empty", body = ErrorBody),
    ),
)]
/// Make a path, or find it if it is already there.
///
/// Every folder along the way is created, as `ensurePath` does in the C++: filing a recipe under
/// `Ales/Bitters` should not require making `Ales` first.
async fn ensure(
    State(state): State<AppState>,
    Path(entity): Path<String>,
    Json(wanted): Json<FolderPath>,
) -> ApiResult<Json<Folder>> {
    if wanted.path.trim().is_empty() {
        return Err(ApiError::BadRequest("a folder needs a path".to_owned()));
    }
    let id = bt_store::folders::ensure_path(&state.store()?, &entity, &wanted.path)
        .await
        .map_err(|error| ApiError::BadRequest(error.to_string()))?
        .ok_or_else(|| ApiError::BadRequest("that path names no folder".to_owned()))?;
    let tree = bt_store::folders::load_tree(&state.store()?, &entity).await?;
    Ok(Json(Folder {
        id,
        name: tree.get(id).map(|node| node.name.clone()).unwrap_or_default(),
        path: tree.full_path(id).unwrap_or_default(),
    }))
}

/// The folder routes, for the API description.
#[derive(utoipa::OpenApi)]
#[openapi(paths(tree, ensure), components(schemas(Folder, FolderPath)))]
pub struct FolderApi;
