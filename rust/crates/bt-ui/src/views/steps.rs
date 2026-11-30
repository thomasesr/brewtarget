// SPDX-License-Identifier: GPL-3.0-or-later
//
// bt-ui/src/views/steps.rs is part of Brewtarget, and is copyright the following authors 2026:
//   • The Brewtarget contributors
//
// Brewtarget is free software: you can redistribute it and/or modify it under the terms of the GNU General Public
// License as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later
// version.  See <http://www.gnu.org/licenses/>.
//
// Columns ported from src/qtModels/tableModels/{Mash,Boil,Fermentation}StepTableModel.cpp

//! What is done to a recipe: its mash, its boil, its fermentation.
//!
//! The last three of the seven tabs in `tabWidget_ingredients`.  They sit beside the
//! ingredients rather than with the profiles because these are *this* recipe's steps -- the
//! schedule it is actually brewed to.

use std::fmt;
use std::str::FromStr;

use bt_model::recipe::Recipe;
use dioxus::prelude::*;

use crate::t;
use serde_json::{Value, json};

use super::dialog::{DialogKind, Open};
use super::format::{NOTHING, label, text};
use super::live;
use super::table::{Align, Column};
use crate::Client;
use crate::route::Route;

/// Which schedule a step belongs to.
///
/// Reached by address, so it has to survive being written down and read back.  The three are
/// separate tables with separate columns, which is why one editor cannot simply be pointed at
/// "the steps".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StepKind {
    Mash,
    Boil,
    Fermentation,
}

impl StepKind {
    /// The table the steps themselves live in.
    pub fn table(self) -> &'static str {
        match self {
            Self::Mash => "mash_step",
            Self::Boil => "boil_step",
            Self::Fermentation => "fermentation_step",
        }
    }

    /// The table the schedule itself lives in.
    pub fn owner_table(self) -> &'static str {
        match self {
            Self::Mash => "mash",
            Self::Boil => "boil",
            Self::Fermentation => "fermentation",
        }
    }

    /// The column on a step that points at the schedule it belongs to.
    pub fn owner_column(self) -> &'static str {
        match self {
            Self::Mash => "mash_id",
            Self::Boil => "boil_id",
            Self::Fermentation => "fermentation_id",
        }
    }

    /// The column on the recipe that points at the schedule.
    pub fn recipe_column(self) -> &'static str {
        self.owner_column()
    }

    /// "Add Mash Step", and the rest.  One phrase each, as the other kinds have.
    pub fn add_title(self) -> String {
        match self {
            Self::Mash => t!("steps-add-mash-step"),
            Self::Boil => t!("steps-add-boil-step"),
            Self::Fermentation => t!("steps-add-fermentation-step"),
        }
    }

    /// "Edit Mash Step", and the rest.
    pub fn edit_title(self) -> String {
        match self {
            Self::Mash => t!("steps-edit-mash-step"),
            Self::Boil => t!("steps-edit-boil-step"),
            Self::Fermentation => t!("steps-edit-fermentation-step"),
        }
    }

    pub fn singular(self) -> String {
        match self {
            Self::Mash => t!("steps-mash-step"),
            Self::Boil => t!("steps-boil-step"),
            Self::Fermentation => t!("steps-fermentation-step"),
        }
    }

    /// What this is called in an address.  These end up in links people keep.
    pub fn slug(self) -> &'static str {
        match self {
            Self::Mash => "mash",
            Self::Boil => "boil",
            Self::Fermentation => "fermentation",
        }
    }

    const ALL: [Self; 3] = [Self::Mash, Self::Boil, Self::Fermentation];

    /// The schedule this recipe already has, if it has one.
    fn owner_of(self, recipe: &Recipe) -> Option<i32> {
        match self {
            Self::Mash => recipe.mash.as_ref().map(|(mash, _)| mash.id),
            Self::Boil => recipe.boil.as_ref().map(|(boil, _)| boil.id),
            Self::Fermentation => recipe.fermentation.as_ref().map(|(fermentation, _)| fermentation.id),
        }
    }

    /// How many steps it has, which is where the next one goes.
    fn count_in(self, recipe: &Recipe) -> usize {
        match self {
            Self::Mash => recipe.mash_steps().len(),
            Self::Boil => recipe.boil_steps().len(),
            Self::Fermentation => recipe.fermentation_steps().len(),
        }
    }
}

impl fmt::Display for StepKind {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.slug())
    }
}

/// A number a step records, edited where it is shown.
///
/// `TableModelBase::flags` makes a step's columns editable in the table itself; only the name is
/// left alone.  The schedules are where a brew is shaped, so this is the table that most wants
/// it: a mash step's water, or a boil step's length, moves the figures above it at once.
fn figure(
    table: &'static str,
    id: i32,
    column: &'static str,
    value: Option<f64>,
    precision: usize,
    suffix: &str,
) -> live::Cell {
    live::Cell::Number { value, precision, suffix: suffix.to_owned(), edit: live::Edit { table, column, id } }
}

/// A whole number, likewise.
fn whole(table: &'static str, id: i32, column: &'static str, value: Option<i32>) -> live::Cell {
    figure(table, id, column, value.map(f64::from), 0, "")
}

/// What a mash step may be.
fn mash_step_types() -> Vec<(&'static str, &'static str)> {
    use bt_model::enums::MashStepType::*;
    [Infusion, Temperature, Decoction, FlySparge, BatchSparge, SouringMash, SouringWort]
        .into_iter()
        .map(|kind| (kind.as_str(), kind.display_name()))
        .collect()
}

/// An address naming a schedule that does not exist.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("there is no schedule called {0:?}")]
pub struct NoSuchStepKind(String);

impl FromStr for StepKind {
    type Err = NoSuchStepKind;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        Self::ALL.into_iter().find(|kind| kind.slug() == value).ok_or_else(|| NoSuchStepKind(value.to_owned()))
    }
}

#[component]
pub fn MashSteps(recipe: Recipe) -> Element {
    let columns = vec![
        Column::of("mash_step", "step_number", Align::End),
        Column::of("mash_step", "name", Align::Start),
        Column::of("mash_step", "mstype", Align::Start),
        Column::of("mash_step", "amount_l", Align::End),
        Column::of("mash_step", "infuse_temp_c", Align::End),
        Column::of("mash_step", "step_temp_c", Align::End),
        Column::of("mash_step", "end_temp_c", Align::End),
        Column::of("mash_step", "ramp_time_mins", Align::End),
        Column::of("mash_step", "step_time_mins", Align::End),
    ];
    let rows: Vec<(i32, Vec<live::Cell>)> = recipe
        .mash_steps()
        .iter()
        .map(|step| {
            let id = step.id;
            (
                id,
                vec![
                    whole("mash_step", id, "step_number", step.step_number),
                    live::Cell::Shown(text(step.name.as_deref())),
                    live::Cell::Words {
                        value: step.mstype.clone(),
                        options: mash_step_types(),
                        edit: live::Edit { table: "mash_step", column: "mstype", id },
                    },
                    figure("mash_step", id, "amount_l", step.amount_l, 2, "L"),
                    figure("mash_step", id, "infuse_temp_c", step.infuse_temp_c, 1, "°C"),
                    figure("mash_step", id, "step_temp_c", step.step_temp_c, 1, "°C"),
                    figure("mash_step", id, "end_temp_c", step.end_temp_c, 1, "°C"),
                    figure("mash_step", id, "ramp_time_mins", step.ramp_time_mins, 0, "min"),
                    figure("mash_step", id, "step_time_mins", step.step_time_mins, 0, "min"),
                ],
            )
        })
        .collect();
    let (current, current_name) = match recipe.mash.as_ref() {
        Some((owner, _)) => (Some(owner.id), owner.name.clone()),
        None => (None, None),
    };
    rsx! {
        // The picker chooses which profile the recipe uses, which a document does not do.
        if !super::read_only() {
            ProfileChoice {
                recipe: recipe.id(),
                kind: StepKind::Mash,
                current,
                current_name,
                locked: recipe.is_locked(),
            }
        }
        StepTable {
            recipe: recipe.id(),
            kind: StepKind::Mash,
            columns,
            rows,
            locked: recipe.is_locked(),
        }
    }
}

#[component]
pub fn BoilSteps(recipe: Recipe) -> Element {
    let columns = vec![
        Column::of("boil_step", "step_number", Align::End),
        Column::of("boil_step", "name", Align::Start),
        Column::of("boil_step", "step_time_mins", Align::End),
        Column::of("boil_step", "start_temp_c", Align::End),
        Column::of("boil_step", "ramp_time_mins", Align::End),
        Column::of("boil_step", "end_temp_c", Align::End),
        Column::of("boil_step", "start_gravity_sg", Align::End),
        Column::of("boil_step", "end_gravity_sg", Align::End),
        Column::of("boil_step", "chilling_type", Align::Start),
    ];
    let rows: Vec<(i32, Vec<live::Cell>)> = recipe
        .boil_steps()
        .iter()
        .map(|step| {
            let id = step.id;
            (
                id,
                vec![
                    whole("boil_step", id, "step_number", step.step_number),
                    live::Cell::Shown(text(step.name.as_deref())),
                    figure("boil_step", id, "step_time_mins", step.step_time_mins, 0, "min"),
                    figure("boil_step", id, "start_temp_c", step.start_temp_c, 1, "°C"),
                    figure("boil_step", id, "ramp_time_mins", step.ramp_time_mins, 0, "min"),
                    figure("boil_step", id, "end_temp_c", step.end_temp_c, 1, "°C"),
                    figure("boil_step", id, "start_gravity_sg", step.start_gravity_sg, 3, ""),
                    figure("boil_step", id, "end_gravity_sg", step.end_gravity_sg, 3, ""),
                    live::Cell::Shown(label(step.chilling_type(), |value| value.display_name())),
                ],
            )
        })
        .collect();
    let (current, current_name) = match recipe.boil.as_ref() {
        Some((owner, _)) => (Some(owner.id), owner.name.clone()),
        None => (None, None),
    };
    rsx! {
        // The picker chooses which profile the recipe uses, which a document does not do.
        if !super::read_only() {
            ProfileChoice {
                recipe: recipe.id(),
                kind: StepKind::Boil,
                current,
                current_name,
                locked: recipe.is_locked(),
            }
        }
        StepTable {
            recipe: recipe.id(),
            kind: StepKind::Boil,
            columns,
            rows,
            locked: recipe.is_locked(),
        }
    }
}

#[component]
pub fn FermentationSteps(recipe: Recipe) -> Element {
    let columns = vec![
        Column::of("fermentation_step", "step_number", Align::End),
        Column::of("fermentation_step", "name", Align::Start),
        Column::of("fermentation_step", "step_time_mins", Align::End),
        Column::of("fermentation_step", "start_temp_c", Align::End),
        Column::of("fermentation_step", "end_temp_c", Align::End),
        Column::of("fermentation_step", "start_gravity_sg", Align::End),
        Column::of("fermentation_step", "end_gravity_sg", Align::End),
        Column::of("fermentation_step", "free_rise", Align::Start),
        Column::of("fermentation_step", "vessel", Align::Start),
    ];
    let rows: Vec<(i32, Vec<live::Cell>)> = recipe
        .fermentation_steps()
        .iter()
        .map(|step| {
            let id = step.id;
            (
                id,
                vec![
                    whole("fermentation_step", id, "step_number", step.step_number),
                    live::Cell::Shown(text(step.name.as_deref())),
                    figure("fermentation_step", id, "step_time_mins", step.step_time_mins, 0, "min"),
                    figure("fermentation_step", id, "start_temp_c", step.start_temp_c, 1, "°C"),
                    figure("fermentation_step", id, "end_temp_c", step.end_temp_c, 1, "°C"),
                    figure("fermentation_step", id, "start_gravity_sg", step.start_gravity_sg, 3, ""),
                    figure("fermentation_step", id, "end_gravity_sg", step.end_gravity_sg, 3, ""),
                    live::Cell::Shown(match step.free_rise {
                        Some(true) => t!("classic-yes").to_owned(),
                        Some(false) => t!("common-no").to_owned(),
                        None => NOTHING.to_owned(),
                    }),
                    live::Cell::Shown(text(step.vessel.as_deref())),
                ],
            )
        })
        .collect();
    let (current, current_name) = match recipe.fermentation.as_ref() {
        Some((owner, _)) => (Some(owner.id), owner.name.clone()),
        None => (None, None),
    };
    rsx! {
        // The picker chooses which profile the recipe uses, which a document does not do.
        if !super::read_only() {
            ProfileChoice {
                recipe: recipe.id(),
                kind: StepKind::Fermentation,
                current,
                current_name,
                locked: recipe.is_locked(),
            }
        }
        StepTable {
            recipe: recipe.id(),
            kind: StepKind::Fermentation,
            columns,
            rows,
            locked: recipe.is_locked(),
        }
    }
}

/// One schedule's steps, with a way into each, a way to remove one, and a way to add another.
///
/// The same shape as the ingredient tables, for the same reason: these are the rows of *this*
/// recipe, and the brewer is here to change them.
#[component]
fn StepTable(
    recipe: i32,
    kind: StepKind,
    columns: Vec<Column>,
    rows: Vec<(i32, Vec<live::Cell>)>,
    // "A locked recipe's mash, boil and fermentation are, in effect, locked too."  Handed down
    // rather than read from context, so that locking takes effect without leaving the screen.
    locked: bool,
) -> Element {
    // A printed sheet is a document: it shows the recipe, not the ways to change it.
    let locked = locked || super::read_only();
    rsx! {
        if !locked {
            div { class: "bt-toolbar",
                Open {
                    kind: DialogKind::Step { recipe, kind, editing: super::editor::Editing::New },
                    route: Route::NewStep { recipe, kind },
                    class: "bt-primary bt-add",
                    {kind.add_title()}
                }
            }
        }
        if rows.is_empty() {
            p { class: "bt-empty", {t!("steps-no-steps-yet")} }
        } else {
            div { class: "bt-table-scroll",
                table { class: "bt-table",
                    thead {
                        tr {
                            for column in columns.iter() {
                                th { class: column.class(), "{column.header}" }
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
                                            kind: DialogKind::Step { recipe, kind, editing: super::editor::Editing::Existing(*id) },
                                            route: Route::EditStep { recipe, kind, id: *id },
                                            class: "bt-link",
                                            {t!("classic-menu-edit")}
                                        }
                                        RemoveStep { kind, id: *id }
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

/// Taking a step out of a schedule.
#[component]
fn RemoveStep(kind: StepKind, id: i32) -> Element {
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
                {t!("brewday-remove-step")}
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

/// Adding a step to a schedule, or changing one.
///
/// The schedule a step belongs to is fixed by the address, as it is for an ingredient addition:
/// this screen was reached from a recipe's mash, and offering that as a choice here would be a
/// way to move a step onto another recipe's mash by accident.
#[component]
pub fn StepEditor(recipe: i32, kind: StepKind, editing: super::editor::Editing) -> Element {
    let navigator = use_navigator();
    let back = Route::Recipe { id: recipe };
    rsx! {
        Link { to: back.clone(), class: "bt-link bt-back", {t!("back-to-recipe")} }
        h2 {
            match editing {
                super::editor::Editing::New => kind.add_title(),
                super::editor::Editing::Existing(_) => kind.edit_title(),
            }
        }
        StepForm {
            recipe,
            kind,
            editing,
            on_done: move |_| {
                navigator.push(back.clone());
            },
        }
    }
}

/// The step form in a dialog, with nowhere else to go when it is done.
#[component]
pub fn StepDialog(recipe: i32, kind: StepKind, editing: super::editor::Editing, on_done: EventHandler<()>) -> Element {
    rsx! {
        StepForm { recipe, kind, editing, on_done: move |_| on_done.call(()) }
    }
}

/// The preparation and the editor, shared by the screen and the dialog.
#[component]
fn StepForm(
    recipe: i32,
    kind: StepKind,
    editing: super::editor::Editing,
    on_done: EventHandler<Option<i32>>,
) -> Element {
    let client = use_context::<Client>();

    // A new step needs to know which schedule it joins and what number it is.  A recipe may not
    // have the schedule at all -- `MainWindow::newRecipe` gives a recipe a boil and a
    // fermentation but no mash -- in which case adding the first step is what brings it into
    // being.
    let prepared = use_resource(move || {
        let client = client.clone();
        async move {
            let full = client.recipe(recipe).await?;
            // Checked before anything is written: a locked recipe must not gain a schedule it
            // did not have, which is what the next few lines would otherwise do to it.
            if full.is_locked() {
                return Ok(None);
            }
            let next_number = kind.count_in(&full) as i32 + 1;
            let owner = match kind.owner_of(&full) {
                Some(owner) => owner,
                None => {
                    //
                    // Left unnamed on purpose.  `bt_store::recipes::delete` clears up a mash,
                    // boil or fermentation that has no name and no other recipe using it, so a
                    // schedule created here goes when the recipe does -- which is what it is
                    // for.  Naming it would make it a profile, and profiles are kept.
                    //
                    let created = client.post_row(kind.owner_table(), &serde_json::Map::new()).await?;
                    let owner = created.get("id").and_then(Value::as_i64).unwrap_or_default() as i32;
                    let mut row = full.row.clone();
                    match kind {
                        StepKind::Mash => row.mash_id = Some(owner),
                        StepKind::Boil => row.boil_id = Some(owner),
                        StepKind::Fermentation => row.fermentation_id = Some(owner),
                    }
                    client.update_recipe(recipe, &row).await?;
                    owner
                }
            };
            Ok::<_, crate::ApiError>(Some((owner, next_number)))
        }
    });

    match &*prepared.read_unchecked() {
        None => rsx! { super::table::Loading {} },
        Some(Err(error)) => rsx! { super::table::Failed { message: error.to_string() } },
        Some(Ok(None)) => rsx! {
            super::recipe::LockedNotice { id: recipe }
        },
        Some(Ok(Some((owner, next_number)))) => {
            let mut fixed = vec![(kind.owner_column().to_owned(), json!(owner))];
            // Only for a new step: an existing one keeps the number it has, which is how the
            // steps stay in the order the brewer put them in.
            if matches!(editing, super::editor::Editing::New) {
                fixed.push(("step_number".to_owned(), json!(next_number)));
            }
            rsx! {
                super::editor::Editor {
                    table: kind.table().to_owned(),
                    editing,
                    fixed,
                    on_done,
                }
            }
        }
    }
}

/// Which schedule this recipe uses, and a way to point it at another.
///
/// Ported from `mashComboBox` and its two siblings, and `MainWindow::updateRecipeFromSelected`:
/// a recipe refers to a mash, boil or fermentation, and the same one can be referred to by any
/// number of recipes.  That is the difference between a *profile*, which is named and meant to
/// be reused, and a schedule made for one recipe, which is not named and belongs to it alone.
#[component]
fn ProfileChoice(
    recipe: i32,
    kind: StepKind,
    current: Option<i32>,
    current_name: Option<String>,
    // "A locked recipe's mash, boil and fermentation are, in effect, locked too."  Handed down
    // rather than read from context, so that locking takes effect without leaving the screen.
    locked: bool,
) -> Element {
    let client = use_context::<Client>();
    let mut refresh = use_context::<super::recipe::Refresh>();
    let mut problem = use_signal(|| Option::<String>::None);
    let mut working = use_signal(|| false);
    let mut naming = use_signal(String::new);

    let profiles = use_resource({
        let client = client.clone();
        move || {
            let client = client.clone();
            async move {
                client
                    .rows(kind.owner_table())
                    .await
                    .map(|rows| {
                        rows.into_iter()
                            .filter(|row| !row.get("deleted").and_then(Value::as_bool).unwrap_or(false))
                            .filter_map(|row| {
                                let id = row.get("id").and_then(Value::as_i64)? as i32;
                                let name =
                                    row.get("name").and_then(Value::as_str).unwrap_or_default().trim().to_owned();
                                // Only the named ones: an unnamed schedule belongs to whichever
                                // recipe made it, and offering it here would be offering to
                                // share something that was never meant to be shared.
                                (!name.is_empty()).then_some((id, name))
                            })
                            .collect::<Vec<_>>()
                    })
                    .unwrap_or_default()
            }
        }
    });
    let available = profiles.read_unchecked().clone().unwrap_or_default();

    // Pointing the recipe at a different schedule.
    let mut choose = {
        let client = client.clone();
        move |chosen: Option<i32>| {
            let client = client.clone();
            working.set(true);
            spawn(async move {
                let outcome = async {
                    let mut row = client.recipe(recipe).await?.row;
                    match kind {
                        StepKind::Mash => row.mash_id = chosen,
                        StepKind::Boil => row.boil_id = chosen,
                        StepKind::Fermentation => row.fermentation_id = chosen,
                    }
                    client.update_recipe(recipe, &row).await
                }
                .await;
                working.set(false);
                match outcome {
                    Ok(_) => refresh.again(),
                    Err(error) => problem.set(Some(error.to_string())),
                }
            });
        }
    };

    // Naming this recipe's own schedule, which is what turns it into a profile others can use.
    let save_as_profile = {
        let client = client.clone();
        move |_| {
            let Some(id) = current else { return };
            let name = naming().trim().to_owned();
            if name.is_empty() {
                problem.set(Some(t!("steps-name-the-profile").to_owned()));
                return;
            }
            let client = client.clone();
            working.set(true);
            spawn(async move {
                let outcome = async {
                    let mut row = client.row(kind.owner_table(), id).await?;
                    row.insert("name".to_owned(), json!(name));
                    client.put_row(kind.owner_table(), id, &row).await
                }
                .await;
                working.set(false);
                match outcome {
                    Ok(_) => {
                        naming.set(String::new());
                        refresh.again();
                    }
                    Err(error) => problem.set(Some(error.to_string())),
                }
            });
        }
    };

    let named = current_name.as_deref().map(str::trim).filter(|name| !name.is_empty());
    let id = format!("recipe-{}-profile", kind.slug());

    rsx! {
        div { class: "bt-profile",
            label { r#for: "{id}", "{kind.singular()} profile" }
            if locked {
                span { class: "bt-quiet", "{named.unwrap_or(\"this recipe's own\")}" }
            } else {
                select {
                    id: "{id}",
                    disabled: working(),
                    value: current.map(|key| key.to_string()).unwrap_or_default(),
                    onchange: move |event| choose(event.value().parse().ok()),
                    option { value: "", {t!("steps-profile-none")} }
                    // The recipe's own schedule is listed so that switching away from it and
                    // back is possible without losing which one it was.
                    if let Some(current) = current
                        && named.is_none()
                    {
                        option { value: "{current}", {t!("steps-profile-own")} }
                    }
                    for (key , name) in available.iter() {
                        option { key: "{key}", value: "{key}", "{name}" }
                    }
                }
                if current.is_some() && named.is_none() {
                    // An unnamed schedule becomes a profile by being named, which is the only
                    // difference between the two.
                    span { class: "bt-profile-save",
                        input {
                            r#type: "text",
                            placeholder: t!("steps-save-as-profile"),
                            value: "{naming()}",
                            oninput: move |event| naming.set(event.value()),
                        }
                        button { r#type: "button", class: "bt-secondary", disabled: working(), onclick: save_as_profile,
                            {t!("steps-save-as-profile-2")}
                        }
                    }
                }
            }
            if let Some(message) = problem() {
                span { class: "bt-error", role: "alert", "{message}" }
            }
        }
    }
}
