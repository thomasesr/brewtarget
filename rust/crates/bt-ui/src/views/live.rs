// SPDX-License-Identifier: GPL-3.0-or-later
//
// bt-ui/src/views/live.rs is part of Brewtarget, and is copyright the following authors 2026:
//   • The Brewtarget contributors
//
// Brewtarget is free software: you can redistribute it and/or modify it under the terms of the GNU General Public
// License as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later
// version.  See <http://www.gnu.org/licenses/>.
//
// Ported from src/widgets/SmartLineEdit.cpp and ui/mainWindow.ui

//! Fields that change the recipe as they are typed in.
//!
//! The Qt recipe tab is not a read-out with an editor behind it: the batch size, the efficiency
//! and the boil are `SmartLineEdit`s sitting on the tab itself, and everything worked out from
//! them -- the gravities, the colour, the bitterness, the rulers -- follows as soon as one is
//! changed.  This is that, in a browser.
//!
//! Two things happen when a field is edited.  The recipe held on this screen is changed at once,
//! so every figure on the page is worked out again from it by `bt-calc` -- in the browser, with
//! no round trip, which is the whole reason the interface shares the calculation crate.  Then
//! the change is sent to the server.  The order matters: the figures are what the brewer is
//! watching, and waiting for the network to answer before moving a ruler would make the screen
//! feel like a form rather than like a calculator.

use bt_model::recipe::Recipe;
use dioxus::prelude::*;

use crate::t;
use serde_json::{Map, Value};

use crate::Client;

/// The recipe being edited on this screen, and how the last save went.
///
/// Provided by the recipe screen and read by every field on it, so that a field does not need
/// to be handed the recipe, a way to change it and a way to save it one argument at a time.
#[derive(Clone, Copy)]
pub struct Editing {
    /// The recipe as it now stands, edits included.  Every figure on the screen comes from this.
    pub recipe: Signal<Option<Recipe>>,
    /// Set while a save is in flight, so the screen can say so rather than looking stuck.
    pub saving: Signal<bool>,
    /// What went wrong with the last save, if anything.
    pub problem: Signal<Option<String>>,
}

impl Editing {
    /// Change the recipe and save it.
    ///
    /// `change` is handed the recipe to edit.  It returns `false` to say nothing actually
    /// changed, which is what stops a field that was tabbed through from writing to the
    /// database.
    pub fn amend(&self, client: &Client, change: impl FnOnce(&mut Recipe) -> bool) {
        let mut recipe = self.recipe;
        let mut saving = self.saving;
        let mut problem = self.problem;

        let Some(mut edited) = recipe() else {
            return;
        };
        if !change(&mut edited) {
            return;
        }

        // The screen follows the edit at once; the server catches up.
        let row = edited.row.clone();
        let id = edited.id();
        recipe.set(Some(edited));

        let client = client.clone();
        saving.set(true);
        problem.set(None);
        spawn(async move {
            let outcome = client.update_recipe(id, &row).await;
            saving.set(false);
            if let Err(error) = outcome {
                problem.set(Some(error.to_string()));
            }
        });
    }

    /// Change something the recipe owns -- its boil, say -- rather than the recipe row itself.
    ///
    /// The edit is made to the recipe on the screen in the same breath, so the figures follow;
    /// `save` is then left to write whichever row actually changed.
    pub fn amend_owned<T: 'static>(
        &self,
        client: &Client,
        change: impl FnOnce(&mut Recipe) -> Option<T>,
        save: impl AsyncFnOnce(Client, T) -> Result<(), crate::client::ApiError> + 'static,
    ) {
        let mut recipe = self.recipe;
        let mut saving = self.saving;
        let mut problem = self.problem;

        let Some(mut edited) = recipe() else {
            return;
        };
        let Some(changed) = change(&mut edited) else {
            return;
        };
        recipe.set(Some(edited));

        let client = client.clone();
        saving.set(true);
        problem.set(None);
        spawn(async move {
            let outcome = save(client, changed).await;
            saving.set(false);
            if let Err(error) = outcome {
                problem.set(Some(error.to_string()));
            }
        });
    }
}

/// Read a number the brewer typed, where blank means "not recorded" rather than zero.
pub fn typed(value: &str) -> Option<Option<f64>> {
    let value = value.trim();
    if value.is_empty() {
        return Some(None);
    }
    // Whichever separator the brewer typed, and whichever their keyboard gave them: a comma
    // is a decimal point here, because every figure the interface shows uses one or the
    // other and a number typed back in should not have to match.
    value.replace(',', ".").parse::<f64>().ok().map(Some)
}

/// How a figure is shown when it is not being typed in.
///
/// `SmartLineEdit` shows a value to the precision its field declares, and shows nothing at all
/// where there is no value.  Typing in the box replaces that text, so it is only formatted while
/// the box is not being used.
pub fn shown(value: Option<f64>, precision: usize) -> String {
    match value {
        // Through `decimal`, so the figure in the box is written the same way as the figure
        // in the line below it.  These disagreeing is the whole of the complaint.
        Some(value) => super::format::decimal(value, precision),
        None => String::new(),
    }
}

/// A number on the recipe, edited where it is shown.
///
/// `suffix` is the unit the figure is in, which `SmartLineEdit` shows inside the box; here it
/// sits beside it, because a browser's number input has its own furniture in the box already.
#[component]
pub fn Number(
    label: &'static str,
    /// What the recipe says now.
    value: Option<f64>,
    precision: usize,
    #[props(default)] suffix: &'static str,
    #[props(default)] step: &'static str,
    /// Whether the brewer may change it.  A locked recipe is a record, not a draft.
    #[props(default)]
    locked: bool,
    /// Put the typed figure into the recipe.  Returning `false` means nothing changed.
    on_change: Callback<Option<f64>, ()>,
) -> Element {
    rsx! {
        div { class: "bt-live",
            label { class: "bt-live-label", {shown_label(label)} }
            if locked {
                span { class: "bt-live-value", "{shown(value, precision)} {suffix}" }
            } else {
                span { class: "bt-live-input",
                    input {
                        r#type: "text",
                        inputmode: "decimal",
                        step: if step.is_empty() { "any" } else { "{step}" },
                        value: "{shown(value, precision)}",
                        aria_label: "{shown_label(label)}",
                        // `onchange` rather than `oninput`: a half-typed number is not a figure
                        // to work the recipe out from, and "1." parses as 1 while the brewer is
                        // still on their way to 1.5.
                        onchange: move |event| {
                            if let Some(typed) = typed(&event.value()) {
                                on_change.call(typed);
                            }
                        },
                    }
                    if !suffix.is_empty() {
                        span { class: "bt-live-suffix", "{suffix}" }
                    }
                }
            }
        }
    }
}

/// A line of text on the recipe, edited where it is shown.
#[component]
pub fn Text(
    label: &'static str,
    value: Option<String>,
    #[props(default)] locked: bool,
    on_change: Callback<String, ()>,
) -> Element {
    rsx! {
        div { class: "bt-live",
            label { class: "bt-live-label", {shown_label(label)} }
            if locked {
                span { class: "bt-live-value", "{value.clone().unwrap_or_default()}" }
            } else {
                input {
                    r#type: "text",
                    class: "bt-live-input",
                    value: "{value.clone().unwrap_or_default()}",
                    aria_label: "{shown_label(label)}",
                    onchange: move |event| on_change.call(event.value()),
                }
            }
        }
    }
}

/// One of a list of things the recipe can point at: its style, its equipment.
#[component]
pub fn Choice(
    label: &'static str,
    /// The rows to choose between, as (key, name).
    options: Vec<(i32, String)>,
    chosen: Option<i32>,
    /// What the empty entry says -- "no style", "no equipment".
    nothing: &'static str,
    #[props(default)] locked: bool,
    on_change: Callback<Option<i32>, ()>,
) -> Element {
    let current = chosen.map(|id| id.to_string()).unwrap_or_default();
    let name = chosen
        .and_then(|id| options.iter().find(|(key, _)| *key == id))
        .map(|(_, name)| name.clone())
        .unwrap_or_else(|| nothing.to_owned());

    rsx! {
        div { class: "bt-live",
            label { class: "bt-live-label", {shown_label(label)} }
            if locked {
                span { class: "bt-live-value", "{name}" }
            } else {
                // Which entry is chosen is marked on the entries themselves rather than set on
                // the box.  The list arrives from the server after the box is first drawn, and a
                // `value` set before the options exist is dropped by the browser, which then
                // shows the first entry -- "no style" for a recipe that has one.
                select {
                    class: "bt-live-input",
                    aria_label: "{shown_label(label)}",
                    onchange: move |event| {
                        let value = event.value();
                        on_change.call(if value.is_empty() { None } else { value.parse().ok() });
                    },
                    option { value: "", selected: current.is_empty(), "{nothing}" }
                    for (key, name) in options.iter() {
                        option { key: "{key}", value: "{key}", selected: chosen == Some(*key), "{name}" }
                    }
                }
            }
        }
    }
}

/// A figure the recipe works out rather than one the brewer sets.
#[component]
pub fn Shown(label: &'static str, value: String) -> Element {
    rsx! {
        div { class: "bt-live",
            label { class: "bt-live-label", {shown_label(label)} }
            span { class: "bt-live-value bt-live-calculated", "{value}" }
        }
    }
}

/// One of a fixed set of words the column may hold -- a wort clarity, a recipe type.
///
/// The stored string is what goes in the database; the display name is what the brewer reads,
/// which is `EnumDisplayNameMapping`'s job in the C++ and the generated enum's here.
#[component]
pub fn Words(
    label: &'static str,
    /// The choices, as (what is stored, what is shown).
    options: Vec<(&'static str, &'static str)>,
    chosen: Option<String>,
    nothing: &'static str,
    #[props(default)] locked: bool,
    on_change: Callback<Option<String>, ()>,
) -> Element {
    let current = chosen.clone().unwrap_or_default();
    let name = options
        .iter()
        .find(|(stored, _)| *stored == current)
        .map(|(_, shown)| (*shown).to_owned())
        .unwrap_or_else(|| nothing.to_owned());

    rsx! {
        div { class: "bt-live",
            label { class: "bt-live-label", {shown_label(label)} }
            if locked {
                span { class: "bt-live-value", "{name}" }
            } else {
                select {
                    class: "bt-live-input",
                    aria_label: "{shown_label(label)}",
                    onchange: move |event| {
                        let value = event.value();
                        on_change.call(if value.is_empty() { None } else { Some(value) });
                    },
                    option { value: "", selected: current.is_empty(), "{nothing}" }
                    for (stored, shown) in options.iter() {
                        option { key: "{stored}", value: "{stored}", selected: *stored == current, "{shown}" }
                    }
                }
            }
        }
    }
}

/// A date the recipe records.
#[component]
pub fn Date(
    label: &'static str,
    value: Option<chrono::NaiveDate>,
    #[props(default)] locked: bool,
    on_change: Callback<Option<chrono::NaiveDate>, ()>,
) -> Element {
    let shown = value.map(|date| date.to_string()).unwrap_or_default();

    rsx! {
        div { class: "bt-live",
            label { class: "bt-live-label", {shown_label(label)} }
            if locked {
                span { class: "bt-live-value", "{shown}" }
            } else {
                input {
                    r#type: "date",
                    class: "bt-live-input",
                    value: "{shown}",
                    aria_label: "{shown_label(label)}",
                    onchange: move |event| {
                        let typed = event.value();
                        on_change
                            .call(if typed.trim().is_empty() { None } else { typed.parse().ok() });
                    },
                }
            }
        }
    }
}

/// Something written out at length: notes, taste notes.
#[component]
pub fn Prose(
    label: &'static str,
    value: Option<String>,
    #[props(default)] locked: bool,
    on_change: Callback<String, ()>,
) -> Element {
    rsx! {
        div { class: "bt-live bt-live-prose",
            label { class: "bt-live-label", {shown_label(label)} }
            if locked {
                p { class: "bt-prose", "{value.clone().unwrap_or_default()}" }
            } else {
                textarea {
                    class: "bt-live-input",
                    rows: "4",
                    aria_label: "{shown_label(label)}",
                    value: "{value.clone().unwrap_or_default()}",
                    onchange: move |event| on_change.call(event.value()),
                }
            }
        }
    }
}

/// A yes-or-no the recipe records.
#[component]
pub fn Yes(
    label: &'static str,
    value: Option<bool>,
    #[props(default)] locked: bool,
    on_change: Callback<bool, ()>,
) -> Element {
    let on = value.unwrap_or(false);

    rsx! {
        div { class: "bt-live",
            label { class: "bt-live-label", {shown_label(label)} }
            if locked {
                span { class: "bt-live-value", {if on { t!("classic-yes") } else { t!("common-no") }} }
            } else {
                span { class: "bt-live-input bt-live-check",
                    input {
                        r#type: "checkbox",
                        checked: on,
                        aria_label: "{shown_label(label)}",
                        onchange: move |event| on_change.call(event.checked()),
                    }
                    span { {if on { t!("classic-yes") } else { t!("common-no") }} }
                }
            }
        }
    }
}

impl Editing {
    /// Point the recipe at another row, and bring that row in behind it.
    ///
    /// A recipe names its style, its equipment and its waters by key, but the screen works its
    /// figures out from the rows themselves -- the equipment's losses and evaporation, the
    /// water's ions.  Setting the key alone would leave the page showing the old equipment's
    /// volumes under the new equipment's name, so the chosen row is fetched and put in place as
    /// soon as it arrives.  The recipe is saved straight away regardless: the key is the part
    /// that is stored.
    pub fn amend_link<R: 'static>(
        &self,
        client: &Client,
        chosen: Option<i32>,
        set_key: impl FnOnce(&mut Recipe) -> bool,
        fetch: impl AsyncFnOnce(Client, i32) -> Result<R, crate::client::ApiError> + 'static,
        place: impl FnOnce(&mut Recipe, Option<R>) + 'static,
    ) {
        self.amend(client, set_key);

        let mut recipe = self.recipe;
        let mut problem = self.problem;
        let client = client.clone();
        spawn(async move {
            let fetched = match chosen {
                None => None,
                Some(id) => match fetch(client, id).await {
                    Ok(row) => Some(row),
                    Err(error) => {
                        problem.set(Some(error.to_string()));
                        return;
                    }
                },
            };
            let Some(mut edited) = recipe() else {
                return;
            };
            place(&mut edited, fetched);
            recipe.set(Some(edited));
        });
    }
}

/// What a field's label reads, given the message key the screen passes for it.
///
/// The components below take a key rather than the words themselves, so that a label is
/// looked up where it is drawn.  A key with no message reads as itself, which is how a
/// forgotten one gets noticed.
fn shown_label(key: &str) -> String {
    crate::i18n::message(key)
}

/// Which row of which table a cell edits.
///
/// A recipe's tables are rows of several tables at once -- the addition's own row and the
/// ingredient it names -- so a cell has to say which one it writes to as well as which column.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Edit {
    pub table: &'static str,
    pub column: &'static str,
    pub id: i32,
}

/// One cell of a recipe's table.
///
/// `TableModelBase::flags` makes every column editable except the name, the inventory total and
/// anything whose property is read-only, so a table is a mixture of the two.
#[derive(Clone, PartialEq)]
pub enum Cell {
    /// Read, not written: a name, or a figure worked out rather than stored.
    Shown(String),
    Number {
        value: Option<f64>,
        precision: usize,
        suffix: String,
        edit: Edit,
    },
    Words {
        value: Option<String>,
        options: Vec<(&'static str, &'static str)>,
        edit: Edit,
    },
}

impl Cell {
    /// What the cell reads as, for the themes and screens that only show it.
    pub fn text(&self) -> String {
        match self {
            Self::Shown(text) => text.clone(),
            Self::Number { value, precision, suffix, .. } => match value {
                Some(_) => format!("{} {suffix}", shown(*value, *precision)).trim_end().to_owned(),
                None => super::format::NOTHING.to_owned(),
            },
            Self::Words { value, options, .. } => options
                .iter()
                .find(|(stored, _)| Some(*stored) == value.as_deref())
                .map(|(_, shown)| super::format::shown(shown))
                .unwrap_or_else(|| super::format::NOTHING.to_owned()),
        }
    }
}

/// Put a value into one column of one row the recipe owns, and hand back the row to save.
///
/// The rows are typed structs, and which column a cell edits is only known at run time, so the
/// row goes out to JSON and comes back.  That is also the shape `put_row` wants, so nothing is
/// converted twice.
fn set_column(recipe: &mut Recipe, edit: &Edit, value: Value) -> Option<Map<String, Value>> {
    fn amend<T: serde::Serialize + serde::de::DeserializeOwned>(
        row: &mut T,
        column: &str,
        value: Value,
    ) -> Option<Map<String, Value>> {
        let Ok(Value::Object(mut columns)) = serde_json::to_value(&*row) else {
            return None;
        };
        if columns.get(column) == Some(&value) {
            return None;
        }
        columns.insert(column.to_owned(), value);
        *row = serde_json::from_value(Value::Object(columns.clone())).ok()?;
        Some(columns)
    }

    match edit.table {
        "fermentable_in_recipe" => {
            let addition = recipe.fermentables.iter_mut().find(|found| found.addition.id == edit.id)?;
            amend(&mut addition.addition, edit.column, value)
        }
        "hop_in_recipe" => {
            let addition = recipe.hops.iter_mut().find(|found| found.addition.id == edit.id)?;
            amend(&mut addition.addition, edit.column, value)
        }
        "misc_in_recipe" => {
            let addition = recipe.miscs.iter_mut().find(|found| found.addition.id == edit.id)?;
            amend(&mut addition.addition, edit.column, value)
        }
        "yeast_in_recipe" => {
            let addition = recipe.yeasts.iter_mut().find(|found| found.addition.id == edit.id)?;
            amend(&mut addition.addition, edit.column, value)
        }
        "instruction" => amend(recipe.instructions.iter_mut().find(|step| step.id == edit.id)?, edit.column, value),
        "mash_step" => {
            let (_, steps) = recipe.mash.as_mut()?;
            amend(steps.iter_mut().find(|step| step.id == edit.id)?, edit.column, value)
        }
        "boil_step" => {
            let (_, steps) = recipe.boil.as_mut()?;
            amend(steps.iter_mut().find(|step| step.id == edit.id)?, edit.column, value)
        }
        "fermentation_step" => {
            let (_, steps) = recipe.fermentation.as_mut()?;
            amend(steps.iter_mut().find(|step| step.id == edit.id)?, edit.column, value)
        }
        _ => None,
    }
}

impl Editing {
    /// Change one column of one row the recipe owns, and save that row.
    pub fn amend_cell(&self, client: &Client, edit: &Edit, value: Value) {
        let mut recipe = self.recipe;
        let mut saving = self.saving;
        let mut problem = self.problem;

        let Some(mut edited) = recipe() else {
            return;
        };
        let Some(columns) = set_column(&mut edited, edit, value) else {
            return;
        };
        recipe.set(Some(edited));

        let client = client.clone();
        let (table, id) = (edit.table, edit.id);
        saving.set(true);
        problem.set(None);
        spawn(async move {
            let outcome = client.put_row(table, id, &columns).await;
            saving.set(false);
            if let Err(error) = outcome {
                problem.set(Some(error.to_string()));
            }
        });
    }
}

/// One cell of a recipe's table, edited where it is shown.
#[component]
pub fn TableCell(cell: Cell, #[props(default)] locked: bool) -> Element {
    let client = use_context::<Client>();

    // A locked recipe has nothing to write, and the print sheet -- which renders these same
    // tables as a document -- has nowhere to write it: it provides no `Editing` handle, because
    // nothing on it edits.  Asked for one regardless, `use_context` would bring the page down,
    // which is why the handle is looked for rather than demanded.
    let editing = try_consume_context::<Editing>();
    let (false, Some(editing)) = (locked, editing) else {
        return rsx! { "{cell.text()}" };
    };

    match cell {
        Cell::Shown(text) => rsx! { "{text}" },
        Cell::Number { value, precision, suffix, edit } => rsx! {
            span { class: "bt-cell-edit",
                input {
                    r#type: "text",
                    inputmode: "decimal",
                    class: "bt-cell-input",
                    step: "any",
                    value: "{shown(value, precision)}",
                    onchange: move |event| {
                        let Some(typed) = typed(&event.value()) else { return };
                        let value = typed
                            .and_then(serde_json::Number::from_f64)
                            .map_or(Value::Null, Value::Number);
                        editing.amend_cell(&client, &edit, value);
                    },
                }
                if !suffix.is_empty() {
                    span { class: "bt-cell-suffix", "{suffix}" }
                }
            }
        },
        Cell::Words { value, options, edit } => {
            let current = value.unwrap_or_default();
            rsx! {
                select {
                    class: "bt-cell-input",
                    onchange: move |event| {
                        let typed = event.value();
                        let value = if typed.is_empty() { Value::Null } else { Value::String(typed) };
                        editing.amend_cell(&client, &edit, value);
                    },
                    option { value: "", selected: current.is_empty(), "{super::format::NOTHING}" }
                    for (stored, label) in options.iter() {
                        // The value stored is the database's spelling; the words beside it are
                        // the brewer's, so they are looked up and the spelling is not.
                        option {
                            key: "{stored}",
                            value: "{stored}",
                            selected: *stored == current,
                            {super::format::shown(label)}
                        }
                    }
                }
            }
        }
    }
}
