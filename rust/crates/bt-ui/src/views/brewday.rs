// SPDX-License-Identifier: GPL-3.0-or-later
//
// bt-ui/src/views/brewday.rs is part of Brewtarget, and is copyright the following authors 2026:
//   • The Brewtarget contributors
//
// Brewtarget is free software: you can redistribute it and/or modify it under the terms of the GNU General Public
// License as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later
// version.  See <http://www.gnu.org/licenses/>.
//
// Ported from ui/brewDayScrollWidget.ui and src/BrewDayScrollWidget.cpp

//! The Brewday tab: the sheet you brew from.
//!
//! The figures the Qt widget prints at the top, then the recipe's instructions in order.
//! Printing is the browser's job rather than a dialog of its own, so this is laid out to print
//! as well as it reads.
//!
//! The sheet is also written and edited here, as `brewDayScrollWidget.ui` does it: "Generate
//! Instructions" writes the whole sheet from the recipe, and a step can be inserted, reworded,
//! moved up or down, or taken out.

use bt_model::recipe::Recipe;
use bt_model::tables::InstructionRow;
use dioxus::prelude::*;
use serde_json::{Map, Value};

use super::format::{number, text};
use super::live;
use super::recipe::Refresh;
use crate::client::ApiError;
use crate::{Client, t};
use bt_calc::recipe::Calculated;

/// The instructions a recipe carries, in the order they are to be done.
fn sheet(recipe: &Recipe) -> Vec<InstructionRow> {
    let mut steps: Vec<InstructionRow> =
        recipe.instructions.iter().filter(|step| !step.deleted.unwrap_or(false)).cloned().collect();
    steps.sort_by_key(|step| step.step_number.unwrap_or_default());
    steps
}

/// A row as the columns the generic route takes, since a PUT replaces the whole row.
fn columns(row: &InstructionRow) -> Map<String, Value> {
    match serde_json::to_value(row) {
        Ok(Value::Object(columns)) => columns,
        _ => Map::new(),
    }
}

/// Number the sheet 1, 2, 3 ... as it now stands, saving only the rows that moved.
async fn renumber(client: &Client, steps: &[InstructionRow]) -> Result<(), ApiError> {
    for (index, step) in steps.iter().enumerate() {
        let wanted = index as i32 + 1;
        if step.step_number != Some(wanted) {
            let moved = InstructionRow { step_number: Some(wanted), ..step.clone() };
            client.put_row("instruction", moved.id, &columns(&moved)).await?;
        }
    }
    Ok(())
}

#[component]
pub fn Brewday(recipe: Recipe, figures: Calculated) -> Element {
    // The instructions the recipe carries, or the ones it implies.  The Qt application writes
    // these from the recipe on demand; a recipe read from a file usually has none of its own.
    let steps = sheet(&recipe);
    let generated = steps.is_empty();
    let implied: Vec<(i32, String, String)> = if generated {
        bt_calc::instructions::generate(&recipe)
            .into_iter()
            .map(|step| (step.step_number, step.name, step.directions))
            .collect()
    } else {
        Vec::new()
    };

    // A printed sheet is a document, and a locked recipe is a record: both show the steps
    // without the ways to change them.
    let locked = recipe.is_locked() || super::read_only();

    rsx! {
        dl { class: "bt-facts",
            Entry { label: t!("brewday-boil-volume"), value: litres(figures.boil_volume_l) }
            Entry { label: t!("brewday-post-boil-volume"), value: litres(figures.post_boil_volume_l) }
            Entry { label: t!("brewday-into-fermenter"), value: litres(figures.final_volume_l) }
            Entry { label: t!("brewday-boil-time"), value: format!("{:.0} min", bt_calc::recipe::boil_time_mins(&recipe)) }
            Entry { label: t!("brewday-grain"), value: format!("{:.3} kg", figures.grains_kg) }
            Entry { label: t!("brewday-wort-from-mash"), value: litres(figures.wort_from_mash_l) }
        }

        h3 { class: "bt-group", {t!("brewday-steps")} }

        if !locked {
            Tools { recipe: recipe.id(), steps: steps.clone() }
        }

        if generated {
            if implied.is_empty() {
                p { class: "bt-empty", {t!("brewday-nothing-to-do")} }
            } else {
                p { class: "bt-note",
                    "Written from the recipe.  The recipe carries no instructions of its own, so
                     these follow from its mash, boil and additions.  \"Generate Instructions\"
                     puts them in the recipe, where they can be edited."
                }
                ol { class: "bt-steps",
                    for (number, name, directions) in implied.iter() {
                        li { key: "{number}",
                            strong { "{text(Some(name.as_str()))}" }
                            p { class: "bt-prose", "{text(Some(directions.as_str()))}" }
                        }
                    }
                }
            }
        } else {
            ol { class: "bt-steps",
                for (index, step) in steps.iter().enumerate() {
                    li { key: "{step.id}",
                        Step { step: step.clone(), index, steps: steps.clone(), locked }
                    }
                }
            }
        }
    }
}

fn litres(value: f64) -> String {
    format!("{} L", number(Some(value), 2))
}

#[component]
fn Entry(label: String, value: String) -> Element {
    rsx! {
        div { class: "bt-fact",
            dt { "{label}" }
            dd { "{value}" }
        }
    }
}

/// Write the sheet from the recipe, replacing whatever it had.
///
/// `BrewDayScrollWidget::generateInstructions`, past the question it asks first.
fn write(
    client: Client,
    recipe: i32,
    mut working: Signal<bool>,
    mut problem: Signal<Option<String>>,
    mut confirming: Signal<bool>,
    mut refresh: Refresh,
) {
    working.set(true);
    problem.set(None);
    spawn(async move {
        let outcome = client.generate_instructions(recipe).await;
        working.set(false);
        confirming.set(false);
        match outcome {
            Ok(_) => refresh.again(),
            Err(error) => problem.set(Some(error.to_string())),
        }
    });
}

/// The buttons above the sheet: write it from the recipe, or put a step of your own into it.
///
/// `pushButton_generateInstructions`, `lineEdit_name`, `lineEdit_step` and `pushButton_insert`
/// in `ui/brewDayScrollWidget.ui`.
#[component]
fn Tools(recipe: i32, steps: Vec<InstructionRow>) -> Element {
    let client = use_context::<Client>();
    let mut refresh = use_context::<Refresh>();
    let mut confirming = use_signal(|| false);
    let mut working = use_signal(|| false);
    let mut problem = use_signal(|| Option::<String>::None);
    let mut name = use_signal(String::new);
    let mut position = use_signal(String::new);

    let has_steps = !steps.is_empty();

    let generate = {
        let client = client.clone();
        move |_: Event<MouseData>| {
            write(client.clone(), recipe, working, problem, confirming, refresh);
        }
    };

    let insert = {
        let client = client.clone();
        let steps = steps.clone();
        move |_| {
            let client = client.clone();
            let steps = steps.clone();
            let wanted = name().trim().to_owned();
            // An empty position means the end of the sheet, which is what the Qt widget means
            // by leaving "Step" blank.  It clamps to the length rather than to one past it,
            // so appending there in fact inserts last-but-one; this does what it says.
            let at = position().trim().parse::<i32>().unwrap_or(steps.len() as i32 + 1);
            let at = at.clamp(1, steps.len() as i32 + 1) as usize - 1;

            working.set(true);
            problem.set(None);
            spawn(async move {
                let new = InstructionRow {
                    step_number: Some(at as i32 + 1),
                    directions: Some(String::new()),
                    name: Some(wanted),
                    deleted: Some(false),
                    recipe_id: Some(recipe),
                    ..Default::default()
                };
                let outcome = async {
                    client.post_row("instruction", &columns(&new)).await?;
                    // Everything from the new step's place onwards moves down one.
                    let mut after = steps.clone();
                    after.insert(at, new);
                    renumber(&client, &after).await
                }
                .await;
                working.set(false);
                match outcome {
                    Ok(()) => {
                        name.set(String::new());
                        position.set(String::new());
                        refresh.again();
                    }
                    Err(error) => problem.set(Some(error.to_string())),
                }
            });
        }
    };

    // Bound here rather than interpolated inline: an attribute takes a string, and a macro
    // call escaped inside one reads badly.
    let new_step = t!("brewday-new-step");
    let new_step_label = t!("brewday-new-step-label");
    let at_placeholder = t!("brewday-at");
    let at_label = t!("brewday-at-label");

    rsx! {
        div { class: "bt-toolbar",
            if confirming() {
                span { class: "bt-confirm",
                    {t!("brewday-overwrite")}
                    button { r#type: "button", class: "bt-danger", disabled: working(), onclick: generate, {t!("brewday-generate-short")} }
                    button { r#type: "button", class: "bt-secondary", onclick: move |_| confirming.set(false), {t!("common-keep")} }
                }
            } else {
                button {
                    r#type: "button",
                    class: "bt-primary",
                    disabled: working(),
                    onclick: {
                        let client = client.clone();
                        move |_| {
                            if has_steps {
                                confirming.set(true);
                            } else {
                                write(client.clone(), recipe, working, problem, confirming, refresh);
                            }
                        }
                    },
                    {t!("brewday-generate")}
                }
            }

            span { class: "bt-insert-step",
                input {
                    r#type: "text",
                    class: "bt-cell-input",
                    placeholder: "{new_step}",
                    aria_label: "{new_step_label}",
                    value: "{name}",
                    oninput: move |event| name.set(event.value()),
                }
                input {
                    r#type: "number",
                    class: "bt-cell-input bt-narrow",
                    min: "1",
                    placeholder: "{at_placeholder}",
                    aria_label: "{at_label}",
                    value: "{position}",
                    oninput: move |event| position.set(event.value()),
                }
                button {
                    r#type: "button",
                    class: "bt-secondary",
                    disabled: working() || name().trim().is_empty(),
                    onclick: insert,
                    {t!("brewday-insert")}
                }
            }
        }
        if let Some(message) = problem() {
            p { class: "bt-error", role: "alert", "{message}" }
        }
    }
}

/// One step of the sheet: its name, its directions, and where it sits.
///
/// The Qt widget shows the names in a list and the directions of whichever is selected in a
/// text box beside it.  A page has room for both at once, so both are shown and both are
/// edited where they are shown.
#[component]
fn Step(step: InstructionRow, index: usize, steps: Vec<InstructionRow>, locked: bool) -> Element {
    let client = use_context::<Client>();
    let editing = use_context::<live::Editing>();
    let id = step.id;

    if locked {
        return rsx! {
            strong { "{text(step.name.as_deref())}" }
            p { class: "bt-prose", "{text(step.directions.as_deref())}" }
        };
    }

    rsx! {
        div { class: "bt-step-head",
            input {
                r#type: "text",
                class: "bt-cell-input bt-step-name",
                aria_label: "Name of step {index + 1}",
                value: "{step.name.clone().unwrap_or_default()}",
                onchange: {
                    let client = client.clone();
                    move |event: Event<FormData>| {
                        let edit = live::Edit { table: "instruction", column: "name", id };
                        editing.amend_cell(&client, &edit, Value::String(event.value()));
                    }
                },
            }
            span { class: "bt-row-actions",
                Move { index, steps: steps.clone(), by: -1 }
                Move { index, steps: steps.clone(), by: 1 }
                Remove { index, steps: steps.clone() }
            }
        }
        textarea {
            class: "bt-live-input bt-step-directions",
            rows: "3",
            aria_label: "Directions for step {index + 1}",
            value: "{step.directions.clone().unwrap_or_default()}",
            onchange: move |event| {
                let edit = live::Edit { table: "instruction", column: "directions", id };
                editing.amend_cell(&client, &edit, Value::String(event.value()));
            },
        }
    }
}

/// Pushing a step up or down the sheet.
///
/// `BrewDayScrollWidget::pushInstructionUp` and `pushInstructionDown`, which swap the two
/// instructions' numbers.  Here the whole sheet is renumbered afterwards, so a sheet that
/// arrived with gaps in its numbering comes out tidy.
#[component]
fn Move(index: usize, steps: Vec<InstructionRow>, by: i32) -> Element {
    let client = use_context::<Client>();
    let mut refresh = use_context::<Refresh>();
    let mut working = use_signal(|| false);

    let target = index as i32 + by;
    let blocked = target < 0 || target as usize >= steps.len();

    let push = move |_| {
        let client = client.clone();
        let mut moved = steps.clone();
        moved.swap(index, target as usize);
        working.set(true);
        spawn(async move {
            let outcome = renumber(&client, &moved).await;
            working.set(false);
            if outcome.is_ok() {
                refresh.again();
            }
        });
    };

    rsx! {
        button {
            r#type: "button",
            class: "bt-link bt-quiet-action",
            disabled: blocked || working(),
            onclick: push,
            {if by < 0 { t!("common-up") } else { t!("common-down") }}
        }
    }
}

/// Taking a step out of the sheet.
#[component]
fn Remove(index: usize, steps: Vec<InstructionRow>) -> Element {
    let client = use_context::<Client>();
    let mut refresh = use_context::<Refresh>();
    let mut confirming = use_signal(|| false);
    let mut working = use_signal(|| false);
    let mut problem = use_signal(|| Option::<String>::None);

    let remove = move |_| {
        let client = client.clone();
        let id = steps[index].id;
        let mut left = steps.clone();
        left.remove(index);
        working.set(true);
        problem.set(None);
        spawn(async move {
            let outcome = async {
                client.delete_row("instruction", id).await?;
                renumber(&client, &left).await
            }
            .await;
            working.set(false);
            match outcome {
                Ok(()) => {
                    confirming.set(false);
                    refresh.again();
                }
                Err(error) => problem.set(Some(error.to_string())),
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
