// SPDX-License-Identifier: GPL-3.0-or-later
//
// bt-calc/tests/brewlog.rs is part of Brewtarget, and is copyright the following authors 2026:
//   • The Brewtarget contributors
//
// Brewtarget is free software: you can redistribute it and/or modify it under the terms of the GNU General Public
// License as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later
// version.  See <http://www.gnu.org/licenses/>.

//! The brew log's derived figures.
//!
//! There is no C++ `BrewLogTests` to mirror -- `DatabaseTests` and `SerializationTests` only
//! cover the schema and the round trip -- so the expected values here are worked out from the
//! formulae in `model/BrewLog.cpp` rather than read off this implementation.  Gravity points
//! make that easy: 1.040 is 40 points, and points times litres is a quantity of sugar.

use bt_calc::algorithms::sg_20c20c_to_plato;
use bt_calc::brewlog::{
    brewhouse_efficiency_pct, computed_abv_pct, computed_attenuation_pct, efficiency_into_boil_kettle_pct,
    forecast_original_gravity_sg, projected_abv_pct,
};
use bt_calc::recipe::Sugars;

fn close(actual: f64, expected: f64, tolerance: f64) -> bool {
    (actual - expected).abs() < tolerance
}

#[test]
fn efficiency_into_the_kettle_is_the_ratio_of_the_sugar_that_got_there() {
    // 25 L at 40 points is 1000 points of sugar; the recipe expected 24 L at 45, so 1080.
    // 1000 / 1080 is 92.592…%.
    let efficiency = efficiency_into_boil_kettle_pct(1.040, 25.0, 1.045, 24.0);
    assert!(close(efficiency, 92.592_592_592_592_6, 1e-9), "{efficiency}");

    // Hitting the recipe exactly is 100%.
    assert!(close(efficiency_into_boil_kettle_pct(1.045, 24.0, 1.045, 24.0), 100.0, 1e-9));
}

#[test]
fn efficiency_into_the_kettle_is_zero_when_the_recipe_expects_nothing() {
    // Water is zero points, so there is nothing to be a percentage of.  This happens while a
    // log is loading, which is why the C++ returns 0 rather than dividing.
    assert_eq!(efficiency_into_boil_kettle_pct(1.040, 25.0, 1.000, 24.0), 0.0);
    assert_eq!(efficiency_into_boil_kettle_pct(1.040, 25.0, 1.045, 0.0), 0.0);
}

#[test]
fn the_forecast_og_concentrates_the_sugar_measured_before_the_boil() {
    // 25 L at 40 points boiling down to 24 - 4 = 20 L: 40 × 25 / 20 = 50 points, so 1.050.
    let forecast = forecast_original_gravity_sg(1.040, 25.0, 24.0, 4.0);
    assert!(close(forecast, 1.050, 1e-12), "{forecast}");

    // Boiling nothing off leaves the gravity where the measurement found it, scaled only by
    // the difference between the volume measured and the volume expected.
    assert!(close(forecast_original_gravity_sg(1.040, 24.0, 24.0, 0.0), 1.040, 1e-12));
}

#[test]
fn the_forecast_og_is_zero_when_the_boil_would_leave_nothing() {
    assert_eq!(forecast_original_gravity_sg(1.040, 25.0, 24.0, 24.0), 0.0);
    assert_eq!(forecast_original_gravity_sg(1.040, 25.0, 24.0, 30.0), 0.0);
}

#[test]
fn brewhouse_efficiency_compares_the_sugar_in_the_fermenter_with_the_sugar_in_the_grain() {
    // °Plato is the percentage by mass of sugar in the wort, and 20 L of wort at 1.050 weighs
    // 20 × 1.050 kg, so this is the sugar that actually reached the fermenter.
    let sugar_in_the_fermenter_kg = sg_20c20c_to_plato(1.050) / 100.0 * 20.0 * 1.050;

    // If the grain could not have given any more than that, the brewhouse lost nothing.
    let perfect = Sugars { sugars_from_starch_all_kg: sugar_in_the_fermenter_kg, ..Sugars::default() };
    assert!(close(brewhouse_efficiency_pct(1.050, 20.0, &perfect), 100.0, 1e-9));

    // Twice as much sugar in the grain, half of it in the fermenter.  The split between sugar
    // that was already sugar and sugar converted from starch does not matter: both count.
    let half = Sugars {
        existing_sugars_all_kg: sugar_in_the_fermenter_kg / 2.0,
        sugars_from_starch_all_kg: sugar_in_the_fermenter_kg * 1.5,
        ..Sugars::default()
    };
    assert!(close(brewhouse_efficiency_pct(1.050, 20.0, &half), 50.0, 1e-9));
}

#[test]
fn brewhouse_efficiency_is_zero_until_everything_it_needs_is_known() {
    let sugars = Sugars { sugars_from_starch_all_kg: 4.0, ..Sugars::default() };
    // An unmeasured OG is stored as 0.0, and 1.000 is water.
    assert_eq!(brewhouse_efficiency_pct(0.0, 20.0, &sugars), 0.0);
    assert_eq!(brewhouse_efficiency_pct(1.000, 20.0, &sugars), 0.0);
    assert_eq!(brewhouse_efficiency_pct(1.050, 0.0, &sugars), 0.0);
    // A recipe with nothing in it cannot be a denominator.
    assert_eq!(brewhouse_efficiency_pct(1.050, 20.0, &Sugars::default()), 0.0);
}

#[test]
fn the_projected_abv_finishes_the_measured_og_at_the_expected_attenuation() {
    // 1.050 attenuating 75% finishes at 1 + 0.050 × 0.25 = 1.0125.
    let projected = projected_abv_pct(1.050, 75.0).expect("the OG has been measured");
    let by_hand = bt_calc::algorithms::abv_from_og_and_fg(1.050, 1.0125);
    assert!(close(projected, by_hand, 1e-12), "{projected} vs {by_hand}");
}

#[test]
fn the_projected_abv_declines_to_improve_on_the_recipe_when_it_cannot() {
    // Nothing measured yet, so the recipe's own figure stands.
    assert_eq!(projected_abv_pct(0.0, 75.0), None);
    assert_eq!(projected_abv_pct(1.000, 75.0), None);
    // A negative attenuation would finish above where it started.
    assert_eq!(projected_abv_pct(1.050, -10.0), None);
}

#[test]
fn the_measured_abv_and_attenuation_need_both_gravities() {
    // 1.050 down to 1.010 is 40 of the 50 points gone: 80% attenuation.
    assert!(close(computed_attenuation_pct(1.050, 1.010), 80.0, 1e-12));
    let abv = computed_abv_pct(1.050, 1.010);
    assert!(close(abv, bt_calc::algorithms::abv_from_og_and_fg(1.050, 1.010), 1e-12), "{abv}");

    // 0.0 means "not measured", and both figures say "not known" rather than guessing.
    assert_eq!(computed_abv_pct(1.050, 0.0), 0.0);
    assert_eq!(computed_abv_pct(0.0, 1.010), 0.0);
    assert_eq!(computed_attenuation_pct(1.050, 0.0), 0.0);
    assert_eq!(computed_attenuation_pct(1.000, 1.010), 0.0);
    // A beer that finished above where it started is a misreading, not negative alcohol.
    assert_eq!(computed_abv_pct(1.010, 1.050), 0.0);
}

mod from_a_recipe {
    use super::close;
    use bt_calc::ColorFormula;
    use bt_calc::brewlog::{defaults, recompute};
    use bt_calc::recipe::{Calculated, calculate, sugar_totals};
    use bt_model::enums::{FermentableType, RecipeAdditionStage};
    use bt_model::recipe::{Addition, Recipe};
    use bt_model::tables::*;

    /// A recipe with enough on it to fill in every default: a boil, equipment to evaporate, a
    /// three-step mash so the mash-out rule has something to skip, a fermentation and a yeast.
    fn a_brewed_recipe() -> Recipe {
        let mut fermentable = FermentableRow {
            name: Some("Maris Otter".to_owned()),
            fine_grind_yield_pct: Some(80.0),
            moisture: Some(4.0),
            color_lovibond: Some(3.0),
            ..Default::default()
        };
        fermentable.set_ftype(Some(FermentableType::Grain));

        let mut fermentable_addition = FermentableInRecipeRow { quantity: Some(5.0), ..Default::default() };
        fermentable_addition.set_unit(bt_measure::Unit::by_name("kilograms"));
        fermentable_addition.set_stage(Some(RecipeAdditionStage::Mash));

        let mash_step =
            |step_temp_c: f64, infuse_temp_c: Option<f64>, end_temp_c: Option<f64>, number: i32| MashStepRow {
                step_temp_c: Some(step_temp_c),
                infuse_temp_c,
                end_temp_c,
                step_number: Some(number),
                ..Default::default()
            };

        Recipe {
            row: RecipeRow {
                batch_size: Some(20.0),
                efficiency: Some(72.0),
                wort_clarity: Some("clear".to_owned()),
                ..Default::default()
            },
            fermentables: vec![Addition { addition: fermentable_addition, ingredient: Some(fermentable) }],
            yeasts: vec![Addition {
                addition: YeastInRecipeRow { attenuation_pct: Some(70.0), ..Default::default() },
                ingredient: Some(YeastRow {
                    attenuation_min_pct: Some(70.0),
                    attenuation_max_pct: Some(80.0),
                    ..Default::default()
                }),
            }],
            equipment: Some(EquipmentRow { kettle_evaporation_per_hour_l: Some(3.0), ..Default::default() }),
            boil: Some((
                BoilRow { pre_boil_size_l: Some(25.0), ..Default::default() },
                vec![BoilStepRow { step_time_mins: Some(90.0), ..Default::default() }],
            )),
            mash: Some((
                MashRow::default(),
                vec![
                    mash_step(66.0, Some(72.0), Some(65.0), 1),
                    mash_step(67.0, None, Some(66.5), 2),
                    mash_step(75.0, None, Some(75.0), 3),
                ],
            )),
            fermentation: Some((
                FermentationRow::default(),
                vec![FermentationStepRow { start_temp_c: Some(19.0), step_number: Some(1), ..Default::default() }],
            )),
            ..Default::default()
        }
    }

    fn figures(recipe: &Recipe) -> Calculated {
        calculate(recipe, ColorFormula::Morey, None)
    }

    #[test]
    fn a_new_log_starts_with_the_measurements_equal_to_the_expectations() {
        let recipe = a_brewed_recipe();
        let calculated = figures(&recipe);
        let log = defaults(&recipe, &calculated);

        // Every pair the C++ sets twice is set to the same value, which is the whole point:
        // the brewer corrects the readings that came out different.
        assert_eq!(log.measured_pre_boil_volume_l, log.expected_pre_boil_volume_l);
        assert_eq!(log.measured_pre_boil_gravity_sg, log.expected_pre_boil_gravity_sg);
        assert_eq!(log.measured_original_gravity_sg, log.expected_original_gravity_sg);
        assert_eq!(log.measured_final_gravity_sg, log.expected_final_gravity_sg);
        assert_eq!(log.measured_strike_temp_c, log.expected_strike_temp_c);
        assert_eq!(log.measured_mash_final_temp_c, log.expected_mash_final_temp_c);

        // The volumes come off the recipe, not out of thin air.  They are the ones the recipe is
        // designed around -- its target pre-boil volume and its batch size -- rather than the
        // ones worked out from the water in the mash: a mash short of water is a problem with
        // the recipe, not a reason to tell the brewer they will get less wort than they asked
        // for.  The final volume is what reaches the keg, so it is the packaged volume.
        assert_eq!(log.expected_pre_boil_volume_l, Some(25.0));
        assert_eq!(log.expected_volume_into_fv_l, recipe.row.batch_size);
        assert_eq!(log.measured_volume_into_fv_l, recipe.row.batch_size);
        assert_eq!(log.measured_final_volume, Some(calculated.packaged_volume_l));
        assert_eq!(log.measured_wort_clarity.as_deref(), Some("clear"));
        assert_eq!(log.expected_efficiency_pct, Some(72.0));
        assert_eq!(log.computed_efficiency_pct, Some(72.0));
    }

    #[test]
    fn the_boil_off_is_the_evaporation_rate_over_the_boil() {
        // 3 L an hour for a 90 minute boil is 4.5 L.
        let recipe = a_brewed_recipe();
        let log = defaults(&recipe, &figures(&recipe));
        assert!(close(log.expected_boil_off_l.unwrap(), 4.5, 1e-12));
    }

    #[test]
    fn the_temperatures_come_from_the_mash_and_the_pitch_from_the_fermentation() {
        let recipe = a_brewed_recipe();
        let log = defaults(&recipe, &figures(&recipe));

        // Strike is the first step's infusion temperature.
        assert_eq!(log.expected_strike_temp_c, Some(72.0));
        // With more than two steps the mash-final temperature is the last but one, so that a
        // mash out at 75 °C is not mistaken for the temperature the mash finished at.
        assert_eq!(log.expected_mash_final_temp_c, Some(66.5));
        assert_eq!(log.measured_pitch_temp_c, Some(19.0));
    }

    #[test]
    fn the_mash_final_temperature_falls_back_to_the_first_step() {
        // Two steps, so the mash-out rule does not apply and the first step's end temperature
        // stands.  The second step has no infusion or end temperature of its own.
        let mut recipe = a_brewed_recipe();
        if let Some((_, steps)) = recipe.mash.as_mut() {
            steps.truncate(2);
        }
        let log = defaults(&recipe, &figures(&recipe));
        assert_eq!(log.expected_mash_final_temp_c, Some(65.0));
        assert_eq!(log.expected_strike_temp_c, Some(72.0));
    }

    #[test]
    fn the_attenuation_is_the_yeasts_typical_figure() {
        // The 70-80% range averages to 75%, which is also the default -- so check a yeast whose
        // range says something else.
        let mut recipe = a_brewed_recipe();
        recipe.yeasts[0].ingredient =
            Some(YeastRow { attenuation_min_pct: Some(80.0), attenuation_max_pct: Some(90.0), ..Default::default() });
        let log = defaults(&recipe, &figures(&recipe));
        assert_eq!(log.expected_attenuation_pct, Some(85.0));

        // No yeast at all, so an average one is assumed.
        recipe.yeasts.clear();
        let log = defaults(&recipe, &figures(&recipe));
        assert_eq!(log.expected_attenuation_pct, Some(75.0));
    }

    #[test]
    fn the_derived_figures_follow_the_measurements() {
        let recipe = a_brewed_recipe();
        let calculated = figures(&recipe);
        let sugars = sugar_totals(&recipe);
        let mut log = defaults(&recipe, &calculated);

        // A brew day that came in under: 23 L at 1.040 where 25 L at the recipe's gravity was
        // expected, finishing at 1.012 from a measured 1.048.
        log.expected_pre_boil_gravity_sg = Some(1.045);
        log.expected_pre_boil_volume_l = Some(25.0);
        log.expected_boil_off_l = Some(4.5);
        log.measured_pre_boil_gravity_sg = Some(1.040);
        log.measured_pre_boil_volume_l = Some(23.0);
        log.measured_original_gravity_sg = Some(1.048);
        log.measured_final_gravity_sg = Some(1.012);
        log.measured_volume_into_fv_l = Some(19.0);
        recompute(&mut log, &sugars);

        // 40 × 23 = 920 points against 45 × 25 = 1125.
        assert!(close(log.computed_pre_boil_efficiency_pct.unwrap(), 920.0 / 1125.0 * 100.0, 1e-9));
        // 40 × 23 / (25 - 4.5) = 44.878… points.
        assert!(close(log.forecast_original_gravity_sg.unwrap(), 1.0 + (40.0 * 23.0 / 20.5) / 1000.0, 1e-12));
        // 36 of the 48 points fermented out.
        assert!(close(log.computed_attenuation_pct.unwrap(), 75.0, 1e-9));
        assert!(close(
            log.computed_alcohol_by_volume_pct.unwrap(),
            bt_calc::algorithms::abv_from_og_and_fg(1.048, 1.012),
            1e-12
        ));
        // The brewhouse efficiency is now against the measured volume into the fermenter.
        let expected_efficiency = bt_calc::brewlog::brewhouse_efficiency_pct(1.048, 19.0, &sugars);
        assert!(close(log.computed_efficiency_pct.unwrap(), expected_efficiency, 1e-12));
        assert!(expected_efficiency > 0.0, "the recipe has grain in it");
    }

    #[test]
    fn an_unmeasured_log_derives_nothing_it_cannot() {
        let recipe = a_brewed_recipe();
        let sugars = sugar_totals(&recipe);
        // A log whose measurements are all still at zero -- how a row reads before anyone has
        // picked up a hydrometer.
        let mut log = BrewLogRow { expected_alcohol_by_volume_pct: Some(5.2), ..Default::default() };
        recompute(&mut log, &sugars);

        assert_eq!(log.computed_pre_boil_efficiency_pct, Some(0.0));
        assert_eq!(log.forecast_original_gravity_sg, Some(0.0));
        assert_eq!(log.computed_efficiency_pct, Some(0.0));
        assert_eq!(log.computed_alcohol_by_volume_pct, Some(0.0));
        assert_eq!(log.computed_attenuation_pct, Some(0.0));
        // The recipe's own ABV estimate is left alone rather than overwritten with a guess.
        assert_eq!(log.expected_alcohol_by_volume_pct, Some(5.2));
    }
}
