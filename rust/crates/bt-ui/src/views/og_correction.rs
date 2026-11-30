// SPDX-License-Identifier: GPL-3.0-or-later
//
// bt-ui/src/views/og_correction.rs is part of Brewtarget, and is copyright the following authors 2026:
//   • The Brewtarget contributors
//
// Brewtarget is free software: you can redistribute it and/or modify it under the terms of the GNU General Public
// License as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later
// version.  See <http://www.gnu.org/licenses/>.
//
// Ported from src/tools/OgCorrectionTool.cpp @ 17ac625c56c7a6fd9686737b724332f1e33f0335

//! Correcting an original gravity in the boil.
//!
//! If a brew overshoots or undershoots its efficiency, this works out what the wort will come to
//! if left alone, and the two remedies -- adding water, or boiling down -- and how much sugar or
//! DME to add instead.  The Qt tool reads the current recipe; here it is reached from one.

use bt_model::recipe::Recipe;
use dioxus::prelude::*;

use crate::t;

use super::format::number;
use super::table::{Failed, Loading};
use crate::Client;
use crate::route::Route;

#[component]
pub fn OgCorrection(id: i32) -> Element {
    let client = use_context::<Client>();
    let recipe = use_resource({
        let client = client.clone();
        move || {
            let client = client.clone();
            async move { client.recipe(id).await }
        }
    });

    match &*recipe.read_unchecked() {
        None => rsx! { Loading {} },
        Some(Err(error)) => rsx! { Failed { message: error.to_string() } },
        Some(Ok(recipe)) => rsx! { Form { id, recipe: recipe.clone() } },
    }
}

/// Whether the wort is above, on, or below the planned gravity.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Outcome {
    OnTarget,
    Above,
    Below,
}

/// Everything the tool works out.
struct Result {
    actual_sg: f64,
    no_action_og: f64,
    outcome: Outcome,
    /// Add water when above, boil off when below -- the magnitude either way.
    change_volume_l: f64,
    final_volume_l: f64,
    /// How much sugar or DME to add instead, only when below target.
    sugar_kg: Option<f64>,
}

#[component]
fn Form(id: i32, recipe: Recipe) -> Element {
    let mut measured = use_signal(|| "1.050".to_owned());
    let mut temp = use_signal(|| "20".to_owned());
    let mut calibration = use_signal(|| "20".to_owned());
    let mut volume = use_signal(|| "".to_owned());

    let figures = bt_calc::recipe::calculate_recipe(&recipe, Default::default(), Default::default());
    let target_og = figures.og;

    let measured_sg = parse(&measured());
    let temp_c = parse(&temp());
    let calibration_c = parse(&calibration());
    let wort_l = parse(&volume());

    // The measured gravity, corrected for temperature when both temperatures are given; otherwise
    // taken as-is, as the C++ does.
    let start_sg = match (measured_sg, temp_c, calibration_c) {
        (Some(sg), Some(temp), Some(calibration)) if temp != 0.0 && calibration != 0.0 => {
            Some(bt_calc::algorithms::correct_sg_for_temperature(sg, temp, calibration))
        }
        (Some(sg), _, _) => Some(sg),
        _ => None,
    };

    let equipment = recipe.equipment.as_ref();
    let result = match (start_sg, wort_l, equipment) {
        (Some(sg), Some(wort), Some(kit)) => {
            let plato = bt_calc::algorithms::sg_20c20c_to_plato(sg);
            let water_density = bt_calc::algorithms::water_density_kg_l(20.0);
            let sugar_kg = sg * water_density * wort * plato / 100.0;
            let water_kg = sg * water_density * wort * (1.0 - plato / 100.0);

            let boil_time = bt_calc::recipe::boil_time_mins(&recipe);
            let evap_rate =
                kit.kettle_evaporation_per_hour_l.unwrap_or(bt_calc::recipe::DEFAULT_KETTLE_EVAPORATION_PER_HOUR_L);
            let final_water_kg = water_kg - boil_time / 60.0 * evap_rate * water_density;
            let final_plato = 100.0 * sugar_kg / (sugar_kg + final_water_kg);
            let no_action_og = bt_calc::algorithms::plato_to_sg_20c20c(final_plato);

            let rounded_target = bt_calc::algorithms::round(target_og, 3);
            let rounded_predicted = bt_calc::algorithms::round(no_action_og, 3);
            let outcome = if rounded_predicted == rounded_target {
                Outcome::OnTarget
            } else if rounded_predicted > rounded_target {
                Outcome::Above
            } else {
                Outcome::Below
            };

            let target_final_plato = bt_calc::algorithms::sg_20c20c_to_plato(target_og);
            let water_to_add_kg = 100.0 * sugar_kg / target_final_plato - sugar_kg - final_water_kg;
            let water_to_add_l = water_to_add_kg / water_density;
            let final_volume_l = bt_calc::recipe::wort_end_of_boil_l(kit, wort, boil_time) + water_to_add_l;

            let sugar = if outcome == Outcome::Below {
                let gravity_points = (target_og - no_action_og) * 1000.0;
                Some(gravity_points * wort * 0.1 / 46.0)
            } else {
                None
            };

            Some(Result {
                actual_sg: sg,
                no_action_og,
                outcome,
                change_volume_l: if outcome == Outcome::Above { water_to_add_l } else { -water_to_add_l },
                final_volume_l,
                sugar_kg: sugar,
            })
        }
        _ => None,
    };

    rsx! {
        Link { to: Route::Recipe { id }, class: "bt-link bt-back", {t!("back-to-recipe")} }
        h2 { {t!("recipe-correct-og")} }
        p { class: "bt-note",
            "If you overshot or undershot your efficiency, this works out what the wort will come
             to if left alone, and how much water to add or boil off -- or how much sugar or DME to
             add -- to hit the planned gravity.  It assumes no water is added after the boil."
        }

        div { class: "bt-fields",
            div { class: "bt-field",
                label { r#for: "ogc-target", {t!("og-correction-target-og")} }
                input { id: "ogc-target", value: "{number(Some(target_og), 3)}", disabled: true, readonly: true }
            }
            div { class: "bt-field",
                label { r#for: "ogc-measured", {t!("og-correction-measured-gravity-sg")} }
                input { id: "ogc-measured", r#type: "number", step: "any", value: "{measured()}",
                    oninput: move |event| measured.set(event.value()) }
            }
            div { class: "bt-field",
                label { r#for: "ogc-temp", {t!("og-correction-at-temperature-c")} }
                input { id: "ogc-temp", r#type: "number", step: "any", value: "{temp()}",
                    oninput: move |event| temp.set(event.value()) }
            }
            div { class: "bt-field",
                label { r#for: "ogc-calibration", {t!("og-correction-hydrometer-calibration-c")} }
                input { id: "ogc-calibration", r#type: "number", step: "any", value: "{calibration()}",
                    oninput: move |event| calibration.set(event.value()) }
            }
            div { class: "bt-field",
                label { r#for: "ogc-volume", {t!("og-correction-pre-boil-volume-l")} }
                input { id: "ogc-volume", r#type: "number", step: "any", value: "{volume()}",
                    oninput: move |event| volume.set(event.value()) }
            }
        }

        if equipment.is_none() {
            p { class: "bt-error", role: "alert",
                "This recipe has no equipment, so the boil-off and the remedies cannot be estimated.
                 Add equipment to the recipe and try again." }
        }

        dl { class: "bt-derived",
            { answer("tools-actual-sg", result.as_ref().map(|result| result.actual_sg), 3, "") }
            { answer("og-correction-no-action-og", result.as_ref().map(|result| result.no_action_og), 3, "") }
        }

        if let Some(result) = &result {
            match result.outcome {
                Outcome::OnTarget => rsx! { p { class: "bt-done", {t!("og-correction-on-target")} } },
                Outcome::Above => rsx! { p { class: "bt-error", {t!("og-correction-above-target")} } },
                Outcome::Below => rsx! { p { class: "bt-error", {t!("og-correction-below-target")} } },
            }
            dl { class: "bt-derived",
                { answer(if result.outcome == Outcome::Above { "og-correction-amount-to-add" } else { "og-correction-amount-to-boil-off" },
                    Some(result.change_volume_l.abs()), 2, " L") }
                { answer("og-correction-final-batch-size", Some(result.final_volume_l), 2, " L") }
            }
            if let Some(sugar) = result.sugar_kg {
                dl { class: "bt-derived",
                    { answer("og-correction-sugar-or-dme-to-add", Some(sugar), 2, " kg") }
                }
            }
        }
    }
}

fn parse(value: &str) -> Option<f64> {
    value.trim().parse().ok()
}

fn answer(label: &'static str, value: Option<f64>, precision: usize, suffix: &str) -> Element {
    let shown = match value {
        Some(value) if value.is_finite() => format!("{value:.precision$}{suffix}"),
        _ => super::format::NOTHING.to_owned(),
    };
    rsx! {
        div { class: "bt-figure",
            dt { {crate::i18n::message(label)} }
            dd { "{shown}" }
        }
    }
}
