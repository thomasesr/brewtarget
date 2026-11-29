// SPDX-License-Identifier: GPL-3.0-or-later
//
// bt-ui/src/views/additions.rs is part of Brewtarget, and is copyright the following authors 2026:
//   • The Brewtarget contributors
//
// Brewtarget is free software: you can redistribute it and/or modify it under the terms of the GNU General Public
// License as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later
// version.  See <http://www.gnu.org/licenses/>.
//
// Columns ported from src/qtModels/tableModels/RecipeAddition*TableModel.cpp

//! What goes into a recipe.
//!
//! One tab per kind of addition, with the columns the matching Qt table shows.  An addition is
//! two things at once -- how much of what, and when -- so every one of these mixes columns read
//! from the ingredient with columns read from the addition itself.

use bt_calc::recipe::Calculated;
use bt_model::recipe::{Addition, IngredientAmount, Recipe};
use bt_model::tables::{FermentableInRecipeRow, FermentableRow, MiscInRecipeRow, MiscRow};
use dioxus::prelude::*;

use super::dialog::{DialogKind, Open};
use super::format::{NOTHING, color_srm, label, number, percent, text};
use super::table::{Align, Cells, Column};
use crate::Client;
use crate::route::Route;
/// How much of an ingredient an addition calls for, in the unit it was recorded in.
///
/// Amounts are stored as given rather than converted, because the unit chosen is part of what the
/// recipe says: 15 g of hops reads differently from 0.015 kg.
fn amount<Row: IngredientAmount, Ingredient>(addition: &Addition<Row, Ingredient>) -> String {
    match addition.addition.amount() {
        Some(amount) => format!("{} {}", number(Some(amount.quantity), 3), amount.unit.name()),
        None => NOTHING.to_owned(),
    }
}

/// When in the brew an addition is made.
fn stage<Row: bt_model::recipe::HasStage, Ingredient>(addition: &Addition<Row, Ingredient>) -> String {
    label(addition.addition.stage_value(), |value| value.display_name())
}

/// Which step of that stage, where the addition names one.
fn step(value: Option<i32>) -> String {
    match value {
        Some(value) => value.to_string(),
        None => NOTHING.to_owned(),
    }
}

/// How long before the end of its stage the addition goes in.
fn at_time(value: Option<f64>) -> String {
    match value {
        Some(value) => format!("{value:.0} min"),
        None => NOTHING.to_owned(),
    }
}

/// Which of a recipe's additions a table shows.
///
/// The Water tab does not keep lists of its own: `RecipeWaterWidget` puts a filter on the
/// recipe's own misc and fermentable tables, so that adding and removing there work exactly as
/// they do on the ingredient tabs.  This is that filter.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Only {
    #[default]
    Everything,
    /// `miscAddition.misc()->type() == Misc::Type::WaterAgent`.
    WaterAgents,
    /// `fermentableAddition.fermentable()->lacticAcidByWeight_pct().has_value()`.
    AcidMalts,
}

impl Only {
    fn keeps_misc(self, addition: &Addition<MiscInRecipeRow, MiscRow>) -> bool {
        match self {
            Self::WaterAgents => {
                addition.ingredient.as_ref().and_then(|misc| misc.mtype().ok().flatten())
                    == Some(bt_model::enums::MiscType::WaterAgent)
            }
            _ => true,
        }
    }

    fn keeps_fermentable(self, addition: &Addition<FermentableInRecipeRow, FermentableRow>) -> bool {
        match self {
            Self::AcidMalts => {
                addition.ingredient.as_ref().is_some_and(|malt| malt.lactic_acid_by_weight_pct.is_some())
            }
            _ => true,
        }
    }
}

#[component]
pub fn Fermentables(recipe: Recipe, #[props(default)] only: Only) -> Element {
    let columns = vec![
        Column::of("fermentable", "name", Align::Start),
        Column::of("fermentable", "ftype", Align::Start),
        Column::of("fermentable", "fine_grind_yield_pct", Align::End),
        Column::of("fermentable", "color_lovibond", Align::End),
        Column::of("fermentable_in_recipe", "quantity", Align::End),
        Column::of("fermentable_in_recipe", "stage", Align::Start),
        Column::of("fermentable_in_recipe", "step", Align::End),
        Column::of("fermentable_in_recipe", "add_at_time_mins", Align::End),
    ];
    let rows: Vec<(i32, Cells)> = recipe
        .fermentables
        .iter()
        .filter(|addition| only.keeps_fermentable(addition))
        .map(|addition| {
            let malt = addition.ingredient.as_ref();
            (
                addition.addition.id,
                vec![
                    text(malt.and_then(|malt| malt.name.as_deref())),
                    malt.map(|malt| label(malt.ftype(), |value| value.display_name()))
                        .unwrap_or_else(|| NOTHING.to_owned()),
                    percent(malt.and_then(|malt| malt.fine_grind_yield_pct)),
                    color_srm(malt.and_then(|malt| malt.color_lovibond)),
                    amount(addition),
                    stage(addition),
                    step(addition.addition.step),
                    at_time(addition.addition.add_at_time_mins),
                ],
            )
        })
        .collect();
    rsx! {
        AdditionTable {
            recipe: recipe.id(),
            kind: super::Addable::Fermentable,
            columns,
            rows,
            locked: recipe.is_locked(),
        }
    }
}

#[component]
pub fn Hops(recipe: Recipe, figures: Calculated) -> Element {
    let columns = vec![
        Column::of("hop", "name", Align::Start),
        Column::of("hop", "alpha_pct", Align::End),
        Column::of("hop_in_recipe", "quantity", Align::End),
        Column::of("hop_in_recipe", "stage", Align::Start),
        Column::of("hop_in_recipe", "step", Align::End),
        Column::of("hop_in_recipe", "add_at_time_mins", Align::End),
        Column::of("hop", "form", Align::Start),
        // Not a column anywhere: what this addition contributes, worked out here.
        Column::number("IBU"),
    ];
    let rows: Vec<(i32, Cells)> = recipe
        .hops
        .iter()
        .enumerate()
        .map(|(index, addition)| {
            let hop = addition.ingredient.as_ref();
            (
                addition.addition.id,
                vec![
                    text(hop.and_then(|hop| hop.name.as_deref())),
                    percent(hop.and_then(|hop| hop.alpha_pct)),
                    amount(addition),
                    stage(addition),
                    step(addition.addition.step),
                    at_time(addition.addition.add_at_time_mins),
                    hop.map(|hop| label(hop.form(), |value| value.display_name()))
                        .unwrap_or_else(|| NOTHING.to_owned()),
                    // What this addition contributes, which the Qt table does not show but the
                    // recipe screen does -- and which is the figure a brewer is actually choosing
                    // between when deciding what to change.
                    number(figures.ibus_per_addition.get(index).copied(), 1),
                ],
            )
        })
        .collect();
    rsx! {
        AdditionTable {
            recipe: recipe.id(),
            kind: super::Addable::Hop,
            columns,
            rows,
            locked: recipe.is_locked(),
        }
    }
}

#[component]
pub fn Miscs(recipe: Recipe, #[props(default)] only: Only) -> Element {
    let columns = vec![
        Column::of("misc", "name", Align::Start),
        Column::of("misc", "mtype", Align::Start),
        Column::of("misc_in_recipe", "quantity", Align::End),
        Column::of("misc_in_recipe", "stage", Align::Start),
        Column::of("misc_in_recipe", "step", Align::End),
        Column::of("misc_in_recipe", "add_at_time_mins", Align::End),
    ];
    let rows: Vec<(i32, Cells)> = recipe
        .miscs
        .iter()
        .filter(|addition| only.keeps_misc(addition))
        .map(|addition| {
            let misc = addition.ingredient.as_ref();
            (
                addition.addition.id,
                vec![
                    text(misc.and_then(|misc| misc.name.as_deref())),
                    misc.map(|misc| label(misc.mtype(), |value| value.display_name()))
                        .unwrap_or_else(|| NOTHING.to_owned()),
                    amount(addition),
                    stage(addition),
                    step(addition.addition.step),
                    at_time(addition.addition.add_at_time_mins),
                ],
            )
        })
        .collect();
    rsx! {
        AdditionTable {
            recipe: recipe.id(),
            kind: super::Addable::Misc,
            columns,
            rows,
            locked: recipe.is_locked(),
        }
    }
}

#[component]
pub fn Yeasts(recipe: Recipe) -> Element {
    let columns = vec![
        Column::of("yeast", "name", Align::Start),
        Column::of("yeast", "laboratory", Align::Start),
        Column::of("yeast", "product_id", Align::Start),
        Column::of("yeast_in_recipe", "quantity", Align::End),
        Column::of("yeast_in_recipe", "stage", Align::Start),
        Column::of("yeast_in_recipe", "step", Align::End),
        Column::of("yeast", "ytype", Align::Start),
        Column::of("yeast", "form", Align::Start),
        Column::of("yeast_in_recipe", "attenuation_pct", Align::End),
    ];
    let rows: Vec<(i32, Cells)> = recipe
        .yeasts
        .iter()
        .map(|addition| {
            let yeast = addition.ingredient.as_ref();
            (
                addition.addition.id,
                vec![
                    text(yeast.and_then(|yeast| yeast.name.as_deref())),
                    text(yeast.and_then(|yeast| yeast.laboratory.as_deref())),
                    text(yeast.and_then(|yeast| yeast.product_id.as_deref())),
                    amount(addition),
                    stage(addition),
                    step(addition.addition.step),
                    yeast
                        .map(|yeast| label(yeast.ytype(), |value| value.display_name()))
                        .unwrap_or_else(|| NOTHING.to_owned()),
                    yeast
                        .map(|yeast| label(yeast.form(), |value| value.display_name()))
                        .unwrap_or_else(|| NOTHING.to_owned()),
                    percent(addition.addition.attenuation_pct),
                ],
            )
        })
        .collect();
    rsx! {
        AdditionTable {
            recipe: recipe.id(),
            kind: super::Addable::Yeast,
            columns,
            rows,
            locked: recipe.is_locked(),
        }
    }
}

/// Adding an ingredient to a recipe, or changing how much of it goes in.
///
/// The same editor the catalogues use, against the addition's own table.  Which recipe it
/// belongs to is fixed by the address rather than offered as a choice: this screen was reached
/// from that recipe, and letting it be changed here would be a way to move an addition between
/// recipes by accident.
#[component]
pub fn AdditionEditor(recipe: i32, kind: super::Addable, editing: super::editor::Editing) -> Element {
    let navigator = use_navigator();
    let back = crate::route::Route::Recipe { id: recipe };

    // The recipe is fetched for one bit of it: whether it is locked.  The tabs do not offer the
    // way here when it is, but the address still works.
    let client = use_context::<Client>();
    let locked = use_resource(move || {
        let client = client.clone();
        async move { client.recipe(recipe).await.map(|full| full.is_locked()).unwrap_or(false) }
    });
    if locked.read_unchecked().unwrap_or(false) {
        return rsx! {
            super::recipe::LockedNotice { id: recipe }
        };
    }

    rsx! {
        Link { to: back.clone(), class: "bt-link bt-back", "← Recipe" }
        h2 {
            match editing {
                super::editor::Editing::New => format!("Add {}", kind.singular()),
                super::editor::Editing::Existing(_) => format!("Edit {}", kind.singular()),
            }
        }
        super::editor::Editor {
            table: kind.table().to_owned(),
            editing,
            fixed: vec![("recipe_id".to_owned(), serde_json::Value::from(recipe))],
            on_done: move |_| {
                navigator.push(back.clone());
            },
        }
    }
}

/// The additions of one kind, with a way into each and a way to add one.
#[component]
fn AdditionTable(
    recipe: i32,
    kind: super::Addable,
    columns: Vec<Column>,
    rows: Vec<(i32, Cells)>,
    // A locked recipe has been brewed and kept as a record.  `MainWindow::lockRecipe` disables
    // the table and its add, edit and remove buttons; here they are simply not offered.
    //
    // Handed down rather than read from context, so that locking the recipe takes effect at
    // once: a context value is provided once and would still say "unlocked" after the toggle.
    locked: bool,
) -> Element {
    // A printed sheet is a document: it shows the recipe, not the ways to change it.
    let locked = locked || super::read_only();
    let add = rsx! {
        Open {
            kind: DialogKind::Editor {
                title: format!("Add {}", kind.singular()),
                table: kind.table().to_owned(),
                editing: super::editor::Editing::New,
                fixed: vec![("recipe_id".to_owned(), serde_json::Value::from(recipe))],
            },
            route: Route::AddToRecipe { recipe, kind },
            class: "bt-primary bt-add",
            "Add {kind.singular()}"
        }
    };

    rsx! {
        if !locked {
            div { class: "bt-toolbar", {add} }
        }
        if rows.is_empty() {
            p { class: "bt-empty", "Nothing added yet." }
        } else {
            div { class: "bt-table-scroll",
                table { class: "bt-table",
                    thead {
                        tr {
                            for column in columns.iter() {
                                th { class: column.class(), "{column.header}" }
                            }
                            if !locked {
                                th { class: "bt-cell", span { class: "bt-hidden", "Edit" } }
                            }
                        }
                    }
                    tbody {
                        for (id, cells) in rows.iter() {
                            tr { key: "{id}",
                                for (column, cell) in columns.iter().zip(cells) {
                                    td { class: column.class(), "{cell}" }
                                }
                                if !locked {
                                    td { class: "bt-cell bt-row-actions",
                                        Open {
                                            kind: DialogKind::Editor {
                                                title: format!("Edit {}", kind.singular()),
                                                table: kind.table().to_owned(),
                                                editing: super::editor::Editing::Existing(*id),
                                                fixed: vec![("recipe_id".to_owned(), serde_json::Value::from(recipe))],
                                            },
                                            route: Route::EditAddition { recipe, kind, id: *id },
                                            class: "bt-link",
                                            "Edit"
                                        }
                                        Remove { kind, id: *id, what: cells.first().cloned().unwrap_or_default() }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// Taking an ingredient out of a recipe.
///
/// This is a soft delete, which is not a tidying-up but the whole meaning of the flag here: the
/// C++ marks the addition deleted rather than removing the row, so that a recipe's history is
/// not rewritten by changing your mind about a hop.  The ingredient itself is untouched -- it is
/// the *addition* that goes, and the hop stays in the catalogue.
#[component]
fn Remove(kind: super::Addable, id: i32, what: String) -> Element {
    let client = use_context::<Client>();
    let mut refresh = use_context::<super::recipe::Refresh>();
    let mut confirming = use_signal(|| false);
    let mut working = use_signal(|| false);
    let mut problem = use_signal(|| Option::<String>::None);

    let remove = move |_| {
        let client = client.clone();
        working.set(true);
        spawn(async move {
            match client.delete_row(kind.table(), id).await {
                Ok(()) => {
                    confirming.set(false);
                    working.set(false);
                    refresh.again();
                }
                Err(error) => {
                    working.set(false);
                    problem.set(Some(error.to_string()));
                }
            }
        });
    };

    rsx! {
        if let Some(message) = problem() {
            span { class: "bt-error", role: "alert", "{message}" }
        }
        if confirming() {
            span { class: "bt-confirm",
                "Remove {what}?"
                button { r#type: "button", class: "bt-danger", disabled: working(), onclick: remove, "Remove" }
                button { r#type: "button", class: "bt-secondary", onclick: move |_| confirming.set(false), "Keep" }
            }
        } else {
            button {
                r#type: "button",
                class: "bt-link bt-quiet-action",
                onclick: move |_| confirming.set(true),
                "Remove"
            }
        }
    }
}
