// SPDX-License-Identifier: GPL-3.0-or-later
//
// bt-ui/src/views/stock.rs is part of Brewtarget, and is copyright the following authors 2026:
//   • The Brewtarget contributors
//
// Brewtarget is free software: you can redistribute it and/or modify it under the terms of the GNU General Public
// License as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later
// version.  See <http://www.gnu.org/licenses/>.
//
// Ported from ui/stockPurchaseIngredientEditor.ui and ui/stockUseIngredientEditor.ui

//! Recording what is bought and what is used up.
//!
//! A stock purchase puts a lot of an ingredient into the store cupboard; a stock use takes some
//! of a lot out again.  The Qt application has a dialog for each, with an amount that knows its
//! units and a price that knows its currency.  This has the same fields, held as text until
//! saved, and stores the canonical unit alongside the amount.

use std::fmt;
use std::str::FromStr;

use bt_model::enums::StockUseReason;
use dioxus::prelude::*;

use crate::t;
use serde_json::{Map, Value, json};

use crate::Client;
use crate::route::Route;

/// The four kinds of ingredient that can be bought.
///
/// Reached by address, so it has to survive being written down and read back.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StockKind {
    Fermentables,
    Hops,
    Miscs,
    Yeasts,
}

impl StockKind {
    pub const ALL: [Self; 4] = [Self::Fermentables, Self::Hops, Self::Miscs, Self::Yeasts];

    pub fn title(self) -> String {
        match self {
            Self::Fermentables => t!("kind-fermentables"),
            Self::Hops => t!("kind-hops"),
            Self::Miscs => t!("kind-miscs"),
            Self::Yeasts => t!("kind-yeasts"),
        }
    }

    /// What the ingredient table itself is called.
    pub fn table(self) -> &'static str {
        match self {
            Self::Fermentables => "fermentable",
            Self::Hops => "hop",
            Self::Miscs => "misc",
            Self::Yeasts => "yeast",
        }
    }

    /// What this kind is called in an address.
    pub fn slug(self) -> &'static str {
        match self {
            Self::Fermentables => "fermentables",
            Self::Hops => "hops",
            Self::Miscs => "miscs",
            Self::Yeasts => "yeasts",
        }
    }

    fn purchase_table(self) -> &'static str {
        match self {
            Self::Fermentables => "fermentable_stock_purchase",
            Self::Hops => "hop_stock_purchase",
            Self::Miscs => "misc_stock_purchase",
            Self::Yeasts => "yeast_stock_purchase",
        }
    }

    fn use_table(self) -> &'static str {
        match self {
            Self::Fermentables => "fermentable_stock_use",
            Self::Hops => "hop_stock_use",
            Self::Miscs => "misc_stock_use",
            Self::Yeasts => "yeast_stock_use",
        }
    }

    /// The column a purchase names its ingredient in.
    fn ingredient_column(self) -> &'static str {
        match self {
            Self::Fermentables => "fermentable_id",
            Self::Hops => "hop_id",
            Self::Miscs => "misc_id",
            Self::Yeasts => "yeast_id",
        }
    }

    /// The column a use names the lot it comes from in.
    fn purchase_column(self) -> &'static str {
        match self {
            Self::Fermentables => "fermentable_purchase_id",
            Self::Hops => "hop_purchase_id",
            Self::Miscs => "misc_purchase_id",
            Self::Yeasts => "yeast_purchase_id",
        }
    }
}

impl fmt::Display for StockKind {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.slug())
    }
}

/// An address naming a kind of ingredient that cannot be bought.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("there is nothing called {0:?} to buy")]
pub struct NoSuchStockKind(String);

impl FromStr for StockKind {
    type Err = NoSuchStockKind;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        Self::ALL.into_iter().find(|kind| kind.slug() == value).ok_or_else(|| NoSuchStockKind(value.to_owned()))
    }
}

/// The mass units a lot can be recorded in.  Every ingredient is weighed, so these are the
/// units the C++ offers; the canonical one is `kilograms`, which is what the store sums in.
const MASS_UNITS: [&str; 5] = ["kilograms", "grams", "milligrams", "pounds", "ounces"];

/// One labelled text or date input.  Held as a string so a half-typed value is a state the
/// form can be in rather than something to reject as it is typed.
#[component]
fn Input(label: &'static str, field: String, on_change: EventHandler<String>, r#type: &'static str) -> Element {
    let id = format!("stock-{}", label.replace(' ', "-").to_lowercase());
    let (kind, mode) = super::format::input_kind(r#type);
    rsx! {
        div { class: "bt-field",
            label { r#for: "{id}", {crate::i18n::message(label)} }
            input {
                id: "{id}",
                r#type: kind,
                inputmode: mode,
                step: "any",
                value: "{field}",
                oninput: move |event| on_change.call(event.value()),
            }
        }
    }
}

/// Recording the purchase of a lot of an ingredient.
///
/// `ingredient` is the key of the ingredient being bought, or `None` when it is to be chosen
/// here -- which is how an ingredient that has never been bought before first comes to be.
#[component]
pub fn Purchase(kind: StockKind, ingredient: Option<i32>) -> Element {
    let navigator = use_navigator();
    let client = use_context::<Client>();

    let ingredients = use_resource({
        let (client, kind) = (client.clone(), kind);
        move || {
            let (client, kind) = (client.clone(), kind);
            async move {
                let mut rows = client.rows(kind.table()).await.unwrap_or_default();
                // Nothing deleted is offered to buy, as `getAllDisplayable` has it: the row
                // stays so that what refers to it still resolves, and is listed nowhere.
                rows.retain(|row| !row.get("deleted").and_then(Value::as_bool).unwrap_or(false));
                rows.sort_by_key(name_of);
                rows
            }
        }
    });

    let mut ingredient_id = use_signal(|| ingredient);
    let mut supplier = use_signal(String::new);
    let mut note = use_signal(String::new);
    let mut date_ordered = use_signal(String::new);
    let mut date_received = use_signal(String::new);
    let mut amount_ordered = use_signal(String::new);
    let mut amount_received = use_signal(String::new);
    let mut unit = use_signal(|| "kilograms".to_owned());
    let mut date_best_before = use_signal(String::new);
    let mut problem = use_signal(|| Option::<String>::None);
    let mut saving = use_signal(|| false);

    let save = move |event: FormEvent| {
        event.prevent_default();
        let client = client.clone();
        let Some(ingredient_id) = ingredient_id() else {
            problem.set(Some(t!("stock-choose-ingredient").to_owned()));
            return;
        };

        let mut row = Map::<String, Value>::new();
        row.insert(kind.ingredient_column().to_owned(), json!(ingredient_id));
        row.insert("unit".to_owned(), json!(unit()));
        if let Some(number) = parse_number(&amount_received()) {
            row.insert("quantity".to_owned(), json!(number));
        } else {
            problem.set(Some(t!("stock-amount-received-not-a-number").to_owned()));
            return;
        }
        if let Some(number) = parse_number(&amount_ordered()) {
            row.insert("quantity_ordered".to_owned(), json!(number));
        }
        insert_text(&mut row, "supplier", &supplier());
        insert_text(&mut row, "note", &note());
        insert_text(&mut row, "date_ordered", &date_ordered());
        insert_text(&mut row, "date_received", &date_received());
        insert_text(&mut row, "date_best_before", &date_best_before());

        problem.set(None);
        saving.set(true);
        spawn(async move {
            match client.post_row(kind.purchase_table(), &row).await {
                Ok(_) => {
                    navigator.push(Route::Inventory {});
                }
                Err(error) => {
                    saving.set(false);
                    problem.set(Some(error.to_string()));
                }
            }
        });
    };

    let open = ingredient_id();
    rsx! {
        Link { to: Route::Inventory {}, class: "bt-link bt-back", {t!("back-to-inventory")} }
        h2 { {t!("inventory-record-a-purchase")} }
        form { class: "bt-editor", onsubmit: save,
            if let Some(message) = problem() {
                p { class: "bt-error", role: "alert", "{message}" }
            }
            div { class: "bt-fields",
                div { class: "bt-field",
                    label { r#for: "stock-ingredient", "{kind.title()} ingredient" }
                    if open.is_some() {
                        input {
                            id: "stock-ingredient",
                            value: "{ingredient_name(&ingredients(), open.unwrap_or_default())}",
                            disabled: true,
                            readonly: true,
                        }
                    } else {
                        select {
                            id: "stock-ingredient",
                            onchange: move |event| {
                                ingredient_id.set(event.value().parse().ok());
                            },
                            option { value: "", "—" }
                            for row in ingredients().unwrap_or_default().iter() {
                                option { key: "{id_of(row)}", value: "{id_of(row)}", "{name_of(row)}" }
                            }
                        }
                    }
                }
                Input { label: "stock-supplier", field: supplier(), on_change: move |v| supplier.set(v), r#type: "text" }
                Input { label: "stock-note", field: note(), on_change: move |v| note.set(v), r#type: "text" }
                Input { label: "stock-date-ordered", field: date_ordered(), on_change: move |v| date_ordered.set(v), r#type: "date" }
                Input { label: "stock-amount-ordered", field: amount_ordered(), on_change: move |v| amount_ordered.set(v), r#type: "number" }
                Input { label: "stock-date-received", field: date_received(), on_change: move |v| date_received.set(v), r#type: "date" }
                Input { label: "stock-amount-received", field: amount_received(), on_change: move |v| amount_received.set(v), r#type: "number" }
                div { class: "bt-field",
                    label { r#for: "stock-unit", {t!("stock-unit")} }
                    select {
                        id: "stock-unit",
                        value: "{unit()}",
                        onchange: move |event| unit.set(event.value()),
                        for choice in MASS_UNITS {
                            option { key: "{choice}", value: "{choice}", "{choice}" }
                        }
                    }
                }
                Input { label: "stock-best-before", field: date_best_before(), on_change: move |v| date_best_before.set(v), r#type: "date" }
            }
            div { class: "bt-actions",
                button { r#type: "submit", class: "bt-primary", disabled: saving(),
                    {if saving() { t!("recipe-saving") } else { t!("options-save") }}
                }
                button {
                    r#type: "button",
                    class: "bt-secondary",
                    onclick: move |_| {
                        navigator.push(Route::Inventory {});
                    },
                    {t!("brewlog-cancel")}
                }
            }
        }
    }
}

/// Taking some of a lot out of stock.
///
/// `purchase` is the lot being drawn on, fixed by the address this screen was reached from.
#[component]
pub fn Use(kind: StockKind, purchase: i32) -> Element {
    let navigator = use_navigator();
    let client = use_context::<Client>();

    let mut date = use_signal(String::new);
    let mut reason = use_signal(|| StockUseReason::Used.as_str().to_owned());
    let mut quantity_used = use_signal(String::new);
    let mut comment = use_signal(String::new);
    let mut problem = use_signal(|| Option::<String>::None);
    let mut saving = use_signal(|| false);

    let save = move |event: FormEvent| {
        event.prevent_default();
        let client = client.clone();
        let mut row = Map::<String, Value>::new();
        row.insert(kind.purchase_column().to_owned(), json!(purchase));
        row.insert("reason".to_owned(), json!(reason()));
        match parse_number(&quantity_used()) {
            Some(number) => {
                row.insert("quantity_used".to_owned(), json!(number));
            }
            None => {
                problem.set(Some(t!("stock-amount-used-not-a-number").to_owned()));
                return;
            }
        }
        insert_text(&mut row, "date", &date());
        insert_text(&mut row, "comment", &comment());

        problem.set(None);
        saving.set(true);
        spawn(async move {
            match client.post_row(kind.use_table(), &row).await {
                Ok(_) => {
                    navigator.push(Route::Inventory {});
                }
                Err(error) => {
                    saving.set(false);
                    problem.set(Some(error.to_string()));
                }
            }
        });
    };

    rsx! {
        Link { to: Route::Inventory {}, class: "bt-link bt-back", {t!("back-to-inventory")} }
        h2 { {t!("stock-record-a-use")} }
        form { class: "bt-editor", onsubmit: save,
            if let Some(message) = problem() {
                p { class: "bt-error", role: "alert", "{message}" }
            }
            div { class: "bt-fields",
                Input { label: "stock-date", field: date(), on_change: move |v| date.set(v), r#type: "date" }
                div { class: "bt-field",
                    label { r#for: "stock-reason", {t!("stock-reason")} }
                    select {
                        id: "stock-reason",
                        value: "{reason()}",
                        onchange: move |event| reason.set(event.value()),
                        for choice in StockUseReason::ALL {
                            option { key: "{choice}", value: "{choice.as_str()}", "{choice.display_name()}" }
                        }
                    }
                }
                Input { label: "stock-amount-used", field: quantity_used(), on_change: move |v| quantity_used.set(v), r#type: "number" }
                Input { label: "stock-comment", field: comment(), on_change: move |v| comment.set(v), r#type: "text" }
            }
            div { class: "bt-actions",
                button { r#type: "submit", class: "bt-primary", disabled: saving(),
                    {if saving() { t!("recipe-saving") } else { t!("options-save") }}
                }
                button {
                    r#type: "button",
                    class: "bt-secondary",
                    onclick: move |_| {
                        navigator.push(Route::Inventory {});
                    },
                    {t!("brewlog-cancel")}
                }
            }
        }
    }
}

fn name_of(row: &Map<String, Value>) -> String {
    row.get("name").and_then(Value::as_str).unwrap_or_default().to_owned()
}

fn id_of(row: &Map<String, Value>) -> i32 {
    row.get("id").and_then(Value::as_i64).and_then(|id| i32::try_from(id).ok()).unwrap_or_default()
}

fn ingredient_name(rows: &Option<Vec<Map<String, Value>>>, id: i32) -> String {
    rows.as_ref()
        .and_then(|rows| rows.iter().find(|row| id_of(row) == id))
        .map(name_of)
        .unwrap_or_else(|| format!("#{id}"))
}

fn parse_number(typed: &str) -> Option<f64> {
    let typed = typed.trim();
    if typed.is_empty() { None } else { typed.parse().ok() }
}

/// Put a non-empty string into the row, leaving the column unset otherwise.
fn insert_text(row: &mut Map<String, Value>, column: &str, text: &str) {
    let text = text.trim();
    if !text.is_empty() {
        row.insert(column.to_owned(), json!(text));
    }
}
