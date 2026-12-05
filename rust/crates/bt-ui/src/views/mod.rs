// SPDX-License-Identifier: GPL-3.0-or-later
//
// bt-ui/src/views/mod.rs is part of Brewtarget, and is copyright the following authors 2026:
//   • The Brewtarget contributors
//
// Brewtarget is free software: you can redistribute it and/or modify it under the terms of the GNU General Public
// License as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later
// version.  See <http://www.gnu.org/licenses/>.

//! The screens.

pub mod about;
pub mod account;
pub mod accounts_admin;
pub mod additions;
pub mod audit;
pub mod brewday;
pub mod brewlog;
pub mod catalogue_index;
pub mod catalogues;
pub mod classic;
pub mod context;
pub mod dialog;
pub mod editor;
pub mod extras;
pub mod format;
pub mod icon;
pub mod inventory;
pub mod library;
pub mod live;
pub mod og_correction;
pub mod options;
pub mod print;
pub mod recipe;
pub mod recipe_editor;
pub mod recipe_format;
pub mod recipes;
pub mod rulers;
pub mod scale;
pub mod session;
pub mod steps;
pub mod stock;
pub mod table;
pub mod timers;
pub mod tools;
pub mod tools_index;
pub mod transfer;
pub mod tree;
pub mod versions;
pub mod water;
pub mod wheel;

use std::collections::BTreeMap;
use std::fmt;
use std::str::FromStr;

use dioxus::prelude::*;

use crate::t;

use crate::route::Route;

/// Marks a subtree as a document rather than a screen.
///
/// The print sheet renders the recipe screen's own tables, because they are the same tables --
/// but a sheet of paper has nothing to press.  Provided by the page that is a document; the
/// tables below ask for it and leave out their add, edit and remove actions when it is there,
/// exactly as they do for a locked recipe.  Those actions reach for a `Refresh` handle that only
/// the recipe screen provides, so leaving them out is also what keeps the sheet from asking for
/// a context that is not there.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct ReadOnly;

/// Whether what is being rendered is a document rather than a screen.
pub fn read_only() -> bool {
    try_consume_context::<ReadOnly>().is_some()
}

/// Which kind of thing a recipe has additions of.
///
/// The four ingredient tabs on the recipe screen; each is a table of its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Addable {
    Fermentable,
    Hop,
    Misc,
    Yeast,
}

impl Addable {
    pub const ALL: [Self; 4] = [Self::Fermentable, Self::Hop, Self::Misc, Self::Yeast];

    /// The table the additions themselves live in.
    pub fn table(self) -> &'static str {
        match self {
            Self::Fermentable => "fermentable_in_recipe",
            Self::Hop => "hop_in_recipe",
            Self::Misc => "misc_in_recipe",
            Self::Yeast => "yeast_in_recipe",
        }
    }

    pub fn title(self) -> String {
        match self {
            Self::Fermentable => t!("kind-fermentables"),
            Self::Hop => t!("kind-hops"),
            Self::Misc => t!("kind-miscs"),
            Self::Yeast => t!("kind-yeasts"),
        }
    }

    /// "Add Hop", and the rest.  One phrase each, for the reason `Which::new_title` gives.
    pub fn add_title(self) -> String {
        match self {
            Self::Fermentable => t!("additions-add-fermentable"),
            Self::Hop => t!("additions-add-hop"),
            Self::Misc => t!("additions-add-misc"),
            Self::Yeast => t!("additions-add-yeast"),
        }
    }

    /// "Edit Hop", and the rest.
    pub fn edit_title(self) -> String {
        match self {
            Self::Fermentable => t!("additions-edit-fermentable"),
            Self::Hop => t!("additions-edit-hop"),
            Self::Misc => t!("additions-edit-misc"),
            Self::Yeast => t!("additions-edit-yeast"),
        }
    }

    pub fn singular(self) -> String {
        match self {
            Self::Fermentable => t!("kind-fermentable"),
            Self::Hop => t!("kind-hop"),
            Self::Misc => t!("kind-misc"),
            Self::Yeast => t!("kind-yeast"),
        }
    }

    /// What this tab is called in an address.
    pub fn slug(self) -> &'static str {
        match self {
            Self::Fermentable => "fermentables",
            Self::Hop => "hops",
            Self::Misc => "miscs",
            Self::Yeast => "yeasts",
        }
    }
}

impl fmt::Display for Addable {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.slug())
    }
}

/// An address naming a kind of addition that does not exist.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("there is nothing called {0:?} to add to a recipe")]
pub struct NoSuchAddable(String);

impl FromStr for Addable {
    type Err = NoSuchAddable;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        Self::ALL.into_iter().find(|kind| kind.slug() == value).ok_or_else(|| NoSuchAddable(value.to_owned()))
    }
}

/// Which catalogue is being looked at.
///
/// Part of the address, so it has to survive being written down and read back.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Which {
    Fermentables,
    Hops,
    Miscs,
    Yeasts,
    Waters,
    Styles,
    Equipments,
    Mashes,
    Boils,
    Fermentations,
}

impl Which {
    /// Every catalogue, in the order the application's own tab strip has them.
    ///
    /// Taken from `tabWidget_Trees` in `ui/mainWindow.ui`: recipes, then the things a recipe
    /// refers to, then the things it is made of.  Not an order worth second-guessing -- it is
    /// what anyone who has used Brewtarget will reach for.
    pub const ALL: [Self; 10] = [
        Self::Styles,
        Self::Equipments,
        Self::Mashes,
        Self::Boils,
        Self::Fermentations,
        Self::Fermentables,
        Self::Hops,
        Self::Miscs,
        Self::Yeasts,
        Self::Waters,
    ];

    pub fn title(self) -> String {
        match self {
            Self::Fermentables => t!("kind-fermentables"),
            Self::Hops => t!("kind-hops"),
            Self::Miscs => t!("kind-miscs-short"),
            Self::Yeasts => t!("kind-yeasts"),
            Self::Waters => t!("kind-waters"),
            Self::Styles => t!("kind-styles"),
            Self::Equipments => t!("kind-equipments"),
            Self::Mashes => t!("kind-mashes"),
            Self::Boils => t!("kind-boils"),
            Self::Fermentations => t!("kind-fermentations"),
        }
    }

    /// The table this catalogue lists.
    pub fn table(self) -> &'static str {
        match self {
            Self::Fermentables => "fermentable",
            Self::Hops => "hop",
            Self::Miscs => "misc",
            Self::Yeasts => "yeast",
            Self::Waters => "water",
            Self::Styles => "style",
            Self::Equipments => "equipment",
            Self::Mashes => "mash",
            Self::Boils => "boil",
            Self::Fermentations => "fermentation",
        }
    }

    /// What one of these is called on its own, for the heading over its editor.
    pub fn singular(self) -> String {
        match self {
            Self::Fermentables => t!("kind-fermentable"),
            Self::Hops => t!("kind-hop"),
            Self::Miscs => t!("kind-misc"),
            Self::Yeasts => t!("kind-yeast"),
            Self::Waters => t!("kind-water"),
            Self::Styles => t!("kind-style"),
            Self::Equipments => t!("kind-equipment"),
            Self::Mashes => t!("kind-mash"),
            Self::Boils => t!("kind-boil"),
            Self::Fermentations => t!("kind-fermentation"),
        }
    }

    /// "New Style", and the rest.
    ///
    /// A phrase each rather than the word "New" joined to the thing's name: in most languages
    /// an adjective agrees with its noun -- "novo estilo" but "nova receita" -- so the two
    /// cannot be assembled from separate messages and come out right.
    pub fn new_title(self) -> String {
        match self {
            Self::Fermentables => t!("catalogue-new-fermentable"),
            Self::Hops => t!("catalogue-new-hop"),
            Self::Miscs => t!("catalogue-new-misc"),
            Self::Yeasts => t!("catalogue-new-yeast"),
            Self::Waters => t!("catalogue-new-water"),
            Self::Styles => t!("catalogue-new-style"),
            Self::Equipments => t!("catalogue-new-equipment"),
            Self::Mashes => t!("catalogue-new-mash"),
            Self::Boils => t!("catalogue-new-boil"),
            Self::Fermentations => t!("catalogue-new-fermentation"),
        }
    }

    /// "Edit Style", and the rest.  Separate for the same reason.
    pub fn edit_title(self) -> String {
        match self {
            Self::Fermentables => t!("catalogue-edit-fermentable"),
            Self::Hops => t!("catalogue-edit-hop"),
            Self::Miscs => t!("catalogue-edit-misc"),
            Self::Yeasts => t!("catalogue-edit-yeast"),
            Self::Waters => t!("catalogue-edit-water"),
            Self::Styles => t!("catalogue-edit-style"),
            Self::Equipments => t!("catalogue-edit-equipment"),
            Self::Mashes => t!("catalogue-edit-mash"),
            Self::Boils => t!("catalogue-edit-boil"),
            Self::Fermentations => t!("catalogue-edit-fermentation"),
        }
    }

    /// What this catalogue is called in an address.  Lower case and stable: these end up in
    /// links people keep, so they are not to be renamed lightly.
    pub fn slug(self) -> &'static str {
        match self {
            Self::Fermentables => "fermentables",
            Self::Hops => "hops",
            Self::Miscs => "miscs",
            Self::Yeasts => "yeasts",
            Self::Waters => "water",
            Self::Styles => "styles",
            Self::Equipments => "equipment",
            Self::Mashes => "mashes",
            Self::Boils => "boils",
            Self::Fermentations => "fermentations",
        }
    }
}

impl fmt::Display for Which {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.slug())
    }
}

/// An address naming a catalogue that does not exist.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("there is no catalogue called {0:?}")]
pub struct NoSuchCatalogue(String);

impl FromStr for Which {
    type Err = NoSuchCatalogue;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        Self::ALL.into_iter().find(|which| which.slug() == value).ok_or_else(|| NoSuchCatalogue(value.to_owned()))
    }
}

impl Which {
    /// Which kind of thing this table is stocked as, where it is stocked at all.
    ///
    /// Only the four ingredients a recipe is made of are bought and used up; a style or a mash
    /// profile is not something there is a quantity of.
    pub fn stocked(table: &str) -> Option<&'static str> {
        match table {
            "fermentable" => Some("fermentable"),
            "hop" => Some("hop"),
            "misc" => Some("misc"),
            "yeast" => Some("yeast"),
            _ => None,
        }
    }
}

/// What is on hand of each ingredient, by the ingredient's key.
///
/// `/api/inventory/{kind}` answers with a holding per ingredient; the catalogue wants to look
/// one up by key as it renders each row.
pub fn by_ingredient(holdings: &[serde_json::Map<String, serde_json::Value>]) -> BTreeMap<i32, f64> {
    holdings
        .iter()
        .filter_map(|holding| {
            let id = i32::try_from(holding.get("ingredient_id")?.as_i64()?).ok()?;
            Some((id, holding.get("quantity")?.as_f64()?))
        })
        .collect()
}

/// The frame every screen sits in: the title, the list of sections, and whichever screen the
/// address names.
#[component]
pub fn Shell() -> Element {
    let state = use_context::<crate::theme::ThemeState>();

    rsx! {
        // Nothing of the brewing data is drawn until the server has said who is asking.  On a
        // server without accounts that answer arrives in one request and is always "the local
        // brewer"; on one with them, this is the sign-in.
        session::SessionGate {
            dialog::DialogHost {
                if state.theme() == "classic" {
                    classic::ClassicShell {}
                } else {
                    ModernShell {}
                }
            }
        }
    }
}

#[component]
fn ModernShell() -> Element {
    let route = use_route::<Route>();
    let mut drawer_open = use_signal(|| false);
    let mut dialog = dialog::use_dialog();

    // A recipe being looked at still belongs under Recipes.
    let on_recipes = matches!(route, Route::Home {} | Route::Recipes {} | Route::Recipe { .. });
    let open_catalogue = match route {
        Route::Catalogue { which } => Some(which),
        _ => None,
    };
    // The bottom bar's "Ingredients" also covers the catalogues themselves.
    let on_ingredients = matches!(route, Route::Ingredients {} | Route::Catalogue { .. });
    let on_tools = matches!(route, Route::ToolsIndex {} | Route::Tools { .. });

    let whoever = session::Session(use_context::<Signal<session::SessionState>>()).get().me;
    let signed_in = whoever.is_some();
    let is_admin = whoever.as_ref().map(crate::client::Me::is_admin).unwrap_or(false);

    let menu_label = t!("nav-menu");
    let sections_label = t!("nav-sections");
    let main_label = t!("nav-main");

    rsx! {
        header { class: "bt-header",
            button { class: "bt-icon bt-menu", aria_label: "{menu_label}", onclick: move |_| drawer_open.set(true), "☰" }
            h1 {
                Link { to: Route::Recipes {}, class: "bt-title",
                    img { class: "bt-header-logo", src: "{icon::logo()}", alt: "" }
                    {t!("nav-brewtarget")}
                }
            }
            div { class: "bt-header-actions",
                if let Some(me) = whoever.clone() {
                    Link { to: Route::Account {}, class: "bt-header-me", title: "{me.display_name}",
                        if me.has_avatar {
                            img {
                                class: "bt-avatar",
                                src: "{use_context::<crate::client::Client>().avatar_url(me.id)}",
                                alt: "{me.display_name}",
                            }
                        } else {
                            span { class: "bt-avatar bt-avatar-initial", aria_hidden: "true",
                                {account::initial(&me.display_name)}
                            }
                        }
                    }
                }
                crate::theme::ModeToggle {}
            }
        }
        div { class: "bt-catalogue",
            nav {
                class: if drawer_open() { "bt-nav bt-open" } else { "bt-nav" },
                aria_label: "{sections_label}",
                button { class: "bt-nav-close", onclick: move |_| drawer_open.set(false), "×" }
                ul {
                    // Any tap on the list navigates, so it closes the drawer too.
                    onclick: move |_| drawer_open.set(false),
                    li {
                        Link {
                            to: Route::Recipes {},
                            class: if on_recipes { "bt-nav-item bt-chosen" } else { "bt-nav-item" },
                            {t!("nav-recipes")}
                        }
                    }
                    for which in Which::ALL {
                        li { key: "{which}",
                            Link {
                                to: Route::Catalogue { which },
                                class: if open_catalogue == Some(which) { "bt-nav-item bt-chosen" } else { "bt-nav-item" },
                                "{which.title()}"
                            }
                        }
                    }
                    li { class: "bt-nav-apart",
                        Link {
                            to: Route::Inventory {},
                            class: if matches!(route, Route::Inventory {}) { "bt-nav-item bt-chosen" } else { "bt-nav-item" },
                            {t!("nav-inventory")}
                        }
                    }
                    li { class: "bt-nav-apart",
                        span { class: "bt-nav-heading", {t!("nav-tools")} }
                    }
                    for tool in tools::Tool::ALL {
                        li { key: "{tool}",
                            Link {
                                to: Route::Tools { tool },
                                class: if route == (Route::Tools { tool }) { "bt-nav-item bt-chosen" } else { "bt-nav-item" },
                                "{tool.title()}"
                            }
                        }
                    }
                    li {
                        Link {
                            to: Route::Timers {},
                            class: if matches!(route, Route::Timers {}) { "bt-nav-item bt-chosen" } else { "bt-nav-item" },
                            {t!("nav-timers")}
                        }
                    }
                    li { class: "bt-nav-apart",
                        Link {
                            to: Route::Transfer {},
                            class: if matches!(route, Route::Transfer {}) { "bt-nav-item bt-chosen" } else { "bt-nav-item" },
                            {t!("nav-transfer")}
                        }
                    }
                    li {
                        Link {
                            to: Route::Options {},
                            class: if matches!(route, Route::Options {}) { "bt-nav-item bt-chosen" } else { "bt-nav-item" },
                            {t!("nav-options")}
                        }
                    }
                    li { class: "bt-nav-apart",
                        button {
                            r#type: "button",
                            class: "bt-nav-item",
                            onclick: move |_| {
                                dialog.set(Some(dialog::DialogKind::About));
                                drawer_open.set(false);
                            },
                            {t!("classic-about-brewtarget")}
                        }
                    }
                    // Only where there are accounts.  A server without them has nobody to be and
                    // nothing to sign out of, so it does not mention either.
                    if signed_in {
                        li {
                            Link {
                                to: Route::Account {},
                                class: if matches!(route, Route::Account {}) { "bt-nav-item bt-chosen" } else { "bt-nav-item" },
                                {t!("nav-account")}
                            }
                        }
                        li {
                            Link {
                                to: Route::Library {},
                                class: if matches!(route, Route::Library {}) { "bt-nav-item bt-chosen" } else { "bt-nav-item" },
                                {t!("nav-library")}
                            }
                        }
                        // Only an admin is offered these, and only an admin is given them: the
                        // server refuses either way, which is what makes hiding them a courtesy.
                        if is_admin {
                            li {
                                Link {
                                    to: Route::Accounts {},
                                    class: if matches!(route, Route::Accounts {}) { "bt-nav-item bt-chosen" } else { "bt-nav-item" },
                                    {t!("nav-accounts")}
                                }
                            }
                            li {
                                Link {
                                    to: Route::Audit {},
                                    class: if matches!(route, Route::Audit {}) { "bt-nav-item bt-chosen" } else { "bt-nav-item" },
                                    {t!("nav-audit")}
                                }
                            }
                        }
                        li { account::SignOutButton { class: "bt-nav-item bt-nav-action".to_owned() } }
                    }
                }
            }
            section { class: "bt-pane", Outlet::<Route> {} }
        }
        if drawer_open() {
            div { class: "bt-backdrop", onclick: move |_| drawer_open.set(false) }
        }
        nav { class: "bt-tabbar", aria_label: "{main_label}",
            Link { to: Route::Recipes {}, class: if on_recipes { "bt-tab-item bt-chosen" } else { "bt-tab-item" },
                span { class: "bt-tab-glyph", "🍺" }
                span { {t!("nav-recipes")} }
            }
            Link { to: Route::Ingredients {}, class: if on_ingredients { "bt-tab-item bt-chosen" } else { "bt-tab-item" },
                span { class: "bt-tab-glyph", "🧾" }
                span { {t!("nav-ingredients")} }
            }
            Link { to: Route::Inventory {}, class: if matches!(route, Route::Inventory {}) { "bt-tab-item bt-chosen" } else { "bt-tab-item" },
                span { class: "bt-tab-glyph", "📦" }
                span { {t!("nav-inventory")} }
            }
            Link { to: Route::ToolsIndex {}, class: if on_tools { "bt-tab-item bt-chosen" } else { "bt-tab-item" },
                span { class: "bt-tab-glyph", "🧮" }
                span { {t!("nav-tools")} }
            }
            Link { to: Route::Transfer {}, class: if matches!(route, Route::Transfer {}) { "bt-tab-item bt-chosen" } else { "bt-tab-item" },
                span { class: "bt-tab-glyph", "⇅" }
                span { {t!("nav-transfer-short")} }
            }
            Link { to: Route::Options {}, class: if matches!(route, Route::Options {}) { "bt-tab-item bt-chosen" } else { "bt-tab-item" },
                span { class: "bt-tab-glyph", "⚙" }
                span { {t!("nav-options")} }
            }
        }
    }
}
