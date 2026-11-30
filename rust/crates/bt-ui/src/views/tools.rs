// SPDX-License-Identifier: GPL-3.0-or-later
//
// bt-ui/src/views/tools.rs is part of Brewtarget, and is copyright the following authors 2026:
//   • The Brewtarget contributors
//
// Brewtarget is free software: you can redistribute it and/or modify it under the terms of the GNU General Public
// License as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later
// version.  See <http://www.gnu.org/licenses/>.
//
// Ported from src/tools/{AlcoholTool,HydrometerTool,RefractoDialog,PitchDialog,PrimingDialog,
// StrikeWaterDialog}.cpp

//! The small tools: seven calculators that answer one question each.
//!
//! In the Qt application these are dialogs off the Tools menu.  Here they are screens, since a
//! dialog is a desktop idiom and an address is a better one on the web -- a brewer can keep the
//! refractometer tool open on a phone beside the kettle.
//!
//! Each works the same way: type numbers in, read the answer out.  Nothing is stored, so there
//! is nothing to save and no way to lose anything.

use dioxus::prelude::*;

use crate::t;

use bt_measure::Unit;

use super::format::NOTHING;

/// Which tool is being used.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tool {
    StrikeWater,
    Refractometer,
    Hydrometer,
    Alcohol,
    Priming,
    PitchRate,
    UnitConversion,
}

impl Tool {
    pub const ALL: [Self; 7] = [
        Self::StrikeWater,
        Self::Refractometer,
        Self::Hydrometer,
        Self::Alcohol,
        Self::Priming,
        Self::PitchRate,
        Self::UnitConversion,
    ];

    pub fn title(self) -> String {
        match self {
            Self::StrikeWater => t!("tools-strike-water"),
            Self::Refractometer => t!("tools-refractometer"),
            Self::Hydrometer => t!("tools-hydrometer"),
            Self::Alcohol => t!("tools-alcohol"),
            Self::Priming => t!("tools-priming"),
            Self::PitchRate => t!("tools-pitch-rate"),
            Self::UnitConversion => t!("tools-unit-conversion"),
        }
    }

    /// What this tool is called in an address.
    pub fn slug(self) -> &'static str {
        match self {
            Self::StrikeWater => "strike-water",
            Self::Refractometer => "refractometer",
            Self::Hydrometer => "hydrometer",
            Self::Alcohol => "alcohol",
            Self::Priming => "priming",
            Self::PitchRate => "pitch-rate",
            Self::UnitConversion => "unit-conversion",
        }
    }
}

impl std::fmt::Display for Tool {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(self.slug())
    }
}

/// An address naming a tool that does not exist.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("there is no tool called {0:?}")]
pub struct NoSuchTool(String);

impl std::str::FromStr for Tool {
    type Err = NoSuchTool;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        Self::ALL.into_iter().find(|tool| tool.slug() == value).ok_or_else(|| NoSuchTool(value.to_owned()))
    }
}

/// A number typed into a tool.
///
/// Kept as text rather than as a number so that a half-typed "1." or an empty box is a state
/// the screen can be in, rather than something that has to be rejected as it is typed.
#[derive(Clone, Copy, PartialEq)]
struct Field(Signal<String>);

impl Field {
    fn value(&self) -> Option<f64> {
        self.0.read().trim().parse().ok()
    }
}

/// One labelled input.
#[component]
fn Input(label: &'static str, field: Field, #[props(default)] suffix: &'static str) -> Element {
    let id = format!("tool-{}", label.replace(' ', "-").to_lowercase());
    let mut value = field.0;
    rsx! {
        div { class: "bt-field",
            label { r#for: "{id}", {crate::i18n::message(label)} }
            div { class: "bt-input-row",
                input {
                    id: "{id}",
                    r#type: "number",
                    step: "any",
                    value: "{value}",
                    oninput: move |event| value.set(event.value()),
                }
                if !suffix.is_empty() {
                    span { class: "bt-suffix", "{suffix}" }
                }
            }
        }
    }
}

/// One answer.
#[component]
fn Answer(label: &'static str, value: String) -> Element {
    rsx! {
        div { class: "bt-figure",
            dt { {crate::i18n::message(label)} }
            dd { "{value}" }
        }
    }
}

/// Format an answer, or a dash where there is not enough to work one out.
fn answer(value: Option<f64>, precision: usize, suffix: &str) -> String {
    match value {
        Some(value) if value.is_finite() => format!("{value:.precision$}{suffix}"),
        _ => NOTHING.to_owned(),
    }
}

/// Whichever tool the address names.
#[component]
pub fn Tools(tool: Tool) -> Element {
    rsx! {
        h2 { class: "bt-tool-heading",
            super::icon::Icon { src: super::icon::tool(tool), alt: tool.title(), size: "1.5rem" }
            "{tool.title()}"
        }
        div { class: "bt-tool",
            match tool {
                Tool::StrikeWater => rsx! { StrikeWater {} },
                Tool::Refractometer => rsx! { Refractometer {} },
                Tool::Hydrometer => rsx! { Hydrometer {} },
                Tool::Alcohol => rsx! { Alcohol {} },
                Tool::Priming => rsx! { Priming {} },
                Tool::PitchRate => rsx! { PitchRate {} },
                Tool::UnitConversion => rsx! { UnitConversion {} },
            }
        }
    }
}

/// How hot the strike water has to be, and how much to add for a step infusion.
#[component]
fn StrikeWater() -> Element {
    let grain_temp = Field(use_signal(|| "20".to_owned()));
    let target = Field(use_signal(|| "66".to_owned()));
    let thickness = Field(use_signal(|| "3".to_owned()));

    let mash_from = Field(use_signal(|| "66".to_owned()));
    let mash_to = Field(use_signal(|| "72".to_owned()));
    let grain_kg = Field(use_signal(|| "5".to_owned()));
    let water_temp = Field(use_signal(|| "100".to_owned()));
    let mash_volume = Field(use_signal(|| "16".to_owned()));

    let strike = match (grain_temp.value(), target.value(), thickness.value()) {
        (Some(grain), Some(target), Some(thickness)) => bt_calc::tools::strike_water_temp_c(grain, target, thickness),
        _ => None,
    };
    let infusion = match (mash_from.value(), mash_to.value(), grain_kg.value(), water_temp.value(), mash_volume.value())
    {
        (Some(from), Some(to), Some(grain), Some(water), Some(volume)) => {
            bt_calc::tools::mash_infusion_l(from, to, grain, water, volume)
        }
        _ => None,
    };

    rsx! {
        h3 { class: "bt-group", {t!("tools-initial-infusion")} }
        div { class: "bt-fields",
            Input { label: "tools-original-grain-temperature", field: grain_temp, suffix: "°C" }
            Input { label: "tools-target-mash-temperature", field: target, suffix: "°C" }
            Input { label: "tools-water-to-grain", field: thickness, suffix: "L/kg" }
        }
        dl { class: "bt-derived",
            Answer { label: "tools-strike-water-temperature", value: answer(strike, 1, " °C") }
        }

        h3 { class: "bt-group", {t!("tools-mash-infusion")} }
        div { class: "bt-fields",
            Input { label: "tools-actual-mash-temperature", field: mash_from, suffix: "°C" }
            Input { label: "tools-target-mash-temperature", field: mash_to, suffix: "°C" }
            Input { label: "tools-grain-weight", field: grain_kg, suffix: "kg" }
            Input { label: "tools-infusion-water-temperature", field: water_temp, suffix: "°C" }
            Input { label: "tools-total-volume-of-water", field: mash_volume, suffix: "L" }
        }
        dl { class: "bt-derived",
            Answer { label: "tools-volume-to-add", value: answer(infusion, 2, " L") }
        }
    }
}

/// What a refractometer reading means once there is alcohol in the sample.
#[component]
fn Refractometer() -> Element {
    let original_plato = Field(use_signal(|| "12".to_owned()));
    let current_plato = Field(use_signal(|| "6".to_owned()));

    let (og, sg, abv, abw, index, real_extract) = match (original_plato.value(), current_plato.value()) {
        (Some(original), Some(current)) => {
            let og = bt_calc::algorithms::plato_to_sg_20c20c(original);
            let sg = bt_calc::algorithms::sg_by_starting_plato(original, current);
            (
                Some(og),
                Some(sg),
                Some(bt_calc::algorithms::abv_by_sg_plato(sg, original)),
                Some(bt_calc::algorithms::abw_by_sg_plato(sg, original)),
                Some(bt_calc::algorithms::refractive_index(original)),
                Some(bt_calc::algorithms::real_extract(sg, original)),
            )
        }
        _ => (None, None, None, None, None, None),
    };

    rsx! {
        p { class: "bt-note",
            "Alcohol bends light differently from sugar, so a refractometer over-reads once
             fermentation has started.  Given what it read before and now, this works out what the
             beer is actually doing."
        }
        div { class: "bt-fields",
            Input { label: "tools-original-plato", field: original_plato, suffix: "°P" }
            Input { label: "tools-current-plato", field: current_plato, suffix: "°P" }
        }
        dl { class: "bt-derived",
            Answer { label: "tools-og-20-c", value: answer(og, 3, "") }
            Answer { label: "tools-sg-20-c", value: answer(sg, 3, "") }
            Answer { label: "figure-abv", value: answer(abv, 1, "%") }
            Answer { label: "tools-abw", value: answer(abw, 1, "%") }
            Answer { label: "tools-refractive-index", value: answer(index, 4, "") }
            Answer { label: "tools-real-extract", value: answer(real_extract, 2, " °P") }
        }
    }
}

/// What a hydrometer reading means at a temperature it was not calibrated for.
///
/// Ported from `src/tools/HydrometerTool.cpp`.
#[component]
fn Hydrometer() -> Element {
    let measured = Field(use_signal(|| "1.050".to_owned()));
    let reading_temp = Field(use_signal(|| "30".to_owned()));
    let calibration_temp = Field(use_signal(|| "20".to_owned()));

    let actual = match (measured.value(), reading_temp.value(), calibration_temp.value()) {
        (Some(measured), Some(reading), Some(calibration)) => {
            Some(bt_calc::algorithms::correct_sg_for_temperature(measured, reading, calibration))
        }
        _ => None,
    };

    rsx! {
        p { class: "bt-note",
            "Wort is less dense when it is warm, so a hydrometer reads low in hot wort and high in
             cold.  A hydrometer is calibrated for one temperature; this corrects a reading taken
             at another."
        }
        div { class: "bt-fields",
            Input { label: "tools-measured-gravity", field: measured }
            Input { label: "tools-at-temperature", field: reading_temp, suffix: "°C" }
            Input { label: "tools-calibrated-at", field: calibration_temp, suffix: "°C" }
        }
        dl { class: "bt-derived",
            Answer { label: "tools-actual-sg", value: answer(actual, 4, "") }
        }
    }
}

/// The alcohol a brew has, from its original and final gravities.
///
/// Ported from `src/tools/AlcoholTool.cpp`.  The advanced mode temperature-corrects each reading
/// against the hydrometer's calibration temperature before working out the ABV.
#[component]
fn Alcohol() -> Element {
    let og = Field(use_signal(|| "1.050".to_owned()));
    let fg = Field(use_signal(|| "1.010".to_owned()));
    let mut advanced = use_signal(|| false);
    let og_temp = Field(use_signal(|| "20".to_owned()));
    let fg_temp = Field(use_signal(|| "20".to_owned()));
    let calibration = Field(use_signal(|| "20".to_owned()));

    // A reading corrected for temperature, or nothing when the correction cannot be made.
    let corrected = |reading: Option<f64>, temp: Option<f64>| -> Option<f64> {
        match (reading, temp, calibration.value()) {
            (Some(reading), Some(temp), Some(calibration)) if calibration != 0.0 && temp != 0.0 => {
                Some(bt_calc::algorithms::correct_sg_for_temperature(reading, temp, calibration))
            }
            _ => None,
        }
    };

    let (og_used, fg_used) = match (og.value(), fg.value()) {
        (og, fg) if advanced() => (corrected(og, og_temp.value()), corrected(fg, fg_temp.value())),
        (og, fg) => (og, fg),
    };
    let abv = match (og_used, fg_used) {
        (Some(og), Some(fg)) if og >= fg => Some(bt_calc::algorithms::abv_from_og_and_fg(og, fg)),
        _ => None,
    };

    rsx! {
        p { class: "bt-note",
            "How much alcohol a brew has, from what its gravity was before and after the yeast
             worked.  The advanced mode corrects each reading for the temperature it was taken at."
        }
        div { class: "bt-fields",
            Input { label: "tools-original-gravity-og", field: og }
            Input { label: "tools-final-gravity-fg", field: fg }
            div { class: "bt-field",
                label { r#for: "alcohol-advanced", {t!("tools-advanced-mode")} }
                input {
                    id: "alcohol-advanced",
                    r#type: "checkbox",
                    checked: advanced(),
                    onchange: move |event| advanced.set(event.value() == "true"),
                }
            }
            if advanced() {
                Input { label: "tools-og-temperature", field: og_temp, suffix: "°C" }
                Input { label: "tools-fg-temperature", field: fg_temp, suffix: "°C" }
                Input { label: "tools-hydrometer-calibration", field: calibration, suffix: "°C" }
            }
        }
        dl { class: "bt-derived",
            if advanced() {
                Answer { label: "tools-corrected-og", value: answer(og_used, 3, "") }
                Answer { label: "tools-corrected-fg", value: answer(fg_used, 3, "") }
            }
            Answer { label: "figure-abv", value: answer(abv, 2, "%") }
        }
    }
}

/// How much sugar to prime with.
#[component]
fn Priming() -> Element {
    use bt_calc::tools::PrimingSugar;

    let beer_l = Field(use_signal(|| "19".to_owned()));
    let temp_c = Field(use_signal(|| "20".to_owned()));
    let vols = Field(use_signal(|| "2.4".to_owned()));
    let mut sugar = use_signal(|| PrimingSugar::Sucrose);

    let sugars: [(PrimingSugar, String); 4] = [
        (PrimingSugar::GlucoseMonohydrate, t!("tools-glucose-monohydrate-corn-sugar")),
        (PrimingSugar::Glucose, t!("tools-anhydrous-glucose")),
        (PrimingSugar::Sucrose, t!("tools-sucrose-table-sugar")),
        (PrimingSugar::DryMaltExtract, t!("tools-dry-malt-extract")),
    ];

    let grams = match (beer_l.value(), temp_c.value(), vols.value()) {
        (Some(beer), Some(temp), Some(vols)) => Some(bt_calc::tools::priming_sugar_g(beer, temp, vols, sugar())),
        _ => None,
    };
    let residual = temp_c.value().map(bt_calc::tools::residual_carbonation_vols);

    rsx! {
        div { class: "bt-fields",
            Input { label: "tools-collected-beer-volume", field: beer_l, suffix: "L" }
            Input { label: "tools-beer-temperature", field: temp_c, suffix: "°C" }
            Input { label: "tools-desired-volumes", field: vols, suffix: "vols" }
            div { class: "bt-field",
                label { {t!("tools-prime-with")} }
                select {
                    value: "{sugar():?}",
                    onchange: {
                        // The list holds its names now, so the handler keeps a copy of it.
                        let sugars = sugars.clone();
                        move |event: Event<FormData>| {
                            if let Some((chosen, _)) =
                                sugars.iter().find(|(kind, _)| format!("{kind:?}") == event.value())
                            {
                                sugar.set(*chosen);
                            }
                        }
                    },
                    for (kind, name) in sugars.clone() {
                        option { key: "{kind:?}", value: "{kind:?}", "{name}" }
                    }
                }
            }
        }
        dl { class: "bt-derived",
            Answer { label: "tools-sugar-needed", value: answer(grams, 1, " g") }
            Answer { label: "tools-already-dissolved", value: answer(residual, 2, " vols") }
        }
        if grams == Some(0.0) {
            p { class: "bt-note",
                "The beer already holds at least as much carbon dioxide as asked for, so there is
                 nothing to add.  Conditioning it colder would hold more in."
            }
        }
    }
}

/// How much yeast to pitch.
#[component]
fn PitchRate() -> Element {
    let volume_l = Field(use_signal(|| "20".to_owned()));
    let plato = Field(use_signal(|| "12".to_owned()));
    let rate = Field(use_signal(|| "0.75".to_owned()));
    let viability = Field(use_signal(|| "100".to_owned()));

    let pitch = match (volume_l.value(), plato.value(), rate.value(), viability.value()) {
        (Some(volume), Some(plato), Some(rate), Some(viability)) => {
            // A fresh pack is about 100 billion cells; viability takes a share off that.
            Some(bt_calc::tools::pitch(volume, plato, rate, 100.0 * viability / 100.0))
        }
        _ => None,
    };

    rsx! {
        p { class: "bt-note",
            "A typical ale is pitched at about 0.75 million cells per millilitre per degree Plato,
             and a lager at about twice that."
        }
        div { class: "bt-fields",
            Input { label: "tools-wort-volume", field: volume_l, suffix: "L" }
            Input { label: "tools-original-gravity", field: plato, suffix: "°P" }
            Input { label: "tools-pitch-rate", field: rate, suffix: "M/(mL·°P)" }
            Input { label: "tools-yeast-viability", field: viability, suffix: "%" }
        }
        dl { class: "bt-derived",
            Answer { label: "tools-cells-required", value: answer(pitch.map(|p| p.cells_billions), 0, " billion") }
            Answer { label: "tools-vials-smack-packs", value: answer(pitch.map(|p| p.vials), 1, "") }
            Answer { label: "tools-dry-yeast", value: answer(pitch.map(|p| p.dry_grams), 1, " g") }
        }
    }
}

/// Every unit the converter offers, alphabetically.
fn units_by_name() -> Vec<Unit> {
    let mut units: Vec<Unit> = Unit::all().collect();
    units.sort_by_key(|unit| unit.name().to_ascii_lowercase());
    units
}

/// A value in one unit, expressed in another.
///
/// Ported from `src/tools/UnitConversionTool.cpp`, which takes the amount and both units as text.
/// Here the units are chosen from a list rather than typed, because the list is what `bt-measure`
/// actually knows -- and typing "kg" into a box is the desktop way of choosing the same thing.
#[component]
fn UnitConversion() -> Element {
    let units = units_by_name();
    let value = Field(use_signal(|| "1".to_owned()));
    let mut from = use_signal(|| "kilograms".to_owned());
    let mut to = use_signal(|| "grams".to_owned());

    let shown = match (value.value(), Unit::by_name(&from()), Unit::by_name(&to())) {
        // A quantity converted into a unit that measures something else is not an answer.
        (Some(value), Some(from), Some(to)) if from.physical_quantity() == to.physical_quantity() => {
            let converted = from.convert_to(to, value);
            if converted.is_finite() { format!("{converted:.4} {}", to.name()) } else { NOTHING.to_owned() }
        }
        _ => NOTHING.to_owned(),
    };

    rsx! {
        p { class: "bt-note",
            "What a quantity is in one unit, expressed in another -- 5.5 kg in pounds, say.  A unit
             only converts to another that measures the same thing."
        }
        div { class: "bt-fields",
            Input { label: "tools-value", field: value }
            div { class: "bt-field",
                label { r#for: "convert-from", {t!("tools-from")} }
                select {
                    id: "convert-from",
                    value: "{from()}",
                    onchange: move |event| from.set(event.value()),
                    for unit in units.iter() {
                        option { key: "{unit.name()}", value: "{unit.name()}", {super::format::shown(unit.name())} }
                    }
                }
            }
            div { class: "bt-field",
                label { r#for: "convert-to", {t!("tools-to")} }
                select {
                    id: "convert-to",
                    value: "{to()}",
                    onchange: move |event| to.set(event.value()),
                    for unit in units.iter() {
                        option { key: "{unit.name()}", value: "{unit.name()}", {super::format::shown(unit.name())} }
                    }
                }
            }
        }
        dl { class: "bt-derived",
            Answer { label: "tools-result", value: shown }
        }
    }
}
