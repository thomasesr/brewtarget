// SPDX-License-Identifier: GPL-3.0-or-later
//
// bt-model/src/stock.rs is part of Brewtarget, and is copyright the following authors 2026:
//   • The Brewtarget contributors
//
// Brewtarget is free software: you can redistribute it and/or modify it under the terms of the GNU General Public
// License as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later
// version.  See <http://www.gnu.org/licenses/>.
//
// Ported from src/model/StockPurchaseBase.h

//! What is on the shelf, and what brewing takes off it.
//!
//! The vocabulary rather than the queries: which kinds of ingredient are stocked, and what it
//! means for a brew to have been unable to take something.  The counting lives in `bt-store`,
//! which is where the rows are; these are here so that the interface can speak about the answers
//! without depending on a crate that will not build for a browser.

use serde::{Deserialize, Serialize};

use crate::tables::BrewLogRow;

/// Which kind of ingredient a holding is of.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Fermentable,
    Hop,
    Misc,
    Yeast,
}

impl Kind {
    pub const ALL: [Self; 4] = [Self::Fermentable, Self::Hop, Self::Misc, Self::Yeast];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Fermentable => "fermentable",
            Self::Hop => "hop",
            Self::Misc => "misc",
            Self::Yeast => "yeast",
        }
    }
}

/// A name that is not one of the four kinds.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0} is not a kind of ingredient that can be held in stock")]
pub struct NoSuchKind(pub String);

impl std::str::FromStr for Kind {
    type Err = NoSuchKind;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        Self::ALL.into_iter().find(|kind| kind.as_str() == value).ok_or_else(|| NoSuchKind(value.to_owned()))
    }
}

/// Stock that a brew could not account for.
///
/// Ported from `StockReductionResult` (`src/model/StockPurchaseBase.h:48`).  Neither case is an
/// error: the C++ carries on brewing and tells the user, because what it has found is a
/// disagreement between the recipe and the shelf that only a person can settle.
#[derive(Debug, Clone, Serialize, Deserialize, utoipa::ToSchema)]
pub struct Unaccounted {
    pub kind: Kind,
    pub ingredient_id: i32,
    pub ingredient_name: Option<String>,
    /// What the recipe asked for that no lot could supply, in the canonical unit.
    pub not_taken_from_stock: f64,
    /// What the recipe measures this ingredient in.
    pub recipe_measure: String,
    /// The measure of a lot that had to be skipped, where one was.  A lot of liquid malt
    /// extract recorded by volume cannot be taken from by a recipe that asks for a mass, and
    /// guessing a density would be inventing the answer.
    pub stock_measure: Option<String>,
}

/// What came of brewing a recipe.
///
/// Ported from the pair of steps in `MainWindow::brewItHelper`: a brew log is started, and the
/// stock it used is reduced.
#[derive(Debug, Clone, Serialize, Deserialize, utoipa::ToSchema)]
pub struct Brewed {
    /// The brew log that was started, with the key the database gave it.
    pub brew_log: BrewLogRow,
    /// What could not be taken out of stock, which is for the brewer to sort out.
    pub unaccounted: Vec<Unaccounted>,
}
