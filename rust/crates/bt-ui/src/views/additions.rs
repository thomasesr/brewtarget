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

use super::live;
use dioxus::prelude::*;

use crate::t;

use super::dialog::{DialogKind, Open};
use super::format::{NOTHING, color_srm, label, number, percent, text};
use super::table::{Align, Column};
use crate::Client;
use crate::route::Route;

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
    let rows: Vec<(i32, Vec<live::Cell>)> = recipe
        .fermentables
        .iter()
        .filter(|addition| only.keeps_fermentable(addition))
        .map(|addition| {
            let malt = addition.ingredient.as_ref();
            (
                addition.addition.id,
                shown([
                    text(malt.and_then(|malt| malt.name.as_deref())),
                    malt.map(|malt| label(malt.ftype(), |value| value.display_name()))
                        .unwrap_or_else(|| NOTHING.to_owned()),
                    percent(malt.and_then(|malt| malt.fine_grind_yield_pct)),
                    color_srm(malt.and_then(|malt| malt.color_lovibond)),
                ])
                .chain(addition_cells("fermentable_in_recipe", addition, addition.addition.id))
                .collect(),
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
        Column::number("options-ibu"),
    ];
    let rows: Vec<(i32, Vec<live::Cell>)> = recipe
        .hops
        .iter()
        .enumerate()
        .map(|(index, addition)| {
            let hop = addition.ingredient.as_ref();
            (
                addition.addition.id,
                shown([text(hop.and_then(|hop| hop.name.as_deref())), percent(hop.and_then(|hop| hop.alpha_pct))])
                    .chain(addition_cells("hop_in_recipe", addition, addition.addition.id))
                    .chain(shown([
                        hop.map(|hop| label(hop.form(), |value| value.display_name()))
                            .unwrap_or_else(|| NOTHING.to_owned()),
                        // What this addition contributes, which the Qt table does not show but the
                        // recipe screen does -- and which is the figure a brewer is actually choosing
                        // between when deciding what to change.
                        number(figures.ibus_per_addition.get(index).copied(), 1),
                    ]))
                    .collect(),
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
    let rows: Vec<(i32, Vec<live::Cell>)> = recipe
        .miscs
        .iter()
        .filter(|addition| only.keeps_misc(addition))
        .map(|addition| {
            let misc = addition.ingredient.as_ref();
            (
                addition.addition.id,
                shown([
                    text(misc.and_then(|misc| misc.name.as_deref())),
                    misc.map(|misc| label(misc.mtype(), |value| value.display_name()))
                        .unwrap_or_else(|| NOTHING.to_owned()),
                ])
                .chain(addition_cells("misc_in_recipe", addition, addition.addition.id))
                .collect(),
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
    let rows: Vec<(i32, Vec<live::Cell>)> = recipe
        .yeasts
        .iter()
        .map(|addition| {
            let yeast = addition.ingredient.as_ref();
            (
                addition.addition.id,
                shown([
                    text(yeast.and_then(|yeast| yeast.name.as_deref())),
                    text(yeast.and_then(|yeast| yeast.laboratory.as_deref())),
                    text(yeast.and_then(|yeast| yeast.product_id.as_deref())),
                ])
                // A culture has no "how long before the end" of its own, so the first three of
                // the four an addition owns are the ones this table shows.
                .chain(addition_cells("yeast_in_recipe", addition, addition.addition.id).into_iter().take(3))
                .chain(shown([
                    yeast
                        .map(|yeast| label(yeast.ytype(), |value| value.display_name()))
                        .unwrap_or_else(|| NOTHING.to_owned()),
                    yeast
                        .map(|yeast| label(yeast.form(), |value| value.display_name()))
                        .unwrap_or_else(|| NOTHING.to_owned()),
                ]))
                .chain(std::iter::once(live::Cell::Number {
                    value: addition.addition.attenuation_pct,
                    precision: 1,
                    suffix: "%".to_owned(),
                    edit: live::Edit { table: "yeast_in_recipe", column: "attenuation_pct", id: addition.addition.id },
                }))
                .collect(),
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
        Link { to: back.clone(), class: "bt-link bt-back", {t!("back-to-recipe")} }
        h2 {
            match editing {
                super::editor::Editing::New => t!("add-thing", thing = kind.singular()),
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
    rows: Vec<(i32, Vec<live::Cell>)>,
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
                title: t!("add-thing", thing = kind.singular()),
                table: kind.table().to_owned(),
                editing: super::editor::Editing::New,
                fixed: vec![("recipe_id".to_owned(), serde_json::Value::from(recipe))],
            },
            route: Route::AddToRecipe { recipe, kind },
            class: "bt-primary bt-add",
            {t!("add-thing", thing = kind.singular())}
        }
    };

    rsx! {
        if !locked {
            div { class: "bt-toolbar", {add} }
        }
        if rows.is_empty() {
            p { class: "bt-empty", {t!("additions-nothing-added-yet")} }
        } else {
            div { class: "bt-table-scroll",
                table { class: "bt-table",
                    thead {
                        tr {
                            for column in columns.iter() {
                                th { class: column.class(), {crate::i18n::message(column.header)} }
                            }
                            if !locked {
                                th { class: "bt-cell", span { class: "bt-hidden", {t!("classic-menu-edit")} } }
                            }
                        }
                    }
                    tbody {
                        for (id, cells) in rows.iter() {
                            tr { key: "{id}",
                                for (column, cell) in columns.iter().zip(cells) {
                                    td { class: column.class(),
                                        live::TableCell { cell: cell.clone(), locked }
                                    }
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
                                            {t!("classic-menu-edit")}
                                        }
                                        Remove { kind, id: *id, what: cells.first().map(live::Cell::text).unwrap_or_default() }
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
                button { r#type: "button", class: "bt-danger", disabled: working(), onclick: remove, {t!("common-remove")} }
                button { r#type: "button", class: "bt-secondary", onclick: move |_| confirming.set(false), {t!("common-keep")} }
            }
        } else {
            button {
                r#type: "button",
                class: "bt-link bt-quiet-action",
                onclick: move |_| confirming.set(true),
                {t!("common-remove")}
            }
        }
    }
}

/// Cells that are read rather than written.
fn shown<const N: usize>(cells: [String; N]) -> impl Iterator<Item = live::Cell> {
    cells.into_iter().map(live::Cell::Shown)
}

/// The columns an addition owns, as cells the brewer can edit in the table.
///
/// `TableModelBase::flags` makes every column editable except the name and the read-only ones,
/// and these four are what an addition itself holds: how much, when in the brew, which step of
/// that stage, and how long before the end of it.  The ingredient's own columns beside them --
/// its type, its yield, its colour, its alpha -- belong to the catalogue rather than to this
/// recipe, so they are shown here and edited where they live.
fn addition_cells<Row: IngredientAmount + bt_model::recipe::HasStage + serde::Serialize, Ingredient>(
    table: &'static str,
    addition: &Addition<Row, Ingredient>,
    id: i32,
) -> Vec<live::Cell> {
    // Read back out of the row itself, so this one helper serves all four tables without each
    // of them having to hand over the same three columns.
    let columns = serde_json::to_value(&addition.addition).ok();
    let column =
        |name: &str| columns.as_ref().and_then(|row| row.get(name)).cloned().unwrap_or(serde_json::Value::Null);
    let step_number = column("step").as_i64().map(|step| step as i32);
    let at_time_mins = column("add_at_time_mins").as_f64();

    let edit = |column| live::Edit { table, column, id };
    let amount = addition.addition.amount();

    vec![
        live::Cell::Number {
            value: amount.as_ref().map(|amount| amount.quantity),
            precision: 3,
            suffix: amount.as_ref().map(|amount| amount.unit.name().to_owned()).unwrap_or_default(),
            edit: edit("quantity"),
        },
        live::Cell::Words {
            value: addition.addition.stage_value().ok().flatten().map(|stage| stage.as_str().to_owned()),
            options: stages(),
            edit: edit("stage"),
        },
        live::Cell::Number {
            value: step_number.map(f64::from),
            precision: 0,
            suffix: String::new(),
            edit: edit("step"),
        },
        live::Cell::Number {
            value: at_time_mins,
            precision: 0,
            suffix: "min".to_owned(),
            edit: edit("add_at_time_mins"),
        },
    ]
}

/// When in the brew an addition may be made.
fn stages() -> Vec<(&'static str, &'static str)> {
    use bt_model::enums::RecipeAdditionStage::*;
    [Mash, Boil, Fermentation, Packaging].into_iter().map(|stage| (stage.as_str(), stage.display_name())).collect()
}
