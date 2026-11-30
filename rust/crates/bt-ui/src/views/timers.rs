// SPDX-License-Identifier: GPL-3.0-or-later
//
// bt-ui/src/views/timers.rs is part of Brewtarget, and is copyright the following authors 2026:
//   • The Brewtarget contributors
//
// Brewtarget is free software: you can redistribute it and/or modify it under the terms of the GNU General Public
// License as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later
// version.  See <http://www.gnu.org/licenses/>.
//
// Ported from src/tools/TimerMainDialog.cpp, src/TimerWidget.cpp, src/BoilTimer.cpp and
// src/utils/TimerUtils.cpp @ 17ac625c56c7a6fd9686737b724332f1e33f0335

//! The brew-day timers.
//!
//! A countdown to the end of the boil, with a timer per addition that rings when its moment
//! comes.  The Qt version is a window of hand-wired `QTimer`s; here one background task ticks a
//! second off a shared clock, and each timer fires when the clock reaches its mark.

use std::time::Duration;

use bt_model::enums::RecipeAdditionStage;
use bt_model::recipe::{IngredientAmount, Recipe};
use dioxus::prelude::*;

use crate::t;
use futures_timer::Delay;

use crate::Client;

/// The alarm sounds that ship with the application, under `/sounds`.  `beep.wav` is the default.
const SOUNDS: [&str; 30] = [
    "45minleft.wav",
    "addFuckinHops.wav",
    "aromaHops.wav",
    "beep.wav",
    "bitteringHops.wav",
    "checkBoil.wav",
    "checkFirstRunnings.wav",
    "checkGravity.wav",
    "checkHydrometer.wav",
    "checkMashTemps.wav",
    "checkTemp.wav",
    "clarifyingAgent.wav",
    "cleanup.wav",
    "closeFuckinValves.wav",
    "closeValves.wav",
    "doughIn.wav",
    "drinkAnotherHomebrew.wav",
    "drinkHomebrew.wav",
    "emptyMashTun.wav",
    "extraPropane.wav",
    "flameout.wav",
    "flavorHops.wav",
    "heatWater.wav",
    "mashHops.wav",
    "pitchYeast.wav",
    "sanitize.wav",
    "sparge.wav",
    "startBurner.wav",
    "startChill.wav",
    "stirMash.wav",
];

/// Where a sound file is, relative to the page.  `bt-server` serves the shipped sounds there.
fn sound_url(name: &str) -> String {
    format!("/sounds/{name}")
}

/// Play a sound once, in a browser.  Nothing plays off the web.
///
/// A browser may withhold audio until the page has been interacted with, so the first sound may
/// not be heard unless the brewer has clicked somewhere first -- a browser rule, not a code one.
fn play_sound(url: &str) {
    #[cfg(target_arch = "wasm32")]
    {
        if let Ok(audio) = web_sys::HtmlAudioElement::new_with_src(url) {
            let _ = audio.play();
        }
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let _ = url;
    }
}

// The alarm that is ringing, held so it can be stopped.  Wasm is single-threaded, so a
// thread-local cell is enough; nothing plays off the web.
#[cfg(target_arch = "wasm32")]
thread_local! {
    static ALARM: std::cell::RefCell<Option<web_sys::HtmlAudioElement>> =
        const { std::cell::RefCell::new(None) };
}

/// Start an alarm and let it ring until [`stop_alarm`] is called.
fn start_alarm(url: &str) {
    #[cfg(target_arch = "wasm32")]
    {
        if let Ok(audio) = web_sys::HtmlAudioElement::new_with_src(url) {
            audio.set_loop(true);
            let _ = audio.play();
            ALARM.with(|cell| *cell.borrow_mut() = Some(audio));
        }
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let _ = url;
    }
}

/// Stop whatever alarm is ringing.
fn stop_alarm() {
    #[cfg(target_arch = "wasm32")]
    {
        ALARM.with(|cell| {
            if let Some(audio) = cell.borrow_mut().take() {
                let _ = audio.pause();
            }
        });
    }
}

/// Seconds as `HH:MM:SS`, ported from `TimerUtils::timeToString`.
fn time_to_string(seconds: i64) -> String {
    let seconds = seconds.max(0) as u64;
    format!("{:02}:{:02}:{:02}", seconds / 3600, (seconds % 3600) / 60, seconds % 60)
}

#[cfg(test)]
mod tests {
    use super::time_to_string;

    /// `TimerUtils::timeToString`, which zero-pads and never shows a negative countdown.
    #[test]
    fn seconds_are_shown_as_hours_minutes_and_seconds() {
        assert_eq!(time_to_string(0), "00:00:00");
        assert_eq!(time_to_string(59), "00:00:59");
        assert_eq!(time_to_string(60), "00:01:00");
        assert_eq!(time_to_string(3661), "01:01:01");
        assert_eq!(time_to_string(-5), "00:00:00", "past the end reads as zero");
    }
}

/// One addition timer.
#[derive(Clone, PartialEq)]
struct Addition {
    id: usize,
    note: String,
    /// Minutes before the end of the boil the addition goes in.
    at_minutes: String,
    sound: String,
    fired: bool,
}

#[component]
pub fn Timers() -> Element {
    let client = use_context::<Client>();

    let mut boil_minutes = use_signal(|| "60".to_owned());
    let mut elapsed = use_signal(|| 0i64);
    let mut running = use_signal(|| false);
    let mut timers = use_signal(Vec::<Addition>::new);
    let mut next_id = use_signal(|| 0usize);
    let problem = use_signal(|| Option::<String>::None);
    // What is ringing, by its note; `None` when the kettle is silent.
    let mut alarm = use_signal(|| Option::<String>::None);

    // Leaving the screen silences whatever is ringing.
    use_drop(stop_alarm);

    let recipes = use_resource({
        let client = client.clone();
        move || {
            let client = client.clone();
            async move { client.recipe_rows().await }
        }
    });

    // One background task, ticking the shared clock once a second while the boil runs.
    let _ticker = use_coroutine({
        let mut elapsed = elapsed;
        let mut running = running;
        let boil_minutes = boil_minutes;
        let mut timers = timers;
        let mut alarm = alarm;
        move |_rx: UnboundedReceiver<()>| async move {
            loop {
                Delay::new(Duration::from_secs(1)).await;
                if !*running.read() {
                    continue;
                }
                elapsed += 1;
                let total = boil_minutes.read().trim().parse::<f64>().unwrap_or(0.0) * 60.0;
                let now = *elapsed.read() as f64;

                let mut fired = false;
                let mut updated = timers.read().clone();
                for timer in updated.iter_mut() {
                    if !timer.fired {
                        let at = timer.at_minutes.trim().parse::<f64>().unwrap_or(0.0) * 60.0;
                        if now >= total - at {
                            timer.fired = true;
                            fired = true;
                            start_alarm(&sound_url(&timer.sound));
                            alarm.set(Some(timer.note.clone()));
                        }
                    }
                }
                if fired {
                    timers.set(updated);
                }
                if now >= total {
                    running.set(false);
                    start_alarm(&sound_url("beep.wav"));
                    alarm.set(Some("KNOCKOUT".to_owned()));
                }
            }
        }
    });

    let total = boil_minutes().trim().parse::<f64>().unwrap_or(0.0) * 60.0;
    let remaining = (total - *elapsed.read() as f64).max(0.0) as i64;

    let add = move |_| {
        let mut list = timers.read().clone();
        list.push(Addition {
            id: *next_id.read(),
            note: String::new(),
            at_minutes: boil_minutes(),
            sound: "beep.wav".to_owned(),
            fired: false,
        });
        next_id += 1;
        timers.set(list);
    };

    let reset = move |_| {
        elapsed.set(0);
        running.set(false);
        stop_alarm();
        alarm.set(None);
        let mut list = timers.read().clone();
        for timer in list.iter_mut() {
            timer.fired = false;
        }
        timers.set(list);
    };

    let load = move |recipe_id: i32| {
        let client = client.clone();
        let mut timers = timers;
        let mut next_id = next_id;
        let mut problem = problem;
        spawn(async move {
            match client.recipe(recipe_id).await {
                Ok(recipe) => {
                    let mut list = timers.read().clone();
                    for (note, at_minutes) in hop_timers(&recipe) {
                        list.push(Addition {
                            id: *next_id.read(),
                            note,
                            at_minutes: format!("{at_minutes}"),
                            sound: "beep.wav".to_owned(),
                            fired: false,
                        });
                        next_id += 1;
                    }
                    timers.set(list);
                }
                Err(error) => problem.set(Some(error.to_string())),
            }
        });
    };

    let recipe_list: Vec<bt_model::tables::RecipeRow> = match &*recipes.read_unchecked() {
        Some(Ok(list)) => list.clone(),
        _ => Vec::new(),
    };

    rsx! {
        h2 { "Timers" }
        if let Some(message) = problem() {
            p { class: "bt-error", role: "alert", "{message}" }
        }

        div { class: "bt-tool",
            div { class: "bt-fields",
                div { class: "bt-field",
                    label { r#for: "timer-boil", {t!("timers-boil-time-minutes")} }
                    input {
                        id: "timer-boil",
                        r#type: "text",
                        inputmode: "decimal",
                        step: "any",
                        value: "{boil_minutes()}",
                        oninput: move |event| boil_minutes.set(event.value()),
                    }
                }
                dl { class: "bt-derived",
                    div { class: "bt-figure",
                        dt { "Boil remaining" }
                        dd { class: "bt-clock", "{time_to_string(remaining)}" }
                    }
                }
            }
            div { class: "bt-actions",
                button { r#type: "button", class: "bt-primary", onclick: move |_| running.set(true),
                    disabled: running(), "Start"
                }
                button { r#type: "button", class: "bt-secondary", onclick: move |_| running.set(false),
                    disabled: !running(), "Stop"
                }
                button { r#type: "button", class: "bt-secondary", onclick: reset, {t!("options-reset")} }
            }
        }

        h3 { class: "bt-group", {t!("timers-additions")} }
        button { r#type: "button", class: "bt-secondary", onclick: add, {t!("timers-add-timer")} }

        if timers().is_empty() {
            p { class: "bt-empty",
                {t!("timers-no-addition-timers-add-one-or-load-a-recipe-s-boil-hops")}
            }
        } else {
            ul { class: "bt-timers",
                for timer in timers() {
                    AdditionRow {
                        key: "{timer.id}",
                        timer,
                        timers,
                        elapsed,
                        boil_minutes,
                    }
                }
            }
        }

        h3 { class: "bt-group", {t!("timers-from-a-recipe")} }
        p { class: "bt-note",
            {t!("timers-a-timer-for-each-hop-addition-during-the-boil-ringing-when-the-hop-goes-in")}
        }
        div { class: "bt-fields",
            div { class: "bt-field",
                label { r#for: "timer-recipe", {t!("context-recipe")} }
                select {
                    id: "timer-recipe",
                    onchange: move |event| {
                        if let Ok(id) = event.value().parse::<i32>() {
                            load(id);
                        }
                    },
                    option { value: "", "—" }
                    for recipe in recipe_list.iter() {
                        option { key: "{recipe.id}", value: "{recipe.id}", "{recipe.name.as_deref().unwrap_or_default()}" }
                    }
                }
            }
        }

        if let Some(note) = alarm() {
            div { class: "bt-alarm-overlay", role: "dialog", aria_modal: "true",
                div { class: "bt-alarm-card",
                    h2 { "Alarm" }
                    p { "{note}" }
                    button {
                        class: "bt-primary bt-alarm-stop",
                        onclick: move |_| {
                            stop_alarm();
                            alarm.set(None);
                        },
                        {t!("timers-stop")}
                    }
                }
            }
        }
    }
}

/// The timers one recipe's boil additions stand for, in the order they are made.
fn hop_timers(recipe: &Recipe) -> Vec<(String, f64)> {
    recipe
        .hops
        .iter()
        .filter(|addition| addition.addition.stage().ok().flatten() == Some(RecipeAdditionStage::Boil))
        .filter_map(|addition| {
            let at_minutes = addition.addition.add_at_time_mins?;
            Some((hop_note(addition), at_minutes))
        })
        .collect()
}

/// `50 g of Fuggle`, which is what the Qt timer puts on the note.
fn hop_note(
    addition: &bt_model::recipe::Addition<bt_model::tables::HopInRecipeRow, bt_model::tables::HopRow>,
) -> String {
    let name = addition.ingredient.as_ref().and_then(|hop| hop.name.clone()).unwrap_or_default();
    match addition.addition.amount() {
        Some(amount) => format!("{} {} {}", amount.quantity, super::format::shown(amount.unit.name()), name),
        None => name,
    }
}

/// One addition timer, with its countdown and its sound.
#[component]
fn AdditionRow(
    timer: Addition,
    timers: Signal<Vec<Addition>>,
    elapsed: Signal<i64>,
    boil_minutes: Signal<String>,
) -> Element {
    let total = boil_minutes().trim().parse::<f64>().unwrap_or(0.0) * 60.0;
    let at = timer.at_minutes.trim().parse::<f64>().unwrap_or(0.0) * 60.0;
    let remaining = (total - at - *elapsed.read() as f64).max(0.0) as i64;
    let id = timer.id;

    let remove = move |_| {
        timers.write().retain(|entry| entry.id != id);
    };

    rsx! {
        li { class: "bt-timer",
            div { class: "bt-field",
                label { r#for: "timer-note-{timer.id}", "Note" }
                input {
                    id: "timer-note-{timer.id}",
                    value: "{timer.note}",
                    oninput: move |event| {
                        let note = event.value();
                        if let Some(found) = timers.write().iter_mut().find(|entry| entry.id == id) {
                            found.note = note;
                        }
                    },
                }
            }
            div { class: "bt-field",
                label { r#for: "timer-at-{timer.id}", "Minutes before end" }
                input {
                    id: "timer-at-{timer.id}",
                    r#type: "text",
                    inputmode: "decimal",
                    step: "any",
                    value: "{timer.at_minutes}",
                    oninput: move |event| {
                        let at_minutes = event.value();
                        if let Some(found) = timers.write().iter_mut().find(|entry| entry.id == id) {
                            found.at_minutes = at_minutes;
                        }
                    },
                }
            }
            div { class: "bt-field",
                label { r#for: "timer-sound-{timer.id}", "Sound" }
                select {
                    id: "timer-sound-{timer.id}",
                    value: "{timer.sound}",
                    onchange: move |event| {
                        let sound = event.value();
                        if let Some(found) = timers.write().iter_mut().find(|entry| entry.id == id) {
                            found.sound = sound;
                        }
                    },
                    for sound in SOUNDS {
                        option { key: "{sound}", value: "{sound}", "{sound}" }
                    }
                }
            }
            div { class: "bt-field",
                span {
                    class: "bt-timer-clock",
                    if timer.fired { "done" } else { "{time_to_string(remaining)}" }
                }
                button { r#type: "button", class: "bt-secondary", onclick: move |_| play_sound(&sound_url(&timer.sound)),
                    {t!("timers-test")}
                }
                button { r#type: "button", class: "bt-danger", onclick: remove, {t!("common-remove")} }
            }
        }
    }
}
