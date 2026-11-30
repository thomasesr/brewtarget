// SPDX-License-Identifier: GPL-3.0-or-later
//
// bt-ui/src/views/water.rs is part of Brewtarget, and is copyright the following authors 2026:
//   • The Brewtarget contributors
//
// Brewtarget is free software: you can redistribute it and/or modify it under the terms of the GNU General Public
// License as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later
// version.  See <http://www.gnu.org/licenses/>.
//
// Ported from ui/recipeWaterWidget.ui and src/widgets/RecipeWaterWidget.cpp

//! The Water tab: which water the recipe starts from and which it is aiming at.
//!
//! The Qt widget also shows what the water in the kettle actually comes to -- the "Actual"
//! group of ion figures, and the water agent and acid malt tables that adjust them.  Those
//! need the water chemistry from `src/model/Water.cpp` and the auto-adjuster, which this port
//! has not reached (PLAN.md Phase 5).  Showing a figure worked out some other way would be
//! worse than showing none, so what is not ported is said rather than guessed.

use bt_model::recipe::Recipe;
use bt_model::tables::WaterRow;
use dioxus::prelude::*;

use crate::t;

use super::format::number;
use super::live;
use super::{additions, wheel};
use crate::Client;

#[component]
pub fn Water(recipe: Recipe) -> Element {
    let client = use_context::<Client>();
    let editing = use_context::<live::Editing>();
    let row = recipe.row.clone();
    let locked = recipe.is_locked();

    // The water profiles the recipe can point at, which the two combo boxes offer.
    let waters = use_resource({
        let client = client.clone();
        move || {
            let client = client.clone();
            async move {
                client
                    .waters()
                    .await
                    .map(|rows| rows.into_iter().filter_map(|row| Some((row.id, row.name?))).collect::<Vec<_>>())
                    .unwrap_or_default()
            }
        }
    });

    rsx! {
        div { class: "bt-live-fields",
            live::Choice {
                label: "water-base-profile",
                options: waters.read_unchecked().clone().unwrap_or_default(),
                chosen: row.water_base,
                nothing: "no base water",
                locked,
                on_change: {
                    let client = client.clone();
                    move |chosen: Option<i32>| {
                        editing
                            .amend_link(
                                &client,
                                chosen,
                                |recipe| {
                                    if recipe.row.water_base == chosen {
                                        return false;
                                    }
                                    recipe.row.water_base = chosen;
                                    true
                                },
                                async |client: Client, id: i32| client.water(id).await,
                                |recipe, water| recipe.water_base = water,
                            )
                    }
                },
            }
            live::Choice {
                label: "water-target-profile",
                options: waters.read_unchecked().clone().unwrap_or_default(),
                chosen: row.water_target,
                nothing: "no target water",
                locked,
                on_change: {
                    let client = client.clone();
                    move |chosen: Option<i32>| {
                        editing
                            .amend_link(
                                &client,
                                chosen,
                                |recipe| {
                                    if recipe.row.water_target == chosen {
                                        return false;
                                    }
                                    recipe.row.water_target = chosen;
                                    true
                                },
                                async |client: Client, id: i32| client.water(id).await,
                                |recipe, water| recipe.water_target = water,
                            )
                    }
                },
            }
            live::Number {
                label: "water-ro-in-mash",
                value: row.ro_water_mash_pct,
                precision: 1,
                suffix: "%",
                step: "1",
                locked,
                on_change: {
                    let client = client.clone();
                    move |typed: Option<f64>| {
                        editing
                            .amend(
                                &client,
                                |recipe| {
                                    if recipe.row.ro_water_mash_pct == typed {
                                        return false;
                                    }
                                    recipe.row.ro_water_mash_pct = typed;
                                    true
                                },
                            )
                    }
                },
            }
            live::Number {
                label: "water-ro-in-sparge",
                value: row.ro_water_sparge_pct,
                precision: 1,
                suffix: "%",
                step: "1",
                locked,
                on_change: {
                    let client = client.clone();
                    move |typed: Option<f64>| {
                        editing
                            .amend(
                                &client,
                                |recipe| {
                                    if recipe.row.ro_water_sparge_pct == typed {
                                        return false;
                                    }
                                    recipe.row.ro_water_sparge_pct = typed;
                                    true
                                },
                            )
                    }
                },
            }
            live::Number {
                label: "water-adjust-acid-for-mash-ph-of",
                value: row.target_mash_ph,
                precision: 2,
                suffix: "pH",
                step: "0.05",
                locked,
                on_change: {
                    let client = client.clone();
                    move |typed: Option<f64>| {
                        editing
                            .amend(
                                &client,
                                |recipe| {
                                    if recipe.row.target_mash_ph == typed {
                                        return false;
                                    }
                                    recipe.row.target_mash_ph = typed;
                                    true
                                },
                            )
                    }
                },
            }
            live::Yes {
                label: "water-keep-water-agents-in-sync",
                value: row.water_kept_in_sync,
                locked,
                on_change: move |on: bool| {
                    editing
                        .amend(
                            &client,
                            |recipe| {
                                if recipe.row.water_kept_in_sync == Some(on) {
                                    return false;
                                }
                                recipe.row.water_kept_in_sync = Some(on);
                                true
                            },
                        )
                },
            }
        }

        // The wheel: what you have, what you want and what you will get, on one set of spokes.
        wheel::Wheel { series: wheel_series(&recipe) }

        if let Some(base) = recipe.water_base.as_ref() {
            h3 { class: "bt-group", {t!("water-base-profile")} }
            Ions { water: base.clone() }
        }
        if let Some(target) = recipe.water_target.as_ref() {
            h3 { class: "bt-group", {t!("water-target-profile")} }
            Ions { water: target.clone() }
        }

        match bt_calc::water::predict(&recipe) {
            Some(prediction) => rsx! {
                h3 { class: "bt-group", {t!("water-actual")} }
                dl { class: "bt-facts bt-ions",
                    for ion in bt_calc::water::Ion::SHOWN {
                        Entry {
                            key: "{ion:?}",
                            label: ion_label(ion),
                            value: number(prediction.ions_ppm.get(&ion).copied(), 2),
                        }
                    }
                    Entry { label: "water-ph", value: number(prediction.mash_ph, 2) }
                }
                p { class: "bt-note",
                    "What the mash water comes to: the base profile, less whatever share of it is
                     reverse osmosis, plus the water agents added to the recipe.  The pH is Kai
                     Troester's model.  Acid additions are not counted yet."
                }
            },
            // No water in the mash means nothing to work out, which is a different thing from
            // a profile of zeroes.
            None => rsx! {
                p { class: "bt-note",
                    "There is no water in this recipe's mash steps, so what it comes to cannot be
                     worked out.  Set the mash up first."
                }
            },
        }

        Adjustments { recipe: recipe.clone() }
    }
}

/// The ions of one water profile, in the order the Qt widget lists them.
#[component]
fn Ions(water: WaterRow) -> Element {
    rsx! {
        dl { class: "bt-facts bt-ions",
            Entry { label: "water-ca", value: number(water.calcium, 2) }
            Entry { label: "water-mg", value: number(water.magnesium, 2) }
            Entry { label: "water-na", value: number(water.sodium, 2) }
            Entry { label: "water-cl", value: number(water.chloride, 2) }
            Entry { label: "water-so4", value: number(water.sulfate, 2) }
            Entry { label: "water-hco3", value: number(water.bicarbonate, 2) }
            Entry { label: "water-ph", value: number(water.ph, 2) }
        }
    }
}

#[component]
fn Entry(label: &'static str, value: String) -> Element {
    rsx! {
        div { class: "bt-fact",
            dt { {crate::i18n::message(label)} }
            dd { "{value}" }
        }
    }
}

/// What each ion is called on the Water tab, as `ui/recipeWaterWidget.ui` labels them.
fn ion_label(ion: bt_calc::water::Ion) -> &'static str {
    use bt_calc::water::Ion;
    match ion {
        Ion::Calcium => "Ca",
        Ion::Magnesium => "Mg",
        Ion::Sodium => "Na",
        Ion::Chloride => "Cl",
        Ion::Sulfate => "SO₄",
        Ion::Bicarbonate => "HCO₃",
        Ion::Carbonate => "CO₃",
    }
}

/// The three waters the wheel plots, in the order `RecipeWaterWidget` adds them.
///
/// A profile the recipe does not name is left off rather than drawn as a shape at the origin,
/// which would read as "this water has nothing in it" rather than "there is no such water".
fn wheel_series(recipe: &Recipe) -> Vec<wheel::Series> {
    let mut series = Vec::new();
    if let Some(base) = recipe.water_base.as_ref() {
        series.push(wheel::Series {
            name: base.name.clone().unwrap_or_else(|| t!("water-base").to_owned()),
            profile: bt_calc::water::profile_of(base),
            colour: "lightslategrey",
            dashed: false,
        });
    }
    if let Some(target) = recipe.water_target.as_ref() {
        series.push(wheel::Series {
            name: target.name.clone().unwrap_or_else(|| t!("format-target").to_owned()),
            profile: bt_calc::water::profile_of(target),
            colour: "dodgerblue",
            dashed: false,
        });
    }
    if let Some(prediction) = bt_calc::water::predict(recipe) {
        series.push(wheel::Series {
            name: t!("water-actual").to_owned(),
            profile: bt_calc::water::Profile { ions_ppm: prediction.ions_ppm, alkalinity_meq_per_l: None },
            colour: "green",
            dashed: true,
        });
    }
    series
}

/// The two tables that adjust the water, as `tabWidget_adjustments` has them.
///
/// Qt filters the recipe's own misc and fermentable tables rather than keeping separate lists:
/// a water agent is a miscellaneous addition whose misc is of that type, and an acid malt is a
/// fermentable that records a lactic acid percentage.  These are the same tables, filtered the
/// same way, so adding and removing work exactly as they do on the ingredient tabs.
#[component]
fn Adjustments(recipe: Recipe) -> Element {
    let mut tab = use_signal(|| 0usize);
    let open = tab();

    rsx! {
        h3 { class: "bt-group", {t!("water-adjustments")} }
        div { class: "bt-tabs bt-subtabs", role: "tablist",
            for (index, title) in [t!("water-water-agents"), t!("water-acid-malts")].into_iter().enumerate() {
                button {
                    key: "{title}",
                    r#type: "button",
                    role: "tab",
                    class: if index == open { "bt-tab bt-chosen" } else { "bt-tab" },
                    aria_selected: "{index == open}",
                    onclick: move |_| tab.set(index),
                    "{title}"
                }
            }
        }
        div { role: "tabpanel",
            if open == 0 {
                additions::Miscs { recipe: recipe.clone(), only: additions::Only::WaterAgents }
            } else {
                additions::Fermentables { recipe: recipe.clone(), only: additions::Only::AcidMalts }
            }
        }
    }
}
