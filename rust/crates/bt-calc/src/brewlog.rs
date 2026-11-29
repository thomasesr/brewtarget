// SPDX-License-Identifier: GPL-3.0-or-later
//
// bt-calc/src/brewlog.rs is part of Brewtarget, and is copyright the following authors 2026:
//   • The Brewtarget contributors
//
// Brewtarget is free software: you can redistribute it and/or modify it under the terms of the GNU General Public
// License as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later
// version.  See <http://www.gnu.org/licenses/>.
//
// Ported from src/model/BrewLog.cpp @ d9c4c33f

//! What a brew day actually came out at, as against what the recipe said it would.
//!
//! Ported from `src/model/BrewLog.cpp`.  A brew log holds two sets of numbers: the *expected*
//! ones, copied off the recipe when the log is created, and the *measured* ones the brewer
//! fills in from the hydrometer and the measuring jug.  Six further figures are derived from
//! the measured ones -- forecast OG, the two efficiencies, projected and actual ABV, and
//! measured attenuation -- and the C++ stores them back on the row rather than recomputing
//! them on display, so this does too.
//!
//! Throughout, a measured gravity of `0.0` means "not measured yet", which is why the guards
//! here test against zero and one rather than using `Option`.  That convention is the
//! database's, not a choice made here: the columns are nullable but the C++ writes zero.

use bt_measure::Unit;
use bt_model::recipe::Recipe;
use bt_model::tables::BrewLogRow;

use crate::algorithms;
use crate::recipe::Sugars;

/// Gravity points, the unit the efficiency sums are done in.
///
/// `Measurement::Units::gravityPoints` -- 1.040 SG is 40 points.
fn gravity_points() -> Unit {
    Unit::by_name("gravityPoints").expect("gravityPoints is a known unit")
}

/// How much of the sugar that could have reached the kettle did.
///
/// Ported from `calculateEffIntoBK_pct`.  Both gravities are turned into points and multiplied
/// by their volumes, which gives a quantity of sugar in each; the ratio of the two is the
/// efficiency.  Zero when the recipe expects nothing, which happens while a log is loading.
pub fn efficiency_into_boil_kettle_pct(
    measured_pre_boil_sg: f64,
    measured_pre_boil_vol_l: f64,
    expected_pre_boil_sg: f64,
    expected_pre_boil_vol_l: f64,
) -> f64 {
    let points = gravity_points();
    let max_points = points.from_canonical(expected_pre_boil_sg) * expected_pre_boil_vol_l;
    let actual_points = points.from_canonical(measured_pre_boil_sg) * measured_pre_boil_vol_l;
    // This can happen under normal circumstances (eg, load).
    if max_points <= 0.0 {
        return 0.0;
    }
    actual_points / max_points * 100.0
}

/// What the OG will be, going by the pre-boil reading.
///
/// Ported from `calculateOg`.  The sugar measured before the boil is all the sugar there is
/// going to be, so concentrating it into the volume expected at the end of the boil gives the
/// gravity to expect.  Zero when the boil is expected to leave nothing behind.
pub fn forecast_original_gravity_sg(
    measured_pre_boil_sg: f64,
    measured_pre_boil_vol_l: f64,
    expected_pre_boil_vol_l: f64,
    expected_boil_off_l: f64,
) -> f64 {
    let points = gravity_points();
    let measured_pre_boil_points = points.from_canonical(measured_pre_boil_sg);
    let expected_volume_l = expected_pre_boil_vol_l - expected_boil_off_l;
    if expected_volume_l <= 0.0 {
        return 0.0;
    }
    let calculated_points = measured_pre_boil_points * measured_pre_boil_vol_l / expected_volume_l;
    points.to_canonical(calculated_points).quantity
}

/// How much of the sugar in the grain reached the fermenter.
///
/// Ported from `calculateBrewHouseEff_pct`.  °Plato is the percentage by mass of sugar in the
/// wort, and the mass of the wort is its volume times its specific gravity (water being 1 kg/L),
/// so the two together give the sugar actually got; the recipe says how much there could have
/// been if the mash had converted everything.
pub fn brewhouse_efficiency_pct(measured_og: f64, volume_into_fv_l: f64, sugars: &Sugars) -> f64 {
    if volume_into_fv_l <= 0.0 || measured_og <= 1.0 {
        return 0.0;
    }
    // The maximum possible is if all the starches are converted to sugar by the mash.
    let all_possible_sugar_kg = sugars.existing_sugars_all_kg + sugars.sugars_from_starch_all_kg;
    if all_possible_sugar_kg <= 0.0 {
        return 0.0;
    }
    let measured_plato = algorithms::sg_20c20c_to_plato(measured_og);
    let wort_mass_kg = volume_into_fv_l * measured_og;
    let actual_sugar_kg = measured_plato / 100.0 * wort_mass_kg;
    100.0 * actual_sugar_kg / all_possible_sugar_kg
}

/// The ABV to expect, now that the OG has actually been measured.
///
/// Ported from `calculateABV_pct`, which revises the recipe's estimate rather than replacing it:
/// the finishing gravity is worked out from the measured OG and the yeast's attenuation.
/// `None` means the measurement cannot improve on what the recipe already said -- either the OG
/// has not been measured, or the attenuation is negative and the sums would run backwards -- and
/// the caller should keep the expected figure.
pub fn projected_abv_pct(measured_og: f64, attenuation_pct: f64) -> Option<f64> {
    //
    // Without a measured OG we can't improve on the expected ABV we already have (from the
    // recipe).  Calling abv_from_og_and_fg with an OG of 0 would assert that OG >= FG.
    //
    if measured_og <= 1.0 {
        return None;
    }
    // This looks weird, but the math works. (Yes, I am showing my work)
    // 1 + [(og-1) * 1000 * (1.0 - %/100)] / 1000  =
    // 1 + [(og - 1) * (1.0 - %/100)]
    let est_fg = 1.0 + ((measured_og - 1.0) * (1.0 - attenuation_pct / 100.0));
    if est_fg > measured_og {
        // Can only happen with a negative attenuation.
        return None;
    }
    Some(algorithms::abv_from_og_and_fg(measured_og, est_fg))
}

/// The alcohol the beer actually came out at.
///
/// Ported from `calculateActualABV_pct`.  Both gravities have to have been measured; until then
/// the C++ uses 0.0 to mean "not known", because NaN cannot be written to a BeerJSON or `.beer`
/// file, and an unmeasured FG of 0 would give an absurd answer.
pub fn computed_abv_pct(og: f64, fg: f64) -> f64 {
    if og > 1.0 && fg > 0.0 && og >= fg { algorithms::abv_from_og_and_fg(og, fg) } else { 0.0 }
}

/// How far the yeast actually got.
///
/// Ported from `calculateAttenuation_pct`.  As with ABV, both gravities must have been measured,
/// and the OG must be above 1.0 or the division is by zero.  0.0 means "not known".
pub fn computed_attenuation_pct(og: f64, fg: f64) -> f64 {
    if og > 1.0 && fg > 0.0 { ((og - fg) / (og - 1.0)) * 100.0 } else { 0.0 }
}

/// A new brew log for a recipe, with the measured values started off at the expected ones.
///
/// Ported from `populateNote`.  The order the C++ sets these in is deliberate -- the comment
/// there asks that it not be changed without serious testing -- so it is kept here, even though
/// nothing in this version depends on it: setting a value no longer recalculates anything.
///
/// `calculated` is passed in rather than worked out here because the figures a recipe comes to
/// are already on the screen by the time anyone adds a brew log, and recomputing them with
/// different settings would put a different OG in the log than the one the brewer was reading.
pub fn defaults(recipe: &Recipe, calculated: &crate::recipe::Calculated) -> BrewLogRow {
    let mut log = BrewLogRow { recipe_id: Some(recipe.id()), ..BrewLogRow::default() };

    //
    // Everything needs volumes of one type or another, so do them first.
    //
    // The expected volumes are the ones the recipe is designed around, which are also the ones
    // its gravities are worked out for: the pre-boil gravity against the target pre-boil volume
    // (falling back to the batch size where there is none), and the OG against the batch size.
    // The measured ones start there too, for the brewer to overwrite with what they actually
    // get.
    //
    // These used to come from the volumes the recipe calculates out of the water in the mash,
    // so a mash short of water showed the full pre-boil volume but less wort reaching the
    // fermenter than the batch size, which reads as a mistake.  Too little mash water is a
    // problem with the recipe, and is reported when the brew is started instead.
    //
    let batch_size_l = recipe.row.batch_size.unwrap_or(0.0);
    let pre_boil_l = recipe.boil.as_ref().and_then(|(boil, _)| boil.pre_boil_size_l).unwrap_or(batch_size_l);
    let boil_time_mins = crate::recipe_ibu::boil_time_or_default(recipe);
    let post_boil_l = match recipe.equipment.as_ref() {
        Some(equipment) => crate::recipe::wort_end_of_boil_l(equipment, pre_boil_l, boil_time_mins).max(0.0),
        None => pre_boil_l,
    };
    log.expected_pre_boil_volume_l = Some(pre_boil_l);
    log.measured_pre_boil_volume_l = Some(pre_boil_l);
    log.measured_post_boil_volume_l = Some(post_boil_l);
    log.expected_volume_into_fv_l = Some(batch_size_l);
    log.measured_volume_into_fv_l = Some(batch_size_l);
    // The final volume is what goes into the keg or the bottles, so it starts from the volume
    // the recipe is designed to package: the batch less what the fermenter, the dry hops and
    // any aging or packaging vessel keep.
    log.measured_final_volume = Some(calculated.packaged_volume_l);
    // As with other measured values, we start from what the recipe expects.
    log.measured_wort_clarity = recipe.row.wort_clarity.clone();

    if let Some(equipment) = recipe.equipment.as_ref() {
        let boil_time_mins = crate::recipe_ibu::boil_time_or_default(recipe);
        log.expected_boil_off_l = Some(
            equipment.kettle_evaporation_per_hour_l.unwrap_or(crate::recipe::DEFAULT_KETTLE_EVAPORATION_PER_HOUR_L)
                * (boil_time_mins / 60.0),
        );
    }

    // Out of the gate, we expect projected to be the measured.
    let boil_grav = crate::recipe::boil_grav(recipe);
    log.measured_pre_boil_gravity_sg = Some(boil_grav);
    log.expected_pre_boil_gravity_sg = Some(boil_grav);

    //
    // The strike temperature comes from the first mash step and the mash-final temperature from
    // the last step before the mash out, which the C++ takes to be the last but one whenever
    // there are more than two steps.
    //
    let steps = recipe.mash_steps();
    if let Some(first) = steps.first() {
        let strike_temp = first.infuse_temp_c.or(first.step_temp_c);
        log.measured_strike_temp_c = strike_temp;
        log.expected_strike_temp_c = strike_temp;

        let end_temp = first.end_temp_c.or(first.step_temp_c);
        log.measured_mash_final_temp_c = end_temp;
        log.expected_mash_final_temp_c = end_temp;
    }
    if steps.len() > 2 {
        let step = &steps[steps.len() - 2];
        let end_temp = step.end_temp_c.or(step.step_temp_c);
        log.measured_mash_final_temp_c = end_temp;
        log.expected_mash_final_temp_c = end_temp;
    }

    log.measured_original_gravity_sg = Some(calculated.og);
    log.expected_original_gravity_sg = Some(calculated.og);
    log.forecast_original_gravity_sg = Some(calculated.og);

    // `Fermentation::primary` is the step numbered 1, which is not necessarily the first row.
    if let Some(primary) = recipe.fermentation_steps().iter().find(|step| step.step_number == Some(1))
        && primary.start_temp_c.is_some()
    {
        log.measured_pitch_temp_c = primary.start_temp_c;
    }

    log.measured_final_gravity_sg = Some(calculated.fg);
    log.expected_final_gravity_sg = Some(calculated.fg);

    log.expected_efficiency_pct = recipe.row.efficiency;
    log.computed_efficiency_pct = recipe.row.efficiency;
    log.expected_alcohol_by_volume_pct = Some(calculated.abv_pct);

    //
    // The yeast's attenuation.  The C++ compares each addition's own attenuation against the
    // running maximum but then takes the *yeast's* typical figure, which is odd but is what it
    // does; a recipe with no yeast in it gets an average one.
    //
    let mut atten_pct = -1.0;
    for addition in &recipe.yeasts {
        if addition.addition.attenuation_pct.unwrap_or(0.0) > atten_pct
            && let Some(yeast) = addition.ingredient.as_ref()
        {
            atten_pct = crate::recipe::attenuation_typical_pct(yeast);
        }
    }
    if atten_pct < 0.0 {
        atten_pct = crate::recipe::DEFAULT_ATTENUATION_PCT;
    }
    log.expected_attenuation_pct = Some(atten_pct);

    log
}

/// Work the derived figures out again and store them back on the row.
///
/// The C++ does this piecemeal: each of the five setters that matter -- the pre-boil gravity and
/// volume, the OG, the volume into the fermenter and the FG -- calls whichever calculations
/// depend on it, and the answers are written to the object and then to the database.  Doing all
/// six at once is the same thing with the bookkeeping removed, and it is what an interface that
/// recalculates as the brewer types wants anyway.
///
/// `sugars` comes from `recipe::sugar_totals` for the recipe the log belongs to.
pub fn recompute(log: &mut BrewLogRow, sugars: &Sugars) {
    let measured_pre_boil_sg = log.measured_pre_boil_gravity_sg.unwrap_or(0.0);
    let measured_pre_boil_vol_l = log.measured_pre_boil_volume_l.unwrap_or(0.0);
    let measured_og = log.measured_original_gravity_sg.unwrap_or(0.0);
    let measured_fg = log.measured_final_gravity_sg.unwrap_or(0.0);

    log.computed_pre_boil_efficiency_pct = Some(efficiency_into_boil_kettle_pct(
        measured_pre_boil_sg,
        measured_pre_boil_vol_l,
        log.expected_pre_boil_gravity_sg.unwrap_or(0.0),
        log.expected_pre_boil_volume_l.unwrap_or(0.0),
    ));

    log.forecast_original_gravity_sg = Some(forecast_original_gravity_sg(
        measured_pre_boil_sg,
        measured_pre_boil_vol_l,
        log.expected_pre_boil_volume_l.unwrap_or(0.0),
        log.expected_boil_off_l.unwrap_or(0.0),
    ));

    // The measured volume into the fermenter is used where there is one, and the expected one
    // otherwise -- which is why the C++ recalculates this when either is set.
    let measured_into_fv_l = log.measured_volume_into_fv_l.unwrap_or(0.0);
    let volume_into_fv_l =
        if measured_into_fv_l > 0.0 { measured_into_fv_l } else { log.expected_volume_into_fv_l.unwrap_or(0.0) };
    log.computed_efficiency_pct = Some(brewhouse_efficiency_pct(measured_og, volume_into_fv_l, sugars));

    // `calculateABV_pct` revises the *expected* ABV rather than writing a computed one, and
    // leaves it alone when the measurement cannot improve on it.
    if let Some(projected) = projected_abv_pct(measured_og, log.expected_attenuation_pct.unwrap_or(0.0)) {
        log.expected_alcohol_by_volume_pct = Some(projected);
    }

    log.computed_alcohol_by_volume_pct = Some(computed_abv_pct(measured_og, measured_fg));
    log.computed_attenuation_pct = Some(computed_attenuation_pct(measured_og, measured_fg));
}
