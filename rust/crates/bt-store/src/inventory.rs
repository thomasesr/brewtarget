// SPDX-License-Identifier: GPL-3.0-or-later
//
// bt-store/src/inventory.rs is part of Brewtarget, and is copyright the following authors 2026:
//   • The Brewtarget contributors
//
// Brewtarget is free software: you can redistribute it and/or modify it under the terms of the GNU General Public
// License as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later
// version.  See <http://www.gnu.org/licenses/>.
//
// Ported from src/model/StockPurchaseBase.h and src/model/IngredientBase.h

//! How much of each ingredient is on hand.
//!
//! An ingredient is not bought once: it is bought in lots, and each lot is drawn down by the
//! brews that use it.  What is left of a lot is what was received less everything taken from it,
//! and what is on hand is the sum of what is left of every lot.
//!
//! Ported from `StockPurchaseBase::getTotalInventory` and `StockPurchaseBase::quantityRemaining`.
//! The C++ keeps a running figure on each use as it goes and reads the last one; the sum is the
//! same number and does not need the uses to be in order.

use std::collections::BTreeMap;

use bt_model::recipe::IngredientAmount;
use chrono::NaiveDate;
use serde::{Deserialize, Serialize};

use bt_model::tables::*;

use crate::{Store, StoreError, tables};

pub use bt_model::stock::{Kind, Unaccounted};

/// What is left of one lot.
#[derive(Debug, Clone, Serialize, Deserialize, utoipa::ToSchema)]
pub struct Lot {
    pub purchase_id: i32,
    /// What was received, in the canonical unit.
    pub received: f64,
    /// What has been taken from this lot since.
    pub used: f64,
    /// What is left of it.
    pub remaining: f64,
    pub supplier: Option<String>,
    pub date_received: Option<NaiveDate>,
    pub date_best_before: Option<NaiveDate>,
}

/// How much of one ingredient is on hand, and which lots it is in.
#[derive(Debug, Clone, Serialize, Deserialize, utoipa::ToSchema)]
pub struct Holding {
    pub kind: Kind,
    pub ingredient_id: i32,
    pub ingredient_name: Option<String>,
    /// The total still available, in the canonical unit for whatever it is measured in --
    /// kilograms for everything that can be an ingredient of a recipe.
    pub quantity: f64,
    pub unit: &'static str,
    /// Whether any is left.  `IngredientBase::isOnHand`.
    pub on_hand: bool,
    pub lots: Vec<Lot>,
}

/// A quantity close enough to nothing to count as nothing.
///
/// `qFuzzyIsNull`, which is what the C++ uses to decide whether a lot is spent.
fn is_nothing(quantity: f64) -> bool {
    quantity.abs() < 1e-12
}

/// Work out the holdings of one kind of ingredient.
///
/// The four kinds differ only in the names of their tables and the columns that join them, so one
/// macro covers all four rather than four copies that could drift apart.
macro_rules! holdings_of {
    ($name:ident, $kind:expr, $ingredients:ident, $purchases:ident, $uses:ident, $ingredient_key:ident, $purchase_key:ident) => {
        async fn $name(store: &Store) -> Result<Vec<Holding>, StoreError> {
            let purchases = tables::$purchases::list(store).await?;
            let uses = tables::$uses::list(store).await?;
            let ingredients = tables::$ingredients::list(store).await?;

            // What has been taken from each lot.  A use whose lot was deleted is ignored, which
            // falls out of looking the lot up rather than needing a check of its own.
            let mut used: BTreeMap<i32, f64> = BTreeMap::new();
            for change in uses.iter().filter(|change| !change.deleted.unwrap_or(false)) {
                if let Some(purchase_id) = change.$purchase_key {
                    *used.entry(purchase_id).or_default() += change.quantity_used.unwrap_or(0.0);
                }
            }

            let mut holdings: BTreeMap<i32, Holding> = BTreeMap::new();
            for purchase in purchases.iter().filter(|purchase| !purchase.deleted.unwrap_or(false)) {
                let Some(ingredient_id) = purchase.$ingredient_key else {
                    // A lot of nothing in particular cannot be counted against anything.
                    continue;
                };
                let received = purchase.canonical_amount().map(|amount| amount.quantity).unwrap_or(0.0);
                let used = used.get(&purchase.id).copied().unwrap_or(0.0);
                let remaining = received - used;

                let holding = holdings.entry(ingredient_id).or_insert_with(|| Holding {
                    kind: $kind,
                    ingredient_id,
                    ingredient_name: None,
                    quantity: 0.0,
                    unit: UNIT,
                    on_hand: false,
                    lots: Vec::new(),
                });
                holding.lots.push(Lot {
                    purchase_id: purchase.id,
                    received,
                    used,
                    remaining,
                    supplier: purchase.supplier.clone(),
                    date_received: purchase.date_received,
                    date_best_before: purchase.date_best_before,
                });
                // A spent lot is left out of the total, as `getTotalInventory` leaves it out of
                // the purchases it sums -- it is still listed, because knowing a lot is empty is
                // worth more than not knowing it exists.
                if !is_nothing(remaining) {
                    holding.quantity += remaining;
                }
            }

            for ingredient in &ingredients {
                if let Some(holding) = holdings.get_mut(&ingredient.id) {
                    holding.ingredient_name = ingredient.name.clone();
                }
            }
            Ok(holdings
                .into_values()
                .map(|holding| Holding { on_hand: !is_nothing(holding.quantity), ..holding })
                .collect())
        }
    };
}

/// Everything that can be an ingredient of a recipe is weighed, so every total is in kilograms.
const UNIT: &str = "kilograms";

holdings_of!(
    fermentable_holdings,
    Kind::Fermentable,
    fermentable,
    fermentable_stock_purchase,
    fermentable_stock_use,
    fermentable_id,
    fermentable_purchase_id
);
holdings_of!(hop_holdings, Kind::Hop, hop, hop_stock_purchase, hop_stock_use, hop_id, hop_purchase_id);
holdings_of!(misc_holdings, Kind::Misc, misc, misc_stock_purchase, misc_stock_use, misc_id, misc_purchase_id);
holdings_of!(yeast_holdings, Kind::Yeast, yeast, yeast_stock_purchase, yeast_stock_use, yeast_id, yeast_purchase_id);

/// What is on hand of one kind of ingredient.
pub async fn holdings(store: &Store, kind: Kind) -> Result<Vec<Holding>, StoreError> {
    match kind {
        Kind::Fermentable => fermentable_holdings(store).await,
        Kind::Hop => hop_holdings(store).await,
        Kind::Misc => misc_holdings(store).await,
        Kind::Yeast => yeast_holdings(store).await,
    }
}

/// What is on hand, of everything.
pub async fn everything(store: &Store) -> Result<Vec<Holding>, StoreError> {
    let mut all = Vec::new();
    for kind in Kind::ALL {
        all.extend(holdings(store, kind).await?);
    }
    Ok(all)
}

/// Take what a recipe used out of stock, as uses recorded against a brew log.
///
/// Ported from `StockPurchaseBase::reduceTotalInventory` (`StockPurchaseBase.h:422`), which this
/// follows in its order and in what it declines to do.  Older lots are drawn on first, each use
/// is written against the lot it came from and the brew log that caused it, and a lot whose
/// measure does not match what the recipe asks for is passed over rather than converted.
///
/// The four kinds differ only in their table names, so one macro covers them as it does for
/// holdings -- and the rule for what a lot has left is written once, here, for both.
macro_rules! reduce_for {
    ($name:ident, $kind:expr, $purchases:ident, $uses:ident, $use_row:ident, $ingredient_key:ident, $purchase_key:ident) => {
        async fn $name(
            store: &Store,
            ingredient_id: i32,
            ingredient_name: Option<&str>,
            mut wanted: bt_measure::Amount,
            brew_log_id: i32,
            recipe_name: &str,
            today: NaiveDate,
        ) -> Result<Option<Unaccounted>, StoreError> {
            let recipe_measure = wanted.unit.physical_quantity();
            let mut stock_measure: Option<String> = None;
            let purchases = tables::$purchases::list(store).await?;
            let uses = tables::$uses::list(store).await?;

            let mut used: BTreeMap<i32, f64> = BTreeMap::new();
            for change in uses.iter().filter(|change| !change.deleted.unwrap_or(false)) {
                if let Some(purchase_id) = change.$purchase_key {
                    *used.entry(purchase_id).or_default() += change.quantity_used.unwrap_or(0.0);
                }
            }

            // "We assume older purchases are used before newer ones."  A lot with no date is
            // taken last rather than first: it is more likely to be a lot nobody recorded
            // properly than the oldest thing in the cupboard.
            let mut lots: Vec<_> = purchases
                .iter()
                .filter(|purchase| !purchase.deleted.unwrap_or(false))
                .filter(|purchase| purchase.$ingredient_key == Some(ingredient_id))
                .collect();
            lots.sort_by_key(|purchase| (purchase.date_received.is_none(), purchase.date_received, purchase.id));

            for purchase in lots {
                let Some(received) = purchase.canonical_amount() else {
                    continue;
                };
                if received.unit.physical_quantity() != recipe_measure {
                    // Skip over this purchase if it's not the right physical quantity.
                    stock_measure = Some(received.unit.physical_quantity().to_owned());
                    continue;
                }
                let remaining = received.quantity - used.get(&purchase.id).copied().unwrap_or(0.0);
                if is_nothing(remaining) || remaining < 0.0 {
                    continue;
                }

                let taken = remaining.min(wanted.quantity);
                let mut use_row = $use_row {
                    date: Some(today),
                    quantity_used: Some(taken),
                    $purchase_key: Some(purchase.id),
                    brew_log_id: Some(brew_log_id),
                    name: Some(format!("Use of {} in {}", ingredient_name.unwrap_or_default(), recipe_name)),
                    ..Default::default()
                };
                use_row.set_reason(Some(bt_model::enums::StockUseReason::Used));
                tables::$uses::insert(store, &use_row).await?;

                wanted.quantity -= taken;
                if is_nothing(wanted.quantity) {
                    return Ok(None);
                }
            }

            // Either the lots did not cover it, or the only lots there were measured something
            // else.  Both are for the brewer to sort out, so both are reported.
            if is_nothing(wanted.quantity) && stock_measure.is_none() {
                return Ok(None);
            }
            Ok(Some(Unaccounted {
                kind: $kind,
                ingredient_id,
                ingredient_name: ingredient_name.map(str::to_owned),
                not_taken_from_stock: wanted.quantity,
                recipe_measure: recipe_measure.to_owned(),
                stock_measure,
            }))
        }
    };
}

reduce_for!(
    reduce_fermentable,
    Kind::Fermentable,
    fermentable_stock_purchase,
    fermentable_stock_use,
    FermentableStockUseRow,
    fermentable_id,
    fermentable_purchase_id
);
reduce_for!(reduce_hop, Kind::Hop, hop_stock_purchase, hop_stock_use, HopStockUseRow, hop_id, hop_purchase_id);
reduce_for!(reduce_misc, Kind::Misc, misc_stock_purchase, misc_stock_use, MiscStockUseRow, misc_id, misc_purchase_id);
reduce_for!(
    reduce_yeast,
    Kind::Yeast,
    yeast_stock_purchase,
    yeast_stock_use,
    YeastStockUseRow,
    yeast_id,
    yeast_purchase_id
);

/// Take everything a recipe uses out of stock, against the brew log that used it.
///
/// Ported from `MainWindow::Private::reduceInventory` (`MainWindow.cpp:888`), which walks the
/// four kinds of addition in this order.  What comes back is what could not be taken: the C++
/// shows the same list in a warning box and leaves the brewer to adjust by hand.
///
/// A deleted addition is skipped, as it is everywhere else -- taking a hop out of a recipe means
/// it is not in the recipe, so brewing it does not use any.
pub async fn reduce_for_brew(
    store: &Store,
    recipe: &bt_model::recipe::Recipe,
    brew_log_id: i32,
    today: NaiveDate,
) -> Result<Vec<Unaccounted>, StoreError> {
    let mut unaccounted = Vec::new();
    let recipe_name = recipe.name().to_owned();

    macro_rules! reduce_each {
        ($additions:expr, $reduce:ident) => {
            for addition in $additions.iter().filter(|addition| !addition.addition.deleted.unwrap_or(false)) {
                let Some(ingredient) = addition.ingredient.as_ref() else {
                    continue;
                };
                let Some(wanted) = addition.addition.canonical_amount() else {
                    continue;
                };
                if is_nothing(wanted.quantity) {
                    continue;
                }
                if let Some(short) =
                    $reduce(store, ingredient.id, ingredient.name.as_deref(), wanted, brew_log_id, &recipe_name, today)
                        .await?
                {
                    unaccounted.push(short);
                }
            }
        };
    }

    reduce_each!(recipe.fermentables, reduce_fermentable);
    reduce_each!(recipe.hops, reduce_hop);
    reduce_each!(recipe.miscs, reduce_misc);
    reduce_each!(recipe.yeasts, reduce_yeast);

    Ok(unaccounted)
}
