// SPDX-License-Identifier: GPL-3.0-or-later
//
// bt-store/src/recipes.rs is part of Brewtarget, and is copyright the following authors 2026:
//   • The Brewtarget contributors
//
// Brewtarget is free software: you can redistribute it and/or modify it under the terms of the GNU General Public
// License as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later
// version.  See <http://www.gnu.org/licenses/>.

//! Assembling a whole recipe out of the tables it is spread across.
//!
//! A `recipe` row says very little on its own: the additions live in four other tables, and the
//! mash, boil and fermentation are separate objects with their own steps.  This puts the graph
//! back together so the calculations have something to work from.

use bt_model::recipe::{Addition, NewRecipe, Recipe};
pub use bt_model::stock::Brewed;
use bt_model::tables::*;
use chrono::NaiveDate;

use crate::{Store, StoreError, dispatch, tables};

/// Fetch rows of one table whose `column` matches `id`, in `order_by` order.
/// Every column of a table, named and aliased in the case the schema declares it in.
///
/// PostgreSQL folds an unquoted identifier to lower case, so `SELECT *` hands back a column the
/// row struct will not recognise.  The generated repositories deal with this; these queries are
/// written here, so they have to deal with it too.
fn selected(table: &str) -> String {
    bt_model::tables::columns_of(table)
        .unwrap_or_default()
        .iter()
        .map(|column| format!("{column} AS {{q}}{column}{{q}}"))
        .collect::<Vec<_>>()
        .join(", ")
}

/// The rows of a table belonging to one owner, in order.
///
/// Rows marked deleted are left out.  For a recipe addition that is not a tidying-up but the
/// whole meaning of the flag: taking a hop out of a recipe marks its addition deleted, and
/// counting it afterwards would mean the hop was never really removed.  `Recipe.cpp` says as
/// much where it counts them -- "we want to exclude deleted RecipeAdditions".
macro_rules! fetch_children {
    ($store:expr, $row:ty, $table:expr, $column:expr, $id:expr, $order_by:expr) => {{
        let sql = $store.placeholders(&format!(
            "SELECT {} FROM {} WHERE {} = ? AND (deleted IS NULL OR deleted = FALSE) ORDER BY {}",
            selected($table),
            $table,
            $column,
            $order_by,
        ));
        dispatch!($store, |pool| { sqlx::query_as::<_, $row>(&sql).bind($id).fetch_all(pool).await? })
    }};
}

/// Pair each addition with the ingredient row it refers to.
///
/// An addition whose ingredient is missing is kept, with `None` for the ingredient: a foreign key
/// should make that impossible, but a hand-edited database is not obliged to be consistent, and
/// dropping the addition silently would change the recipe.
async fn with_ingredients<Row, Ingredient, F, Fut>(
    additions: Vec<Row>,
    ingredient_id: impl Fn(&Row) -> Option<i32>,
    fetch: F,
) -> Result<Vec<Addition<Row, Ingredient>>, StoreError>
where
    F: Fn(i32) -> Fut,
    Fut: std::future::Future<Output = Result<Option<Ingredient>, StoreError>>,
{
    let mut result = Vec::with_capacity(additions.len());
    for addition in additions {
        let ingredient = match ingredient_id(&addition) {
            Some(id) => fetch(id).await?,
            None => None,
        };
        result.push(Addition { addition, ingredient });
    }
    Ok(result)
}

/// Read a whole recipe, or `None` if there is no such row.
pub async fn load(store: &Store, id: i32) -> Result<Option<Recipe>, StoreError> {
    let Some(row) = tables::recipe::get(store, id).await? else {
        return Ok(None);
    };

    let fermentable_rows: Vec<FermentableInRecipeRow> =
        fetch_children!(store, FermentableInRecipeRow, "fermentable_in_recipe", "recipe_id", id, "id");
    let hop_rows: Vec<HopInRecipeRow> = fetch_children!(store, HopInRecipeRow, "hop_in_recipe", "recipe_id", id, "id");
    let misc_rows: Vec<MiscInRecipeRow> =
        fetch_children!(store, MiscInRecipeRow, "misc_in_recipe", "recipe_id", id, "id");
    let yeast_rows: Vec<YeastInRecipeRow> =
        fetch_children!(store, YeastInRecipeRow, "yeast_in_recipe", "recipe_id", id, "id");

    let fermentables =
        with_ingredients(fermentable_rows, |row| row.fermentable_id, |id| tables::fermentable::get(store, id)).await?;
    let hops = with_ingredients(hop_rows, |row| row.hop_id, |id| tables::hop::get(store, id)).await?;
    let miscs = with_ingredients(misc_rows, |row| row.misc_id, |id| tables::misc::get(store, id)).await?;
    let yeasts = with_ingredients(yeast_rows, |row| row.yeast_id, |id| tables::yeast::get(store, id)).await?;

    let equipment = match row.equipment_id {
        Some(id) => tables::equipment::get(store, id).await?,
        None => None,
    };
    let style = match row.style_id {
        Some(id) => tables::style::get(store, id).await?,
        None => None,
    };
    // The water the recipe starts from and the water it is aiming at.  Both are profiles in
    // their own right, which is why they are rows of `water` rather than columns here.
    let water_base = match row.water_base {
        Some(id) => tables::water::get(store, id).await?,
        None => None,
    };
    let water_target = match row.water_target {
        Some(id) => tables::water::get(store, id).await?,
        None => None,
    };

    // Each of these is an object with its own ordered steps, so the row is fetched first and the
    // steps only if it is really there.
    let mash = match row.mash_id {
        Some(mash_id) => match tables::mash::get(store, mash_id).await? {
            Some(mash) => {
                Some((mash, fetch_children!(store, MashStepRow, "mash_step", "mash_id", mash_id, "step_number")))
            }
            None => None,
        },
        None => None,
    };
    let boil = match row.boil_id {
        Some(boil_id) => match tables::boil::get(store, boil_id).await? {
            Some(boil) => {
                Some((boil, fetch_children!(store, BoilStepRow, "boil_step", "boil_id", boil_id, "step_number")))
            }
            None => None,
        },
        None => None,
    };
    let fermentation = match row.fermentation_id {
        Some(fermentation_id) => match tables::fermentation::get(store, fermentation_id).await? {
            Some(fermentation) => Some((
                fermentation,
                fetch_children!(
                    store,
                    FermentationStepRow,
                    "fermentation_step",
                    "fermentation_id",
                    fermentation_id,
                    "step_number"
                ),
            )),
            None => None,
        },
        None => None,
    };

    let instructions: Vec<InstructionRow> =
        fetch_children!(store, InstructionRow, "instruction", "recipe_id", id, "step_number");

    let brew_logs: Vec<BrewLogRow> = fetch_children!(store, BrewLogRow, "brew_log", "recipe_id", id, "brew_date, name");

    Ok(Some(Recipe {
        row,
        fermentables,
        hops,
        miscs,
        yeasts,
        equipment,
        style,
        water_base,
        water_target,
        mash,
        boil,
        fermentation,
        instructions,
        brew_logs,
    }))
}

/// Delete every row of `table` whose `column` matches `id`.
async fn delete_children(store: &Store, table: &str, column: &str, id: i32) -> Result<(), StoreError> {
    let sql = store.placeholders(&format!("DELETE FROM {table} WHERE {column} = ?"));
    dispatch!(store, |pool| {
        sqlx::query(&sql).bind(id).execute(pool).await?;
    });
    Ok(())
}

/// Replace a recipe's instructions with the ones given.
///
/// Ported from the `m_instructions.removeAll()` at the top of `Recipe::generateInstructions`: a
/// recipe owns its instructions outright, so writing a fresh sheet throws the old one away
/// rather than marking it deleted and leaving it to accumulate.
pub async fn set_instructions(
    store: &Store,
    recipe_id: i32,
    rows: &[InstructionRow],
) -> Result<Vec<InstructionRow>, StoreError> {
    delete_children(store, "instruction", "recipe_id", recipe_id).await?;
    let mut stored = Vec::with_capacity(rows.len());
    for row in rows {
        let row = InstructionRow { recipe_id: Some(recipe_id), ..row.clone() };
        let id = tables::instruction::insert(store, &row).await?;
        stored.push(InstructionRow { id, ..row });
    }
    Ok(stored)
}

/// How many recipes point at a mash, boil or fermentation.
async fn recipes_using(store: &Store, column: &str, id: i32) -> Result<i64, StoreError> {
    let sql = store.placeholders(&format!("SELECT COUNT(*) FROM recipe WHERE {column} = ?"));
    Ok(dispatch!(store, |pool| { sqlx::query_scalar::<_, i64>(&sql).bind(id).fetch_one(pool).await? }))
}

/// Delete a mash, boil or fermentation along with its steps.
async fn delete_step_owner(
    store: &Store,
    table: &str,
    step_table: &str,
    column: &str,
    id: i32,
) -> Result<(), StoreError> {
    delete_children(store, step_table, column, id).await?;
    let sql = store.placeholders(&format!("DELETE FROM {table} WHERE id = ?"));
    dispatch!(store, |pool| {
        sqlx::query(&sql).bind(id).execute(pool).await?;
    });
    Ok(())
}

/// Create a recipe, along with the boil and fermentation it is assumed to have.
///
/// Ported from `MainWindow::newRecipe`.  A recipe is not one row: the C++ gives every new recipe
/// a boil and a fermentation of its own, because the rest of the application assumes they are
/// there.  The boil gets the standard three-step profile, and the fermentation a single primary
/// step -- without which the recipe could not be written to a `.beer` or BeerJSON file at all,
/// both of which require a fermentation to have at least one step.
///
/// The names the C++ gives these ("Automatically-created Boil for ...") are kept as it writes
/// them.  That has a consequence: `delete` only cleans up an *unnamed* mash, boil or
/// fermentation, so a profile created here outlives the recipe it was created for.  The C++
/// behaves the same way for the same reason, and changing it would mean a recipe's profile
/// disappearing from under a second recipe that had since been pointed at it.
pub async fn create(store: &Store, new: &NewRecipe) -> Result<Recipe, StoreError> {
    let name = new.name.trim();
    if name.is_empty() {
        return Err(StoreError::Invalid("a recipe needs a name".to_owned()));
    }

    //
    // Equipment, where there is some, has the last word on the volumes: the C++ overwrites the
    // settings' batch size with the kit's as soon as it has one.  It takes the pre-boil size
    // from `Equipment::defaultPreBoilSize_l`, which re-derives the figure from the batch size
    // when the kit's own was itself derived for a 60 minute boil.  That adjustment is not made
    // here -- the kit's figure is used as it stands, which is the branch the C++ takes for any
    // kit a user set up themselves -- and the volumes are editable afterwards either way.
    //
    let equipment = match new.equipment_id {
        Some(id) => tables::equipment::get(store, id).await?,
        None => None,
    };
    let batch_size_l = equipment.as_ref().and_then(|kit| kit.fv_batch_size_l).unwrap_or(new.batch_size_l);
    let pre_boil_size_l = equipment.as_ref().and_then(|kit| kit.kettle_boil_size_l).unwrap_or(new.pre_boil_size_l);

    let boil = BoilRow {
        name: Some(format!("Automatically-created Boil for {name}")),
        pre_boil_size_l: Some(pre_boil_size_l),
        ..BoilRow::default()
    };
    let boil_id = tables::boil::insert(store, &boil).await?;

    // The standard profile is three steps -- ramp up, boil, cool down -- and the boil time is
    // the length of the middle one.
    let surroundings = bt_model::boil::Surroundings { recipe_name: name.to_owned(), ..Default::default() };
    let mut steps = Vec::new();
    bt_model::boil::ensure_standard_profile(&mut steps, &surroundings);
    bt_model::boil::set_boil_time_mins(&mut steps, &surroundings, new.boil_time_mins);
    for (position, step) in steps.iter_mut().enumerate() {
        step.boil_id = Some(boil_id);
        step.step_number = Some(position as i32 + 1);
        tables::boil_step::insert(store, step).await?;
    }

    let fermentation = FermentationRow {
        name: Some(format!("Automatically-created Fermentation for {name}")),
        ..FermentationRow::default()
    };
    let fermentation_id = tables::fermentation::insert(store, &fermentation).await?;
    let primary = FermentationStepRow {
        name: Some(format!("Primary fermentation for {name}")),
        step_number: Some(1),
        fermentation_id: Some(fermentation_id),
        ..FermentationStepRow::default()
    };
    tables::fermentation_step::insert(store, &primary).await?;

    let row = RecipeRow {
        name: Some(name.to_owned()),
        batch_size: Some(batch_size_l),
        efficiency: Some(new.efficiency_pct),
        boil_id: Some(boil_id),
        fermentation_id: Some(fermentation_id),
        equipment_id: new.equipment_id,
        ..RecipeRow::default()
    };
    let id = tables::recipe::insert(store, &row).await?;

    load(store, id).await?.ok_or_else(|| StoreError::Invalid(format!("recipe {id} vanished after being stored")))
}

/// Copy a recipe.
///
/// Ported from `Recipe`'s copy constructor (`Recipe.cpp:2424`), which is careful about what it
/// does and does not duplicate.  The additions are deep-copied, because they belong to the
/// recipe; the style, equipment, mash, boil, fermentation and waters are *referred to*, not
/// duplicated -- "we do want to refer to the same style as the Recipe we're copying", and the
/// same for each of the others.  The date becomes today, since "when you copy a recipe, you
/// typically want the copy to have today's date".
///
/// The brew logs come too, as they do in the C++: an `OwnedSet` copy is a deep copy, and the
/// brew logs are one of the sets the recipe owns.
///
/// The copy is not locked and has no ancestor, neither being something the copy constructor
/// carries over.  Its name is the next in the series: "Best Bitter" copies to "Best Bitter (1)".
pub async fn copy(store: &Store, id: i32, today: NaiveDate) -> Result<Recipe, StoreError> {
    let original = load(store, id).await?.ok_or_else(|| StoreError::Invalid(format!("no recipe with id {id}")))?;

    let taken: Vec<String> = tables::recipe::list(store)
        .await?
        .into_iter()
        .filter(|row| !row.deleted.unwrap_or(false))
        .filter_map(|row| row.name)
        .collect();
    let name = bt_model::naming::unused_name(original.row.name.as_deref().unwrap_or_default(), &taken);

    let row = RecipeRow {
        id: 0,
        name: Some(name),
        date: Some(today),
        locked: None,
        ancestor_id: None,
        ..original.row.clone()
    };
    let new_id = tables::recipe::insert(store, &row).await?;
    copy_additions(store, &original, new_id, true).await?;

    load(store, new_id)
        .await?
        .ok_or_else(|| StoreError::Invalid(format!("recipe {new_id} vanished after being stored")))
}

/// Copy a recipe's additions, and -- where asked -- its brew logs, onto a new recipe row.
///
/// The additions are deep-copied because they belong to the recipe; `id: 0` lets the database
/// assign a key rather than the copy fighting the original for one.
async fn copy_additions(store: &Store, original: &Recipe, new_id: i32, brew_logs: bool) -> Result<(), StoreError> {
    for addition in &original.fermentables {
        let copied = FermentableInRecipeRow { id: 0, recipe_id: Some(new_id), ..addition.addition.clone() };
        tables::fermentable_in_recipe::insert(store, &copied).await?;
    }
    for addition in &original.hops {
        let copied = HopInRecipeRow { id: 0, recipe_id: Some(new_id), ..addition.addition.clone() };
        tables::hop_in_recipe::insert(store, &copied).await?;
    }
    for addition in &original.miscs {
        let copied = MiscInRecipeRow { id: 0, recipe_id: Some(new_id), ..addition.addition.clone() };
        tables::misc_in_recipe::insert(store, &copied).await?;
    }
    for addition in &original.yeasts {
        let copied = YeastInRecipeRow { id: 0, recipe_id: Some(new_id), ..addition.addition.clone() };
        tables::yeast_in_recipe::insert(store, &copied).await?;
    }
    if brew_logs {
        for log in &original.brew_logs {
            let copied = BrewLogRow { id: 0, recipe_id: Some(new_id), ..log.clone() };
            tables::brew_log::insert(store, &copied).await?;
        }
    }
    Ok(())
}

/// Take a snapshot of a recipe: the previous version it can be compared with, and later
/// descended from.
///
/// Ported from `RecipeUtils::prepareForPropertyChange`.  The recipe is deep-copied, but its brew
/// logs are *moved* rather than copied -- they record what was actually brewed, which is the
/// snapshot's state, not the recipe's next one.  The copy becomes the recipe's ancestor, so the
/// recipe now descends from what it used to be.
///
/// Returns the snapshot's key.
pub async fn snapshot(store: &Store, recipe_id: i32, today: NaiveDate) -> Result<i32, StoreError> {
    let original =
        load(store, recipe_id).await?.ok_or_else(|| StoreError::Invalid(format!("no recipe with id {recipe_id}")))?;

    // Same name, today's date, unlocked and ancestor-less, exactly as the copy constructor makes
    // it: the snapshot is a leaf of the version chain.
    let row = RecipeRow {
        id: 0,
        name: original.row.name.clone(),
        date: Some(today),
        locked: None,
        ancestor_id: None,
        ..original.row.clone()
    };
    let snapshot_id = tables::recipe::insert(store, &row).await?;
    copy_additions(store, &original, snapshot_id, false).await?;

    // Move the brew logs onto the snapshot, then point the recipe at it.
    for log in &original.brew_logs {
        let mut moved = log.clone();
        moved.recipe_id = Some(snapshot_id);
        tables::brew_log::update(store, &moved).await?;
    }
    let mut edited = original.row.clone();
    edited.ancestor_id = Some(snapshot_id);
    tables::recipe::update(store, &edited).await?;

    Ok(snapshot_id)
}

/// The recipes a recipe descends from, oldest first, by walking `ancestor_id`.
///
/// Ported from `Recipe::ancestors`, which stops at a recipe that is its own ancestor or has none.
pub async fn ancestors(store: &Store, recipe_id: i32) -> Result<Vec<RecipeRow>, StoreError> {
    let mut chain = Vec::new();
    let mut current = recipe_id;
    // A cycle cannot loop forever because each step moves to a different key, and the database
    // has finitely many recipes; the self-ancestor and null cases both end the walk.
    while let Some(recipe) = tables::recipe::get(store, current).await? {
        let Some(ancestor) = recipe.ancestor_id.filter(|ancestor| *ancestor != current) else {
            break;
        };
        let Some(previous) = tables::recipe::get(store, ancestor).await? else {
            break;
        };
        chain.push(previous);
        current = ancestor;
    }
    Ok(chain)
}

/// The recipes that descend from a recipe: the snapshots newer versions were cut from it as.
pub async fn descendants(store: &Store, recipe_id: i32) -> Result<Vec<RecipeRow>, StoreError> {
    let sql = store.placeholders("SELECT * FROM recipe WHERE ancestor_id = ? AND (deleted IS NULL OR deleted = FALSE)");
    Ok(dispatch!(store, |pool| { sqlx::query_as::<_, RecipeRow>(&sql).bind(recipe_id).fetch_all(pool).await? }))
}

/// The recipes that have been superseded -- that some other, newer recipe descends from.  These
/// are the "snapshots" the recipe list hides unless asked to show them.
pub async fn superseded(store: &Store) -> Result<std::collections::BTreeSet<i32>, StoreError> {
    let sql = store.placeholders(
        "SELECT DISTINCT ancestor_id FROM recipe WHERE ancestor_id IS NOT NULL AND ancestor_id <> id AND (deleted IS NULL OR deleted = FALSE)",
    );
    Ok(dispatch!(store, |pool| { sqlx::query_scalar::<_, i32>(&sql).fetch_all(pool).await? }).into_iter().collect())
}

/// The recipes the list shows: not deleted, and not superseded when snapshots are hidden.
pub async fn list(store: &Store, show_snapshots: bool) -> Result<Vec<RecipeRow>, StoreError> {
    let rows = tables::recipe::list(store).await?;
    let superseded = if show_snapshots { std::collections::BTreeSet::new() } else { superseded(store).await? };
    Ok(rows.into_iter().filter(|row| !row.deleted.unwrap_or(false) && !superseded.contains(&row.id)).collect())
}

/// Brew a recipe: start a brew log for it, and take what it uses out of stock.
///
/// Ported from `MainWindow::brewItHelper`, which is two steps -- `createBrewLog` then
/// `reduceInventory` -- and this is the same two.  It is the one place the three subsystems
/// meet: the recipe says what goes in, the brew log records the day, and the inventory is
/// reduced by what the day consumed, each use written against the log that caused it.
///
/// Stock that could not be taken is reported rather than forced.  The C++ shows it in a warning
/// and carries on, because a lot measured by volume where the recipe asks for a mass, or a
/// cupboard with less in it than the recipe needs, is a disagreement only a person can settle.
/// `log` is the brew log to start, seeded from the recipe by `bt_calc::brewlog::defaults`.  It
/// is passed in rather than worked out here because the arithmetic belongs to `bt-calc` and the
/// store's business is storing; the caller has the recipe's figures to hand already.
pub async fn brew(store: &Store, recipe_id: i32, log: &BrewLogRow, today: NaiveDate) -> Result<Brewed, StoreError> {
    let recipe =
        load(store, recipe_id).await?.ok_or_else(|| StoreError::Invalid(format!("no recipe with id {recipe_id}")))?;

    let mut log = BrewLogRow { recipe_id: Some(recipe_id), ..log.clone() };
    if log.brew_date.is_none() {
        log.brew_date = Some(today);
    }
    let id = tables::brew_log::insert(store, &log).await?;
    log.id = id;

    let unaccounted = crate::inventory::reduce_for_brew(store, &recipe, id, today).await?;
    Ok(Brewed { brew_log: log, unaccounted })
}

/// Delete a recipe and everything it owns.
///
/// Ported from `Recipe::hardDeleteOwnedEntities` and `Recipe::hardDeleteOrphanedEntities`.
///
/// A recipe owns its additions, its brew logs and its instructions outright, so those go with it.
/// It does *not* own its mash, boil or fermentation -- those are profiles a user may reuse across
/// recipes.  The exception is an unnamed one used by no other recipe, which was created for this
/// recipe alone and would otherwise be left behind as an orphan.
///
/// When `cascade_ancestors` is set, the recipe's ancestors (its snapshots, the older versions it
/// descends from) are deleted too, which is the "Deletes all the snapshots too" option.
///
/// The order matters: the recipe row has to go before the mash can, or the foreign key still
/// pointing at it would refuse the delete.  That is why the C++ splits this into two steps too.
pub async fn delete(store: &Store, id: i32, cascade_ancestors: bool) -> Result<(), StoreError> {
    // The ancestors are collected first, while the chain is still intact, and deleted after the
    // recipe itself so the ancestor pointers between them do not matter.
    let ancestors = if cascade_ancestors {
        ancestors(store, id).await?.into_iter().map(|row| row.id).collect::<Vec<_>>()
    } else {
        Vec::new()
    };

    delete_one(store, id).await?;
    for ancestor in ancestors {
        delete_one(store, ancestor).await?;
    }
    Ok(())
}

/// Delete one recipe and everything it owns, leaving its ancestors alone.
async fn delete_one(store: &Store, id: i32) -> Result<(), StoreError> {
    let Some(recipe) = tables::recipe::get(store, id).await? else {
        return Ok(());
    };

    for (table, column) in OWNED_BY_RECIPE {
        delete_children(store, table, column, id).await?;
    }

    tables::recipe::delete(store, id).await?;

    // Now the recipe is gone, anything it was the only user of can be cleaned up.
    for (owner_id, table, step_table, step_column, recipe_column, name) in [
        (recipe.mash_id, "mash", "mash_step", "mash_id", "mash_id", mash_name(store, recipe.mash_id).await?),
        (recipe.boil_id, "boil", "boil_step", "boil_id", "boil_id", boil_name(store, recipe.boil_id).await?),
        (
            recipe.fermentation_id,
            "fermentation",
            "fermentation_step",
            "fermentation_id",
            "fermentation_id",
            fermentation_name(store, recipe.fermentation_id).await?,
        ),
    ] {
        let Some(owner_id) = owner_id else { continue };
        // A named profile is one the user meant to reuse, so it stays even if nothing else uses
        // it now.
        if !name.unwrap_or_default().is_empty() {
            continue;
        }
        if recipes_using(store, recipe_column, owner_id).await? == 0 {
            delete_step_owner(store, table, step_table, step_column, owner_id).await?;
        }
    }
    Ok(())
}

async fn mash_name(store: &Store, id: Option<i32>) -> Result<Option<String>, StoreError> {
    Ok(match id {
        Some(id) => tables::mash::get(store, id).await?.and_then(|row| row.name),
        None => None,
    })
}

async fn boil_name(store: &Store, id: Option<i32>) -> Result<Option<String>, StoreError> {
    Ok(match id {
        Some(id) => tables::boil::get(store, id).await?.and_then(|row| row.name),
        None => None,
    })
}

async fn fermentation_name(store: &Store, id: Option<i32>) -> Result<Option<String>, StoreError> {
    Ok(match id {
        Some(id) => tables::fermentation::get(store, id).await?.and_then(|row| row.name),
        None => None,
    })
}

/// The tables a recipe owns outright, and the column each names its recipe in.
///
/// These are the rows `delete` removes outright and the ones a locked recipe must not gain, lose
/// or change.  `recipe_id` is the same column in each, but it is kept per-table so the list reads
/// as the ownership it is rather than as a coincidence of naming.
pub const OWNED_BY_RECIPE: [(&str, &str); 6] = [
    ("fermentable_in_recipe", "recipe_id"),
    ("hop_in_recipe", "recipe_id"),
    ("misc_in_recipe", "recipe_id"),
    ("yeast_in_recipe", "recipe_id"),
    ("brew_log", "recipe_id"),
    ("instruction", "recipe_id"),
];

/// Whether a recipe is locked against editing.
pub async fn is_locked(store: &Store, recipe_id: i32) -> Result<bool, StoreError> {
    Ok(tables::recipe::get(store, recipe_id).await?.is_some_and(|row| row.locked.unwrap_or(false)))
}

/// The recipe a row of one of the owned tables belongs to, by the row's key.
///
/// `None` when the table is not one a recipe owns, or the row names no recipe.  The table name is
/// checked against [`OWNED_BY_RECIPE`] before it reaches the SQL, because it is interpolated.
pub async fn owning_recipe(store: &Store, table: &str, id: i32) -> Result<Option<i32>, StoreError> {
    let Some((_, column)) = OWNED_BY_RECIPE.iter().find(|(name, _)| *name == table) else {
        return Ok(None);
    };
    let sql = store.placeholders(&format!("SELECT {column} FROM {table} WHERE id = ?"));
    Ok(dispatch!(store, |pool| { sqlx::query_scalar::<_, i32>(&sql).bind(id).fetch_optional(pool).await? }))
}

/// Whether a recipe should be snapshotted before it is next changed: it has been brewed (has brew
/// logs), has not already spawned a version (no descendants), and is not locked.
///
/// Ported from `RecipeUtils::prepareForPropertyChange`, which skips exactly these cases.
pub async fn needs_snapshot(store: &Store, recipe_id: i32) -> Result<bool, StoreError> {
    let Some(recipe) = tables::recipe::get(store, recipe_id).await? else {
        return Ok(false);
    };
    if recipe.locked.unwrap_or(false) {
        return Ok(false);
    }
    let has_brew_logs = {
        let sql = store
            .placeholders("SELECT COUNT(*) FROM brew_log WHERE recipe_id = ? AND (deleted IS NULL OR deleted = FALSE)");
        dispatch!(store, |pool| { sqlx::query_scalar::<_, i64>(&sql).bind(recipe_id).fetch_one(pool).await? }) > 0
    };
    if !has_brew_logs {
        return Ok(false);
    }
    let has_descendants = {
        let sql = store
            .placeholders("SELECT COUNT(*) FROM recipe WHERE ancestor_id = ? AND (deleted IS NULL OR deleted = FALSE)");
        dispatch!(store, |pool| { sqlx::query_scalar::<_, i64>(&sql).bind(recipe_id).fetch_one(pool).await? }) > 0
    };
    Ok(!has_descendants)
}

/// The profile a mash, boil or fermentation step belongs to, by the step's key.
pub async fn step_owner(store: &Store, table: &str, id: i32) -> Result<Option<i32>, StoreError> {
    let Some(column) = step_owner_column(table) else {
        return Ok(None);
    };
    let sql = store.placeholders(&format!("SELECT {column} FROM {table} WHERE id = ?"));
    Ok(dispatch!(store, |pool| { sqlx::query_scalar::<_, i32>(&sql).bind(id).fetch_optional(pool).await? }))
}

/// The recipes that use the profile a mash, boil or fermentation step belongs to.
///
/// A step is not owned by a recipe directly -- its profile is, and a profile may be used by
/// several recipes -- so editing a step can version more than one recipe.
pub async fn recipes_using_profile(store: &Store, table: &str, owner_id: i32) -> Result<Vec<i32>, StoreError> {
    let Some(recipe_column) = step_owner_column(table) else {
        return Ok(Vec::new());
    };
    let sql = store.placeholders(&format!(
        "SELECT id FROM recipe WHERE {recipe_column} = ? AND (deleted IS NULL OR deleted = FALSE)"
    ));
    Ok(dispatch!(store, |pool| { sqlx::query_scalar::<_, i32>(&sql).bind(owner_id).fetch_all(pool).await? }))
}

/// The column a step table names its profile in, and the matching column on `recipe`.
fn step_owner_column(table: &str) -> Option<&'static str> {
    match table {
        "mash_step" => Some("mash_id"),
        "boil_step" => Some("boil_id"),
        "fermentation_step" => Some("fermentation_id"),
        _ => None,
    }
}
