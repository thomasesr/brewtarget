// SPDX-License-Identifier: GPL-3.0-or-later
//
// bt-ui/src/views/inventory.rs is part of Brewtarget, and is copyright the following authors 2026:
//   • The Brewtarget contributors
//
// Brewtarget is free software: you can redistribute it and/or modify it under the terms of the GNU General Public
// License as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later
// version.  See <http://www.gnu.org/licenses/>.
//
// Ported from ui/inventoryWindow.ui

//! What is in the store cupboard.
//!
//! `inventoryWindow.ui` has a tab per kind of ingredient, each a tree of what is on hand.  Here
//! each ingredient is a row, and the lots it is held in sit under it -- which is the same
//! information, and is what a tree was doing.  A purchase brings a lot in; a use takes some of
//! one out again, and each is recorded against the ingredient or the lot it concerns.

use dioxus::prelude::*;

use crate::t;
use serde_json::Value;

use super::format::{number, text};
use super::stock::StockKind;
use super::table::{Failed, Loading};
use crate::Client;
use crate::route::Route;

#[component]
pub fn Inventory() -> Element {
    let mut which = use_signal(|| StockKind::Fermentables);
    let open = which();

    rsx! {
        h2 { {t!("nav-inventory")} }
        div { class: "bt-print-toolbar",
            button { r#type: "button", class: "bt-primary", onclick: |_| super::print::print_page(), {t!("common-print")} }
        }
        div { class: "bt-tabs", role: "tablist",
            for entry in StockKind::ALL {
                button {
                    key: "{entry}",
                    role: "tab",
                    class: if entry == open { "bt-tab bt-chosen" } else { "bt-tab" },
                    aria_selected: "{entry == open}",
                    onclick: move |_| which.set(entry),
                    "{entry.title()}"
                }
            }
        }
        div { role: "tabpanel", aria_label: "{open.title()}",
            Holdings { kind: open }
        }
    }
}

/// What is on hand of one kind, with the lots each is held in.
#[component]
fn Holdings(kind: StockKind) -> Element {
    let client = use_context::<Client>();
    let holdings = use_resource({
        let (client, kind) = (client.clone(), kind);
        move || {
            let (client, kind) = (client.clone(), kind);
            async move { client.holdings(kind.table()).await }
        }
    });

    match &*holdings.read_unchecked() {
        None => rsx! { Loading {} },
        Some(Err(error)) => rsx! { Failed { message: error.to_string() } },
        Some(Ok(found)) if found.is_empty() => rsx! {
            div { class: "bt-toolbar",
                Link { to: Route::Buy { kind }, class: "bt-primary", {t!("inventory-record-a-purchase")} }
            }
            p { class: "bt-empty",
                {t!("inventory-nothing-has-been-bought-of-any-of-these-record-a-purchase-to-open-the-first-lot")}
            }
        },
        Some(Ok(found)) => {
            let mut rows = found.clone();
            rows.sort_by_key(name_of);

            rsx! {
                div { class: "bt-toolbar",
                    Link { to: Route::Buy { kind }, class: "bt-primary", {t!("inventory-record-a-purchase")} }
                }
                div { class: "bt-table-scroll",
                    table { class: "bt-table",
                        thead {
                            tr {
                                th { class: "bt-cell", {t!("common-name")} }
                                th { class: "bt-number", {t!("inventory-on-hand")} }
                                th { class: "bt-cell", {t!("inventory-lots")} }
                                th { class: "bt-cell", span { class: "bt-hidden", {t!("inventory-actions")} } }
                            }
                        }
                        tbody {
                            for holding in rows.iter() {
                                tr { key: "{ingredient_of(holding)}",
                                    td { class: "bt-cell", "{name_of(holding)}" }
                                    td { class: "bt-number",
                                        "{number(holding.get(\"quantity\").and_then(Value::as_f64), 3)} {unit_of(holding)}"
                                    }
                                    td { class: "bt-cell",
                                        ul { class: "bt-lots",
                                            for (purchase, remaining, supplier) in lots_of(holding).iter().map(|lot| (lot_purchase(lot), lot_remaining(lot), lot_supplier(lot))) {
                                                li { key: "{purchase}",
                                                    span { "{remaining} {supplier}" }
                                                    Link {
                                                        to: Route::Use { kind, purchase },
                                                        class: "bt-link",
                                                        {t!("inventory-use")}
                                                    }
                                                }
                                            }
                                        }
                                    }
                                    td { class: "bt-cell",
                                        Link {
                                            to: Route::BuyFor { kind, ingredient: ingredient_of(holding) },
                                            class: "bt-link",
                                            {t!("inventory-buy")}
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

fn name_of(holding: &serde_json::Map<String, Value>) -> String {
    text(holding.get("ingredient_name").and_then(Value::as_str))
}

fn ingredient_of(holding: &serde_json::Map<String, Value>) -> i32 {
    holding.get("ingredient_id").and_then(Value::as_i64).and_then(|id| i32::try_from(id).ok()).unwrap_or_default()
}

fn unit_of(holding: &serde_json::Map<String, Value>) -> String {
    holding.get("unit").and_then(Value::as_str).unwrap_or_default().to_owned()
}

/// The lots an ingredient is held in.
fn lots_of(holding: &serde_json::Map<String, Value>) -> Vec<serde_json::Map<String, Value>> {
    holding
        .get("lots")
        .and_then(Value::as_array)
        .map(|lots| {
            lots.iter().filter_map(|lot| lot.as_object().cloned()).collect::<Vec<serde_json::Map<String, Value>>>()
        })
        .unwrap_or_default()
}

fn lot_purchase(lot: &serde_json::Map<String, Value>) -> i32 {
    lot.get("purchase_id").and_then(Value::as_i64).and_then(|id| i32::try_from(id).ok()).unwrap_or_default()
}

fn lot_remaining(lot: &serde_json::Map<String, Value>) -> String {
    number(lot.get("remaining").and_then(Value::as_f64), 3)
}

fn lot_supplier(lot: &serde_json::Map<String, Value>) -> String {
    match lot.get("supplier").and_then(Value::as_str).filter(|supplier| !supplier.is_empty()) {
        Some(supplier) => t!("inventory-from-supplier", supplier = supplier),
        None => String::new(),
    }
}
