// SPDX-License-Identifier: GPL-3.0-or-later
//
// bt-ui/src/views/options.rs is part of Brewtarget, and is copyright the following authors 2026:
//   • The Brewtarget contributors
//
// Brewtarget is free software: you can redistribute it and/or modify it under the terms of the GNU General Public
// License as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later
// version.  See <http://www.gnu.org/licenses/>.
//
// Ported from ui/optionsDialog.ui

//! What the brewer has chosen.
//!
//! The first two tabs of `optionsDialog.ui`: which units to show each quantity in, and which
//! formulae to use.  The others -- language, the database engine, logging, snapshots -- are
//! either settled by how this is deployed or not ported; see `PLAN.md`.

use std::collections::BTreeMap;

use bt_measure::UnitSystem;
use dioxus::prelude::*;

use crate::t;
use serde_json::{Map, Value, json};

use super::table::{Failed, Loading};
use crate::Client;

/// Which tab is open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tab {
    Units,
    Formulas,
    Snapshots,
    Appearance,
}

/// The physical quantities worth offering a choice for, in the order the dialog has them.
///
/// Not every quantity: bitterness is only ever IBU and time only ever minutes, so there is
/// nothing to choose.  A quantity with one system is left out rather than shown as a list of
/// one.
fn choosable_quantities() -> Vec<(String, Vec<&'static str>)> {
    let mut by_quantity: BTreeMap<String, Vec<&'static str>> = BTreeMap::new();
    for system in UnitSystem::all() {
        let systems = by_quantity.entry(system.physical_quantity().to_owned()).or_default();
        if !systems.contains(&system.system_of_measurement()) {
            systems.push(system.system_of_measurement());
        }
    }
    by_quantity.into_iter().filter(|(_, systems)| systems.len() > 1).collect()
}

#[component]
pub fn Options() -> Element {
    let client = use_context::<Client>();
    let stored = use_resource(move || {
        let client = client.clone();
        async move { client.preferences().await }
    });
    let mut chosen = use_signal(Map::<String, Value>::new);
    let mut problem = use_signal(|| Option::<String>::None);
    let mut saved = use_signal(|| false);
    let mut tab = use_signal(|| Tab::Units);
    let state = use_context::<crate::theme::ThemeState>();

    use_effect(move || {
        if let Some(Ok(found)) = &*stored.read_unchecked() {
            // Appearance is a per-computer cookie, not a server preference, so it is not in
            // `found`.  Put it in the form beside the rest: the selects show what is in use, and
            // Save is what changes it.
            let mut all = found.clone();
            all.insert("theme".to_owned(), json!(state.theme.peek().clone()));
            all.insert("mode".to_owned(), json!(state.mode.peek().clone()));
            all.insert("scale".to_owned(), json!(*state.scale.peek()));
            chosen.set(all);
        }
    });

    match &*stored.read_unchecked() {
        None => return rsx! { Loading {} },
        Some(Err(error)) => return rsx! { Failed { message: error.to_string() } },
        Some(Ok(_)) => {}
    }

    let client = use_context::<Client>();
    let save = move |_| {
        let client = client.clone();
        let preferences = chosen();
        let theme = preferences.get("theme").and_then(Value::as_str).map(str::to_owned);
        let mode = preferences.get("mode").and_then(Value::as_str).map(str::to_owned);
        let scale = preferences.get("scale").and_then(Value::as_f64);
        // Appearance is the browser's cookie, not a server preference; the server refuses keys
        // it does not know.  Everything else goes to `/api/preferences` as before.
        let mut wire = preferences.clone();
        wire.remove("theme");
        wire.remove("mode");
        wire.remove("scale");
        problem.set(None);
        saved.set(false);
        spawn(async move {
            match client.set_preferences(&wire).await {
                Ok(_) => {
                    if let Some(theme) = theme {
                        state.set_theme(&client, &theme);
                    }
                    if let Some(mode) = mode {
                        state.set_mode(&client, &mode);
                    }
                    if let Some(scale) = scale {
                        state.set_scale(&client, scale);
                    }
                    saved.set(true);
                }
                Err(error) => problem.set(Some(error.to_string())),
            }
        });
    };

    let open = tab();
    rsx! {
        h2 { {t!("nav-options")} }
        div { class: "bt-tabs", role: "tablist",
            for (entry, title) in [
                (Tab::Units, t!("options-units-precision")),
                (Tab::Formulas, t!("options-formulas")),
                (Tab::Snapshots, t!("context-snapshots")),
                (Tab::Appearance, t!("options-appearance")),
            ]
            {
                button {
                    key: "{title}",
                    r#type: "button",
                    role: "tab",
                    class: if entry == open { "bt-tab bt-chosen" } else { "bt-tab" },
                    aria_selected: "{entry == open}",
                    onclick: move |_| tab.set(entry),
                    "{title}"
                }
            }
        }

        div { class: "bt-tool",
            if let Some(message) = problem() {
                p { class: "bt-error", role: "alert", "{message}" }
            }
            if saved() {
                p { class: "bt-done", role: "status", {t!("options-saved")} }
            }

            match open {
                Tab::Units => rsx! {
                    p { class: "bt-note",
                        {t!("options-units-note")}
                    }
                    div { class: "bt-fields",
                        for (quantity, systems) in choosable_quantities() {
                            UnitChoice {
                                key: "{quantity}",
                                quantity: quantity.clone(),
                                systems: systems.clone(),
                                chosen,
                            }
                        }
                    }
                },
                Tab::Formulas => rsx! {
                    div { class: "bt-fields",
                        Choice {
                            label: "options-ibu",
                            field: "ibu_formula",
                            options: bt_calc::ibu::Formula::ALL.iter().map(|formula| formula.as_str()).collect::<Vec<_>>(),
                            chosen,
                        }
                        Choice {
                            label: "figure-color",
                            field: "color_formula",
                            options: bt_calc::color::ColorFormula::ALL.iter().map(|formula| formula.as_str()).collect::<Vec<_>>(),
                            chosen,
                        }
                    }
                    h3 { class: "bt-group", {t!("options-ibu-adjustments")} }
                    p { class: "bt-note",
                        {t!("options-formulas-note")}
                    }
                    div { class: "bt-fields",
                        Percentage { label: "options-mash-hop", field: "mash_hop_pct", chosen }
                        Percentage { label: "options-first-wort", field: "first_wort_hop_pct", chosen }
                    }
                },
                Tab::Snapshots => rsx! {
                    p { class: "bt-note",
                        {t!("options-snapshots-note")}
                    }
                    div { class: "bt-fields",
                        Boolean { label: "options-enable-automatic-snapshots", field: "versioning", chosen }
                        Boolean { label: "options-deleting-a-recipe-also-deletes-its-snapshots", field: "delete_snapshots", chosen }
                        Boolean { label: "options-show-snapshots-by-default", field: "show_snapshots", chosen }
                    }
                },
                Tab::Appearance => rsx! {
                    p { class: "bt-note",
                        {t!("options-appearance-note")}
                    }
                    div { class: "bt-fields",
                        LanguageChoice { chosen }
                        SeparatorChoice { chosen }
                        ThemeChoice { label: "options-theme", field: "theme", options: vec!["modern", "classic"], chosen }
                        ThemeChoice { label: "options-mode", field: "mode", options: vec!["system", "light", "dark"], chosen }
                        ScaleChoice { chosen }
                    }
                },
            }

            div { class: "bt-actions",
                button { r#type: "button", class: "bt-primary", onclick: save, {t!("options-save")} }
            }
        }
    }
}

/// Which system of measurement to show one quantity in.
#[component]
fn UnitChoice(quantity: String, systems: Vec<&'static str>, chosen: Signal<Map<String, Value>>) -> Element {
    let mut chosen = chosen;
    let current = chosen()
        .get("units")
        .and_then(Value::as_object)
        .and_then(|units| units.get(&quantity))
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    let id = format!("units-{quantity}");

    rsx! {
        div { class: "bt-field",
            label { r#for: "{id}", {super::format::shown(&readable(&quantity))} }
            select {
                id: "{id}",
                value: "{current}",
                onchange: move |event| {
                    let mut all = chosen();
                    let units = all.entry("units").or_insert_with(|| json!({}));
                    if let Some(units) = units.as_object_mut() {
                        if event.value().is_empty() {
                            units.remove(&quantity);
                        } else {
                            units.insert(quantity.clone(), json!(event.value()));
                        }
                    }
                    chosen.set(all);
                },
                option { value: "", {t!("options-default")} }
                for system in systems.iter() {
                    option { key: "{system}", value: "{system}", {super::format::shown(&readable(system))} }
                }
            }
        }
    }
}

/// One choice from a fixed list.
#[component]
fn Choice(
    label: &'static str,
    field: &'static str,
    options: Vec<&'static str>,
    chosen: Signal<Map<String, Value>>,
) -> Element {
    let mut chosen = chosen;
    let current = chosen().get(field).and_then(Value::as_str).unwrap_or_default().to_owned();
    rsx! {
        div { class: "bt-field",
            label { r#for: "{field}", {crate::i18n::message(label)} }
            select {
                id: "{field}",
                value: "{current}",
                onchange: move |event| {
                    let mut all = chosen();
                    all.insert(field.to_owned(), json!(event.value()));
                    chosen.set(all);
                },
                for option in options.iter() {
                    option { key: "{option}", value: "{option}", {super::format::shown(&formula_name(option))} }
                }
            }
        }
    }
}

/// Put the scale into the form; Save applies it with the rest.
fn set_scale(mut chosen: Signal<Map<String, Value>>, value: f64) {
    let value = value.clamp(crate::theme::MIN_SCALE, crate::theme::MAX_SCALE);
    let mut all = chosen();
    all.insert("scale".to_owned(), json!(value));
    chosen.set(all);
}

/// How large the classic frame is drawn.  A slider to find the size by eye and a box to type an
/// exact one, both setting the same figure, saved with the rest.
///
/// Only the classic theme honours it -- the modern one lays itself out to the window -- so the
/// control says so, and is disabled, when the modern theme is chosen.  The theme being staged in
/// this same form counts, so choosing Classic enables the scale before Save is pressed.
#[component]
fn ScaleChoice(chosen: Signal<Map<String, Value>>) -> Element {
    let state = use_context::<crate::theme::ThemeState>();
    let classic = chosen()
        .get("theme")
        .and_then(Value::as_str)
        .map(|theme| theme == "classic")
        .unwrap_or_else(|| state.theme() == "classic");
    let current = chosen().get("scale").and_then(Value::as_f64).unwrap_or(*state.scale.read());

    rsx! {
        div { class: "bt-field",
            label { r#for: "scale", {t!("options-scale")} }
            div { class: "bt-scale",
                input {
                    r#type: "range",
                    id: "scale",
                    min: "{crate::theme::MIN_SCALE}",
                    max: "{crate::theme::MAX_SCALE}",
                    step: "0.05",
                    value: "{current}",
                    disabled: !classic,
                    oninput: move |event| {
                        if let Ok(value) = event.value().parse::<f64>() { set_scale(chosen, value) }
                    },
                }
                input {
                    r#type: "text",
                    inputmode: "decimal",
                    class: "bt-scale-number",
                    aria_label: t!("options-scale"),
                    min: "{crate::theme::MIN_SCALE}",
                    max: "{crate::theme::MAX_SCALE}",
                    step: "0.05",
                    value: "{current}",
                    disabled: !classic,
                    oninput: move |event| {
                        if let Ok(value) = event.value().parse::<f64>() { set_scale(chosen, value) }
                    },
                }
                button {
                    r#type: "button",
                    class: "bt-secondary",
                    disabled: !classic,
                    onclick: move |_| set_scale(chosen, 1.0),
                    {t!("options-reset")}
                }
            }
        }
        if !classic {
            p { class: "bt-note", {t!("options-the-scale-applies-to-the-classic-theme-the-modern-one-lays-itself-out-to-the-window")} }
        }
    }
}

/// Which language the interface is read in.
///
/// `comboBox_lang` in `ui/optionsDialog.ui`, which lists every language Brewtarget has been
/// translated into.  This lists every language it *could* be read in, and says of each one
/// whether there is a catalogue for it yet: the Qt translations are still `.ts` files that
/// have not been converted, so choosing one of those would silently leave the screen in
/// English.  Saying so is better than appearing to do nothing.
///
/// Each name is given in its own language as well as in English, so that a brewer who has set
/// Greek by accident can find the way back.
#[component]
fn LanguageChoice(chosen: Signal<Map<String, Value>>) -> Element {
    let client = use_context::<Client>();
    let state = use_context::<crate::theme::ThemeState>();
    let mut chosen = chosen;
    let current = chosen().get("language").and_then(Value::as_str).unwrap_or("system").to_owned();

    rsx! {
        div { class: "bt-field",
            label { r#for: "language", {crate::t!("options-language")} }
            select {
                id: "language",
                value: "{current}",
                onchange: move |event| {
                    let value = event.value();
                    state.set_language(&client, &value);
                    let mut all = chosen();
                    all.insert("language".to_owned(), json!(value));
                    chosen.set(all);
                },
                option { value: "system", {crate::t!("options-language-system")} }
                for language in crate::i18n::LANGUAGES.iter() {
                    option {
                        key: "{language.code}",
                        value: "{language.code}",
                        disabled: crate::i18n::coverage(language.code).is_none(),
                        {name_of(language)}
                    }
                }
            }
        }
    }
}

/// How figures are written: following the language, or said outright.
///
/// Worth asking rather than inferring.  A brewer reading the interface in one language may
/// well write figures the way another does, and until this existed the browser decided -- so
/// a recipe showed 25,55 in the box it was typed in and 25.55 in the line below.
#[component]
fn SeparatorChoice(chosen: Signal<Map<String, Value>>) -> Element {
    let client = use_context::<Client>();
    let state = use_context::<crate::theme::ThemeState>();
    let mut chosen = chosen;
    let current = chosen().get("decimal_separator").and_then(Value::as_str).unwrap_or("language").to_owned();

    rsx! {
        div { class: "bt-field",
            label { r#for: "decimal_separator", {crate::t!("options-decimal-separator")} }
            select {
                id: "decimal_separator",
                value: "{current}",
                onchange: move |event| {
                    let value = event.value();
                    state.set_separator(&client, &value);
                    let mut all = chosen();
                    all.insert("decimal_separator".to_owned(), json!(value));
                    chosen.set(all);
                },
                option { value: "language", {crate::t!("options-decimal-language")} }
                option { value: "point", {crate::t!("options-decimal-point")} }
                option { value: "comma", {crate::t!("options-decimal-comma")} }
            }
        }
    }
}

/// How one language is listed: its own name, the English one where they differ, and how much
/// of the interface it actually covers.
///
/// The share is shown rather than hidden.  The Qt translations were written against the Qt
/// interface, and carrying them across leaves most languages answering a third to a half of
/// what this one says -- which is worth knowing before choosing one, not after.
fn name_of(language: &crate::i18n::Language) -> String {
    // Separated by a dash rather than nested in brackets: several of these names already
    // carry a parenthesis of their own, and "Português (Brasil) (Portuguese (Brazil))" is
    // harder to read than the thing it is trying to clarify.
    let name = if language.native == language.english {
        language.english.to_owned()
    } else {
        format!("{} — {}", language.native, language.english)
    };
    match crate::i18n::coverage(language.code) {
        Some(100) => name,
        Some(share) => crate::t!("options-language-partly", name = name, share = share),
        None => crate::t!("options-language-untranslated", name = name),
    }
}

/// The theme or mode choice.
///
/// Choosing one stages it in the form.  It is applied with the rest when Save is pressed: a live
/// switch from the modern frame to the classic one rebuilds the shell around this screen, which
/// used to throw the screen away before the choice could be saved.
#[component]
fn ThemeChoice(
    label: &'static str,
    field: &'static str,
    options: Vec<&'static str>,
    chosen: Signal<Map<String, Value>>,
) -> Element {
    let state = use_context::<crate::theme::ThemeState>();
    let mut chosen = chosen;
    let current = chosen()
        .get(field)
        .and_then(Value::as_str)
        .map(str::to_owned)
        .unwrap_or_else(|| if field == "theme" { state.theme() } else { state.mode() });
    rsx! {
        div { class: "bt-field",
            label { r#for: "{field}", {crate::i18n::message(label)} }
            select {
                id: "{field}",
                value: "{current}",
                onchange: move |event| {
                    let mut all = chosen();
                    all.insert(field.to_owned(), json!(event.value()));
                    chosen.set(all);
                },
                for option in options.iter() {
                    option { key: "{option}", value: "{option}", {super::format::shown(&readable(option))} }
                }
            }
        }
    }
}

/// A percentage someone types in.
#[component]
fn Percentage(label: &'static str, field: &'static str, chosen: Signal<Map<String, Value>>) -> Element {
    let mut chosen = chosen;
    let current = chosen().get(field).and_then(Value::as_f64).unwrap_or(0.0);
    rsx! {
        div { class: "bt-field",
            label { r#for: "{field}", {crate::i18n::message(label)} }
            input {
                id: "{field}",
                r#type: "text",
                inputmode: "decimal",
                step: "any",
                value: "{current}",
                oninput: move |event| {
                    if let Ok(value) = event.value().trim().parse::<f64>() {
                        let mut all = chosen();
                        all.insert(field.to_owned(), json!(value));
                        chosen.set(all);
                    }
                },
            }
        }
    }
}

/// A true-or-false choice someone ticks.
#[component]
fn Boolean(label: &'static str, field: &'static str, chosen: Signal<Map<String, Value>>) -> Element {
    let mut chosen = chosen;
    let current = chosen().get(field).and_then(Value::as_bool).unwrap_or(false);
    rsx! {
        div { class: "bt-field",
            label { r#for: "{field}", {crate::i18n::message(label)} }
            input {
                id: "{field}",
                r#type: "checkbox",
                checked: current,
                onchange: move |event| {
                    let mut all = chosen();
                    all.insert(field.to_owned(), json!(event.value() == "true"));
                    chosen.set(all);
                },
            }
        }
    }
}

/// `UsCustomary` becomes `Us Customary`, `mibu` becomes `Mibu`.
///
/// These names come from the C++ enums, which are written for code rather than for reading.
/// The Qt dialog has its own list of labels; until that is extracted this at least puts spaces
/// in the right places.
/// What a formula is called, where capitalising its stored spelling would not do.
///
/// The formulae are stored in lower case -- `mibu`, `smph` -- and are acronyms or named
/// after people, so `readable` alone would write them `Mibu` and `Smph`.  Nothing else about
/// them is translated: Tinseth is Tinseth in every language.
fn formula_name(stored: &str) -> String {
    match stored {
        "mibu" => "mIBU".to_owned(),
        "smph" => "SMPH".to_owned(),
        other => readable(other),
    }
}

fn readable(value: &str) -> String {
    let mut out = String::new();
    for (index, character) in value.chars().enumerate() {
        if index > 0 && character.is_uppercase() {
            out.push(' ');
        }
        if index == 0 {
            out.extend(character.to_uppercase());
        } else {
            out.push(character);
        }
    }
    out
}
