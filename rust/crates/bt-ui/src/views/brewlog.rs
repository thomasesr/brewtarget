// SPDX-License-Identifier: GPL-3.0-or-later
//
// bt-ui/src/views/brewlog.rs is part of Brewtarget, and is copyright the following authors 2026:
//   • The Brewtarget contributors
//
// Brewtarget is free software: you can redistribute it and/or modify it under the terms of the GNU General Public
// License as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later
// version.  See <http://www.gnu.org/licenses/>.
//
// Ported from src/qtModels/BrewLogWidget.cpp and ui/brewLogWidget.ui

//! What a brew day came out at.
//!
//! The Qt application keeps these on a tab of the recipe, one log per brew day, each recording
//! the readings taken as the brew went along.  The figures derived from those readings --
//! efficiency, forecast OG, the two ABVs -- follow as they are typed, worked out in the browser
//! by `bt_calc::brewlog`, and are stored on the row as the C++ stores them.

use bt_calc::brewlog;
use bt_calc::recipe::sugar_totals;
use bt_model::enums::QualitativeWortClarity;
use bt_model::recipe::Recipe;
use bt_model::tables::BrewLogRow;
use chrono::NaiveDate;
use dioxus::prelude::*;

use crate::t;

use super::dialog::{DialogKind, Open};
use super::format::{NOTHING, number, percent, text};
use super::table::{Failed, Loading};
use crate::Client;
use crate::route::Route;

/// The brew logs a recipe has, and a way to start another.
///
/// `BrewLogWidget` puts a combo box of brew dates above the readings; a list reads better in a
/// browser and says the same thing, which is which brew days there have been.
#[component]
pub fn BrewLogs(recipe: Recipe) -> Element {
    let id = recipe.id();
    rsx! {
        div { class: "bt-brewlogs",
            div { class: "bt-actions",
                Open { kind: DialogKind::BrewLog { id, log: None }, route: Route::NewBrewLog { id }, class: "bt-link bt-primary", {t!("brewlog-add-brew-log")} }
                BrewIt { id }
            }
            if recipe.brew_logs.is_empty() {
                p { class: "bt-empty", {t!("brewlog-this-recipe-has-not-been-brewed-yet")} }
            } else {
                ul { class: "bt-brewlog-list",
                    for log in recipe.brew_logs.iter() {
                        li { key: "{log.id}",
                            Open { kind: DialogKind::BrewLog { id, log: Some(log.id) }, route: Route::EditBrewLog { id, log: log.id }, class: "bt-link",
                                span { class: "bt-brewlog-date", "{date(log.brew_date)}" }
                                span { class: "bt-brewlog-name", "{text(log.name.as_deref())}" }
                            }
                            span { class: "bt-brewlog-summary",
                                {t!("brewlog-og-reading", gravity = gravity(log.measured_original_gravity_sg))}
                                " · "
                                {t!("brewlog-fg-reading", gravity = gravity(log.measured_final_gravity_sg))}
                                " · "
                                {t!("brewlog-abv-reading", percent = percent(log.computed_alcohol_by_volume_pct))}
                            }
                        }
                    }
                }
            }
        }
    }
}

/// A date as it is written down, which for a date input is also how it is read back.
fn date(value: Option<NaiveDate>) -> String {
    value.map_or_else(|| NOTHING.to_owned(), |date| date.to_string())
}

/// A gravity, to the three decimal places a hydrometer is read to.
fn gravity(value: Option<f64>) -> String {
    match value {
        // Zero is how an unmeasured gravity is stored, and showing "0.000" would suggest it had
        // been measured and come out at nothing.
        Some(value) if value > 0.0 => number(Some(value), 3),
        _ => NOTHING.to_owned(),
    }
}

/// The fields a brewer fills in, held as typed as they are written.
///
/// A half-typed number is a state the form has to be able to be in -- "1.0" on the way to
/// "1.050" is not a number worth rejecting as it is typed -- so these stay strings until they
/// are either read for the derived panel or saved.
#[derive(Debug, Clone, Default, PartialEq)]
struct Fields {
    name: String,
    brew_date: String,
    ferment_date: String,
    notes: String,
    measured_pre_boil_gravity_sg: String,
    measured_pre_boil_volume_l: String,
    measured_strike_temp_c: String,
    measured_mash_final_temp_c: String,
    measured_original_gravity_sg: String,
    measured_post_boil_volume_l: String,
    measured_volume_into_fv_l: String,
    measured_pitch_temp_c: String,
    measured_wort_clarity: String,
    measured_final_gravity_sg: String,
    measured_final_volume: String,
}

impl Fields {
    /// Read a stored row into the form.
    fn of(log: &BrewLogRow) -> Self {
        Self {
            name: log.name.clone().unwrap_or_default(),
            brew_date: log.brew_date.map(|date| date.to_string()).unwrap_or_default(),
            ferment_date: log.ferment_date.map(|date| date.to_string()).unwrap_or_default(),
            notes: log.notes.clone().unwrap_or_default(),
            measured_pre_boil_gravity_sg: typed(log.measured_pre_boil_gravity_sg),
            measured_pre_boil_volume_l: typed(log.measured_pre_boil_volume_l),
            measured_strike_temp_c: typed(log.measured_strike_temp_c),
            measured_mash_final_temp_c: typed(log.measured_mash_final_temp_c),
            measured_original_gravity_sg: typed(log.measured_original_gravity_sg),
            measured_post_boil_volume_l: typed(log.measured_post_boil_volume_l),
            measured_volume_into_fv_l: typed(log.measured_volume_into_fv_l),
            measured_pitch_temp_c: typed(log.measured_pitch_temp_c),
            measured_wort_clarity: log.measured_wort_clarity.clone().unwrap_or_default(),
            measured_final_gravity_sg: typed(log.measured_final_gravity_sg),
            measured_final_volume: typed(log.measured_final_volume),
        }
    }
}

/// A stored number as it goes into an input box.
fn typed(value: Option<f64>) -> String {
    value.map(|value| format!("{value}")).unwrap_or_default()
}

fn parse_number(typed: &str) -> Option<f64> {
    let typed = typed.trim();
    if typed.is_empty() { None } else { typed.parse().ok() }
}

fn parse_date(typed: &str) -> Option<NaiveDate> {
    typed.trim().parse().ok()
}

/// The row as it now stands: what was stored, with what has been typed over it, and the derived
/// figures worked out again from the result.
///
/// Doing this on every keystroke is what makes the derived panel follow the readings, and doing
/// it with the same function that saves is what stops the two disagreeing.
fn merged(base: &BrewLogRow, fields: &Fields, sugars: &bt_calc::recipe::Sugars) -> BrewLogRow {
    let mut log = base.clone();
    log.name = (!fields.name.trim().is_empty()).then(|| fields.name.trim().to_owned());
    log.brew_date = parse_date(&fields.brew_date);
    log.ferment_date = parse_date(&fields.ferment_date);
    log.notes = (!fields.notes.trim().is_empty()).then(|| fields.notes.clone());
    log.measured_pre_boil_gravity_sg = parse_number(&fields.measured_pre_boil_gravity_sg);
    log.measured_pre_boil_volume_l = parse_number(&fields.measured_pre_boil_volume_l);
    log.measured_strike_temp_c = parse_number(&fields.measured_strike_temp_c);
    log.measured_mash_final_temp_c = parse_number(&fields.measured_mash_final_temp_c);
    log.measured_original_gravity_sg = parse_number(&fields.measured_original_gravity_sg);
    log.measured_post_boil_volume_l = parse_number(&fields.measured_post_boil_volume_l);
    log.measured_volume_into_fv_l = parse_number(&fields.measured_volume_into_fv_l);
    log.measured_pitch_temp_c = parse_number(&fields.measured_pitch_temp_c);
    log.measured_wort_clarity =
        (!fields.measured_wort_clarity.is_empty()).then(|| fields.measured_wort_clarity.clone());
    log.measured_final_gravity_sg = parse_number(&fields.measured_final_gravity_sg);
    log.measured_final_volume = parse_number(&fields.measured_final_volume);
    brewlog::recompute(&mut log, sugars);
    log
}

/// Adding a brew log to a recipe, or changing one already on it.
///
/// `log` is the key of an existing brew log, or `None` when this is a new one -- which is seeded
/// from the recipe by `brewlog::defaults`, so the measured values start at what was expected and
/// the brewer corrects the ones that came out differently.
#[component]
pub fn BrewLogEditor(id: i32, log: Option<i32>, #[props(default)] on_done: Option<EventHandler<()>>) -> Element {
    let client = use_context::<Client>();
    let recipe = use_resource(move || {
        let client = client.clone();
        async move { client.recipe(id).await }
    });

    match &*recipe.read_unchecked() {
        None => rsx! { Loading {} },
        Some(Err(error)) => rsx! { Failed { message: error.to_string() } },
        Some(Ok(recipe)) => match log {
            None => rsx! { Editing { recipe: recipe.clone(), existing: None, on_done } },
            Some(log) => match recipe.brew_logs.iter().find(|row| row.id == log) {
                Some(row) => rsx! { Editing { recipe: recipe.clone(), existing: Some(row.clone()), on_done } },
                None => rsx! {
                    Failed { message: format!("this recipe has no brew log #{log}") }
                },
            },
        },
    }
}

/// The brew log form, once the recipe it belongs to has arrived.
#[component]
fn Editing(
    recipe: Recipe,
    existing: Option<BrewLogRow>,
    #[props(default)] on_done: Option<EventHandler<()>>,
) -> Element {
    let navigator = use_navigator();
    let client = use_context::<Client>();
    let id = recipe.id();

    // A new log starts from the recipe, so that every measured value has the expected one in
    // it and the brewer only changes what the day changed.
    let figures = bt_calc::recipe::calculate_recipe(&recipe, Default::default(), Default::default());
    let base = use_signal(|| existing.clone().unwrap_or_else(|| brewlog::defaults(&recipe, &figures)));
    let mut fields = use_signal(|| Fields::of(&base()));
    let mut problem = use_signal(|| Option::<String>::None);
    let mut saving = use_signal(|| false);

    let sugars = sugar_totals(&recipe);
    let derived = merged(&base(), &fields(), &sugars);

    let save = {
        let client = client.clone();
        let derived = derived.clone();
        move |event: FormEvent| {
            event.prevent_default();
            let client = client.clone();
            let row = derived.clone();
            problem.set(None);
            saving.set(true);
            spawn(async move {
                let stored = match row.id {
                    0 => client.create_brew_log(&row).await,
                    key => client.update_brew_log(key, &row).await,
                };
                match stored {
                    Ok(_) => {
                        navigator.push(Route::Recipe { id });
                        if let Some(done) = on_done {
                            done.call(());
                        }
                    }
                    Err(error) => {
                        saving.set(false);
                        problem.set(Some(error.to_string()));
                    }
                }
            });
        }
    };

    rsx! {
        if on_done.is_none() {
            Link { to: Route::Recipe { id }, class: "bt-link bt-back", {t!("back-to-recipe")} }
            h2 { {if base().id == 0 { t!("brewlog-add-a-brew-log") } else { t!("brewlog-brew-log") }} }
        }
        form { class: "bt-editor bt-brewlog-editor", onsubmit: save,
            if let Some(message) = problem() {
                p { class: "bt-error", role: "alert", "{message}" }
            }
            div { class: "bt-fields",
                Input {
                    label: "brewlog-batch-name",
                    field: fields().name,
                    r#type: "text",
                    on_change: move |value| fields.write().name = value,
                }
                Input {
                    label: "brewlog-brew-date",
                    field: fields().brew_date,
                    r#type: "date",
                    on_change: move |value| fields.write().brew_date = value,
                }
            }

            fieldset { class: "bt-brewlog-section",
                legend { {t!("brewlog-preboil")} }
                div { class: "bt-fields",
                    Input {
                        label: "brewlog-measured-pre-boil-gravity",
                        field: fields().measured_pre_boil_gravity_sg,
                        r#type: "number",
                        on_change: move |value| fields.write().measured_pre_boil_gravity_sg = value,
                    }
                    Input {
                        label: "brewlog-measured-pre-boil-volume-l",
                        field: fields().measured_pre_boil_volume_l,
                        r#type: "number",
                        on_change: move |value| fields.write().measured_pre_boil_volume_l = value,
                    }
                    Input {
                        label: "brewlog-measured-strike-temp-c",
                        field: fields().measured_strike_temp_c,
                        r#type: "number",
                        on_change: move |value| fields.write().measured_strike_temp_c = value,
                    }
                    Input {
                        label: "brewlog-measured-mash-final-temp-c",
                        field: fields().measured_mash_final_temp_c,
                        r#type: "number",
                        on_change: move |value| fields.write().measured_mash_final_temp_c = value,
                    }
                }
            }

            fieldset { class: "bt-brewlog-section",
                legend { {t!("brewlog-postboil")} }
                div { class: "bt-fields",
                    Input {
                        label: "brewlog-measured-original-gravity",
                        field: fields().measured_original_gravity_sg,
                        r#type: "number",
                        on_change: move |value| fields.write().measured_original_gravity_sg = value,
                    }
                    Input {
                        label: "brewlog-measured-post-boil-volume-l",
                        field: fields().measured_post_boil_volume_l,
                        r#type: "number",
                        on_change: move |value| fields.write().measured_post_boil_volume_l = value,
                    }
                    Input {
                        label: "brewlog-measured-volume-into-fermenter-l",
                        field: fields().measured_volume_into_fv_l,
                        r#type: "number",
                        on_change: move |value| fields.write().measured_volume_into_fv_l = value,
                    }
                    Input {
                        label: "brewlog-measured-pitch-temp-c",
                        field: fields().measured_pitch_temp_c,
                        r#type: "number",
                        on_change: move |value| fields.write().measured_pitch_temp_c = value,
                    }
                    div { class: "bt-field",
                        label { r#for: "brewlog-clarity", {t!("brewlog-measured-wort-clarity")} }
                        select {
                            id: "brewlog-clarity",
                            value: "{fields().measured_wort_clarity}",
                            onchange: move |event| fields.write().measured_wort_clarity = event.value(),
                            option { value: "", "{NOTHING}" }
                            for choice in QualitativeWortClarity::ALL {
                                option { key: "{choice:?}", value: "{choice.as_str()}", "{choice.display_name()}" }
                            }
                        }
                    }
                }
            }

            fieldset { class: "bt-brewlog-section",
                legend { {t!("brewlog-postferment")} }
                div { class: "bt-fields",
                    Input {
                        label: "brewlog-measured-final-gravity",
                        field: fields().measured_final_gravity_sg,
                        r#type: "number",
                        on_change: move |value| fields.write().measured_final_gravity_sg = value,
                    }
                    Input {
                        label: "brewlog-measured-final-volume-l",
                        field: fields().measured_final_volume,
                        r#type: "number",
                        on_change: move |value| fields.write().measured_final_volume = value,
                    }
                    Input {
                        label: "brewlog-ferment-date",
                        field: fields().ferment_date,
                        r#type: "date",
                        on_change: move |value| fields.write().ferment_date = value,
                    }
                }
            }

            div { class: "bt-field bt-brewlog-notes",
                label { r#for: "brewlog-notes", {t!("extras-notes")} }
                textarea {
                    id: "brewlog-notes",
                    rows: "4",
                    value: "{fields().notes}",
                    oninput: move |event| fields.write().notes = event.value(),
                }
            }

            Derived { log: derived.clone() }

            div { class: "bt-actions",
                button { r#type: "submit", class: "bt-primary", disabled: saving(),
                    {if saving() { t!("recipe-saving") } else { t!("options-save") }}
                }
                button {
                    r#type: "button",
                    class: "bt-secondary",
                    onclick: move |_| {
                        match on_done {
                            Some(done) => done.call(()),
                            None => {
                                navigator.push(Route::Recipe { id });
                            }
                        }
                    },
                    {t!("brewlog-cancel")}
                }
            }
        }
    }
}

/// The figures that follow from the readings, which are stored as well as shown.
#[component]
fn Derived(log: BrewLogRow) -> Element {
    rsx! {
        dl { class: "bt-facts bt-brewlog-derived",
            Figure { label: "brewlog-forecast-og", value: gravity(log.forecast_original_gravity_sg) }
            Figure { label: "brewlog-efficiency-into-boil-kettle", value: percent(log.computed_pre_boil_efficiency_pct) }
            Figure { label: "brewlog-brewhouse-efficiency", value: percent(log.computed_efficiency_pct) }
            Figure { label: "brewlog-projected-abv", value: percent(log.expected_alcohol_by_volume_pct) }
            Figure { label: "figure-abv", value: percent(log.computed_alcohol_by_volume_pct) }
            Figure { label: "brewlog-measured-attenuation", value: percent(log.computed_attenuation_pct) }
        }
    }
}

#[component]
fn Figure(label: &'static str, value: String) -> Element {
    rsx! {
        div { class: "bt-fact",
            dt { {crate::i18n::message(label)} }
            dd { "{value}" }
        }
    }
}

/// One labelled input, held as text for the same reason `Fields` is.
#[component]
fn Input(label: &'static str, field: String, on_change: EventHandler<String>, r#type: &'static str) -> Element {
    let id = format!("brewlog-{}", label.replace(' ', "-").to_lowercase());
    let (kind, mode) = super::format::input_kind(r#type);
    rsx! {
        div { class: "bt-field",
            label { r#for: "{id}", {crate::i18n::message(label)} }
            input {
                id: "{id}",
                r#type: kind,
                inputmode: mode,
                step: "any",
                value: "{field}",
                oninput: move |event| on_change.call(event.value()),
            }
        }
    }
}

/// Brewing the recipe: a brew log, and the ingredients off the shelf.
///
/// Ported from `MainWindow::brewItHelper`, which is the only thing in the application that
/// writes to the inventory on the brewer's behalf.  That is why it asks first, and why what it
/// could not take is reported rather than quietly dropped -- a lot measured in something other
/// than the recipe asks for, or a cupboard with less in it than the recipe needs, is for the
/// brewer to settle.
#[component]
fn BrewIt(id: i32) -> Element {
    let client = use_context::<Client>();
    let mut refresh = use_context::<super::recipe::Refresh>();
    let mut confirming = use_signal(|| false);
    let mut working = use_signal(|| false);
    let mut problem = use_signal(|| Option::<String>::None);
    let mut outcome = use_signal(|| Option::<bt_model::stock::Brewed>::None);

    let brew = move |_| {
        let client = client.clone();
        working.set(true);
        problem.set(None);
        spawn(async move {
            match client.brew(id).await {
                Ok(brewed) => {
                    working.set(false);
                    confirming.set(false);
                    outcome.set(Some(brewed));
                    // The new log belongs in the list behind this panel.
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
        if confirming() {
            span { class: "bt-confirm",
                {t!("brewlog-start-a-brew-log-and-take-the-ingredients-out-of-stock")}
                button { r#type: "button", class: "bt-primary", disabled: working(), onclick: brew,
                    {if working() { t!("brewlog-brewing") } else { t!("brewlog-brew-it") }}
                }
                button { r#type: "button", class: "bt-secondary", onclick: move |_| confirming.set(false), {t!("brewlog-cancel")} }
            }
        } else {
            button { r#type: "button", class: "bt-secondary", onclick: move |_| confirming.set(true), {t!("brewlog-brew-it")} }
        }
        if let Some(message) = problem() {
            p { class: "bt-error", role: "alert", "{message}" }
        }
        if let Some(brewed) = outcome() {
            div { class: "bt-brewed", role: "status",
                p {
                    {t!("brewlog-brewed")}
                    Open { kind: DialogKind::BrewLog { id, log: Some(brewed.brew_log.id) }, route: Route::EditBrewLog { id, log: brewed.brew_log.id }, class: "bt-link",
                        {t!("brewlog-fill-in-the-readings")}
                    }
                }
                if brewed.unaccounted.is_empty() {
                    p { class: "bt-note", {t!("brewlog-everything-it-used-came-out-of-stock")} }
                } else {
                    p { class: "bt-note",
                        {t!("brewlog-these-could-not-be-taken-from-stock-so-the-inventory-needs-adjusting-by-hand")}
                    }
                    ul { class: "bt-note",
                        for short in brewed.unaccounted.iter() {
                            li { key: "{short.kind:?}-{short.ingredient_id}", "{shortfall(short)}" }
                        }
                    }
                }
            }
        }
    }
}

/// One line of what the brew could not take, in the terms the C++ warning uses.
fn shortfall(short: &bt_model::stock::Unaccounted) -> String {
    let name = short.ingredient_name.as_deref().unwrap_or("an ingredient");
    match short.stock_measure.as_deref() {
        // The mismatch the C++ names first: the recipe asks for a mass, the lot is a volume.
        Some(stock) => format!(
            "{name}: the recipe measures it by {} but the stock is measured by {stock}, so {} was not taken",
            short.recipe_measure.to_lowercase(),
            number(Some(short.not_taken_from_stock), 3),
        ),
        None => format!("{name}: {} short", number(Some(short.not_taken_from_stock), 3)),
    }
}
