// SPDX-License-Identifier: GPL-3.0-or-later
//
// bt-model/src/recipe.rs is part of Brewtarget, and is copyright the following authors 2026:
//   • The Brewtarget contributors
//
// Brewtarget is free software: you can redistribute it and/or modify it under the terms of the GNU General Public
// License as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later
// version.  See <http://www.gnu.org/licenses/>.

//! A recipe and everything hanging off it.
//!
//! Ported from `src/model/Recipe.cpp` and the `RecipeAddition*` classes.
//!
//! A `recipe` row on its own says very little: the hops, fermentables, miscs and yeasts live in
//! their own tables, and the mash, boil and fermentation are separate objects the recipe points
//! at.  Nothing can be calculated from the row alone, so the aggregate here is what the
//! calculations are actually given.
//!
//! Note what is *not* here: an addition holds its own quantity and unit and refers to the
//! ingredient, rather than copying it.  Two recipes using the same hop share that hop's row, so
//! correcting its alpha acid corrects both.

use bt_measure::{Amount, Unit};
use utoipa::ToSchema;

use crate::enums::{RecipeAdditionStage, UnknownValue};
use crate::tables::*;

/// One ingredient added to a recipe, with the ingredient it refers to.
///
/// Ported from `RecipeAdditionBase`.  The `addition` row carries how much and when; the
/// `ingredient` row carries what it is.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize, ToSchema)]
pub struct Addition<Row, Ingredient> {
    pub addition: Row,
    /// `None` when the ingredient row is missing, which a foreign key should prevent but a
    /// hand-edited database may not.
    pub ingredient: Option<Ingredient>,
}

/// What a new recipe starts out as.
///
/// Ported from the defaults `MainWindow::newRecipe` reads out of the settings, with the C++
/// class constants as the fallbacks: `Recipe::default_batchSize_l`,
/// `Recipe::default_efficiency_pct`, `Boil::default_preBoilSize_l` and
/// `Boil::default_boilTime_mins`.  A caller that has the user's preferences to hand passes them
/// instead.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
pub struct NewRecipe {
    /// What to call it.  The one thing the Qt application asks for.
    pub name: String,
    #[serde(default = "default_batch_size_l")]
    pub batch_size_l: f64,
    #[serde(default = "default_efficiency_pct")]
    pub efficiency_pct: f64,
    #[serde(default = "default_pre_boil_size_l")]
    pub pre_boil_size_l: f64,
    #[serde(default = "default_boil_time_mins")]
    pub boil_time_mins: f64,
    /// The equipment to use, which overrides the batch and pre-boil sizes with its own, exactly
    /// as the C++ does with the default equipment from the settings.
    #[serde(default)]
    pub equipment_id: Option<i32>,
}

/// `Recipe::default_batchSize_l` -- five US gallons.
fn default_batch_size_l() -> f64 {
    18.93
}

/// `Recipe::default_efficiency_pct`.
fn default_efficiency_pct() -> f64 {
    70.0
}

/// `Boil::default_preBoilSize_l` -- 6.2 US gallons.
fn default_pre_boil_size_l() -> f64 {
    23.47
}

/// `Boil::default_boilTime_mins`.
fn default_boil_time_mins() -> f64 {
    60.0
}

impl NewRecipe {
    /// A recipe with nothing said about it but its name.
    pub fn named(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            batch_size_l: default_batch_size_l(),
            efficiency_pct: default_efficiency_pct(),
            pre_boil_size_l: default_pre_boil_size_l(),
            boil_time_mins: default_boil_time_mins(),
            equipment_id: None,
        }
    }
}

/// A recipe with everything needed to calculate from it.
///
/// Ported from the object graph `Recipe` assembles in the C++.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize, ToSchema)]
pub struct Recipe {
    pub row: RecipeRow,
    pub fermentables: Vec<Addition<FermentableInRecipeRow, FermentableRow>>,
    pub hops: Vec<Addition<HopInRecipeRow, HopRow>>,
    pub miscs: Vec<Addition<MiscInRecipeRow, MiscRow>>,
    pub yeasts: Vec<Addition<YeastInRecipeRow, YeastRow>>,
    pub equipment: Option<EquipmentRow>,
    pub style: Option<StyleRow>,
    /// The water this recipe starts from, and the water it is aiming at.
    pub water_base: Option<WaterRow>,
    pub water_target: Option<WaterRow>,
    /// The mash and its steps, in step order.
    pub mash: Option<(MashRow, Vec<MashStepRow>)>,
    pub boil: Option<(BoilRow, Vec<BoilStepRow>)>,
    pub fermentation: Option<(FermentationRow, Vec<FermentationStepRow>)>,
    pub instructions: Vec<InstructionRow>,
    /// The record of each time this recipe was actually brewed, oldest first.
    ///
    /// A brew log is a measurement, not a plan: it says what the gravities and volumes came out
    /// at on the day, which is why it hangs off the recipe rather than changing it.
    pub brew_logs: Vec<BrewLogRow>,
}

impl Recipe {
    pub fn id(&self) -> i32 {
        self.row.id
    }

    pub fn name(&self) -> &str {
        self.row.name.as_deref().unwrap_or_default()
    }

    /// Whether the recipe is locked against editing.
    ///
    /// Ported from `LockablePropertyBase`.  A locked recipe is one that has been brewed and is
    /// being kept as a record, so editing it would rewrite history.
    pub fn is_locked(&self) -> bool {
        self.row.locked.unwrap_or(false)
    }

    pub fn is_deleted(&self) -> bool {
        self.row.deleted.unwrap_or(false)
    }

    /// The recipe this one was derived from, if any.
    ///
    /// A recipe is its own ancestor when it has never been superseded, which is what
    /// `migrate_to_10` set up, so that case reads as "no ancestor" here.
    pub fn ancestor_id(&self) -> Option<i32> {
        self.row.ancestor_id.filter(|ancestor| *ancestor != self.row.id)
    }

    /// Every addition that is not marked deleted, by stage.
    pub fn hops_at(&self, stage: RecipeAdditionStage) -> impl Iterator<Item = &Addition<HopInRecipeRow, HopRow>> {
        self.hops.iter().filter(move |addition| {
            !addition.addition.deleted.unwrap_or(false) && addition.addition.stage().ok().flatten() == Some(stage)
        })
    }

    pub fn fermentables_at(
        &self,
        stage: RecipeAdditionStage,
    ) -> impl Iterator<Item = &Addition<FermentableInRecipeRow, FermentableRow>> {
        self.fermentables.iter().filter(move |addition| {
            !addition.addition.deleted.unwrap_or(false) && addition.addition.stage().ok().flatten() == Some(stage)
        })
    }

    /// The mash steps in the order they are carried out.
    pub fn mash_steps(&self) -> &[MashStepRow] {
        self.mash.as_ref().map_or(&[], |(_, steps)| steps.as_slice())
    }

    pub fn boil_steps(&self) -> &[BoilStepRow] {
        self.boil.as_ref().map_or(&[], |(_, steps)| steps.as_slice())
    }

    pub fn fermentation_steps(&self) -> &[FermentationStepRow] {
        self.fermentation.as_ref().map_or(&[], |(_, steps)| steps.as_slice())
    }
}

/// How much of an ingredient an addition calls for.
///
/// The four addition tables share these columns, inherited from `INGREDIENT_AMOUNT_COMMON_FIELDS`
/// in `ObjectStoreTyped.cpp`.
pub trait IngredientAmount {
    /// What the ingredient this is an addition of is measured in -- mass for a hop, volume for
    /// water.  `defaultMeasure` in each model class: `Fermentable.h`, `Hop.h`, `Misc.h`,
    /// `Yeast.h`, `Water.h`.
    const DEFAULT_MEASURE: &'static str;

    fn quantity(&self) -> Option<f64>;
    fn unit(&self) -> Option<Unit>;

    /// The amount as given.
    ///
    /// A row that records how much but not in what is read in the canonical unit for whatever the
    /// ingredient is measured in, which is what `IngredientAmount`'s constructor in
    /// `src/model/IngredientAmount.h` does when the bundle has a quantity and no unit.  BeerXML
    /// arrives that way: it has an `AMOUNT` and specifies that it is in kilograms or litres,
    /// with no element to say which.
    fn amount(&self) -> Option<Amount> {
        let unit = match self.unit() {
            Some(unit) => unit,
            None => Unit::canonical_for(Self::DEFAULT_MEASURE)?,
        };
        Some(Amount { quantity: self.quantity()?, unit })
    }

    /// The amount converted to the canonical unit for whatever it measures: kilograms for a mass,
    /// litres for a volume.  Values are held canonically and converted at the edges, as
    /// `src/measurement/` does.
    fn canonical_amount(&self) -> Option<Amount> {
        let amount = self.amount()?;
        Some(amount.unit.to_canonical(amount.quantity))
    }
}

macro_rules! ingredient_amount {
    ($($row:ty => $measure:literal),+ $(,)?) => {
        $(
            impl IngredientAmount for $row {
                const DEFAULT_MEASURE: &'static str = $measure;

                fn quantity(&self) -> Option<f64> {
                    self.quantity
                }

                fn unit(&self) -> Option<Unit> {
                    <$row>::unit(self)
                }
            }
        )+
    };
}

// Every ingredient that can be added to a recipe is weighed; only water is measured by volume,
// and water is not an addition.
ingredient_amount!(
    FermentableInRecipeRow => "Mass",
    HopInRecipeRow => "Mass",
    MiscInRecipeRow => "Mass",
    YeastInRecipeRow => "Mass",
    FermentableStockPurchaseRow => "Mass",
    HopStockPurchaseRow => "Mass",
    MiscStockPurchaseRow => "Mass",
    YeastStockPurchaseRow => "Mass",
);

/// The stage an addition belongs to, surfacing a value the database holds but this version does
/// not recognise rather than silently dropping the addition.
pub fn stage_of<Row>(addition: &Addition<Row, impl Sized>) -> Result<Option<RecipeAdditionStage>, UnknownValue>
where
    Row: HasStage,
{
    addition.addition.stage_value()
}

/// Implemented by the addition rows, all of which carry a `stage` column.
pub trait HasStage {
    fn stage_value(&self) -> Result<Option<RecipeAdditionStage>, UnknownValue>;
}

macro_rules! has_stage {
    ($($row:ty),+ $(,)?) => {
        $(
            impl HasStage for $row {
                fn stage_value(&self) -> Result<Option<RecipeAdditionStage>, UnknownValue> {
                    <$row>::stage(self)
                }
            }
        )+
    };
}

has_stage!(FermentableInRecipeRow, HopInRecipeRow, MiscInRecipeRow, YeastInRecipeRow);
