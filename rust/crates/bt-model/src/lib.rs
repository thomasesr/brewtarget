// SPDX-License-Identifier: GPL-3.0-or-later
//
// bt-model/src/lib.rs is part of Brewtarget, and is copyright the following authors 2026:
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

//! Brewtarget domain entities
//!
//! Ports from `src/model/` in the legacy Qt/C++ tree.
//!
//! See `PLAN.md` for the phase this crate belongs to.

#![forbid(unsafe_code)]

pub mod boil;
pub mod folder;
pub mod generated;
pub mod hop_addition;
pub mod naming;
pub mod recipe;
pub mod stock;

pub use folder::{FolderError, FolderNode, FolderTree};
pub use generated::enums;
pub use generated::tables;
pub use recipe::{Addition, IngredientAmount, Recipe};
