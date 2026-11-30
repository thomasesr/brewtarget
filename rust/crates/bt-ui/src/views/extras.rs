// SPDX-License-Identifier: GPL-3.0-or-later
//
// bt-ui/src/views/extras.rs is part of Brewtarget, and is copyright the following authors 2026:
//   • The Brewtarget contributors
//
// Brewtarget is free software: you can redistribute it and/or modify it under the terms of the GNU General Public
// License as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later
// version.  See <http://www.gnu.org/licenses/>.
//
// Ported from ui/recipeExtrasWidget.ui and src/widgets/RecipeExtrasWidget.cpp

//! The Extras tab: who brewed it, how it is conditioned, how it turned out.
//!
//! Fields and labels from `RecipeExtrasWidget`, in its order, and editable where it has them
//! editable.  The calories are worked out from the gravities rather than recorded, so they stay
//! read-outs; everything else on this tab is something the brewer writes down.

use bt_calc::recipe::Calculated;
use bt_measure::Unit;
use bt_model::recipe::Recipe;
use dioxus::prelude::*;

use super::format::NOTHING;
use super::live;
use crate::Client;

/// Energy per serving, from energy per litre.
///
/// The Qt widget shows calories per 33 cl where volumes are metric and per US 12 fl oz where
/// they are not.  Both are unit conversions rather than formulae -- `kilocaloriesPer33cl` and
/// `kilocaloriesPer12us_floz` are in the unit table -- so this converts rather than computes.
fn calories(per_litre: f64, unit_name: &str) -> String {
    match Unit::by_name(unit_name) {
        // The unit table converts *to* the canonical unit, which for energy per volume is
        // kilocalories per litre; a serving is the other direction.
        Some(unit) => super::format::decimal(unit.from_canonical(per_litre), 0),
        None => NOTHING.to_owned(),
    }
}

#[component]
pub fn Extras(recipe: Recipe, figures: Calculated) -> Element {
    let client = use_context::<Client>();
    let editing = use_context::<live::Editing>();
    let row = recipe.row.clone();
    let locked = recipe.is_locked();

    // One for each field, since a closure that owns the client cannot be shared.
    let clients: Vec<Client> = (0..11).map(|_| client.clone()).collect();
    let mut client_for = {
        let mut remaining = clients.into_iter();
        move || remaining.next().expect("a client for each field")
    };

    rsx! {
        div { class: "bt-live-fields",
            live::Text {
                label: "recipe-brewer",
                value: row.brewer.clone(),
                locked,
                on_change: {
                    let client = client_for();
                    move |typed: String| {
                        editing.amend(&client, |recipe| text_changed(&mut recipe.row.brewer, &typed))
                    }
                },
            }
            live::Text {
                label: "extras-assistant-brewer",
                value: row.assistant_brewer.clone(),
                locked,
                on_change: {
                    let client = client_for();
                    move |typed: String| {
                        editing.amend(&client, |recipe| text_changed(&mut recipe.row.assistant_brewer, &typed))
                    }
                },
            }
            live::Date {
                label: "extras-date-created",
                value: row.date,
                locked,
                on_change: {
                    let client = client_for();
                    move |typed: Option<chrono::NaiveDate>| {
                        editing
                            .amend(
                                &client,
                                |recipe| {
                                    if recipe.row.date == typed {
                                        return false;
                                    }
                                    recipe.row.date = typed;
                                    true
                                },
                            )
                    }
                },
            }
            live::Number {
                label: "extras-taste-rating",
                value: row.taste_rating,
                precision: 0,
                suffix: "/ 10",
                step: "1",
                locked,
                on_change: {
                    let client = client_for();
                    move |typed: Option<f64>| {
                        editing.amend(&client, |recipe| number_changed(&mut recipe.row.taste_rating, typed))
                    }
                },
            }
            live::Words {
                label: "extras-expected-wort-clarity",
                options: clarities(),
                chosen: row.wort_clarity.clone(),
                nothing: "not recorded",
                locked,
                on_change: {
                    let client = client_for();
                    move |typed: Option<String>| {
                        editing
                            .amend(
                                &client,
                                |recipe| {
                                    if recipe.row.wort_clarity == typed {
                                        return false;
                                    }
                                    recipe.row.wort_clarity = typed.clone();
                                    true
                                },
                            )
                    }
                },
            }
            live::Number {
                label: "extras-bottle-keg-age-days",
                value: row.age,
                precision: 0,
                suffix: "days",
                step: "1",
                locked,
                on_change: {
                    let client = client_for();
                    move |typed: Option<f64>| {
                        editing.amend(&client, |recipe| number_changed(&mut recipe.row.age, typed))
                    }
                },
            }
            live::Number {
                label: "extras-bottle-keg-temp",
                value: row.age_temp,
                precision: 1,
                suffix: "°C",
                step: "0.5",
                locked,
                on_change: {
                    let client = client_for();
                    move |typed: Option<f64>| {
                        editing.amend(&client, |recipe| number_changed(&mut recipe.row.age_temp, typed))
                    }
                },
            }
            live::Number {
                label: "extras-carbonation-volumes",
                value: row.carb_volume,
                precision: 2,
                suffix: "vols",
                step: "0.1",
                locked,
                on_change: {
                    let client = client_for();
                    move |typed: Option<f64>| {
                        editing.amend(&client, |recipe| number_changed(&mut recipe.row.carb_volume, typed))
                    }
                },
            }
            live::Number {
                label: "extras-final-beer-ph",
                value: row.beer_acidity_ph,
                precision: 1,
                suffix: "pH",
                step: "0.1",
                locked,
                on_change: {
                    let client = client_for();
                    move |typed: Option<f64>| {
                        editing.amend(&client, |recipe| number_changed(&mut recipe.row.beer_acidity_ph, typed))
                    }
                },
            }
            live::Number {
                label: "extras-total-apparent-attenuation",
                value: row.apparent_attenuation_pct,
                precision: 1,
                suffix: "%",
                step: "0.1",
                locked,
                on_change: {
                    let client = client_for();
                    move |typed: Option<f64>| {
                        editing
                            .amend(&client, |recipe| number_changed(&mut recipe.row.apparent_attenuation_pct, typed))
                    }
                },
            }
            // Worked out from the gravities rather than recorded, so there is nothing to type.
            live::Shown {
                label: "extras-calories-33cl",
                value: calories(figures.calories_per_liter, "kilocaloriesPer33cl"),
            }
            live::Shown {
                label: "extras-calories-12oz",
                value: calories(figures.calories_per_liter, "kilocaloriesPer12us_floz"),
            }
        }

        live::Prose {
            label: "extras-notes",
            value: row.notes.clone(),
            locked,
            on_change: {
                let client = client_for();
                move |typed: String| editing.amend(&client, |recipe| text_changed(&mut recipe.row.notes, &typed))
            },
        }
        live::Prose {
            label: "extras-taste-notes",
            value: row.taste_notes.clone(),
            locked,
            on_change: move |typed: String| {
                editing.amend(&client, |recipe| text_changed(&mut recipe.row.taste_notes, &typed))
            },
        }
    }
}

/// The wort clarities the schema allows, as stored and as read.
fn clarities() -> Vec<(&'static str, &'static str)> {
    use bt_model::enums::QualitativeWortClarity::*;
    [VeryClear, Clear, SomewhatClear, Average, SomewhatCloudy, Cloudy, VeryCloudy, ExtremelyCloudy]
        .into_iter()
        .map(|clarity| (clarity.as_str(), clarity.display_name()))
        .collect()
}

/// Put typed text into a column, saying whether it actually changed.  Blank means "not
/// recorded" rather than an empty string, which is what the C++ stores for a field left alone.
fn text_changed(column: &mut Option<String>, typed: &str) -> bool {
    let typed = typed.trim();
    let next = if typed.is_empty() { None } else { Some(typed.to_owned()) };
    if *column == next {
        return false;
    }
    *column = next;
    true
}

/// As [`text_changed`], for a number.
fn number_changed(column: &mut Option<f64>, typed: Option<f64>) -> bool {
    if *column == typed {
        return false;
    }
    *column = typed;
    true
}
