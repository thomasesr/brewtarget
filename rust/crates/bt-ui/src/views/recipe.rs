// SPDX-License-Identifier: GPL-3.0-or-later
//
// bt-ui/src/views/recipe.rs is part of Brewtarget, and is copyright the following authors 2026:
//   • The Brewtarget contributors
//
// Brewtarget is free software: you can redistribute it and/or modify it under the terms of the GNU General Public
// License as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later
// version.  See <http://www.gnu.org/licenses/>.
//
// Ported from ui/mainWindow.ui and src/qtModels/tableModels/RecipeAddition*TableModel.cpp

//! One recipe: what it is, what it comes to, and what goes into it.
//!
//! The figures are worked out here, by `bt_calc`, rather than asked of the server.  That is the
//! whole reason this interface is Rust: the same code the mirrored C++ tests cover runs in the
//! browser, so the panel can follow an edit without a round trip and without the arithmetic
//! existing twice.

use bt_calc::recipe::Calculated;
use bt_model::recipe::Recipe;
use dioxus::prelude::*;

use super::dialog::{DialogKind, Open};
use super::format::{NOTHING, number, text};
use super::table::{Failed, Loading};
use super::{additions, brewday, brewlog, extras, live, recipe_format, rulers, steps, versions, water};
use crate::route::Route;
use crate::{Client, t};

/// The five tabs above the recipe's ingredients.
///
/// `tabWidget_recipeView` in `ui/mainWindow.ui`: the recipe itself, the details that are not
/// part of brewing it, its water, the sheet to brew from, and the record of brewing it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum View {
    Recipe,
    Extras,
    Water,
    Brewday,
    BrewLog,
    Versions,
}

impl View {
    const ALL: [Self; 6] = [Self::Recipe, Self::Extras, Self::Water, Self::Brewday, Self::BrewLog, Self::Versions];

    fn title(self) -> String {
        match self {
            Self::Recipe => t!("recipe-tab-recipe"),
            Self::Extras => t!("recipe-tab-extras"),
            Self::Water => t!("recipe-tab-water"),
            Self::Brewday => t!("recipe-tab-brewday"),
            Self::BrewLog => t!("recipe-tab-brewlog"),
            Self::Versions => t!("recipe-tab-versions"),
        }
    }
}

/// Which of the recipe's tabs is open.
///
/// The seven `tabWidget_ingredients` has in `ui/mainWindow.ui`, in its order: what goes into
/// the recipe, then what is done to it.  The last three are not ingredients at all, which is
/// why the Qt application puts them here rather than with the profiles -- they are the steps
/// of *this* recipe's mash, boil and fermentation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tab {
    Fermentables,
    Hops,
    Miscs,
    Yeasts,
    Mash,
    Boil,
    Fermentation,
}

impl Tab {
    const ALL: [Self; 7] =
        [Self::Fermentables, Self::Hops, Self::Miscs, Self::Yeasts, Self::Mash, Self::Boil, Self::Fermentation];

    fn title(self) -> String {
        match self {
            Self::Fermentables => t!("recipe-tab-fermentables"),
            Self::Hops => t!("recipe-tab-hops"),
            Self::Miscs => t!("recipe-tab-miscs"),
            Self::Yeasts => t!("recipe-tab-yeasts"),
            Self::Mash => t!("recipe-tab-mash"),
            Self::Boil => t!("recipe-tab-boil"),
            Self::Fermentation => t!("recipe-tab-fermentation"),
        }
    }
}

/// A way for a tab to say that the recipe has changed under it.
///
/// The tabs mutate rows -- removing an ingredient, adding a mash step -- and then have to show
/// the result.  Navigating away and back would do it, but the tab the brewer was on is exactly
/// where they want to stay, so the screen holds a counter instead: bump it, and the recipe is
/// fetched again and every tab re-rendered from it.
#[derive(Clone, Copy)]
pub struct Refresh(Signal<u32>);

impl Refresh {
    /// Say that something below has changed.
    pub fn again(&mut self) {
        self.0 += 1;
    }

    /// A handle attached to nothing, for a page that renders the recipe screen's tables as a
    /// document.  Nothing below such a page changes the recipe, so nothing asks for it to be
    /// fetched again -- but the handle has to be there to be asked for.
    pub fn detached(counter: Signal<u32>) -> Self {
        Self(counter)
    }
}

#[component]
pub fn RecipeView(id: i32) -> Element {
    let client = use_context::<Client>();
    let generation = use_signal(|| 0u32);
    use_context_provider(|| Refresh(generation));
    let recipe = use_resource(move || {
        let client = client.clone();
        // Read, so that the fetch runs again whenever a tab reports a change.
        let _ = generation();
        async move { client.recipe(id).await }
    });

    match &*recipe.read_unchecked() {
        None => rsx! { Loading {} },
        Some(Err(error)) => rsx! { Failed { message: error.to_string() } },
        Some(Ok(recipe)) => rsx! { Loaded { recipe: recipe.clone() } },
    }
}

/// A recipe that has arrived.
#[component]
fn Loaded(recipe: Recipe) -> Element {
    let mut view = use_signal(|| View::Recipe);
    let open_view = view();
    let mut tab = use_signal(|| Tab::Fermentables);
    let open = tab();

    // The recipe as it now stands, which the fields on this screen edit and every figure on it
    // is worked out from.  Seeded from what arrived, and re-seeded whenever the screen fetches
    // again -- after an addition is added, say, or a snapshot taken.
    let mut working = use_signal(|| Some(recipe.clone()));
    // Through `use_reactive`, because a prop is not a signal: an effect that merely captured the
    // recipe would be the first render's recipe for ever, and the screen would go on showing what
    // it had before a tab below it reported a change.
    use_effect(use_reactive!(|recipe| working.set(Some(recipe))));
    let saving = use_signal(|| false);
    let problem = use_signal(|| Option::<String>::None);
    use_context_provider(|| live::Editing { recipe: working, saving, problem });

    // Until the first effect runs, what arrived is what there is.
    let recipe = working().unwrap_or(recipe);

    // Worked out in the browser, through the same entry point the server uses, so that the two
    // agree on an untouched recipe and this one keeps up with an edited one.
    let figures = bt_calc::recipe::calculate_recipe(&recipe, Default::default(), Default::default());

    rsx! {
        header { class: "bt-recipe-header",
            Link { to: Route::Recipes {}, class: "bt-link bt-back", {t!("back-to-recipes")} }
            h2 { "{text(recipe.row.name.as_deref())}" }
            div { class: "bt-recipe-actions",
                Open { kind: DialogKind::Recipe { id: Some(recipe.id()) }, route: Route::EditRecipe { id: recipe.id() }, class: "bt-link", {t!("recipe-edit")} }
                Link { to: Route::PrintRecipe { id: recipe.id() }, class: "bt-link", {t!("common-print")} }
                if !recipe.is_locked() {
                    Link { to: Route::Scale { id: recipe.id() }, class: "bt-link", {t!("recipe-scale")} }
                    Link { to: Route::OgCorrection { id: recipe.id() }, class: "bt-link", {t!("recipe-correct-og")} }
                }
                Copy { id: recipe.id() }
                recipe_format::Formatter { recipe: recipe.clone(), figures: figures.clone() }
                Lock { row: recipe.row.clone() }
                if !recipe.is_locked() {
                    Delete { id: recipe.id() }
                }
            }
        }

        div { class: "bt-tabs", role: "tablist",
            for entry in View::ALL {
                button {
                    key: "{entry:?}",
                    role: "tab",
                    class: if entry == open_view { "bt-tab bt-chosen" } else { "bt-tab" },
                    aria_selected: "{entry == open_view}",
                    onclick: move |_| view.set(entry),
                    "{entry.title()}"
                }
            }
        }

        div { role: "tabpanel", aria_label: "{open_view.title()}",
            match open_view {
                View::Recipe => rsx! {
                    // The fields the Recipe tab of `ui/mainWindow.ui` shows, in its order, and
                    // editable where it has them editable.  "Target" and "Calculated" sit under
                    // a "Batch Size" heading there, which is why two volumes can share such
                    // short names without being ambiguous.
                    Header { recipe: recipe.clone(), figures: figures.clone() }

                    rulers::Rulers { recipe: recipe.clone(), figures: figures.clone() }

                    div { class: "bt-tabs bt-subtabs", role: "tablist",
                        for entry in Tab::ALL {
                            button {
                                key: "{entry:?}",
                                role: "tab",
                                class: if entry == open { "bt-tab bt-chosen" } else { "bt-tab" },
                                aria_selected: "{entry == open}",
                                onclick: move |_| tab.set(entry),
                                "{entry.title()}"
                            }
                        }
                    }
                    div { role: "tabpanel", aria_label: "{open.title()}",
                        match open {
                            Tab::Fermentables => rsx! { additions::Fermentables { recipe: recipe.clone() } },
                            Tab::Hops => rsx! {
                                additions::Hops { recipe: recipe.clone(), figures: figures.clone() }
                            },
                            Tab::Miscs => rsx! { additions::Miscs { recipe: recipe.clone() } },
                            Tab::Yeasts => rsx! { additions::Yeasts { recipe: recipe.clone() } },
                            Tab::Mash => rsx! { steps::MashSteps { recipe: recipe.clone() } },
                            Tab::Boil => rsx! { steps::BoilSteps { recipe: recipe.clone() } },
                            Tab::Fermentation => rsx! { steps::FermentationSteps { recipe: recipe.clone() } },
                        }
                    }
                },
                View::Extras => rsx! { extras::Extras { recipe: recipe.clone(), figures: figures.clone() } },
                View::Water => rsx! { water::Water { recipe: recipe.clone() } },
                View::Brewday => rsx! { brewday::Brewday { recipe: recipe.clone(), figures: figures.clone() } },
                View::BrewLog => rsx! { brewlog::BrewLogs { recipe: recipe.clone() } },
                View::Versions => rsx! { versions::Versions { id: recipe.id() } },
            }
        }
    }
}

/// One labelled fact in the recipe header.
#[component]
fn Fact(label: &'static str, value: String) -> Element {
    rsx! {
        div { class: "bt-fact",
            dt { {crate::i18n::message(label)} }
            dd { "{value}" }
        }
    }
}

/// A volume in litres.
fn litres(value: Option<f64>) -> String {
    match value {
        Some(value) => format!("{} L", number(Some(value), 1)),
        None => NOTHING.to_owned(),
    }
}

/// The lock on a recipe.
///
/// Ported from `checkBox_locked` and `MainWindow::lockRecipe`.  A locked recipe is one that has
/// been brewed and is being kept as a record, so changing it would rewrite history.  The lock
/// itself stays available: it is how you get back to editing, and a lock you cannot undo is a
/// trap rather than a safeguard.
#[component]
fn Lock(row: bt_model::tables::RecipeRow) -> Element {
    let client = use_context::<Client>();
    let mut refresh = use_context::<Refresh>();
    let mut working = use_signal(|| false);
    let mut problem = use_signal(|| Option::<String>::None);
    let locked = row.locked.unwrap_or(false);

    let toggle = move |_| {
        let client = client.clone();
        let changed = bt_model::tables::RecipeRow { locked: Some(!locked), ..row.clone() };
        working.set(true);
        spawn(async move {
            match client.update_recipe(changed.id, &changed).await {
                Ok(_) => {
                    working.set(false);
                    refresh.again();
                }
                Err(error) => {
                    working.set(false);
                    problem.set(Some(error.to_string()));
                }
            }
        });
    };

    let locked_title = t!("recipe-locked");
    let locked_short = t!("recipe-locked-short");

    rsx! {
        button { r#type: "button", class: "bt-link", disabled: working(), onclick: toggle,
            {if locked { t!("recipe-unlock") } else { t!("recipe-lock") }}
        }
        if locked {
            span { class: "bt-locked", title: "{locked_title}", "🔒 {locked_short}" }
        }
        if let Some(message) = problem() {
            span { class: "bt-error", role: "alert", "{message}" }
        }
    }
}

/// Copying a recipe.
///
/// `actionCopySelected`.  A copy is where a variation starts: same grain bill, one thing
/// changed.  It opens on the copy, since that is the one about to be edited.
#[component]
fn Copy(id: i32) -> Element {
    let navigator = use_navigator();
    let client = use_context::<Client>();
    let mut working = use_signal(|| false);
    let mut problem = use_signal(|| Option::<String>::None);

    let copy = move |_| {
        let client = client.clone();
        working.set(true);
        spawn(async move {
            match client.copy_recipe(id).await {
                Ok(copy) => {
                    working.set(false);
                    navigator.push(Route::Recipe { id: copy.id() });
                }
                Err(error) => {
                    working.set(false);
                    problem.set(Some(error.to_string()));
                }
            }
        });
    };

    rsx! {
        button { r#type: "button", class: "bt-link", disabled: working(), onclick: copy,
            {if working() { t!("recipe-duplicating") } else { t!("common-duplicate") }}
        }
        if let Some(message) = problem() {
            span { class: "bt-error", role: "alert", "{message}" }
        }
    }
}

/// Deleting a recipe, asked for twice because it cannot be undone from here.
#[component]
fn Delete(id: i32) -> Element {
    let navigator = use_navigator();
    let client = use_context::<Client>();
    let mut confirming = use_signal(|| false);
    let mut working = use_signal(|| false);
    let mut problem = use_signal(|| Option::<String>::None);

    let remove = move |_| {
        if !confirming() {
            confirming.set(true);
            return;
        }
        let client = client.clone();
        working.set(true);
        spawn(async move {
            match client.remove_recipe(id).await {
                Ok(()) => {
                    navigator.push(Route::Recipes {});
                }
                Err(error) => {
                    working.set(false);
                    confirming.set(false);
                    problem.set(Some(error.to_string()));
                }
            }
        });
    };

    rsx! {
        if confirming() {
            span { class: "bt-confirm",
                {t!("recipe-delete-confirm")}
                button { r#type: "button", class: "bt-danger", disabled: working(), onclick: remove, {t!("recipe-delete-yes")} }
                button { r#type: "button", class: "bt-secondary", onclick: move |_| confirming.set(false), {t!("common-no")} }
            }
        } else {
            button { r#type: "button", class: "bt-link", onclick: remove, {t!("common-delete")} }
        }
        if let Some(message) = problem() {
            span { class: "bt-error", role: "alert", "{message}" }
        }
    }
}

/// What a screen shows instead of an editor when the recipe is locked.
///
/// The tabs do not offer the way in, but an address is an address: someone who kept a link, or
/// who locked the recipe in another tab, can still arrive here.  Saying why, with the way back
/// and the way to undo it, beats an editor that saves into a recipe meant to be left alone.
#[component]
pub fn LockedNotice(id: i32) -> Element {
    rsx! {
        Link { to: Route::Recipe { id }, class: "bt-link bt-back", {t!("back-to-recipe")} }
        h2 { {t!("recipe-locked")} }
        p { class: "bt-note",
            {t!("recipe-locked-why")}
        }
    }
}

/// The Recipe tab's header: what the brewer sets, and what follows from it.
///
/// `ui/mainWindow.ui` puts `SmartLineEdit`s here rather than read-outs, so the batch size, the
/// efficiency and the boil are typed in on the tab itself and everything worked out from them
/// follows at once.  The style and the equipment are combo boxes for the same reason: changing
/// the equipment changes the volumes, which changes the gravities, which moves the rulers.
#[component]
fn Header(recipe: Recipe, figures: Calculated) -> Element {
    let client = use_context::<Client>();
    let editing = use_context::<live::Editing>();
    let locked = recipe.is_locked();

    // The two lists the recipe can point into.  Fetched once; a catalogue is not long enough to
    // be worth paging, and the Qt combo boxes hold the same lists.
    let styles = use_resource({
        let client = client.clone();
        move || {
            let client = client.clone();
            async move {
                client
                    .styles()
                    .await
                    .map(|rows| rows.into_iter().filter_map(|row| Some((row.id, row.name?))).collect::<Vec<_>>())
                    .unwrap_or_default()
            }
        }
    });
    let kits = use_resource({
        let client = client.clone();
        move || {
            let client = client.clone();
            async move {
                client
                    .equipments()
                    .await
                    .map(|rows| rows.into_iter().filter_map(|row| Some((row.id, row.name?))).collect::<Vec<_>>())
                    .unwrap_or_default()
            }
        }
    });

    let boil_time_mins = bt_calc::recipe::boil_time_mins(&recipe);
    let pre_boil_l = recipe.boil.as_ref().and_then(|(boil, _)| boil.pre_boil_size_l);

    rsx! {
        div { class: "bt-live-fields",
            live::Text {
                label: "common-name",
                value: recipe.row.name.clone(),
                locked,
                on_change: {
                    let client = client.clone();
                    move |typed: String| {
                        editing.amend(&client, |recipe| {
                            let typed = typed.trim();
                            if recipe.row.name.as_deref() == Some(typed) {
                                return false;
                            }
                            recipe.row.name = Some(typed.to_owned());
                            true
                        });
                    }
                },
            }
            live::Choice {
                label: "recipe-style",
                options: styles.read_unchecked().clone().unwrap_or_default(),
                chosen: recipe.row.style_id,
                nothing: "no style",
                locked,
                on_change: {
                    let client = client.clone();
                    move |chosen: Option<i32>| {
                        editing
                            .amend_link(
                                &client,
                                chosen,
                                |recipe| {
                                    if recipe.row.style_id == chosen {
                                        return false;
                                    }
                                    recipe.row.style_id = chosen;
                                    true
                                },
                                async |client: Client, id: i32| client.style(id).await,
                                |recipe, row| recipe.style = row,
                            );
                    }
                },
            }
            live::Choice {
                label: "recipe-equipment",
                options: kits.read_unchecked().clone().unwrap_or_default(),
                chosen: recipe.row.equipment_id,
                nothing: "no equipment",
                locked,
                on_change: {
                    let client = client.clone();
                    move |chosen: Option<i32>| {
                        editing
                            .amend_link(
                                &client,
                                chosen,
                                |recipe| {
                                    if recipe.row.equipment_id == chosen {
                                        return false;
                                    }
                                    recipe.row.equipment_id = chosen;
                                    true
                                },
                                async |client: Client, id: i32| client.equipment(id).await,
                                |recipe, row| recipe.equipment = row,
                            );
                    }
                },
            }
            live::Number {
                label: "recipe-batch-target",
                value: recipe.row.batch_size,
                precision: 2,
                suffix: "L",
                step: "0.1",
                locked,
                on_change: {
                    let client = client.clone();
                    move |typed: Option<f64>| {
                        editing.amend(&client, |recipe| {
                            if recipe.row.batch_size == typed {
                                return false;
                            }
                            recipe.row.batch_size = typed;
                            true
                        });
                    }
                },
            }
            live::Shown { label: "recipe-batch-calculated", value: litres(Some(figures.final_volume_l)) }
            live::Shown { label: "recipe-packaged", value: litres(Some(figures.packaged_volume_l)) }
            live::Number {
                label: "recipe-efficiency",
                value: recipe.row.efficiency,
                precision: 1,
                suffix: "%",
                step: "0.1",
                locked,
                on_change: {
                    let client = client.clone();
                    move |typed: Option<f64>| {
                        editing.amend(&client, |recipe| {
                            if recipe.row.efficiency == typed {
                                return false;
                            }
                            recipe.row.efficiency = typed;
                            true
                        });
                    }
                },
            }
            PreBoilVolume { value: pre_boil_l, locked }
            BoilTime { value: boil_time_mins, locked }
            live::Shown { label: "recipe-boil-sg", value: super::format::decimal(bt_calc::recipe::boil_grav(&recipe), 3) }
            live::Text {
                label: "recipe-brewer",
                value: recipe.row.brewer.clone(),
                locked,
                on_change: {
                    let client = client.clone();
                    move |typed: String| {
                        editing.amend(&client, |recipe| {
                            if recipe.row.brewer.as_deref() == Some(typed.as_str()) {
                                return false;
                            }
                            recipe.row.brewer = Some(typed.clone());
                            true
                        });
                    }
                },
            }
        }
        Saving {}
    }
}

/// Whether the last edit reached the server.
#[component]
fn Saving() -> Element {
    let editing = use_context::<live::Editing>();
    rsx! {
        if let Some(message) = (editing.problem)() {
            p { class: "bt-problem", {t!("recipe-not-saved", message = message)} }
        } else if (editing.saving)() {
            p { class: "bt-saving", {t!("recipe-saving")} }
        }
    }
}

/// The volume going into the kettle, which lives on the recipe's boil rather than on the recipe.
#[component]
fn PreBoilVolume(value: Option<f64>, locked: bool) -> Element {
    let client = use_context::<Client>();
    let editing = use_context::<live::Editing>();

    rsx! {
        live::Number {
            label: "recipe-pre-boil-volume",
            value,
            precision: 2,
            suffix: "L",
            step: "0.1",
            locked,
            on_change: move |typed: Option<f64>| {
                editing
                    .amend_owned(
                        &client,
                        |recipe| {
                            let (boil, _) = recipe.boil.as_mut()?;
                            if boil.pre_boil_size_l == typed {
                                return None;
                            }
                            boil.pre_boil_size_l = typed;
                            Some(boil.clone())
                        },
                        async |client: Client, boil: bt_model::tables::BoilRow| {
                            client.update_boil(boil.id, &boil).await.map(|_| ())
                        },
                    );
            },
        }
    }
}

/// How long the boil proper lasts.
///
/// `Boil::boilTime_mins` is the time of the step that holds at the boil, not a figure of its
/// own: a boil is a list of steps, and only the ones at temperature count (see
/// `bt_model::boil::step_phases`).  Typing a time here sets that step's, which is what Qt's
/// setter does.
#[component]
fn BoilTime(value: f64, locked: bool) -> Element {
    let client = use_context::<Client>();
    let editing = use_context::<live::Editing>();

    rsx! {
        live::Number {
            label: "figure-boil-time",
            value: Some(value),
            precision: 0,
            suffix: "min",
            step: "1",
            locked,
            on_change: move |typed: Option<f64>| {
                editing
                    .amend_owned(
                        &client,
                        |recipe| {
                            let (_, steps) = recipe.boil.as_mut()?;
                            let phases = bt_model::boil::step_phases(steps);
                            let at_boil = phases
                                .iter()
                                .position(|phase| *phase == bt_model::boil::StepPhase::BoilProper)?;
                            if steps[at_boil].step_time_mins == typed {
                                return None;
                            }
                            steps[at_boil].step_time_mins = typed;
                            Some(steps[at_boil].clone())
                        },
                        async |client: Client, step: bt_model::tables::BoilStepRow| {
                            let Ok(serde_json::Value::Object(row)) = serde_json::to_value(&step) else {
                                return Ok(());
                            };
                            client.put_row("boil_step", step.id, &row).await.map(|_| ())
                        },
                    );
            },
        }
    }
}
