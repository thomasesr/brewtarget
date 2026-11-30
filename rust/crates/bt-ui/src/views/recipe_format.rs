// SPDX-License-Identifier: GPL-3.0-or-later
//
// bt-ui/src/views/recipe_format.rs is part of Brewtarget, and is copyright the following authors 2026:
//   • The Brewtarget contributors
//
// Brewtarget is free software: you can redistribute it and/or modify it under the terms of the GNU General Public
// License as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later
// version.  See <http://www.gnu.org/licenses/>.
//
// Ported from src/RecipeFormatter.cpp @ 17ac625c56c7a6fd9686737b724332f1e33f0335

//! A recipe as plain text or BBCode, for pasting into a forum post.
//!
//! The Qt formatter also writes HTML, but a browser renders HTML on its own, so only the two
//! formats a brewer would paste somewhere are kept.  The tables are the same ones the C++
//! builds, laid out in a fixed-width font where the BBCode wraps them in `[pre]`.

use bt_calc::recipe::{Calculated, boil_time_mins};
use bt_model::enums::{MashStepType, RecipeAdditionStage};
use bt_model::recipe::{IngredientAmount, Recipe};
use dioxus::prelude::*;

use crate::t;

use super::format::{NOTHING, color_srm, decimal, label, number, text};

/// The eighty-character separator between the sections of the plain-text view.
fn separator() -> String {
    "=".repeat(80) + "\n"
}

/// An amount as the C++ shows it: `5.50 kg`.
fn amount<Row: IngredientAmount, Ingredient>(addition: &bt_model::recipe::Addition<Row, Ingredient>) -> String {
    match addition.addition.amount() {
        Some(amount) => format!("{} {}", decimal(amount.quantity, 2), amount.unit.abbreviation()),
        None => NOTHING.to_owned(),
    }
}

/// Two columns laid out so the entries line up.
fn pairs(entries: &[String], values: &[String]) -> String {
    let width = entries.iter().map(|entry| entry.len()).max().unwrap_or(0);
    entries.iter().zip(values).map(|(entry, value)| format!("{entry:<width$}  {value}\n")).collect()
}

/// The figures the C++ prints above the ingredients.
fn stat_table(recipe: &Recipe, figures: &Calculated) -> String {
    let entries = [
        t!("print-batch-size"),
        t!("tree-pre-boil-size"),
        t!("figure-boil-time"),
        t!("recipe-efficiency"),
        t!("rulers-og"),
        t!("rulers-fg"),
        t!("figure-abv"),
        t!("format-bitterness"),
        t!("figure-color"),
    ];
    let values = [
        format!("{} L", number(Some(figures.final_volume_l), 1)),
        format!("{} L", number(Some(figures.boil_volume_l), 1)),
        format!("{} min", decimal(boil_time_mins(recipe), 0)),
        format!("{}%", number(recipe.row.efficiency, 0)),
        decimal(figures.og, 3),
        decimal(figures.fg, 3),
        format!("{}%", decimal(figures.abv_pct, 1)),
        format!("{} IBU", decimal(figures.ibus, 1)),
        format!("{} SRM", decimal(figures.color_srm, 1)),
    ];
    pairs(&entries, &values)
}

/// One table, with its header row, padded so the columns align in a fixed-width font.
fn table(header: &[String], rows: &[Vec<String>]) -> String {
    let header: Vec<String> = header.iter().map(|cell| cell.to_string()).collect();
    let mut widths: Vec<usize> = header.iter().map(|cell| cell.len()).collect();
    for row in rows {
        for (column, cell) in row.iter().enumerate() {
            widths[column] = widths[column].max(cell.len());
        }
    }
    let mut out = String::new();
    for cells in std::iter::once(header).chain(rows.iter().cloned()) {
        for (column, cell) in cells.iter().enumerate() {
            out.push_str(&format!("{cell:<w$}", w = widths[column] + 2));
        }
        out.push('\n');
    }
    out
}

fn fermentables(recipe: &Recipe) -> String {
    let mut rows = Vec::new();
    for addition in recipe.fermentables.iter().filter(|addition| !addition.addition.deleted.unwrap_or(false)) {
        let malt = addition.ingredient.as_ref();
        let mashed = if addition.addition.stage().ok().flatten() == Some(RecipeAdditionStage::Mash) {
            t!("classic-yes")
        } else {
            t!("common-no")
        };
        rows.push(vec![
            text(malt.and_then(|malt| malt.name.as_deref())),
            malt.map(|malt| label(malt.ftype(), |value| value.display_name())).unwrap_or_else(|| NOTHING.to_owned()),
            amount(addition),
            mashed.to_owned(),
            percent_of(malt.and_then(|malt| malt.fine_grind_yield_pct)),
            color_srm(malt.and_then(|malt| malt.color_lovibond)),
        ]);
    }
    if rows.is_empty() {
        return String::new();
    }
    table(
        &[
            t!("common-name"),
            t!("tree-type"),
            t!("format-amount"),
            t!("format-mashed"),
            t!("format-yield"),
            t!("figure-color"),
        ],
        &rows,
    )
}

fn hops(recipe: &Recipe, figures: &Calculated) -> String {
    let mut rows = Vec::new();
    for (index, addition) in
        recipe.hops.iter().filter(|addition| !addition.addition.deleted.unwrap_or(false)).enumerate()
    {
        let hop = addition.ingredient.as_ref();
        rows.push(vec![
            text(hop.and_then(|hop| hop.name.as_deref())),
            format!("{}%", number(hop.and_then(|hop| hop.alpha_pct), 1)),
            amount(addition),
            label(addition.addition.stage(), |value| value.display_name()),
            format!("{} min", decimal(addition.addition.add_at_time_mins.unwrap_or(0.0), 0)),
            hop.map(|hop| label(hop.form(), |value| value.display_name())).unwrap_or_else(|| NOTHING.to_owned()),
            number(figures.ibus_per_addition.get(index).copied(), 1),
        ]);
    }
    if rows.is_empty() {
        return String::new();
    }
    table(
        &[
            t!("common-name"),
            t!("format-alpha"),
            t!("format-amount"),
            t!("format-add-during"),
            t!("format-time"),
            t!("tree-form"),
            t!("options-ibu"),
        ],
        &rows,
    )
}

fn miscs(recipe: &Recipe) -> String {
    let mut rows = Vec::new();
    for addition in recipe.miscs.iter().filter(|addition| !addition.addition.deleted.unwrap_or(false)) {
        let misc = addition.ingredient.as_ref();
        rows.push(vec![
            text(misc.and_then(|misc| misc.name.as_deref())),
            misc.map(|misc| label(misc.mtype(), |value| value.display_name())).unwrap_or_else(|| NOTHING.to_owned()),
            amount(addition),
            format!("{} min", decimal(addition.addition.add_at_time_mins.unwrap_or(0.0), 0)),
        ]);
    }
    if rows.is_empty() {
        return String::new();
    }
    table(&[t!("common-name"), t!("tree-type"), t!("format-amount"), t!("format-time")], &rows)
}

fn yeasts(recipe: &Recipe) -> String {
    let mut rows = Vec::new();
    for addition in recipe.yeasts.iter().filter(|addition| !addition.addition.deleted.unwrap_or(false)) {
        let yeast = addition.ingredient.as_ref();
        let stage = if addition.addition.step.unwrap_or(0) > 1 { t!("format-secondary") } else { t!("format-primary") };
        rows.push(vec![
            text(yeast.and_then(|yeast| yeast.name.as_deref())),
            yeast.map(|yeast| label(yeast.ytype(), |value| value.display_name())).unwrap_or_else(|| NOTHING.to_owned()),
            yeast.map(|yeast| label(yeast.form(), |value| value.display_name())).unwrap_or_else(|| NOTHING.to_owned()),
            amount(addition),
            stage.to_owned(),
        ]);
    }
    if rows.is_empty() {
        return String::new();
    }
    table(&[t!("common-name"), t!("tree-type"), t!("tree-form"), t!("format-amount"), t!("format-stage")], &rows)
}

fn mash(recipe: &Recipe) -> String {
    let steps = recipe.mash_steps();
    if steps.is_empty() {
        return String::new();
    }
    let mut rows = Vec::new();
    for step in steps {
        let kind = step.mstype().ok().flatten();
        let is_infusion = kind == Some(MashStepType::Infusion);
        let is_decoction = kind == Some(MashStepType::Decoction);
        let (amount, temp) = if is_infusion {
            (number(step.amount_l, 2), number(step.infuse_temp_c, 1))
        } else if is_decoction {
            (number(step.amount_l, 2), "---".to_owned())
        } else {
            ("---".to_owned(), "---".to_owned())
        };
        rows.push(vec![
            text(step.name.as_deref()),
            label(step.mstype(), |value| value.display_name()),
            amount,
            temp,
            number(step.step_temp_c, 1),
            decimal(step.step_time_mins.unwrap_or(0.0), 0),
        ]);
    }
    table(
        &[
            t!("common-name"),
            t!("tree-type"),
            t!("format-amount"),
            t!("format-temp"),
            t!("format-target"),
            t!("format-time"),
        ],
        &rows,
    )
}

/// The body both formats share: the sections in order, as the C++ builds them.
fn sections(recipe: &Recipe, figures: &Calculated) -> Vec<(String, String)> {
    let mut out = Vec::new();
    if let Some(table) = nonempty(t!("kind-fermentables"), fermentables(recipe)) {
        out.push(table);
    }
    if let Some(table) = nonempty(t!("kind-hops"), hops(recipe, figures)) {
        out.push(table);
    }
    if let Some(table) = nonempty(t!("kind-miscs-short"), miscs(recipe)) {
        out.push(table);
    }
    if let Some(table) = nonempty(t!("kind-yeasts"), yeasts(recipe)) {
        out.push(table);
    }
    if let Some(table) = nonempty(t!("recipe-tab-mash"), mash(recipe)) {
        out.push(table);
    }
    if let Some(notes) = recipe.row.notes.as_deref().filter(|notes| !notes.trim().is_empty()) {
        out.push((t!("extras-notes"), notes.to_owned()));
    }
    out
}

fn nonempty(title: String, table: String) -> Option<(String, String)> {
    if table.is_empty() { None } else { Some((title, table)) }
}

/// The recipe as plain text.
pub fn to_text(recipe: &Recipe, figures: &Calculated) -> String {
    let mut out = format!("{}\n", title(recipe));
    out.push_str(&separator());
    out.push_str(&stat_table(recipe, figures));
    for (title, table) in sections(recipe, figures) {
        out.push('\n');
        out.push_str(&title);
        out.push('\n');
        out.push_str(&separator());
        out.push_str(&table);
        out.push('\n');
    }
    out
}

/// The recipe as BBCode for a forum post.
pub fn to_bbcode(recipe: &Recipe, figures: &Calculated) -> String {
    let mut out = format!("[size=150][color=#004080][b][u]{title}[/b][/u][/color][/size]\n\n", title = title(recipe));
    out.push_str(&format!("[pre]{}[/pre]", stat_table(recipe, figures)));
    for (section, table) in sections(recipe, figures) {
        out.push_str(&format!("\n[color=#004080][b]{section}[/b][/color]\n[pre]{table}[/pre]"));
    }
    out.push('\n');
    out
}

/// The header line: `Best Bitter - Ordinary Bitter (11A)`.
fn title(recipe: &Recipe) -> String {
    let style = recipe.style.as_ref();
    let name = style.and_then(|style| style.name.as_deref()).unwrap_or("unknown style");
    let category =
        style.and_then(|style| style.category_number.as_deref()).map_or_else(|| t!("recipe-format-n-a"), str::to_owned);
    let letter = style.and_then(|style| style.style_letter.as_deref()).unwrap_or("");
    format!("{} - {} ({}{})", recipe.name(), name, category, letter)
}

fn percent_of(value: Option<f64>) -> String {
    match value {
        Some(value) => format!("{}%", decimal(value, 0)),
        None => NOTHING.to_owned(),
    }
}

/// The button that opens the copy dialog.
#[component]
pub fn Formatter(recipe: Recipe, figures: Calculated) -> Element {
    let mut open = use_signal(|| false);
    let mut which = use_signal(|| Format::Text);

    let text = to_text(&recipe, &figures);
    let bbcode = to_bbcode(&recipe, &figures);

    rsx! {
        button { r#type: "button", class: "bt-link", onclick: move |_| open.set(true), {t!("classic-copy-text")} }
        if open() {
            div { class: "bt-alarm-overlay", role: "dialog", aria_modal: "true",
                div { class: "bt-format-card",
                    h2 { {t!("recipe-format-copy-recipe")} }
                    div { class: "bt-tabs", role: "tablist",
                        for (format, label) in [(Format::Text, t!("recipe-format-text")), (Format::Bbcode, t!("recipe-format-bbcode"))] {
                            button {
                                key: "{label}",
                                r#type: "button",
                                role: "tab",
                                class: if format == which() { "bt-tab bt-chosen" } else { "bt-tab" },
                                aria_selected: "{format == which()}",
                                onclick: move |_| which.set(format),
                                "{label}"
                            }
                        }
                    }
                    textarea {
                        class: "bt-format-area",
                        readonly: true,
                        if which() == Format::Text { "{text}" } else { "{bbcode}" }
                    }
                    div { class: "bt-actions",
                        button { r#type: "button", class: "bt-primary", onclick: move |_| copy_to_clipboard(if which() == Format::Text { &text } else { &bbcode }),
                            {t!("context-copy")} }
                        button { r#type: "button", class: "bt-secondary", onclick: move |_| open.set(false), {t!("dialog-close")} }
                    }
                }
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Format {
    Text,
    Bbcode,
}

fn copy_to_clipboard(text: &str) {
    #[cfg(target_arch = "wasm32")]
    {
        if let Some(clipboard) = web_sys::window().map(|window| window.navigator().clipboard()) {
            let _ = clipboard.write_text(text);
        }
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let _ = text;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Both formats put the header and the stats in place, and BBCode wraps its tables in `[pre]`
    /// so a forum keeps the alignment.
    #[test]
    fn a_recipe_formats_to_text_and_bbcode() {
        let recipe = Recipe::default();
        let figures = Calculated::default();

        let text = to_text(&recipe, &figures);
        assert!(text.contains("unknown style"), "{text}");
        assert!(text.contains("Batch Size"), "{text}");
        assert!(text.contains(&"=".repeat(80)), "sections are separated by a rule");

        let bbcode = to_bbcode(&recipe, &figures);
        assert!(bbcode.starts_with("[size=150]"), "{bbcode}");
        assert!(bbcode.contains("[pre]"), "{bbcode}");
        assert!(bbcode.ends_with('\n'), "a trailing newline for pasting");
    }

    /// Columns line up: a shorter cell is padded so the next column starts in the same place.
    #[test]
    fn a_table_pads_its_columns() {
        let rows = vec![vec!["aa".to_owned(), "1".to_owned()], vec!["b".to_owned(), "222".to_owned()]];
        let out = table(&[t!("format-x"), t!("format-y")], &rows);
        let lines: Vec<&str> = out.lines().collect();
        assert_eq!(lines.len(), 3, "a header and two rows");
        assert!(lines[1].starts_with("aa "), "{}", lines[1]);
        assert!(lines[2].starts_with("b  "), "{}", lines[2]);
        // Both value cells start at the same column.
        assert_eq!(lines[1].find('1'), lines[2].find('2'), "{}", out);
    }
}
